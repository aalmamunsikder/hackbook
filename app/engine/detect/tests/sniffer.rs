//! Imports made-up Hardware Sniffer reports.

mod ordinary;

use hackbook_data::{ChipsetTable, GpuFacts, GpuTable, HardwareData, PciGroup, TouchpadGroup};
use hackbook_detect::{import_sniffer_report_with, Blocks, CoreDoubt, Detection, ImportError, IssueCode, QuestionCode};
use hackbook_types::*;
use serde_json::{json, Value};

fn data() -> HardwareData {
    let id = |text: &str| text.parse::<PciId>().unwrap();
    let gpu = |family, name: &str, kind| GpuFacts { family, codename: name.into(), kind };
    HardwareData {
        gpus: GpuTable {
            exact: [
                (id("8086-3E98"), gpu(GpuFamily::CoffeeLake, "Coffee Lake", GpuKind::Integrated)),
                (id("10DE-1C82"), gpu(GpuFamily::Pascal, "Pascal", GpuKind::Discrete)),
            ]
            .into(),
            prefixes: vec![],
        },
        pci_groups: [
            (PciGroup::IntelVmd, [id("8086-467F")].into()),
            (PciGroup::IntelRaid, [id("8086-2822"), id("8086-A286"), id("8086-1E04")].into()),
            (PciGroup::EthernetIntelMausi, [id("8086-15BC")].into()),
            (PciGroup::WifiIntel, [id("8086-A370")].into()),
        ]
        .into(),
        chipsets: ChipsetTable {
            amd_names: ["X870".into(), "X870E".into()].into(),
            classes: [("Z390".into(), ChipsetClass::Intel300), ("X870".into(), ChipsetClass::Amd800), ("X870E".into(), ChipsetClass::Amd800)].into(),
            ..ChipsetTable::default()
        },
        touchpads: [("SYNA7DB5".into(), TouchpadGroup::SynapticsRmi)].into(),
        ..HardwareData::default()
    }
}

/// A complete report from Windows.
fn windows() -> Value {
    json!({
        "Motherboard": {"Name": "Example Z390 PRO", "Chipset": "Z390", "Platform": "Desktop"},
        "BIOS": {"Version": "F9", "Release Date": "20200514000000.000000+000", "System Type": "x64-based PC", "Firmware Type": "UEFI", "Secure Boot": "Disabled"},
        "CPU": {
            "Manufacturer": "Intel", "Processor Name": "Intel(R) Core(TM) i9-9900K CPU @ 3.60GHz", "Codename": "Coffee Lake-U",
            "Core Count": "08", "CPU Count": "01", "SIMD Features": "SSE, SSE2, SSE3, SSSE3, SSE4.1, SSE4.2, AVX, AVX2"
        },
        "GPU": {
            "Intel(R) UHD Graphics 630": {"Manufacturer": "Intel", "Codename": "Coffee Lake", "Device ID": "8086-3E98", "Device Type": "Integrated GPU",
                "Subsystem ID": "7B171462", "PCI Path": "PciRoot(0x0)/Pci(0x2,0x0)", "ACPI Path": "\\_SB.PCI0.GFX0", "Resizable BAR": "Disabled"},
            "NVIDIA Example Card": {"Manufacturer": "NVIDIA", "Codename": "Pascal", "Device ID": "10DE-1C82", "Device Type": "Discrete GPU",
                "PCI Path": "PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)", "Resizable BAR": "Disabled"}
        },
        "Monitor": {
            "Example 27Q": {"Connector Type": "HDMI-A", "Resolution": "2560x1440", "Connected GPU": "NVIDIA Example Card"},
            "Other": {"Connector Type": "Uninitialized", "Resolution": "0x0", "Connected GPU": "No such card"}
        },
        "Network": {
            "Example Ethernet": {"Bus Type": "PCI", "Device ID": "8086-15BC", "Subsystem ID": "7B171462", "PCI Path": "PciRoot(0x0)/Pci(0x1f,0x6)", "ACPI Path": "_SB.PCI0.GLAN"},
            "Example Radio": {"Bus Type": "PCI", "Device ID": "8086-A370"}
        },
        "Sound": {"Realtek ALC1220": {"Bus Type": "HDAUDIO", "Device ID": "10EC-1168", "Subsystem ID": "14629B17", "Audio Endpoints": ["Speakers", "Digital Output"], "Controller Device ID": "8086-A348"}},
        "USB Controllers": {"Example xHCI": {"Bus Type": "PCI", "Device ID": "8086-A36D"}},
        "Input": {"Keyboard": {"Bus Type": "USB", "Device": "046DC31C"}, "Pad": {"Bus Type": "ACPI", "Device": "SYNA7DB5", "Device Type": "I2C"}},
        "Storage Controllers": {
            "Standard SATA": {"Bus Type": "PCI", "Device ID": "8086-A352", "Disk Drives": ["EXAMPLE SSD 500", "EXAMPLE HDD 2TB"]},
            "RST": {"Bus Type": "PCI", "Device ID": "8086-2822"}
        },
        "Bluetooth": {"Radio": {"Bus Type": "USB", "Device ID": "8087-0AAA"}},
        "SD Controller": {"Reader": {"Bus Type": "PCI", "Device ID": "10EC-522A"}},
        "System Devices": {
            "High Definition Audio Controller": {"Bus Type": "PCI", "Device ID": "8086-A348", "PCI Path": "PciRoot(0x0)/Pci(0x1f,0x3)"},
            "Something": {"Bus Type": "ACPI", "Device": "PNP0C09"}
        }
    })
}

fn import(report: &Value) -> Detection {
    let text = serde_json::to_vec(report).unwrap();
    let found = import_sniffer_report_with(&text, &data()).unwrap();
    assert_eq!(found.profile.broken_keys(), []);
    let again = serde_json::to_string(&found).unwrap();
    assert_eq!(serde_json::from_str::<Detection>(&again).unwrap(), found);
    found
}

/// The same report with one value replaced, or removed if it is null.
fn with(mut report: Value, path: &str, value: Value) -> Value {
    let (parent, key) = path.rsplit_once('/').unwrap();
    let parent = report.pointer_mut(parent).unwrap().as_object_mut().unwrap();
    if value.is_null() { parent.remove(key) } else { parent.insert(key.into(), value) };
    report
}

fn asks(found: &Detection, code: QuestionCode) -> bool {
    found.questions.iter().any(|question| question.code == code)
}

fn has(found: &Detection, code: IssueCode) -> bool {
    found.issues.iter().any(|issue| issue.code == code)
}

#[test]
fn a_report_from_windows() {
    let found = import(&windows());
    let p = &found.profile;
    assert_eq!(p.collection.origin, Origin::SnifferWindows);
    assert_eq!(p.form_factor, Fact::imported(FormFactor::Desktop, "report"));
    assert_eq!(p.board.chipset.value().map(|c| (c.name.as_str(), c.class)), Some(("Z390", ChipsetClass::Intel300)));
    assert_eq!(p.firmware.release_date.as_deref(), Some("2020-05-14"));
    // "Disabled" is also what the report says when it could not read the state.
    assert_eq!((p.firmware.boot_mode.value(), p.firmware.secure_boot.value()), (Some(&BootMode::Uefi), None));

    // The report has the wrong code name for this processor.
    assert_eq!(p.cpu.codename, Fact::inferred(CpuCodename::CoffeeLakeS, "cpu.sku"));
    assert_eq!((p.cpu.signature, p.cpu.topology.physical_cores.value()), (None, Some(&8)));
    assert_eq!((p.cpu.features.avx2, p.cpu.features.sse4a), (Tri::Yes, Tri::Unknown));

    let [card, igpu] = p.gpus.as_slice() else { panic!() };
    assert_eq!((card.family.value(), igpu.family.value()), (Some(&GpuFamily::Pascal), Some(&GpuFamily::CoffeeLake)));
    // Only AMD's Windows driver gives a "Disabled" that means something.
    assert_eq!((card.large_bar.value(), igpu.large_bar.value()), (None, None));
    assert_eq!(igpu.subsystem, Some(SubsystemId::new(0x1462, 0x7b17)));
    let place = p.pci_function(&igpu.key).unwrap();
    assert_eq!(place.path.as_ref().unwrap().to_string(), "PciRoot(0x0)/Pci(0x2,0x0)");
    assert_eq!((place.acpi.as_ref().unwrap().path.as_str(), place.address), (r"\_SB.PCI0.GFX0", None));

    let screen = p.monitors.iter().find(|monitor| monitor.name == "Example 27Q").unwrap();
    assert_eq!((screen.connector.value(), screen.gpu.as_ref()), (Some(&Connector::Hdmi), Some(&card.key)));
    let other = p.monitors.iter().find(|monitor| monitor.name == "Other").unwrap();
    assert_eq!((other.connector.value(), other.native_resolution.value(), other.gpu.as_ref()), (None, None, None));

    assert_eq!(p.network.iter().map(|n| (n.kind, n.link)).collect::<Vec<_>>(), [(NetKind::Ethernet, Tri::Unknown), (NetKind::WiFi, Tri::Unknown)]);
    let sound = &p.audio[0];
    assert_eq!((sound.role, sound.subsystem), (AudioRole::AnalogueCodec, Some(SubsystemId::new(0x1462, 0x9b17))));
    let controller = p.pci_function(sound.controller.as_ref().unwrap()).unwrap();
    assert_eq!(controller.path.as_ref().unwrap().to_string(), "PciRoot(0x0)/Pci(0x1f,0x3)");
    assert_eq!(sound.endpoints, [AudioEndpoint::Speaker, AudioEndpoint::Spdif]);

    let modes: Vec<_> = p.storage.iter().map(|c| (c.mode, c.hides_nvme.value())).collect();
    assert_eq!(modes, [(StorageMode::RaidRst, None), (StorageMode::Other, None)]);
    assert_eq!(p.drives.iter().map(|d| (d.model.as_str(), d.bytes, d.external)).collect::<Vec<_>>(),
        [("EXAMPLE SSD 500", None, Tri::Unknown), ("EXAMPLE HDD 2TB", None, Tri::Unknown)]);

    let pad = p.input.iter().find(|device| device.kind == InputKind::Touchpad).unwrap();
    assert_eq!((pad.transport, pad.acpi_hid.as_deref(), pad.id), (Bus::I2c, Some("SYNA7DB5"), None));
    let keyboard = p.input.iter().find(|device| device.id.is_some()).unwrap();
    assert_eq!((keyboard.id, keyboard.acpi_hid.as_ref()), (Some(HwId::Usb(UsbId::new(0x46d, 0xc31c))), None));
    assert_eq!((pad.name.as_str(), keyboard.name.as_str()), ("Touchpad (SYNA7DB5)", "Input device (046D-C31C)"));
    assert_eq!((p.bluetooth[0].id, p.other[0].kind), (Some(HwId::Usb(UsbId::new(0x8087, 0xaaa))), PeripheralKind::CardReader));

    assert!(asks(&found, QuestionCode::WhichPc) && !asks(&found, QuestionCode::CoreCount));
    assert!(!has(&found, IssueCode::ReportIncomplete), "{:?}", found.issues);
}

#[test]
fn a_report_from_linux() {
    let mut report = with(windows(), "/BIOS/System Type", Value::Null);
    report["BIOS"]["Above 4G Decoding"] = json!("Enabled");
    report["BIOS"]["Release Date"] = json!("05/14/2020");
    report["BIOS"]["Secure Boot"] = json!("Enabled");
    report["CPU"] = json!({"Manufacturer": "AMD", "Processor Name": "AMD Ryzen 7 5800X 8-Core Processor", "Codename": "Vermeer",
        "Core Count": "16", "CPU Count": "01", "SIMD Features": "SSE, SSE2"});
    report["Motherboard"] = json!({"Name": "Example X870E PRO", "Chipset": "X870", "Platform": "Desktop"});
    report["GPU"]["NVIDIA Example Card"]["Resizable BAR"] = json!("Enabled");
    let found = import(&report);
    let p = &found.profile;
    assert_eq!((p.collection.origin, p.firmware.release_date.as_deref()), (Origin::SnifferLinux, Some("2020-05-14")));
    // 16 are the threads. A wrong number would stop macOS from starting.
    assert_eq!(p.cpu.topology.physical_cores.reason(), Some(UnknownReason::NotInReport));
    assert!(asks(&found, QuestionCode::CoreCount));
    assert_eq!(p.cpu.codename, Fact::imported(CpuCodename::Vermeer, "report"));
    assert_eq!(p.board.chipset.value().unwrap().name, "X870E");
    assert_eq!((p.gpus[0].large_bar.value(), p.firmware.secure_boot.value()), (Some(&true), None));
    assert!(p.pci_function(&p.gpus[0].key).unwrap().path.is_some());

    // On a big platform Linux reports number all root bridges 0, so their paths are worth nothing.
    report["CPU"]["Processor Name"] = json!("AMD Ryzen Threadripper 3970X 32-Core Processor");
    report["CPU"]["Codename"] = json!("Castle Peak");
    assert!(import(&report).profile.pci.iter().all(|function| function.path.is_none()));
}

#[test]
fn values_that_differ_from_the_reference_schema() {
    for word in ["BIOS", "Legacy", " legacy "] {
        let found = import(&with(windows(), "/BIOS/Firmware Type", json!(word)));
        assert_eq!(found.profile.firmware.boot_mode.value(), Some(&BootMode::Legacy), "{word}");
    }
    let found = import(&with(windows(), "/BIOS/Firmware Type", json!("Coreboot")));
    assert_eq!(found.profile.firmware.boot_mode.value(), None);

    // The program leaves out empty sections, so this is a normal report.
    let found = import(&with(windows(), "/Network", Value::Null));
    let issue = found.issues.iter().find(|issue| issue.code == IssueCode::ReportIncomplete).unwrap();
    assert_eq!(issue.message.args["parts"], "Network");
    let found = import(&with(windows(), "/Storage Controllers", Value::Null));
    assert!(has(&found, IssueCode::NoStorageController) && !found.profile.gpus.is_empty());

    // Keys in another spelling, a byte order mark, and an extra section.
    let mut report = windows();
    let board = report["Motherboard"].take();
    report.as_object_mut().unwrap().remove("Motherboard");
    report[" motherboard "] = board;
    report["Something new"] = json!([1, 2, {"x": null}]);
    let mut bytes = b"\xef\xbb\xbf".to_vec();
    bytes.extend(serde_json::to_vec(&report).unwrap());
    let found = import_sniffer_report_with(&bytes, &data()).unwrap();
    assert_eq!(found.profile.board.display_name, "Example Z390 PRO");
}

#[test]
fn bad_devices_are_left_out_one_by_one() {
    let mut report = windows();
    report["GPU"]["Broken"] = json!({"Manufacturer": "AMD", "Device ID": "zzzz-0001"});
    report["GPU"]["Not an object"] = json!(7);
    report["GPU"]["Intel(R) UHD Graphics 630"]["PCI Path"] = json!("PciRoot(0x0)/Usb(0x2)");
    report["GPU"]["Intel(R) UHD Graphics 630"]["Subsystem ID"] = json!("123456789");
    report["Network"]["Example Radio"]["Device ID"] = json!("A370");
    report["Storage Controllers"]["Standard SATA"]["Disk Drives"] = json!(["x".repeat(600), 5, "", "GOOD"]);
    let found = import(&report);
    let p = &found.profile;
    assert_eq!(p.gpus.len(), 2);
    let igpu = p.integrated_gpu().unwrap();
    assert_eq!((igpu.subsystem, p.pci_function(&igpu.key).unwrap().path.as_ref()), (None, None));
    // Four digits have no maker. The device is still shown.
    let radio = p.network.iter().find(|device| device.name == "Example Radio").unwrap();
    assert_eq!((radio.id, radio.kind, radio.pci.as_ref()), (None, NetKind::Unknown, None));
    assert_eq!(p.drives.iter().map(|drive| drive.model.as_str()).collect::<Vec<_>>(), ["GOOD"]);
    assert!(has(&found, IssueCode::ReportIncomplete));
}

#[test]
fn equal_devices_stay_two_devices() {
    let card = json!({"Manufacturer": "NVIDIA", "Codename": "Pascal", "Device ID": "10DE-1C82", "Device Type": "Discrete GPU", "ACPI Path": "\\_SB.PCI0.PEG0"});
    let mut report = windows();
    report["GPU"] = json!({"Card": card, "Card_#1": card});
    report["Monitor"] = json!({"Screen": {"Connector Type": "DP", "Resolution": "1920x1080", "Connected GPU": "Card_#1"}});
    let mut twin = report["System Devices"]["High Definition Audio Controller"].clone();
    twin["PCI Path"] = json!("PciRoot(0x0)/Pci(0x1f,0x3)");
    report["System Devices"]["High Definition Audio Controller_#1"] = twin;
    let p = import(&report).profile;
    assert_eq!(p.gpus.iter().map(|gpu| gpu.name.as_str()).collect::<Vec<_>>(), ["Card", "Card"]);
    assert_ne!(p.gpus[0].key, p.gpus[1].key);
    assert_eq!(p.monitors[0].gpu.as_ref(), Some(&p.gpus[1].key));
    // One path for two devices is the path of neither.
    assert!(p.gpus.iter().all(|gpu| p.pci_function(&gpu.key).unwrap().acpi.is_none()));
    assert!(p.pci.iter().filter(|f| f.id == PciId::new(0x8086, 0xa348)).all(|f| f.path.is_none()));
    // Two controllers fit to the codec, so nobody can say which one it is.
    assert_eq!(p.audio[0].controller, None);
}

#[test]
fn a_shape_that_does_not_fit_the_processor_is_asked() {
    let found = import(&with(windows(), "/Motherboard/Platform", json!("Laptop")));
    assert_eq!(found.profile.form_factor.reason(), Some(UnknownReason::Conflict));
    assert!(asks(&found, QuestionCode::FormFactor));
}

#[test]
fn drives_behind_vmd() {
    let vmd = json!({"Intel VMD": {"Bus Type": "PCI", "Device ID": "8086-467F", "Disk Drives": ["EXAMPLE NVME"]}});
    let found = import(&with(windows(), "/Storage Controllers", vmd));
    let p = &found.profile;
    assert_eq!((p.storage[0].mode, p.storage[0].hides_nvme.value(), p.drives[0].behind_vmd_or_raid), (StorageMode::Vmd, Some(&true), Tri::Yes));
    assert!(has(&found, IssueCode::DrivesBehindRaidOrVmd));
}

#[test]
fn files_that_are_refused() {
    let import = |bytes: &[u8]| import_sniffer_report_with(bytes, &data()).unwrap_err();
    let deep = [b"[".repeat(10_000), b"]".repeat(10_000)].concat();
    let too_many = json!({"GPU": (0..2_001).map(|n| (n.to_string(), json!({}))).collect::<serde_json::Map<_, _>>()}).to_string();
    let commas = format!("[{}0]", "0,".repeat(500_000));
    let huge = vec![b' '; 50 << 20];
    for bytes in [&b""[..], b"{", b"]", b"[]", b"7", b"\xff\xfe{\0}\0", b"hello", b"{\"a\":\"\\", &deep, too_many.as_bytes(), commas.as_bytes(), &huge] {
        assert_eq!(import(bytes), ImportError::NotAReport);
    }
    assert_eq!(import(b"{}"), ImportError::Incomplete { missing: vec!["Motherboard", "CPU", "GPU"] });
    let report = with(windows(), "/GPU", json!({}));
    assert_eq!(import(report.to_string().as_bytes()), ImportError::Incomplete { missing: vec!["GPU"] });
}

/// Cuts and changes a good report in many places. The result may be anything but a crash.
#[test]
fn damaged_files_do_not_crash() {
    let good = serde_json::to_vec(&windows()).unwrap();
    let data = data();
    for at in (0..good.len()).step_by(3) {
        let _ = import_sniffer_report_with(&good[..at], &data);
        for byte in [b'"', b'{', b'0', b'-', 0xff] {
            let mut bad = good.clone();
            bad[at] = byte;
            let _ = import_sniffer_report_with(&bad, &data);
        }
    }
    // Every value replaced by one of another kind.
    fn walk(value: &Value, path: String, out: &mut Vec<String>) {
        if let Value::Object(map) = value {
            for (key, inner) in map {
                let path = format!("{path}/{key}");
                out.push(path.clone());
                walk(inner, path, out);
            }
        }
    }
    let mut paths = Vec::new();
    walk(&windows(), String::new(), &mut paths);
    for path in paths.iter().filter(|path| !path.contains("(R)")) {
        for other in [json!(1), json!([]), json!({"x": "y"}), json!("é"), json!(true)] {
            let report = with(windows(), path, other).to_string();
            if let Ok(found) = import_sniffer_report_with(report.as_bytes(), &data) {
                assert_eq!(found.profile.broken_keys(), [], "{path}");
            }
        }
    }
}

#[test]
fn the_tables_that_ship_with_the_app_work_too() {
    let found = hackbook_detect::import_sniffer_report(windows().to_string().as_bytes()).unwrap();
    assert_eq!(found.profile.gpus.len(), 2);
    assert_eq!(found.profile.broken_keys(), []);
}

#[test]
fn raid_controllers_are_known_whatever_the_chipset() {
    let mode = |id: &str, bus: &str| {
        let storage = json!({"SATA": {"Bus Type": bus, "Device ID": id, "Disk Drives": ["EXAMPLE SSD"]}});
        let p = import(&with(windows(), "/Storage Controllers", storage)).profile;
        (p.storage[0].mode, p.drives[0].behind_vmd_or_raid, p.drives[0].external)
    };
    for id in ["8086-2822", "8086-A286", "8086-1E04"] {
        assert_eq!(mode(id, "PCI"), (StorageMode::RaidRst, Tri::Yes, Tri::No), "{id}");
    }
    // Not in the table: the report cannot tell, so nobody may claim a "no".
    assert_eq!(mode("8086-A352", "PCI"), (StorageMode::Other, Tri::Unknown, Tri::Unknown));
    assert_eq!(mode("0781-5581", "USB"), (StorageMode::Other, Tri::No, Tri::Yes));
}

#[test]
fn the_ids_of_raid_controllers_ship_with_the_app() {
    for id in ["8086-2822", "8086-2826", "8086-282A", "8086-A286", "8086-A106", "8086-1E04", "8086-8C84"] {
        let storage = json!({"SATA": {"Bus Type": "PCI", "Device ID": id, "Disk Drives": ["EXAMPLE SSD"]}});
        let report = with(windows(), "/Storage Controllers", storage).to_string();
        let found = hackbook_detect::import_sniffer_report(report.as_bytes()).unwrap();
        assert_eq!((found.profile.storage[0].mode, found.profile.drives[0].behind_vmd_or_raid), (StorageMode::RaidRst, Tri::Yes), "{id}");
        assert!(has(&found, IssueCode::DrivesBehindRaidOrVmd));
    }
}

/// The same answer as from a scan. Without it, such a laptop would get a table that is in the way of its touchpad.
#[test]
fn a_touchpad_that_can_use_smbus() {
    for (code, way, capable) in [("SYNA7DB5", "PS/2", Tri::Yes), ("LEN0071", "PS/2", Tri::Unknown), ("SYNA7DB5", "I2C", Tri::Unknown)] {
        let mut report = windows();
        report["Input"] = json!({"Pad": {"Bus Type": "ACPI", "Device": code, "Device Type": way}});
        assert_eq!(import(&report).profile.input[0].smbus_capable, capable, "{code} {way}");
    }
}

#[test]
fn names_that_people_chose_are_not_kept() {
    let mut report = windows();
    report["Input"] = json!({
        "Jane Doe's Keyboard": {"Bus Type": "Bluetooth", "Device ID": "05AC-0001"},
        "Jane Doe\u{2019}s Mouse": {"Bus Type": "USB", "Device ID": "046D-0002"},
        "Pen of Jane": {"Bus Type": "HID"},
    });
    report["Bluetooth"] = json!({
        "Jane Doe's Phone": {"Bus Type": "BTHENUM"},
        "Jane's Radio": {"Bus Type": "USB", "Device ID": "8087-0AAA"},
    });
    report["Sound"]["Jane Doe's Headset"] = json!({"Bus Type": "BTHENUM", "Device ID": "1234-5678"});
    let found = import(&report);
    let text = serde_json::to_string(&found).unwrap();
    assert!(!text.contains("Jane") && !text.contains("Doe"), "{text}");
    let mut names: Vec<_> = found.profile.input.iter().map(|device| device.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["Bluetooth device", "Input device", "Input device (046D-0002)"]);
    let mut names: Vec<_> = found.profile.bluetooth.iter().map(|device| device.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["Bluetooth device", "Bluetooth radio (8087-0AAA)"]);
}

/// Text in place of a section, because `json!` cannot repeat a name.
fn with_text(section: &str, text: &str) -> Vec<u8> {
    let report = with(windows(), &format!("/{section}"), json!("HERE")).to_string();
    report.replace("\"HERE\"", text).into_bytes()
}

#[test]
fn devices_with_the_same_name_are_all_kept() {
    let import = |bytes: &[u8]| import_sniffer_report_with(bytes, &data()).unwrap();
    let ids = |found: &Detection| found.profile.network.iter().map(|device| device.id.unwrap().pci().unwrap()).collect::<Vec<_>>();

    let network = r#"{"Ethernet": {"Bus Type": "PCI", "Device ID": "8086-15BC"}, "Ethernet": {"Bus Type": "PCI", "Device ID": "10EC-8168"},
        "Ethernet_#1": {"Bus Type": "PCI", "Device ID": "10EC-8125"}}"#;
    let found = import(&with_text("Network", network));
    let mut all = ids(&found);
    all.sort();
    assert_eq!((all.len(), found.profile.network.iter().all(|device| device.name.starts_with("Ethernet"))), (3, true), "{all:?}");

    let storage = r#"{"SATA": {"Bus Type": "PCI", "Device ID": "8086-2822", "Disk Drives": ["A"]},
        "SATA": {"Bus Type": "PCI", "Device ID": "8086-A352", "Disk Drives": ["B"], "Disk Drives": ["C"]}}"#;
    let p = import(&with_text("Storage Controllers", storage)).profile;
    assert_eq!(p.storage.iter().map(|c| c.mode).collect::<Vec<_>>(), [StorageMode::RaidRst, StorageMode::Other]);
    assert_eq!(p.drives.iter().map(|drive| drive.model.as_str()).collect::<Vec<_>>(), ["A", "B", "C"]);

    // A whole section that comes twice, in another spelling.
    let network = r#"{"Ethernet": {"Bus Type": "PCI", "Device ID": "8086-15BC"}}, "network ": {"Ethernet": {"Bus Type": "PCI", "Device ID": "10EC-8168"}}"#;
    assert_eq!(ids(&import(&with_text("Network", network))).len(), 2);

    // Two ids for one device: nobody knows which one is right.
    let found = import(&with_text("Network", r#"{"Ethernet": {"Bus Type": "PCI", "Device ID": "8086-15BC", "Device ID": "10EC-8168"}}"#));
    assert_eq!((found.profile.network[0].id, has(&found, IssueCode::ReportIncomplete)), (None, true));

    // A screen on one of two cards with the same name.
    let gpus = r#"{"Card": {"Device ID": "10DE-1C82"}, "Card": {"Device ID": "10DE-1C82"}}"#;
    let mut report: Vec<u8> = with_text("GPU", gpus);
    let text = String::from_utf8(report).unwrap().replace("NVIDIA Example Card", "Card");
    report = text.into_bytes();
    let p = import(&report).profile;
    assert_eq!((p.gpus.len(), p.monitors.iter().filter(|monitor| monitor.gpu.is_some()).count()), (2, 0));
}

#[test]
fn a_graphics_device_without_an_id_is_not_dropped_silently() {
    let found = import(&with(windows(), "/GPU/NVIDIA Example Card/Device ID", Value::Null));
    assert_eq!((found.profile.gpus.len(), has(&found, IssueCode::ReportIncomplete)), (1, true));
}

#[test]
fn more_devices_than_a_pc_can_have() {
    let left_out = |found: &Detection| {
        let issue = found.issues.iter().find(|issue| issue.message.key.as_str() == "detect.reportTooManyDevices")?;
        assert_eq!((issue.code, issue.blocks), (IssueCode::ReportIncomplete, Blocks::Build));
        Some((issue.message.args["parts"].as_str().to_owned(), issue.message.args["count"].as_str().to_owned()))
    };
    // The limit is for the whole report and not for each controller.
    let storage = |controllers: usize, drives: usize| -> Value {
        let names: Vec<String> = (0..drives).map(|n| format!("EXAMPLE {n}")).collect();
        (0..controllers).map(|n| (format!("SATA {n}"), json!({"Bus Type": "PCI", "Device ID": "8086-A352", "Disk Drives": names}))).collect::<serde_json::Map<_, _>>().into()
    };
    let found = import(&with(windows(), "/Storage Controllers", storage(4, 64)));
    assert_eq!((found.profile.drives.len(), left_out(&found)), (256, None));
    let found = import(&with(windows(), "/Storage Controllers", storage(4, 1_000)));
    assert_eq!(found.profile.drives.len(), 256);
    assert_eq!(left_out(&found), Some(("Disk Drives".into(), "3744".into())));

    let many: Value = (0..2_000).map(|n| (format!("Device {n}"), json!({"Bus Type": "PCI", "Device ID": "8086-15BC"}))).collect::<serde_json::Map<_, _>>().into();
    let mut report = windows();
    for section in ["GPU", "Monitor", "Network", "USB Controllers", "Storage Controllers", "System Devices", "Sound", "Bluetooth", "Input", "SD Controller", "Biometric"] {
        report[section] = many.clone();
    }
    let found = import(&report);
    let p = &found.profile;
    assert_eq!((p.gpus.len(), p.network.len(), p.storage.len(), p.input.len()), (16, 64, 64, 128));
    assert!(p.pci.len() < 1_000 && left_out(&found).is_some());
}

/// Many equal names in many sections: the search for a free name must stay short.
#[test]
fn a_report_full_of_equal_names_is_read_fast() {
    let section = format!("{{{}\"a\": {{}}}}", "\"a\": {}, ".repeat(1_990));
    let sections: Vec<String> = (0..150).map(|n| format!("\"s{n}\": {section}")).collect();
    let bytes = format!("{{{}}}", sections.join(", "));
    let start = std::time::Instant::now();
    assert!(matches!(import_sniffer_report_with(bytes.as_bytes(), &data()), Err(ImportError::Incomplete { .. })));
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

/// The importer with the real tables.
fn import_with_all_tables(report: &Value) -> Detection {
    hackbook_detect::import_sniffer_report(report.to_string().as_bytes()).unwrap()
}

#[test]
fn ordinary_pcs_get_no_question_about_their_drives() {
    for pc in &ordinary::PCS {
        let found = import_with_all_tables(&pc.report());
        let p = &found.profile;
        assert!(!p.drives.is_empty(), "{}", pc.name);
        for drive in &p.drives {
            let controller = p.storage.iter().find(|c| Some(&c.key) == drive.controller.as_ref()).unwrap();
            let is_nvme = controller.mode == StorageMode::Nvme;
            assert!(matches!(controller.mode, StorageMode::Nvme | StorageMode::Ahci | StorageMode::Ide), "{}: {}", pc.name, controller.name);
            // Not behind VMD or RAID, and in the case. The report cannot tell what is on it.
            assert_eq!((drive.behind_vmd_or_raid, drive.external), (Tri::No, Tri::No), "{}: {}", pc.name, drive.model);
            assert_eq!((drive.in_use, drive.holds_running_os, drive.holds_windows), (Tri::Unknown, Tri::Unknown, Tri::Unknown));
            assert_eq!((drive.pci.is_some(), drive.subsystem.is_some()), (is_nvme, is_nvme), "{}", pc.name);
        }
        assert_eq!(found.issues, [], "{}", pc.name);
    }
    // The ids are enough, whatever the controllers are called. Only two have ids that are too new.
    for pc in ordinary::PCS.iter().filter(|pc| pc.name != "Raptor Lake desktop") {
        let mut report = pc.report();
        let named = import_with_all_tables(&report).profile.storage;
        let controllers = report["Storage Controllers"].as_object().unwrap().values().cloned().enumerate();
        report["Storage Controllers"] = controllers.map(|(at, value)| (format!("Example {at}"), value)).collect::<serde_json::Map<_, _>>().into();
        let modes = |storage: &[StorageController]| storage.iter().map(|c| (c.id, c.mode)).collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(modes(&import_with_all_tables(&report).profile.storage), modes(&named), "{}", pc.name);
    }
    assert!(ordinary::PCS.iter().filter(|pc| pc.is_amd()).count() >= 5);
    assert!(ordinary::PCS.iter().any(|pc| pc.linux && !pc.laptop));
}

/// The controller for the drives has the id of the 600 series, and only the one for USB has a new one.
#[test]
fn boards_of_the_800_series_need_no_question_about_the_board() {
    let desktop = ordinary::PCS.iter().find(|pc| pc.name == "Ryzen 7 7700X desktop").unwrap().report();
    for (name, usb, chipset) in [("X870E AORUS ELITE WIFI7", "1022-43FD", "X870E"), ("B850 board", "1022-43FC", "B850")] {
        let mut report = desktop.clone();
        report["Motherboard"]["Name"] = json!(name);
        report["Motherboard"]["Chipset"] = json!(chipset);
        report["USB Controllers"]["Example xHCI"]["Device ID"] = json!(usb);
        let found = import_with_all_tables(&report);
        let own = found.profile.board.chipset.value().unwrap();
        assert_eq!((own.name.as_str(), own.class), (chipset, ChipsetClass::Amd800));
        assert!(!asks(&found, QuestionCode::Motherboard), "{name}");
    }
}

/// 64-bit, SSE4.2 and AVX2: without them, the check asks for another scan.
fn deciding(report: &Value) -> [Tri; 3] {
    let features = import_with_all_tables(report).profile.cpu.features;
    [features.x86_64, features.sse4_2, features.avx2]
}

#[test]
fn ordinary_pcs_tell_what_their_processor_has() {
    for pc in &ordinary::PCS {
        let truth = [Tri::Yes, pc.has("SSE4.2").into(), pc.has("AVX2").into()];
        assert_eq!(deciding(&pc.report()), truth, "{}", pc.name);

        // Lists that are cut off, code names that are missing, and no word about 64 bits.
        // Then an answer can be missing, but it must not be wrong.
        let ends = pc.simd.match_indices(',').map(|(at, _)| at).chain([0, pc.simd.len()]);
        for (end, codename, system) in ends.flat_map(|end| [(end, true, true), (end, true, false), (end, false, true), (end, false, false)]) {
            let mut report = pc.report();
            report["CPU"]["SIMD Features"] = json!(pc.simd[..end]);
            if !codename {
                report["CPU"]["Codename"] = json!("Unknown");
            }
            if !system {
                report["BIOS"].as_object_mut().unwrap().remove("System Type");
            }
            let found = deciding(&report);
            let fits = found.iter().zip(truth).all(|(found, truth)| found.is_unknown() || *found == truth);
            assert!(fits, "{}: {found:?} from {:?}", pc.name, &pc.simd[..end]);
        }
    }
    for (feature, count) in [("SSE4.2", 1), ("AVX", 5), ("AVX2", 10)] {
        assert_eq!(ordinary::PCS.iter().filter(|pc| !pc.has(feature)).count(), count, "{feature}");
    }
}

#[test]
fn features_of_other_processors() {
    use Tri::{No, Unknown, Yes};
    let see = |maker: &str, name: &str, list: &str, system: &str| {
        let mut report = with(windows(), "/BIOS/System Type", json!(system));
        report["CPU"] = json!({"Manufacturer": maker, "Processor Name": name, "Codename": "Unknown", "Core Count": "04", "CPU Count": "01", "SIMD Features": list});
        deciding(&report)
    };
    let (x64, x86) = ("x64-based PC", "X86-based PC");
    let to_sse4_2 = "SSE, SSE2, SSE3, SSSE3, SSE4.1, SSE4.2";
    // Nobody knows this one. Only a complete list or the kind of system can tell something.
    let strange = "Example Processor 1234";
    assert_eq!(see("Intel", strange, "SSE, SSE2", x86), [Unknown; 3]);
    assert_eq!(see("Intel", strange, "", x64), [Yes, Unknown, Unknown]);
    assert_eq!(see("Intel", strange, "SSE, SSE2, SSE3, SSSE3, SSE4.1", x64), [Yes, Unknown, Unknown]);
    assert_eq!(see("Intel", strange, "SSE4.2", x86), [Yes, Yes, Unknown]);
    assert_eq!(see("Intel", strange, to_sse4_2, x86), [Yes, Yes, No]);
    assert_eq!(see("Intel", strange, "sse, sse2, ssse3, sse4_1, sse4_2, avx, avx2", x86), [Yes; 3]);
    // The report writes AMD's SSE4A too, and that is not SSE4.
    assert_eq!(see("AMD", strange, "SSE, SSE2, SSE3, SSE4A", x64), [Yes, Unknown, Unknown]);
    // Old ones that have no code name in our list.
    for (maker, name) in [("Intel", "Intel(R) Core(TM)2 Duo CPU     E6600  @ 2.40GHz"), ("Intel", "Pentium(R) Dual-Core  CPU      E5200  @ 2.50GHz"),
        ("Intel", "Intel(R) Pentium(R) Dual  CPU  E2180  @ 2.00GHz"), ("Intel", "Intel(R) Celeron(R) CPU        E3400  @ 2.60GHz"),
        ("Intel", "Intel(R) Xeon(R) CPU           X3220  @ 2.40GHz"), ("AMD", "AMD Sempron(tm) 145 Processor"), ("AMD", "AMD A8-3870 APU with Radeon(tm) HD Graphics"),
        ("AMD", "AMD Phenom(tm) II X4 955 Processor"), ("AMD", "AMD Athlon(tm) II X2 250 Processor"), ("AMD", "AMD Athlon(tm) 64 X2 Dual Core Processor 5000+")] {
        assert_eq!(see(maker, name, "SSE, SSE2, SSE3", x86), [Yes, No, No], "{name}");
    }
    // Some of these have no 64-bit mode. For the others, the kind of system says it.
    let pentium_4 = "Intel(R) Pentium(R) 4 CPU 3.00GHz";
    assert_eq!(see("Intel", pentium_4, "SSE, SSE2, SSE3", x86), [Unknown, No, No]);
    assert_eq!(see("Intel", pentium_4, "SSE, SSE2, SSE3", x64), [Yes, No, No]);
    // Newer ones with a similar name.
    for (maker, name) in [("Intel", "Intel(R) Pentium(R) CPU 4405U @ 2.10GHz"), ("Intel", "Intel(R) Xeon(R) CPU           X3440  @ 2.53GHz"),
        ("Intel", "Intel(R) Xeon(R) CPU E31230 @ 3.20GHz")] {
        assert_eq!(see(maker, name, "SSE, SSE2, SSE3", x86), [Unknown; 3], "{name}");
        assert_eq!(see(maker, name, to_sse4_2, x86), [Yes, Yes, No], "{name}");
    }
    // For these the name is enough, even with a list that was cut off.
    for name in ["AMD Sempron(tm) 2650 APU with Radeon(tm) R3", "AMD A8-6600K APU with Radeon(tm) HD Graphics", "AMD A10-7850K Radeon R7, 12 Compute Cores 4C+8G"] {
        assert_eq!(see("AMD", name, "SSE, SSE2, SSE3", x86), [Yes, Yes, No], "{name}");
        assert_eq!(see("AMD", name, to_sse4_2, x86), [Yes, Yes, No], "{name}");
    }
    // The last FX models for laptops have AVX2, and the others do not.
    let fx = "AMD FX-9830P RADEON R7, 12 COMPUTE CORES 4C+8G";
    assert_eq!(see("AMD", fx, "SSE", x86), [Yes, Yes, Unknown]);
    assert_eq!(see("AMD", fx, "AVX2", x86), [Yes; 3]);
    assert_eq!(see("AMD", "AMD FX(tm)-6300 Six-Core Processor", "", x86), [Yes, Yes, No]);
    // The name says yes and the list says no, for example because the BIOS switched it off.
    let modern = "Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz";
    assert_eq!(see("Intel", modern, to_sse4_2, x64), [Yes, Yes, Unknown]);
    assert_eq!(see("Intel", modern, "", x64), [Yes; 3]);
}

/// Reports have several names for the last Core 2 processors. The features tell them from the earlier ones.
#[test]
fn a_core_2_is_known_by_its_features() {
    let codename = |name: &str, list: &str| {
        let mut report = with(windows(), "/BIOS/System Type", json!("x64-based PC"));
        report["CPU"] = json!({"Manufacturer": "Intel", "Processor Name": name, "Codename": "Yorkfield", "Core Count": "04", "CPU Count": "01", "SIMD Features": list});
        import_with_all_tables(&report).profile.cpu.codename.value().copied()
    };
    let new = "SSE, SSE2, SSE3, SSSE3, SSE4.1";
    assert_eq!(codename("Intel(R) Core(TM)2 Quad CPU    Q9550  @ 2.83GHz", new), Some(CpuCodename::Penryn));
    assert_eq!(codename("Intel(R) Core(TM)2 Quad CPU    Q6600  @ 2.40GHz", "SSE, SSE2, SSE3, SSSE3"), None);
    // Without a name that we know, a list that was cut off proves nothing.
    assert_eq!(codename("Example Processor 1234", new), None);
}

/// The families that differ inside: Pentium and Celeron lack AVX2 until Comet Lake.
#[test]
fn small_processors_of_a_family_with_avx2() {
    let avx2 = |name: &str, codename: &str| {
        let mut report = windows();
        report["CPU"]["Processor Name"] = json!(name);
        report["CPU"]["Codename"] = json!(codename);
        report["CPU"]["SIMD Features"] = json!("");
        deciding(&report)[2]
    };
    for (name, codename, expected) in [
        ("Intel(R) Celeron(R) 2955U @ 1.40GHz", "Haswell-ULT", Tri::No), ("Intel(R) Pentium(R) Gold G6400 CPU @ 4.00GHz", "Comet Lake-S", Tri::No),
        ("Intel(R) Celeron(R) J4125 CPU @ 2.00GHz", "Gemini Lake", Tri::No), ("12th Gen Intel(R) Pentium(R) Gold G7400", "Alder Lake-S", Tri::Unknown),
        ("Intel(R) Pentium(R) CPU D1508 @ 2.20GHz", "Broadwell-D", Tri::Unknown), ("Intel(R) N100", "Alder Lake-N", Tri::Yes),
        ("Intel(R) Xeon(R) CPU E5-2670 v3 @ 2.30GHz", "Haswell-EP", Tri::Yes), ("Intel(R) Core(TM) i5-L16G7 CPU @ 1.40GHz", "Lakefield", Tri::Unknown),
    ] {
        assert_eq!(avx2(name, codename), expected, "{name}");
    }
}

#[test]
fn drives_on_an_amd_controller_in_raid_mode() {
    let pc = ordinary::PCS.iter().find(|pc| pc.name == "Ryzen 5 5600X desktop").unwrap();
    for id in ["1022-7902", "1022-B000", "1002-4393"] {
        for name in ["AMD-RAID Controller [storport]", "FCH SATA Controller [RAID mode]", "Standard SATA AHCI Controller"] {
            let mut report = pc.report();
            report["Storage Controllers"][name] = json!({"Bus Type": "PCI", "Device ID": id, "Disk Drives": ["EXAMPLE RAID"]});
            let found = import_with_all_tables(&report);
            let behind = |model: &str| found.profile.drives.iter().find(|drive| drive.model == model).unwrap().behind_vmd_or_raid;
            assert_eq!(behind("EXAMPLE RAID"), Tri::Yes, "{name} {id}");
            // The NVMe drive has its own controller.
            assert_eq!(behind("Samsung SSD 980 PRO 1TB"), Tri::No, "{name} {id}");
            assert!(has(&found, IssueCode::DrivesBehindRaidOrVmd));
        }
    }
}

#[test]
fn the_answer_about_the_shape() {
    use FormFactor as F;
    // A mini PC: the report says desktop, and the processor is one for laptops.
    let mut report = windows();
    report["CPU"]["Processor Name"] = json!("Intel(R) Core(TM) i5-8259U CPU @ 2.30GHz");
    let found = import(&report);
    assert!(asks(&found, QuestionCode::FormFactor));
    for shape in F::ALL.iter().copied().filter(|shape| *shape != F::Unknown) {
        let answered = found.with_form_factor(shape);
        assert_eq!(answered.profile.form_factor, Fact::from_user(shape));
        assert!(!asks(&answered, QuestionCode::FormFactor) && asks(&answered, QuestionCode::WhichPc), "{shape:?}");
        // An answered question is no longer open. For another answer, start with the first result.
        assert_eq!(answered.with_form_factor(F::Desktop), answered);
    }
    assert_eq!(found.with_form_factor(F::Unknown), found);

    // The same as if the report had said it. Only the origin of the fact differs.
    for change in [json!({}), json!({"Screen": {"Connector Type": "HDMI", "Resolution": "1920x1080"}}), json!({"Screen": {"Connector Type": "eDP", "Resolution": "1920x1080"}})] {
        let mut report = with(report.clone(), "/Monitor", change);
        report["GPU"].as_object_mut().unwrap().remove("Intel(R) UHD Graphics 630");
        report["Motherboard"]["Chipset"] = json!("Unknown");
        let found = import(&report);
        assert!(asks(&found, QuestionCode::Motherboard));
        let mut answered = found.with_form_factor(F::Laptop);
        let said = import(&with(report, "/Motherboard/Platform", json!("Laptop")));
        assert!(has(&said, IssueCode::LaptopGraphicsSwitchedOff) && !has(&found, IssueCode::LaptopGraphicsSwitchedOff));
        answered.profile.form_factor = said.profile.form_factor.clone();
        assert_eq!(answered, said);
        assert_ne!(found.with_form_factor(F::Desktop).profile.has_internal_panel, if said.profile.monitors.is_empty() { Tri::Yes } else { Tri::Unknown });
    }
}

#[test]
fn the_answer_about_the_cores() {
    // A Linux report counts threads. Every other fact about the processor stays as it is.
    for pc in &ordinary::PCS {
        let found = import_with_all_tables(&pc.report());
        let cores = |found: &Detection| found.profile.cpu.topology.physical_cores.clone();
        assert_eq!((asks(&found, QuestionCode::CoreCount), cores(&found).is_known()), (pc.linux, !pc.linux), "{}", pc.name);
        if !pc.linux {
            // What the report says stays.
            assert_eq!(found.with_core_count(3).as_ref(), Some(&found));
            continue;
        }
        let answered = found.with_core_count(2).unwrap();
        assert_eq!(cores(&answered), Fact::from_user(2));
        let mut expected = found.clone();
        expected.profile.cpu.topology.physical_cores = Fact::from_user(2);
        expected.questions.retain(|question| question.code != QuestionCode::CoreCount);
        assert_eq!(answered, expected);
        // It can be changed, and then nothing of the first answer is left.
        assert_eq!(answered.with_core_count(1), found.with_core_count(1));
        assert_eq!((found.told_core_count(), answered.told_core_count()), (None, Some(2)));

        // No processor has more cores than threads.
        let threads = found.profile.cpu.topology.logical_processors.unwrap();
        assert!(found.with_core_count(threads).is_some(), "{}", pc.name);
        for impossible in [0, threads + 1, u16::MAX] {
            assert_eq!(found.with_core_count(impossible), None, "{} {impossible}", pc.name);
        }
    }

    // Two processors: nobody knows what the report counted, so any real number is possible.
    let found = import(&with(windows(), "/CPU/CPU Count", json!("02")));
    assert!(asks(&found, QuestionCode::CoreCount));
    assert!(found.with_core_count(16).is_some() && found.with_core_count(0).is_none() && found.with_core_count(1025).is_none());
}

/// The number of threads is the usual mistake, and it must never go into the files unasked.
#[test]
fn an_unlikely_number_of_cores_is_doubted() {
    let doubt = |name: &str, code: &str, threads: u16, cores: u16| {
        let mut report = with(windows(), "/CPU/Processor Name", json!(name));
        report["CPU"]["Codename"] = json!(code);
        report["CPU"]["Manufacturer"] = json!(if name.starts_with("AMD") { "AMD" } else { "Intel" });
        let mut found = import_with_all_tables(&report);
        found.profile.cpu.topology.physical_cores = Fact::default();
        found.profile.cpu.topology.logical_processors = Some(threads);
        // The same answer after the person has said yes.
        let doubt = found.core_count_doubt(cores);
        assert_eq!(found.with_core_count(cores).unwrap().core_count_doubt(cores), doubt, "{name}");
        doubt
    };
    let threads = |threads, likely| Some(CoreDoubt::Threads { threads, likely });
    let usual = |cores| ("Intel(R) Core(TM) i5-10210U CPU @ 1.60GHz", "Comet Lake-U", 8, cores);
    let coffee = |cores| ("Intel(R) Core(TM) i5-8400 CPU @ 2.80GHz", "Coffee Lake-S", 6, cores);
    let mixed = |cores| ("13th Gen Intel(R) Core(TM) i5-13600K", "Raptor Lake-S", 20, cores);
    let same = |cores| ("Intel(R) Core(TM) Ultra 9 285K", "Arrow Lake-S", 24, cores);
    let named = |cores| ("AMD Ryzen 7 5800X 8-Core Processor", "Vermeer", 16, cores);
    let word = |cores| ("AMD Ryzen 5 2600 Six-Core Processor", "Pinnacle Ridge", 12, cores);
    let fx = |cores| ("AMD FX(tm)-8350 Eight-Core Processor", "Unknown", 8, cores);
    let nameless = |cores| ("AMD Ryzen 5 5500U with Radeon Graphics", "Lucienne", 12, cores);
    let cores = |cores| ("AMD Ryzen Threadripper PRO 5995WX 64-Cores", "Chagall", 128, cores);
    // Two cores are switched off in the BIOS, so the name is no help.
    let fewer = |cores| ("AMD Ryzen 7 5800X 8-Core Processor", "Vermeer", 6, cores);
    for ((name, code, count, cores), expected) in [
        (usual(4), None), (usual(8), threads(8, Some(4))), (usual(2), threads(8, Some(4))), (usual(6), threads(8, Some(4))),
        (coffee(6), None), (coffee(3), threads(6, Some(6))),
        (mixed(14), None), (mixed(10), None), (mixed(20), threads(20, None)), (mixed(4), threads(20, None)),
        (same(24), None), (same(12), threads(24, Some(24))),
        (named(8), None), (named(16), Some(CoreDoubt::NameSays(8))), (named(4), Some(CoreDoubt::NameSays(8))),
        (word(6), None), (word(12), Some(CoreDoubt::NameSays(6))),
        (fx(8), None), (fx(4), Some(CoreDoubt::NameSays(8))),
        (nameless(6), None), (nameless(12), threads(12, Some(6))), (nameless(8), threads(12, Some(6))),
        (cores(64), None), (cores(128), Some(CoreDoubt::NameSays(64))),
        (fewer(3), None), (fewer(6), threads(6, Some(3))),
    ] {
        assert_eq!(doubt(name, code, count, cores), expected, "{name}: {cores}");
    }
    // The scan has counted them, or there is nothing to compare with.
    assert_eq!(import(&windows()).core_count_doubt(77), None);
    let mut found = import(&with(windows(), "/CPU/Processor Name", json!("Example 1234")));
    found.profile.cpu.topology.physical_cores = Fact::default();
    found.profile.cpu.topology.logical_processors = None;
    assert_eq!(found.core_count_doubt(16), None);
}

#[test]
fn the_shape_is_asked_whenever_it_is_unknown() {
    let platforms = [json!("Desktop"), json!("Laptop"), json!("Unknown"), json!("Tablet"), json!(7), Value::Null];
    let names = ["Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz", "Intel(R) Core(TM) i5-8259U CPU @ 2.30GHz", "Example 1234", ""];
    for (platform, name) in platforms.iter().flat_map(|platform| names.map(|name| (platform, name))) {
        let mut report = with(windows(), "/Motherboard/Platform", platform.clone());
        report["CPU"]["Processor Name"] = json!(name);
        let found = import(&report);
        assert_eq!(asks(&found, QuestionCode::FormFactor), !found.profile.form_factor.is_known(), "{platform} {name}");
    }
}

#[test]
fn a_controller_that_nobody_knows_stays_open() {
    let see = |name: &str, id: &str| {
        let storage = json!({name: {"Bus Type": "PCI", "Device ID": id, "Subsystem ID": "00011234", "Disk Drives": ["EXAMPLE SSD"]}});
        let p = import_with_all_tables(&with(windows(), "/Storage Controllers", storage)).profile;
        (p.storage[0].mode, p.drives[0].behind_vmd_or_raid, p.drives[0].pci.is_some())
    };
    let open = (StorageMode::Other, Tri::Unknown, false);
    for (name, id) in [
        ("Example Controller", "8086-7AFE"), ("Example Controller", "1022-43FF"), ("Example Controller", "1FFE-0001"),
        // One id for several modes, a card that does RAID itself, and a driver that serves both modes.
        ("Example Controller", "1022-780A"), ("FCH SATA Controller [RAID mode]", "1022-43FF"), ("88SE9230 PCIe 2.0 x2 4-port SATA 6 Gb/s RAID Controller", "1B4B-9230"),
        ("Intel(R) Chipset SATA/PCIe RST Premium Controller", "8086-7AFE"), ("Example SATA AHCI/RAID Controller", "8086-7AFE"),
        ("Intel RST VMD NVMe Controller", "8086-7AFE"), ("Example AHCI and IDE Controller", "8086-7AFE"),
    ] {
        assert_eq!(see(name, id), open, "{name} {id}");
    }
    // The name helps only if the tables don't know the id, and Windows writes it in many languages.
    assert_eq!(see("Standardm\u{e4}\u{df}iger NVM Express-Controller", "1FFE-0001"), (StorageMode::Nvme, Tri::No, true));
    assert_eq!(see("Contr\u{f4}leur SATA AHCI standard", "1B4B-9230"), (StorageMode::Ahci, Tri::No, false));
    assert_eq!(see("Standard SATA AHCI Controller", "8086-2822"), (StorageMode::RaidRst, Tri::Yes, false));
    assert_eq!(see("Standard NVM Express Controller", "8086-467F"), (StorageMode::Vmd, Tri::Yes, false));
}

#[test]
fn linux_reports_show_drives_behind_vmd_as_if_they_were_alone() {
    let storage = json!({
        "Volume Management Device NVMe RAID Controller": {"Bus Type": "PCI", "Device ID": "8086-9A0B"},
        "NVMe SSD Controller PM9A1/PM9A3/980PRO": {"Bus Type": "PCI", "Device ID": "144D-A80A", "Disk Drives": ["EXAMPLE NVME"]}
    });
    let mut report = with(windows(), "/Storage Controllers", storage);
    let behind = |report: &Value| import_with_all_tables(report).profile.drives[0].behind_vmd_or_raid;
    // Windows would list it below the VMD controller.
    assert_eq!(behind(&report), Tri::No);
    report["BIOS"].as_object_mut().unwrap().remove("System Type");
    report["BIOS"]["Above 4G Decoding"] = json!("Enabled");
    assert_eq!(behind(&report), Tri::Unknown);
}

#[test]
fn a_drive_below_thunderbolt_or_an_unknown_bridge_may_be_outside() {
    let external = |bridges: &[(&str, &str, &str)], place: &str| {
        let mut report = windows();
        for (name, id, place) in bridges {
            report["System Devices"][name] = json!({"Bus Type": "PCI", "Device ID": id, "PCI Path": place});
        }
        let mut drive = json!({"Bus Type": "PCI", "Device ID": "144D-A80A", "Disk Drives": ["EXAMPLE NVME"]});
        if !place.is_empty() {
            drive["PCI Path"] = json!(place);
        }
        report["Storage Controllers"] = json!({"Standard NVM Express Controller": drive});
        import_with_all_tables(&report).profile.drives[0].external
    };
    let port = ("Port", "8086-A330", "PciRoot(0x0)/Pci(0x1c,0x0)");
    let deep = "PciRoot(0x0)/Pci(0x1c,0x0)/Pci(0x0,0x0)";
    assert_eq!(external(&[port], deep), Tri::No);
    assert_eq!(external(&[], "PciRoot(0x0)/Pci(0xe,0x0)"), Tri::No);
    assert_eq!(external(&[], deep), Tri::Unknown);
    assert_eq!(external(&[port], ""), Tri::Unknown);
    assert_eq!(external(&[("Port", "8086-15EA", port.2)], deep), Tri::Unknown);
    assert_eq!(external(&[("Intel(R) Thunderbolt(TM) Port", "8086-FFFE", port.2)], deep), Tri::Unknown);
}
