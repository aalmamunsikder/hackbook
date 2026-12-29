//! From choices to a plan: spec 02, step 8, and 00 B04, B05, B06 and B11.

use hackbook_compat::{assess, resolve, texts, ResolveError};
use hackbook_types::CpuCodename as C;
use hackbook_types::MacRelease::*;
use hackbook_types::*;

use crate::pcs::*;

fn desktop() -> Pc {
    Pc::desktop(C::CoffeeLakeS, "Intel Core i5-8400").igpu("8086-3E92")
}

fn with(pc: &Pc, choices: Choices) -> Result<ResolvedPlan, ResolveError> {
    resolve(&pc.0, &pc.assess(), &choices, data())
}

#[test]
fn a_simple_plan() {
    let pc = desktop().card("1002-67DF").monitor(card(), Connector::Hdmi);
    let plan = pc.resolve(Sequoia, &[]).unwrap();
    assert!(plan.is_consistent());
    assert_eq!(plan.target.release, Sequoia);
    assert_eq!(plan.target.assumed_latest, data().releases[&Sequoia].latest.darwin);
    assert_eq!((&plan.gpu.display, &plan.install_drive), (&card(), &drive_key(2)));
    assert_eq!(plan.gpu.role(&igpu()), Some(GpuRole::HelperNoScreen));
    assert_eq!((plan.disable, plan.not_working), (vec![], vec![]));
    assert_eq!(plan.internet, InternetPlan::Cable { device: pci(3, 0) });
    assert!(!plan.pending_drive_mode_change && !plan.offer.is_offered());
    assert!(plan.decisions.iter().all(|decision| decision.evidence < Evidence::HardwareTested));
}

/// No list has another id for this Lexa card, and it needs one. It must not stop a PC that has other graphics.
#[test]
fn a_card_without_an_id_leaves_the_picture_to_another_device() {
    let pc = desktop().card("1002-6980").monitor(card(), Connector::Hdmi);
    let plan = pc.resolve(Sequoia, &[]).unwrap();
    assert_eq!((&plan.gpu.display, plan.gpu.role(&card())), (&igpu(), Some(GpuRole::Disabled)));
    assert_eq!(plan.gpu.cable_move, Some(CableMove { from: card(), to: igpu() }));
    let listed = desktop().card("1002-699F").resolve(Sequoia, &[]).unwrap();
    assert_eq!(listed.gpu.display, card());
}

/// Navi 22 has only our own driver, which no real card has run yet. So the other device in the PC shows the picture, and
/// the person can choose the card.
#[test]
fn a_card_with_our_test_driver_leaves_the_picture_to_another_one() {
    let alder = Pc::desktop(C::AlderLakeS, "Intel Core i5-12400").igpu("8086-4692").card("1002-73DF");
    let apu = Pc::desktop(C::Cezanne, "AMD Ryzen 7 5700G").igpu("1002-1638").card("1002-73DF");
    let mut chosen = alder.clone();
    chosen.0.chosen_display = Some(card());
    let shows = |release| chosen.assess().release(release).unwrap().gpu_plan.as_ref().unwrap().display.clone();
    assert_eq!((shows(Sequoia), shows(Sonoma)), (card(), igpu()));
    for pc in [alder, apu] {
        let (display, other) = (igpu(), card());
        let report = pc.assess();
        for release in [Monterey, Ventura, Sonoma, Sequoia] {
            let plan = report.release(release).unwrap().gpu_plan.as_ref().unwrap_or_else(|| panic!("{release}"));
            assert_eq!((&plan.display, plan.role(&other)), (&display, Some(GpuRole::Disabled)), "{release}");
        }
    }
}

/// An NVIDIA card with a driver from volunteers beside Intel graphics that simply work: Hackbook takes the safe one,
/// and the person can take the other one.
#[test]
fn the_person_can_choose_the_graphics() {
    let pc = desktop().card("10DE-2503");
    assert_eq!(pc.resolve(Sequoia, &[]).unwrap().gpu.display, igpu());
    let mut chosen = pc.clone();
    chosen.0.chosen_display = Some(card());
    let report = chosen.assess();
    let display = |release| report.release(release).unwrap().gpu_plan.as_ref().unwrap().display.clone();
    assert_eq!(display(Sequoia), card());
    // This version has no driver for the card.
    assert_eq!(display(Monterey), igpu());
    let consents = [Consent::ExperimentalRelease, Consent::LessProtection];
    let plan = chosen.resolve(Sequoia, &consents).unwrap();
    assert_eq!((&plan.gpu.display, plan.gpu.role(&igpu())), (&card(), Some(GpuRole::Disabled)));
    assert!(plan.decisions.iter().any(|decision| decision.reason.as_str() == "compat.decision.displayByUser"));
    // A built-in screen hangs on one device for sure, so a wish changes nothing.
    let mut laptop = Pc::laptop(C::KabyLakeR, "Intel Core i5-8250U").igpu("8086-5917").card("10DE-1D10").panel(igpu());
    laptop.0.chosen_display = Some(card());
    assert_eq!(laptop.resolve(Sequoia, &[]).unwrap().gpu.display, igpu());
}

/// 00 B05: one test per wiring. The roles do not follow the monitor, the cable does.
#[test]
fn b05_every_wiring_has_the_same_roles() {
    let pc = desktop().card("1002-67DF");
    let wirings = [
        (pc.clone(), None),
        (pc.clone().monitor(card(), Connector::Hdmi), None),
        (pc.clone().monitor(igpu(), Connector::Hdmi), Some(CableMove { from: igpu(), to: card() })),
        (
            pc.clone().monitor(card(), Connector::Hdmi).monitor(igpu(), Connector::DisplayPort),
            Some(CableMove { from: igpu(), to: card() }),
        ),
    ];
    for (pc, cable) in wirings {
        let plan = pc.resolve(Sequoia, &[]).unwrap();
        assert_eq!((&plan.gpu.display, &plan.gpu.cable_move), (&card(), &cable));
        assert_eq!(plan.gpu.role(&igpu()), Some(GpuRole::HelperNoScreen));
    }
    // A built-in screen has no cable.
    let laptop = Pc::laptop(C::KabyLakeR, "Intel Core i5-8250U")
        .igpu("8086-5917")
        .card("10DE-1D10")
        .panel(igpu())
        .monitor(card(), Connector::Hdmi);
    let plan = laptop.resolve(Sequoia, &[]).unwrap();
    assert_eq!((&plan.gpu.display, &plan.gpu.cable_move), (&igpu(), &None));
    assert!(has_problem(&laptop.assess(), Sequoia, "compat.release.secondScreenDark"));
}

#[test]
fn a_disabled_device_names_who_switches_it_off() {
    let pc = Pc::laptop(C::KabyLakeR, "Intel Core i5-8250U").igpu("8086-5917").card("10DE-1D10").panel(igpu());
    let plan = pc.resolve(Sequoia, &[]).unwrap();
    assert_eq!(plan.disable.len(), 1);
    assert_eq!((&plan.disable[0].device, plan.disable[0].mandatory), (&card(), true));
    assert_eq!(plan.disable[0].carried_out_by, Carrier::Config);
}

#[test]
fn u14_a_pinned_version_can_be_too_early() {
    let pc = Pc::desktop(C::Vermeer, "AMD Ryzen 5 5600X").card("1002-73FF");
    let pinned = |version| {
        let pinned = Some(version);
        with(&pc, Choices { pinned, ..choices(Monterey, &[Consent::NoSecurityUpdates]) })
    };
    let minimum = MacVersion::new(12, 1, 0);
    assert_eq!(pinned(MacVersion::new(12, 0, 1)), Err(ResolveError::VersionTooEarly { device: card(), minimum }));
    let plan = pinned(minimum).unwrap();
    assert_eq!(plan.target.pinned, Some(minimum));
    let darwin = data().darwin_of(minimum).unwrap();
    assert_eq!((plan.target.first_boot, plan.target.assumed_latest), (darwin, darwin));
    let other = MacVersion::new(13, 1, 0);
    assert_eq!(pinned(other), Err(ResolveError::WrongVersion { release: Monterey, pinned: other }));
}

#[test]
fn u15_each_yes_is_asked_for() {
    let pc = Pc::desktop(C::Haswell, "Intel Core i5-4590").igpu("8086-0412");
    assert_eq!(pc.resolve(Sequoia, &[]), Err(ResolveError::ConsentRequired(Consent::RootPatching)));
    let plan = pc.resolve(Sequoia, &[Consent::RootPatching]).unwrap();
    assert!(plan.needs.contains(&Need::RootPatcher));
    assert_eq!(pc.resolve(Monterey, &[]), Err(ResolveError::ConsentRequired(Consent::NoSecurityUpdates)));
    assert_eq!(pc.resolve(Tahoe, &[]), Err(ResolveError::ConsentRequired(Consent::ExperimentalRelease)));
}

#[test]
fn the_drive_is_never_chosen_for_the_user() {
    let pc = desktop();
    let choose = |install_drive| with(&pc, Choices { install_drive, ..choices(Sequoia, &EVERY_CONSENT) });
    assert_eq!(choose(None), Err(ResolveError::NoDriveChosen));
    assert_eq!(choose(Some(pci(9, 0))), Err(ResolveError::DriveNotUsable { device: pci(9, 0) }));

    let small = desktop().sata(6, "Example 32GB").edit(|p| p.drives[1].bytes = Some(32_000_000_000));
    let wanted = Choices { install_drive: Some(drive_key(6)), ..choices(Sequoia, &EVERY_CONSENT) };
    assert_eq!(with(&small, wanted), Err(ResolveError::DriveNotUsable { device: drive_key(6) }));
}

/// 00 B04: the plan goes on, and the BIOS change comes later.
#[test]
fn b04_the_drive_mode_changes_after_the_build() {
    let pc = desktop().no_drives().behind(2, StorageMode::Vmd, "Example SSD 1TB");
    assert_eq!(pc.resolve(Sequoia, &[]), Err(ResolveError::ConsentRequired(Consent::DriveModeChange)));
    let plan = pc.resolve(Sequoia, &[Consent::DriveModeChange]).unwrap();
    assert!(plan.pending_drive_mode_change);

    // A second drive behind VMD that can't be recognised must not be chosen.
    let pc = desktop().edit(|p| p.drives[0].behind_vmd_or_raid = Tri::No).behind(7, StorageMode::Vmd, "");
    assert!(!pc.resolve(Sequoia, &[]).unwrap().pending_drive_mode_change);
    let hidden = Choices { install_drive: Some(drive_key(7)), ..choices(Sequoia, &EVERY_CONSENT) };
    assert_eq!(with(&pc, hidden), Err(ResolveError::DriveNotIdentified { device: drive_key(7) }));
}

#[test]
fn external_and_risky_drives_need_a_yes() {
    for external in [Tri::Yes, Tri::Unknown] {
        let pc = desktop().edit(|p| p.drives[0].external = external);
        assert_eq!(pc.resolve(Sequoia, &[]), Err(ResolveError::ConsentRequired(Consent::ExternalDrive)));
        assert!(pc.resolve(Sequoia, &[Consent::ExternalDrive]).is_ok());
    }
    // The report asks before the plan does, and never says that the drive is outside.
    let report = desktop().edit(|p| p.drives[0].external = Tri::Unknown).assess();
    let asked = report.consents.iter().find(|request| request.consent == Consent::ExternalDrive).unwrap();
    assert_eq!(asked.devices, [drive_key(2)]);
    assert!(texts::fill(&asked.message).unwrap().body.starts_with("We found no proof"));
    assert!(desktop().assess().consents.iter().all(|request| request.consent != Consent::ExternalDrive));
    // It still counts as a drive for macOS: unknown is not a no.
    assert!(report.blockers.is_empty());

    let pc = desktop().nvme(6, "144D-A808", "Example PM981 512GB");
    let risky = |consents: &[Consent]| {
        with(&pc, Choices { install_drive: Some(drive_key(6)), ..choices(Sequoia, consents) })
    };
    assert_eq!(risky(&[Consent::ExperimentalRelease]), Err(ResolveError::ConsentRequired(Consent::RiskyDrive)));
    assert!(risky(&[Consent::ExperimentalRelease, Consent::RiskyDrive]).unwrap().needs.contains(&Need::NvmeFix));
    // macOS starts the risky drive also when it is not the target.
    assert!(pc.resolve(Sequoia, &[]).unwrap().needs.contains(&Need::NvmeFix));
}

/// 00 B06: only a device that works in the installer counts.
#[test]
fn b06_the_internet_plan_is_about_the_installer() {
    let laptop = |release| {
        let pc = Pc::laptop(C::IceLakeU, "Intel Core i7-1065G7").no_network().wifi("8086-2723").igpu("8086-8A52");
        pc.panel(igpu()).resolve(release, &EVERY_CONSENT).unwrap().internet
    };
    assert_eq!(laptop(Ventura), InternetPlan::WifiInInstaller { device: pci(4, 0) });
    assert_eq!(laptop(Sequoia), InternetPlan::NotSolved);
    // The driver exists for Sonoma, but no source confirms the installer.
    assert_eq!(laptop(Sonoma), InternetPlan::NotSolved);
}

#[test]
fn wifi_alone_never_leads_to_a_changed_system() {
    let plan = desktop().wifi("14E4-43A0").resolve(Sequoia, &[]).unwrap();
    assert!(!plan.needs.contains(&Need::RootPatcher));
    assert_eq!(plan.not_working, [pci(4, 0)]);
    // 00 B11: spare Wi-Fi cards are not switched off.
    assert_eq!(plan.disable, []);
}

#[test]
fn another_display_follows_the_same_rules() {
    let pc = desktop().card("1002-67DF").card_at(5, "10DE-1B80");
    let choose = |gpu| with(&pc, Choices { display: Some(gpu), ..choices(Sequoia, &EVERY_CONSENT) });
    assert_eq!(choose(igpu()).unwrap().gpu.display, igpu());
    assert_eq!(choose(pci(9, 0)), Err(ResolveError::DisplayNotAllowed { device: pci(9, 0) }));
    let laptop = Pc::laptop(C::KabyLakeR, "Intel Core i5-8250U").igpu("8086-5917").card("1002-67DF").panel(igpu());
    let wrong = Choices { display: Some(card()), ..choices(Sequoia, &EVERY_CONSENT) };
    assert_eq!(with(&laptop, wrong), Err(ResolveError::DisplayNotAllowed { device: card() }));
}

#[test]
fn a_report_of_another_pc_is_refused() {
    let report = desktop().card("1002-67DF").assess();
    let answer = resolve(&desktop().0, &report, &choices(Sequoia, &[]), data());
    assert!(matches!(answer, Err(ResolveError::Internal(_))));
}

#[test]
fn impossible_releases_have_no_plan() {
    let pc = Pc::desktop(C::Vermeer, "AMD Ryzen 5 5600X").card("1002-73FF");
    assert_eq!(pc.resolve(BigSur, &EVERY_CONSENT), Err(ResolveError::NotAvailable { release: BigSur }));
    let old = desktop().edit(|p| p.cpu.features.sse4_2 = Tri::No);
    assert_eq!(old.resolve(Sequoia, &EVERY_CONSENT), Err(ResolveError::NotAvailable { release: Sequoia }));
}

#[test]
fn an_external_drive_can_be_the_only_one() {
    let pc = desktop().edit(|p| p.drives[0].external = Tri::Yes);
    let plan = pc.resolve(Sequoia, &[Consent::ExternalDrive]).unwrap();
    assert_eq!(plan.install_drive, drive_key(2));
}

#[test]
fn an_offered_release_stays_offered_in_the_plan() {
    let pc = desktop();
    let report = assess(&pc.0, generous_data()).unwrap();
    assert!(resolve(&pc.0, &report, &choices(Sequoia, &[]), generous_data()).unwrap().offer.is_offered());
}
