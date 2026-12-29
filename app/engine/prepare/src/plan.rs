//! From the user's choices to a finished plan. Nothing here writes a file or uses the
//! network, and the same input gives the same bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;

use hackbook_acpi::{plan_unless, AcpiInput, Asked};
use hackbook_build::ENTRY_PICTURE_FILE;
use hackbook_config::amd::{AmdPatchIndex, AmdPatches};
use hackbook_config::aquantia::{NetworkPatchError, NetworkPatches};
use hackbook_config::variants::{Extra, Variant, VariantId, APFS_DRIVER};
use hackbook_config::{
    generate, ConfigDecision, ConfigError, ConfigInput, ConfigOutput, ConfigSettings, IdentityFields, StartLogs, StartMenu, LINUX, SHELL,
};
use hackbook_data::HardwareData;
use hackbook_fetch::{Catalogue, FetchError};
use hackbook_kexts::{plan_kexts, KextCatalogue, KextChoices, KextInput, UsbMap};
use hackbook_smbios::choose_model;
use hackbook_smbios::identity::MacIdentity;
use hackbook_types::{
    AcpiPlan, BuildPlan, BuildProfile, Bus, Choices, CompatReport, ComponentId, DeviceKey, FileKind, FilePlacement, FileSource,
    HardwareProfile, KextPlan, MacModelId, MacRelease, Message, Need, NetKind, Private, RelPath, ResolvedPlan, Severity, Sha256Hash,
    SmbiosDecision,
};
use sha2::{Digest, Sha256};

use crate::catalogue::{amd_patches, check_published, has_output, holder, kext_catalogue, network_patches, CheckedFiles};
use crate::error::{device_name, InternalCause, MissingCause, PrepareError};
use crate::run::{Run, Step};
use crate::tables::AcpiTables;

const OC_FOLDER: &str = "EFI/OC";
const GUIDE: &str = "START HERE.html";
/// OpenCore shows the text of this file as the name of Apple's installer (00, C07).
const INSTALLER_NAME: &str = "com.apple.recovery.boot/.contentDetails";
/// OpenCore lists its own start program as a system, under the name of the stick, and choosing it stops the PC with
/// "Halting on critical error". This file beside it takes it out of the menu.
const HIDE_ITSELF: (&str, &[u8]) = ("EFI/BOOT/.contentVisibility", b"Disabled");
const LICENCES: &str = "Licences";

/// The PC, and what the user has chosen for it.
#[derive(Clone, Copy, Debug)]
pub struct Selection<'a> {
    pub profile: &'a HardwareProfile,
    /// The result of `hackbook_compat::assess_with_models` for the same profile and data.
    pub report: &'a CompatReport,
    pub choices: &'a Choices,
    pub data: &'a HardwareData,
    /// From the advanced settings. `None` is the automatic choice.
    pub model: Option<&'a MacModelId>,
}

/// The first two decisions. The app needs the model before it can make serial numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selected {
    pub resolved: ResolvedPlan,
    pub mac: SmbiosDecision,
}

/// Everything else that a plan depends on.
#[derive(Clone, Copy)]
pub struct PlanInput<'a> {
    pub selection: Selection<'a>,
    /// Made for the model of [`select`].
    pub identity: &'a MacIdentity,
    pub tables: &'a dyn AcpiTables,
    /// See `hackbook_acpi::AcpiInput::direct_start_confirmed`.
    pub direct_start_confirmed: bool,
    /// The person was told clearly that nobody has tested this macOS on such a PC, and said
    /// yes. Ask for it in words of its own, never together with something else. Without it,
    /// a macOS that is not offered yet can be planned, but not built.
    pub untested_accepted: bool,
    pub files: &'a dyn CheckedFiles,
    pub extras: &'a Extras,
    pub build: BuildProfile,
    /// Texts of the app that go on the stick.
    pub papers: &'a Papers,
}

/// What most people never change. The default is right for them.
#[derive(Clone, Debug, Default)]
pub struct Extras {
    pub usb_map: Option<UsbMap>,
    pub kexts: KextChoices,
    /// `has_apfs_driver` is ignored: the catalogue says whether that driver is there.
    pub settings: ConfigSettings,
    /// Alternatives that helped before, and the one to try now.
    pub variants: Vec<VariantId>,
    /// What each AMD patch is for. `None` is the list inside `hackbook-config`. Only tests
    /// need another one.
    pub amd_index: Option<AmdPatchIndex>,
}

/// Pages for people on the stick. The app owns their words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Papers {
    /// `START HERE.html`. Needed for a stick with the installer.
    pub guide: Option<Vec<u8>>,
    /// `Start without the stick.command`, a program for macOS.
    pub copy: Option<Vec<u8>>,
    /// `Set up the graphics.command`, another one. Only for graphics that need a driver from others.
    pub graphics: Option<Vec<u8>>,
    /// `CHECK IN MACOS.html`: what to try when macOS runs.
    pub list: Option<Vec<u8>>,
    /// `Open Hackbook.command`: Hackbook for macOS. Only for the versions that it runs on.
    pub app: Option<Vec<u8>>,
    /// Name and text of each licence, for the folder `Licences`.
    pub licences: BTreeMap<RelPath, Vec<u8>>,
}

/// What was decided, for the summary and for "Explain these settings".
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub resolved: ResolvedPlan,
    pub mac: SmbiosDecision,
    pub acpi: AcpiPlan,
    pub kexts: KextPlan,
    /// One for each setting in `config.plist`. The identity is hidden.
    pub settings: Vec<ConfigDecision>,
    /// What the user should know, from all steps and in their order.
    pub notices: Vec<Message>,
    /// What to try if the PC does not start.
    pub variants: Vec<Variant>,
}

/// A checked plan. Nobody can change it, so a plan that is not offered stays like that.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub(crate) summary: Summary,
    pub(crate) plan: BuildPlan,
    /// The build uses the same catalogue, or stops.
    pub(crate) catalogue: Catalogue,
    pub(crate) kext_facts: KextCatalogue,
}

impl Prepared {
    pub fn summary(&self) -> &Summary {
        &self.summary
    }

    /// The exact files. The config inside is private: it holds the serial numbers.
    pub fn plan(&self) -> &BuildPlan {
        &self.plan
    }

    /// Every download of the build.
    pub fn components(&self) -> BTreeSet<ComponentId> {
        self.plan.components()
    }
}

/// Checks the choices and picks the Mac model. Use the model to make or load an identity,
/// and give both to [`plan`].
pub fn select(input: &Selection<'_>, run: &Run) -> Result<Selected, PrepareError> {
    let resolved = run.step(Step::Choices, |_| {
        let Selection { profile, report, choices, data, .. } = *input;
        let resolved = hackbook_compat::resolve(profile, report, choices, data);
        let resolved = resolved.map_err(|error| PrepareError::choices(error, profile))?;
        if !resolved.is_consistent() {
            return Err(PrepareError::internal(Step::Choices, InternalCause::PlanContradiction));
        }
        Ok(resolved)
    })?;
    let mac = run.step(Step::MacModel, |_| {
        choose_model(input.profile, &resolved, input.data, input.model).map_err(PrepareError::MacModel)
    })?;
    Ok(Selected { resolved, mac })
}

/// The whole plan, also for a macOS that is not offered. Whether [`crate::build`] takes it
/// depends on the offer and on [`PlanInput::untested_accepted`].
///
/// The order is the one of 00, section 9. Every decision belongs to another crate, and this
/// function only hands the results on. It stops at the first problem.
pub fn plan(input: &PlanInput<'_>, run: &Run) -> Result<Prepared, PrepareError> {
    let profile = input.selection.profile;
    let Selected { resolved, mac } = select(&input.selection, run)?;
    // Before the tables, which may need a password.
    identity_fields(&mac, input.identity)?;

    let pc = run.step(Step::PcTables, |_| Ok(input.tables.read(&|| run.is_stopped())?))?;
    let acpi = run.step(Step::Acpi, |_| {
        let ask = AcpiInput {
            tables: &pc.tables,
            source: pc.source,
            direct_start_confirmed: input.direct_start_confirmed,
            profile,
            resolved: &resolved,
            model: Some(&mac.model),
            asked: Asked {
                stay_asleep: input.extras.variants.contains(&VariantId::StayAsleep),
                usb_hub_off: input.extras.variants.contains(&VariantId::FreshUsb),
            },
            pretend_network: lacks_network(profile, &resolved, input.selection.data).then(|| input.identity.rom()),
        };
        let acpi = plan_unless(&ask, &|| run.is_stopped()).ok_or(PrepareError::Cancelled)?;
        if acpi.is_blocked() { Err(PrepareError::acpi(&acpi)) } else { Ok(acpi) }
    })?;

    complete(input, Selected { resolved, mac }, acpi, (&|| read_patches(input, run), &|| read_network_patches(input, run)), run)
}

/// macOS can use no network card inside this PC, on the version that was chosen. An adapter for a
/// USB socket does not count. A Wi-Fi card whose driver Apple took away does,
/// because OpenCore Legacy Patcher brings it back.
fn lacks_network(profile: &HardwareProfile, resolved: &ResolvedPlan, data: &HardwareData) -> bool {
    let off = |key: &DeviceKey| resolved.disable.iter().any(|request| request.device == *key);
    !profile.network.iter().any(|card| {
        let inside = card.bus != Bus::Usb && !card.removable.is_yes() && !off(&card.key);
        let row = card.id.filter(|_| inside).and_then(|id| data.network_row(id));
        row.is_some_and(|row| {
            let here = row.releases.get(&resolved.target.release).is_some_and(|facts| !facts.support.works_in_macos.is_no());
            here || (card.kind == NetKind::WiFi && row.releases.values().any(|facts| facts.support.works_in_macos.is_yes()))
        })
    })
}

type Reader<'a, T> = &'a dyn Fn() -> Result<(ComponentId, T), PrepareError>;

/// Everything after the tables. [`crate::rehearse`] comes here too, with an empty `acpi`.
pub(crate) fn complete(
    input: &PlanInput<'_>,
    selected: Selected,
    acpi: AcpiPlan,
    (patches, network): (Reader<'_, AmdPatches>, Reader<'_, NetworkPatches>),
    run: &Run,
) -> Result<Prepared, PrepareError> {
    let Selection { profile, data, .. } = input.selection;
    let catalogue = input.files.catalogue();
    let Selected { resolved, mac } = selected;
    let identity = identity_fields(&mac, input.identity)?;

    let (sound, variants) = sound_and_others(input.extras);
    let mut kext_choices = KextChoices { audio_layout: sound.or(input.extras.kexts.audio_layout), ..input.extras.kexts.clone() };
    // A driver to try or to leave out is a choice of the kext plan. The settings only check that it fits.
    for id in &variants {
        match id {
            VariantId::Driver(extra) => {
                kext_choices.add.insert(extra.kext());
                kext_choices.experimental.insert(extra.kext());
            }
            VariantId::PlainTouchpad => {
                kext_choices.remove.insert(Extra::SynapticsTouchpad.kext());
            }
            _ => {}
        }
    }

    let (kext_facts, kexts) = run.step(Step::Kexts, |_| {
        check_published(catalogue)?;
        let facts = kext_catalogue(catalogue)?;
        let kexts = plan_kexts(&KextInput {
            profile,
            plan: &resolved,
            smbios: &mac,
            acpi: &acpi.hints,
            catalogue: &facts,
            data,
            usb_map: input.extras.usb_map.as_ref(),
            choices: &kext_choices,
        })
        .map_err(PrepareError::Kexts)?;
        if let Some(layout) = sound.filter(|layout| kexts.audio.as_ref().map(|audio| audio.layout) != Some(*layout)) {
            let id = VariantId::SoundLayout(layout);
            return Err(PrepareError::config(ConfigError::VariantDoesNotFit { id }, profile));
        }
        let blockers: Vec<_> = kexts.notices.iter().filter(|m| m.severity == Severity::Blocker).cloned().collect();
        if blockers.is_empty() { Ok((facts, kexts)) } else { Err(PrepareError::KextsBlocked(blockers)) }
    })?;

    let patches = if resolved.needs.contains(&Need::AmdKernelPatches) || resolved.needs.contains(&Need::ClockPatches) {
        Some(run.step(Step::AmdPatches, |_| patches())?)
    } else {
        None
    };

    let mut network_id = None;
    let config = run.step(Step::Config, |_| {
        let network = if resolved.needs.contains(&Need::NetworkPatches) {
            let (id, patches) = network()?;
            network_id = Some(id);
            Some(patches)
        } else {
            None
        };
        generate(&ConfigInput {
            profile,
            data,
            plan: &resolved,
            mac: &mac,
            identity: &identity,
            acpi: &acpi,
            kexts: &kexts,
            build: input.build,
            opencore_version: &catalogue.opencore_version,
            amd_patches: patches.as_ref().map(|(_, patches)| patches),
            network_patches: network.as_ref(),
            settings: ConfigSettings { has_apfs_driver: has_output(catalogue, APFS_DRIVER), ..input.extras.settings },
            variants: &variants,
        })
        .map_err(|error| PrepareError::config(error, profile))
    })?;

    run.step(Step::PlanCheck, |_| {
        let logs = input.build == BuildProfile::Install && input.extras.settings.logs == StartLogs::On;
        let mut files = opencore_files(catalogue, &config, logs)?;
        if input.extras.settings.menu == StartMenu::Pictures {
            files.extend(pictures()?);
        }
        files.extend(kexts.generated.iter().cloned());
        // Among the other files, because the tables of the plan are all switched on.
        if let Some(repair) = &acpi.waiting {
            let source = FileSource::Generated(repair.table.bytes.clone());
            files.push(FilePlacement { path: path(&format!("{}/{}", BuildPlan::ACPI_FOLDER, repair.table.file_name))?, kind: FileKind::Acpi, source });
        }
        files.extend(papers(input, &resolved)?);
        let plan = BuildPlan {
            profile: input.build,
            target: resolved.target,
            offer: resolved.offer.clone(),
            untested_accepted: input.untested_accepted,
            opencore_version: catalogue.opencore_version.clone(),
            tables: acpi.tables.clone(),
            kexts: kexts.ordered.clone(),
            files,
            other_components: patches.into_iter().map(|(id, _)| id).chain(network_id).collect(),
            config: config.plist,
        };
        check(&plan, &config.files, &kext_facts)?;
        let acpi_notices = acpi.results.iter().filter_map(|result| result.notice.as_ref());
        let notices = mac.notices.iter().chain(acpi_notices).chain(&kexts.notices).cloned();
        let notices = notices.chain(config.notices.into_iter().map(|notice| with_name(notice, profile))).collect();
        let (settings, variants) = (config.decisions, config.variants);
        let summary = Summary { resolved, mac, acpi, kexts, settings, notices, variants };
        Ok(Prepared { summary, plan, catalogue: catalogue.clone(), kext_facts })
    })
}

/// The notices of `hackbook-config` name a device by its key. People need its name.
pub(crate) fn with_name(notice: Message, profile: &HardwareProfile) -> Message {
    match notice.args.get("device").and_then(|key| key.parse().ok()) {
        Some(key) => notice.with("device", device_name(profile, &key)),
        None => notice,
    }
}

/// The values stay wrapped on their way from one crate to the other.
fn identity_fields(mac: &SmbiosDecision, identity: &MacIdentity) -> Result<IdentityFields, PrepareError> {
    if identity.model() != &mac.model {
        return Err(PrepareError::OtherIdentity { chosen: mac.model.clone(), identity: identity.model().clone() });
    }
    Ok(IdentityFields {
        model: identity.model().clone(),
        serial: Private::new(identity.serial().to_owned()),
        board_serial: Private::new(identity.board_serial().to_owned()),
        uuid: Private::new(identity.uuid().to_owned()),
        rom: Private::new(identity.rom()),
    })
}

fn read_patches(input: &PlanInput<'_>, run: &Run) -> Result<(ComponentId, AmdPatches), PrepareError> {
    let error = |error| PrepareError::config(error, input.selection.profile);
    let id = amd_patches(input.files.catalogue()).ok_or_else(|| error(ConfigError::AmdPatchesMissing))?;
    let bytes = read_download(input, id, run)?;
    let index = index_of_patches(input.extras)?;
    let sha256 = Sha256Hash(Sha256::digest(&bytes).into());
    let patches = AmdPatches::read(&bytes, sha256, &index).map_err(|cause| error(ConfigError::AmdPatches(cause)))?;
    Ok((id.clone(), patches))
}

fn read_network_patches(input: &PlanInput<'_>, run: &Run) -> Result<(ComponentId, NetworkPatches), PrepareError> {
    let error = |cause| PrepareError::config(ConfigError::NetworkPatches(cause), input.selection.profile);
    let id = network_patches(input.files.catalogue()).ok_or_else(|| error(NetworkPatchError::Missing))?;
    let patches = NetworkPatches::read(&read_download(input, id, run)?).map_err(error)?;
    Ok((id.clone(), patches))
}

fn read_download(input: &PlanInput<'_>, id: &ComponentId, run: &Run) -> Result<Vec<u8>, PrepareError> {
    input.files.read(id, run.cancel()).map_err(|failure| match failure.error {
        FetchError::Storage(ErrorKind::NotFound) => match path(id.as_str()) {
            Ok(path) => PrepareError::MissingFile { path, cause: MissingCause::NotDownloaded },
            Err(error) => error,
        },
        _ => failure.into(),
    })
}

/// The kext plan chooses the sound layout, so a try goes there. Then the plan, the settings and
/// the next tries all speak of the same one. After several tries, the last one counts.
fn sound_and_others(extras: &Extras) -> (Option<u16>, Vec<VariantId>) {
    let mut sound = None;
    let mut others = Vec::new();
    for id in &extras.variants {
        match id {
            VariantId::SoundLayout(layout) => sound = Some(*layout),
            other => others.push(*other),
        }
    }
    (sound, others)
}

pub(crate) fn index_of_patches(extras: &Extras) -> Result<AmdPatchIndex, PrepareError> {
    match &extras.amd_index {
        Some(index) => Ok(index.clone()),
        None => AmdPatchIndex::bundled()
            .map_err(|error| PrepareError::internal(Step::AmdPatches, InternalCause::AmdIndex(error))),
    }
}

fn path(text: &str) -> Result<RelPath, PrepareError> {
    text.parse().map_err(|error| PrepareError::internal(Step::PlanCheck, InternalCause::Path(error)))
}

fn placement(target: RelPath, kind: FileKind, output: &str, catalogue: &Catalogue, logs: bool) -> Result<FilePlacement, PrepareError> {
    let id = holder(catalogue, output, logs).map_err(|cause| PrepareError::MissingFile { path: target.clone(), cause })?;
    Ok(FilePlacement { path: target, kind, source: FileSource::Component { id, output: path(output)? } })
}

/// OpenCore, and every driver and tool that the config names. In the catalogue they have
/// their file name, without a folder.
fn opencore_files(catalogue: &Catalogue, config: &ConfigOutput, logs: bool) -> Result<Vec<FilePlacement>, PrepareError> {
    let mut files = vec![
        placement(path("EFI/BOOT/BOOTx64.efi")?, FileKind::Boot, "BOOTx64.efi", catalogue, logs)?,
        placement(path("EFI/OC/OpenCore.efi")?, FileKind::Boot, "OpenCore.efi", catalogue, logs)?,
        FilePlacement { path: path(HIDE_ITSELF.0)?, kind: FileKind::Boot, source: FileSource::Generated(HIDE_ITSELF.1.to_vec().into()) },
    ];
    for file in &config.files {
        let (kind, name) = match file.as_str().split_once('/') {
            Some(("Drivers", name)) => (FileKind::Driver, name),
            Some(("Tools", name)) => (FileKind::Tool, name),
            // Tables and kexts have their own lists. `check` finds what is in none of them.
            _ => continue,
        };
        files.push(placement(path(&format!("{OC_FOLDER}/{file}"))?, kind, name, catalogue, logs)?);
        if (kind, name) == (FileKind::Tool, SHELL) {
            let source = FileSource::Generated(LINUX.1.to_vec().into());
            files.push(FilePlacement { path: path(&format!("{OC_FOLDER}/Tools/{}", LINUX.0))?, kind, source });
        }
    }
    Ok(files)
}

/// The letters and icons of the menu with pictures. They are part of the program.
fn pictures() -> Result<Vec<FilePlacement>, PrepareError> {
    hackbook_menu::files().map(|(name, bytes)| {
        let source = FileSource::Generated(bytes.to_vec().into());
        Ok(FilePlacement { path: path(&format!("{OC_FOLDER}/{name}"))?, kind: FileKind::Resource, source })
    }).collect()
}

/// The pictures for the installer of a macOS: with its number, and without one for other looks of the menu.
pub(crate) fn installer_pictures(release: MacRelease) -> String {
    let version = release.version();
    let number = if version.major == 10 { format!("10_{}", version.minor) } else { version.major.to_string() };
    format!("AppleRecv{number}:AppleRecv")
}

fn papers(input: &PlanInput<'_>, resolved: &ResolvedPlan) -> Result<Vec<FilePlacement>, PrepareError> {
    let made = |target, bytes: Vec<u8>| FilePlacement {
        path: target,
        kind: FileKind::Guide,
        source: FileSource::Generated(bytes.into()),
    };
    let mut files = Vec::new();
    if let Some(guide) = &input.papers.guide {
        files.push(made(path(GUIDE)?, guide.clone()));
    }
    match input.build {
        BuildProfile::Install => {
            if input.papers.guide.is_none() {
                return Err(PrepareError::MissingFile { path: path(GUIDE)?, cause: MissingCause::NotGiven });
            }
            let name = format!("Install macOS {}", resolved.target.release.name());
            files.push(made(path(INSTALLER_NAME)?, name.into_bytes()));
            files.push(made(path(ENTRY_PICTURE_FILE)?, installer_pictures(resolved.target.release).into_bytes()));
        }
        BuildProfile::Daily => {}
    }
    let programs = [(hackbook_build::COPY_FILE, &input.papers.copy), (hackbook_build::GRAPHICS_FILE, &input.papers.graphics), (hackbook_build::LIST_FILE, &input.papers.list), (hackbook_build::APP_FILE, &input.papers.app)];
    for (name, program) in programs {
        if let Some(program) = program {
            files.push(made(path(name)?, program.clone()));
        }
    }
    for (name, text) in &input.papers.licences {
        files.push(made(path(&format!("{LICENCES}/{name}"))?, text.clone()));
    }
    Ok(files)
}

/// The last look at the plan: every file that the config names has one place where it comes
/// from, and no two files have the same place.
fn check(plan: &BuildPlan, named: &[RelPath], facts: &KextCatalogue) -> Result<(), PrepareError> {
    let internal = |error| PrepareError::internal(Step::PlanCheck, InternalCause::Path(error));
    if let Some(twice) = plan.clashing_paths().map_err(internal)?.into_iter().next() {
        return Err(PrepareError::internal(Step::PlanCheck, InternalCause::SamePlace(twice)));
    }
    let placed = plan.placements().map_err(internal)?;
    for file in named {
        let target = file.under(OC_FOLDER).map_err(internal)?;
        if !placed.iter().any(|placement| provides(placement, &target, facts)) {
            return Err(PrepareError::MissingFile { path: target, cause: MissingCause::NotPlanned });
        }
    }
    Ok(())
}

fn provides(placement: &FilePlacement, target: &RelPath, facts: &KextCatalogue) -> bool {
    let rest = target.as_str().strip_prefix(placement.path.as_str());
    match (&placement.source, rest) {
        (_, None) => false,
        (FileSource::Generated(_), Some(rest)) => rest.is_empty(),
        // `holder` has found the file in the catalogue.
        (FileSource::Component { .. }, Some("")) => placement.kind != FileKind::Kext,
        // Only the main files of a kext are known before the download.
        (FileSource::Component { id, output }, Some(rest)) => {
            let wanted = format!("{output}{rest}");
            let own = facts.bundles.iter().filter(|bundle| bundle.component == *id);
            own.flat_map(|bundle| {
                [Some(&bundle.plist), bundle.executable.as_ref()].into_iter().flatten().map(|file| (&bundle.path, file))
            })
            .any(|(bundle, file)| wanted.strip_prefix(bundle.as_str()) == Some(&format!("/{file}")))
        }
    }
}
