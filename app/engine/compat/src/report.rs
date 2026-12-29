//! Builds the report: devices, releases, blockers, the suggestion and the questions
//! (spec 02, step 7, with 00 B03, B04, B11 and C14).

use std::collections::BTreeSet;

use hackbook_types::{
    AudioDevice, AudioRole, Blocker, BlockerCode, BootMode, CompatReport, Consent, ConsentRequest, CpuGeneration,
    DeviceCategory, DeviceKey, DeviceVerdict, Evidence, FeatureState, FormFactor, Gpu, GpuFamily, GpuKind, GpuPlan, GpuVendor, HardwareProfile, MacRelease, Message,
    MessageKey, Need, NetKind, NetworkSupport, Offer, Outcome, PeripheralKind, ReleaseStatus, ReleaseVerdict,
    ResolvedPlan, Score, Stability, SupportCell, SupportMap, SupportPath, Tri,
};

use crate::analysis::{evidence, status, Analysis};
use crate::cpu;
use crate::drive::{DriveView, Hider};
use crate::gpu::{self, GpuView};
use crate::network::{NetFamily, NetView};
use crate::parts;
use crate::pc::{self, Screen};
use crate::resolve;

/// "A", "A and B", "A, B and C"
pub(crate) fn list(names: impl IntoIterator<Item = String>) -> String {
    let names: Vec<_> = names.into_iter().collect();
    match names.split_last() {
        None => "?".into(),
        Some((last, [])) => last.clone(),
        Some((last, first)) => format!("{} and {last}", first.join(", ")),
    }
}

pub(crate) fn report(pc: &Analysis) -> CompatReport {
    let blockers = blockers(pc);
    let releases = MacRelease::ALL.into_iter().rev().map(|release| verdict(pc, release, None)).collect();

    let mut report = CompatReport {
        schema_version: CompatReport::SCHEMA_VERSION,
        data_version: pc.data.as_of.clone(),
        devices: devices(pc),
        consents: drive_consents(pc),
        warnings: warnings(pc),
        blockers,
        releases,
        // The rest follows from the parts above.
        outcome: Outcome::NotPossible,
        suggested: None,
        suggestion_reasons: Vec::new(),
    };
    conclude(&mut report);
    report
}

/// The scan missed something about the processor or the graphics, or it saw a disguise. Then no
/// answer about a release is sure.
fn in_doubt(blocker: &Blocker) -> bool {
    use BlockerCode::{CpuFeaturesUnknown, GpuNotKnown, NoGpuInReport, PanelWiringNotKnown, StartedThroughOpenCore};
    let codes = [NoGpuInReport, GpuNotKnown, PanelWiringNotKnown, CpuFeaturesUnknown, StartedThroughOpenCore];
    codes.contains(&blocker.code)
}

fn is_possible(verdict: &ReleaseVerdict) -> bool {
    verdict.status != ReleaseStatus::NotPossible
}

/// The support matrix rules it out, whatever the hardware could do. Then it is no advice, and
/// nobody is asked to agree to it.
fn never(verdict: &ReleaseVerdict) -> bool {
    matches!(verdict.offer, Offer::Never { .. })
}

/// It is possible, or would be with another drive.
fn fits_hardware(verdict: &ReleaseVerdict) -> bool {
    is_possible(verdict) || verdict.problems.iter().all(|problem| problem.key.as_str() == NO_DRIVE)
}

/// See [`crate::why_not`].
pub(crate) fn why_not(report: &CompatReport) -> Option<&Message> {
    let blocker = |wanted: &dyn Fn(&Blocker) -> bool| report.blockers.iter().find(|b| wanted(b)).map(|b| &b.message);
    let no_model = || {
        // Tahoe comes last: its reason may be special.
        let mut releases: Vec<_> = report.releases.iter().collect();
        releases.sort_by_key(|verdict| verdict.release == MacRelease::Tahoe);
        let nothing_left = !report.releases.iter().any(fits_hardware);
        let mut problems = releases.into_iter().filter(|_| nothing_left).flat_map(|verdict| &verdict.problems);
        problems.find(|problem| problem.key.as_str() == NO_MAC_MODEL)
    };
    // Graphics that a new card could replace. Nobody buys one before the rest is clear.
    let about_card = |b: &Blocker| [NEEDS_CARD, CARD_NOT_ENOUGH].contains(&b.message.key.as_str());
    blocker(&|b| b.code == BlockerCode::StartedThroughOpenCore)
        // The processor or the graphics, for good.
        .or_else(|| blocker(&|b| !b.user_fixable && !resolve::about_drives(b.code) && !about_card(b)))
        .or_else(|| blocker(&in_doubt))
        .or_else(no_model)
        .or_else(|| blocker(&|_| true))
}

/// Everything in a report that follows from its blockers, devices and releases. Uses only the
/// report itself, so it can run again after a release was taken away.
fn conclude(report: &mut CompatReport) {
    let blockers = &report.blockers;
    // A suggestion that rests on a bad scan would be a guess.
    let scan_ok = !blockers.iter().any(in_doubt);
    let allowed = report.releases.iter().filter(|v| scan_ok && v.score.is_some() && !never(v));
    let best = allowed.max_by_key(|verdict| verdict.score);

    let possible: Vec<_> = report.releases.iter().filter(|verdict| is_possible(verdict)).collect();
    // Without a Mac model for any release, solving the blockers does not lead anywhere.
    let no_way =
        scan_ok && possible.is_empty() && report.releases.iter().any(|verdict| no_model_reason(verdict).is_some());
    let outcome = if !no_way && !blockers.is_empty() && blockers.iter().all(|blocker| blocker.user_fixable) {
        Outcome::NeedsUserFix
    } else if !blockers.is_empty() || possible.is_empty() {
        Outcome::NotPossible
    } else if possible.iter().all(|v| v.status == ReleaseStatus::Experimental) {
        Outcome::ExperimentalOnly
    } else {
        Outcome::Ready
    };
    let suggested = best.map(|verdict| verdict.release);
    let suggestion_reasons = best.map(reasons).unwrap_or_default();
    let mut consents = release_consents(&report.devices, &possible);
    let mut warnings = suggestion_warnings(best, &possible);

    // The questions about drives and the facts about the PC stay as they are.
    consents.extend(report.consents.drain(..).filter(|request| request.releases.is_empty()));
    let own = |message: &Message| SUGGESTION_WARNINGS.contains(&message.key.as_str());
    warnings.extend(report.warnings.drain(..).filter(|message| !own(message)));
    report.outcome = outcome;
    report.suggested = suggested;
    report.suggestion_reasons = suggestion_reasons;
    report.consents = consents;
    report.warnings = warnings;
}

/// The only text that tells people to buy a card.
const NEEDS_CARD: &str = "compat.noSupportedGpu";
/// The same graphics, if a card would not be enough or if that is not clear.
const CARD_NOT_ENOUGH: &str = "compat.cardNotEnough";
const NO_DRIVE: &str = "compat.release.noDrive";
const NO_MAC_MODEL: &str = "compat.noMacModel";
/// The gap of that message with the key of the reason. Its text belongs to the other crate.
const REASON: &str = "reason";

/// What the search for a Mac model changed in one release.
pub(crate) enum Change {
    /// Another device shows the picture, because the best one has no Mac model.
    Display(DeviceKey),
    /// No device has a Mac model. The key says why the best one has none.
    NoModel(MessageKey),
}

/// Asks for a Mac model for every release that the processor and the graphics allow, also if no
/// drive can take it yet. See [`crate::assess_with_models`].
pub(crate) fn with_models(pc: &Analysis, no_model: &dyn Fn(&ResolvedPlan) -> Option<MessageKey>) -> CompatReport {
    let mut report = report(pc);
    // If the scan itself is in doubt, an answer about it would be a guess. What is wrong with
    // the drives has nothing to do with the model.
    if !report.blockers.iter().any(in_doubt) {
        let releases: Vec<_> = report.releases.iter().filter(|v| fits_hardware(v)).map(|v| v.release).collect();
        let found = releases.into_iter().filter_map(|release| Some((release, search(pc, release, no_model)?)));
        let mut changes: Vec<_> = found.collect();
        if needs_card(&report) {
            changes = with_new_card(pc, no_model);
        }
        apply(pc, &mut report, changes);
    }
    report
}

fn needs_card(report: &CompatReport) -> bool {
    report.blockers.iter().any(|blocker| blocker.message.key.as_str() == NEEDS_CARD)
}

/// The releases that a supported card would open, if no Mac model fits any of them. Empty if the
/// card helps.
fn with_new_card(pc: &Analysis, no_model: &dyn Fn(&ResolvedPlan) -> Option<MessageKey>) -> Vec<(MacRelease, Change)> {
    let mut profile = pc.profile.clone();
    profile.gpus.push(Gpu::made_up_card());
    let Ok(pc) = Analysis::new(&profile, pc.data) else { return Vec::new() };
    let plans = MacRelease::ALL.into_iter().filter_map(|release| resolve::question(&pc, release, None));
    let reasons = plans.map(|plan| Some((plan.target.release, Change::NoModel(no_model(&plan)?))));
    reasons.collect::<Option<_>>().unwrap_or_default()
}

/// `None` if the usual plan has a model, or if there is no plan to ask about.
fn search(
    pc: &Analysis,
    release: MacRelease,
    no_model: &dyn Fn(&ResolvedPlan) -> Option<MessageKey>,
) -> Option<Change> {
    let usual = resolve::question(pc, release, None)?;
    let reason = no_model(&usual)?;
    let others = gpu::other_displays(&pc.gpus, pc.panel.as_ref(), release, &usual.gpu);
    let fits = |device: &DeviceKey| {
        resolve::question(pc, release, Some(device)).is_some_and(|plan| no_model(&plan).is_none())
    };
    Some(others.into_iter().find(fits).map_or(Change::NoModel(reason), Change::Display))
}

fn apply(pc: &Analysis, report: &mut CompatReport, changes: Vec<(MacRelease, Change)>) {
    let card = needs_card(report);
    for (release, change) in changes {
        // A release that the hardware rules out keeps its own reason, unless it is about a new card.
        let same = |v: &&mut ReleaseVerdict| v.release == release && (card || fits_hardware(v));
        let Some(old) = report.releases.iter_mut().find(same) else { continue };
        match change {
            Change::Display(device) if is_possible(old) => *old = verdict(pc, release, Some(&device)),
            Change::Display(_) => {}
            Change::NoModel(reason) => lower(old, &reason),
        }
    }
    point_to_own_card(pc, report);
    let lowered = report.releases.iter().any(|verdict| no_model_reason(verdict).is_some());
    let nothing_left = lowered && !report.releases.iter().any(fits_hardware);
    for blocker in report.blockers.iter_mut().filter(|b| lowered && b.message.key.as_str() == NEEDS_CARD) {
        blocker.message.key = MessageKey::from_static(CARD_NOT_ENOUGH);
    }
    // That we can't place the processor is a gap on our side and no "not possible".
    if nothing_left && cpu::is_unplaced_intel(&pc.profile.cpu) {
        report.blockers.push(Blocker {
            code: BlockerCode::CpuFeaturesUnknown,
            user_fixable: true,
            devices: vec![DeviceKey::cpu()],
            message: Message::blocker("compat.cpuNotInList").with("cpu", pc.cpu_name()),
        });
    }
    // A card that is not in our tables could still be the way out. A laptop can't use it: we
    // have no Mac for a screen on a card.
    let open = pc.panel.as_ref().is_none_or(|panel| !panel.sure) && !pc.profile.form_factor.or_unknown().is_portable();
    if nothing_left && open && pc.gpus.iter().any(|view| !view.known) {
        report.blockers.push(gpu_not_known(pc));
    }
    conclude(report);
}

/// Nobody should buy a card for an old macOS if their own card works in a newer one.
fn point_to_own_card(pc: &Analysis, report: &mut CompatReport) {
    let card = |verdict: &ReleaseVerdict| {
        let view = pc.gpu(&verdict.gpu_plan.as_ref()?.display)?;
        (is_possible(verdict) && !never(verdict) && view.kind == GpuKind::Discrete).then_some((verdict.release, view))
    };
    // The newest comes first.
    let Some((newer, view)) = report.releases.iter().find_map(card) else { return };
    let lowered = |v: &&mut ReleaseVerdict| no_model_reason(v).is_some();
    for verdict in report.releases.iter_mut().filter(lowered) {
        if verdict.release < newer && view.cell(verdict.release).is_none() {
            lower(verdict, &MessageKey::from_static("compat.release.cardNeedsNewer"));
        }
    }
}

/// What `report` changed in the report that the rules alone give, so that it can be checked by
/// doing the same again. `plain` is the result of [`report`] for the same PC.
pub(crate) fn repeat(pc: &Analysis, plain: &mut CompatReport, report: &CompatReport) {
    let display = |verdict: &ReleaseVerdict| verdict.gpu_plan.as_ref().map(|plan| plan.display.clone());
    let mut changes = Vec::new();
    for verdict in &report.releases {
        if let Some(reason) = no_model_reason(verdict) {
            changes.push((verdict.release, Change::NoModel(reason)));
        } else if let Some(device) = display(verdict) {
            if plain.release(verdict.release).and_then(display).is_some_and(|usual| usual != device) {
                changes.push((verdict.release, Change::Display(device)));
            }
        }
    }
    apply(pc, plain, changes);
}

/// Why this release was lowered, if it was for want of a Mac model.
pub(crate) fn no_model_reason(verdict: &ReleaseVerdict) -> Option<MessageKey> {
    let problem = verdict.problems.iter().find(|problem| problem.key.as_str() == NO_MAC_MODEL)?;
    problem.args.get(REASON)?.parse().ok()
}

fn lower(verdict: &mut ReleaseVerdict, reason: &MessageKey) {
    let release = verdict.release;
    verdict.status = ReleaseStatus::NotPossible;
    verdict.score = None;
    verdict.gpu_plan = None;
    // This is a gap on our side and says nothing about the PC.
    verdict.evidence = Evidence::Uncertain;
    if !never(verdict) {
        verdict.offer = Offer::NotYet { reason: MessageKey::from_static(NO_MAC_MODEL) };
    }
    verdict.problems = vec![Message::blocker(NO_MAC_MODEL).with("release", release).with(REASON, reason)];
}

// --- blockers -----------------------------------------------------------------

fn blockers(pc: &Analysis) -> Vec<Blocker> {
    let mut found = Vec::new();
    let mut add = |code, user_fixable, devices: Vec<DeviceKey>, message| {
        found.push(Blocker { code, user_fixable, devices, message });
    };

    if pc.profile.started_through_opencore.is_yes() {
        add(BlockerCode::StartedThroughOpenCore, true, vec![], Message::blocker("compat.startedThroughOpenCore"));
    }
    if let Some(code) = pc.cpu.blocker {
        let (fixable, key) = match code {
            BlockerCode::CpuNotSupported if cpu::nobody_started(&pc.profile.cpu) => (false, "compat.cpuNobody"),
            BlockerCode::CpuNotSupported => (false, "compat.cpuNotSupported"),
            BlockerCode::CpuTooOld => (false, "compat.cpuTooOld"),
            _ => (true, "compat.cpuNotKnown"),
        };
        add(code, fixable, vec![DeviceKey::cpu()], Message::blocker(key).with("cpu", pc.cpu_name()));
    }
    if let Some((code, fixable, devices, message)) = graphics_blocker(pc) {
        add(code, fixable, devices, message);
    }

    let drives = &pc.storage.drives;
    let names = |drives: &[&DriveView]| list(drives.iter().map(|drive| drive.name.clone()));
    let keys = |drives: &[&DriveView]| drives.iter().map(|drive| drive.key.clone()).collect::<Vec<_>>();
    let mut no_usable_drive = false;
    if pc.storage.candidates().next().is_none() {
        let internal: Vec<_> = drives.iter().filter(|drive| drive.listed && !drive.external.is_yes()).collect();
        let small: Vec<_> =
            internal.iter().copied().filter(|drive| !drive.cells.is_empty() && drive.too_small.is_yes()).collect();
        if pc.drives_may_appear() {
            let (code, key) = match pc.hider() {
                Some(Hider::Vmd) => (BlockerCode::IntelVmdOn, "compat.intelVmd"),
                Some(Hider::Raid) => (BlockerCode::IntelRaidOn, "compat.intelRaid"),
                // The same way out, and the shared types have no code of its own for it.
                Some(Hider::AmdRaid) => (BlockerCode::IntelRaidOn, "compat.amdRaid"),
                None => (BlockerCode::NoStorageInReport, "compat.noStorageInReport"),
            };
            let controllers = pc.storage.hiders.iter().map(|(_, key)| key.clone()).collect();
            add(code, true, controllers, Message::blocker(key));
        } else if !small.is_empty() {
            let message = Message::blocker("compat.driveTooSmall").with("drives", names(&small));
            add(BlockerCode::DriveTooSmall, false, keys(&small), message);
        } else {
            no_usable_drive = true;
            let message = if internal.is_empty() {
                Message::blocker("compat.noInternalDrive")
            } else {
                Message::blocker("compat.noUsableDrive").with("drives", names(&internal))
            };
            add(BlockerCode::NoUsableDrive, false, keys(&internal), message);
        }
    }
    // macOS starts every NVMe drive it finds, so a bad one that we can't hide has to go even
    // if it is not the target. Taking it out needs no purchase, so the user can solve it.
    // If no other drive is left, the message about the missing drive already says it.
    let bad: Vec<_> = drives.iter().filter(|drive| drive.dangerous && !drive.can_hide).collect();
    if !bad.is_empty() && !no_usable_drive {
        let message = Message::blocker("compat.problemDrive").with("drives", names(&bad));
        add(BlockerCode::ProblemDrivePresent, true, keys(&bad), message);
    }
    found
}

fn graphics_blocker(pc: &Analysis) -> Option<(BlockerCode, bool, Vec<DeviceKey>, Message)> {
    // The screen of a laptop hangs on one device for good, and only that one counts.
    let panel = pc.panel.as_ref();
    let (deciding, others): (Vec<&GpuView>, Vec<_>) =
        pc.gpus.iter().partition(|view| panel.is_none_or(|panel| &panel.key == view.key()));
    let works = |views: &[&GpuView]| views.iter().any(|view| !view.cells.is_empty());
    let keys = |views: &[&GpuView]| views.iter().map(|view| view.key().clone()).collect::<Vec<_>>();
    let names = |views: &[&GpuView]| list(views.iter().map(|view| view.name()));
    let sure = panel.is_none_or(|panel| panel.sure);

    if works(&deciding) {
        None
    } else if pc.gpus.is_empty() {
        Some((BlockerCode::NoGpuInReport, true, vec![], Message::blocker("compat.noGpuInReport")))
    } else if !sure && works(&others) {
        // Our guess about the wiring must not become a no.
        let message = Message::blocker("compat.panelNotKnown").with("gpu", names(&deciding));
        Some((BlockerCode::PanelWiringNotKnown, true, keys(&deciding), message.with("other", names(&others))))
    } else if deciding.iter().chain(others.iter().filter(|_| !sure)).any(|view| !view.known) {
        // Not in our tables. That is a gap in what we know and not a fact about the device.
        let Blocker { code, user_fixable, devices, message } = gpu_not_known(pc);
        Some((code, user_fixable, devices, message))
    } else if works(&others) {
        let message = Message::blocker("compat.laptopPanel").with("gpu", names(&deciding));
        Some((BlockerCode::LaptopPanelGpuUnsupported, false, keys(&deciding), message.with("other", names(&others))))
    } else {
        let all: Vec<_> = pc.gpus.iter().collect();
        let desktop = pc.screen == Screen::External;
        let processor_ok = pc.cpu.blocker.is_none() && !pc.profile.started_through_opencore.is_yes();
        let key = match (desktop, processor_ok) {
            (true, true) => NEEDS_CARD,
            (true, false) => CARD_NOT_ENOUGH,
            (false, _) => "compat.noSupportedGpuBuiltIn",
        };
        Some((BlockerCode::NoSupportedGpu, false, keys(&all), Message::blocker(key).with("gpus", names(&all))))
    }
}

fn gpu_not_known(pc: &Analysis) -> Blocker {
    let (devices, names): (_, Vec<_>) =
        pc.gpus.iter().filter(|view| !view.known).map(|view| (view.key().clone(), view.name())).unzip();
    let message = Message::blocker("compat.gpuNotKnown").with("gpus", list(names));
    Blocker { code: BlockerCode::GpuNotKnown, user_fixable: true, devices, message }
}

// --- devices ------------------------------------------------------------------

/// "High Sierra to Monterey and Tahoe". Only for texts.
fn spans(support: &SupportMap) -> String {
    let mut spans: Vec<(MacRelease, MacRelease)> = Vec::new();
    for release in support.keys().copied() {
        match spans.last_mut() {
            Some((_, last)) if last.darwin_major() + 1 == release.darwin_major() => *last = release,
            _ => spans.push((release, release)),
        }
    }
    list(spans.into_iter().map(|(first, last)| {
        if first == last { first.name().to_owned() } else { format!("{} to {}", first.name(), last.name()) }
    }))
}

fn device_message(category: DeviceCategory, name: &str, known: bool, support: &SupportMap) -> Message {
    let plain = |cell: &SupportCell| {
        let extra = matches!(cell.path, SupportPath::RootPatch | SupportPath::PostInstall);
        // The driver of volunteers for a graphics chip is no simple way either.
        cell.stability != Stability::Experimental && !extra && gpu::standard(cell)
    };
    let easy: SupportMap = support.iter().filter(|(_, c)| plain(c)).map(|(r, c)| (*r, c.clone())).collect();
    let message = if !known {
        Message::warning("compat.device.notKnown")
    } else if support.is_empty() {
        match category {
            DeviceCategory::Processor => Message::warning("compat.device.processorNo"),
            DeviceCategory::Graphics => Message::warning("compat.device.graphicsNo"),
            DeviceCategory::Drive => Message::warning("compat.device.driveNo"),
            DeviceCategory::Ethernet => Message::warning("compat.device.cableNo"),
            DeviceCategory::Bluetooth => Message::warning("compat.device.bluetoothNo"),
            DeviceCategory::FingerprintReader => Message::warning("compat.device.fingerprintNo"),
            _ => Message::warning("compat.device.no"),
        }
    } else if easy.len() == MacRelease::ALL.len() {
        Message::info(match category {
            DeviceCategory::Processor if support.values().any(|cell| cell.stability == Stability::Community) => {
                "compat.device.processorPosed"
            }
            DeviceCategory::Processor => "compat.device.processorYes",
            DeviceCategory::Drive => "compat.device.driveYes",
            _ => "compat.device.yes",
        })
    } else if category == DeviceCategory::Processor && easy.keys().next() == Some(&MacRelease::Sequoia) {
        // Only the newest processors begin that late.
        Message::info("compat.device.processorFew").with("releases", spans(&easy))
    } else if !easy.is_empty() {
        Message::info("compat.device.some").with("releases", spans(&easy))
    } else {
        let key = match category {
            DeviceCategory::Graphics if support.values().all(gpu::is_unproven) => "compat.device.radeonTest",
            DeviceCategory::Graphics => "compat.device.graphicsHard",
            DeviceCategory::CardReader => "compat.device.cardReaderBeta",
            DeviceCategory::Bluetooth => "compat.device.bluetoothYoung",
            // Here an open question is all there is: no driver is unfinished, nothing is changed.
            DeviceCategory::Ethernet | DeviceCategory::WiFi => "compat.device.networkOpen",
            DeviceCategory::Processor => "compat.device.processorHard",
            DeviceCategory::Drive => "compat.device.driveHard",
            _ => "compat.device.hard",
        };
        Message::warning(key).with("releases", spans(support))
    };
    message.with("device", name)
}

fn devices(pc: &Analysis) -> Vec<DeviceVerdict> {
    let verdict = |device: &DeviceKey, category, known, support: &SupportMap, name: &str| DeviceVerdict {
        device: device.clone(),
        category,
        support: support.clone(),
        network: Default::default(),
        known,
        message: device_message(category, name, known, support),
    };
    let mut list = Vec::new();

    // Careful cells for an unknown processor are only for the releases, not a claim about it.
    let cpu_support = if pc.cpu.blocker.is_some() { SupportMap::new() } else { pc.cpu.cells.0.clone() };
    let known = pc.cpu.blocker != Some(BlockerCode::CpuFeaturesUnknown) && pc.cpu.known;
    list.push(verdict(&DeviceKey::cpu(), DeviceCategory::Processor, known, &cpu_support, &pc.cpu_name()));
    for view in &pc.gpus {
        let name = view.name();
        let mut entry = verdict(view.key(), DeviceCategory::Graphics, view.known, &view.cells, &name);
        if let Some(key) = gpu::why_never(view) {
            entry.message = Message::warning(key).with("device", &name);
        }
        // Whatever it could do elsewhere: beside a built-in screen it is switched off (5.1).
        if pc.panel.as_ref().is_some_and(|panel| panel.sure && &panel.key != view.key()) {
            entry.message = Message::info("compat.device.graphicsOff").with("device", name);
        }
        list.push(entry);
    }
    for drive in pc.storage.drives.iter().filter(|drive| drive.listed || drive.dangerous) {
        let known = !drive.unchecked && !drive.name_only;
        let mut entry = verdict(&drive.key, DeviceCategory::Drive, known, &drive.cells, &drive.name);
        if drive.name_only {
            entry.message = Message::warning("compat.device.driveNameOnly").with("device", &drive.name);
        }
        if drive.dangerous && drive.can_hide {
            entry.message = Message::warning("compat.device.driveKeptAway").with("device", &drive.name);
        }
        if drive.may_not_show {
            entry.message = Message::warning("compat.device.driveMayNotShow").with("device", &drive.name);
        }
        if drive.unchecked {
            entry.message = Message::warning("compat.device.driveUnchecked").with("device", &drive.name);
        }
        list.push(entry);
    }
    for (device, view) in &pc.network {
        let category = match device.kind {
            NetKind::Ethernet => DeviceCategory::Ethernet,
            NetKind::WiFi => DeviceCategory::WiFi,
            NetKind::Cellular | NetKind::Unknown => DeviceCategory::Other,
        };
        let name = pc::name(&device.name, device.id);
        let mut entry = verdict(&device.key, category, view.known, &view.cells, &name);
        if view.family == NetFamily::IntelWifi {
            entry.message = intel_wifi(view, &name).unwrap_or(entry.message);
        }
        if let Some(key) = view.own_words {
            entry.message = Message::warning(key).with("device", &name);
        }
        if !view.unstable.is_empty() {
            entry.message = Message::warning("compat.device.cableUnstable").with("device", &name).with("releases", spans(&view.cells));
        }
        list.push(DeviceVerdict { network: view.support.clone(), ..entry });
    }
    for (device, (known, map)) in &pc.audio {
        let name = pc::name(&device.name, device.id);
        let mut entry = verdict(&device.key, DeviceCategory::Audio, *known, map, &name);
        if device.role == AudioRole::DspMicrophones {
            entry.message = Message::warning("compat.device.microphonesNo").with("device", &name);
        }
        if parts::driver_takes(device, pc.data) == Some(Tri::No) {
            entry.message = Message::warning("compat.device.soundVersionNo").with("device", name);
        }
        list.push(entry);
    }
    for (device, (known, map)) in &pc.bluetooth {
        list.push(verdict(&device.key, DeviceCategory::Bluetooth, *known, map, &pc::name(&device.name, device.id)));
    }
    for (device, (known, map)) in &pc.other {
        let category = match device.kind {
            PeripheralKind::CardReader => DeviceCategory::CardReader,
            PeripheralKind::FingerprintReader => DeviceCategory::FingerprintReader,
            PeripheralKind::Other => DeviceCategory::Other,
        };
        list.push(verdict(&device.key, category, *known, map, &pc::name(&device.name, device.id)));
    }
    list
}

/// Only what the user notices: where it works, where the HeliPort app is needed, no AirDrop.
fn intel_wifi(view: &NetView, name: &str) -> Option<Message> {
    let works = |r: &MacRelease| view.support.get(r).is_some_and(|support| support.works_in_macos.is_yes());
    let (app, menu): (SupportMap, SupportMap) = view
        .cells
        .iter()
        .filter(|(release, _)| works(release))
        .map(|(release, cell)| (*release, cell.clone()))
        .partition(|(release, _)| view.own_app.contains(release));
    let message = Message::info("compat.device.intelWifi").with("device", name);
    (!menu.is_empty() && !app.is_empty()).then(|| message.with("releases", spans(&menu)).with("app", spans(&app)))
}

// --- releases -----------------------------------------------------------------

/// `wanted` is the device that must show the picture, if it is not the best one.
fn verdict(pc: &Analysis, release: MacRelease, wanted: Option<&DeviceKey>) -> ReleaseVerdict {
    let cpu = pc.cpu.cells.0.get(&release);
    let plan = pc.gpu_plan(release, wanted);
    let display = plan.as_ref().and_then(|plan| pc.display_cell(plan, release));
    let drive = pc.storage.best(release);
    // A setting or a new scan may solve this one, so the user still sees what would work.
    let drive_later = pc.storage.candidates().next().is_none() && pc.drives_may_appear();

    let (state, evidence) = match (cpu, display) {
        (Some(cpu), Some(display)) if drive.is_some() || drive_later => {
            let evidence = evidence([Some(cpu), Some(display), drive]);
            let guess = plan.as_ref().is_some_and(|plan| screen_elsewhere(pc, plan));
            (status(release, cpu, display, drive), if guess { Evidence::Uncertain } else { evidence })
        }
        _ => {
            // A "no" has no cell that could carry its evidence, so it stays careful. If a gap in
            // our knowledge is behind it, it is no more than a guess.
            let graphics_known = display.is_some() || (!pc.gpus.is_empty() && pc.gpus.iter().all(|view| view.known));
            let known = pc.cpu.blocker != Some(BlockerCode::CpuFeaturesUnknown) && graphics_known;
            (ReleaseStatus::NotPossible, if known { Evidence::ReferenceOnly } else { Evidence::Uncertain })
        }
    };
    let problems = if state == ReleaseStatus::NotPossible {
        impossible(pc, release, cpu.is_some(), display.is_some())
    } else {
        problems(pc, release, cpu, plan.as_ref(), display, drive)
    };
    let mut verdict = ReleaseVerdict {
        release,
        status: state,
        offer: pc.offer(plan.as_ref(), release),
        evidence,
        features: pc.features(release, display),
        gpu_plan: plan,
        score: None,
        gets_security_updates: gets_updates(pc, release),
        problems,
    };
    verdict.score = score(pc, &verdict);
    verdict
}

/// The plan works only if the built-in screen is not wired as we expect.
fn screen_elsewhere(pc: &Analysis, plan: &GpuPlan) -> bool {
    pc.panel.as_ref().is_some_and(|panel| panel.key != plan.display)
}

fn gets_updates(pc: &Analysis, release: MacRelease) -> bool {
    pc.data.releases.get(&release).is_some_and(|facts| facts.gets_security_updates)
}

/// What is in the way of a release that is not possible.
fn impossible(pc: &Analysis, release: MacRelease, cpu: bool, display: bool) -> Vec<Message> {
    let mut found = Vec::new();
    if !cpu {
        found.push(Message::blocker("compat.release.noProcessor").with("cpu", pc.cpu_name()));
    }
    if !display {
        let unknown = pc.gpus.is_empty() || pc.gpus.iter().any(|view| !view.known);
        let key = if unknown { "compat.release.graphicsNotKnown" } else { "compat.release.noGraphics" };
        let names = pc.gpus.iter().map(GpuView::name);
        found.push(if unknown { Message::blocker(key) } else { Message::blocker(key).with("gpus", list(names)) });
    }
    // A drive that is there but does not fit this release is a reason, whatever else may appear.
    let later = pc.storage.candidates().next().is_none() && pc.drives_may_appear();
    if pc.storage.best(release).is_none() && !later {
        found.push(Message::blocker(NO_DRIVE));
    }
    found.into_iter().map(|message| message.with("release", release)).collect()
}

/// What the user should know about a release that is possible. Most important first.
fn problems(
    pc: &Analysis,
    release: MacRelease,
    cpu: Option<&SupportCell>,
    plan: Option<&GpuPlan>,
    display: Option<&SupportCell>,
    drive: Option<&SupportCell>,
) -> Vec<Message> {
    let mut found = Vec::new();
    let tahoe = release == MacRelease::Tahoe;
    let untried = |cell: Option<&SupportCell>| cell.is_some_and(|cell| cell.stability == Stability::Experimental);

    if let (Some(plan), Some(display)) = (plan, display) {
        let name = pc.gpu_name(&plan.display);
        if let Some(cable) = &plan.cable_move {
            let message = Message::warning("compat.release.cableMove");
            found.push(message.with("from", pc.gpu_name(&cable.from)).with("to", pc.gpu_name(&cable.to)));
        } else if pc.panel.is_none() && pc.gpus.len() > 1 && pc.profile.monitors.iter().all(|m| m.gpu.is_none()) {
            found.push(Message::info("compat.release.plugMonitor").with("gpu", &name));
        }
        if screen_elsewhere(pc, plan) {
            found.push(Message::warning("compat.release.panelNotSure").with("gpu", &name));
        }
        if let Some(gpu) = gpu::dark_monitor(&pc.gpus, plan, pc.panel.as_ref()) {
            found.push(Message::warning("compat.release.secondScreenDark").with("gpu", pc.gpu_name(&gpu)));
        }
        if pc.gpu(&plan.display).is_some_and(|view| gpu::only_vga(pc.profile, view)) {
            found.push(Message::warning("compat.release.vgaOnly"));
        }
        match display.path {
            SupportPath::RootPatch => found.push(Message::warning("compat.release.rootPatch").with("gpu", &name)),
            SupportPath::PostInstall => {
                found.push(Message::warning("compat.release.driverPackage").with("gpu", &name));
            }
            SupportPath::InjectedKext if gpu::is_unproven(display) => {
                found.push(Message::warning("compat.release.radeonTest").with("gpu", &name));
            }
            SupportPath::InjectedKext => {
                found.push(Message::warning("compat.release.communityGraphics").with("gpu", &name));
            }
            SupportPath::Native | SupportPath::NativeTweaked => {}
        }
        if display.renderer_limited {
            found.push(Message::warning("compat.release.slowGraphics").with("gpu", &name));
        }
        // The words about our own driver say it already.
        if untried(Some(display)) && !gpu::is_unproven(display) {
            found.push(Message::warning("compat.release.graphicsUntried").with("gpu", &name));
        }
        if let Some(minimum) = display.minimum.filter(|minimum| *minimum > release.version()) {
            found.push(Message::info("compat.release.needsVersion").with("device", &name).with("minimum", minimum));
        }
        let amd = pc.gpu(&plan.display).is_some_and(|view| view.gpu.vendor() == GpuVendor::Amd);
        if tahoe && amd {
            found.push(Message::warning("compat.release.tahoeAmd").with("gpu", &name));
        }
    }
    if tahoe && cpu.is_some_and(|cell| cell.needs.contains(&Need::AmdKernelPatches)) {
        found.push(Message::warning("compat.release.tahoeProcessor").with("cpu", pc.cpu_name()));
    }
    if cpu.is_some_and(|cell| cell.needs.contains(&Need::CryptexFixup)) {
        found.push(Message::warning("compat.release.oldProcessor").with("cpu", pc.cpu_name()));
    } else if untried(cpu) {
        found.push(Message::warning("compat.release.processorUntried").with("cpu", pc.cpu_name()));
    } else if cpu.is_some_and(|cell| cell.evidence == Evidence::Uncertain && !cell.needs.contains(&Need::AmdKernelPatches)) {
        // It gets the id of another processor, and no source says that this one fits (05.CE-09 and 05.CE-10).
        found.push(Message::warning("compat.release.processorNotSure").with("cpu", pc.cpu_name()));
    }
    let codename = pc.profile.cpu.codename.or_unknown();
    if codename.is_hedt() && matches!(codename.generation(), CpuGeneration::Zen2 | CpuGeneration::Zen3) {
        // TRX40 and WRX80 want the memory areas from a start log (05, BM-03).
        found.push(Message::warning("compat.release.boardMayStop").with("cpu", pc.cpu_name()));
    }
    if untried(drive) {
        found.push(Message::warning("compat.release.driveUntried"));
    }
    if pc.storage.may_show_none(release) {
        found.push(Message::warning("compat.release.driveMayNotShow"));
    }
    let speakers = |device: &AudioDevice| matches!(device.role, AudioRole::AnalogueCodec | AudioRole::Unknown);
    // If no macOS has sound with this chip, an older one is no advice.
    let never = |device: &AudioDevice| parts::driver_takes(device, pc.data) == Some(Tri::No);
    let has_sound = pc.audio.iter().any(|(device, _)| speakers(device) && !never(device));
    let patched = display.is_some_and(|cell| cell.path == SupportPath::RootPatch);
    if tahoe {
        found.push(Message::warning("compat.release.tahoe"));
        if has_sound && patched {
            found.push(Message::warning("compat.release.tahoeSoundPatched"));
        } else if has_sound {
            found.push(Message::warning("compat.release.tahoeSound"));
        }
    } else if has_sound && old_laptop(pc.profile) {
        found.push(Message::warning("compat.release.oldLaptopSound"));
    }
    found.extend(internet(pc, release, patched));
    if !gets_updates(pc, release) {
        found.push(Message::warning("compat.release.noUpdates"));
    }
    found.into_iter().map(|message| message.with("release", release)).collect()
}

/// Their sound often needs other interrupt lines, and we don't change these yet (06, section 3.12).
fn old_laptop(profile: &HardwareProfile) -> bool {
    use CpuGeneration as G;
    let old = [G::Nehalem, G::Westmere, G::SandyBridge, G::IvyBridge, G::Haswell, G::Broadwell];
    profile.form_factor.or_unknown().is_portable() && old.contains(&profile.cpu.generation())
}

/// `patched`: the graphics need OpenCore Legacy Patcher, which brings back some Wi-Fi as well.
fn internet(pc: &Analysis, release: MacRelease, patched: bool) -> Vec<Message> {
    let mut found = Vec::new();
    let facts = |pick: fn(&NetworkSupport) -> Tri| {
        let states = pc.network.iter().map(|(_, view)| view.support.get(&release).map(pick).unwrap_or_default());
        // No device in the list is not a proof either.
        states.reduce(Tri::or).unwrap_or(Tri::Unknown)
    };
    match (facts(|s| s.works_in_installer), facts(|s| s.works_in_macos)) {
        (Tri::Yes, _) => {}
        (Tri::Unknown, _) => found.push(Message::warning("compat.release.internetNotSure")),
        (Tri::No, Tri::Yes) => found.push(Message::warning("compat.release.noInternetInInstaller")),
        (Tri::No, _) => found.push(Message::warning("compat.release.noInternet")),
    }
    // A way online whose driver keeps the connection. Then an unstable one stops nothing.
    let in_installer = |view: &NetView| view.support.get(&release).is_some_and(|s| s.works_in_installer.is_yes());
    let stable = pc.network.iter().any(|(_, view)| in_installer(view) && !view.unstable.contains(&release));
    for (device, view) in &pc.network {
        let name = pc::name(&device.name, device.id);
        let path = view.cells.get(&release).map(|cell| cell.path);
        match (view.family, path) {
            (NetFamily::IntelWifi, Some(_)) => {
                let support = view.support.get(&release).copied().unwrap_or_default();
                let message = match (support.works_in_macos, support.works_in_installer) {
                    (Tri::Yes, _) if view.own_app.contains(&release) => {
                        Message::warning("compat.release.intelWifiAfterwards")
                    }
                    (Tri::Yes, Tri::Yes) => Message::info("compat.release.intelWifi"),
                    (Tri::Yes, _) => Message::warning("compat.release.intelWifiInstallerOpen"),
                    _ => Message::warning("compat.release.intelWifiOpen"),
                };
                found.push(message.with("wifi", name));
            }
            (_, Some(_)) if !stable && view.unstable.contains(&release) => {
                found.push(Message::warning("compat.release.cableUnstable").with("cable", name));
            }
            (NetFamily::RemovedWifi, Some(SupportPath::RootPatch)) if patched && release < MacRelease::Tahoe => {
                found.push(Message::warning("compat.release.wifiPatched").with("wifi", name));
            }
            (NetFamily::RemovedWifi, Some(SupportPath::RootPatch)) => {
                found.push(Message::warning("compat.release.wifiRemoved").with("wifi", name));
            }
            _ => {}
        }
    }
    found
}

/// Step 7.3 without the internet key (00, C14).
fn score(pc: &Analysis, verdict: &ReleaseVerdict) -> Option<Score> {
    if verdict.status == ReleaseStatus::NotPossible {
        return None;
    }
    let cell = verdict.gpu_plan.as_ref().and_then(|plan| pc.display_cell(plan, verdict.release));
    let chosen = pc.profile.chosen_display.as_ref();
    Some(Score {
        offered: verdict.offer.is_offered(),
        wanted: chosen.is_none_or(|key| verdict.gpu_plan.as_ref().is_some_and(|plan| plan.display == *key)),
        safe: verdict.status != ReleaseStatus::Experimental,
        graphics: cell.map_or(0, gpu::tier),
        modern: verdict.release >= MacRelease::Monterey,
        security: verdict.gets_security_updates,
        extras: u8::from(verdict.features.audio == FeatureState::Good)
            + u8::from(verdict.features.bluetooth == FeatureState::Good),
        preference: preference(verdict.release),
    })
}

/// Sequoia comes before the newer Tahoe: it keeps the built-in sound.
fn preference(release: MacRelease) -> u8 {
    match release {
        MacRelease::Sequoia => 9,
        MacRelease::Sonoma => 8,
        MacRelease::Tahoe => 7,
        MacRelease::Ventura => 6,
        MacRelease::Monterey => 5,
        MacRelease::BigSur => 4,
        MacRelease::Catalina => 3,
        MacRelease::Mojave => 2,
        MacRelease::HighSierra => 1,
    }
}

fn reasons(verdict: &ReleaseVerdict) -> Vec<MessageKey> {
    let Some(score) = verdict.score else { return Vec::new() };
    let reasons = [
        (score.offered, "compat.reason.offered"),
        // Graphics that need a driver from volunteers or a changed system are no well-known way.
        (score.safe && score.graphics == 3, "compat.reason.notExperimental"),
        (score.graphics == 3, "compat.reason.appleGraphics"),
        (score.security, "compat.reason.securityUpdates"),
        (score.extras > 0, "compat.reason.soundOrBluetooth"),
        (true, "compat.reason.bestOfAll"),
    ];
    reasons.into_iter().filter(|(applies, _)| *applies).map(|(_, key)| MessageKey::from_static(key)).collect()
}

// --- questions and warnings ----------------------------------------------------

fn release_consents(devices: &[DeviceVerdict], possible: &[&ReleaseVerdict]) -> Vec<ConsentRequest> {
    let mut requests = Vec::new();
    let mut by_release = |consent, key, applies: &dyn Fn(&ReleaseVerdict) -> bool| {
        let releases: Vec<_> = possible.iter().filter(|v| !never(v) && applies(v)).map(|v| v.release).collect();
        if !releases.is_empty() {
            requests.push(ConsentRequest { consent, releases, devices: Vec::new(), message: Message::warning(key) });
        }
    };
    by_release(Consent::ExperimentalRelease, "compat.consent.experimental", &|v| {
        v.status == ReleaseStatus::Experimental
    });
    by_release(Consent::RootPatching, "compat.consent.rootPatching", &|v| {
        let display = v.gpu_plan.as_ref().map(|plan| &plan.display);
        let same = |d: &&DeviceVerdict| d.category == DeviceCategory::Graphics && Some(&d.device) == display;
        let cell = devices.iter().find(same).and_then(|device| device.support.get(&v.release));
        cell.is_some_and(|cell| cell.path == SupportPath::RootPatch)
    });
    for key in ["compat.consent.trustDriver", "compat.consent.lessProtection"] {
        by_release(Consent::LessProtection, key, &|v| {
            let display = v.gpu_plan.as_ref().map(|plan| &plan.display);
            let same = |d: &&DeviceVerdict| d.category == DeviceCategory::Graphics && Some(&d.device) == display;
            let cell = devices.iter().find(same).and_then(|device| device.support.get(&v.release));
            cell.is_some_and(|cell| crate::resolve::unofficial(cell) == Some(key))
        });
    }
    by_release(Consent::NoSecurityUpdates, "compat.consent.noSecurityUpdates", &|v| !v.gets_security_updates);
    requests
}

fn drive_consents(pc: &Analysis) -> Vec<ConsentRequest> {
    let mut requests = Vec::new();
    let by_drive = [
        (Consent::ExternalDrive, "compat.consent.externalDrive"),
        (Consent::RiskyDrive, "compat.consent.riskyDrive"),
        (Consent::DriveModeChange, "compat.consent.driveModeChange"),
        (Consent::DriveModeChange, "compat.consent.driveModeCheck"),
        (Consent::DriveModeChange, "compat.consent.driveModeSeen"),
    ];
    // The same yes, but we must not claim a setting that we did not see, or hide one that we saw.
    let mode_key = |drive: &DriveView| match (drive.hidden.is_unknown(), pc.setting_seen()) {
        (false, _) => "compat.consent.driveModeChange",
        (true, false) => "compat.consent.driveModeCheck",
        (true, true) => "compat.consent.driveModeSeen",
    };
    for (consent, key) in by_drive {
        let other_text = |drive: &DriveView| consent == Consent::DriveModeChange && key != mode_key(drive);
        let asks = |drive: &&DriveView| drive.usable() && drive.consents().contains(&consent) && !other_text(drive);
        let drives = pc.storage.drives.iter().filter(asks);
        let (devices, names): (Vec<_>, Vec<_>) = drives.map(|drive| (drive.key.clone(), drive.name.clone())).unzip();
        if !devices.is_empty() {
            let message = Message::warning(key).with("drives", list(names));
            requests.push(ConsentRequest { consent, releases: Vec::new(), devices, message });
        }
    }
    requests
}

/// The keys that [`suggestion_warnings`] may use.
const SUGGESTION_WARNINGS: [&str; 3] =
    ["compat.notTested", "compat.suggestionHasNoUpdates", "compat.newerPossible"];

fn suggestion_warnings(suggested: Option<&ReleaseVerdict>, possible: &[&ReleaseVerdict]) -> Vec<Message> {
    let mut found = Vec::new();
    if !possible.is_empty() && !suggested.is_some_and(|best| best.offer.is_offered()) {
        // Only an offered row has a real installation behind it. Nobody may read the rest
        // as a test.
        found.push(Message::info("compat.notTested"));
    }
    if let Some(best) = suggested {
        if !best.gets_security_updates {
            let message = Message::warning("compat.suggestionHasNoUpdates").for_release(best.release);
            found.push(message.with("release", best.release));
        }
        let newer = |v: &&&ReleaseVerdict| v.release > best.release && v.release != MacRelease::Tahoe && !never(v);
        let newer = possible.iter().filter(newer);
        if let Some(newer) = newer.max_by_key(|v| v.release) {
            let message = Message::info("compat.newerPossible").for_release(newer.release).with("release", newer.release);
            found.push(message.with("suggested", best.release));
        }
    }
    found
}

fn warnings(pc: &Analysis) -> Vec<Message> {
    let mut found = Vec::new();
    let profile = pc.profile;
    if profile.started_through_opencore.is_unknown() {
        found.push(Message::info("compat.openCoreNotChecked"));
    }
    if profile.collection.virtual_machine.is_some() {
        found.push(Message::warning("compat.virtualMachine"));
    }
    if profile.collection.real_mac.is_yes() {
        found.push(Message::warning("compat.realMac"));
    }
    if profile.collection.windows_pe.is_yes() {
        found.push(Message::warning("compat.repairSystem"));
    }
    if profile.firmware.boot_mode.or_unknown() == BootMode::Legacy {
        found.push(Message::warning("compat.legacyStart"));
    }
    if pc.shape_guessed {
        found.push(Message::warning("compat.shapeNotKnown"));
    } else if profile.form_factor.or_unknown() == FormFactor::Server {
        found.push(Message::warning("compat.server"));
    }
    let shape = profile.form_factor.or_unknown();
    let on_card = |panel: &gpu::Panel| pc.gpus.iter().any(|view| *view.key() == panel.key && view.kind == GpuKind::Discrete);
    if parts::has_intel_camera(profile) {
        found.push(Message::info("compat.cameraNo"));
    }
    if profile.board.is_surface() {
        found.push(Message::warning("compat.surface"));
    } else if shape == FormFactor::Laptop && pc.panel.as_ref().is_some_and(on_card) {
        found.push(Message::warning("compat.screenOnCard"));
    }
    if let Some(panel) = pc.panel.as_ref().filter(|panel| !panel.sure) {
        let message = Message::info("compat.panelGuessed").about([panel.key.clone()]);
        found.push(message.with("gpu", pc.gpu_name(&panel.key)));
    }
    // This Kepler chip is known for memory faults. Only the chip name can tell it apart.
    let gk106 = |view: &&GpuView| {
        let text = format!("{} {}", view.gpu.name, view.gpu.codename.value().map_or("", String::as_str));
        view.family == GpuFamily::Kepler && text.to_ascii_uppercase().contains("GK106")
    };
    if let Some(view) = pc.gpus.iter().find(gk106) {
        let message = Message::warning("compat.keplerUnstable").about([view.key().clone()]);
        found.push(message.with("gpu", pc.gpu_name(view.key())));
    }

    // Also a drive that the scan shows only by its controller.
    let away: Vec<_> = pc.storage.drives.iter().filter(|drive| drive.dangerous && drive.can_hide).collect();
    if !away.is_empty() {
        let message = Message::warning("compat.driveKeptAway").about(away.iter().map(|drive| drive.key.clone()));
        found.push(message.with("drives", list(away.iter().map(|drive| drive.name.clone()))));
    }
    let drives: Vec<_> = pc.storage.drives.iter().filter(|drive| drive.listed).collect();
    let mut note = |message: Message, applies: &dyn Fn(&DriveView) -> bool| {
        let names: BTreeSet<_> = drives.iter().filter(|d| applies(d)).map(|d| d.name.clone()).collect();
        if !names.is_empty() {
            // The keys, so that the app can show it beside each drive.
            let keys = drives.iter().filter(|d| applies(d)).map(|d| d.key.clone());
            found.push(message.with("drives", list(names)).about(keys));
        }
    };
    let mut about = |key, applies: &dyn Fn(&DriveView) -> bool| note(Message::warning(key), applies);
    about("compat.driveHidden", &|drive| drive.candidate() && drive.hidden.is_yes());
    about("compat.driveModeNotKnown", &|drive| drive.mode_open && !pc.setting_seen());
    about("compat.driveModeSeen", &|drive| drive.mode_open && pc.setting_seen());
    about("compat.driveNotFullyRead", &|drive| !drive.hidden.is_no() && !drive.identified && !drive.mode_open);
    about("compat.driveUnchecked", &|drive| drive.unchecked);
    about("compat.driveRisky", &|drive| {
        !drive.unchecked && drive.cells.values().any(|cell| cell.stability == Stability::Experimental)
    });
    about("compat.drive.intel600p", &|drive| drive.notes.contains(&"compat.drive.intel600p"));
    about("compat.drive.samsung970", &|drive| drive.notes.contains(&"compat.drive.samsung970"));
    about("compat.driveTight", &|drive| drive.candidate() && drive.tight);
    about("compat.driveMayNotShow", &|drive| drive.candidate() && drive.may_not_show);
    // Imported reports never have the size, so this is only a note.
    note(Message::info("compat.driveSizeNotKnown"), &|drive| drive.candidate() && drive.too_small.is_unknown());

    found.push(Message::info("compat.lastForPcs"));
    found
}

