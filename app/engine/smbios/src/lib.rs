//! Chooses the Mac model that a PC appears as (spec 03, sections 3.1 to 3.6), and makes
//! the identity that goes with it (sections 3.8 to 3.10, see [`identity`]).
//!
//! Everything here is pure: no files, network, clock or chance. The caller brings the
//! random bytes. Serial numbers live only in [`identity::MacIdentity`], whose debug text
//! hides them, and never in a profile, report, log or message.
//!
//! Messages carry a key and the words for its gaps. [`texts`] has the English wording.

mod classify;
pub mod identity;
mod ladders;
pub mod texts;

use hackbook_data::{HardwareData, MacModel};
use hackbook_types::{
    ChoiceSource, Evidence, Fact, Gpu, HardwareProfile, MacModelId, MacRelease, MacTarget, MacVersion, Message, MessageKey,
    ResolvedPlan, RuleId, Severity, SmbiosDecision, SmbiosHints,
};

use classify::{classify, Class, Graphics, Screen, Shape};
use ladders::Ladder;

/// Why no model was chosen. There is no default model to fall back to.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SmbiosError {
    #[error("no graphics device can show a picture")]
    NoUsableGpu,
    /// The PC is too old for this macOS: every Mac like it stopped earlier. The caller can
    /// try older releases and suggest one.
    #[error("no Mac model of ladder {rule} runs {release}: it is too new for this PC")]
    NoNativeModel { rule: RuleId, release: MacRelease },
    /// The other way round: the first Mac like this PC came with a newer macOS.
    #[error("no Mac model of ladder {rule} runs {release}: it is too old for this PC")]
    ReleaseTooOld { rule: RuleId, release: MacRelease },
    /// Only Macs without Intel graphics are left for this release, but here the Intel
    /// graphics show the picture. The user can connect the screen to the card.
    #[error("for {release} the screen must be connected to the graphics card")]
    PictureFromIntelGraphics { rule: RuleId, release: MacRelease },
    #[error("this PC needs macOS {needs} or newer")]
    PinnedVersionTooOld { model: MacModelId, needs: MacVersion },
    /// The exact version is not one of the chosen release.
    #[error("macOS {pinned} does not belong to {release}")]
    PinnedVersionMismatch { pinned: MacVersion, release: MacRelease },
    /// The first Core processors and older.
    #[error("processors of this age are not supported yet")]
    GenerationUnsupported,
    /// The built-in graphics are newer than those of the last Intel Mac (after Ice Lake).
    #[error("no Mac has built-in graphics as new as these")]
    BuiltInGraphicsTooNew,
    /// The same, or graphics in the chipset, in a laptop or another PC with a built-in screen.
    /// There a card is no way out.
    #[error("no Mac has graphics like these, and this PC has no room for a card")]
    GraphicsCannotChange,
    /// Atom processors and their relatives, on their own graphics. No Mac ever had one.
    #[error("no Mac has a small processor of this kind")]
    AtomUnsupported,
    /// An all-in-one PC with an Ice Lake laptop processor. Only laptops from Apple had one.
    #[error("no desktop Mac has a processor like this one")]
    IceLakeDesktop,
    /// Graphics in the chipset, from NVIDIA or a maker that we do not know.
    #[error("graphics built into the chipset are not supported")]
    ChipsetGraphics,
    /// The scan names parts that are never together: Intel graphics in an AMD PC, or in a
    /// high-end processor that has none.
    #[error("no rule fits this processor with these graphics")]
    NoRule,
    /// The screen of this laptop hangs on its separate graphics chip. Not covered yet.
    #[error("laptops whose screen uses the separate graphics chip are not supported yet")]
    LaptopScreenOnCard,
    /// The same, and no Mac fits the graphics inside the processor either. So it does not help to
    /// connect the screen to those.
    #[error("laptops whose screen uses the separate graphics chip are not supported yet, and nothing else fits")]
    LaptopOnlyOnCard,
    /// The choice depends on a fact that we do not have. Ask the user or scan again.
    #[error("the model cannot be chosen without knowing the {fact}")]
    MissingFact { fact: &'static str },
    /// The plan contradicts itself or names a device that the profile does not have.
    #[error("the plan does not belong to this PC")]
    PlanMismatch,
    /// The user's own model does not run the chosen macOS or does not suit the PC.
    #[error("{model} does not suit this PC and macOS version")]
    ModelNotAllowed { model: MacModelId },
    #[error("the table of Mac models has no {model}")]
    ModelDataMissing { model: String },
    #[error("the newest version of {release} is not in the tables")]
    ReleaseDataMissing { release: MacRelease },
}

impl SmbiosError {
    /// If we have no Mac model for this kind of PC with this macOS: the message about it.
    /// Another PC of the same kind gets the same answer, so a report must not call the
    /// release possible. `NOTES.md` has the whole list.
    ///
    /// A processor that we can't place gets a key too, although it is no "no": nobody can answer
    /// that question, so the release must not look possible. The report keeps the PC open.
    ///
    /// `None` is something else: a fact that the user can tell, a choice that does not fit,
    /// a plan for another PC or damaged data.
    pub fn no_model(&self) -> Option<MessageKey> {
        use SmbiosError as E;
        let key = match self {
            E::GenerationUnsupported => "smbios.noModel.firstGeneration",
            E::BuiltInGraphicsTooNew => "smbios.noModel.newGraphics",
            E::GraphicsCannotChange => "smbios.noModel.graphicsCannotChange",
            E::AtomUnsupported => "smbios.noModel.smallProcessor",
            E::IceLakeDesktop => "smbios.noModel.iceLakeDesktop",
            E::ChipsetGraphics => "smbios.noModel.chipsetGraphics",
            E::LaptopScreenOnCard => "smbios.noModel.laptopScreenOnCard",
            E::LaptopOnlyOnCard => "smbios.noModel.laptopOnlyOnCard",
            E::NoNativeModel { .. } => "smbios.noModel.macosTooNew",
            E::ReleaseTooOld { .. } => "smbios.noModel.macosTooOld",
            E::PictureFromIntelGraphics { .. } => "smbios.noModel.screenOnIntelGraphics",
            E::NoRule => "smbios.noModel.partsDoNotFit",
            E::MissingFact { fact: classify::PROCESSOR } => "smbios.missing.processor",
            E::NoUsableGpu
            | E::PinnedVersionTooOld { .. }
            | E::PinnedVersionMismatch { .. }
            | E::MissingFact { .. }
            | E::PlanMismatch
            | E::ModelNotAllowed { .. }
            | E::ModelDataMissing { .. }
            | E::ReleaseDataMissing { .. } => return None,
        };
        Some(MessageKey::from_static(key))
    }

    /// The same problem as a text for the user. For the errors of [`SmbiosError::no_model`], it
    /// has the same key.
    pub fn message(&self) -> Message {
        use SmbiosError as E;
        if let Some(key) = self.no_model() {
            let message = Message::new(Severity::Blocker, key);
            return match self {
                E::NoNativeModel { release, .. }
                | E::ReleaseTooOld { release, .. }
                | E::PictureFromIntelGraphics { release, .. } => message.with("release", release),
                _ => message,
            };
        }
        match self {
            E::MissingFact { fact } => Message::blocker(classify::missing_key(fact)),
            E::PinnedVersionTooOld { model, needs } => {
                Message::blocker("smbios.versionTooOld").with("model", model).with("needs", needs)
            }
            E::PinnedVersionMismatch { pinned, release } => {
                Message::blocker("smbios.wrongVersion").with("version", pinned).with("release", release)
            }
            E::ModelNotAllowed { model } => Message::blocker("smbios.modelNotAllowed").with("model", model),
            E::NoUsableGpu => Message::blocker("smbios.noGraphics"),
            E::ModelDataMissing { .. } | E::ReleaseDataMissing { .. } => Message::blocker("smbios.dataMissing"),
            // `no_model` has answered all but the first.
            E::PlanMismatch
            | E::NoNativeModel { .. }
            | E::ReleaseTooOld { .. }
            | E::PictureFromIntelGraphics { .. }
            | E::GenerationUnsupported
            | E::BuiltInGraphicsTooNew
            | E::GraphicsCannotChange
            | E::AtomUnsupported
            | E::IceLakeDesktop
            | E::ChipsetGraphics
            | E::NoRule
            | E::LaptopScreenOnCard
            | E::LaptopOnlyOnCard => Message::blocker("smbios.planMismatch"),
        }
    }
}

/// Picks the first model of the matching ladder that supports the chosen macOS.
///
/// The release comes from `plan.target`. Graphics come only from `plan.gpu`: a device with
/// the role `Disabled` counts as absent, and monitors are not looked at. `wanted` is the
/// model that the user picked in the advanced settings, or `None` for the automatic choice.
/// If a wanted model gives [`SmbiosError::ModelNotAllowed`], for example after another
/// macOS was chosen, ask again with `None` and tell the user.
///
/// If the plan shows the picture with the made-up card of [`Gpu::made_up_card`], the answer is always
/// an error. It has a `no_model` key only if a supported card would not lead to a model.
///
/// The decision carries the evidence of the ladder step that was used, never "tested". If
/// the model expects a PC without built-in graphics, `hints.expects_no_igpu` says so.
pub fn choose_model(
    profile: &HardwareProfile,
    plan: &ResolvedPlan,
    data: &HardwareData,
    wanted: Option<&MacModelId>,
) -> Result<SmbiosDecision, SmbiosError> {
    let card = Gpu::made_up_card();
    if plan.gpu.display != card.key || profile.gpu(&card.key).is_some() {
        return choose(profile, plan, data, wanted);
    }
    let mut profile = profile.clone();
    profile.gpus.push(card);
    Err(choose(&profile, plan, data, wanted).err().unwrap_or(SmbiosError::PlanMismatch))
}

/// The first reason, if no answer to a question leads to a model.
fn no_answer_helps(answers: impl IntoIterator<Item = Option<SmbiosError>>) -> Option<SmbiosError> {
    let reasons = answers.into_iter().map(|error| error.filter(|error| error.no_model().is_some()));
    reasons.collect::<Option<Vec<_>>>()?.into_iter().next()
}

fn choose(
    profile: &HardwareProfile,
    plan: &ResolvedPlan,
    data: &HardwareData,
    wanted: Option<&MacModelId>,
) -> Result<SmbiosDecision, SmbiosError> {
    let version = target_version(&plan.target, data)?;
    let find_in = |profile: &HardwareProfile, shape| {
        let class = classify(profile, &plan.gpu, shape)?;
        let rung = walk(class.ladder, &plan.target, version, data, class.screen)?;
        Ok::<_, SmbiosError>((class, rung))
    };
    // A question makes sense only if one of the answers leads to a model.
    let find = |shape| {
        find_in(profile, shape).map_err(|error| {
            let with_cores = |cores| {
                let mut profile = profile.clone();
                profile.cpu.topology.physical_cores = Fact::from_user(cores);
                find_in(&profile, shape).err()
            };
            let asks = error == SmbiosError::MissingFact { fact: classify::CORES };
            // One number for each group that the rules know.
            let reason = asks.then(|| no_answer_helps([2, 4, 6, 10].map(with_cores)));
            reason.flatten().unwrap_or(error)
        })
    };
    let (class, rung) = find(None).map_err(|error| {
        let asks = error == SmbiosError::MissingFact { fact: classify::SHAPE };
        let shapes = [Shape::Desktop, Shape::MiniPc, Shape::Laptop];
        let reason = asks.then(|| no_answer_helps(shapes.map(|shape| find(Some(shape)).err())));
        reason.flatten().unwrap_or(error)
    })?;
    let (automatic, automatic_model) = (rung.id, rung.model);

    let (id, model) = match wanted {
        None => (automatic, automatic_model),
        Some(wanted) => {
            let found = data.mac_models.get_key_value(wanted);
            let (id, model) = found.ok_or_else(|| SmbiosError::ModelDataMissing { model: wanted.to_string() })?;
            if id != automatic && !allowed(id, model, &class, &plan.target, version) {
                return Err(SmbiosError::ModelNotAllowed { model: id.clone() });
            }
            (id, model)
        }
    };

    // A model outside the ladder's own choice is allowed, but nobody vouches for it.
    let (rule, reason, rule_evidence) = if id != automatic {
        (RuleId::from_static("03.6"), "smbios.chosenByUser", Evidence::Uncertain)
    } else {
        let reason = if expects_no_igpu(id) {
            "smbios.noBuiltInGraphics"
        } else if rung.first {
            "smbios.matchesProcessor"
        } else {
            "smbios.closestSupported"
        };
        (class.ladder.rule.clone(), reason, class.ladder.evidence_for(plan.target.release))
    };
    // The strongest a rule can be is "a primary source says so". Tested needs a record.
    let evidence = Evidence::weakest([rule_evidence, class.evidence, model.evidence, Evidence::Verified]);

    let mut notices = Vec::new();
    if evidence == Evidence::Uncertain {
        notices.push(Message::warning("smbios.uncertain").with("model", id));
    }
    if identity::has_placeholder_board_code(id) {
        notices.push(Message::info("smbios.placeholderBoardCode").with("model", id));
    }
    if expects_no_igpu(id) && class.graphics == Graphics::IntelAndCard {
        notices.push(Message::info("smbios.builtInGraphicsOff").with("model", id));
    }

    let alternatives = data
        .mac_models
        .iter()
        .filter(|(other, model)| *other == automatic || allowed(other, model, &class, &plan.target, version))
        .filter(|(other, _)| *other != id)
        .map(|(other, _)| other.clone())
        .collect();

    Ok(SmbiosDecision {
        model: id.clone(),
        source: if wanted.is_some() { ChoiceSource::UserOverride } else { ChoiceSource::Automatic },
        rule,
        reason: MessageKey::from_static(reason),
        evidence,
        alternatives,
        hints: SmbiosHints {
            board_ids: model.board_ids.clone(),
            secure_boot_model: model.secure_boot_model.clone(),
            expects_no_igpu: expects_no_igpu(id),
            // Hides false warnings about memory and expansion slots.
            needs_restrict_events: id.as_str() == "MacPro7,1",
            // Without it, these versions wait a long time for a Touch ID sensor.
            needs_no_touch_id: model.has_touch_id
                && version >= MacVersion::new(10, 13, 4)
                && version < MacVersion::new(10, 15, 7),
            min_macos: model.min_macos,
        },
        notices,
    })
}

/// The version to check models against. Apple's installer downloads the newest one, so
/// that is the answer unless the user pinned a version.
fn target_version(target: &MacTarget, data: &HardwareData) -> Result<MacVersion, SmbiosError> {
    let release = target.release;
    match target.pinned {
        Some(pinned) if pinned.release() == Some(release) => Ok(pinned),
        Some(pinned) => Err(SmbiosError::PinnedVersionMismatch { pinned, release }),
        None => latest(release, data).ok_or(SmbiosError::ReleaseDataMissing { release }),
    }
}

fn latest(release: MacRelease, data: &HardwareData) -> Option<MacVersion> {
    data.releases.get(&release).map(|facts| facts.latest.macos)
}

/// The upper limit is a release, not a version: the last point version changes too often.
fn supports(model: &MacModel, release: MacRelease, version: MacVersion) -> bool {
    version >= model.min_macos && release <= model.max_release
}

/// These Macs have no Intel graphics, so macOS expects none.
fn expects_no_igpu(id: &MacModelId) -> bool {
    id.is_mac_pro() || id.as_str().starts_with("iMacPro")
}

struct Rung<'a> {
    id: &'a MacModelId,
    model: &'a MacModel,
    first: bool,
}

fn walk<'a>(
    ladder: &Ladder,
    target: &MacTarget,
    version: MacVersion,
    data: &'a HardwareData,
    screen: Screen,
) -> Result<Rung<'a>, SmbiosError> {
    let release = target.release;
    // The lowest version of this release that would do, for a user who pinned an older one.
    let mut newer: Option<(&MacModelId, MacVersion)> = None;
    // Why the others do not fit.
    let (mut needs_card, mut all_start_later) = (false, true);
    for (step, name) in ladder.models.iter().enumerate() {
        let found = data.mac_models.iter().find(|(id, _)| id.as_str() == *name);
        // A gap in the table must not quietly lead to a worse model.
        let (id, model) = found.ok_or_else(|| SmbiosError::ModelDataMissing { model: (*name).to_owned() })?;
        let fits = supports(model, release, version);
        if screen == Screen::IntelBuiltIn && expects_no_igpu(id) {
            needs_card |= fits;
            continue;
        }
        if fits {
            return Ok(Rung { id, model, first: step == 0 });
        }
        let min = model.min_macos;
        all_start_later &= min > version;
        if min > version && min.release() == Some(release) && newer.is_none_or(|(_, best)| min < best) {
            newer = Some((id, min));
        }
    }
    let rule = ladder.rule.clone();
    Err(match newer {
        Some((id, needs)) => SmbiosError::PinnedVersionTooOld { model: id.clone(), needs },
        None if needs_card => SmbiosError::PictureFromIntelGraphics { rule, release },
        None if all_start_later => SmbiosError::ReleaseTooOld { rule, release },
        None => SmbiosError::NoNativeModel { rule, release },
    })
}

/// Whether the advanced settings may offer a model (03, section 6). Only models of the
/// ladders in use count, because the others have old serial numbers or were not looked at.
fn allowed(id: &MacModelId, model: &MacModel, class: &Class, target: &MacTarget, version: MacVersion) -> bool {
    let in_use = || ladders::ALL.iter().any(|ladder| !ladder.off && ladder.models.contains(&id.as_str()));
    let shape_fits = id.is_laptop() == (class.shape == Shape::Laptop);
    let graphics_fit = if expects_no_igpu(id) {
        // Needs a card, and the picture must not come from the Intel graphics.
        class.graphics != Graphics::IntelOnly && class.screen != Screen::IntelBuiltIn
    } else {
        // All other Macs expect Intel graphics.
        class.shape == Shape::Laptop || matches!(class.graphics, Graphics::IntelOnly | Graphics::IntelAndCard)
    };
    shape_fits && graphics_fit && supports(model, target.release, version) && in_use()
}

#[cfg(test)]
mod tests;
