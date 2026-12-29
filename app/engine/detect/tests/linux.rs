//! Scans made-up systems. Every id, name and size here is invented or a public product
//! id; nothing was copied from a real PC.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use hackbook_detect::{detect_linux_with, detect_snapshot, Blocks, DetectError, Detection, IssueCode, QuestionCode};
use hackbook_types::*;

mod snapshots;
use snapshots::data;

// ---- a small tool to build trees ----------------------------------------

struct Fake {
    root: PathBuf,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Fake {
    fn new(name: &str) -> Fake {
        let root = std::env::temp_dir().join(format!("hackbook-detect-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Fake { root }
    }

    /// The place for a new file. The links in the tree are absolute, so writing through
    /// one would reach the real system. That must never happen.
    fn place(&self, path: &str) -> PathBuf {
        let mut here = self.root.clone();
        for step in path.split('/') {
            assert!(step != "..", "{path} leaves the tree");
            here.push(step);
            assert!(!here.is_symlink(), "{path} goes through a link");
        }
        here
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) -> &Self {
        let path = self.place(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        self
    }

    fn files(&self, dir: &str, files: &[(&str, &str)]) -> &Self {
        files.iter().for_each(|(file, content)| {
            self.write(&format!("{dir}/{file}"), format!("{content}\n"));
        });
        self
    }

    /// An absolute link, as if the folder were the whole system.
    fn link(&self, from: &str, to: &str) -> &Self {
        let from = self.place(from);
        fs::create_dir_all(from.parent().unwrap()).unwrap();
        symlink(format!("/{to}"), from).unwrap();
        self
    }

    fn dmi(&self, chassis: u8, system: (&str, &str), board: (&str, &str)) -> &Self {
        self.files("sys/class/dmi/id", &[
            ("chassis_type", &chassis.to_string()),
            ("sys_vendor", system.0),
            ("product_name", system.1),
            ("board_vendor", board.0),
            ("board_name", board.1),
            ("bios_vendor", "Example BIOS"),
            ("bios_version", "F1"),
            ("bios_date", "03/04/2021"),
            // Must never be read.
            ("product_serial", "SECRET-SERIAL"),
            ("product_uuid", "SECRET-UUID"),
        ])
    }

    fn root_bridge(&self, name: &str, uid: &str) -> &Self {
        self.files(&format!("sys/devices/{name}/firmware_node"), &[("uid", uid), ("path", r"\_SB_.PCI0")])
    }

    /// A PCI function. `dir` is its folder below `sys/devices`.
    fn pci(&self, dir: &str, id: &str, class: &str) -> &Self {
        let (vendor, device) = id.split_once(':').unwrap();
        let address = dir.rsplit('/').next().unwrap();
        let full = format!("sys/devices/{dir}");
        self.files(&full, &[
            ("vendor", &format!("0x{vendor}")),
            ("device", &format!("0x{device}")),
            ("class", &format!("0x{class}")),
            ("subsystem_vendor", "0x1234"),
            ("subsystem_device", "0x5678"),
            ("revision", "0x02"),
        ]);
        self.link(&format!("sys/bus/pci/devices/{address}"), &full)
    }

    /// The data wire of a connector, as newer kernels name it.
    fn wire(&self, card: &str, name: &str, wire: &str) -> &Self {
        self.files(&format!("sys/devices/{card}/{name}/ddc"), &[("name", wire)])
    }

    fn connector(&self, card: &str, name: &str, connected: bool, edid: &[u8]) -> &Self {
        let dir = format!("sys/devices/{card}/{name}");
        self.files(&dir, &[
            ("status", if connected { "connected" } else { "disconnected" }),
            ("enabled", if connected { "enabled" } else { "disabled" }),
            ("modes", if connected { "1920x1080\n1280x720" } else { "" }),
        ]);
        self.write(&format!("{dir}/edid"), edid).link(&format!("sys/class/drm/{name}"), &dir)
    }

    /// A drive with partitions: (type, file system, size in GB).
    fn disk(&self, name: &str, dir: &str, number: u32, gb: u64, model: &str, parts: &[(&str, &str, u64)]) -> &Self {
        let full = format!("sys/devices/{dir}/{name}");
        self.files(&full, &[("size", &(gb * 1_953_125).to_string()), ("dev", &format!("8:{number}")), ("removable", "0")]);
        fs::create_dir_all(self.place(&format!("{full}/holders"))).unwrap();
        self.files(&full, &[("queue/rotational", "0"), ("device/model", model.get(..16.min(model.len())).unwrap())]);
        self.link(&format!("sys/block/{name}"), &full).link(&format!("sys/class/block/{name}"), &full);
        self.write(
            &format!("run/udev/data/b8:{number}"),
            format!("E:ID_MODEL_ENC={}\\x20\\x20\nE:ID_SERIAL_SHORT=SECRET-SERIAL\nE:ID_PART_TABLE_TYPE=gpt\n", model.replace(' ', "\\x20")),
        );
        for (index, (kind, content, gb)) in parts.iter().enumerate() {
            let at = number + 1 + index as u32;
            let part = if name.ends_with(|c: char| c.is_ascii_digit()) { format!("{name}p{}", index + 1) } else { format!("{name}{}", index + 1) };
            let dir = format!("{full}/{part}");
            self.files(&dir, &[("partition", &(index + 1).to_string()), ("size", &(gb * 1_953_125).to_string()), ("dev", &format!("8:{at}"))]);
            fs::create_dir_all(self.place(&format!("{dir}/holders"))).unwrap();
            self.link(&format!("sys/class/block/{part}"), &dir).link(&format!("sys/dev/block/8:{at}"), &dir);
            self.write(&format!("run/udev/data/b8:{at}"), format!("E:ID_PART_ENTRY_TYPE={kind}\nE:ID_FS_TYPE={content}\n"));
        }
        self
    }

    fn mount_root(&self, number: &str, source: &str) -> &Self {
        self.write("proc/self/mountinfo", format!("30 1 {number} / / rw,relatime shared:1 - ext4 {source} rw\n31 30 0:5 / /proc rw - proc proc rw\n"))
    }

    fn cpu(&self, vendor: &str, brand: &str, (family, model, stepping): (u16, u16, u8), cores: u16, threads: u16) -> &Self {
        let mut text = String::new();
        for thread in 0..threads {
            text += &format!(
                "processor\t: {thread}\nvendor_id\t: {vendor}\ncpu family\t: {family}\nmodel\t\t: {model}\nmodel name\t: {brand}\n\
                 stepping\t: {stepping}\nflags\t\t: fpu lm sse sse2 pni ssse3 sse4_1 sse4_2 avx avx2\n\n"
            );
            self.files(&format!("sys/devices/system/cpu/cpu{thread}/topology"), &[
                ("physical_package_id", "0"),
                ("die_id", "0"),
                ("core_id", &(thread % cores).to_string()),
            ]);
        }
        let all = format!("0-{}", threads - 1);
        self.files("sys/devices/system/cpu", &[("present", &all), ("online", &all)]).write("proc/cpuinfo", text)
    }

    fn uefi(&self, secure_boot: u8) -> &Self {
        self.files("sys/firmware/efi", &[("fw_platform_size", "64")]);
        self.write("sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c", [6, 0, 0, 0, secure_boot])
    }

    fn scan(&self) -> Detection {
        let found = detect_linux_with(&self.root, &data()).unwrap();
        // Things that hold for every tree.
        assert_eq!(found.profile.broken_keys(), []);
        assert_eq!(found, detect_linux_with(&self.root, &data()).unwrap(), "the same tree must give the same result");
        let json = serde_json::to_string(&found).unwrap();
        assert!(!json.contains("SECRET"), "{json}");
        assert!(!json.contains(self.root.to_str().unwrap()));
        assert_eq!(serde_json::from_str::<Detection>(&json).unwrap(), found);
        found
    }
}

fn gb_disk(gb: u64) -> u64 {
    gb * 1_000_000_000
}

const EFI: (&str, &str, u64) = ("c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "vfat", 1);
const RESERVED: &str = "e3c9e316-0b5c-4db8-817d-f92df00215ae";
const DATA: &str = "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7";
const LINUX: &str = "0fc63daf-8483-4772-8e79-3d69d8477de4";

/// A screen that calls itself "Example 27Q" and has 2560 x 1440 points.
fn edid() -> Vec<u8> {
    let mut block = vec![0u8; 128];
    block[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
    block[54..62].copy_from_slice(&[1, 0, 0x00, 0, 0xa0, 0xa0, 0, 0x50]);
    block[75] = 0xff;
    block[77..86].copy_from_slice(b"SECRETNO\n");
    block[93] = 0xfc;
    block[95..107].copy_from_slice(b"Example 27Q\n");
    block[127] = block.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)).wrapping_neg();
    block
}

fn codes(found: &Detection) -> Vec<IssueCode> {
    found.issues.iter().map(|issue| issue.code).collect()
}

fn asked(found: &Detection) -> Vec<QuestionCode> {
    found.questions.iter().map(|question| question.code).collect()
}

const Z: &str = "pci0000:00";

// ---- the systems --------------------------------------------------------

fn intel_desktop(name: &str) -> Fake {
    let fake = Fake::new(name);
    fake.dmi(3, ("System manufacturer", "System Product Name"), ("Example Boards Co., Ltd.", "Z390 EXAMPLE PRO"))
        .cpu("GenuineIntel", "Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz", (6, 158, 10), 6, 12)
        .uefi(0)
        .root_bridge(Z, "0")
        .pci(&format!("{Z}/0000:00:00.0"), "8086:3ec2", "060000")
        .pci(&format!("{Z}/0000:00:01.0"), "8086:1901", "060400")
        .pci(&format!("{Z}/0000:00:02.0"), "8086:3e98", "038000")
        .pci(&format!("{Z}/0000:00:01.0/0000:01:00.0"), "1022:1478", "060400")
        .pci(&format!("{Z}/0000:00:01.0/0000:01:00.0/0000:02:00.0"), "1002:73ff", "030000")
        .pci(&format!("{Z}/0000:00:01.0/0000:01:00.0/0000:02:00.1"), "1002:ab28", "040300")
        .pci(&format!("{Z}/0000:00:14.0"), "8086:a36d", "0c0330")
        .pci(&format!("{Z}/0000:00:17.0"), "8086:a352", "010601")
        .pci(&format!("{Z}/0000:00:1f.0"), "8086:a305", "060100")
        .pci(&format!("{Z}/0000:00:1f.3"), "8086:a348", "040300")
        .pci(&format!("{Z}/0000:00:1f.6"), "8086:15bc", "020000");
    let card = format!("sys/devices/{Z}/0000:00:01.0/0000:01:00.0/0000:02:00.0");
    fake.files(&card, &[
        ("boot_vga", "1"),
        ("resource", "0x0000004000000000 0x00000041ffffffff 0x000000000014220c\n0x0000000000000000 0x0000000000000000 0x0000000000000000\n\
            0x0000004200000000 0x000000420fffffff 0x000000000014220c\n0x0 0x0 0x0\n0x000000000000e000 0x000000000000e0ff 0x0000000000040101\n\
            0x00000000a0a00000 0x00000000a0afffff 0x0000000000040200\n0x00000000a0b00000 0x00000000a0b1ffff 0x0000000000046200"),
    ]);
    fake.files(&format!("sys/devices/{Z}/0000:00:02.0/firmware_node"), &[("path", r"\_SB_.PCI0.GFX0")]);
    fake.files(&format!("sys/devices/{Z}/0000:00:01.0/firmware_node"), &[("path", r"\_SB_.PCI0.PEG0")]);
    fake.write("run/udev/data/+pci:0000:02:00.0", "E:ID_VENDOR_FROM_DATABASE=Advanced Micro Devices, Inc. [AMD/ATI]\nE:ID_MODEL_FROM_DATABASE=Navi 23 [Radeon RX 6600]\n");
    let drm = format!("{Z}/0000:00:01.0/0000:01:00.0/0000:02:00.0/drm/card1");
    fake.connector(&drm, "card1-HDMI-A-1", true, &edid()).connector(&drm, "card1-DP-1", false, &[]);
    fake.connector(&format!("{Z}/0000:00:02.0/drm/card0"), "card0-HDMI-A-2", false, &[]);
    fake.disk("sda", &format!("{Z}/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0/block"), 0, 500, "EXAMPLE SOLID STATE DISK 500", &[
        EFI, (RESERVED, "", 0), (DATA, "ntfs", 200), (LINUX, "ext4", 200),
    ]);
    fake.disk("sdb", &format!("{Z}/0000:00:17.0/ata2/host1/target1:0:0/1:0:0:0/block"), 16, 2000, "EXAMPLE DATA DISK 2TB", &[(LINUX, "ext4", 2000)]);
    fake.disk("sdc", &format!("{Z}/0000:00:14.0/usb1/1-3/1-3:1.0/host6/target6:0:0/6:0:0:0/block"), 32, 64, "Ultra", &[(DATA, "exfat", 64)]);
    fake.files(&format!("sys/devices/{Z}/0000:00:14.0/usb1/1-3/1-3:1.0/host6/target6:0:0/6:0:0:0/block/sdc"), &[("device/vendor", "SanDisk"), ("queue/rotational", "1")]);
    fake.mount_root("8:4", "/dev/sda4");
    fake.files("sys/class/power_supply/hidpp_battery_0", &[("type", "Battery"), ("scope", "Device")]);

    // A network cable, and an interface whose name contains its address.
    let net = format!("sys/devices/{Z}/0000:00:1f.6/net/enxSECRETMAC");
    fake.files(&net, &[("carrier", "1"), ("address", "SECRET-MAC"), ("uevent", "INTERFACE=enxSECRETMAC"), ("device/vendor", "0x8086")]);
    fake.link("sys/class/net/enxSECRETMAC", &net);
    fake.files("sys/devices/virtual/net/br0", &[("carrier", "1"), ("address", "SECRET-MAC")]).link("sys/class/net/br0", "sys/devices/virtual/net/br0");

    let codec = "Codec: Realtek ALC1220\nAddress: 0\nVendor Id: 0x10ec1168\nSubsystem Id: 0x14620001\nRevision Id: 0x100101\n\
        Node 0x14 [Pin Complex] wcaps 0x400581: Stereo\n  Pin Default 0x01014010: [Jack] Line Out at Ext Rear\n  Pin Default 0x411111f0: [N/A] Speaker at Ext Rear\n";
    fake.write("proc/asound/card0/codec#0", codec).link("sys/class/sound/card0", &format!("sys/devices/{Z}/0000:00:1f.3/sound/card0"));
    fake.files(&format!("sys/devices/{Z}/0000:00:1f.3/sound/card0"), &[("id", "PCH")]);
    let hdmi = format!("sys/devices/{Z}/0000:00:01.0/0000:01:00.0/0000:02:00.1/hdaudioC1D0");
    fake.files(&hdmi, &[("vendor_id", "0x1002aa01"), ("subsystem_id", "0xaa0100"), ("vendor_name", "ATI"), ("chip_name", "R6xx HDMI")]);
    fake.link("sys/bus/hdaudio/devices/hdaudioC1D0", &hdmi);
    let same = format!("sys/devices/{Z}/0000:00:1f.3/hdaudioC0D0");
    fake.files(&same, &[("vendor_id", "0x10ec1168")]).link("sys/bus/hdaudio/devices/hdaudioC0D0", &same);
    fake
}

#[test]
fn an_intel_desktop_with_an_amd_card() {
    let fake = intel_desktop("intel");
    let found = fake.scan();
    let p = &found.profile;
    assert_eq!(p.form_factor.value(), Some(&FormFactor::Desktop));
    assert_eq!((p.has_internal_panel, p.has_battery), (Tri::No, Tri::No));
    // The system names were never filled in by the maker.
    assert_eq!((p.board.system_manufacturer.as_deref(), p.board.display_name.as_str()), (None, "Example Boards Z390 EXAMPLE PRO"));
    let chipset = p.board.chipset.value().unwrap();
    assert_eq!((chipset.name.as_str(), chipset.class, chipset.precision), ("Z390", ChipsetClass::Intel300, ChipsetPrecision::Exact));
    assert_eq!(p.firmware.release_date.as_deref(), Some("2021-03-04"));
    assert_eq!((p.firmware.boot_mode.or_unknown(), p.firmware.secure_boot.or_unknown()), (BootMode::Uefi, SecureBoot::Disabled));

    assert_eq!(p.cpu.codename.value(), Some(&CpuCodename::CoffeeLakeS));
    assert_eq!((p.cpu.topology.physical_cores.value(), p.cpu.topology.logical_processors), (Some(&6), Some(12)));

    // The card comes first, but nobody has to rely on that.
    assert_eq!(p.gpus.len(), 2);
    let card = p.discrete_gpus().next().unwrap();
    assert_eq!((card.name.as_str(), card.family.value()), ("AMD Radeon RX 6600", Some(&GpuFamily::Navi23)));
    assert_eq!((card.large_bar.value(), card.boot_display), (Some(&true), Tri::Yes));
    assert_eq!(p.firmware.memory_above_4g_seen, Tri::Yes);
    assert_eq!(p.integrated_gpu().unwrap().family.value(), Some(&GpuFamily::CoffeeLake));
    let function = p.pci_function(&card.key).unwrap();
    let path = "PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)/Pci(0x0,0x0)";
    assert_eq!(function.path.as_ref().unwrap().to_string(), path);
    let place = function.acpi.as_ref().unwrap();
    assert_eq!((place.path.as_str(), place.below.as_slice(), place.exact()), (r"\_SB.PCI0.PEG0", &[(0, 0), (0, 0)][..], None));
    let igpu = p.pci_function(&p.integrated_gpu().unwrap().key).unwrap();
    assert_eq!(igpu.acpi.as_ref().unwrap().exact().unwrap().as_str(), r"\_SB.PCI0.GFX0");
    // I/O ports are not memory, and only the first six lines are windows.
    assert_eq!(function.bars.iter().map(|bar| (bar.index, bar.bytes >> 20)).collect::<Vec<_>>(), [(0, 8192), (2, 256), (5, 1)]);

    let screen = &p.monitors[0];
    assert_eq!((p.monitors.len(), screen.name.as_str(), screen.gpu.as_ref()), (1, "Example 27Q", Some(&card.key)));
    assert_eq!(screen.native_resolution.value(), Some(&Resolution { width: 2560, height: 1440 }));
    assert_eq!((screen.connector.value(), screen.internal_panel, screen.active), (Some(&Connector::Hdmi), Tri::No, Tri::Yes));

    assert_eq!(p.storage.len(), 1);
    assert_eq!((p.storage[0].mode, p.storage[0].hides_nvme.value(), p.storage[0].holds_running_os), (StorageMode::Ahci, Some(&false), Tri::Yes));
    let [main, second, stick] = p.drives.as_slice() else { panic!("{:?}", p.drives) };
    // sysfs cuts the name after 16 characters.
    assert_eq!((main.model.as_str(), main.bytes), ("EXAMPLE SOLID STATE DISK 500", Some(gb_disk(500))));
    assert_eq!((main.holds_running_os, main.holds_windows, main.external, main.behind_vmd_or_raid), (Tri::Yes, Tri::Yes, Tri::No, Tri::No));
    assert_eq!((second.holds_running_os, second.holds_windows, second.rotational), (Tri::No, Tri::No, Tri::No));
    assert_eq!([main, second, stick].map(|d| (d.holds_linux, d.has_start_area)), [(Tri::Yes, Tri::Yes), (Tri::Yes, Tri::No), (Tri::No, Tri::No)]);
    assert_eq!((stick.model.as_str(), stick.external, stick.rotational), ("SanDisk Ultra", Tri::Yes, Tri::Unknown));
    assert_eq!(stick.controller.as_ref(), Some(&p.usb[0].key));
    assert_eq!(main.key.as_str(), "pci:0000:00:17.0/drive.0");

    assert_eq!(p.network.len(), 1);
    assert_eq!((p.network[0].kind, p.network[0].link, p.network[0].removable), (NetKind::Ethernet, Tri::Yes, Tri::No));

    assert_eq!(p.audio.len(), 2);
    let sound = p.audio.iter().find(|device| device.role == AudioRole::AnalogueCodec).unwrap();
    assert_eq!((sound.name.as_str(), sound.endpoints.as_slice()), ("Realtek ALC1220", &[AudioEndpoint::LineOut][..]));
    assert_eq!(sound.id, Some(HwId::Codec(PciId::new(0x10ec, 0x1168))));
    assert_eq!((sound.subsystem, sound.key.as_str()), (Some(SubsystemId::new(0x1462, 1)), "pci:0000:00:1f.3/codec.0"));
    assert!(p.audio.iter().any(|device| device.role == AudioRole::DisplayAudio && device.endpoints == [AudioEndpoint::Display]));

    assert_eq!(p.started_through_opencore, Tri::Unknown);
    assert_eq!((asked(&found), codes(&found)), (vec![], vec![]));
}

/// Every value of a profile with its place, without how it was found out.
fn values(place: &str, json: &serde_json::Value, found: &mut std::collections::BTreeMap<String, String>) {
    match json {
        serde_json::Value::Object(map) => {
            for (name, json) in map.iter().filter(|(name, _)| !["source", "confidence", "origin"].contains(&name.as_str())) {
                values(&format!("{place}.{name}"), json, found);
            }
        }
        serde_json::Value::Array(list) => list.iter().enumerate().for_each(|(at, json)| values(&format!("{place}[{at}]"), json, found)),
        other => {
            found.insert(place.to_owned(), other.to_string());
        }
    }
}

/// The same PC from both systems. The differences are those that `WINDOWS.md` lists.
#[test]
fn windows_and_linux_agree_about_one_pc() {
    let all = |found: &Detection| {
        let mut result = std::collections::BTreeMap::new();
        values("", &serde_json::to_value(found).unwrap(), &mut result);
        result
    };
    let linux = all(&intel_desktop("both").scan());
    let windows = all(&detect_snapshot(&snapshots::intel_desktop(), &data()));
    let places: std::collections::BTreeSet<&String> = linux.keys().chain(windows.keys()).collect();
    let different = places.into_iter().filter(|place| linux.get(*place) != windows.get(*place));
    // `.profile.pci[4].name` to `pci.name`
    let short = |place: &String| place.split('[').map(|part| part.split_once(']').map_or(part, |part| part.1)).collect::<String>().replacen(".profile.", "", 1);
    let different: std::collections::BTreeSet<String> = different.map(short).collect();
    let expected = [
        // Only Windows knows the ACPI devices here: the tree of this test has none.
        "acpiDevices.hid", "acpiDevices.path", "acpiDevices.uid",
        // What Windows does not tell.
        "audio.endpoints", "audio.revision", "gpus.bootDisplay", "network.link",
        "pci.bars.above4g", "pci.bars.bytes", "pci.bars.index", "pci.bars.prefetchable",
        // Windows has no file system for us, and it is certain about what it uses itself.
        "drives.holdsWindows", "drives.inUse",
        // The tree of this test has no drivers.
        "pci.enabledInOs",
        // The processor says it, and only Windows has one in this test.
        "cpu.topology.threadNumbers",
        // Every system has names of its own.
        "audio.name", "gpus.name", "network.name", "pci.name", "storage.name", "usb.name",
    ];
    assert_eq!(different, expected.iter().map(|place| (*place).to_owned()).collect());
}

#[test]
fn a_ryzen_desktop() {
    let fake = Fake::new("ryzen");
    let bridge = format!("{Z}/0000:00:01.2");
    fake.dmi(3, ("Example", "MS-0000"), ("Example", "EXAMPLE GAMING B550M-PLUS"))
        .cpu("AuthenticAMD", "AMD Ryzen 7 5800X 8-Core Processor", (25, 33, 0), 8, 16)
        .uefi(1)
        .root_bridge(Z, "0")
        .pci(&bridge, "1022:1483", "060400")
        .pci(&format!("{bridge}/0000:01:00.0"), "1022:43ee", "0c0330")
        .pci(&format!("{bridge}/0000:01:00.1"), "1022:43eb", "010601")
        .pci(&format!("{Z}/0000:00:03.1"), "1022:1483", "060400")
        .pci(&format!("{Z}/0000:00:03.1/0000:06:00.0"), "10de:2204", "030000")
        .pci(&format!("{Z}/0000:00:14.3"), "1022:790e", "060100")
        .pci(&format!("{Z}/0000:00:01.1/0000:02:00.0"), "15b7:5006", "010802")
        .disk("nvme0n1", &format!("{Z}/0000:00:01.1/0000:02:00.0/nvme/nvme0"), 0, 1000, "EXAMPLE NVME 1TB", &[EFI, (LINUX, "crypto_LUKS", 999)]);
    // The system runs from an encrypted volume on the second partition.
    fake.files("sys/devices/virtual/block/dm-0", &[("dm/name", "example-root"), ("size", "1000")]);
    fake.link("sys/dev/block/253:0", "sys/devices/virtual/block/dm-0").link("sys/block/dm-0", "sys/devices/virtual/block/dm-0");
    fake.link("sys/devices/virtual/block/dm-0/slaves/nvme0n1p2", "sys/class/block/nvme0n1p2");
    fake.mount_root("253:0", "/dev/mapper/example-root");
    fake.files("sys/class/power_supply", &[]).files("sys/class/power_supply/AC", &[("type", "Mains")]);

    let found = fake.scan();
    let p = &found.profile;
    assert_eq!((p.cpu.codename.value(), p.cpu.segment.value()), (Some(&CpuCodename::Vermeer), Some(&CpuSegment::Desktop)));
    assert_eq!(p.cpu.topology.physical_cores.value(), Some(&8));
    let chipset = p.board.chipset.value().unwrap();
    assert_eq!((chipset.name.as_str(), chipset.precision), ("B550", ChipsetPrecision::Exact));
    assert_eq!(p.firmware.secure_boot.value(), Some(&SecureBoot::Enabled));
    // A card that is not in the table: NVIDIA makes nothing else, but the family stays unknown.
    assert_eq!((p.gpus[0].kind.value(), p.gpus[0].kind.confidence()), (Some(&GpuKind::Discrete), Some(Confidence::Inferred)));
    assert_eq!((p.gpus[0].family.reason(), p.gpus[0].large_bar.value()), (Some(UnknownReason::NotInTable), None));
    let drive = &p.drives[0];
    assert_eq!((drive.holds_running_os, drive.holds_windows), (Tri::Yes, Tri::No));
    assert_eq!((drive.pci, drive.subsystem), (Some(PciId::new(0x15b7, 0x5006)), Some(SubsystemId::new(0x1234, 0x5678))));
    assert_eq!(p.storage.iter().map(|c| (c.mode, c.holds_running_os)).collect::<Vec<_>>(), [(StorageMode::Ahci, Tri::No), (StorageMode::Nvme, Tri::Yes)]);
    // No screen was visible, so we ask. No codec was found, so we say so.
    assert_eq!(asked(&found), [QuestionCode::ScreenConnector]);
    assert_eq!(codes(&found), [IssueCode::NoMonitorInformation, IssueCode::NoSoundChip]);
}

#[test]
fn an_ice_lake_laptop_with_its_drives_in_raid_mode() {
    let fake = Fake::new("icelake");
    fake.dmi(10, ("Example Computer Inc.", "Example Book 15"), ("Example Computer Inc.", "EB15"))
        .cpu("GenuineIntel", "Intel(R) Core(TM) i5-1035G1 CPU @ 1.00GHz", (6, 126, 5), 4, 8)
        .uefi(1)
        .root_bridge(Z, "0")
        .pci(&format!("{Z}/0000:00:02.0"), "8086:8a52", "030000")
        .pci(&format!("{Z}/0000:00:14.0"), "8086:34ed", "0c0330")
        .pci(&format!("{Z}/0000:00:14.3"), "8086:34f0", "028000")
        .pci(&format!("{Z}/0000:00:15.1"), "8086:34e9", "0c8000")
        .pci(&format!("{Z}/0000:00:17.0"), "8086:282a", "010400")
        .pci(&format!("{Z}/0000:00:1f.0"), "8086:3482", "060100")
        .pci(&format!("{Z}/0000:00:1f.3"), "8086:34c8", "040100")
        .files(&format!("sys/devices/{Z}/0000:00:17.0"), &[("remapped_nvme", "1")])
        .files("sys/class/power_supply/BAT0", &[("type", "Battery")])
        .files("sys/bus/platform/devices/dmic-codec", &[("uevent", "")])
        .connector(&format!("{Z}/0000:00:02.0/drm/card0"), "card0-eDP-1", true, b"damaged");
    fake.disk("sda", &format!("{Z}/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0/block"), 0, 1000, "EXAMPLE HDD 1TB", &[EFI, (LINUX, "ext4", 900)]);
    fake.files(&format!("sys/devices/{Z}/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0/block/sda"), &[("queue/rotational", "1")]);
    fake.mount_root("0:33", "/dev/sda2");

    // The touchpad: one I2C device that shows up as touchpad and as mouse.
    let pad = format!("sys/devices/{Z}/0000:00:15.1/i2c_designware.1/i2c-1/i2c-SYNA7DB5:00");
    fake.files(&format!("{pad}/firmware_node"), &[("hid", "SYNA7DB5"), ("path", r"\_SB_.PCI0.I2C1.TPD0")]);
    fake.files(&format!("sys/devices/{Z}/0000:00:15.1/i2c_designware.1/i2c-1"), &[("name", "Synopsys DesignWare I2C adapter")]);
    let input = |number: u32, dir: &str, name: &str, bus: &str, id: (&str, &str), props: &str, keys: &str, rel: &str, abs: &str| {
        let dir = format!("{dir}/input/input{number}");
        fake.files(&dir, &[("name", name), ("id/bustype", bus), ("id/vendor", id.0), ("id/product", id.1), ("properties", props),
            ("capabilities/key", keys), ("capabilities/rel", rel), ("capabilities/abs", abs)]);
        fake.link(&format!("sys/class/input/input{number}"), &dir);
    };
    input(7, &pad, "SYNA7DB5:00 06CB:CD41 Touchpad", "0018", ("06cb", "cd41"), "1", "420 10000 0 0 0 0", "0", "3");
    input(6, &pad, "SYNA7DB5:00 06CB:CD41 Mouse", "0018", ("06cb", "cd41"), "0", "70000 0 0 0 0", "3", "0");
    let keyboard = "sys/devices/platform/i8042/serio0";
    fake.files(keyboard, &[("firmware_id", "PNP: EXA0001 PNP0303")]);
    input(2, keyboard, "AT Translated Set 2 keyboard", "0011", ("0001", "0001"), "0", "fffffffffffffffe", "0", "0");
    input(1, "sys/devices/platform/LNXPWRBN:00", "Power Button", "0019", ("0000", "0001"), "0", "8000 0", "0", "0");
    // People name their Bluetooth devices after themselves.
    input(9, "sys/devices/pci0000:00/bt", "SECRET NAME's Mouse", "0005", ("046d", "0001"), "0", "70000 0 0 0 0", "3", "0");

    let found = fake.scan();
    let p = &found.profile;
    assert_eq!((p.form_factor.value(), p.has_internal_panel, p.has_battery), (Some(&FormFactor::Laptop), Tri::Yes, Tri::Yes));
    assert_eq!(p.cpu.codename.value(), Some(&CpuCodename::IceLakeU));
    assert_eq!(p.board.chipset.value().map(|c| c.precision), Some(ChipsetPrecision::SeriesOnly));
    assert_eq!(p.monitors[0].native_resolution.value(), Some(&Resolution { width: 1920, height: 1080 }));
    assert_eq!(p.monitors[0].name, "Built-in screen");

    let controller = &p.storage[0];
    assert_eq!((controller.mode, controller.hides_nvme.value()), (StorageMode::RaidRst, Some(&true)));
    let drive = &p.drives[0];
    assert_eq!((drive.behind_vmd_or_raid, drive.holds_running_os, drive.rotational), (Tri::Yes, Tri::Yes, Tri::Yes));
    let issue = found.issues.iter().find(|issue| issue.code == IssueCode::DrivesBehindRaidOrVmd).unwrap();
    assert_eq!((issue.blocks, issue.message.args["startDrive"].as_str()), (Blocks::Nothing, "yes"));

    let wifi = &p.network[0];
    // Nobody knows about the connection: there is no driver.
    assert_eq!((wifi.kind, wifi.link), (NetKind::WiFi, Tri::Unknown));

    let [keyboard, pad, mouse] = p.input.as_slice() else { panic!("{:?}", p.input) };
    assert_eq!((keyboard.kind, keyboard.transport, keyboard.internal), (InputKind::Keyboard, Bus::Ps2, Tri::Yes));
    assert_eq!(keyboard.acpi_hid.as_deref(), Some("EXA0001"));
    assert_eq!((pad.kind, pad.transport, pad.acpi_hid.as_deref()), (InputKind::Touchpad, Bus::I2c, Some("SYNA7DB5")));
    assert_eq!(pad.acpi_path.as_ref().unwrap().as_str(), r"\_SB.PCI0.I2C1.TPD0");
    assert_eq!((mouse.kind, mouse.name.as_str(), mouse.internal), (InputKind::Mouse, "Bluetooth device", Tri::No));

    assert_eq!((p.audio.len(), p.audio[0].role, p.audio[0].bus), (1, AudioRole::DspMicrophones, Bus::IntelSst));
    assert!(codes(&found).contains(&IssueCode::NoSoundChip));
    assert_eq!(asked(&found), []);
}

/// Linux lists only what the firmware offers. Which one of two is chosen says nothing about the PC.
#[test]
fn deep_sleep_is_missing_only_if_linux_says_so() {
    let sleep = |name: &str, modes: Option<&str>, acpi: bool| {
        let fake = intel_desktop(name);
        if let Some(modes) = modes {
            fake.write("sys/power/mem_sleep", modes);
        }
        if acpi {
            fake.write("sys/firmware/acpi/pm_profile", "2\n");
        }
        fake.scan().profile.firmware.deep_sleep.or_unknown()
    };
    assert_eq!(sleep("sleep-light", Some("[s2idle]\n"), true), DeepSleep::NotFound);
    assert_eq!(sleep("sleep-both", Some("[s2idle] deep\n"), true), DeepSleep::Found);
    assert_eq!(sleep("sleep-deep", Some("s2idle [deep]\n"), true), DeepSleep::Found);
    assert_eq!(sleep("sleep-old", Some("[s2idle] shallow\n"), true), DeepSleep::Unknown);
    assert_eq!(sleep("sleep-no-acpi", Some("[s2idle]\n"), false), DeepSleep::Unknown);
    assert_eq!(sleep("sleep-silent", None, true), DeepSleep::Unknown);
}

/// Linux talks to the touchpad over SMBus, where it has no name. The port of the old mouse still knows it.
#[test]
fn a_touchpad_on_smbus_keeps_its_name() {
    let scan = |name: &str, ports: &[(&str, &str)]| {
        let fake = intel_desktop(name);
        let adapter = format!("sys/devices/{Z}/0000:00:1f.4/i2c-7");
        let pad = format!("{adapter}/7-002c/rmi4-00/input/input9");
        fake.files(&adapter, &[("name", "SMBus I801 adapter at efa0")]);
        fake.files(&pad, &[("name", "Synaptics TM3276-022"), ("id/bustype", "001d"), ("id/vendor", "06cb"), ("id/product", "0000"),
            ("properties", "1"), ("capabilities/key", "420 10000 0 0 0 0"), ("capabilities/rel", "0"), ("capabilities/abs", "3")]);
        fake.link("sys/class/input/input9", &pad);
        for (port, names) in ports {
            fake.files(&format!("sys/bus/serio/devices/{port}"), &[("firmware_id", names)]);
        }
        let input = fake.scan().profile.input;
        let pad = input.iter().find(|device| device.kind == InputKind::Touchpad).unwrap();
        assert_eq!((pad.transport, pad.smbus_capable), (Bus::Smbus, Tri::Yes));
        pad.acpi_hid.clone()
    };
    // The keyboard of a ThinkPad has a name of the same kind.
    let keyboard = ("serio0", "PNP: LEN0050 PNP0303");
    assert_eq!(scan("smbus-x280", &[keyboard, ("serio1", "PNP: LEN0097 PNP0f13")]).as_deref(), Some("LEN0097"));
    assert_eq!(scan("smbus-plain", &[keyboard, ("serio1", "PNP: PNP0f13")]), None);
    assert_eq!(scan("smbus-none", &[]), None);
}

/// Only a socket that is HDMI and nothing else counts. Used or not makes no difference.
#[test]
fn the_ports_of_hdmi_sockets() {
    use VideoPort as P;
    let inside = format!("{Z}/0000:00:02.0/drm/card0");
    let card = format!("{Z}/0000:00:01.0/0000:01:00.0/0000:02:00.0/drm/card1");
    let scan = |name: &str, wires: &[(&str, &str)]| {
        let fake = intel_desktop(name);
        fake.wire(&card, "card1-HDMI-A-1", "i915 gmbus dpc");
        for (connector, wire) in wires {
            fake.connector(&inside, connector, false, &[]).wire(&inside, connector, wire);
        }
        let gpus = fake.scan().profile.gpus;
        assert!(gpus.iter().all(|gpu| gpu.vendor() == GpuVendor::Intel || gpu.hdmi_ports.is_empty()));
        gpus.into_iter().find(|gpu| gpu.vendor() == GpuVendor::Intel).unwrap().hdmi_ports
    };
    assert_eq!(scan("ports-none", &[]), []);
    let hdmi = [("card0-HDMI-A-3", "i915 gmbus dpb"), ("card0-HDMI-A-4", "i915 gmbus tc1")];
    assert_eq!(scan("ports-hdmi", &hdmi), [P::B, P::Tc1]);
    assert_eq!(scan("ports-odd", &[("card0-HDMI-A-3", "i915 gmbus misc"), ("card0-HDMI-A-4", "something else")]), []);
    // A socket for both has two connectors on one port.
    let [first, second] = hdmi;
    assert_eq!(scan("ports-both", &[first, second, ("card0-DP-1", "AUX B/DDI B/PHY B")]), [P::Tc1]);
    assert_eq!(scan("ports-usbc", &[first, second, ("card0-DP-1", "AUX C/DDI C/PHY TC1")]), [P::B]);
    // An older kernel does not say which port this one has.
    assert_eq!(scan("ports-old", &[first, second, ("card0-DP-1", "")]), []);
    // The built-in screen is not a socket.
    assert_eq!(scan("ports-panel", &[first, ("card0-eDP-1", "AUX A/DDI A/PHY A")]), [P::B]);
}

/// Some boards say that a screen is on the unused connector for a built-in one.
#[test]
fn a_screen_that_is_not_there_does_not_make_a_desktop_an_all_in_one() {
    let inside = format!("{Z}/0000:00:02.0/drm/card0");
    let scan = |name: &str, edid: &[u8]| {
        let fake = intel_desktop(name);
        fake.connector(&inside, "card0-LVDS-1", true, edid);
        let found = fake.scan();
        (found.profile.has_internal_panel, found.profile.monitors.iter().filter(|m| m.internal_panel.is_yes()).count())
    };
    assert_eq!(scan("ghost", &[]), (Tri::No, 0));
    // A real one says what it is.
    assert_eq!(scan("panel", &edid()), (Tri::Yes, 1));
}

#[test]
fn a_laptop_with_vmd() {
    let fake = Fake::new("vmd");
    let vmd = format!("{Z}/0000:00:0e.0");
    let behind = format!("{vmd}/pci10000:e0/10000:e0:06.0/10000:e1:00.0");
    fake.dmi(10, ("Example", "Book"), ("Example", "BK1"))
        .cpu("GenuineIntel", "11th Gen Intel(R) Core(TM) i7-1165G7 @ 2.80GHz", (6, 140, 1), 4, 8)
        .uefi(1)
        .root_bridge(Z, "0")
        .pci(&format!("{Z}/0000:00:02.0"), "8086:9a49", "030000")
        // This id is not in the table of the test. The second root bridge gives it away.
        .pci(&vmd, "8086:467f", "010400")
        .pci(&format!("{vmd}/pci10000:e0/10000:e0:06.0"), "8086:9a09", "060400")
        .pci(&behind, "15b7:5011", "010802")
        .disk("nvme0n1", &format!("{behind}/nvme/nvme0"), 0, 512, "EXAMPLE NVME 512", &[EFI, (LINUX, "ext4", 500)])
        .mount_root("8:2", "/dev/nvme0n1p2");
    let found = fake.scan();
    let p = &found.profile;
    let by_mode = |mode| p.storage.iter().find(|c| c.mode == mode).unwrap();
    let vmd = by_mode(StorageMode::Vmd);
    assert_eq!((vmd.hides_nvme.value(), vmd.holds_running_os), (Some(&true), Tri::Yes));
    let drive = &p.drives[0];
    assert_eq!((drive.behind_vmd_or_raid, drive.holds_running_os, drive.external), (Tri::Yes, Tri::Yes, Tri::No));
    let nvme = p.pci_function(drive.controller.as_ref().unwrap()).unwrap();
    // The way through VMD is not a UEFI path, so there is none.
    assert_eq!((nvme.key.as_str(), nvme.path.as_ref(), nvme.root_uid.value()), ("pci:10000:e1:00.0", None, None));
    assert_eq!(nvme.acpi, None);
    assert!(codes(&found).contains(&IssueCode::DrivesBehindRaidOrVmd));
    assert_eq!(p.has_internal_panel, Tri::Yes);
}

#[test]
fn a_vmd_controller_is_known_by_its_id() {
    let fake = Fake::new("vmd-id");
    fake.root_bridge(Z, "0").pci(&format!("{Z}/0000:00:0e.0"), "8086:9a0b", "010400");
    let found = fake.scan();
    assert_eq!((found.profile.storage[0].mode, found.profile.storage[0].hides_nvme.value()), (StorageMode::Vmd, Some(&true)));
    assert_eq!(found.profile.storage[0].holds_running_os, Tri::Unknown);
}

#[test]
fn two_equal_cards_on_two_root_bridges() {
    let fake = Fake::new("twins");
    fake.cpu("AuthenticAMD", "AMD Ryzen Threadripper 3970X 32-Core Processor", (23, 49, 0), 4, 4)
        .root_bridge(Z, "0")
        .root_bridge("pci0000:40", "0x1")
        .pci(&format!("{Z}/0000:00:03.1"), "1022:1483", "060400")
        .pci(&format!("{Z}/0000:00:03.1/0000:0a:00.0"), "1002:67df", "030000")
        .pci("pci0000:40/0000:40:01.1", "1022:1483", "060400")
        .pci("pci0000:40/0000:40:01.1/0000:41:00.0", "1002:67df", "030000");
    let screen = "pci0000:40/0000:40:01.1/0000:41:00.0/drm/card1";
    fake.connector(screen, "card1-DP-1", true, &edid());
    let found = fake.scan();
    let p = &found.profile;
    let paths: Vec<String> = p.gpus.iter().map(|gpu| p.pci_function(&gpu.key).unwrap().path.as_ref().unwrap().to_string()).collect();
    assert_eq!(paths, ["PciRoot(0x0)/Pci(0x3,0x1)/Pci(0x0,0x0)", "PciRoot(0x1)/Pci(0x1,0x1)/Pci(0x0,0x0)"]);
    assert_eq!(p.gpus[0].id, p.gpus[1].id);
    // The screen belongs to the second card, although both have the same name and id.
    assert_eq!(p.monitors[0].gpu.as_ref(), Some(&p.gpus[1].key));
    assert_eq!(p.cpu.is_hedt(), Tri::Yes);
}

#[test]
fn an_unknown_root_number_gives_no_path() {
    let card = "0000:40:01.1";
    // Two root bridges without numbers.
    let fake = Fake::new("roots");
    fake.pci(&format!("{Z}/0000:00:02.0"), "8086:3e98", "030000").pci(&format!("pci0000:40/{card}"), "1002:67df", "030000");
    let p = fake.scan().profile;
    assert!(p.pci.iter().all(|function| function.path.is_none() && !function.root_uid.is_known()));

    // Two with the same number cannot be right either.
    let fake = Fake::new("same-roots");
    fake.root_bridge(Z, "0").root_bridge("pci0000:40", "0").pci(&format!("pci0000:40/{card}"), "1002:67df", "030000");
    let p = fake.scan().profile;
    assert_eq!((p.pci[0].path.as_ref(), p.pci[0].root_uid.reason()), (None, Some(UnknownReason::Conflict)));

    // A single one without a number is 0 on every PC we know of. That is a guess, and says so.
    let fake = Fake::new("one-root");
    fake.pci(&format!("{Z}/0000:00:02.0"), "8086:3e98", "030000");
    let p = fake.scan().profile;
    assert_eq!(p.pci[0].path.as_ref().unwrap().to_string(), "PciRoot(0x0)/Pci(0x2,0x0)");
    assert_eq!(p.pci[0].root_uid.confidence(), Some(Confidence::Inferred));
}

#[test]
fn windows_is_only_claimed_with_good_reason() {
    let windows = |parts: &[(&str, &str, u64)], name: &str| {
        let fake = Fake::new(name);
        fake.pci(&format!("{Z}/0000:00:17.0"), "8086:a352", "010601");
        fake.disk("sda", &format!("{Z}/0000:00:17.0/ata1/block"), 0, 500, "EXAMPLE", parts);
        fake.scan().profile.drives[0].holds_windows
    };
    let recovery = ("de94bba4-06d1-4d40-a16a-bfd50179d6ac", "ntfs", 1);
    assert_eq!(windows(&[EFI, (RESERVED, "", 0), (DATA, "BitLocker", 400)], "bitlocker"), Tri::Yes);
    assert_eq!(windows(&[(DATA, "ntfs", 400), recovery], "recovery"), Tri::Yes);
    assert_eq!(windows(&[("0x7", "ntfs", 400), ("0x27", "ntfs", 1)], "mbr"), Tri::Yes);
    // A data disk from Windows, and the remains of an installation next to Linux.
    assert_eq!(windows(&[(RESERVED, "", 0), (DATA, "ntfs", 400)], "data"), Tri::Unknown);
    assert_eq!(windows(&[EFI, (RESERVED, "", 0), (LINUX, "ext4", 400), recovery], "remains"), Tri::Unknown);
    assert_eq!(windows(&[EFI, (LINUX, "ext4", 400)], "linux"), Tri::No);
    // A partition without a record: we cannot know.
    let fake = Fake::new("no-udev");
    fake.pci(&format!("{Z}/0000:00:17.0"), "8086:a352", "010601");
    fake.disk("sda", &format!("{Z}/0000:00:17.0/ata1/block"), 0, 500, "EXAMPLE", &[(LINUX, "ext4", 400)]);
    fs::remove_dir_all(fake.root.join("run")).unwrap();
    assert_eq!(fake.scan().profile.drives[0].holds_windows, Tri::Unknown);
}

#[test]
fn bluetooth_from_realtek_is_no_wifi_stick() {
    let fake = Fake::new("realtek");
    let host = format!("sys/devices/{Z}/0000:00:14.0");
    fake.dmi(3, ("", ""), ("Example", "Board")).root_bridge(Z, "0").pci(&format!("{Z}/0000:00:14.0"), "8086:a36d", "0c0330");
    // A chip that says what it is only by its number, a stick with Wi-Fi alone, and one with both.
    let (own, radio) = (["ff", "ff", "ff"], ["e0", "01", "01"]);
    for (port, id, class) in [(1, "c822", own), (2, "818b", own), (3, "c820", radio)] {
        let dir = format!("{host}/usb1/1-{port}");
        fake.files(&dir, &[("idVendor", "0bda"), ("idProduct", id), ("product", "Example"), ("bDeviceClass", "00")]);
        fake.files(&format!("{dir}/1-{port}:1.0"), &[("bInterfaceClass", class[0]), ("bInterfaceSubClass", class[1]), ("bInterfaceProtocol", class[2])]);
        fake.link(&format!("sys/bus/usb/devices/1-{port}"), &dir);
    }
    // The numbers are in the real tables, not in the small one for tests.
    let p = detect_linux_with(&fake.root, hackbook_data::HardwareData::bundled().unwrap()).unwrap().profile;
    assert_eq!(p.bluetooth.iter().map(|radio| radio.key.as_str()).collect::<Vec<_>>(), ["usb:1-1", "usb:1-3"]);
    assert_eq!(p.network.iter().map(|card| card.key.as_str()).collect::<Vec<_>>(), ["usb:1-2", "usb:1-3"]);
}

#[test]
fn usb_ports_and_usb_devices() {
    let fake = Fake::new("usb");
    let host = format!("sys/devices/{Z}/0000:00:14.0");
    fake.dmi(3, ("", ""), ("Example", "Board")).root_bridge(Z, "0").pci(&format!("{Z}/0000:00:14.0"), "8086:a36d", "0c0330");
    fake.files(&format!("{host}/usb1"), &[("speed", "480"), ("maxchild", "3")]);
    fake.files(&format!("{host}/usb2"), &[("speed", "10000"), ("maxchild", "1")]);
    let port = |hub: u8, number: u8, kind: &str, adr: &str| {
        let dir = format!("{host}/usb{hub}/{hub}-0:1.0/usb{hub}-port{number}");
        fake.files(&dir, &[("connect_type", kind), ("firmware_node/adr", adr)]);
        dir
    };
    let radio_port = port(1, 1, "hardwired", "0x00000001");
    port(1, 2, "hotplug", "0x00000002");
    port(1, 3, "not used", "0x00000003");
    port(2, 1, "hotplug", "0x00000011");
    let device = |place: &str, id: (&str, &str), name: &str, removable: &str, interface: [&str; 3]| {
        let dir = format!("{host}/usb1/{place}");
        fake.files(&dir, &[("idVendor", id.0), ("idProduct", id.1), ("product", name), ("removable", removable), ("bDeviceClass", "00"), ("serial", "SECRET")]);
        fake.files(&format!("{dir}/{place}:1.0"), &[("bInterfaceClass", interface[0]), ("bInterfaceSubClass", interface[1]), ("bInterfaceProtocol", interface[2])]);
        fake.link(&format!("sys/bus/usb/devices/{place}"), &dir);
        dir
    };
    let radio = device("1-1", ("8087", "0aaa"), "Example Radio", "fixed", ["e0", "01", "01"]);
    fake.link(&format!("{radio_port}/device"), &radio);
    let lan = device("1-2.1", ("0bda", "8153"), "USB LAN", "removable", ["ff", "ff", "00"]);
    device("1-2.2", ("1234", "0001"), "Fingerprint Sensor", "removable", ["ff", "00", "00"]);
    device("1-2.3", ("1234", "0002"), "Headset", "removable", ["01", "01", "00"]);
    fake.files(&format!("{lan}/1-2.1:1.0/net/eth0"), &[("carrier", "0"), ("device/bInterfaceClass", "ff")]);
    fake.link("sys/class/net/eth0", &format!("{lan}/1-2.1:1.0/net/eth0"));

    let p = fake.scan().profile;
    let usb = &p.usb[0];
    assert_eq!((usb.kind, usb.all_ports_known), (UsbHostKind::Xhci, Tri::Yes));
    let ports: Vec<_> = usb.ports.iter().map(|port| (port.number, port.speed, port.connector, port.in_use)).collect();
    assert_eq!(ports, [
        (1, UsbSpeed::High, UsbConnector::Internal, Tri::Yes),
        (2, UsbSpeed::High, UsbConnector::Unknown, Tri::No),
        (17, UsbSpeed::SuperPlus, UsbConnector::Unknown, Tri::No),
    ]);
    assert_eq!((p.bluetooth.len(), p.bluetooth[0].key.as_str(), p.bluetooth[0].removable), (1, "usb:1-1", Tri::No));
    let lan = &p.network[0];
    assert_eq!((lan.bus, lan.kind, lan.link, lan.removable, lan.pci.as_ref()), (Bus::Usb, NetKind::Ethernet, Tri::No, Tri::Yes, None));
    assert_eq!((p.other.len(), p.other[0].kind), (1, PeripheralKind::FingerprintReader));
    assert_eq!((p.audio.len(), p.audio[0].role), (1, AudioRole::Usb));
}

#[test]
fn cores_that_are_switched_off() {
    let fake = Fake::new("cores");
    fake.cpu("AuthenticAMD", "AMD Ryzen 7 5800X 8-Core Processor", (25, 33, 0), 8, 16).files("sys/devices/system/cpu", &[("online", "0-3")]);
    let found = fake.scan();
    assert_eq!(found.profile.cpu.topology.physical_cores.reason(), Some(UnknownReason::Conflict));
    assert!(asked(&found).contains(&QuestionCode::CoreCount) && codes(&found).contains(&IssueCode::SomeCoresOff));

    // Without SMT, one thread of every core is left, so the count is still right.
    let fake = Fake::new("smt");
    fake.cpu("AuthenticAMD", "AMD Ryzen 7 5800X 8-Core Processor", (25, 33, 0), 8, 16)
        .files("sys/devices/system/cpu", &[("online", "0-7"), ("smt/control", "off")]);
    assert_eq!(fake.scan().profile.cpu.topology.physical_cores.value(), Some(&8));

    // Two kinds of core: 2 fast ones with two threads each, and 4 small ones.
    let fake = Fake::new("hybrid");
    fake.cpu("GenuineIntel", "12th Gen Intel(R) Core(TM) i5-1235U", (6, 154, 4), 8, 8);
    for (thread, core) in [(0, 0), (1, 0), (2, 1), (3, 1)] {
        fake.files(&format!("sys/devices/system/cpu/cpu{thread}/topology"), &[("core_id", &core.to_string())]);
    }
    fake.files("sys/devices/cpu_core", &[("cpus", "0-3")]).files("sys/devices/cpu_atom", &[("cpus", "4-7")]);
    let cores = fake.scan().profile.cpu.topology;
    assert_eq!((cores.physical_cores.value(), cores.performance_cores, cores.efficiency_cores), (Some(&6), Some(2), Some(4)));
}

#[test]
fn disguised_and_virtual_computers() {
    let fake = Fake::new("opencore");
    fake.dmi(3, ("Acidanthera", "iMac19,1"), ("Acidanthera", "Mac-0000"));
    let found = fake.scan();
    assert_eq!((found.profile.started_through_opencore, found.profile.collection.real_mac), (Tri::Yes, Tri::No));
    assert!(found.issues.iter().any(|issue| issue.code == IssueCode::StartedThroughOpenCore && issue.blocks == Blocks::Everything));

    let fake = Fake::new("virtual");
    fake.dmi(1, ("QEMU", "Standard PC (Q35 + ICH9, 2009)"), ("", "")).pci(&format!("{Z}/0000:00:01.0"), "1af4:1050", "030000");
    let found = fake.scan();
    assert_eq!(found.profile.collection.virtual_machine.as_deref(), Some("QEMU"));
    // Its graphics device is nothing that macOS knows, so it is only in the PCI list.
    assert!(found.profile.gpus.is_empty() && found.profile.pci.len() == 1);
    let codes = codes(&found);
    assert!([IssueCode::VirtualMachine, IssueCode::UnknownGpuMaker, IssueCode::NoGpu].iter().all(|code| codes.contains(code)), "{codes:?}");
    assert_eq!(found.issues[0].blocks, Blocks::Everything);
}

#[test]
fn empty_and_broken_trees() {
    let fake = Fake::new("empty");
    assert_eq!(detect_linux_with(&fake.root, &data()), Err(DetectError::NotALinuxTree { missing: "sys" }));
    assert_eq!(detect_linux_with(Path::new("/does/not/exist"), &data()), Err(DetectError::NotALinuxTree { missing: "sys" }));

    // Nothing but a folder: everything stays unknown, and nothing becomes a "no".
    fs::create_dir_all(fake.root.join("sys/class")).unwrap();
    let found = fake.scan();
    let p = &found.profile;
    assert!(!p.form_factor.is_known() && !p.firmware.boot_mode.is_known() && !p.firmware.secure_boot.is_known());
    assert!(!p.cpu.vendor.is_known() && !p.board.chipset.is_known());
    assert_eq!((p.has_battery, p.has_internal_panel, p.collection.real_mac), (Tri::Unknown, Tri::Unknown, Tri::Unknown));
    assert_eq!(p.cpu.features, CpuFeatures::default());
    assert_eq!(asked(&found), [QuestionCode::FormFactor, QuestionCode::Motherboard, QuestionCode::CoreCount, QuestionCode::ScreenConnector]);
    assert!(codes(&found).starts_with(&[IssueCode::NoGpu, IssueCode::NoStorageController]));
    // The answer about the shape. What the scan could not see of the screens stays open.
    let laptop = found.with_form_factor(FormFactor::Laptop);
    assert_eq!((laptop.profile.form_factor.value(), laptop.profile.has_internal_panel), (Some(&FormFactor::Laptop), Tri::Unknown));
    assert_eq!(asked(&laptop), [QuestionCode::CoreCount, QuestionCode::ScreenConnector]);
    assert_eq!(asked(&found.with_form_factor(FormFactor::MiniPc)), [QuestionCode::Motherboard, QuestionCode::CoreCount, QuestionCode::ScreenConnector]);

    // UEFI without access to its variables.
    fake.files("sys/firmware/efi", &[("fw_platform_size", "banana")]);
    let firmware = fake.scan().profile.firmware;
    assert_eq!((firmware.boot_mode.value(), firmware.secure_boot.value(), firmware.uefi_bitness.value()), (Some(&BootMode::Uefi), None, None));
}

#[test]
fn nonsense_does_not_stop_the_scan() {
    let fake = intel_desktop("nonsense");
    fs::remove_file(fake.root.join("sys/bus/pci/devices/0000:00:1f.6")).unwrap();
    // Links in a circle, a link out of the tree, folders in place of files and the other way round.
    fake.link("sys/bus/pci/devices/0000:00:1f.6", "sys/bus/pci/devices/0000:00:1f.6");
    fake.link("sys/bus/pci/devices/0000:0f:00.0", "sys/bus/pci/devices/../../../../../../../../etc");
    fake.files("sys/bus/pci/devices", &[("not-an-address/vendor", "0x8086"), ("0000:77:00.0", "a file")]);
    fake.files("sys/bus/pci/devices/0000:78:00.0", &[("vendor", "0xffff"), ("device", "0xffff")]);
    fake.files("sys/bus/pci/devices/0000:79:00.0", &[("vendor", "0x+086"), ("device", "")]);
    fake.files("sys/bus/pci/devices/0000:7a:00.0", &[("vendor", "0x8086"), ("device", "0x0001"), ("class", "0xffffffffff"),
        ("resource", "x y z\n0xffffffffffffffff 0x0 0x200\n0x0 0xffffffffffffffff 0x2200\n")]);
    let disks = format!("sys/devices/{Z}/0000:00:17.0");
    fake.write(&format!("{disks}/ata1/host0/target0:0:0/0:0:0:0/block/sda/size"), "99999999999999999999");
    fake.write(&format!("{disks}/ata2/host1/target1:0:0/1:0:0:0/block/sdb/size"), "18446744073709551615");
    fake.write("proc/self/mountinfo", b"\xff\xfe - \n1 2 3\n - - -\n30 1 9:9 / / rw - x \n");
    fake.write("proc/cpuinfo", vec![b':'; 5000]);
    fake.write("proc/asound/card0/codec#0", "Vendor Id: 0xzz\n").write("proc/asound/card0/codec#999999", "Vendor Id: 0x1\n");
    fake.files("sys/class/dmi/id", &[("chassis_type", "999"), ("bios_date", "99/99/9999")]);
    fake.write("run/udev/data/b8:0", b"E:\nE:ID_MODEL_ENC=\\x\\xff\xff\n");
    fake.files("sys/class/drm", &[("card-", ""), ("cardX-DP-1/status", "connected"), ("card9--/status", "connected")]);
    fake.files("sys/class/net/odd", &[("carrier", "7")]);
    let found = fake.scan();
    let p = &found.profile;
    let strange = p.pci.iter().find(|function| function.id == PciId::new(0x8086, 1)).unwrap();
    // Its folder does not lie below a root bridge, so there is no path and no class.
    assert_eq!((strange.path.as_ref(), strange.class), (None, None));
    assert!(!p.pci.iter().any(|function| function.id.vendor == 0xffff));
    assert_eq!((p.drives[0].bytes, p.drives[1].bytes), (None, None));
    assert_eq!(p.drives[0].holds_running_os, Tri::Unknown);
    assert_eq!((p.cpu.signature, p.firmware.release_date.as_deref()), (None, None));
    assert_eq!(p.gpus.len(), 2);
}

// ---- what decides whether a drive may be erased -------------------------

/// A PC with one SATA and one NVMe drive.
fn two_drives(name: &str, sata: &[(&str, &str, u64)], nvme: &[(&str, &str, u64)]) -> Fake {
    let fake = Fake::new(name);
    fake.root_bridge(Z, "0").pci(&format!("{Z}/0000:00:17.0"), "8086:a352", "010601").pci(&format!("{Z}/0000:00:1b.0/0000:03:00.0"), "15b7:5006", "010802");
    fake.disk("sda", &format!("{Z}/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0/block"), 0, 500, "EXAMPLE SATA", sata);
    fake.disk("nvme0n1", &format!("{Z}/0000:00:1b.0/0000:03:00.0/nvme/nvme0"), 32, 500, "EXAMPLE NVME", nvme);
    fake
}

/// Lines of mountinfo: number, place, file system, source.
fn mounts(fake: &Fake, lines: &[(&str, &str, &str, &str)]) {
    let lines: String = lines.iter().map(|(number, place, kind, source)| format!("30 1 {number} / {place} rw shared:1 - {kind} {source} rw\n")).collect();
    fake.write("proc/self/mountinfo", lines);
}

/// The answers for the SATA drive, the NVMe drive and the controller of the NVMe drive.
fn running(fake: &Fake) -> (Tri, Tri, Tri) {
    let p = fake.scan().profile;
    let drive = |model: &str| p.drives.iter().find(|drive| drive.model == model).unwrap().holds_running_os;
    let nvme = p.storage.iter().find(|controller| controller.mode == StorageMode::Nvme).unwrap();
    (drive("EXAMPLE SATA"), drive("EXAMPLE NVME"), nvme.holds_running_os)
}

#[test]
fn a_system_on_several_btrfs_drives() {
    let fake = two_drives("btrfs", &[(LINUX, "btrfs", 400)], &[(LINUX, "btrfs", 400)]);
    mounts(&fake, &[("0:33", "/", "btrfs", "/dev/sda1")]);
    // Without the list of its drives, nobody can say "no" about the other one.
    assert_eq!(running(&fake), (Tri::Yes, Tri::Unknown, Tri::Unknown));

    let list = "sys/fs/btrfs/SECRET-ID/devices";
    fake.link(&format!("{list}/sda1"), "sys/class/block/sda1").files("sys/fs/btrfs/features", &[("raid1c34", "1")]);
    assert_eq!(running(&fake), (Tri::Yes, Tri::No, Tri::No));
    fake.link(&format!("{list}/nvme0n1p1"), "sys/class/block/nvme0n1p1");
    assert_eq!(running(&fake), (Tri::Yes, Tri::Yes, Tri::Yes));
}

#[test]
fn a_part_of_the_system_on_an_unknown_drive() {
    let parts: &[(&str, &str, u64)] = &[(LINUX, "ext4", 400)];
    let root = ("8:1", "/", "ext4", "/dev/sda1");
    let fake = two_drives("places", parts, &[EFI, (LINUX, "zfs_member", 400)]);
    for (other, expected) in [
        // Only opened when somebody looks into it.
        (("0:45", "/efi", "autofs", "systemd-1"), Tri::Unknown),
        (("0:46", "/boot", "zfs", "example/boot"), Tri::Unknown),
        (("0:47", "/usr", "nfs4", "server:/usr"), Tri::Unknown),
        (("9:9", "/boot/efi", "vfat", "/dev/gone1"), Tri::Unknown),
        (("8:33", "/boot/efi", "vfat", "/dev/nvme0n1p1"), Tri::Yes),
        (("0:48", "/var", "tmpfs", "tmpfs"), Tri::No),
        (("0:49", "/srv", "zfs", "example/srv"), Tri::No),
    ] {
        mounts(&fake, &[root, other]);
        assert_eq!(running(&fake), (Tri::Yes, expected, expected), "{other:?}");
    }
    // The place has been opened, and the drive below it is the same.
    mounts(&fake, &[root, ("0:45", "/boot", "autofs", "systemd-1"), ("8:1", "/boot", "ext4", "/dev/sda1")]);
    assert_eq!(running(&fake).1, Tri::No);
    // The log of the file system is on another drive.
    fake.write("proc/self/mountinfo", "30 1 8:1 / / rw - xfs /dev/sda1 rw,logdev=/dev/nvme0n1p2,noquota\n");
    assert_eq!(running(&fake), (Tri::Yes, Tri::Unknown, Tri::Unknown));
    // Nothing is known about the root folder, but one place is clear.
    mounts(&fake, &[("0:50", "/", "overlay", "overlay"), ("8:33", "/efi", "vfat", "/dev/nvme0n1p1")]);
    assert_eq!(running(&fake), (Tri::Unknown, Tri::Yes, Tri::Yes));
}

/// The two answers about the NVMe drive: does it hold the system, and is it in use.
fn nvme_facts(fake: &Fake) -> (Tri, Tri) {
    let p = fake.scan().profile;
    let drive = |model: &str| p.drives.iter().find(|drive| drive.model == model).unwrap();
    assert_eq!((drive("EXAMPLE SATA").holds_running_os, drive("EXAMPLE SATA").in_use), (Tri::Yes, Tri::Yes));
    (drive("EXAMPLE NVME").holds_running_os, drive("EXAMPLE NVME").in_use)
}

const SWAPS: &str = "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n";
const ROOT: (&str, &str, &str, &str) = ("8:1", "/", "ext4", "/dev/sda1");
/// What every ordinary system has mounted.
const USUAL: [(&str, &str, &str, &str); 10] = [ROOT, ("0:5", "/proc", "proc", "proc"), ("0:6", "/sys", "sysfs", "sysfs"),
    ("0:7", "/run", "tmpfs", "tmpfs"), ("0:8", "/proc/sys/fs/binfmt_misc", "autofs", "systemd-1"), ("0:9", "/run/user/1000/gvfs", "fuse.gvfsd-fuse", "gvfsd-fuse"),
    ("7:0", "/snap/example/1", "squashfs", "/dev/loop0"), ("0:10", "/var/lib/docker/overlay2/x/merged", "overlay", "overlay"),
    ("7:0", "/var/lib/snapd/snap/example/1", "squashfs", "/dev/loop0"), ("0:11", "/media/share", "nfs4", "server:/share")];

/// A tree with the usual mounts, a snap in a loop drive, and swap in a file and in memory.
fn usual(name: &str) -> Fake {
    let fake = two_drives(name, &[(LINUX, "ext4", 400)], &[(LINUX, "ext4", 400), (LINUX, "swap", 8)]);
    let image = "sys/devices/virtual/block/loop0";
    fake.files(image, &[("size", "1000"), ("loop/backing_file", "/var/lib/snapd/snaps/example_1.snap")]).link("sys/dev/block/7:0", image);
    fake.files("sys/devices/virtual/block/zram0", &[("backing_dev", "none")]).link("sys/class/block/zram0", "sys/devices/virtual/block/zram0");
    fake.write("proc/swaps", format!("{SWAPS}/swap.img file 1000 0 -2\n/dev/zram0 partition 1000 0 100\n"));
    mounts(&fake, &USUAL);
    fake
}

#[test]
fn a_drive_that_is_used_but_holds_no_part_of_the_system() {
    let fake = usual("in-use");
    // An ordinary PC: nobody may be warned about its second drive.
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::No));
    for (place, expected) in [
        // Only files of people.
        ("/home", (Tri::No, Tri::Yes)), ("/media/photos", (Tri::No, Tri::Yes)), ("/var/home", (Tri::No, Tri::Yes)), ("/var/mnt/x", (Tri::No, Tri::Yes)),
        // Deeper than the main folders, but still the system.
        ("/var/lib", (Tri::Yes, Tri::Yes)), ("/opt/tools", (Tri::Yes, Tri::Yes)), ("/etc", (Tri::Yes, Tri::Yes)), ("/usr/local", (Tri::Yes, Tri::Yes)),
        ("/gnu/store", (Tri::Yes, Tri::Yes)), ("/sysroot/ostree", (Tri::Yes, Tri::Yes)), ("/ostree", (Tri::Yes, Tri::Yes)), ("/nix/store", (Tri::Yes, Tri::Yes)),
        ("/lib/modules", (Tri::Yes, Tri::Yes)), ("/lib64", (Tri::Yes, Tri::Yes)), ("/bin", (Tri::Yes, Tri::Yes)), ("/sbin", (Tri::Yes, Tri::Yes)),
        ("/variant", (Tri::No, Tri::Yes)), ("/library", (Tri::No, Tri::Yes)), ("/srv", (Tri::No, Tri::Yes)),
    ] {
        mounts(&fake, &[&USUAL[..], &[("8:33", place, "ext4", "/dev/nvme0n1p1")]].concat());
        assert_eq!(nvme_facts(&fake), expected, "{place}");
    }
    // An image below /usr that lies on the other drive.
    fake.files("sys/devices/virtual/block/loop1", &[("size", "1000"), ("loop/backing_file", "/home/image")]).link("sys/dev/block/7:1", "sys/devices/virtual/block/loop1");
    mounts(&fake, &[ROOT, ("8:33", "/home", "ext4", "/dev/nvme0n1p1"), ("7:1", "/usr/share/example", "squashfs", "/dev/loop1")]);
    assert_eq!(nvme_facts(&fake), (Tri::Yes, Tri::Yes));
}

#[test]
fn swap_and_joined_volumes_are_in_use() {
    let fake = usual("swap");
    let swaps = |line: &str| fake.write("proc/swaps", format!("{SWAPS}{line}"));
    swaps("/dev/nvme0n1p2                          partition\t8388604\t0\t-2\n");
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::Yes));
    // Compressed memory that writes to a drive, and a place that we cannot find.
    swaps("/dev/zram0 partition 1000 0 100\n").write("sys/devices/virtual/block/zram0/backing_dev", "/dev/nvme0n1p2\n");
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::Yes));
    swaps("/dev/gone partition 1000 0 100\n");
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::Unknown));
    swaps("");
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::No));

    // A volume that is open, but not mounted.
    let nvme = format!("sys/devices/{Z}/0000:00:1b.0/0000:03:00.0/nvme/nvme0/nvme0n1");
    fake.write(&format!("{nvme}/nvme0n1p1/holders/dm-0"), "");
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::Yes));
    fs::remove_file(fake.root.join(format!("{nvme}/nvme0n1p1/holders/dm-0"))).unwrap();
    // A program in a sandbox does not see the mount, but the kernel tells it.
    fake.files("sys/fs/ext4/nvme0n1p1", &[("errors_count", "0")]).files("sys/fs/ext4/features", &[("lazy_itable_init", "supported")]);
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::Yes));
    fs::remove_dir_all(fake.root.join("sys/fs/ext4/nvme0n1p1")).unwrap();
    fake.link("sys/fs/btrfs/SECRET-ID/devices/nvme0n1p1", "sys/class/block/nvme0n1p1");
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::Yes));
}

#[test]
fn what_nobody_can_read_is_not_called_unused() {
    let fake = usual("in-use-unknown");
    for odd in [
        // Several drives with one source, a file system that we do not know, and a drive that is not there.
        ("0:60", "/srv", "zfs", "example/srv"), ("0:61", "/srv", "bcachefs", "/dev/sdx:/dev/sdy"), ("0:62", "/srv", "strangefs", "none"),
        ("9:9", "/srv", "ext4", "/dev/gone1"), ("0:63", "/srv", "fuse.strange", "/dev/gone1"),
    ] {
        mounts(&fake, &[&USUAL[..], &[odd]].concat());
        assert_eq!(nvme_facts(&fake), (Tri::No, Tri::Unknown), "{odd:?}");
    }
    // The same below a folder of the system.
    mounts(&fake, &[ROOT, ("0:60", "/var/lib/example", "zfs", "example/var")]);
    assert_eq!(nvme_facts(&fake), (Tri::Unknown, Tri::Unknown));
    mounts(&fake, &[ROOT, ("0:60", "/var/lib/example", "autofs", "systemd-1")]);
    assert_eq!(nvme_facts(&fake), (Tri::Unknown, Tri::Unknown));

    mounts(&fake, &USUAL);
    fake.files("proc/spl/kstat/zfs", &[("arcstats", "1")]);
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::No), "ext4 is no part of a pool");
    fs::remove_file(fake.root.join("proc/swaps")).unwrap();
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::Unknown));
    let nvme = format!("sys/devices/{Z}/0000:00:1b.0/0000:03:00.0/nvme/nvme0/nvme0n1/nvme0n1p1/holders");
    fake.write("proc/swaps", SWAPS);
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::No));
    fs::remove_dir(fake.root.join(nvme)).unwrap();
    assert_eq!(nvme_facts(&fake), (Tri::No, Tri::Unknown));
}

#[test]
fn the_partition_that_the_pc_starts_from_is_not_mounted() {
    let root = ("8:2", "/", "ext4", "/dev/sda2");
    let sata: &[(&str, &str, u64)] = &[EFI, (LINUX, "ext4", 400)];
    let fake = two_drives("esp", sata, &[EFI]);
    fake.uefi(0);
    mounts(&fake, &[root]);
    assert_eq!(running(&fake).1, Tri::Unknown);
    mounts(&fake, &[root, ("8:1", "/boot/efi", "vfat", "/dev/sda1")]);
    assert_eq!(running(&fake).1, Tri::No);
    // A drive without such a partition cannot be the one.
    let fake = two_drives("no-esp", sata, &[(LINUX, "ext4", 400)]);
    fake.uefi(0);
    mounts(&fake, &[root]);
    assert_eq!(running(&fake).1, Tri::No);
}

#[test]
fn joined_drives_whose_parts_are_not_visible() {
    let fake = two_drives("bcache", &[(LINUX, "bcache", 400)], &[(LINUX, "bcache", 400)]);
    for name in ["bcache0", "md0"] {
        fake.files(&format!("sys/devices/virtual/block/{name}"), &[("size", "1000")]);
        fake.link(&format!("sys/class/block/{name}"), &format!("sys/devices/virtual/block/{name}"));
        mounts(&fake, &[("9:0", "/", "ext4", &format!("/dev/{name}"))]);
        assert_eq!(running(&fake), (Tri::Unknown, Tri::Unknown, Tri::Unknown), "{name}");
    }
    // One part is clear and one is not.
    fake.link("sys/devices/virtual/block/md0/slaves/sda1", "sys/class/block/sda1").link("sys/devices/virtual/block/md0/slaves/gone", "sys/class/block/gone");
    assert_eq!(running(&fake), (Tri::Yes, Tri::Unknown, Tri::Unknown));
}

#[test]
fn windows_in_places_where_nobody_expects_it() {
    let windows = |parts: &[(&str, &str, u64)], name: &str| two_drives(name, parts, &[]).scan().profile.drives.into_iter().find(|d| d.model == "EXAMPLE SATA").unwrap().holds_windows;
    assert_eq!(windows(&[(LINUX, "BitLocker", 490)], "w1"), Tri::Unknown);
    assert_eq!(windows(&[("0x17", "ntfs", 200)], "w2"), Tri::Unknown);
    assert_eq!(windows(&[(DATA, "ReFS", 200)], "w3"), Tri::Unknown);
    // Big, and udev does not know what is in it.
    assert_eq!(windows(&[(LINUX, "", 200)], "w4"), Tri::Unknown);
    assert_eq!(windows(&[(LINUX, "", 1), (LINUX, "ext4", 200)], "w5"), Tri::No);
    assert_eq!(windows(&[(DATA, "exfat", 200)], "w6"), Tri::No);
}

#[test]
fn windows_on_a_drive_without_partitions() {
    let fake = two_drives("whole", &[], &[]);
    for (content, expected) in [
        ("E:ID_FS_TYPE=ext4\n", Tri::No),
        ("E:ID_FS_TYPE=BitLocker\n", Tri::Unknown),
        // A part of a volume that the firmware joins, where Windows can be.
        ("E:ID_FS_TYPE=isw_raid_member\n", Tri::Unknown),
        // An empty drive looks exactly like a locked one.
        ("E:DEVTYPE=disk\n", Tri::Unknown),
    ] {
        fake.write("run/udev/data/b8:0", content);
        let p = fake.scan().profile;
        assert_eq!(p.drives.iter().find(|drive| drive.key.as_str().contains("00:17.0")).unwrap().holds_windows, expected, "{content}");
    }
}

#[test]
fn drives_and_network_devices_that_can_be_unplugged() {
    // The drive and its network neighbour, below the given bridges.
    let scan = |name: &str, bridges: &[(&str, &str)], prepare: &dyn Fn(&Fake, &str)| {
        let fake = Fake::new(name);
        fake.root_bridge(Z, "0");
        let mut dir = Z.to_owned();
        for (address, id) in bridges {
            dir = format!("{dir}/{address}");
            fake.pci(&dir, id, "060400");
        }
        let (drive, network) = (format!("{dir}/0000:3a:00.0"), format!("{dir}/0000:3b:00.0"));
        fake.pci(&drive, "15b7:5006", "010802").pci(&network, "8086:15bc", "020000");
        fake.disk("nvme0n1", &format!("{drive}/nvme/nvme0"), 0, 500, "EXAMPLE NVME", &[(LINUX, "ext4", 400)]);
        prepare(&fake, &dir);
        let p = fake.scan().profile;
        // One question, one answer.
        let functions = [&p.drives[0].controller, &p.network[0].pci].map(|key| p.pci_function(key.as_ref().unwrap()).unwrap().removable);
        assert_eq!(functions, [p.drives[0].external, p.network[0].removable]);
        assert_eq!(functions[0], functions[1]);
        functions[0]
    };
    let root = ("0000:00:1c.0", "8086:a338");
    let thunderbolt = [root, ("0000:01:00.0", "8086:15ea"), ("0000:02:01.0", "8086:15ea")];
    let nothing = |_: &Fake, _: &str| {};
    let says = |text: &'static str| move |fake: &Fake, dir: &str| {
        for device in ["0000:3a:00.0", "0000:3b:00.0"] {
            fake.files(&format!("sys/devices/{dir}/{device}"), &[("removable", text)]);
        }
    };
    // An ordinary PC: nobody must be asked about its built-in drive.
    assert_eq!(scan("inside", &[root], &nothing), Tri::No);
    assert_eq!(scan("tb", &thunderbolt, &nothing), Tri::Unknown);
    assert_eq!(scan("tb-says", &thunderbolt, &says("removable")), Tri::Yes);
    assert_eq!(scan("tb-fixed", &thunderbolt, &says("fixed")), Tri::No);
    assert_eq!(scan("strange", &[root], &says("unknown")), Tri::Unknown);
    // The kernel has a helper for hot-plug on this port, and only for errors on that one.
    assert_eq!(scan("hot", &[root], &|fake, dir| { fake.files(&format!("sys/devices/{dir}/0000:00:1c.0:pcie004"), &[("uevent", "")]); }), Tri::Unknown);
    assert_eq!(scan("cold", &[root], &|fake, dir| { fake.files(&format!("sys/devices/{dir}/0000:00:1c.0:pcie002"), &[("uevent", "")]); }), Tri::No);
    // A chip that is in no list, known by its USB4 host controller next to the socket.
    let usb4 = [root, ("0000:01:00.0", "1234:0001"), ("0000:02:01.0", "1234:0002")];
    let host = |fake: &Fake, _: &str| {
        let chip = format!("{Z}/0000:00:1c.0/0000:01:00.0");
        fake.pci(&format!("{chip}/0000:02:00.0"), "1234:0002", "060400").pci(&format!("{chip}/0000:02:00.0/0000:03:00.0"), "1234:0003", "0c0340");
    };
    assert_eq!(scan("usb4", &usb4, &host), Tri::Unknown);
    // The bridge above the drive is marked, not the drive itself.
    assert_eq!(scan("dock", &thunderbolt, &|fake, dir| { fake.files(&format!("sys/devices/{dir}"), &[("removable", "removable")]); }), Tri::Yes);
}

#[test]
fn a_drive_whose_facts_cannot_be_read_is_not_called_internal() {
    let fake = two_drives("external", &[(LINUX, "ext4", 400)], &[(LINUX, "ext4", 400)]);
    let sata = format!("sys/devices/{Z}/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0/block/sda/removable");
    let external = |fake: &Fake| fake.scan().profile.drives.iter().map(|drive| drive.external).collect::<Vec<_>>();
    assert_eq!(external(&fake), [Tri::No, Tri::No]);
    fs::remove_file(fake.root.join(sata)).unwrap();
    assert!(external(&fake).contains(&Tri::Unknown));

    // The file is there but holds nonsense.
    fake.files(&format!("sys/devices/{Z}/0000:00:17.0"), &[("remapped_nvme", "?")]);
    let p = fake.scan().profile;
    assert_eq!(p.storage.iter().find(|c| c.mode == StorageMode::Ahci).unwrap().hides_nvme.reason(), Some(UnknownReason::ReadFailed));

    // FireWire: the controller is inside, the drive is not.
    let fake = Fake::new("firewire");
    fake.pci(&format!("{Z}/0000:00:05.0"), "1234:0001", "0c0010");
    fake.disk("sda", &format!("{Z}/0000:00:05.0/fw0/fw1/fw1.0/host0/target0:0:0/0:0:0:0/block"), 0, 500, "EXAMPLE", &[]);
    assert_eq!(external(&fake), [Tri::Yes]);
}

#[test]
fn memory_cards_and_built_in_chips() {
    let scan = |name: &str, kind: Option<&str>, boot: bool| {
        let fake = Fake::new(name);
        let block = format!("{Z}/0000:00:1a.0/mmc_host/mmc0/mmc0:0001/block");
        fake.pci(&format!("{Z}/0000:00:1a.0"), "8086:4d1a", "080501").disk("mmcblk0", &block, 0, 64, "EXAMPLE", &[(LINUX, "ext4", 60)]);
        kind.iter().for_each(|kind| { fake.files(&format!("sys/devices/{block}/mmcblk0"), &[("device/type", kind)]); });
        if boot {
            fake.disk("mmcblk0boot0", &format!("{block}/mmcblk0"), 32, 1, "", &[]);
        }
        let p = fake.scan().profile;
        assert_eq!(p.drives.len(), 1);
        (p.storage[0].mode, p.drives[0].external)
    };
    assert_eq!(scan("sd", Some("SD"), false), (StorageMode::SdCard, Tri::Yes));
    assert_eq!(scan("emmc", Some("MMC"), false), (StorageMode::Emmc, Tri::No));
    assert_eq!(scan("emmc-boot", None, true), (StorageMode::Emmc, Tri::No));
    // Without the type, nobody knows whether it can be taken out.
    assert_eq!(scan("mmc", None, false), (StorageMode::Emmc, Tri::Unknown));
}

#[test]
fn core_numbers_that_the_firmware_does_not_tell() {
    for file in ["physical_package_id", "core_id"] {
        let fake = Fake::new(&format!("minus-{file}"));
        fake.cpu("AuthenticAMD", "AMD Ryzen 5 5600X 6-Core Processor", (25, 33, 0), 6, 12);
        (0..12).for_each(|thread| { fake.files(&format!("sys/devices/system/cpu/cpu{thread}/topology"), &[(file, "-1")]); });
        let found = fake.scan();
        let cores = &found.profile.cpu.topology;
        assert_eq!((cores.physical_cores.value(), cores.packages.value(), cores.logical_processors), (None, None, Some(12)), "{file}");
        assert!(asked(&found).contains(&QuestionCode::CoreCount));
        // Twelve threads cannot be more than twelve cores.
        assert_eq!(found.with_core_count(13), None);
        let answered = found.with_core_count(6).unwrap();
        assert_eq!(answered.profile.cpu.topology.physical_cores, Fact::from_user(6));
        assert!(!asked(&answered).contains(&QuestionCode::CoreCount));
    }
    // One die has no number on many PCs. That does not change the count.
    let fake = Fake::new("minus-die");
    fake.cpu("AuthenticAMD", "AMD Ryzen 5 5600X 6-Core Processor", (25, 33, 0), 6, 12);
    (0..12).for_each(|thread| { fake.files(&format!("sys/devices/system/cpu/cpu{thread}/topology"), &[("die_id", "-1")]); });
    assert_eq!(fake.scan().profile.cpu.topology.physical_cores.value(), Some(&6));
}

#[test]
fn a_usb_device_is_as_removable_as_the_hub_above_it() {
    let host = format!("sys/devices/{Z}/0000:00:14.0");
    let radio = |name: &str, hub: &str, own: Option<&str>| {
        let fake = Fake::new(name);
        fake.pci(&format!("{Z}/0000:00:14.0"), "8086:a36d", "0c0330");
        fake.files(&format!("{host}/usb1/1-2"), &[("idVendor", "1234"), ("idProduct", "0001"), ("bDeviceClass", "09"), ("removable", hub)]);
        let dir = format!("{host}/usb1/1-2/1-2.1");
        fake.files(&dir, &[("idVendor", "8087"), ("idProduct", "0aaa")]).link("sys/bus/usb/devices/1-2.1", &dir);
        fake.files(&format!("{dir}/1-2.1:1.0"), &[("bInterfaceClass", "e0"), ("bInterfaceSubClass", "01"), ("bInterfaceProtocol", "01")]);
        own.iter().for_each(|own| { fake.files(&dir, &[("removable", own)]); });
        // The same device can be a network device as well.
        fake.files(&format!("{dir}/1-2.1:1.1/net/eth0"), &[("carrier", "0"), ("device/x", "")]).link("sys/class/net/eth0", &format!("{dir}/1-2.1:1.1/net/eth0"));
        let p = fake.scan().profile;
        assert_eq!(p.network[0].removable, p.bluetooth[0].removable);
        p.bluetooth[0].removable
    };
    assert_eq!(radio("hub-out", "removable", Some("fixed")), Tri::Yes);
    assert_eq!(radio("hub-in", "fixed", Some("fixed")), Tri::No);
    assert_eq!(radio("hub-unknown", "unknown", Some("fixed")), Tri::Unknown);
    assert_eq!(radio("no-answer", "fixed", None), Tri::Unknown);
}

#[test]
fn a_raid_controller_whose_class_cannot_be_read() {
    let fake = Fake::new("raid-id");
    fake.pci(&format!("{Z}/0000:00:17.0"), "8086:2822", "zz").pci(&format!("{Z}/0000:00:18.0"), "8086:a352", "zz");
    fake.pci(&format!("{Z}/0000:00:19.0"), "8086:8c02", "zz");
    for (name, place, number) in [("sda", "17.0", 0), ("sdb", "18.0", 16), ("sdc", "19.0", 32)] {
        fake.disk(name, &format!("{Z}/0000:00:{place}/ata1/host0/target0:0:0/0:0:0:0/block"), number, 500, "EXAMPLE", &[]);
    }
    let p = fake.scan().profile;
    assert_eq!(p.storage.iter().map(|c| c.mode).collect::<Vec<_>>(), [StorageMode::RaidRst, StorageMode::Other, StorageMode::Ahci]);
    assert_eq!(p.drives.iter().map(|drive| drive.behind_vmd_or_raid).collect::<Vec<_>>(), [Tri::Yes, Tri::Unknown, Tri::No]);
}
