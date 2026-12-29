//! Scans made-up snapshots of Windows. Nothing was copied from a real PC.

use hackbook_detect::windows::raw::Descriptor;
use hackbook_detect::windows::{Device, Disk, Snapshot};
use hackbook_detect::{detect_snapshot, Detection, IssueCode, QuestionCode};
use hackbook_types::*;

mod snapshots;
use snapshots::*;

fn scan(snapshot: &Snapshot) -> Detection {
    let found = detect_snapshot(snapshot, &data());
    // Things that hold for every PC.
    assert_eq!(found.profile.broken_keys(), []);
    assert_eq!(found, detect_snapshot(snapshot, &data()), "the same snapshot must give the same result");
    let json = serde_json::to_string(&found).unwrap();
    assert!(!json.contains("SECRET"), "{json}");
    assert_eq!(serde_json::from_str::<Detection>(&json).unwrap(), found);
    assert_eq!(found.profile.collection.origin, Origin::LiveWindows);
    found
}

fn codes(found: &Detection) -> Vec<IssueCode> {
    found.issues.iter().map(|issue| issue.code).collect()
}

fn asked(found: &Detection) -> Vec<QuestionCode> {
    found.questions.iter().map(|question| question.code).collect()
}

#[test]
fn an_intel_desktop_with_an_amd_card() {
    let found = scan(&intel_desktop());
    let p = &found.profile;
    assert_eq!((p.form_factor.value(), p.has_internal_panel, p.has_battery), (Some(&FormFactor::Desktop), Tri::No, Tri::No));
    assert_eq!(p.board.display_name, "Example Boards Z390 EXAMPLE PRO");
    assert_eq!(p.board.chipset.value().map(|c| c.name.as_str()), Some("Z390"));
    assert_eq!((p.firmware.boot_mode.value(), p.firmware.secure_boot.value()), (Some(&BootMode::Uefi), Some(&SecureBoot::Disabled)));
    assert_eq!((p.firmware.uefi_bitness.value(), p.firmware.memory_above_4g_seen), (Some(&64), Tri::Yes));
    assert_eq!(p.firmware.release_date.as_deref(), Some("2021-03-04"));
    assert_eq!(p.cpu.codename.value(), Some(&CpuCodename::CoffeeLakeS));
    assert_eq!((p.cpu.topology.physical_cores.value(), p.cpu.topology.logical_processors), (Some(&6), Some(12)));

    let card = p.discrete_gpus().next().unwrap();
    assert_eq!((card.name.as_str(), card.family.value(), card.large_bar.value()), ("AMD Radeon RX 6600", Some(&GpuFamily::Navi23), Some(&true)));
    let function = p.pci_function(&card.key).unwrap();
    assert_eq!(function.path.as_ref().unwrap().to_string(), "PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)/Pci(0x0,0x0)");
    assert_eq!((function.subsystem, function.class), (Some(SubsystemId::new(0x1234, 0x5678)), Some(PciClass(0x030000))));
    let place = function.acpi.as_ref().unwrap();
    assert_eq!((place.path.as_str(), place.below.as_slice()), (r"\_SB.PCI0.PEG0", &[(0, 0), (0, 0)][..]));
    let screen = &p.monitors[0];
    assert_eq!((p.monitors.len(), screen.connector.value(), screen.gpu.as_ref()), (1, Some(&Connector::Hdmi), Some(&card.key)));

    let [main, second, stick] = p.drives.as_slice() else { panic!("{:?}", p.drives) };
    assert_eq!((main.holds_running_os, main.in_use, main.holds_windows, main.external), (Tri::Yes, Tri::Yes, Tri::Yes, Tri::No));
    assert_eq!((second.holds_running_os, second.in_use, second.holds_windows), (Tri::No, Tri::No, Tri::Unknown));
    assert_eq!([main, second, stick].map(|d| (d.holds_linux, d.has_start_area)), [(Tri::Yes, Tri::Yes), (Tri::Yes, Tri::No), (Tri::No, Tri::No)]);
    assert_eq!((stick.model.as_str(), stick.external, stick.rotational), ("SanDisk Ultra", Tri::Yes, Tri::Unknown));
    assert_eq!(p.storage.iter().map(|c| (c.mode, c.hides_nvme.value(), c.holds_running_os)).collect::<Vec<_>>(), [(StorageMode::Ahci, Some(&false), Tri::Yes)]);

    let sound = &p.audio[0];
    // Windows only says "Realtek(R) Audio".
    assert_eq!(sound.name, "Realtek ALCS1220");
    assert_eq!((sound.role, sound.id, sound.subsystem), (AudioRole::AnalogueCodec, Some(HwId::Codec(PciId::new(0x10ec, 0x1168))), Some(SubsystemId::new(0x1462, 1))));
    assert_eq!((sound.key.as_str(), sound.revision), ("pci:0000:00:1f.3/codec.0", None));
    assert_eq!((asked(&found), codes(&found)), (vec![], vec![]));
}

fn ryzen() -> Pc {
    let mut pc = Pc::new(3, ("Example", "MS-0000"), ("Example", "EXAMPLE GAMING B550M-PLUS"));
    pc.cpu("AuthenticAMD", "AMD Ryzen 7 5800X 8-Core Processor", (25, 33, 0), 8, 16);
    pc.0.secure_boot = Some(true);
    let bridge = pc.pci(Pc::BRIDGE, "00:01.2", "1022:1483", "060400", "PCI-to-PCI Bridge");
    let port = pc.pci(Pc::BRIDGE, "00:01.1", "1022:1483", "060400", "PCI-to-PCI Bridge");
    let xhci = pc.pci(bridge, "01:00.0", "1022:43ee", "0c0330", "AMD USB 3.10 eXtensible Host Controller");
    pc.pci(bridge, "01:00.1", "1022:43eb", "010601", "Standard SATA AHCI Controller");
    let card = pc.pci(Pc::BRIDGE, "00:03.1", "10de:2204", "030000", "Microsoft Basic Display Adapter");
    pc.0.devices[card].service = text("BasicDisplay");
    pc.screen(card, -1, Some("Example 27Q"));
    let nvme = pc.pci(port, "02:00.0", "15b7:5006", "010802", "Standard NVM Express Controller");
    pc.disk(nvme, NVME, "SCSI", "EXAMPLE NVME 1TB", 1000, &[(EFI, 1), (DATA, 999)]);
    let hub = pc.usb_hub(xhci);
    let chip = pc.usb(hub, 4, "8087:0aaa", &["e0,01,01", "e0,01,01"], "");
    // Paired things, and what they bring along. Of them, only the kind is ever read.
    let paired = pc.add(Some(chip), Device { bus: "BTHENUM".into(), ..Device::default() });
    pc.hid(paired, "0001", "0002");
    pc
}

#[test]
fn a_ryzen_desktop_without_a_graphics_driver() {
    let found = scan(&ryzen().0);
    let p = &found.profile;
    assert_eq!((p.cpu.codename.value(), p.cpu.topology.physical_cores.value()), (Some(&CpuCodename::Vermeer), Some(&8)));
    assert_eq!(p.board.chipset.value().map(|c| (c.name.as_str(), c.precision)), Some(("B550", ChipsetPrecision::Exact)));
    assert_eq!(p.firmware.secure_boot.value(), Some(&SecureBoot::Enabled));
    assert_eq!((p.gpus[0].name.as_str(), p.gpus[0].kind.value()), ("NVIDIA device (10DE-2204)", Some(&GpuKind::Discrete)));
    // Without a driver, Windows does not know the connector. So we ask.
    assert_eq!((p.monitors.len(), asked(&found)), (0, vec![QuestionCode::ScreenConnector]));
    let drive = &p.drives[0];
    assert_eq!((drive.pci, drive.holds_running_os, drive.behind_vmd_or_raid), (Some(PciId::new(0x15b7, 0x5006)), Tri::Yes, Tri::No));
    assert_eq!(p.storage.iter().map(|c| (c.mode, c.holds_running_os)).collect::<Vec<_>>(), [(StorageMode::Ahci, Tri::No), (StorageMode::Nvme, Tri::Yes)]);
    let radio = &p.bluetooth[0];
    assert_eq!((p.bluetooth.len(), radio.name.as_str(), radio.bus, radio.key.as_str()), (1, "USB device (8087-0AAA)", Bus::Usb, "usb:1-4"));
    assert_eq!((p.input[0].name.as_str(), p.input[0].kind, p.input[0].internal), ("Bluetooth device", InputKind::Mouse, Tri::No));
}

/// A laptop with an Intel chip for the screen and an NVIDIA chip without any output.
fn laptop() -> Pc {
    let mut pc = Pc::new(10, ("Example Computer Inc.", "Example Book 15"), ("Example Computer Inc.", "EB15"));
    pc.cpu("GenuineIntel", "11th Gen Intel(R) Core(TM) i7-1165G7 @ 2.80GHz", (6, 140, 1), 4, 8);
    let igpu = pc.pci(Pc::BRIDGE, "00:02.0", "8086:9a49", "030000", "Intel(R) Iris(R) Xe Graphics");
    let port = pc.pci(Pc::BRIDGE, "00:06.0", "8086:9a09", "060400", "Intel(R) PCIe Controller");
    pc.pci(port, "01:00.0", "10de:1f9d", "030200", "NVIDIA GeForce GTX 1650");
    let xhci = pc.pci(Pc::BRIDGE, "00:14.0", "8086:a0ed", "0c0330", "Intel(R) USB 3.20 eXtensible Host Controller");
    pc.pci(Pc::BRIDGE, "00:14.3", "8086:34f0", "028000", "Intel(R) Wi-Fi 6 AX201");
    let bus = pc.pci(Pc::BRIDGE, "00:15.0", "8086:a0e8", "0c8000", "Intel(R) Serial IO I2C Host Controller");
    let isa = pc.pci(Pc::BRIDGE, "00:1f.0", "8086:3482", "060100", "Intel(R) LPC Controller");
    let sound = pc.pci(Pc::BRIDGE, "00:1f.3", "8086:a0c8", "040100", "Intel(R) Smart Sound Technology");
    pc.codec(sound, 2, "8086:2812", "80860101", "Intel(R) Display Audio");
    let codec = pc.codec(sound, 0, "10ec:0256", "10280A20", "Realtek(R) Audio");
    pc.0.devices[codec].bus = "INTELAUDIO".into();
    pc.acpi(Pc::BRIDGE, "_SB_.PCI0.BAT0", &["PNP0C0A"], None, "Microsoft ACPI-Compliant Control Method Battery");
    pc.acpi(isa, "_SB_.PCI0.LPCB.PS2K", &["EXA0001", "PNP0303"], Some(KEYBOARD), "Standard PS/2 Keyboard");
    let pad = pc.acpi(bus, "_SB_.PCI0.I2C1.TPD0", &["SYNA7DB5", "PNP0C50"], None, "I2C HID Device");
    pc.hid(pad, "000D", "0005");
    pc.hid(pad, "0001", "0002");
    pc.screen(igpu, 11, Some("Example Panel"));
    pc.screen(igpu, 5, None);
    let hub = pc.usb_hub(xhci);
    let reader = pc.usb(hub, 7, "1234:0042", &["ff,00,00"], "Example Reader");
    pc.0.devices[reader].class = text(BIOMETRIC);
    let camera = pc.usb(hub, 5, "1234:0043", &["0e,01,00", "01,01,00"], "Example Webcam");
    assert!(camera > reader);
    pc
}

#[test]
fn a_laptop_with_two_graphics_chips() {
    let mut pc = laptop();
    let nvme = pc.pci(Pc::BRIDGE, "00:1d.0", "15b7:5011", "010802", "Standard NVM Express Controller");
    pc.disk(nvme, NVME, "SCSI", "NVMe EXAMPLE 512 SCSI Disk Device", 512, &[(EFI, 1), (DATA, 500)]);
    let found = scan(&pc.0);
    let p = &found.profile;
    assert_eq!((p.form_factor.value(), p.has_internal_panel, p.has_battery), (Some(&FormFactor::Laptop), Tri::Yes, Tri::Yes));
    assert_eq!(p.gpus.iter().map(|gpu| (gpu.name.as_str(), gpu.kind.or_unknown())).collect::<Vec<_>>(), [
        ("NVIDIA GeForce GTX 1650", GpuKind::Discrete), ("Intel Iris Xe Graphics", GpuKind::Integrated),
    ]);
    let panel = &p.monitors[0];
    assert_eq!((panel.connector.value(), panel.internal_panel, panel.gpu.as_ref()), (Some(&Connector::EmbeddedDisplayPort), Tri::Yes, Some(&p.gpus[1].key)));
    assert_eq!((p.network[0].kind, p.network[0].link), (NetKind::WiFi, Tri::Unknown));
    // The chip at the lower address is the first one, on whichever of the two buses it is.
    let sound: Vec<_> = p.audio.iter().map(|device| (device.key.as_str(), device.role)).collect();
    assert_eq!(sound, [
        ("pci:0000:00:1f.3/codec.0", AudioRole::AnalogueCodec), ("pci:0000:00:1f.3/codec.1", AudioRole::DisplayAudio), ("usb:1-5", AudioRole::Usb),
    ]);
    assert_eq!(p.audio[0].subsystem, Some(SubsystemId::new(0x1028, 0x0a20)));

    let [keyboard, pad] = p.input.as_slice() else { panic!("{:?}", p.input) };
    assert_eq!((keyboard.kind, keyboard.transport, keyboard.internal, keyboard.acpi_hid.as_deref()), (InputKind::Keyboard, Bus::Ps2, Tri::Yes, Some("EXA0001")));
    assert_eq!((pad.kind, pad.transport, pad.acpi_hid.as_deref()), (InputKind::Touchpad, Bus::I2c, Some("SYNA7DB5")));
    assert_eq!(pad.acpi_path.as_ref().unwrap().as_str(), r"\_SB.PCI0.I2C1.TPD0");
    assert!(p.other.iter().any(|device| device.kind == PeripheralKind::FingerprintReader && device.key.as_str() == "usb:1-7"));
    assert_eq!(p.drives[0].model, "NVMe EXAMPLE 512");
    let battery = p.acpi_devices.iter().find(|device| device.hid == "PNP0C0A").unwrap();
    assert_eq!((battery.path.as_ref().unwrap().as_str(), battery.uid.as_ref()), (r"\_SB.PCI0.BAT0", None));
}

#[test]
fn a_built_in_screen_may_be_hidden() {
    let panel = |unused: bool| {
        let mut pc = ryzen();
        // The maker did not fill in the shape.
        pc.0.names.chassis = None;
        let card = pc.0.devices.iter().position(|device| device.service.is_some()).unwrap();
        pc.0.devices[card].service = None;
        pc.0.screens = Some(vec![]);
        pc.screen(card, 5, Some("Example 27Q"));
        if unused {
            pc.screen(card, 10, None);
        }
        scan(&pc.0).profile.has_internal_panel
    };
    assert_eq!((panel(true), panel(false)), (Tri::No, Tri::Unknown));
}

#[test]
fn a_screen_that_is_not_there_is_left_out_on_a_desktop() {
    // 6: LVDS.
    let panel = |has_edid: Option<bool>, other: bool| {
        let mut pc = ryzen();
        let card = pc.0.devices.iter().position(|device| device.service.is_some()).unwrap();
        pc.0.devices[card].service = None;
        pc.0.screens = Some(vec![]);
        if other {
            pc.screen(card, 5, Some("Example 27Q"));
        }
        pc.screen(card, 6, None);
        let ghost = pc.0.screens.as_mut().unwrap().last_mut().unwrap();
        (ghost.is_connected, ghost.has_edid) = (true, has_edid);
        scan(&pc.0).profile.has_internal_panel
    };
    assert_eq!(panel(Some(false), true), Tri::No);
    // A real one, one that Windows says nothing about, and the only screen of a PC.
    assert_eq!([panel(Some(true), true), panel(None, true), panel(Some(false), false)], [Tri::Yes; 3]);
}

#[test]
fn a_ps2_touchpad_is_no_mouse() {
    let mut both = laptop();
    let isa = both.0.devices.iter().position(|device| device.name.as_deref() == Some("Intel(R) LPC Controller")).unwrap();
    both.acpi(isa, "_SB_.PCI0.LPCB.PS2M", &["SYN1234", "PNP0F13"], Some(MOUSE), "Synaptics SMBus TouchPad");
    let pad = |snapshot: &Snapshot| scan(snapshot).profile.input.into_iter().find(|device| device.acpi_hid.as_deref() == Some("SYN1234"));
    let found = pad(&both.0).unwrap();
    assert_eq!((found.kind, found.transport, found.internal, found.smbus_capable), (InputKind::Touchpad, Bus::Ps2, Tri::Yes, Tri::Yes));
    assert_eq!(pad(&laptop().0), None);
    // A mouse in the round socket of a desktop stays one, and may be built in or not.
    let mut desktop = ryzen();
    desktop.acpi(Pc::BRIDGE, "_SB_.PCI0.PS2M", &["PNP0F03"], Some(MOUSE), "PS/2 Compatible Mouse");
    let input = scan(&desktop.0).profile.input;
    assert!(input.iter().any(|device| (device.kind, device.transport, device.internal) == (InputKind::Mouse, Bus::Ps2, Tri::No)));
}

#[test]
fn drives_behind_vmd_and_raid() {
    // Intel's driver shows the drive directly below the VMD controller.
    let mut pc = laptop();
    let vmd = pc.pci(Pc::BRIDGE, "00:0e.0", "8086:9a0b", "010400", "Intel RST VMD Controller 9A0B");
    pc.disk(vmd, RAID, "SCSI", "NVMe EXAMPLE 512", 512, &[(EFI, 1), (DATA, 500)]);
    let found = scan(&pc.0);
    let controller = &found.profile.storage[0];
    assert_eq!((controller.mode, controller.hides_nvme.value(), controller.holds_running_os), (StorageMode::Vmd, Some(&true), Tri::Yes));
    assert_eq!(found.profile.drives[0].behind_vmd_or_raid, Tri::Yes);
    assert!(codes(&found).contains(&IssueCode::DrivesBehindRaidOrVmd));

    // Or it shows a PCI bus of its own behind it. That way does not exist for the firmware.
    let mut pc = laptop();
    let vmd = pc.pci(Pc::BRIDGE, "00:0e.0", "8086:9a0b", "010400", "Intel RST VMD Controller 9A0B");
    let nvme = pc.pci(vmd, "e1:00.0", "15b7:5011", "010802", "Standard NVM Express Controller");
    pc.disk(nvme, NVME, "SCSI", "EXAMPLE 512", 512, &[(EFI, 1), (DATA, 500)]);
    let found = scan(&pc.0);
    let p = &found.profile;
    assert_eq!(p.storage.iter().map(|c| (c.mode, c.holds_running_os)).collect::<Vec<_>>(), [(StorageMode::Vmd, Tri::Yes), (StorageMode::Nvme, Tri::Yes)]);
    let drive = &p.drives[0];
    let function = p.pci_function(drive.controller.as_ref().unwrap()).unwrap();
    assert_eq!((drive.behind_vmd_or_raid, function.path.as_ref(), function.root_uid.value()), (Tri::Yes, None, None));

    // RAID mode hides an NVMe drive, but not a normal one.
    let raid = |name: &str| {
        let mut pc = laptop();
        let raid = pc.pci(Pc::BRIDGE, "00:17.0", "8086:2822", "010400", "Intel RST Premium Controller");
        pc.disk(raid, RAID, "SCSI", name, 512, &[(EFI, 1), (DATA, 500)]);
        let controller = scan(&pc.0).profile.storage.remove(0);
        (controller.mode, controller.hides_nvme.value().copied())
    };
    assert_eq!(raid("NVMe EXAMPLE 512"), (StorageMode::RaidRst, Some(true)));
    assert_eq!(raid("EXAMPLE HDD 1TB"), (StorageMode::RaidRst, None));
}

#[test]
fn an_old_pc_with_a_legacy_start() {
    let mut pc = Pc::new(3, ("Example", "Old One"), ("Example", "EXAMPLE H87"));
    pc.cpu("GenuineIntel", "Intel(R) Core(TM) i5-4570 CPU @ 3.20GHz", (6, 60, 3), 4, 4);
    (pc.0.started_with_uefi, pc.0.secure_boot) = (Some(false), None);
    let sata = pc.pci(Pc::BRIDGE, "00:1f.2", "8086:8c02", "010601", "Standard SATA AHCI Controller");
    let disk = pc.disk(sata, SATA, "IDE", "EXAMPLE HDD 1TB ATA Device", 1000, &[("0x7", 1), ("0x7", 999)]);
    pc.0.disks.as_mut().unwrap()[disk].spins = Some(true);
    let found = scan(&pc.0);
    let firmware = &found.profile.firmware;
    assert_eq!((firmware.boot_mode.value(), firmware.secure_boot.value()), (Some(&BootMode::Legacy), Some(&SecureBoot::NotSupported)));
    // The firmware may still know UEFI, and nobody can see its width from here.
    assert_eq!(firmware.uefi_bitness.value(), None);
    let drive = &found.profile.drives[0];
    assert_eq!((drive.model.as_str(), drive.rotational, drive.holds_windows, drive.holds_running_os), ("EXAMPLE HDD 1TB", Tri::Yes, Tri::Yes, Tri::Yes));
}

#[test]
fn nothing_known_is_not_the_same_as_no() {
    let found = scan(&Snapshot::default());
    let p = &found.profile;
    assert_eq!((p.has_battery, p.has_internal_panel, p.cpu.features.x86_64), (Tri::Unknown, Tri::Unknown, Tri::Unknown));
    assert_eq!((p.firmware.boot_mode.value(), p.firmware.secure_boot.value(), p.firmware.uefi_bitness.value()), (None, None, None));
    assert_eq!((p.firmware.memory_above_4g_seen, p.collection.windows_pe, p.form_factor.value()), (Tri::Unknown, Tri::Unknown, None));
    assert!(codes(&found).contains(&IssueCode::NoMonitorInformation));
}

#[test]
fn windows_on_arm_and_the_repair_system() {
    let mut pc = ryzen();
    (pc.0.is_x86_64, pc.0.is_repair_system) = (Some(false), Some(true));
    let p = scan(&pc.0).profile;
    assert_eq!((p.cpu.features.x86_64, p.collection.windows_pe, p.firmware.uefi_bitness.value()), (Tri::No, Tri::Yes, None));
}

#[test]
fn cores_that_are_switched_off() {
    let mut pc = ryzen();
    // "Number of processors" in the start options of Windows.
    pc.0.cores = Some(raw_cores(vec![0; 4], 8));
    let found = scan(&pc.0);
    let topology = &found.profile.cpu.topology;
    assert_eq!((topology.physical_cores.value(), topology.physical_cores.reason(), topology.logical_processors), (None, Some(UnknownReason::Conflict), Some(16)));
    assert!(codes(&found).contains(&IssueCode::SomeCoresOff));

    // Two kinds of core, but only Intel's matter.
    let mut pc = laptop();
    pc.0.cores = Some(raw_cores(vec![1, 1, 0, 0], 6));
    let topology = scan(&pc.0).profile.cpu.topology;
    assert_eq!((topology.physical_cores.value(), topology.performance_cores, topology.efficiency_cores), (Some(&4), Some(2), Some(2)));
    let mut pc = ryzen();
    pc.0.cores = Some(raw_cores([vec![1; 4], vec![0; 4]].concat(), 16));
    assert_eq!(scan(&pc.0).profile.cpu.topology.performance_cores, None);
}

fn raw_cores(efficiency: Vec<u8>, threads: u16) -> hackbook_detect::windows::raw::Cores {
    hackbook_detect::windows::raw::Cores { packages: 1, efficiency, threads }
}

#[test]
fn addresses_that_cannot_be_right_give_no_path() {
    let mut pc = intel_desktop();
    let card = pc.devices.iter().position(|device| device.name.as_deref() == Some("AMD Radeon RX 6600")).unwrap();
    pc.devices[card].address = Some(0x1f_0006);
    pc.devices[card].bus_number = Some(0);
    // Two devices with one address: neither is believed, but both are still shown.
    let p = scan(&pc).profile;
    let card = p.pci.iter().find(|function| function.id == PciId::new(0x1002, 0x73ff)).unwrap();
    assert_eq!((card.address, card.path.as_ref()), (None, None));
    assert_eq!(p.discrete_gpus().count(), 1);
    assert_eq!(p.pci.len(), 11);
}

#[test]
fn two_root_bridges() {
    let mut pc = Pc::new(3, ("Example", "Big One"), ("Example", "EXAMPLE X"));
    let second = pc.root_bridge("PCIROOT(40)", "S0D1");
    pc.pci(Pc::BRIDGE, "00:03.0", "1002:67df", "030000", "Radeon RX 580");
    pc.pci(second, "40:03.0", "1002:67df", "030000", "Radeon RX 580");
    let p = scan(&pc.0).profile;
    // The number of the second root is not the one of its ACPI name for sure.
    let ways: Vec<_> = p.pci.iter().map(|function| (function.path.is_some(), function.root_uid.value().copied())).collect();
    assert_eq!(ways, [(true, Some(0)), (false, None)]);
}

#[test]
fn only_real_drives_are_listed() {
    let mut pc = ryzen();
    let raid = pc.0.disks.as_ref().unwrap()[0].device.unwrap();
    for bus in [9, 14, 15, 16] {
        pc.disk(raid, bus, "SCSI", "Microsoft Virtual Disk", 100, &[(DATA, 100)]);
    }
    let reader = pc.disk(raid, USB, "USBSTOR", "Example Reader USB Device", 0, &[]);
    pc.0.disks.as_mut().unwrap()[reader] = Disk { is_empty: true, ..pc.0.disks.as_ref().unwrap()[reader].clone() };
    assert_eq!(scan(&pc.0).profile.drives.len(), 1);
}

#[test]
fn built_in_memory_chips_and_cards() {
    // Small PCs have the chip on no PCI bus. It still needs a controller to be shown.
    let mut pc = laptop();
    let host = pc.acpi(Pc::BRIDGE, "_SB_.PCI0.EMMC", &["EXA0D40"], None, "Example eMMC Host");
    pc.disk(host, 13, "SD", "EXAMPLE CHIP 64", 64, &[(EFI, 1), (DATA, 60)]);
    let reader = pc.pci(Pc::BRIDGE, "00:1e.0", "8086:a0c4", "080501", "SD Host Controller");
    pc.disk(reader, 12, "SD", "EXAMPLE CARD", 32, &[(DATA, 32)]);
    let p = scan(&pc.0).profile;
    let modes: Vec<_> = p.storage.iter().map(|c| (c.mode, c.holds_running_os)).collect();
    assert_eq!(modes, [(StorageMode::SdCard, Tri::No), (StorageMode::Emmc, Tri::Yes)]);
    let [chip, card] = p.drives.as_slice() else { panic!("{:?}", p.drives) };
    assert_eq!((chip.controller.as_ref(), chip.behind_vmd_or_raid), (Some(&p.storage[1].key), Tri::No));
    assert_eq!((card.controller.as_ref(), card.external), (Some(&p.storage[0].key), Tri::Yes));
}

#[test]
fn a_system_on_a_joined_volume() {
    let mut pc = ryzen();
    let sata = pc.0.devices.iter().position(|device| device.name.as_deref() == Some("Standard SATA AHCI Controller")).unwrap();
    pc.disk(sata, SATA, "SCSI", "EXAMPLE SECOND", 500, &[(DATA, 500)]);
    let drives = |pc: &Pc| scan(&pc.0).profile.drives.iter().map(|drive| (drive.holds_running_os, drive.in_use)).collect::<Vec<_>>();
    assert_eq!(drives(&pc), [(Tri::Yes, Tri::Yes), (Tri::No, Tri::No)]);
    // Something with a letter lies on a drive that Windows does not list.
    pc.0.volumes.mounted = Some(vec![0, 7]);
    assert_eq!(drives(&pc), [(Tri::Yes, Tri::Yes), (Tri::No, Tri::Unknown)]);
    // Windows itself lies there. Then nobody knows what is below.
    pc.0.volumes.windows = Some(vec![7]);
    assert_eq!(drives(&pc), [(Tri::Yes, Tri::Yes), (Tri::Unknown, Tri::Unknown)]);
    // A part of a joined volume is never called unused.
    let mut pc = ryzen();
    pc.disk(sata, SATA, "SCSI", "EXAMPLE SECOND", 500, &[("e75caf8f-f680-4cee-afa3-b001e56efc2d", 500)]);
    assert_eq!(drives(&pc)[1], (Tri::No, Tri::Unknown));
    // Windows did not tell what it started from. A drive without such a partition is not it.
    pc.0.volumes.start = None;
    assert_eq!(drives(&pc)[1].0, Tri::No);
    pc.0.volumes.windows = None;
    assert_eq!(drives(&pc)[1].0, Tri::Unknown);
}

#[test]
fn an_unknown_drive_stays_unknown() {
    let mut pc = ryzen();
    let device = pc.0.disks.as_ref().unwrap()[0].device;
    pc.0.disks = Some(vec![Disk { device, descriptor: Descriptor::default(), ..Disk::default() }]);
    let p = scan(&pc.0).profile;
    let drive = &p.drives[0];
    assert_eq!((drive.bytes, drive.rotational, drive.external), (None, Tri::Unknown, Tri::Unknown));
    assert_eq!((drive.holds_running_os, drive.in_use, drive.holds_windows), (Tri::Unknown, Tri::Unknown, Tri::Unknown));
    // It could be the drive of the system, so "no" would be a guess for the other controller.
    pc.0.disks = None;
    assert!(scan(&pc.0).profile.storage.iter().all(|controller| controller.holds_running_os.is_unknown()));
}

#[test]
fn a_card_in_a_thunderbolt_box_is_not_called_built_in() {
    let card = |socket: &str| {
        let mut pc = ryzen();
        let port = pc.pci(Pc::BRIDGE, "00:1c.0", socket, "060400", "PCI-to-PCI Bridge");
        pc.pci(port, "05:00.0", "8086:15bc", "020000", "Intel Ethernet");
        scan(&pc.0).profile.network[0].removable
    };
    assert_eq!((card("8086:15ea"), card("8086:a338")), (Tri::Unknown, Tri::No));
}

#[test]
fn names_of_devices() {
    let name = |name: &str| {
        let mut pc = ryzen();
        pc.pci(Pc::BRIDGE, "00:1f.6", "8086:15bc", "020000", name);
        scan(&pc.0).profile.network[0].name.clone()
    };
    assert_eq!(name("@oem1.inf,%e15bc%;Intel(R) Ethernet Connection"), "Intel Ethernet Connection");
    assert_eq!(name("Realtek PCIe GbE"), "Intel Realtek PCIe GbE");
}

#[test]
fn network_on_usb() {
    let mut pc = ryzen();
    let hub = pc.0.devices.iter().position(|device| device.hardware_ids.iter().any(|id| id.contains("ROOT_HUB"))).unwrap();
    let cable = pc.usb(hub, 6, "1234:8153", &["ff,ff,00"], "Example USB LAN");
    pc.0.devices[cable].class = text(NET);
    let p = scan(&pc.0).profile;
    assert_eq!(p.network.iter().map(|card| (card.name.as_str(), card.kind, card.removable)).collect::<Vec<_>>(), [("Example USB LAN", NetKind::Ethernet, Tri::Unknown)]);
    // Newer than every table.
    for name in ["Example 802.11ax WLAN Adapter", "Example Wireless USB", "Example Wi-Fi 7"] {
        pc.0.devices[cable].name = text(name);
        assert_eq!(scan(&pc.0).profile.network[0].kind, NetKind::WiFi, "{name}");
    }
}

#[test]
fn a_radio_that_is_not_on_usb() {
    let mut pc = laptop();
    pc.add(Some(Pc::BRIDGE), Device { bus: "UART".into(), class: text(BLUETOOTH), name: text("Example Radio"), ..Device::default() });
    let p = scan(&pc.0).profile;
    assert_eq!((p.bluetooth.len(), p.bluetooth[0].bus, p.bluetooth[0].name.as_str()), (1, Bus::Other, "Bluetooth radio"));
}
