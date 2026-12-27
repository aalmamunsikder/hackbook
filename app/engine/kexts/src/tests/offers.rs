//! Drivers that are only offered, and those that came with them.

use super::*;
use MacRelease::*;

fn offers(pc: &Pc) -> Vec<String> {
    pc.plan().offers.iter().map(ToString::to_string).collect()
}

/// The real groups of the other crate, for ids that only they know.
fn real(mut pc: Pc) -> Pc {
    pc.data = HardwareData::bundled().unwrap().clone();
    pc
}

fn ask(mut pc: Pc, id: &str) -> Pc {
    pc.choices.add.insert(kext(id));
    pc.choices.experimental.insert(kext(id));
    pc
}

fn blocked(plan: &KextPlan) -> Vec<&str> {
    let settings = plan.requests.iter().map(|request| &request.setting);
    settings.filter_map(|s| if let ConfigSetting::BlockKext { identifier, .. } = s { Some(identifier.as_str()) } else { None }).collect()
}

/// Nobody gets an extra or an experiment without asking, and only what fits is offered.
#[test]
fn an_offer_changes_nothing_until_somebody_asks() {
    let pc = || real(Pc::laptop(Sequoia).net(3, NetKind::WiFi, "8086-02F0"));
    assert_eq!(offers(&pc()), ["ForbiddenItlwm"]);
    let before = pc().plan();
    assert!(has(&before, "itlwm") && !has(&before, "ForbiddenItlwm") && !has(&before, "BTLEAdvFixup"));

    let tried = ask(pc(), "ForbiddenItlwm").plan();
    assert!(has(&tried, "ForbiddenItlwm") && has(&tried, "BTLEAdvFixup") && !has(&tried, "itlwm"));
    assert!(arguments(&tried).contains(&"-btleadv"));
    assert_eq!(tried.offers, before.offers, "one that is in use stays in the list, so that it can be taken out");
    assert!(notices(&tried).contains(&"netTrying") && notices(&tried).contains(&"experimentalChosen"));
    // Its builds are for four versions of macOS, and none is for Monterey.
    assert!(offers(&real(Pc::laptop(Monterey).net(3, NetKind::WiFi, "8086-02F0"))).is_empty());
}

/// Both change the same functions of macOS, so only one of them may run.
#[test]
fn one_patch_for_intel_bluetooth() {
    let pc = || real(Pc::laptop(Sequoia).net(3, NetKind::WiFi, "8086-02F0")).bluetooth("8087-0AAA");
    let before = pc().plan();
    assert!(has(&before, "IntelBTPatcher") && !has(&before, "BTLEAdvFixup"));
    let tried = ask(pc(), "ForbiddenItlwm").plan();
    assert!(!has(&tried, "IntelBTPatcher") && has(&tried, "IntelBluetoothFirmware") && has(&tried, "BlueToolFixup"));
    let names = names(&tried);
    let at = |name: &str| names.iter().position(|known| known.starts_with(name)).unwrap_or_else(|| panic!("{name}: {names:?}"));
    assert!(at("BTLEAdvFixup") > at("IntelBluetoothFirmware") && at("BTLEAdvFixup") > at("BlueToolFixup"));
}

/// The same with a stick from Realtek in a PC with a chip from Intel. Lilu stops macOS if two of its plug-ins change one
/// function this way (`routeFunctionInternal` in its kern_patcher.cpp). The one for Intel looks at no device, so it helps both.
#[test]
fn one_patch_for_two_bluetooth_chips() {
    const PATCHES: [&str; 3] = ["IntelBTPatcher", "BTLEAdvFixup", "RealtekBTPatcher"];
    let both = |release| {
        let mut pc = real(Pc::laptop(release).net(3, NetKind::WiFi, "8086-02F0")).bluetooth("8087-0AAA").bluetooth("0BDA-C822");
        pc.profile.bluetooth[1].key = DeviceKey::usb(1, &[4]);
        pc
    };
    let patches = |plan: &KextPlan| PATCHES.into_iter().filter(|name| has(plan, name)).collect::<Vec<_>>();
    for release in [Monterey, Ventura, Sonoma, Sequoia, Tahoe] {
        let plan = both(release).plan();
        assert_eq!(patches(&plan), ["IntelBTPatcher"], "{release:?}");
        assert!(["IntelBluetoothFirmware", "RealtekBluetoothFirmware", "BlueToolFixup"].iter().all(|name| has(&plan, name)), "{release:?}");
    }
    assert_eq!(patches(&ask(both(Sequoia), "ForbiddenItlwm").plan()), ["BTLEAdvFixup"]);
    // Up to Big Sur the other two are not there.
    assert_eq!(patches(&both(BigSur).plan()), ["RealtekBTPatcher"]);
}

/// The graphics need OpenCore Legacy Patcher, which brings back Broadcom Wi-Fi and the sound of Tahoe as well.
#[test]
fn what_comes_back_with_the_graphics() {
    let pc = |release, patched| {
        let mut pc = real(Pc::desktop(release).net(3, NetKind::WiFi, "14E4-43B1").sound("10EC-0897"));
        if patched {
            pc.plan.needs.insert(Need::RootPatcher);
        }
        pc
    };
    let parts = ["LegacyWiFiCompat", "IOSkywalkFamily", "IO80211FamilyLegacy", "IO80211FamilyLegacy/AirPortBrcmNIC"];
    for release in [Sonoma, Sequoia] {
        let plan = pc(release, true).plan();
        let names = names(&plan);
        let places: Vec<_> = parts.iter().map(|part| names.iter().position(|name| name == part).unwrap_or_else(|| panic!("{part}: {names:?}"))).collect();
        assert!(places.is_sorted() && has(&plan, "AMFIPass") && has(&plan, "AirportBrcmFixup"), "{names:?}");
        assert!(notices(&plan).contains(&"wifiAfterPatches") && !notices(&plan).contains(&"wifiRemovedByApple"));
        assert_eq!(blocked(&plan), ["com.apple.iokit.IOSkywalkFamily"]);
        // Nobody patches macOS only for the Wi-Fi.
        let plain = pc(release, false).plan();
        assert!(parts[..3].iter().all(|part| !has(&plain, part)) && notices(&plain).contains(&"wifiRemovedTry"));
        // The other driver must not run beside the older parts, and nobody needs it there.
        let tried = ask(pc(release, true), "SimpleBCM").plan();
        assert!(offers(&pc(release, true)).is_empty() && !has(&tried, "SimpleBCM") && has(&tried, "IOSkywalkFamily") && has(&tried, "IO80211FamilyLegacy"));
    }
    let (patched, plain) = (pc(Tahoe, true).plan(), pc(Tahoe, false).plan());
    assert!(has(&patched, "AppleALC") && notices(&patched).contains(&"audioAfterPatches") && !notices(&patched).contains(&"audioTahoe"));
    assert!(!has(&plain, "AppleALC") && has(&plain, "SimpleHDA") && !has(&patched, "SimpleHDA"));
    assert!(!has(&patched, "IOSkywalkFamily"));
    // The patcher does not bring this Wi-Fi back in Tahoe.
    assert_eq!(offers(&pc(Tahoe, true)), ["SimpleBCM"]);
}

#[test]
fn wifi_that_only_an_experiment_drives() {
    // Broadcom, new and old Realtek, Atheros.
    for (id, name) in [("14E4-43A0", "SimpleBCM"), ("10EC-8852", "AirPort_RTW89"), ("10EC-C822", "Feixiao"), ("168C-002B", "IO80211ElCap")] {
        let pc = || real(Pc::desktop(Sequoia).net(3, NetKind::WiFi, id));
        assert_eq!(offers(&pc()), [name]);
        let plain = pc().plan();
        assert!(blocked(&plain).is_empty() && !has(&plain, name));
        let expected = if name == "SimpleBCM" { "wifiRemovedTry" } else { "netTry" };
        assert!(notices(&plain).contains(&expected), "{id}: {:?}", notices(&plain));

        let plan = ask(pc(), name).plan();
        assert!(has(&plan, name), "{name}");
        let parts = has(&plan, "IOSkywalkFamily");
        assert_eq!(parts, name == "AirPort_RTW89", "only this one needs the older parts of macOS");
        assert_eq!(has(&plan, "IO80211FamilyLegacy"), parts);
        assert_eq!(blocked(&plan), if parts { vec!["com.apple.iokit.IOSkywalkFamily"] } else { vec![] });
        assert_eq!(has(&plan, "AMFIPass"), matches!(name, "AirPort_RTW89" | "IO80211ElCap"));
    }
    // The driver of the card itself comes last.
    let names = names(&ask(real(Pc::desktop(Sequoia).net(3, NetKind::WiFi, "10EC-8852")), "AirPort_RTW89").plan());
    let order = ["Lilu", "AMFIPass", "IOSkywalkFamily", "IO80211FamilyLegacy", "AirPort_RTW89", "AirPort_RTW89/AirPortRTW89Front"];
    let places: Vec<_> = order.iter().map(|name| names.iter().position(|n| n == name).unwrap_or_else(|| panic!("{name}"))).collect();
    assert!(places.is_sorted(), "{names:?}");
}

/// The driver finds three cards by itself and five through the injector. Nobody gets it without asking, because it can
/// stop macOS, and those with another card are not sent to it.
#[test]
fn broadcom_wifi_after_ventura() {
    let own = |plan: &KextPlan| -> Vec<String> { names(plan).into_iter().filter(|name| name.contains("Brcm") || name.contains("BCM")).collect() };
    for release in [Sonoma, Sequoia, Tahoe] {
        for device in ["43A0", "43A3", "43BA", "43B1", "43B2", "4357", "4331", "4353"] {
            let pc = || real(Pc::desktop(release).net(3, NetKind::WiFi, &format!("14E4-{device}")));
            let plain = pc().plan();
            assert!(own(&plain).is_empty() && arguments(&plain).iter().all(|a| !a.starts_with("sbcmdelay")), "{device} {release}");
            assert_eq!(offers(&pc()), ["SimpleBCM"], "{device} {release}");
            assert!(notices(&plain).contains(&"wifiRemovedTry") && !notices(&plain).contains(&"wifiRemovedByApple"), "{device} {release}");

            let tried = ask(pc(), "SimpleBCM").plan();
            let alone = matches!(device, "43A0" | "43A3" | "43BA");
            let expected: &[&str] = if alone { &["SimpleBCM"] } else { &["AirportBrcmFixup", "AirportBrcmFixup/AirPortBrcmNIC_Injector", "SimpleBCM"] };
            assert_eq!(own(&tried), expected, "{device} {release}");
            let wifi = tried.ordered.iter().filter(|kext| kext.rule.to_string() == "04.WIFI-7");
            let loaded = wifi.map(|kext| kext.kernel.overlaps(&release.kernel_range())).collect::<Vec<_>>();
            assert!(loaded.len() == expected.len() && loaded.iter().all(|yes| *yes), "{device} {release}");
            assert!(arguments(&tried).contains(&"sbcmdelay=10000") && blocked(&tried).is_empty());
            assert!(notices(&tried).contains(&"netTrying") && notices(&tried).contains(&"experimentalChosen"));
        }
        // The driver in it does not know these at all.
        for device in ["4311", "4328", "432B", "432D"] {
            let pc = || real(Pc::desktop(release).net(3, NetKind::WiFi, &format!("14E4-{device}")));
            assert!(offers(&pc()).is_empty() && own(&ask(pc(), "SimpleBCM").plan()).is_empty(), "{device} {release}");
            assert!(!notices(&pc().plan()).contains(&"wifiRemovedTry"), "{device} {release}");
        }
    }
    let ventura = || real(Pc::desktop(Ventura).net(3, NetKind::WiFi, "14E4-43B1"));
    assert!(offers(&ventura()).is_empty() && own(&ask(ventura(), "SimpleBCM").plan()) == own(&ventura().plan()));
}

/// The cards above are those that the injector in our catalogue has.
#[test]
fn the_injector_has_the_cards_that_get_it() {
    let catalogue: serde_json::Value = serde_json::from_str(include_str!("../../../fetch/catalogue/catalogue.json")).unwrap();
    let all = catalogue["components"].as_array().unwrap().iter().filter_map(|c| c["payload"]["kexts"].as_array()).flatten();
    let injector = all.clone().find(|k| k["identifier"] == "as.lvs1974.AirportBrcmNICInjector").unwrap();
    let cards: Vec<_> = injector["pciMatches"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()[2..6].to_uppercase()).collect();
    assert_eq!(cards, ["4331", "4353", "4357", "43A0", "43A3", "43B1", "43B2", "43BA"]);
}

#[test]
fn atheros_uses_one_driver_for_each_macos() {
    let on = |release| names(&ask(real(Pc::desktop(release).net(3, NetKind::WiFi, "168C-002B")), "IO80211ElCap").plan());
    let nested = "IO80211ElCap/AirPortAtheros40".to_owned();
    let tahoe = "AirPortAtheros40-Tahoe".to_owned();
    for release in [Mojave, BigSur, Sequoia] {
        assert!(on(release).contains(&nested) && !on(release).contains(&tahoe), "{release}");
        assert_eq!(on(release).contains(&"AMFIPass".to_owned()), release >= Monterey);
    }
    assert!(!on(Tahoe).contains(&nested) && on(Tahoe).contains(&tahoe));
}

#[test]
fn older_wifi_parts_and_the_cable_of_tahoe() {
    let plan = ask(real(Pc::desktop(Tahoe).net(3, NetKind::WiFi, "10EC-8852").net(4, NetKind::Ethernet, "10EC-8125")), "AirPort_RTW89").plan();
    assert_eq!(blocked(&plan), ["com.apple.iokit.IOSkywalkFamily", "com.apple.driver.AppleEthernetRL"]);
}

#[test]
fn cables_with_a_new_driver() {
    let x550 = real(Pc::desktop(Sequoia).net(3, NetKind::Ethernet, "8086-1563")).plan();
    assert!(has(&x550, "IntelLucy") && x550.offers.is_empty());
    let broadcom = |release| real(Pc::desktop(release).net(3, NetKind::Ethernet, "14E4-1682")).plan();
    assert!(!has(&broadcom(Catalina), "CatalinaBCM5701Ethernet"));
    let plan = broadcom(Ventura);
    assert!(has(&plan, "CatalinaBCM5701Ethernet"));
    let patches: Vec<_> = plan.requests.iter().filter(|r| matches!(&r.setting, ConfigSetting::KernelPatch { find, replace, .. } if find.len() == replace.len())).collect();
    assert_eq!(patches.len(), 1);
}

#[test]
fn processors_of_other_times() {
    let with = |code, release| Pc::new(FormFactor::Desktop, "Example", code, release).plan();
    let old = ["ASPP-Override", "AppleIntelCPUPowerManagement", "AppleIntelCPUPowerManagementClient"];
    let has_old = |plan: &KextPlan| old.map(|name| has(plan, name));
    assert_eq!(has_old(&with(CpuCodename::SandyBridge, Ventura)), [true, true, true]);
    assert_eq!(has_old(&with(CpuCodename::SandyBridge, Monterey)), [true, false, false]);
    assert_eq!(has_old(&with(CpuCodename::IvyBridge, Sequoia)), [false, true, true]);
    assert_eq!(has_old(&with(CpuCodename::Haswell, Sequoia)), [false; 3]);

    let mut pc = Pc::new(FormFactor::Desktop, "Example", CpuCodename::RaptorLakeS, Sequoia);
    assert!(offers(&pc).is_empty(), "nobody knows how many cores it has");
    pc.profile.cpu.topology.physical_cores = Fact::measured(24, "test");
    pc.profile.cpu.topology.efficiency_cores = Some(16);
    assert_eq!(offers(&pc), ["CpuTopologyRebuild"]);
    // Its author recommends the way without an argument.
    assert!(!arguments(&ask(pc, "CpuTopologyRebuild").plan()).iter().any(|text| text.starts_with("ctrsmt")));
}

#[test]
fn drives_on_a_port_that_apple_dropped() {
    let with = |release, id: &str, mode| {
        let mut pc = real(Pc::desktop(release));
        let mut controller = StorageController::new(key("pci:0000:00:17.0"), mode);
        controller.id = Some(pci(id));
        pc.profile.storage.push(controller);
        pc.plan()
    };
    let id = "8086-A282";
    assert!(HardwareData::bundled().unwrap().pci_in(PciGroup::SataCtlna, pci(id)));
    assert!(has(&with(Sequoia, id, StorageMode::Ahci), "CtlnaAHCIPort") && !has(&with(Sequoia, id, StorageMode::Ahci), "SATA-unsupported"));
    assert!(has(&with(Catalina, id, StorageMode::Ahci), "SATA-unsupported") && !has(&with(Catalina, id, StorageMode::Ahci), "CtlnaAHCIPort"));
    assert!(!has(&with(Sequoia, id, StorageMode::RaidRst), "CtlnaAHCIPort"));
    // The boards of AMD too.
    assert!(has(&with(Sequoia, "1022-7901", StorageMode::Ahci), "CtlnaAHCIPort"));
    assert!(has(&with(Catalina, "1022-43EB", StorageMode::Ahci), "SATA-unsupported"));
    let mut pc = Pc::desktop(Sequoia).nvme();
    assert!(!has(&pc.plan(), "PC711Probe"));
    pc.plan.needs.insert(Need::SkHynixDrive);
    assert!(has(&pc.plan(), "PC711Probe"));
    // Without the driver macOS would stop, so there is no plan.
    pc.catalogue.bundles.retain(|bundle| !bundle.path.as_str().starts_with("PC711Probe"));
    assert!(matches!(pc.try_plan(), Err(KextError::NotYet { .. })));
}

#[test]
fn extras_of_laptops() {
    assert_eq!(offers(&Pc::laptop(Ventura).board("ASUSTeK COMPUTER INC.", "X515JAB")), ["AsusSMC"]);
    assert!(offers(&Pc::laptop(Sequoia).board("ASUSTeK COMPUTER INC.", "X515JAB")).is_empty(), "its driver ends with Sonoma");
    assert!(offers(&Pc::desktop(Ventura).board("ASUSTeK COMPUTER INC.", "PRIME")).is_empty());
    assert_eq!(offers(&Pc::laptop(Ventura).board("Dell Inc.", "Example")), ["SMCDellSensors"]);
    let mut pc = Pc::laptop(Ventura).board("LENOVO", "Example");
    (pc.acpi.lenovo_keys, pc.acpi.light_sensor) = (true, true);
    assert_eq!(offers(&pc), ["SMCLightSensor", "YogaSMC"]);
    let plan = ask(pc, "YogaSMC").plan();
    assert!(has(&plan, "YogaSMC") && !notices(&plan).contains(&"experimentalChosen"));
}

#[test]
fn alps_gestures_bring_their_own_touchpad_part() {
    let mut pc = Pc::laptop(Ventura).touchpad("", Bus::I2c, Tri::Unknown);
    pc.profile.input[0].acpi_hid = None;
    pc.profile.input[0].id = Some(HwId::Usb("044E-1207".parse().unwrap()));
    assert_eq!(offers(&pc), ["AlpsHID"]);
    let plan = ask(pc, "AlpsHID").plan();
    let names = names(&plan);
    assert!(names.contains(&"AlpsHID".to_owned()) && names.contains(&"VoodooI2CHID-Alps".to_owned()) && !names.contains(&"VoodooI2CHID".to_owned()));
    assert!(!notices(&plan).contains(&"touchpadLimited"));
}

/// Without its files in the catalogue, nothing is offered that would fail later.
#[test]
fn an_offer_needs_its_files() {
    let mut pc = real(Pc::desktop(Sequoia).net(3, NetKind::WiFi, "10EC-8852"));
    pc.catalogue.bundles.retain(|bundle| !bundle.path.as_str().starts_with("IO80211FamilyLegacy"));
    assert!(offers(&pc).is_empty());
}
