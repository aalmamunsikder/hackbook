//! Single rules, the user's choices and the messages.

use super::*;
use MacRelease::*;

#[test]
fn other_processors() {
    let pc = |brand: &str, codename, release| Pc::new(FormFactor::Desktop, brand, codename, release);
    let xeon = pc("Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz", CpuCodename::BroadwellE, Ventura).plan();
    assert!(has(&xeon, "CpuTscSync") && has(&xeon, "RestrictEvents"));
    // Never for AMD, whatever the platform.
    let amd = pc("AMD Ryzen Threadripper 3970X 32-Core Processor", CpuCodename::CastlePeak, Ventura).plan();
    assert!(!has(&amd, "CpuTscSync") && !has(&amd, "SMCProcessor") && !has(&amd, "SMCSuperIO"));
    // Without the register that the kext needs, it is left out from macOS 12 on.
    let old = "Intel(R) Core(TM) i7-3930K CPU @ 3.20GHz";
    assert!(has(&pc(old, CpuCodename::SandyBridgeE, BigSur).plan(), "CpuTscSync"));
    assert!(!has(&pc(old, CpuCodename::SandyBridgeE, Monterey).plan(), "CpuTscSync"));

    let mut two = Pc::desktop(Catalina);
    two.profile.cpu.topology.packages = Fact::measured(2, "test");
    assert_eq!(find(&two.plan(), "AppleMCEReporterDisabler").kernel, range("19.0.0", ""));
}

/// Seen on one ASUS laptop with Ice Lake, and the reference adds such a driver on every ASUS laptop.
#[test]
fn an_asus_laptop_gets_a_clock_driver() {
    let brand = "Intel(R) Core(TM) i5-1035G1 CPU @ 1.00GHz";
    let pc = |form, maker: &str, codename, release| Pc::new(form, brand, codename, release).board(maker, "Example").plan();
    let (asus, laptop) = ("ASUSTeK COMPUTER INC.", FormFactor::Laptop);
    for codename in [CpuCodename::IceLakeU, CpuCodename::KabyLakeR, CpuCodename::HaswellUlt] {
        let plan = pc(laptop, asus, codename, Ventura);
        assert!(has(&plan, "CpuTscSync") && !has(&plan, "ForgedInvariant"), "{codename:?}");
        assert_eq!(find(&plan, "CpuTscSync").evidence, Evidence::Uncertain);
    }
    // Processors without the register get the other driver, but never both.
    for (release, driver, other) in [(BigSur, "CpuTscSync", "ForgedInvariant"), (Monterey, "ForgedInvariant", "CpuTscSync")] {
        let plan = pc(laptop, asus, CpuCodename::IvyBridge, release);
        assert!(has(&plan, driver) && !has(&plan, other), "{release:?}");
    }
    let old_big = pc(FormFactor::Desktop, "Example", CpuCodename::SandyBridgeE, Monterey);
    assert!(has(&old_big, "ForgedInvariant"));
    for plan in [pc(laptop, "LENOVO", CpuCodename::IceLakeU, Ventura), pc(FormFactor::Desktop, asus, CpuCodename::IceLakeU, Ventura)] {
        assert!(!has(&plan, "CpuTscSync") && !has(&plan, "ForgedInvariant"));
    }
}

/// The driver of the pretended port is there only together with our table.
#[test]
fn a_pretended_port_and_a_reader_in_the_tables_get_their_drivers() {
    let mut pc = Pc::laptop(Ventura);
    assert!(!has(&pc.plan(), "NullEthernet") && !has(&pc.plan(), "NativeTouchID"));
    pc.acpi.pretend_network = true;
    pc.acpi.fingerprint_reader = true;
    assert!(has(&pc.plan(), "NullEthernet") && !has(&pc.plan(), "NativeTouchID"));
    // This one also needs a program in macOS, so the person decides.
    pc.choices.add.insert(kext("NativeTouchID"));
    assert!(has(&pc.plan(), "NativeTouchID"));
}

/// 00, C03: the kext is there whenever `config` writes a name, on every macOS. The rule
/// itself is tested in `hackbook-types`.
#[test]
fn processor_names_that_macos_does_not_know() {
    for codename in CpuCodename::ALL.iter().copied().filter(|codename| codename.is_known()) {
        for brand in ["Intel(R) Core(TM) i7-1234", "Intel(R) Xeon(R) E5-1234"] {
            // Big Sur, because from Sonoma on everybody gets the kext.
            let pc = Pc::new(FormFactor::Desktop, brand, codename, BigSur);
            assert_eq!(has(&pc.plan(), "RestrictEvents"), needs_processor_name(&pc.profile.cpu), "{codename:?} {brand}");
        }
    }
    let tiger = Pc::new(FormFactor::Laptop, "11th Gen Intel(R) Core(TM) i7-1165G7 @ 2.80GHz", CpuCodename::TigerLakeUp3, BigSur);
    assert!(has(&tiger.plan(), "RestrictEvents"));
    assert!(!has(&Pc::desktop(BigSur).plan(), "RestrictEvents"));
}

/// `config` writes the word that keeps macOS 13.3 and newer from crashing, and the kext has to be there for it.
#[test]
fn processors_that_macos_takes_for_newer_ones() {
    let has_events = |brand: &str, codename, release| {
        let mut pc = Pc::new(FormFactor::Desktop, brand, codename, release);
        pc.profile.cpu.features.avx2 = Tri::No;
        has(&pc.plan(), "RestrictEvents")
    };
    let ivy = "Intel(R) Core(TM) i7-3770 CPU @ 3.40GHz";
    assert!(has_events(ivy, CpuCodename::IvyBridge, Ventura) && has_events(ivy, CpuCodename::IvyBridgeE, Ventura));
    assert!(!has_events(ivy, CpuCodename::IvyBridge, Monterey) && !has_events(ivy, CpuCodename::SandyBridge, Ventura));
}

#[test]
fn unknown_facts_take_the_safe_side() {
    // 00, C13: only a clear "no" leaves ECEnabler out.
    let mut pc = Pc::laptop(Ventura);
    assert!(!has(&pc.plan(), "ECEnabler"));
    pc.acpi.ec_has_wide_fields = Tri::Unknown;
    assert_eq!(find(&pc.plan(), "ECEnabler").evidence, Evidence::Uncertain);
    // A PC of unknown shape gets the keyboard driver.
    pc.profile.form_factor = Fact::default();
    assert!(has(&pc.plan(), "VoodooPS2Controller"));
    pc.profile.has_battery = Tri::No;
    assert!(!has(&pc.plan(), "VoodooPS2Controller"));
    // Polling, unless the touchpad's interrupt is known to work.
    let mut pc = Pc::laptop(Ventura).touchpad("ELAN0001", Bus::I2c, Tri::Unknown);
    assert_eq!(arguments(&pc.plan()), ["-vi2c-force-polling"]);
    pc.acpi.gpio_trackpad_ready = Tri::Yes;
    assert!(arguments(&pc.plan()).is_empty());
}

#[test]
fn a_kext_knows_its_devices_from_the_catalogue() {
    // 00, B07: the other Intel driver is chosen before any download.
    let mut pc = Pc::desktop(Ventura).net(2, NetKind::Ethernet, "8086-0D4D");
    let set = |pc: &mut Pc, name: &str, ids: &str| {
        let meta = pc.catalogue.bundles.iter_mut().find(|b| b.path.as_str() == format!("{name}.kext")).unwrap();
        meta.pci = ids.split(' ').map(|id| id.parse().unwrap()).collect();
    };
    set(&mut pc, "IntelMausi", "0x15bb8086");
    set(&mut pc, "IntelMausiEthernet", "0x0d4d8086 0x15bb8086");
    let plan = pc.plan();
    assert!(!has(&plan, "IntelMausi") && has(&plan, "IntelMausiEthernet"));
    // Neither knows it: no kext, and the user is told.
    set(&mut pc, "IntelMausiEthernet", "0x15bb8086");
    let plan = pc.plan();
    assert!(!has(&plan, "IntelMausi") && !has(&plan, "IntelMausiEthernet"));
    assert_eq!(notices(&plan), ["netNoDriver", "netNone", "usbNotMapped"]);
}

#[test]
fn network_messages() {
    let pc = |release, id| Pc::desktop(release).net(2, NetKind::Ethernet, id);
    // Known, but without a driver in this version or on this macOS.
    for (release, id) in [(Ventura, "1D6A-07B1"), (BigSur, "8086-1539"), (HighSierra, "10EC-8168")] {
        assert_eq!(notices(&pc(release, id).plan()), ["netNoDriver", "netNone", "usbNotMapped"], "{id}");
    }
    // Not in any table: we don't know, and we don't say "no".
    assert_eq!(notices(&pc(Ventura, "1234-5678").plan()), ["netUnsure", "netUnknown", "usbNotMapped"]);
    // Atheros has Apple's driver in High Sierra only.
    let atheros = |release| Pc::desktop(release).net(3, NetKind::WiFi, "168C-002B").plan();
    assert_eq!(notices(&atheros(HighSierra)), ["usbNotMapped"]);
    assert!(notices(&atheros(Mojave)).contains(&"netNone"));

    // The installer must be able to use the device that the plan names.
    let mut bad = pc(BigSur, "8086-1539");
    bad.plan.internet = InternetPlan::Cable { device: key("pci:0000:02:00.0") };
    let plan = bad.plan();
    assert_eq!(plan.notices[0].key.as_str(), "kexts.internetNoDriver");
    assert_eq!(plan.notices[0].severity, Severity::Blocker);
    bad.plan.target = MacTarget::whole(Monterey, DarwinVersion::new(21, 6, 0));
    assert_eq!(notices(&bad.plan()), ["cableOnlyUnstable", "usbNotMapped"]);
}

/// The last page must not say the same card's limits three times.
#[test]
fn an_intel_wifi_card_has_one_note() {
    let notes_of = |card: &str, release, cable: Option<&str>| -> Vec<(String, Severity)> {
        let mut pc = Pc::laptop(release).net(3, NetKind::WiFi, card);
        if let Some(id) = cable {
            pc = pc.net(4, NetKind::Ethernet, id);
        }
        let plan = pc.plan();
        let about = plan.notices.iter().filter(|n| n.args.get("device").is_some_and(|name| name.contains(card)));
        about.map(|n| (n.key.to_string(), n.severity)).collect()
    };
    let notes = |release, cable| notes_of("8086-02F0", release, cable);
    let one = |key: &str, severity| vec![(format!("kexts.{key}"), severity)];
    assert_eq!(notes(Catalina, None), one("wifiAfterwards", Severity::Warning));
    assert_eq!(notes(Ventura, None), one("airdropNo", Severity::Info));
    assert_eq!(notes(Sonoma, None), one("wifiSonoma", Severity::Info));
    assert_eq!(notes(Sequoia, None), one("wifiAfterwards", Severity::Warning));
    assert_eq!(notes(Sequoia, Some("10EC-8168")), one("wifiAfterwards", Severity::Info));
    // A socket without a driver is no help.
    assert_eq!(notes(Sequoia, Some("10EC-8137")), one("wifiAfterwards", Severity::Warning));
    assert_eq!(notes(Tahoe, None), one("wifiAfterwards", Severity::Warning));
    assert_eq!(notes_of("8086-24FD", Tahoe, None), one("wifiMaybeAfterwards", Severity::Warning));
}

/// Nothing works in the installer, so the person needs an adapter, and a cable is no help.
#[test]
fn a_pc_without_internet_in_the_installer_is_told_before() {
    let told = |release, cable: Option<&str>| {
        let mut pc = Pc::laptop(release).net(3, NetKind::WiFi, "8086-02F0");
        if let Some(id) = cable {
            pc = pc.net(4, NetKind::Ethernet, id);
        }
        notices(&pc.plan()).contains(&"netNoneInstalling")
    };
    assert!(told(Sequoia, None) && told(Sequoia, Some("10EC-8137")));
    assert!(!told(Sequoia, Some("10EC-8168")) && !told(Ventura, None));
    // Nobody knows about Wi-Fi in the installer of Sonoma, and that has a note of its own.
    assert!(!told(Sonoma, None));
}

/// High Sierra takes the older build of the driver, and that one does not know the newest chip.
#[test]
fn the_realtek_cable_in_high_sierra() {
    let data = hackbook_data::HardwareData::bundled().unwrap();
    let works = |id: &str, release: MacRelease| {
        let facts = &data.network_row(HwId::Pci(pci(id))).unwrap().releases[&release];
        (facts.driver.as_deref() == Some("RealtekRTL8111"), facts.support.works_in_installer)
    };
    assert_eq!((works("10EC-8168", HighSierra), works("10EC-8168", Mojave)), ((true, Tri::Yes), (true, Tri::Yes)));
    assert_eq!((works("10EC-2502", HighSierra), works("10EC-2502", Mojave)), ((false, Tri::No), (true, Tri::Yes)));
}

/// AppleIGB can lose its connection, and more depends on it if nothing else gets online.
#[test]
fn an_unstable_cable_driver_is_told() {
    let severity = |pc: &Pc| {
        let plan = pc.plan();
        assert!(has(&plan, "AppleIGB"));
        let mut about = plan.notices.into_iter().filter(|n| n.key.as_str().starts_with("kexts.cable"));
        let note = about.next().unwrap();
        assert!(about.next().is_none() && note.args["device"].contains("8086-1539"));
        (note.key.to_string(), note.severity)
    };
    let alone = Pc::desktop(Sonoma).net(2, NetKind::Ethernet, "8086-1539");
    assert_eq!(severity(&alone), ("kexts.cableOnlyUnstable".into(), Severity::Warning));
    let mut two = alone.net(4, NetKind::Ethernet, "10EC-8168");
    two.plan.internet = InternetPlan::Cable { device: key("pci:0000:04:00.0") };
    assert_eq!(severity(&two), ("kexts.cableUnstable".into(), Severity::Info));
    two.plan.internet = InternetPlan::Cable { device: key("pci:0000:02:00.0") };
    assert_eq!(severity(&two), ("kexts.cableOnlyUnstable".into(), Severity::Warning));
}

#[test]
fn disabled_devices_get_no_driver() {
    let mut pc = Pc::desktop(Ventura).net(2, NetKind::Ethernet, "8086-0D4D").net(3, NetKind::WiFi, "8086-02F0");
    pc.plan.disable.push(DisableRequest {
        device: key("pci:0000:03:00.0"),
        why: MessageKey::from_static("test"),
        mandatory: false,
        carried_out_by: Carrier::Acpi,
    });
    let plan = pc.plan();
    assert!(has(&plan, "IntelMausi") && !has(&plan, "AirportItlwm"));
}

#[test]
fn intel_wifi_on_every_release() {
    let builds = |release| -> Vec<String> {
        let plan = Pc::desktop(release).net(3, NetKind::WiFi, "8086-02F0").plan();
        names(&plan).into_iter().filter(|name| name.contains("tlwm")).collect()
    };
    // Before Big Sur, AirportItlwm would not load with our settings.
    assert_eq!(builds(HighSierra), ["itlwm"]);
    assert_eq!(builds(Mojave), ["itlwm"]);
    assert_eq!(builds(Catalina), ["itlwm"]);
    assert_eq!(builds(BigSur), ["AirportItlwm-BigSur"]);
    assert_eq!(builds(Monterey), ["AirportItlwm-Monterey"]);
    assert_eq!(builds(Ventura), ["AirportItlwm-Ventura"]);
    assert_eq!(builds(Sequoia), ["itlwm"]);
    assert_eq!(builds(Tahoe), ["itlwm"]);
}

/// A laptop with nothing but Intel Wi-Fi: the user learns that the installer is offline.
#[test]
fn old_macos_has_no_intel_wifi_in_the_installer() {
    let device = key("pci:0000:03:00.0");
    for release in [HighSierra, Mojave, Catalina] {
        let mut pc = Pc::laptop(release).net(3, NetKind::WiFi, "8086-02F0");
        let plan = pc.plan();
        assert!(plan.notices.iter().any(|n| n.key.as_str() == "kexts.wifiAfterwards" && n.severity == Severity::Warning), "{release}");
        assert_eq!(find(&plan, "itlwm").evidence, Evidence::Uncertain);
        // Asking for the other driver changes nothing, and we say so.
        pc.choices.add.insert(kext("AirportItlwm"));
        let plan = pc.plan();
        assert!(has(&plan, "itlwm") && !has(&plan, "AirportItlwm") && notices(&plan).contains(&"leftOut"));
        // A plan that counts on it is wrong.
        pc.plan.internet = InternetPlan::WifiInInstaller { device: device.clone() };
        assert!(notices(&pc.plan()).contains(&"internetNoDriver"));
    }
    // The same mistake when the user swaps the driver on a newer macOS.
    let mut pc = Pc::laptop(Ventura).net(3, NetKind::WiFi, "8086-02F0");
    pc.plan.internet = InternetPlan::WifiInInstaller { device };
    assert!(!notices(&pc.plan()).contains(&"internetNoDriver"));
    pc.choices.add.insert(kext("itlwm"));
    assert!(notices(&pc.plan()).contains(&"internetNoDriver"));
}

/// The plan of `compat` counts on this driver, so the user can't take it out.
#[test]
fn a_driver_that_the_plan_needs_stays() {
    let mut pc = Pc::desktop(Ventura).nvme();
    pc.choices.remove.insert(kext("NVMeFix"));
    assert!(!has(&pc.plan(), "NVMeFix"));
    pc.plan.needs.insert(Need::NvmeFix);
    let plan = pc.plan();
    assert!(has(&plan, "NVMeFix") && notices(&plan).contains(&"cannotRemove"));
}

#[test]
fn an_exact_version_leaves_out_what_it_cannot_use() {
    let mut pc = Pc::desktop(Sonoma).net(3, NetKind::WiFi, "8086-02F0");
    pc.plan.target.first_boot = DarwinVersion::new(23, 5, 0);
    let names = names(&pc.plan());
    assert!(names.contains(&"AirportItlwm-Sonoma14.4".into()) && !names.contains(&"AirportItlwm-Sonoma14.0".into()));
}

#[test]
fn the_user_can_choose_the_other_wifi_driver() {
    let mut pc = Pc::desktop(Ventura).net(3, NetKind::WiFi, "8086-02F0");
    pc.choices.add.insert(kext("itlwm"));
    let plan = pc.plan();
    assert!(has(&plan, "itlwm") && !has(&plan, "AirportItlwm")); // U11
    pc.choices.add.insert(kext("AirportItlwm"));
    let conflict = KextError::ChoiceConflict { a: kext("AirportItlwm"), b: kext("itlwm") };
    assert_eq!(pc.try_plan(), Err(conflict)); // U12
    // Not possible on Sequoia: our own choice stays, and we say so.
    let mut pc = Pc::desktop(Sequoia).net(3, NetKind::WiFi, "8086-02F0");
    pc.choices.add.insert(kext("AirportItlwm"));
    let plan = pc.plan();
    assert!(has(&plan, "itlwm") && !has(&plan, "AirportItlwm") && notices(&plan).contains(&"leftOut"));
}

#[test]
fn extras_and_removals() {
    let mut pc = Pc::laptop(Ventura).touchpad("ELAN0001", Bus::I2c, Tri::Unknown);
    pc.profile.other.push(PeripheralDevice {
        key: key("pci:0000:06:00.0"),
        name: "Example reader".into(),
        kind: PeripheralKind::CardReader,
        bus: Bus::Pci,
        id: Some(HwId::Pci(pci("10EC-525A"))),
        subsystem: None,
        pci: None,
        acpi_hid: None,
    });
    assert!(!has(&pc.plan(), "RealtekCardReader"));
    pc.choices.add = ["RealtekCardReader", "NootRX", "Nonsense"].map(kext).into();
    pc.choices.remove = ["Lilu", "VoodooI2C", "BrightnessKeys"].map(kext).into();
    let plan = pc.plan();
    assert_eq!(find(&plan, "RealtekCardReader").tier, KextTier::Optional);
    assert!(has(&plan, "Lilu") && !has(&plan, "BrightnessKeys"));
    assert!(!has(&plan, "VoodooI2C") && !has(&plan, "VoodooI2CHID"));
    for key in ["cannotRemove", "removedTogether", "notInThisVersion", "notInTable"] {
        assert!(notices(&plan).contains(&key), "{key}");
    }
    // Without a card reader there is nothing to add.
    let mut pc = Pc::desktop(Ventura);
    pc.choices.add.insert(kext("RealtekCardReader"));
    let plan = pc.plan();
    assert!(!has(&plan, "RealtekCardReader") && notices(&plan).contains(&"notNeeded"));
}

#[test]
fn graphics_messages() {
    // Our own driver takes the place of WhateverGreen, and nothing says that something is missing.
    let mut pc = Pc::desktop(Sequoia);
    pc.plan.needs.insert(Need::GraphicsDriver(GraphicsDriver::HackbookRadeon));
    let plan = pc.plan();
    assert!(has(&plan, "HackbookRadeon") && has(&plan, "Lilu") && !has(&plan, "WhateverGreen"));
    assert!(plan.notices.iter().all(|notice| notice.severity != Severity::Blocker));
    // Tahoe with an AMD card: a warning, and the one known way out is open.
    let mut pc = Pc::desktop(Tahoe);
    pc.profile.gpus[0].id = pci("1002-73BF");
    assert!(notices(&pc.plan()).contains(&"tahoeAmdGraphics"));
    pc.choices.remove.insert(kext("WhateverGreen"));
    assert!(!has(&pc.plan(), "WhateverGreen"));
    pc.plan.target = MacTarget::whole(Sequoia, DarwinVersion::new(24, 6, 0));
    assert!(has(&pc.plan(), "WhateverGreen"));
}

#[test]
fn small_rules() {
    let mut pc = Pc::laptop(Catalina).bluetooth("0A12-0001");
    pc.smbios.hints.needs_no_touch_id = true;
    let plan = pc.plan();
    assert_eq!(find(&plan, "NoTouchID").kernel, range("17.5.0", "19.6.0"));
    assert!(!has(&plan, "BlueToolFixup"));
    pc.plan.target = MacTarget::whole(Monterey, DarwinVersion::new(21, 6, 0));
    assert!(has(&pc.plan(), "BlueToolFixup") && !has(&pc.plan(), "NoTouchID"));

    let tahoe = Pc::laptop(Tahoe).bluetooth("8087-0026").plan();
    assert_eq!(arguments(&tahoe), ["-ibtcompatbeta"]);
    assert!(notices(&Pc::desktop(Ventura).bluetooth("0CF3-3004").plan()).contains(&"bluetoothNoDriver"));
    let atheros = |release| Pc::desktop(release).bluetooth("0CF3-3004").plan();
    assert!(has(&atheros(BigSur), "Ath3kBTInjector") && !notices(&atheros(BigSur)).contains(&"bluetoothNoDriver"));
    assert!(has(&atheros(Mojave), "Ath3kBT") && !has(&atheros(Mojave), "Ath3kBTInjector"));
    let surface = Pc::laptop(Ventura).board("Microsoft Corporation", "Surface Laptop 3").plan();
    assert!(notices(&surface).contains(&"surfaceUntried") && has(&surface, "BigSurface"));
    for other in ["VoodooPS2Controller", "VoodooI2C", "SMCBatteryManager", "BrightnessKeys"] {
        assert!(!has(&surface, other), "{other}");
    }

    // A drive that is an NVMe drive once the RAID mode is off.
    let mut pc = Pc::desktop(Ventura);
    let raid = key("pci:0000:00:17.0");
    pc.profile.storage.push(StorageController::new(raid.clone(), StorageMode::RaidRst));
    assert!(!has(&pc.plan(), "NVMeFix"));
    let mut drive = Drive::new(DeviceKey::child(&raid, ChildKind::Drive, 0), "Example SSD");
    (drive.controller, drive.pci) = (Some(raid), Some(pci("15B7-5006")));
    pc.profile.drives.push(drive);
    assert!(has(&pc.plan(), "NVMeFix"));
}

#[test]
fn nothing_claims_a_hardware_test_and_nothing_personal_leaves() {
    let plan = Pc::laptop(Sonoma).sound("10EC-0897").nvme().net(3, NetKind::WiFi, "8086-02F0").plan();
    assert!(plan.ordered.iter().all(|kext| kext.evidence < Evidence::HardwareTested));
    assert!(plan.requests.iter().all(|request| request.evidence < Evidence::HardwareTested));
}

#[test]
fn choices_work_without_a_catalogue() {
    let mut pc = Pc::laptop(Sonoma).net(3, NetKind::WiFi, "8086-02F0");
    let ids: BTreeSet<_> = pc.plan().ordered.iter().map(|kext| kext.id.clone()).collect();
    pc.catalogue = KextCatalogue::default();
    let choice = choose_kexts(&pc.input()).unwrap();
    assert_eq!(choice.kexts.iter().map(|kext| kext.id.clone()).collect::<BTreeSet<_>>(), ids);
    assert!(matches!(pc.try_plan(), Err(KextError::NotYet { .. })));
}

/// Without it, many of these laptops stop while macOS starts the USB sockets.
#[test]
fn laptops_with_an_amd_processor_get_help_with_usb() {
    let gets = |pc: Pc, id: &str| {
        let mut pc = pc.usb(id);
        pc.data = hackbook_data::HardwareData::bundled().unwrap().clone();
        has(&pc.plan(), "GenericUSBXHCI")
    };
    assert!(gets(Pc::laptop(Sequoia), "1022-1639") && !gets(Pc::laptop(Sequoia), "8086-02ED"));
    assert!(!gets(Pc::desktop(Sequoia), "1022-1639"));
}
