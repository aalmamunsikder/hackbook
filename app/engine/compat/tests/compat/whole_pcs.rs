//! Spec 02, section 7.1. Where 00 or the owner changed a rule, the test has the new result
//! and says which rule it is:
//!
//! - Tahoe is experimental everywhere (owner, 00 section 10), so no row ends in `W`.
//! - The missing internet does not change the suggestion (00 C14): T13.
//! - The PC711 drive is not supported (00 B12): T15.
//! - Skylake graphics from Ventura up are untried (00 C11): T18.
//! - Graphics that hang on a driver from volunteers are an experiment in every version: T8, T20.

use hackbook_types::CpuCodename as C;
use hackbook_types::MacRelease::*;
use hackbook_types::*;

use crate::pcs::*;

fn check(name: &str, pc: &Pc, expected: &str, suggested: Option<MacRelease>, outcome: Outcome) -> CompatReport {
    let report = pc.assess();
    assert_eq!(states(&report), expected, "{name}");
    assert_eq!(report.suggested, suggested, "{name}");
    assert_eq!(report.outcome, outcome, "{name}");
    report
}

#[test]
fn t01_coffee_lake_desktop_with_a_radeon() {
    let pc = Pc::desktop(C::CoffeeLakeS, "Intel Core i7-8700K")
        .cable("8086-15B8")
        .wifi("14E4-43A0")
        .igpu("8086-3E92")
        .card("1002-67DF")
        .monitor(card(), Connector::DisplayPort);
    let report = check("T1", &pc, "WWWWWWWWX", Some(Sequoia), Outcome::Ready);
    for release in MacRelease::ALL {
        assert_eq!(role(&report, release, &card()), Some(GpuRole::Display));
        assert_eq!(role(&report, release, &igpu()), Some(GpuRole::HelperNoScreen));
        assert_eq!(has_problem(&report, release, "compat.release.wifiRemoved"), release >= Sonoma, "{release}");
    }
    assert_eq!(report.blockers, []);
}

#[test]
fn t02_laptop_with_a_second_graphics_chip() {
    let pc = Pc::laptop(C::KabyLakeR, "Intel Core i5-8250U")
        .wifi("8086-24FD")
        .bluetooth(0x8087, 0x0a2b)
        .igpu("8086-5917")
        .card("10DE-1D10")
        .panel(igpu());
    let report = check("T2", &pc, "WWWWWWWWX", Some(Sequoia), Outcome::Ready);
    for release in MacRelease::ALL {
        assert_eq!(role(&report, release, &card()), Some(GpuRole::Disabled), "{release}");
        assert_eq!(report.release(release).unwrap().features.bluetooth, FeatureState::Good);
    }
    assert_eq!(device(&report, &card()).message.key.as_str(), "compat.device.graphicsOff");
}

#[test]
fn t03_haswell_graphics_only() {
    let pc = Pc::desktop(C::Haswell, "Intel Core i5-4590").igpu("8086-0412");
    let report = check("T3", &pc, "WWWWWSSSX", Some(Monterey), Outcome::Ready);
    assert!(has_warning(&report, "compat.suggestionHasNoUpdates"));
    assert!(has_warning(&report, "compat.newerPossible"));
}

#[test]
fn t04_ivy_bridge_without_avx2() {
    let pc = Pc::desktop(C::IvyBridge, "Intel Core i5-3570K").no_avx2().card("1002-67DF").igpu("8086-0162");
    let report = check("T4", &pc, "WWWWWXXXX", Some(Monterey), Outcome::Ready);
    assert_eq!(role(&report, Monterey, &igpu()), Some(GpuRole::Disabled));
    assert_eq!(role(&report, BigSur, &igpu()), Some(GpuRole::HelperNoScreen));
    assert!(has_problem(&report, Ventura, "compat.release.oldProcessor"));
}

#[test]
fn t05_ryzen_with_navi_23() {
    let pc = Pc::desktop(C::Vermeer, "AMD Ryzen 5 5600X").card("1002-73FF");
    let report = check("T5", &pc, "----WWWWX", Some(Sequoia), Outcome::Ready);
    let cell = &device(&report, &card()).support[&Monterey];
    assert_eq!(cell.minimum, Some(MacVersion::new(12, 1, 0)));
    assert!(has_problem(&report, Tahoe, "compat.release.tahoeAmd"));
    assert!(has_problem(&report, Tahoe, "compat.release.tahoeProcessor"));
}

#[test]
fn t06_navi_24_has_only_our_test_driver() {
    let pc = Pc::desktop(C::Vermeer, "AMD Ryzen 5 5600X").card("1002-743F");
    check("T6", &pc, "-------X-", Some(Sequoia), Outcome::ExperimentalOnly);
    let report = check("T6", &pc.no_avx2(), "---------", None, Outcome::NotPossible);
    assert_eq!(codes(&report), [BlockerCode::NoSupportedGpu]);
}

#[test]
fn t07_alder_lake_graphics_only() {
    let pc = Pc::desktop(C::AlderLakeS, "Intel Core i5-12400").igpu("8086-4692");
    check("T7", &pc, "---XXXXXX", Some(Sequoia), Outcome::ExperimentalOnly);
}

#[test]
fn t08_ryzen_apu_with_navi_22() {
    let pc = Pc::desktop(C::Cezanne, "AMD Ryzen 5 5600G")
        .edit(|p| p.cpu.segment = Fact::inferred(CpuSegment::Desktop, "sku"))
        .igpu("1002-1638")
        .card("1002-73DF")
        .monitor(card(), Connector::Hdmi);
    // Our driver for the card is only a test, so the graphics in the processor take over everywhere.
    let report = check("T8", &pc, "--XXXXXXX", Some(Sonoma), Outcome::ExperimentalOnly);
    for release in [Catalina, BigSur, Monterey, Sequoia, Tahoe] {
        let plan = report.release(release).unwrap().gpu_plan.clone().unwrap();
        assert_eq!((plan.display.clone(), plan.role(&card())), (igpu(), Some(GpuRole::Disabled)));
        assert_eq!(plan.cable_move, Some(CableMove { from: card(), to: igpu() }));
        assert!(has_problem(&report, release, "compat.release.cableMove"));
    }
    assert!(report.offered().next().is_none());
}

#[test]
fn t09_new_nvidia_card_only() {
    let pc = Pc::desktop(C::Vermeer, "AMD Ryzen 7 5800X").card("10DE-2503");
    let report = check("T9", &pc, "-------XX", Some(Sequoia), Outcome::ExperimentalOnly);
    let cell = &device(&report, &card()).support[&Sequoia];
    assert_eq!(cell.minimum, Some(MacVersion::new(15, 5, 0)));
}

#[test]
fn t10_pascal_card_only() {
    let pc = Pc::desktop(C::Vermeer, "AMD Ryzen 7 5800X").card("10DE-1B80");
    let report = check("T10", &pc, "S--SSSSSX", Some(HighSierra), Outcome::Ready);
    assert!(has_warning(&report, "compat.suggestionHasNoUpdates"));
    assert!(has_problem(&report, Sequoia, "compat.release.slowGraphics"));
}

#[test]
fn t11_ice_lake_laptop() {
    let pc = Pc::laptop(C::IceLakeU, "Intel Core i7-1065G7").wifi("8086-2723").igpu("8086-8A52").panel(igpu());
    let report = check("T11", &pc, "--WWWWWWX", Some(Sequoia), Outcome::Ready);
    let cell = &device(&report, &igpu()).support[&Catalina];
    assert_eq!(cell.minimum, Some(MacVersion::new(10, 15, 4)));
}

#[test]
fn t12_ice_lake_with_the_small_graphics() {
    // Under the id of the larger graphics. OpCore Simplify does the same, and not everybody succeeded.
    let pc = Pc::laptop(C::IceLakeU, "Intel Core i3-1005G1").igpu("8086-8A56").panel(igpu());
    check("T12", &pc, "--XXXXXXX", Some(Sequoia), Outcome::ExperimentalOnly);
    let pc = Pc::laptop(C::KabyLakeR, "Intel Core i3-8130U").igpu("8086-5906").panel(igpu());
    let report = check("T12", &pc, "---------", None, Outcome::NotPossible);
    assert_eq!(codes(&report), [BlockerCode::NoSupportedGpu]);
    assert_eq!(report.blockers[0].message.key.as_str(), "compat.noSupportedGpuBuiltIn");
}

#[test]
fn t13_laptop_with_broadcom_wifi_only() {
    let pc = Pc::laptop(C::CoffeeLakeU, "Intel Core i7-8565U")
        .no_network()
        .wifi("14E4-43BA")
        .igpu("8086-3EA0")
        .panel(igpu());
    // Spec 02 had Ventura here. 00 C14: suggest the best release and solve the internet apart from it.
    let report = check("T13", &pc, "WWWWWWWWX", Some(Sequoia), Outcome::Ready);
    assert!(has_problem(&report, Sequoia, "compat.release.noInternet"));
    assert!(has_problem(&report, Sequoia, "compat.release.wifiRemoved"));
    assert!(!has_problem(&report, Ventura, "compat.release.noInternet"));
    assert_eq!(report.release(Sequoia).unwrap().features.wifi, FeatureState::ExtraSteps);
}

#[test]
fn t14_laptop_with_atheros_wifi_only() {
    let pc = Pc::laptop(C::CoffeeLakeH, "Intel Core i7-8750H")
        .no_network()
        .wifi("168C-002B")
        .igpu("8086-3E9B")
        .panel(igpu());
    let report = check("T14", &pc, "WWWWWWWWX", Some(Sequoia), Outcome::Ready);
    assert!(has_problem(&report, Sequoia, "compat.release.noInternet"));
    assert!(!has_problem(&report, HighSierra, "compat.release.noInternet"));
}

#[test]
fn t15_the_pc711_drive_gets_a_driver() {
    let pc = Pc::laptop(C::WhiskeyLakeU, "Intel Core i5-8265U")
        .no_drives()
        .nvme(2, "1C5C-174A", "Example PC711 512GB")
        .wifi("8086-2723")
        .igpu("8086-3EA0")
        .panel(igpu());
    // Its driver starts with Big Sur, and nobody can promise that it helps.
    let report = check("T15", &pc, "---XXXXXX", Some(Sequoia), Outcome::ExperimentalOnly);
    assert!(codes(&report).is_empty());
}

#[test]
fn t16_only_a_drive_that_crashes_macos() {
    let pc = Pc::desktop(C::CoffeeLakeS, "Intel Core i5-8400")
        .no_drives()
        .nvme(2, "1344-5410", "Example 2200S")
        .igpu("8086-3E92");
    let report = check("T16", &pc, "---------", None, Outcome::NotPossible);
    assert_eq!(codes(&report), [BlockerCode::NoUsableDrive]);
    assert!(!report.blockers[0].user_fixable);
}

#[test]
fn t17_no_sse42() {
    let pc = Pc::desktop(C::Unknown, "AMD Phenom II X4 965").card("1002-67DF").edit(|p| {
        p.cpu.vendor = Fact::measured(CpuVendor::Amd, "test");
        p.cpu.features = CpuFeatures { x86_64: Tri::Yes, sse4a: Tri::Yes, sse4_2: Tri::No, ..Default::default() };
    });
    let report = check("T17", &pc, "---------", None, Outcome::NotPossible);
    assert_eq!(codes(&report), [BlockerCode::CpuTooOld]);
}

/// The last Core 2 processors: only High Sierra, and only in a PC that can start our files at all.
#[test]
fn a_core_2_with_sse41() {
    let pc = |boot, sse4_1| {
        Pc::desktop(C::Penryn, "Intel Core 2 Quad Q9550").card("1002-67DF").edit(|p| {
            p.cpu.features = CpuFeatures { x86_64: Tri::Yes, sse4_1, sse4_2: Tri::No, avx2: Tri::No, ..Default::default() };
            p.firmware.boot_mode = Fact::measured(boot, "test");
        })
    };
    check("Core 2", &pc(BootMode::Uefi, Tri::Yes), "X--------", Some(HighSierra), Outcome::ExperimentalOnly);
    for old in [pc(BootMode::Legacy, Tri::Yes), pc(BootMode::Unknown, Tri::Yes), pc(BootMode::Uefi, Tri::No)] {
        let report = check("older Core 2", &old, "---------", None, Outcome::NotPossible);
        assert!(codes(&report).contains(&BlockerCode::CpuTooOld));
    }
}

#[test]
fn t18_skylake_graphics_only() {
    let pc = Pc::desktop(C::Skylake, "Intel Core i5-6500").igpu("8086-1912");
    // Spec 02 had Sequoia here. 00 C11: untried from Ventura up, so offer Monterey and say
    // that it gets no updates.
    let report = check("T18", &pc, "WWWWWXXXX", Some(Monterey), Outcome::Ready);
    assert!(has_warning(&report, "compat.suggestionHasNoUpdates"));
    let support = &device(&report, &igpu()).support;
    for (release, cell) in support {
        assert_eq!(cell.needs.contains(&Need::KabyLakeIdentity), *release >= Ventura, "{release}");
    }
}

#[test]
fn t19_ivy_bridge_laptop() {
    let pc = Pc::laptop(C::IvyBridge, "Intel Core i5-3320M").no_avx2().igpu("8086-0166").panel(igpu());
    let report = check("T19", &pc, "WWWWSXXXX", Some(BigSur), Outcome::Ready);
    assert!(has_warning(&report, "compat.suggestionHasNoUpdates"));
}

#[test]
fn t20_ryzen_apu_only() {
    let pc = Pc::desktop(C::Cezanne, "AMD Ryzen 7 5700G").igpu("1002-1638");
    check("T20", &pc, "--XXXXXXX", Some(Sonoma), Outcome::ExperimentalOnly);
}

#[test]
fn t21_pentium_graphics() {
    let pc = Pc::desktop(C::KabyLake, "Intel Pentium G4560").igpu("8086-5902");
    let report = check("T21", &pc, "---------", None, Outcome::NotPossible);
    assert_eq!(codes(&report), [BlockerCode::NoSupportedGpu]);
}

#[test]
fn t22_the_id_wins_over_the_name() {
    let pc = Pc::desktop(C::CoffeeLakeS, "Intel Core i5-9400F").card("1002-6FDF").edit(|p| {
        p.gpus[0].codename = Fact::imported("Polaris 20".into(), "test");
        p.gpus[0].family = Fact::imported(GpuFamily::Polaris10, "test");
    });
    let report = check("T22", &pc, "---------", None, Outcome::NotPossible);
    assert_eq!(codes(&report), [BlockerCode::NoSupportedGpu]);
}

#[test]
fn t23_raptor_lake_with_navi_21() {
    let pc = Pc::desktop(C::RaptorLakeS, "Intel Core i9-14900K").igpu("8086-A780").card("1002-73BF");
    let report = check("T23", &pc, "---WWWWWX", Some(Sequoia), Outcome::Ready);
    for release in [BigSur, Sequoia, Tahoe] {
        assert_eq!(role(&report, release, &igpu()), Some(GpuRole::Disabled));
    }
    // Only the reference says that Raptor Lake works, and the report must not hide that.
    assert_eq!(report.release(Sequoia).unwrap().evidence, Evidence::ReferenceOnly);
}

#[test]
fn t24_sandy_bridge_with_kepler() {
    let pc = Pc::desktop(C::SandyBridge, "Intel Core i7-2600").no_avx2().igpu("8086-0102").card("10DE-1180");
    let report = check("T24", &pc, "WWWWSXXXX", Some(BigSur), Outcome::Ready);
    for release in MacRelease::ALL {
        assert_eq!(role(&report, release, &igpu()), Some(GpuRole::Disabled));
    }
}

/// An ASUS laptop that Hackbook 1.3 refused: only the graphics inside the Ryzen, Wi-Fi by MediaTek and no socket for a
/// cable. The graphics work with a driver from volunteers, the Wi-Fi in no version.
#[test]
fn a_ryzen_laptop_with_nothing_but_its_own_graphics() {
    let pc = Pc::laptop(C::BarceloR, "AMD Ryzen 7 7730U with Radeon Graphics").igpu("1002-15E7").panel(igpu());
    let report = pc.no_network().wifi("14C3-7902").assess();
    assert_eq!(majors(&report, &igpu()), (19..=25).collect::<Vec<_>>());
    for release in [Catalina, BigSur, Monterey, Ventura, Sonoma, Sequoia, Tahoe] {
        assert_eq!(report.release(release).unwrap().status, ReleaseStatus::Experimental, "{release:?}");
        assert!(has_problem(&report, release, "compat.release.communityGraphics"), "{release:?}");
    }
    for release in [HighSierra, Mojave] {
        assert_eq!(report.release(release).unwrap().status, ReleaseStatus::NotPossible);
    }
    assert_eq!(report.suggested, Some(Sonoma));
    let wifi = report.devices.iter().find(|one| one.category == DeviceCategory::WiFi).unwrap();
    assert!(majors(&report, &wifi.device).is_empty(), "{wifi:?}");
}
