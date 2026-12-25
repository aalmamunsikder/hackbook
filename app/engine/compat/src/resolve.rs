//! Turns the user's choices into one checked plan (spec 02, step 8, with 00 B04, B05, B06
//! and B11).

use std::collections::BTreeSet;

use hackbook_data::{HardwareData, PciGroup};
use hackbook_types::{
    BlockerCode, Carrier, Choices, CompatReport, Consent, DarwinVersion, Decision, DeviceKey, DisableRequest, Evidence,
    GpuPlan, GpuRole, GraphicsDriver, HardwareProfile, InternetPlan, MacRelease, MacTarget, MacVersion, Message, MessageKey, Need, NetKind, PciId,
    ReleaseStatus, ResolvedPlan, RuleId, SupportCell, SupportPath,
};

use crate::analysis::{status, Analysis};
use crate::drive::DriveView;
use crate::network;
use crate::parts::Look;
use crate::pc;
use crate::{report, ResolveError};

pub(crate) fn resolve(
    profile: &HardwareProfile,
    report: &CompatReport,
    choices: &Choices,
    data: &HardwareData,
) -> Result<ResolvedPlan, ResolveError> {
    let pc = Analysis::new(profile, data).map_err(|_| ResolveError::Internal("a data table is empty"))?;
    // A plan for another PC, or from an old scan, could switch off the wrong device.
    let mut expected = report::report(&pc);
    // The search for a Mac model may have changed releases. Anything else is a difference.
    report::repeat(&pc, &mut expected, report);
    if *report != expected {
        return Err(ResolveError::Internal("the report does not belong to this PC"));
    }
    let release = choices.release;
    if choices.pinned.is_some_and(|pinned| pinned.release() != Some(release)) {
        let pinned = choices.pinned.unwrap_or(release.version());
        return Err(ResolveError::WrongVersion { release, pinned });
    }

    let verdict = report.release(release);
    let no_model = verdict.is_some_and(|verdict| report::no_model_reason(verdict).is_some());
    if no_model || report.blockers.iter().any(|blocker| !about_drives(blocker.code)) {
        return Err(ResolveError::NotAvailable { release });
    }
    let usual = verdict.and_then(|verdict| verdict.gpu_plan.as_ref()).map(|plan| &plan.display);
    plan(&pc, usual, choices, chosen_drive(&pc, choices))
}

/// These depend on the drive, so the plan answers them for the one that the user really chose.
pub(crate) fn about_drives(code: BlockerCode) -> bool {
    use BlockerCode::{DriveTooSmall, IntelRaidOn, IntelVmdOn, NoUsableDrive};
    matches!(code, NoUsableDrive | DriveTooSmall | IntelVmdOn | IntelRaidOn)
}

/// A plan that only serves to ask for the Mac model. It takes any drive that would do, or an
/// ordinary one if there is none: the model has nothing to do with it. It says yes to
/// everything. The user never sees it.
pub(crate) fn question(pc: &Analysis, release: MacRelease, display: Option<&DeviceKey>) -> Option<ResolvedPlan> {
    let drives = &pc.storage.drives;
    // A drive outside the case counts too: the user may choose it.
    let stand_in = DriveView::stand_in();
    let drive = drives.iter().find(|drive| drive.usable() && drive.cell(release).is_some()).unwrap_or(&stand_in);
    let choices = Choices {
        release,
        pinned: None,
        install_drive: Some(drive.key.clone()),
        display: None,
        consents: EVERY_CONSENT.into(),
    };
    plan(pc, display, &choices, Ok((drive, drive.cell(release)?))).ok()
}

/// The question about a driver from volunteers that works only with less protection.
pub(crate) fn unofficial(display: &SupportCell) -> Option<&'static str> {
    let needs = |driver| display.needs.contains(&Need::GraphicsDriver(driver));
    if needs(GraphicsDriver::WhateverXe) {
        Some("compat.consent.trustDriver")
    } else if needs(GraphicsDriver::NullMoth) {
        Some("compat.consent.lessProtection")
    } else {
        None
    }
}

const EVERY_CONSENT: [Consent; 7] = [
    Consent::ExperimentalRelease,
    Consent::RootPatching,
    Consent::LessProtection,
    Consent::NoSecurityUpdates,
    Consent::ExternalDrive,
    Consent::RiskyDrive,
    Consent::DriveModeChange,
];

type ChosenDrive<'p> = Result<(&'p DriveView, &'p SupportCell), ResolveError>;

/// `usual` shows the picture if the user has no wish of their own. `None` is the best device.
fn plan(
    pc: &Analysis,
    usual: Option<&DeviceKey>,
    choices: &Choices,
    drive: ChosenDrive,
) -> Result<ResolvedPlan, ResolveError> {
    let release = choices.release;
    let data = pc.data;
    let not_available = ResolveError::NotAvailable { release };
    let cpu_cell = pc.cpu.cells.0.get(&release).ok_or(not_available.clone())?;
    let gpu = match &choices.display {
        None => pc.gpu_plan(release, usual).ok_or(not_available.clone())?,
        // The same rules as for our own choice (5.1 to 5.3).
        Some(wanted) => pc
            .gpu_plan(release, Some(wanted))
            .ok_or_else(|| ResolveError::DisplayNotAllowed { device: wanted.clone() })?,
    };
    let display = pc.display_cell(&gpu, release).ok_or(not_available)?;
    let (drive, drive_cell) = drive?;

    let state = status(release, cpu_cell, display, Some(drive_cell));
    let mut needed = Vec::new();
    if state == ReleaseStatus::Experimental {
        needed.push(Consent::ExperimentalRelease);
    }
    if display.path == SupportPath::RootPatch {
        needed.push(Consent::RootPatching);
    }
    if unofficial(display).is_some() {
        needed.push(Consent::LessProtection);
    }
    let facts = data.releases.get(&release).ok_or(ResolveError::Internal("a release is missing"))?;
    if !facts.gets_security_updates {
        needed.push(Consent::NoSecurityUpdates);
    }
    needed.extend(drive.consents());
    if let Some(missing) = needed.into_iter().find(|consent| !choices.consents.contains(consent)) {
        return Err(ResolveError::ConsentRequired(missing));
    }

    // Apple's installer downloads the newest version, unless the user pinned one.
    let version = choices.pinned.unwrap_or(facts.latest.macos);
    let parts = [(&gpu.display, display), (&drive.key, drive_cell), (&DeviceKey::cpu(), cpu_cell)];
    for (device, cell) in parts {
        if let Some(minimum) = cell.minimum.filter(|minimum| version < *minimum) {
            return Err(ResolveError::VersionTooEarly { device: device.clone(), minimum });
        }
    }

    let internet = internet(pc, choices);
    let patched = display.path == SupportPath::RootPatch && release < MacRelease::Tahoe;
    let plan = ResolvedPlan {
        target: target(pc, choices, facts.latest.darwin),
        offer: pc.offer(Some(&gpu), release),
        disable: disable(pc, &gpu, choices.release),
        needs: needs(pc, choices, cpu_cell, &gpu, &drive.key),
        not_working: not_working(pc, choices, patched),
        decisions: decisions(pc, choices, cpu_cell, &gpu, drive, drive_cell, &internet),
        pending_drive_mode_change: !drive.hidden.is_no(),
        install_drive: drive.key.clone(),
        internet,
        gpu,
    };
    if !plan.is_consistent() {
        return Err(ResolveError::Internal("the plan switches off a device that it needs"));
    }
    Ok(plan)
}

fn chosen_drive<'p>(pc: &'p Analysis, choices: &Choices) -> ChosenDrive<'p> {
    let key = choices.install_drive.as_ref().ok_or(ResolveError::NoDriveChosen)?;
    let not_usable = || ResolveError::DriveNotUsable { device: key.clone() };
    let drive = pc.storage.drive(key).ok_or_else(not_usable)?;
    let cell = drive.cell(choices.release).filter(|_| !drive.too_small.is_yes()).ok_or_else(not_usable)?;
    // Later the user has to find this drive by its name and size in Apple's Disk Utility.
    if !drive.reachable() {
        return Err(ResolveError::DriveNotIdentified { device: key.clone() });
    }
    Ok((drive, cell))
}

fn target(pc: &Analysis, choices: &Choices, latest: DarwinVersion) -> MacTarget {
    let mut target = MacTarget::whole(choices.release, latest);
    target.pinned = choices.pinned;
    // Without a table row for the pinned version, the target stays the whole release.
    if let Some(darwin) = choices.pinned.and_then(|pinned| pc.data.darwin_of(pinned)) {
        target.first_boot = darwin;
        target.assumed_latest = darwin;
    }
    target
}

/// Graphics that macOS can't use, and drives that can crash it. Spare Wi-Fi cards may stay.
/// The step that carries a request out refuses the build if it can't.
fn disable(pc: &Analysis, gpu: &GpuPlan, release: MacRelease) -> Vec<DisableRequest> {
    let request = |device: &DeviceKey, why, carried_out_by| DisableRequest {
        device: device.clone(),
        why: MessageKey::from_static(why),
        mandatory: true,
        carried_out_by,
    };
    let graphics = gpu.roles.iter().filter(|(_, role)| **role == GpuRole::Disabled);
    let graphics = graphics.map(|(device, _)| request(device, "compat.decision.graphicsOff", Carrier::Config));
    let drives = pc.storage.drives.iter().filter(|drive| {
        let stops = drive.dangerous || (drive.stops_older && release < MacRelease::BigSur);
        stops && drive.can_hide
    });
    graphics.chain(drives.map(|drive| request(&drive.key, "compat.driveKeptAway", Carrier::Acpi))).collect()
}

fn needs(
    pc: &Analysis,
    choices: &Choices,
    cpu: &SupportCell,
    gpu: &GpuPlan,
    install_drive: &DeviceKey,
) -> BTreeSet<Need> {
    let release = choices.release;
    let graphics = pc.gpus.iter().filter(|view| gpu.role(view.key()) != Some(GpuRole::Disabled));
    // macOS starts every NVMe drive it finds, so other drives need their workaround as well.
    let drives = pc.storage.drives.iter().filter(|drive| &drive.key == install_drive || !drive.external.is_yes());
    let cells = [Some(cpu)]
        .into_iter()
        .chain(graphics.map(|view| view.cell(release)))
        .chain(drives.map(|drive| drive.cell(release)));
    let mut needs: BTreeSet<Need> = cells.flatten().flat_map(|cell| cell.needs.iter().copied()).collect();
    let aquantia = |id: PciId| pc.data.pci_in(PciGroup::EthernetAquantia, id);
    let there = pc.network.iter().any(|(device, _)| device.id.and_then(|id| id.pci()).is_some_and(aquantia));
    if there && release >= MacRelease::Monterey {
        needs.insert(Need::NetworkPatches);
    }
    // The panic that these patches turn off came with macOS 12.
    let asus = pc.profile.form_factor.or_unknown().is_portable() && pc.profile.board.has_word_start("ASUS");
    if release >= MacRelease::Monterey && hackbook_types::has_old_clocks(&pc.profile.cpu, asus) {
        needs.insert(Need::ClockPatches);
    }
    needs
}

/// Known devices without a working driver. A device that we do not know is left out:
/// nobody can say that it will not work.
/// `with_graphics`: the tool that brings back the graphics brings back this Wi-Fi as well.
fn not_working(pc: &Analysis, choices: &Choices, with_graphics: bool) -> Vec<DeviceKey> {
    let release = choices.release;
    // Wi-Fi alone is no reason to patch the system: a cable is the safer way (02, section 6.1).
    let patched = |cell: &SupportCell| !with_graphics && matches!(cell.path, SupportPath::RootPatch | SupportPath::PostInstall);
    let drives = pc.storage.drives.iter().filter(|d| d.listed && d.cell(release).is_none()).map(|d| &d.key);
    let network = pc.network.iter().filter(|(_, view)| view.known && view.cells.get(&release).is_none_or(patched));
    let missing = |(known, map): &Look| *known && !map.contains_key(&release);
    let audio = pc.audio.iter().filter(|(_, look)| missing(look)).map(|(device, _)| &device.key);
    let bluetooth = pc.bluetooth.iter().filter(|(_, look)| missing(look)).map(|(device, _)| &device.key);
    let other = pc.other.iter().filter(|(_, look)| missing(look)).map(|(device, _)| &device.key);
    drives.chain(network.map(|(d, _)| &d.key)).chain(audio).chain(bluetooth).chain(other).cloned().collect()
}

/// Only a device that is known to work in the installer counts (00, B06).
fn internet(pc: &Analysis, choices: &Choices) -> InternetPlan {
    let works = pc.network.iter().filter(|(_, view)| {
        view.support.get(&choices.release).is_some_and(|support| support.works_in_installer.is_yes())
    });
    // The list is sorted, and `min_by_key` keeps the first of equal ones.
    match works.min_by_key(|(device, _)| network::preference(device)).map(|(device, _)| device) {
        Some(device) if device.kind == NetKind::Ethernet => InternetPlan::Cable { device: device.key.clone() },
        Some(device) if device.kind == NetKind::WiFi => InternetPlan::WifiInInstaller { device: device.key.clone() },
        _ => InternetPlan::NotSolved,
    }
}

fn decisions(
    pc: &Analysis,
    choices: &Choices,
    cpu: &SupportCell,
    gpu: &GpuPlan,
    drive: &DriveView,
    drive_cell: &SupportCell,
    internet: &InternetPlan,
) -> Vec<Decision> {
    let mut list = Vec::new();
    let mut add = |rule: RuleId, reason, evidence: Evidence| {
        // No rule may look tested. Only a recorded installation could say that.
        let evidence = evidence.min(Evidence::Verified);
        list.push(Decision { rule, reason: MessageKey::from_static(reason), evidence });
    };
    add(cpu.rule.clone(), "compat.decision.processor", cpu.evidence);

    let panel = pc.panel.as_ref();
    let best = pc.gpu_plan(choices.release, None).is_some_and(|best| best.display == gpu.display);
    let reason = match panel {
        _ if choices.display.is_some() || pc.profile.chosen_display.as_ref() == Some(&gpu.display) => "compat.decision.displayByUser",
        _ if !best => "compat.decision.displayForModel",
        Some(_) => "compat.decision.displayBuiltIn",
        None => "compat.decision.displayBest",
    };
    if let Some(cell) = pc.display_cell(gpu, choices.release) {
        let evidence = if panel.is_some_and(|panel| !panel.sure) { Evidence::Uncertain } else { cell.evidence };
        add(cell.rule.clone(), reason, evidence);
    }
    let has = |role| gpu.roles.values().any(|other| *other == role);
    if has(GpuRole::Disabled) {
        let (rule, evidence) =
            if panel.is_some() { ("02.5.1", Evidence::Verified) } else { ("02.5.3", Evidence::ReferenceOnly) };
        add(RuleId::from_static(rule), "compat.decision.graphicsOff", evidence);
    }
    if has(GpuRole::HelperNoScreen) {
        add(RuleId::from_static("02.5.3"), "compat.decision.graphicsHelper", Evidence::ReferenceOnly);
    }
    if gpu.cable_move.is_some() {
        add(RuleId::from_static("02.5.4"), "compat.decision.cable", Evidence::Verified);
    }
    add(drive_cell.rule.clone(), "compat.decision.drive", drive_cell.evidence);
    if drive.hidden.is_yes() {
        add(RuleId::from_static("00.B04"), "compat.decision.driveModeLater", Evidence::ReferenceOnly);
    } else if drive.hidden.is_unknown() {
        add(RuleId::from_static("00.B04"), "compat.decision.driveModeCheck", Evidence::Uncertain);
    }
    let (reason, device) = match internet {
        InternetPlan::Cable { device } => ("compat.decision.internetCable", Some(device)),
        InternetPlan::WifiInInstaller { device } => ("compat.decision.internetWifi", Some(device)),
        InternetPlan::UsbAdapter | InternetPlan::NotSolved => ("compat.decision.internetOpen", None),
    };
    let evidence = device
        .and_then(|key| pc.network.iter().find(|(device, _)| &device.key == key))
        .and_then(|(_, view)| view.cells.get(&choices.release))
        .map_or(Evidence::Uncertain, |cell| cell.evidence);
    add(RuleId::from_static("00.B06"), reason, evidence);
    list
}

impl ResolveError {
    /// The same problem as a text for the user. `profile` gives the names of the devices.
    pub fn message(&self, profile: &HardwareProfile) -> Message {
        let name = |key: &DeviceKey| {
            let gpu = profile.gpu(key).map(|gpu| pc::name(&gpu.name, Some(gpu.hw_id())));
            let drive = profile.drive(key).map(|drive| pc::name(&drive.model, None));
            gpu.or(drive).filter(|name| name != "?").unwrap_or_else(|| "this device".into())
        };
        let too_early = |device: &DeviceKey, minimum: &MacVersion| {
            Message::blocker("compat.choice.versionTooEarly").with("device", name(device)).with("minimum", minimum)
        };
        match self {
            ResolveError::NotAvailable { release } => {
                Message::blocker("compat.choice.notAvailable").with("release", release)
            }
            ResolveError::ConsentRequired(consent) => Message::blocker(consent_key(*consent)),
            ResolveError::VersionTooEarly { device, minimum } => too_early(device, minimum),
            ResolveError::WrongVersion { release, pinned } => {
                Message::blocker("compat.choice.wrongVersion").with("release", release).with("version", pinned)
            }
            ResolveError::NoDriveChosen => Message::blocker("compat.choice.noDrive"),
            ResolveError::DriveNotUsable { device } => {
                Message::blocker("compat.choice.driveNotUsable").with("drive", name(device))
            }
            ResolveError::DriveNotIdentified { .. } => Message::blocker("compat.choice.driveNotIdentified"),
            ResolveError::DisplayNotAllowed { device } => {
                Message::blocker("compat.choice.displayNotAllowed").with("gpu", name(device))
            }
            ResolveError::Internal(_) => Message::blocker("compat.choice.internal"),
        }
    }
}

fn consent_key(consent: Consent) -> &'static str {
    match consent {
        Consent::ExperimentalRelease => "compat.choice.agreeExperimental",
        Consent::RootPatching => "compat.choice.agreeRootPatching",
        Consent::LessProtection => "compat.choice.agreeLessProtection",
        Consent::NoSecurityUpdates => "compat.choice.agreeNoUpdates",
        Consent::ExternalDrive => "compat.choice.agreeExternalDrive",
        Consent::RiskyDrive => "compat.choice.agreeRiskyDrive",
        Consent::DriveModeChange => "compat.choice.agreeDriveModeChange",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_consent_has_its_own_text() {
        let keys: BTreeSet<_> = EVERY_CONSENT.into_iter().map(consent_key).collect();
        assert_eq!(keys.len(), EVERY_CONSENT.len());
    }
}
