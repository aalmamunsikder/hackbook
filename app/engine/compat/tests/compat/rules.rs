//! Single rules: spec 02, section 7.2, and the corrections of 00.

use hackbook_compat::{assess, CompatError};
use hackbook_data::HardwareData;
use hackbook_types::CpuCodename as C;
use hackbook_types::MacRelease::*;
use hackbook_types::*;

use crate::pcs::*;

/// A normal desktop whose drive and network work.
fn desktop() -> Pc {
    Pc::desktop(C::CoffeeLakeS, "Intel Core i5-8400")
}

fn laptop() -> Pc {
    Pc::laptop(C::IceLakeU, "Intel Core i7-1065G7")
}

const NONE: [u8; 0] = [];

#[test]
fn u01_navi_24_without_avx2() {
    let report = Pc::desktop(C::IvyBridge, "Intel Core i5-3570K").no_avx2().card("1002-743F").assess();
    assert_eq!(majors(&report, &card()), NONE);
    assert!(device(&report, &card()).known);
}

#[test]
fn u02_u03_small_intel_graphics() {
    let report = Pc::desktop(C::IvyBridge, "Intel Xeon E3-1225 v2").igpu("8086-015A").assess();
    assert_eq!(majors(&report, &igpu()), NONE);
    let report = Pc::desktop(C::KabyLake, "Intel Core i5-7400").igpu("8086-5902").assess();
    assert_eq!(majors(&report, &igpu()), NONE);
}

#[test]
fn u04_the_same_device_number_at_two_makers() {
    let report = Pc::desktop(C::Broadwell, "Intel Core i5-5675C").igpu("8086-1636").assess();
    assert_eq!(device(&report, &igpu()).support[&HighSierra].rule.as_str(), "02.I9");
    let report = Pc::desktop(C::Renoir, "AMD Ryzen 5 4600G").igpu("1002-1636").assess();
    let support = &device(&report, &igpu()).support;
    assert!(support.values().all(|cell| cell.rule.as_str() == "02.A1") && !support.contains_key(&HighSierra));
}

#[test]
fn u05_u06_vga_needs_a_proof() {
    let pc = Pc::desktop(C::Haswell, "Intel Core i5-4590").igpu("8086-0412");
    let vga = |pc: &Pc| has_problem(&pc.assess(), Monterey, "compat.release.vgaOnly");
    assert!(!vga(&pc));
    let one = pc.clone().monitor(igpu(), Connector::Vga);
    assert!(vga(&one));
    assert_eq!(majors(&one.assess(), &igpu()), majors(&pc.assess(), &igpu()));
    assert!(!vga(&one.monitor(igpu(), Connector::Hdmi)));
}

#[test]
fn u07_vmd_without_any_drive() {
    let mut pc = desktop().no_drives().igpu("8086-3E92");
    pc.0.pci.push(PciFunction::new(pci(0, 14), id("8086-467F")));
    let report = pc.assess();
    assert_eq!(codes(&report), [BlockerCode::IntelVmdOn]);
    assert_eq!(report.outcome, Outcome::NeedsUserFix);
    // The user still sees what would work afterwards.
    assert_eq!((states(&report).as_str(), report.suggested), ("WWWWWWWWX", Some(Sequoia)));
}

#[test]
fn u08_u09_samsung_drives_share_an_id() {
    let good = desktop().no_drives().igpu("8086-3E92").nvme(2, "144D-A808", "Samsung SSD 970 EVO 1TB").assess();
    let support = &device(&good, &drive_key(2)).support;
    assert!(support.len() == 9 && support.values().all(|cell| cell.stability == Stability::Stable));

    let bad = desktop().no_drives().igpu("8086-3E92").nvme(2, "144D-A808", "MZVLB512HAJQ").assess();
    let support = &device(&bad, &drive_key(2)).support;
    for (release, cell) in support {
        assert_eq!(cell.stability, Stability::Experimental);
        let fix = *release != HighSierra;
        assert_eq!((cell.path == SupportPath::InjectedKext, cell.needs.contains(&Need::NvmeFix)), (fix, fix));
    }
    assert_eq!(bad.outcome, Outcome::ExperimentalOnly);
    assert!(has_warning(&bad, "compat.driveRisky"));

    // Neither the name nor the maker of the card tells which one it is. That is not a yes.
    let open = desktop().no_drives().igpu("8086-3E92").nvme(2, "144D-A808", "Example drive").assess();
    assert!(!device(&open, &drive_key(2)).known);
    assert_eq!(open.outcome, Outcome::ExperimentalOnly);
    assert!(has_warning(&open, "compat.driveUnchecked"));
}

#[test]
fn u10_a_bad_second_drive_is_hidden() {
    let report = desktop().igpu("8086-3E92").nvme(5, "1344-5410", "Example 2200S").assess();
    assert!(codes(&report).is_empty() && has_warning(&report, "compat.driveKeptAway"));
    assert_eq!(device(&report, &drive_key(5)).message.key.as_str(), "compat.device.driveKeptAway");
    assert_eq!(states(&report), "WWWWWWWWX");
    let plan = desktop().igpu("8086-3E92").nvme(5, "1344-5410", "Example 2200S").resolve(Sequoia, &EVERY_CONSENT).unwrap();
    let hidden: Vec<_> = plan.disable.iter().map(|r| (r.device.clone(), r.carried_out_by, r.mandatory)).collect();
    assert_eq!(hidden, [(drive_key(5), Carrier::Acpi, true)]);
    // Alone it can't take macOS, and hiding it would help nobody.
    let alone = desktop().no_drives().igpu("8086-3E92").nvme(5, "1344-5410", "Example 2200S").assess();
    assert_eq!(codes(&alone), [BlockerCode::NoUsableDrive]);
}

#[test]
fn a_bad_nvme_controller_counts_even_without_a_drive_entry() {
    let pc = desktop().igpu("8086-3E92").nvme(5, "1344-5410", "Example 2200S").edit(|p| {
        p.drives.retain(|drive| drive.key != drive_key(5));
    });
    assert!(has_warning(&pc.assess(), "compat.driveKeptAway"));
    assert_eq!(pc.resolve(Sequoia, &EVERY_CONSENT).unwrap().disable.len(), 1);
}

#[test]
fn u11_two_equal_cards() {
    let report = desktop().card("1002-67DF").card_at(5, "1002-67DF").assess();
    let graphics = report.devices.iter().filter(|device| device.category == DeviceCategory::Graphics);
    assert_eq!(graphics.count(), 2);
    assert_eq!(role(&report, Sequoia, &card()), Some(GpuRole::Display));
    assert_eq!(role(&report, Sequoia, &pci(5, 0)), Some(GpuRole::Secondary));
}

#[test]
fn u12_u13_the_order_of_the_lists_does_not_matter() {
    let pc = Pc::desktop(C::Cezanne, "AMD Ryzen 5 5600G")
        .wifi("8086-2723")
        .bluetooth(0x8087, 0x0029)
        .nvme(6, "144D-A80A", "Example other SSD")
        .igpu("1002-1638")
        .card("1002-73DF");
    let turned = pc.clone().edit(|p| {
        p.gpus.reverse();
        p.drives.reverse();
        p.storage.reverse();
        p.network.reverse();
        p.pci.reverse();
    });
    assert_eq!(pc.assess(), turned.assess());
}

#[test]
fn u16_the_panel_decides_on_a_laptop() {
    let report = Pc::laptop(C::TigerLakeUp3, "Intel Core i7-1165G7")
        .igpu("8086-9A49")
        .card("1002-67DF")
        .panel(igpu())
        .assess();
    assert_eq!(role(&report, Sequoia, &igpu()), Some(GpuRole::Display));
    assert_eq!(role(&report, Sequoia, &card()), Some(GpuRole::Disabled));
}

#[test]
fn u17_a_good_second_chip_does_not_help_the_panel() {
    let report = laptop().igpu("8086-8A56").card("1002-67DF").panel(igpu()).assess();
    assert_eq!((states(&report).as_str(), report.outcome), ("---------", Outcome::NotPossible));
    assert_eq!(codes(&report), [BlockerCode::LaptopPanelGpuUnsupported]);
}

// --- unknown is never a no and never a yes -------------------------------------------

#[test]
fn a_guess_about_the_panel_is_not_a_no() {
    let report = laptop().igpu("8086-8A56").card("1002-67DF").assess();
    assert_eq!(report.outcome, Outcome::NeedsUserFix);
    assert_eq!(report.blockers[0].message.key.as_str(), "compat.panelNotKnown");
}

#[test]
fn an_unknown_graphics_device_is_not_called_unsupported() {
    let report = desktop().card("1002-FFFE").assess();
    let device = device(&report, &card());
    assert!(!device.known && device.support.is_empty());
    assert_eq!(device.message.key.as_str(), "compat.device.notKnown");
    assert_eq!(report.blockers[0].message.key.as_str(), "compat.gpuNotKnown");
    assert!(report.blockers[0].user_fixable && !codes(&report).contains(&BlockerCode::NoSupportedGpu));
    assert_eq!(report.releases[0].features.graphics, FeatureState::Unknown);
}

#[test]
fn missing_processor_features_ask_for_a_new_scan() {
    let clears: [fn(&mut CpuFeatures); 2] = [|f| f.sse4_2 = Tri::Unknown, |f| f.avx2 = Tri::Unknown];
    for clear in clears {
        let report = desktop().igpu("8086-3E92").edit(|p| clear(&mut p.cpu.features)).assess();
        assert_eq!(codes(&report), [BlockerCode::CpuFeaturesUnknown]);
        assert_eq!((report.outcome, report.suggested), (Outcome::NeedsUserFix, None));
        let cpu = device(&report, &DeviceKey::cpu());
        assert!(!cpu.known && cpu.support.is_empty());
        // Not "impossible", because nothing says so.
        assert_eq!(states(&report), "XXXXXXXXX");
    }
}

#[test]
fn an_empty_scan_says_nothing_about_the_pc() {
    let report = assess(&HardwareProfile::default(), data()).unwrap();
    assert_eq!(report.outcome, Outcome::NeedsUserFix);
    assert_eq!(report.releases.len(), 9);
    assert!(report.blockers.iter().all(|blocker| blocker.user_fixable));
    assert_eq!(
        codes(&report),
        [BlockerCode::CpuFeaturesUnknown, BlockerCode::NoGpuInReport, BlockerCode::NoStorageInReport]
    );
    assert_eq!(report.releases[0].features, FeatureMatrix::default());
}

#[test]
fn a_disguised_pc_is_scanned_again() {
    let report = desktop().igpu("8086-3E92").edit(|p| p.started_through_opencore = Tri::Yes).assess();
    assert_eq!(codes(&report), [BlockerCode::StartedThroughOpenCore]);
    assert_eq!(report.suggested, None);
    let report = desktop().igpu("8086-3E92").edit(|p| p.started_through_opencore = Tri::Unknown).assess();
    assert!(has_warning(&report, "compat.openCoreNotChecked"));
}

#[test]
fn a_missing_part_is_absent_only_after_a_look_at_the_whole_pc() {
    let seen = desktop().igpu("8086-3E92");
    assert_eq!(seen.assess().releases[0].features.bluetooth, FeatureState::Absent);
    let report = assess(&seen.edit(|p| p.pci.clear()).0, data()).unwrap();
    assert_eq!(report.releases[0].features.bluetooth, FeatureState::Unknown);
}

#[test]
fn empty_tables_are_an_error_and_not_a_verdict() {
    let answer = assess(&desktop().0, &HardwareData::default());
    assert_eq!(answer, Err(CompatError::DataMissing { table: "releases" }));
}

// --- corrections of 00 ------------------------------------------------------------------

/// B01: "can macOS run?" and "can we build it?" are two answers.
#[test]
fn b01_nothing_is_offered_without_the_support_list() {
    let pc = desktop().igpu("8086-3E92");
    let report = pc.assess();
    let sequoia = report.release(Sequoia).unwrap();
    assert_eq!(sequoia.status, ReleaseStatus::Works);
    assert!(!sequoia.offer.is_offered() && !sequoia.can_build());
    assert!(has_warning(&report, "compat.notTested"));

    let report = assess(&pc.0, generous_data()).unwrap();
    assert!(report.release(Sequoia).unwrap().can_build());
    // An offered release that is not possible still can't be built.
    let report = assess(&desktop().card("1002-743F").0, generous_data()).unwrap();
    assert!(report.releases.iter().all(|verdict| !verdict.can_build()));
}

/// C14: an offered release wins over a better one that nobody can build.
#[test]
fn c14_the_newest_offered_release_is_suggested() {
    let pc = desktop().igpu("8086-3E92");
    let mut data = generous_data().clone();
    data.support.rows.retain(|row| [Monterey, Ventura].contains(&row.release));
    let report = assess(&pc.0, &data).unwrap();
    assert_eq!(report.suggested, Some(Ventura));
    assert!(report.suggestion_reasons.iter().any(|key| key.as_str() == "compat.reason.offered"));
}

/// B03 and the owner: Tahoe is experimental, whatever the hardware.
#[test]
fn b03_tahoe_is_experimental() {
    let report = desktop().igpu("8086-3E92").assess();
    let tahoe = report.release(Tahoe).unwrap();
    assert_eq!((tahoe.status, tahoe.features.audio), (ReleaseStatus::Experimental, FeatureState::Experimental));
    assert!(has_problem(&report, Tahoe, "compat.release.tahoeSound"));
}

/// B04: a drive behind VMD does not stop the user if it can be recognised later.
#[test]
fn b04_only_an_unreadable_hidden_drive_is_a_blocker() {
    let pc = desktop().no_drives().igpu("8086-3E92").behind(2, StorageMode::RaidRst, "Example SSD 1TB");
    let report = pc.assess();
    assert_eq!((codes(&report), report.outcome), (vec![], Outcome::Ready));
    assert!(has_warning(&report, "compat.driveHidden"));
    assert!(report.consents.iter().any(|request| request.consent == Consent::DriveModeChange));

    let report = pc.edit(|p| p.drives[0].bytes = None).assess();
    assert_eq!((codes(&report), report.outcome), (vec![BlockerCode::IntelRaidOn], Outcome::NeedsUserFix));

    // Another good drive is outside the RAID, so its setting does not matter.
    let report = desktop().igpu("8086-3E92").behind(7, StorageMode::Vmd, "").assess();
    assert_eq!((codes(&report), report.outcome), (vec![], Outcome::Ready));
}

/// B06: the installer and the finished macOS are two facts.
#[test]
fn b06_intel_wifi_does_not_help_the_installer_on_sequoia() {
    let report = laptop().no_network().wifi("8086-2723").igpu("8086-8A52").panel(igpu()).assess();
    let wifi = &device(&report, &pci(4, 0)).network;
    assert_eq!((wifi[&Sequoia].works_in_installer, wifi[&Sequoia].works_in_macos), (Tri::No, Tri::Yes));
    assert_eq!(wifi[&Ventura].works_in_installer, Tri::Yes);
    assert!(has_problem(&report, Sequoia, "compat.release.noInternetInInstaller"));
    assert!(!has_problem(&report, Ventura, "compat.release.noInternetInInstaller"));

    // Intel X550 has no driver before Catalina.
    let report = desktop().cable("8086-1563").igpu("8086-3E92").assess();
    assert!(has_problem(&report, Mojave, "compat.release.noInternet"));
    assert!(!has_problem(&report, Sequoia, "compat.release.noInternet"));
}

/// C15: the size limit.
#[test]
fn c15_small_drives() {
    let with = |bytes| desktop().igpu("8086-3E92").edit(|p| p.drives[0].bytes = bytes).assess();
    let small = with(Some(59_999_999_999));
    assert_eq!((codes(&small), small.outcome), (vec![BlockerCode::DriveTooSmall], Outcome::NotPossible));
    let tight = with(Some(64_000_000_000));
    assert!(tight.blockers.is_empty() && has_warning(&tight, "compat.driveTight"));
    let open = with(None);
    assert!(open.blockers.is_empty() && has_warning(&open, "compat.driveSizeNotKnown"));
}

#[test]
fn external_drives_do_not_count_by_themselves() {
    let report = desktop().igpu("8086-3E92").edit(|p| p.drives[0].external = Tri::Yes).assess();
    assert_eq!(codes(&report), [BlockerCode::NoUsableDrive]);
    assert_eq!(report.blockers[0].message.key.as_str(), "compat.noInternalDrive");
}

/// 4.2, D1.
#[test]
fn emmc_and_cards_are_no_drives_for_macos() {
    for mode in [StorageMode::Emmc, StorageMode::SdCard] {
        let report = desktop().no_drives().igpu("8086-3E92").behind(2, mode, "Example eMMC").assess();
        assert_eq!(codes(&report), [BlockerCode::NoUsableDrive]);
    }
}

#[test]
fn no_message_claims_a_test() {
    let report = desktop().igpu("8086-3E92").card("1002-67DF").assess();
    assert!(report.releases.iter().all(|verdict| verdict.evidence < Evidence::HardwareTested));
    let cells = report.devices.iter().flat_map(|device| device.support.values());
    assert!(cells.into_iter().all(|cell| cell.evidence < Evidence::HardwareTested));
}
