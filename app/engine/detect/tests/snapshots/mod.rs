//! Made-up PCs as Windows describes them, and small tables for their ids. Nothing was copied
//! from a real PC. Everything private is called SECRET.
#![allow(dead_code)]

use hackbook_data::{AudioLayout, ChipsetTable, GpuFacts, GpuTable, HardwareData, PciGroup, TouchpadGroup};
use hackbook_detect::cpu::{CpuidRegisters, RawCpuid};
use hackbook_detect::windows::raw::{Cores, Descriptor, Names, Partition};
use hackbook_detect::windows::{Device, Disk, MemoryWindow, Screen, Snapshot, Volumes};
use hackbook_types::*;

/// Small tables with just the ids of these tests.
pub fn data() -> HardwareData {
    let gpu = |device: &str, family, name: &str, kind| (device.parse().unwrap(), GpuFacts { family, codename: name.into(), kind });
    let id = |text: &str| text.parse::<PciId>().unwrap();
    HardwareData {
        gpus: GpuTable {
            exact: [
                gpu("8086-3E98", GpuFamily::CoffeeLake, "Coffee Lake", GpuKind::Integrated),
                gpu("8086-8A52", GpuFamily::IceLake, "Ice Lake", GpuKind::Integrated),
                gpu("8086-9A49", GpuFamily::IntelXeLp, "Tiger Lake", GpuKind::Integrated),
                gpu("1002-73FF", GpuFamily::Navi23, "Navi 23", GpuKind::Discrete),
                gpu("1002-67DF", GpuFamily::Polaris10, "Ellesmere", GpuKind::Discrete),
            ]
            .into(),
            prefixes: vec![],
        },
        pci_groups: [
            (PciGroup::IntelVmd, [id("8086-9A0B")].into()),
            (PciGroup::IntelRaid, [id("8086-2822")].into()),
            (PciGroup::SataAhci, [id("8086-8C02")].into()),
            (PciGroup::ThunderboltBridge, [id("8086-15EA")].into()),
            (PciGroup::EthernetIntelMausi, [id("8086-15BC")].into()),
            (PciGroup::WifiIntel, [id("8086-34F0")].into()),
        ]
        .into(),
        chipsets: ChipsetTable {
            by_bridge: [(id("8086-A305"), "Z390".into()), (id("8086-3482"), "Ice Lake-LP".into())].into(),
            amd_series: [(id("1022-43EE"), "500 Series".into())].into(),
            amd_names: ["B550".into(), "X670".into(), "X670E".into()].into(),
            classes: [("Z390".into(), ChipsetClass::Intel300), ("B550".into(), ChipsetClass::Amd500)].into(),
            ..ChipsetTable::default()
        },
        touchpads: [("SYN1234".into(), TouchpadGroup::SynapticsRmi)].into(),
        codecs: [(PciId::new(0x10ec, 0x1168), ["Example - Realtek ALC S1220A", "Example - ALC S1220A for ALC9999", "Example"])]
            .map(|(id, comments)| (id, comments.iter().zip(1..).map(|(comment, id)| AudioLayout { id, comment: (*comment).into() }).collect()))
            .into(),
        ..HardwareData::default()
    }
}

pub const EFI: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
pub const RESERVED: &str = "e3c9e316-0b5c-4db8-817d-f92df00215ae";
pub const DATA: &str = "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7";
pub const LINUX: &str = "0fc63daf-8483-4772-8e79-3d69d8477de4";
pub const SATA: u32 = 11;
pub const USB: u32 = 7;
pub const RAID: u32 = 8;
pub const NVME: u32 = 17;

pub const KEYBOARD: &str = "4d36e96b-e325-11ce-bfc1-08002be10318";
pub const MOUSE: &str = "4d36e96f-e325-11ce-bfc1-08002be10318";
pub const NET: &str = "4d36e972-e325-11ce-bfc1-08002be10318";
pub const BLUETOOTH: &str = "e0cbf06c-cd8b-4647-bb8a-263b43f0f974";
pub const BIOMETRIC: &str = "53d29ef7-377c-4d14-864b-eb3a85769359";

pub fn text(value: &str) -> Option<String> {
    Some(value.to_owned())
}

/// Family, model and stepping as in the registers of the processor, with AVX2.
pub fn cpuid(vendor: &str, brand: &str, (family, model, stepping): (u32, u32, u32)) -> RawCpuid {
    let word = |text: &str, at: usize| {
        let mut bytes = [0u8; 4];
        text.bytes().skip(at).take(4).enumerate().for_each(|(at, byte)| bytes[at] = byte);
        u32::from_le_bytes(bytes)
    };
    let row = |at: usize| CpuidRegisters { eax: word(brand, at), ebx: word(brand, at + 4), ecx: word(brand, at + 8), edx: word(brand, at + 12) };
    let (base, extended) = if family > 15 { (15, family - 15) } else { (family, 0) };
    RawCpuid {
        leaf0: CpuidRegisters { eax: 22, ebx: word(vendor, 0), edx: word(vendor, 4), ecx: word(vendor, 8) },
        leaf1: CpuidRegisters {
            eax: extended << 20 | (model >> 4) << 16 | base << 8 | (model & 15) << 4 | stepping,
            ebx: 0,
            ecx: 1 | 1 << 9 | 1 << 19 | 1 << 20 | 1 << 28,
            edx: 1 | 1 << 25 | 1 << 26,
        },
        leaf7: Some(CpuidRegisters { ebx: 1 << 5, ..CpuidRegisters::default() }),
        extended1: Some(CpuidRegisters { edx: 1 << 29, ..CpuidRegisters::default() }),
        brand: Some([row(0), row(16), row(32)]),
    }
}

/// Builds a snapshot. Every PC has a root bridge at [`Pc::BRIDGE`].
pub struct Pc(pub Snapshot);

impl Pc {
    pub const BRIDGE: usize = 1;

    pub fn new(chassis: u8, system: (&str, &str), board: (&str, &str)) -> Pc {
        let mut pc = Pc(Snapshot {
            is_x86_64: Some(true),
            is_repair_system: Some(false),
            started_with_uefi: Some(true),
            secure_boot: Some(false),
            names: Names {
                bios_vendor: text("Example BIOS"),
                bios_version: text("F1"),
                bios_date: text("03/04/2021"),
                system_manufacturer: text(system.0),
                system_model: text(system.1),
                board_manufacturer: text(board.0),
                board_model: text(board.1),
                chassis: Some(chassis),
                ..Names::default()
            },
            disks: Some(vec![]),
            volumes: Volumes { windows: Some(vec![0]), start: Some(vec![0]), mounted: Some(vec![0]) },
            screens: Some(vec![]),
            ..Snapshot::default()
        });
        pc.add(None, Device { bus: "HTREE".into(), ..Device::default() });
        pc.root_bridge("PCIROOT(0)", "PCI0");
        pc
    }

    pub fn add(&mut self, parent: Option<usize>, device: Device) -> usize {
        let class = device.class.map(|class| class.to_owned());
        self.0.devices.push(Device { parent, problem: device.problem.or(Some(0)), class, ..device });
        self.0.devices.len() - 1
    }

    pub fn root_bridge(&mut self, root: &str, name: &str) -> usize {
        let places = vec![root.to_owned(), format!("ACPI(_SB_)#ACPI({name})")];
        let ids = vec![r"ACPI\VEN_PNP&DEV_0A08".into(), r"ACPI\PNP0A08".into(), "*PNP0A08".into()];
        self.add(Some(0), Device { bus: "ACPI".into(), hardware_ids: ids, location_paths: places, ..Device::default() })
    }

    /// A PCI function: `01:00.0`, `8086:a348`, `040300`. All of them have the same subsystem.
    pub fn pci(&mut self, parent: usize, address: &str, id: &str, class: &str, name: &str) -> usize {
        let (bus, rest) = address.split_once(':').unwrap();
        let (slot, function) = rest.split_once('.').unwrap();
        let slot = u32::from_str_radix(slot, 16).unwrap();
        let (vendor, device) = id.split_once(':').unwrap();
        let start = format!(r"PCI\VEN_{}&DEV_{}", vendor.to_uppercase(), device.to_uppercase());
        let step = format!("#PCI({slot:02X}0{function})");
        let places = self.0.devices[parent].location_paths.iter().map(|path| format!("{path}{step}")).collect();
        self.add(Some(parent), Device {
            bus: "PCI".into(),
            hardware_ids: vec![format!("{start}&SUBSYS_56781234&REV_02"), format!("{start}&SUBSYS_56781234"), format!("{start}&CC_{class}"), format!("{start}&CC_{}", &class[..4])],
            compatible_ids: vec![format!("{start}&REV_02"), start.clone(), format!(r"PCI\VEN_{vendor}&CC_{class}"), format!(r"PCI\CC_{class}")],
            name: text(name),
            location_paths: places,
            bus_number: Some(u32::from_str_radix(bus, 16).unwrap()),
            address: Some(slot << 16 | function.parse::<u32>().unwrap()),
            removal_policy: Some(1),
            ..Device::default()
        })
    }

    /// Gives a device a name of its own in ACPI instead of a step below the last one.
    pub fn acpi_name(&mut self, at: usize, name: &str) {
        self.0.devices[at].location_paths[1] = format!("ACPI(_SB_)#ACPI(PCI0)#ACPI({name})");
    }

    /// Something that only ACPI knows. `ids` are its names, the own one first.
    pub fn acpi(&mut self, parent: usize, path: &str, ids: &[&str], class: Option<&str>, name: &str) -> usize {
        self.add(Some(parent), Device {
            bus: "ACPI".into(),
            hardware_ids: ids.iter().take(1).flat_map(|id| [format!(r"ACPI\{id}"), format!("*{id}")]).collect(),
            // The firmware gives this one as a text, and then Windows writes it in another way. Seen on a real laptop.
            compatible_ids: ids.iter().skip(1).flat_map(|id| if id.ends_with("0C50") { vec![format!(r"ACPI\{id}"), id.to_string()] } else { vec![format!("*{id}")] }).collect(),
            class: class.map(str::to_owned),
            name: text(name),
            location_paths: vec![path.split('.').map(|step| format!("ACPI({step})")).collect::<Vec<_>>().join("#")],
            ..Device::default()
        })
    }

    /// A sound chip: `10ec:1168`.
    pub fn codec(&mut self, controller: usize, address: u32, id: &str, subsystem: &str, name: &str) -> usize {
        let (vendor, device) = id.split_once(':').unwrap();
        let start = format!(r"HDAUDIO\FUNC_01&VEN_{}&DEV_{}", vendor.to_uppercase(), device.to_uppercase());
        self.add(Some(controller), Device {
            bus: "HDAUDIO".into(),
            hardware_ids: vec![format!("{start}&SUBSYS_{subsystem}&REV_1001"), format!("{start}&SUBSYS_{subsystem}")],
            compatible_ids: vec![format!("{start}&REV_1001"), start.clone(), r"HDAUDIO\FUNC_01".into()],
            name: text(name),
            address: Some(address),
            ..Device::default()
        })
    }

    pub fn usb_hub(&mut self, controller: usize) -> usize {
        let places = self.0.devices[controller].location_paths.iter().map(|path| format!("{path}#USBROOT(0)")).collect();
        self.add(Some(controller), Device { bus: "USB".into(), hardware_ids: vec![r"USB\ROOT_HUB30".into()], location_paths: places, ..Device::default() })
    }

    /// A USB device at a port of a hub: `8087:0aaa`, and `e0,01,01` for each part.
    pub fn usb(&mut self, hub: usize, port: u8, id: &str, parts: &[&str], name: &str) -> usize {
        let (vendor, product) = id.split_once(':').unwrap();
        let start = format!(r"USB\VID_{}&PID_{}", vendor.to_uppercase(), product.to_uppercase());
        let places = self.0.devices[hub].location_paths.iter().map(|path| format!("{path}#USB({port})")).collect();
        let class = |part: &str| {
            let numbers: Vec<&str> = part.split(',').collect();
            format!(r"USB\Class_{}&SubClass_{}&Prot_{}", numbers[0], numbers[1], numbers[2])
        };
        let own = if let [part] = parts { class(part) } else { r"USB\COMPOSITE".into() };
        let device = self.add(Some(hub), Device {
            bus: "USB".into(),
            hardware_ids: vec![format!("{start}&REV_0100"), start.clone()],
            compatible_ids: vec![own],
            product: text(name),
            location_paths: places,
            ..Device::default()
        });
        if parts.len() > 1 {
            for (number, part) in parts.iter().enumerate() {
                self.add(Some(device), Device { bus: "USB".into(), hardware_ids: vec![format!("{start}&MI_{number:02}")], compatible_ids: vec![class(part)], ..Device::default() });
            }
        }
        device
    }

    /// A part of an input device: `000D`, `0005`.
    pub fn hid(&mut self, owner: usize, page: &str, usage: &str) -> usize {
        let ids = vec![r"HID\VID_1234&PID_5678".into(), format!("HID_DEVICE_UP:{page}_U:{usage}"), "HID_DEVICE".into()];
        self.add(Some(owner), Device { bus: "HID".into(), hardware_ids: ids, ..Device::default() })
    }

    /// A drive. Its number is the next free one.
    pub fn disk(&mut self, parent: usize, bus: u32, enumerator: &str, name: &str, gb: u64, parts: &[(&str, u64)]) -> usize {
        let device = self.add(Some(parent), Device { bus: enumerator.into(), hardware_ids: vec![format!(r"{enumerator}\Disk{}", name.replace(' ', "_"))], ..Device::default() });
        let disks = self.0.disks.as_mut().unwrap();
        disks.push(Disk {
            device: Some(device),
            number: Some(disks.len() as u32),
            name: text(name),
            bytes: Some(gb * 1_000_000_000),
            is_empty: false,
            descriptor: Descriptor { bus: Some(bus), media_comes_out: Some(false) },
            spins: Some(false),
            partitions: Some(parts.iter().map(|(kind, gb)| Partition { kind: (*kind).into(), is_active: false, bytes: gb * 1_000_000_000 }).collect()),
        });
        disks.len() - 1
    }

    pub fn screen(&mut self, gpu: usize, technology: i32, name: Option<&str>) {
        self.0.screens.as_mut().unwrap().push(Screen {
            gpu: Some(gpu),
            technology,
            is_connected: name.is_some(),
            is_active: name.is_some(),
            name: name.and_then(text),
            resolution: name.map(|_| (2560, 1440)),
            has_edid: None,
        });
    }

    pub fn cpu(&mut self, vendor: &str, brand: &str, id: (u32, u32, u32), cores: u16, threads: u16) {
        self.0.cpuid = Some(cpuid(vendor, brand, id));
        self.0.cores = Some(Cores { packages: 1, efficiency: vec![0; cores.into()], threads });
        (self.0.names.cores, self.0.names.threads) = (Some(cores), Some(threads));
    }

    pub fn memory(&mut self, at: usize, windows: &[(u64, bool)]) {
        self.0.devices[at].memory = windows.iter().map(|(bytes, above_4g)| MemoryWindow { bytes: *bytes, above_4g: *above_4g }).collect();
    }
}

/// The PC of `intel_desktop` in `linux.rs`, but with Windows running from its first drive.
pub fn intel_desktop() -> Snapshot {
    let mut pc = Pc::new(3, ("System manufacturer", "System Product Name"), ("Example Boards Co., Ltd.", "Z390 EXAMPLE PRO"));
    pc.cpu("GenuineIntel", "Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz", (6, 158, 10), 6, 12);
    let bridge = Pc::BRIDGE;
    pc.pci(bridge, "00:00.0", "8086:3ec2", "060000", "Intel(R) Host Bridge - 3EC2");
    let peg = pc.pci(bridge, "00:01.0", "8086:1901", "060400", "Intel(R) PCIe Controller (x16) - 1901");
    pc.acpi_name(peg, "PEG0");
    let igpu = pc.pci(bridge, "00:02.0", "8086:3e98", "038000", "Intel(R) UHD Graphics 630");
    pc.acpi_name(igpu, "GFX0");
    let switch = pc.pci(peg, "01:00.0", "1022:1478", "060400", "PCI Express Upstream Switch Port");
    let card = pc.pci(switch, "02:00.0", "1002:73ff", "030000", "AMD Radeon RX 6600");
    pc.memory(card, &[(8 << 30, true), (256 << 20, true), (1 << 20, false)]);
    let hdmi = pc.pci(switch, "02:00.1", "1002:ab28", "040300", "High Definition Audio Controller");
    let xhci = pc.pci(bridge, "00:14.0", "8086:a36d", "0c0330", "Intel(R) USB 3.1 eXtensible Host Controller");
    let sata = pc.pci(bridge, "00:17.0", "8086:a352", "010601", "Standard SATA AHCI Controller");
    pc.pci(bridge, "00:1f.0", "8086:a305", "060100", "Intel(R) LPC Controller (Z390) - A305");
    let sound = pc.pci(bridge, "00:1f.3", "8086:a348", "040300", "High Definition Audio Controller");
    pc.pci(bridge, "00:1f.6", "8086:15bc", "020000", "Intel(R) Ethernet Connection (7) I219-V");
    pc.codec(sound, 0, "10ec:1168", "14620001", "Realtek(R) Audio");
    pc.codec(hdmi, 0, "1002:aa01", "00AA0100", "AMD High Definition Audio Device");
    pc.screen(card, 5, Some("Example 27Q"));
    pc.screen(card, 10, None);
    pc.screen(igpu, 5, None);
    pc.disk(sata, SATA, "SCSI", "EXAMPLE SOLID STATE DISK 500", 500, &[(EFI, 1), (RESERVED, 0), (DATA, 200), (LINUX, 200)]);
    pc.disk(sata, SATA, "SCSI", "EXAMPLE DATA DISK 2TB", 2000, &[(LINUX, 2000)]);
    let hub = pc.usb_hub(xhci);
    let stick = pc.usb(hub, 3, "0781:5581", &["08,06,50"], "Ultra");
    let stick = pc.disk(stick, USB, "USBSTOR", "SanDisk Ultra USB Device", 64, &[(DATA, 64)]);
    pc.0.disks.as_mut().unwrap()[stick].spins = Some(true);
    pc.0
}
