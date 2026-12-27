//! 04, section 7.1: whole PCs.

use super::*;
use MacRelease::*;

fn t1(release: MacRelease) -> Pc {
    Pc::desktop(release).sound("10EC-0897").net(2, NetKind::Ethernet, "8086-0D4D").nvme().usb("8086-06ED")
}

#[test]
fn t1_intel_desktop_on_ventura() {
    let plan = t1(Ventura).plan();
    let expected = [
        "Lilu", "VirtualSMC", "SMCProcessor", "SMCSuperIO", "WhateverGreen", "AppleALC", "NVMeFix", "USBToolBox",
        "UTBDefault", "XHCI-unsupported", "IntelMausi",
    ];
    assert_eq!(names(&plan), expected);
    assert_eq!(find(&plan, "AppleALC").kernel, range("", "24.99.99"));
    assert_eq!(find(&plan, "NVMeFix").kernel, range("18.0.0", ""));
    let others = plan.ordered.iter().filter(|kext| !["AppleALC", "NVMeFix"].contains(&kext.id.as_str()));
    assert!(others.into_iter().all(|kext| kext.kernel == KernelRange::ALL));
    assert_eq!(notices(&plan), ["audioTry", "usbNotMapped"]);
    // The whole plan can be stored and read back.
    let json = serde_json::to_string(&plan).unwrap();
    assert_eq!(serde_json::from_str::<KextPlan>(&json).unwrap(), plan);
}

/// VoodooPS2 is only for laptops (04, LAP-4), so the owner of a round plug has to know.
#[test]
fn a_desktop_with_a_round_plug_keyboard_gets_a_hint() {
    let with = |transport| {
        let mut pc = t1(Ventura).touchpad("PNP0303", transport, Tri::No);
        pc.profile.input[0].kind = InputKind::Keyboard;
        notices(&pc.plan()).contains(&"roundKeyboard")
    };
    assert!(with(Bus::Ps2) && !with(Bus::Usb));
}

#[test]
fn t2_sonoma_adds_restrict_events() {
    let names = names(&t1(Sonoma).plan());
    assert_eq!(names.len(), 12);
    assert_eq!(names[5..7], ["AppleALC", "RestrictEvents"]);
}

fn t3(release: MacRelease) -> Pc {
    let mut pc = Pc::laptop(release)
        .board("LENOVO", "Example")
        .sound("10EC-0257")
        .net(3, NetKind::WiFi, "8086-02F0")
        .net(4, NetKind::Ethernet, "10EC-8168")
        .bluetooth("8087-0026")
        .touchpad("ELAN0001", Bus::I2c, Tri::Unknown)
        .nvme()
        .usb("8086-02ED");
    pc.acpi.ec_has_wide_fields = Tri::Yes;
    pc.acpi.gpio_trackpad_ready = Tri::No;
    pc
}

#[test]
fn t3_intel_laptop_on_sonoma() {
    let plan = t3(Sonoma).plan();
    let expected = [
        "Lilu", "VirtualSMC", "SMCProcessor", "SMCSuperIO", "SMCBatteryManager", "WhateverGreen", "AppleALC",
        "RestrictEvents", "NVMeFix", "USBToolBox", "UTBDefault", "XHCI-unsupported", "RealtekRTL8111",
        "AirportItlwm-Sonoma14.0", "AirportItlwm-Sonoma14.4", "IntelBluetoothFirmware", "IntelBTPatcher", "BlueToolFixup",
        "BrightnessKeys", "ECEnabler", "VoodooPS2Controller/VoodooInput", "VoodooPS2Controller",
        "VoodooPS2Controller/VoodooPS2Keyboard", "VoodooPS2Controller/VoodooPS2Mouse",
        "VoodooPS2Controller/VoodooPS2Trackpad", "VoodooI2C/VoodooGPIO", "VoodooI2C/VoodooI2CServices", "VoodooI2C",
        "VoodooI2CHID",
    ];
    assert_eq!(names(&plan), expected);
    assert_eq!(find(&plan, "AirportItlwm-Sonoma14.0").kernel, range("23.0.0", "23.3.99"));
    assert_eq!(find(&plan, "AirportItlwm-Sonoma14.4").kernel, range("23.4.0", "23.99.99"));
    assert_eq!(arguments(&plan), ["-vi2c-force-polling"]);
    let nvram = |r: &&ConfigRequest| matches!(r.setting, ConfigSetting::Nvram { .. });
    assert_eq!(plan.requests.iter().filter(nvram).count(), 2);
    // Four in all: 00, C01 and C02 leave Secure Boot and revpatch to the config crate.
    assert_eq!(plan.requests.len(), 4);
    assert!(notices(&plan).contains(&"wifiSonoma") && notices(&plan).contains(&"keepUsbMouse"));
}

#[test]
fn t4_sequoia_has_only_itlwm() {
    let plan = t3(Sequoia).plan();
    assert!(!has(&plan, "AirportItlwm"));
    assert_eq!(find(&plan, "itlwm").kernel, KernelRange::ALL);
    assert!(notices(&plan).contains(&"wifiAfterwards"));
}

#[test]
fn t5_amd_desktop() {
    let mut pc = Pc::new(FormFactor::Desktop, "AMD Ryzen 5 3600 6-Core Processor", CpuCodename::Matisse, Ventura)
        .sound("10EC-0897")
        .net(5, NetKind::Ethernet, "10EC-8125")
        .nvme();
    pc.smbios.model = "MacPro7,1".parse().unwrap();
    pc.smbios.hints.needs_restrict_events = true;
    let mut sata = StorageController::new(key("pci:0000:02:00.1"), StorageMode::Ahci);
    sata.id = Some(pci("1022-43EB"));
    pc.profile.storage.push(sata);
    let plan = pc.plan();
    // CtlnaAHCIPort is left out by 00, B14.
    let expected = [
        "Lilu", "VirtualSMC", "WhateverGreen", "AppleALC", "RestrictEvents", "AppleMCEReporterDisabler", "NVMeFix",
        "USBToolBox", "UTBDefault", "RTL812xLucy",
    ];
    assert_eq!(names(&plan), expected);
    assert_eq!(find(&plan, "AppleMCEReporterDisabler").kernel, range("21.4.0", ""));
    assert_eq!(find(&plan, "AppleMCEReporterDisabler").executable_path, None);
    // On Big Sur nobody needs the reporter kext, and that is no error.
    pc.plan.target = MacTarget::whole(BigSur, DarwinVersion::new(20, 6, 0));
    assert!(!has(&pc.plan(), "AppleMCEReporterDisabler"));
}

#[test]
fn t6_broadcom_wifi() {
    let plan = |id: &str, release| Pc::desktop(release).net(3, NetKind::WiFi, id).plan();
    let native = plan("14E4-43A0", Ventura);
    assert!(!has(&native, "AirportBrcmFixup"));
    assert_eq!(notices(&native), ["usbNotMapped"]);
    let removed = plan("14E4-43A0", Sonoma);
    assert!(!has(&removed, "AirportBrcmFixup"));
    assert!(notices(&removed).contains(&"wifiRemovedByApple"));

    let patched = plan("14E4-43B1", Ventura);
    let own: Vec<_> = names(&patched).into_iter().filter(|name| name.contains("Brcm")).collect();
    assert_eq!(own, ["AirportBrcmFixup", "AirportBrcmFixup/AirPortBrcmNIC_Injector"]);
    assert_eq!(find(&patched, "AirportBrcmFixup").kernel, range("", "22.99.99"));
    let name = |r: &ConfigRequest| matches!(&r.setting, ConfigSetting::DeviceProperty { name, .. } if name == "IOName");
    assert!(patched.requests.iter().any(name));
    assert!(!has(&plan("14E4-43B1", Sonoma), "AirportBrcmFixup"));

    // 00, B06: the shared table decides, not a list of our own.
    assert!(!has(&plan("14E4-4331", Catalina), "AirportBrcmFixup"));
    assert!(has(&plan("14E4-4331", Monterey), "AirportBrcmFixup"));
    let unsure = plan("14E4-4311", BigSur);
    assert!(has(&unsure, "AirportBrcmFixup"));
    assert_eq!(notices(&unsure), ["netUnsure", "netUnproven", "usbNotMapped"]);
}

#[test]
fn t7_broadcom_bluetooth() {
    let own = |release| -> Vec<String> {
        let plan = Pc::desktop(release).bluetooth("0A5C-21E8").plan();
        names(&plan).into_iter().filter(|name| name.starts_with("Brcm") || name.starts_with("Blue")).collect()
    };
    assert_eq!(own(BigSur), ["BrcmBluetoothInjector", "BrcmFirmwareData", "BrcmPatchRAM3"]);
    assert_eq!(own(Ventura), ["BrcmFirmwareData", "BrcmPatchRAM3", "BlueToolFixup"]);
    assert_eq!(own(HighSierra), ["BrcmFirmwareData", "BrcmPatchRAM2"]);
    assert_eq!(own(Catalina), ["BrcmBluetoothInjector", "BrcmFirmwareData", "BrcmPatchRAM3"]);
}

/// The order is the one that the project of the driver asks for.
#[test]
fn realtek_bluetooth() {
    let plan = |release| Pc::laptop(release).bluetooth("0BDA-C822").plan();
    let own = |release| -> Vec<String> {
        let wanted = |name: &String| ["Lilu", "RealtekB", "BlueTool", "Brcm", "IntelB"].iter().any(|start| name.starts_with(start));
        names(&plan(release)).into_iter().filter(wanted).collect()
    };
    for release in [HighSierra, Catalina, BigSur] {
        assert_eq!(own(release), ["Lilu", "RealtekBluetoothFirmware", "RealtekBluetoothInjector", "RealtekBTPatcher"], "{release:?}");
    }
    for release in [Monterey, Sequoia, Tahoe] {
        assert_eq!(own(release), ["Lilu", "RealtekBluetoothFirmware", "BlueToolFixup", "RealtekBTPatcher"], "{release:?}");
    }
    let new = plan(Sequoia);
    let nvram = |r: &ConfigRequest| matches!(&r.setting, ConfigSetting::Nvram { name, .. } if name.starts_with("bluetooth"));
    assert_eq!(new.requests.iter().filter(|request| nvram(request)).count(), 2);
    assert!(notices(&new).contains(&"bluetoothYoung"));
    assert_eq!(find(&plan(BigSur), "RealtekBluetoothInjector").kernel, range("", "20.99.99"));

    // Without the main driver the others have nothing to do.
    let mut pc = Pc::laptop(Sequoia).bluetooth("0BDA-C822");
    pc.choices.remove.insert(kext("RealtekBluetoothFirmware"));
    let without = pc.plan();
    assert!(!has(&without, "RealtekBTPatcher") && !notices(&without).contains(&"bluetoothYoung"));
    // And a chip from somebody else gets none of it.
    let intel = Pc::laptop(Sequoia).bluetooth("8087-0026").plan();
    assert!(!names(&intel).iter().any(|name| name.starts_with("Realtek")) && !notices(&intel).contains(&"bluetoothYoung"));
}

#[test]
fn t8_processor_without_avx2() {
    let mut pc = Pc::desktop(Ventura);
    pc.profile.cpu.features.avx2 = Tri::No;
    assert_eq!(find(&pc.plan(), "CryptexFixup").kernel, range("22.0.0", ""));
    // Unknown is not "no": the kext is there, and we say that we are not sure.
    pc.profile.cpu.features.avx2 = Tri::Unknown;
    assert_eq!(find(&pc.plan(), "CryptexFixup").evidence, Evidence::Uncertain);
    pc.plan.target = MacTarget::whole(Monterey, DarwinVersion::new(21, 6, 0));
    assert!(!has(&pc.plan(), "CryptexFixup"));
}

#[test]
fn t9_sound_on_tahoe() {
    let plan = t1(Tahoe).plan();
    assert!(!has(&plan, "AppleALC") && notices(&plan).contains(&"audioUnofficial"));
    let names = names(&plan);
    let at = names.iter().position(|name| name == "SimpleHDA").unwrap();
    assert_eq!(names[at - 1], "WhateverGreen");
    assert_eq!(plan.audio.unwrap().driver, kext("SimpleHDA"));
}

/// 04, section 7.2. Only the bundles of the input kexts.
fn input_kexts(pc: Pc) -> Vec<String> {
    let mut names = names(&pc.plan());
    names.retain(|name| name.starts_with("Voodoo"));
    let short = |name: String| name.replace("VoodooPS2Controller/", "PS2/").replace("VoodooRMI/", "RMI/").replace("VoodooI2C/", "I2C/");
    names.into_iter().map(short).collect()
}

const P1: [&str; 5] =
    ["PS2/VoodooInput", "VoodooPS2Controller", "PS2/VoodooPS2Keyboard", "PS2/VoodooPS2Mouse", "PS2/VoodooPS2Trackpad"];

#[test]
fn touchpads() {
    let pc = || Pc::laptop(Sequoia);
    assert_eq!(input_kexts(pc()), P1);
    let p2 = [
        "I2C/VoodooGPIO", "I2C/VoodooI2CServices", "VoodooRMI", "RMI/VoodooInput", "VoodooPS2Controller",
        "PS2/VoodooPS2Keyboard", "PS2/VoodooPS2Mouse", "PS2/VoodooPS2Trackpad", "VoodooI2C", "RMI/RMII2C",
    ];
    assert_eq!(input_kexts(pc().touchpad("SYNA2B33", Bus::I2c, Tri::Unknown)), p2);
    assert_eq!(input_kexts(pc().touchpad("SYN3054", Bus::Ps2, Tri::No)), P1);
    let p4 = [
        "VoodooRMI", "RMI/VoodooInput", "VoodooPS2Controller", "PS2/VoodooPS2Keyboard", "PS2/VoodooPS2Mouse",
        "PS2/VoodooPS2Trackpad", "VoodooSMBus-RMI", "RMI/RMISMBus",
    ];
    assert_eq!(input_kexts(pc().touchpad("SYN3054", Bus::Ps2, Tri::Yes)), p4);
    assert_eq!(input_kexts(pc().touchpad("SYN3054", Bus::Ps2, Tri::Unknown)), p4);
    let p5 = ["PS2/VoodooInput", "VoodooPS2Controller", "PS2/VoodooPS2Keyboard", "PS2/VoodooPS2Trackpad", "VoodooSMBus"];
    assert_eq!(input_kexts(pc().touchpad("ELAN001D", Bus::Ps2, Tri::Unknown)), p5);
    // Both kinds at once: VoodooRMI has everything.
    let both = pc().touchpad("ELAN001D", Bus::Ps2, Tri::Unknown).touchpad("SYN3054", Bus::Ps2, Tri::Yes);
    assert_eq!(input_kexts(both), p4);
    // High Sierra has no VoodooSMBus, so the plain mouse driver stays.
    assert_eq!(input_kexts(Pc::laptop(HighSierra).touchpad("ELAN001D", Bus::Ps2, Tri::Unknown)), P1);
}

/// A laptop with this processor, a small bus and a PS/2 touchpad of this name.
fn thinkpad(codename: CpuCodename, hid: &str) -> Pc {
    let mut pc = Pc::laptop(Sequoia).touchpad(hid, Bus::Ps2, Tri::Unknown);
    pc.profile.cpu.codename = Fact::measured(codename, "test");
    let mut bus = PciFunction::new(key("pci:0000:00:1f.4"), pci("8086-9D23"));
    bus.class = Some(PciClass(0x0C_0500));
    pc.profile.pci.push(bus);
    pc
}

/// The names of ThinkPads start with LEN. The keyboard needs VoodooPS2 in every case.
#[test]
fn thinkpads_get_the_driver_for_their_touchpad() {
    use CpuCodename::{CometLakeU, HaswellUlt, IvyBridge, KabyLakeR, Renoir};
    const KEYBOARD: &str = "PS2/VoodooPS2Keyboard";
    let rmi = |names: &[String]| {
        assert!(names.contains(&KEYBOARD.to_owned()) && names.contains(&"VoodooPS2Controller".to_owned()), "{names:?}");
        let parts = ["VoodooRMI", "RMI/VoodooInput", "VoodooSMBus-RMI", "RMI/RMISMBus"].map(|part| names.contains(&part.to_owned()));
        assert!(parts == [true; 4] || parts == [false; 4], "{names:?}");
        assert_eq!(names.iter().filter(|name| name.ends_with("VoodooInput")).count(), 1);
        parts[0]
    };
    let drives = |codename, hid: &str| rmi(&input_kexts(thinkpad(codename, hid)));
    // T480, X1 Carbon 6 and T14 Gen 1. Nobody has tried it with Hackbook, and the plan says so.
    for (codename, hid) in [(KabyLakeR, "LEN0071"), (KabyLakeR, "len0091"), (CometLakeU, "LEN2068")] {
        assert!(drives(codename, hid), "{hid}");
        let plan = thinkpad(codename, hid).plan();
        assert_eq!(find(&plan, "VoodooRMI").evidence, Evidence::ReferenceOnly);
        assert!(!plan.offers.contains(&kext("VoodooRMI")));
    }
    // Everybody can go back to the plain driver.
    let mut back = thinkpad(KabyLakeR, "LEN0071");
    back.choices.remove.insert(kext("VoodooRMI"));
    assert_eq!(input_kexts(back), P1);

    // T440s, and an X280 whose red stick is by another maker: only if the person asks.
    for (codename, hid) in [(HaswellUlt, "LEN0039"), (KabyLakeR, "LEN0097")] {
        assert_eq!(input_kexts(thinkpad(codename, hid)), P1, "{hid}");
        let mut asked = thinkpad(codename, hid);
        assert!(asked.plan().offers.contains(&kext("VoodooRMI")));
        asked.choices.add.insert(kext("VoodooRMI"));
        assert!(asked.plan().offers.contains(&kext("VoodooRMI")));
        assert!(rmi(&input_kexts(asked)), "{hid}");
    }
    // These don't answer, or have no bus for the driver, or are by another maker.
    assert!(!drives(IvyBridge, "LEN0039") && !drives(IvyBridge, "SYN3054") && !drives(Renoir, "LEN2068"));
    assert!(!drives(KabyLakeR, "LEN0001") && !drives(KabyLakeR, "ETD0001"));
    let mut hidden = thinkpad(KabyLakeR, "LEN0071");
    hidden.profile.pci[0].class = Some(PciClass(0x0C_0330));
    assert!(!rmi(&input_kexts(hidden)));
    // An opened report has a class for the graphics only, so nobody knows whether the bus is there.
    let mut report = thinkpad(KabyLakeR, "LEN0071");
    let mut card = PciFunction::new(key("pci:0000:00:02.0"), pci("8086-5917"));
    card.class = Some(PciClass(0x03_0000));
    report.profile.pci = vec![card, PciFunction::new(key("pci:0000:00:14.0"), pci("8086-9D2F"))];
    assert!(rmi(&input_kexts(report)));
}

/// Linux moves such a touchpad to SMBus. The answer must be the same as in Windows, where the X280 keeps its driver.
#[test]
fn a_touchpad_that_linux_drives_over_smbus() {
    let with = |hid: Option<&str>, name: &str| {
        let mut pc = thinkpad(CpuCodename::KabyLakeR, "");
        let pad = &mut pc.profile.input[0];
        (pad.acpi_hid, pad.transport, pad.smbus_capable, pad.name) = (hid.map(str::to_owned), Bus::Smbus, Tri::Yes, name.into());
        let plan = pc.plan();
        (has(&plan, "VoodooRMI"), plan.offers.contains(&kext("VoodooRMI")))
    };
    // T480, and one that is not in the list of Linux, but works like that now.
    for hid in ["LEN0071", "LEN0001"] {
        assert_eq!(with(Some(hid), "Synaptics TM3276-022"), (true, false), "{hid}");
    }
    // X280, and one without a name: it could be an X280.
    for hid in [Some("LEN0097"), None] {
        assert_eq!(with(hid, "Synaptics TM3276-022"), (false, true), "{hid:?}");
    }
    assert_eq!(with(None, "Elan Touchpad"), (false, false));
}

/// The release of VoodooI2C knows the controllers up to the 10th generation. A newer build knows more.
#[test]
fn newer_laptops_get_the_newer_voodoo_i2c() {
    let plan = |hid: &str, id: &str| {
        let mut pc = Pc::laptop(Sequoia).touchpad(hid, Bus::I2c, Tri::No);
        for (file, list) in [("VoodooI2C.kext", &["0x9d608086&0xfffcffff"][..]), ("VoodooI2C-Gen11.kext", &["0x9d608086&0xfffcffff", "0xa0e88086&0xfffcffff"])] {
            let meta = pc.catalogue.bundles.iter_mut().find(|bundle| bundle.path.as_str() == file).unwrap();
            meta.pci = list.iter().map(|entry| entry.parse().unwrap()).collect();
        }
        let mut controller = PciFunction::new(key("pci:0000:00:15.1"), pci(id));
        controller.address = Some(PciAddress { segment: 0, bus: 0, device: 0x15, function: 1 });
        controller.class = Some(PciClass(0x0C_8000));
        pc.profile.pci.push(controller);
        pc.plan()
    };
    let i2c = |plan: &KextPlan| names(plan).into_iter().filter(|name| name.contains("I2C")).collect::<Vec<_>>();
    let old = ["VoodooI2C/VoodooGPIO", "VoodooI2C/VoodooI2CServices", "VoodooI2C", "VoodooI2CHID"];
    let new = ["VoodooI2C-Gen11/VoodooGPIO", "VoodooI2C-Gen11/VoodooI2CServices", "VoodooI2C-Gen11", "VoodooI2CHID-Gen11"];
    let known = plan("ELAN0001", "8086-9D61");
    assert_eq!(i2c(&known), old);
    assert_eq!(find(&known, "VoodooI2C").evidence, Evidence::Verified);
    assert!(!notices(&known).contains(&"touchpadLimited"));
    let newer = plan("ELAN0001", "8086-A0E9");
    assert_eq!(i2c(&newer), new);
    assert_eq!(find(&newer, "VoodooI2C-Gen11").evidence, Evidence::ReferenceOnly);
    assert_eq!(arguments(&newer), ["-vi2c-force-polling"]);
    // The driver for touchpads by Synaptics works with both.
    let synaptics = names(&plan("SYNA2B33", "8086-A0E9"));
    let place = |name: &str| synaptics.iter().position(|known| known == name).unwrap_or_else(|| panic!("{name}: {synaptics:?}"));
    assert!(place("VoodooI2C-Gen11") < place("VoodooRMI/RMII2C") && !synaptics.contains(&"VoodooI2C".to_owned()));
    // In neither list: the release stays, and the person hears that the touchpad may not work.
    let unknown = plan("ELAN0001", "8086-7E78");
    assert_eq!(i2c(&unknown), old);
    assert!(notices(&unknown).contains(&"touchpadLimited"));
}

/// VoodooRMI brings a VoodooSMBus of its own, and both have the same identifier.
#[test]
fn never_two_kinds_of_voodoo_smbus() {
    for (elan, synaptics) in [(true, false), (false, true), (true, true)] {
        for removed in [None, Some("VoodooRMI"), Some("VoodooSMBus")] {
            let mut pc = Pc::laptop(Sequoia);
            if elan {
                pc = pc.touchpad("ELAN001D", Bus::Ps2, Tri::Unknown);
            }
            if synaptics {
                pc = pc.touchpad("SYN3054", Bus::Ps2, Tri::Yes);
            }
            pc.choices.remove.extend(removed.map(kext));
            pc.choices.add.extend(["VoodooSMBus", "VoodooRMI"].into_iter().filter(|id| Some(*id) != removed).map(kext));
            let names = names(&pc.plan());
            let count = names.iter().filter(|name| name.starts_with("VoodooSMBus")).count();
            assert!(count <= 1, "{elan} {synaptics} {removed:?}");
        }
    }
}

/// It takes the place of the plain mouse driver, so with a controller that it does not know
/// the touchpad would have no driver at all.
#[test]
fn voodoo_smbus_only_with_a_controller_that_it_knows() {
    let elan = |controller: Option<&str>| {
        let mut pc = Pc::laptop(Sequoia).touchpad("ELAN001D", Bus::Ps2, Tri::Unknown);
        let meta = pc.catalogue.bundles.iter_mut().find(|b| b.path.as_str() == "VoodooSMBus.kext").unwrap();
        meta.pci = vec!["0x9d238086".parse().unwrap()];
        if let Some(id) = controller {
            pc.profile.pci.push(PciFunction::new(key("pci:0000:00:1f.4"), pci(id)));
        }
        pc.plan()
    };
    assert_eq!(find(&elan(Some("8086-9D23")), "VoodooSMBus").evidence, Evidence::ReferenceOnly);
    let other = elan(Some("8086-34A3"));
    assert!(!has(&other, "VoodooSMBus") && names(&other).contains(&"VoodooPS2Controller/VoodooPS2Mouse".to_owned()));
    // Without a list of parts nobody knows.
    assert_eq!(find(&elan(None), "VoodooSMBus").evidence, Evidence::Uncertain);
}

#[test]
fn alps_touchpads_are_limited() {
    let mut pc = Pc::laptop(Ventura).touchpad("", Bus::I2c, Tri::Unknown);
    pc.profile.input[0].acpi_hid = None;
    pc.profile.input[0].id = Some(HwId::Usb("044E-1207".parse().unwrap()));
    let plan = pc.plan();
    assert!(has(&plan, "VoodooI2CHID") && notices(&plan).contains(&"touchpadLimited"));
}

/// Every release, every PC: a plan exists, it is complete, and shuffling changes nothing.
#[test]
fn all_releases_and_any_order_of_devices() {
    for release in MacRelease::ALL {
        for mut pc in [t1(release), t3(release).touchpad("SYNA2B33", Bus::I2c, Tri::Unknown).sound("10EC-0897")] {
            let plan = pc.plan();
            assert!(plan.ordered.iter().all(|kext| kext.kernel.overlaps(&release.kernel_range())), "{release}");
            let place = |bundle: &str| plan.ordered.iter().position(|k| k.bundle_path.as_str() == bundle).unwrap();
            assert!(place("Lilu.kext") < place("VirtualSMC.kext"));
            assert!(place("VirtualSMC.kext") < place("SMCProcessor.kext"));
            let inputs = plan.ordered.iter().filter(|k| k.bundle_path.as_str().ends_with("/VoodooInput.kext")).count();
            assert!(inputs <= 1);
            for _ in 0..3 {
                pc.profile.audio.reverse();
                pc.profile.network.reverse();
                pc.profile.input.reverse();
                pc.catalogue.bundles.reverse();
                assert_eq!(pc.plan(), plan);
            }
        }
    }
}
