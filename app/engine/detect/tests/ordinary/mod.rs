//! Made-up reports of ordinary PCs, old and new. The ids are public ids of common parts;
//! no line describes a real PC. The tests of other crates use this file too, with
//! `#[path = "../../detect/tests/ordinary/mod.rs"]`, and each needs only a part of it.

#![allow(dead_code)]

use serde_json::{json, Map, Value};

pub struct Pc {
    pub name: &'static str,
    pub linux: bool,
    pub laptop: bool,
    /// What this processor really has, as the report writes it.
    pub simd: &'static str,
    /// Name, code name in the report, cores.
    cpu: (&'static str, &'static str, &'static str),
    board: (&'static str, &'static str),
    /// Id, code name, and whether it is a card.
    gpus: &'static [(&'static str, &'static str, bool)],
    network: &'static [&'static str],
    codec: &'static str,
    /// Name, id, subsystem, place, drives.
    pub storage: &'static [(&'static str, &'static str, &'static str, &'static str, &'static [&'static str])],
}

const AHCI: &str = "Standard SATA AHCI Controller";
const NVME: &str = "Standard NVM Express Controller";
const CORE_2: &str = "SSE, SSE2, SSE3, SSSE3, SSE4.1";
/// The first Core i models, and Pentium and Celeron up to Comet Lake.
const NO_AVX: &str = "SSE, SSE2, SSE3, SSSE3, SSE4.1, SSE4.2";
const AVX: &str = "SSE, SSE2, SSE3, SSSE3, SSE4.1, SSE4.2, AVX";
const AVX2: &str = "SSE, SSE2, SSE3, SSSE3, SSE4.1, SSE4.2, AVX, AVX2";
const FX: &str = "SSE, SSE2, SSE3, SSSE3, SSE4.1, SSE4.2, SSE4A, AVX";
const RYZEN: &str = "SSE, SSE2, SSE3, SSSE3, SSE4.1, SSE4.2, SSE4A, AVX, AVX2";
/// Places in the order device.function, from the root down.
const SATA: &str = "17.0";
const SATA_OLD: &str = "1f.2";
const M2: &str = "1d.0/00.0";
const M2_AMD: &str = "01.1/00.0";
const SATA_AMD: &str = "01.2/00.1";

pub const PCS: [Pc; 29] = [
    Pc { name: "Core 2 Quad desktop", linux: false, laptop: false, simd: CORE_2, cpu: ("Intel(R) Core(TM)2 Quad CPU    Q9550  @ 2.83GHz", "Penryn", "04"), board: ("Example P5Q", "P45"),
        gpus: &[("1002-67DF", "Ellesmere", true)], network: &["10EC-8168"], codec: "10EC-0888",
        storage: &[("Standard Dual Channel PCI IDE Controller", "8086-3A20", "82771043", SATA_OLD, &["EXAMPLE HDD 1TB"])] },
    Pc { name: "Sandy Bridge desktop", linux: false, laptop: false, simd: AVX, cpu: ("Intel(R) Core(TM) i5-2500K CPU @ 3.30GHz", "Sandy Bridge", "04"), board: ("Example P67", "P67"),
        gpus: &[("8086-0112", "Sandy Bridge", false), ("1002-67DF", "Ellesmere", true)], network: &["8086-1503"], codec: "10EC-0892",
        storage: &[(AHCI, "8086-1C02", "84871043", SATA_OLD, &["EXAMPLE SSD 250GB", "EXAMPLE HDD 2TB"]), (AHCI, "1B21-0612", "10601849", "1c.4/00.0", &["EXAMPLE HDD 4TB"])] },
    Pc { name: "Ivy Bridge laptop", linux: true, laptop: true, simd: AVX, cpu: ("Intel(R) Core(TM) i5-3320M CPU @ 2.60GHz", "Ivy Bridge", "04"), board: ("Example 2342", "QM77"),
        gpus: &[("8086-0166", "Ivy Bridge", false)], network: &["8086-1502", "8086-0085"], codec: "10EC-0269",
        storage: &[("7 Series Chipset Family 6-port SATA Controller [AHCI mode]", "8086-1E03", "21F317AA", SATA_OLD, &["EXAMPLE SSD 240GB"])] },
    Pc { name: "Haswell desktop", linux: false, laptop: false, simd: AVX2, cpu: ("Intel(R) Core(TM) i7-4790 CPU @ 3.60GHz", "Haswell", "04"), board: ("Example B85M", "B85"),
        gpus: &[("8086-0412", "Haswell", false)], network: &["10EC-8168"], codec: "10EC-0887", storage: &[(AHCI, "8086-8C02", "85341043", SATA_OLD, &["Samsung SSD 850 EVO 500GB"])] },
    Pc { name: "Haswell laptop", linux: true, laptop: true, simd: AVX2, cpu: ("Intel(R) Core(TM) i5-4300U CPU @ 1.90GHz", "Haswell", "04"), board: ("Example 20AL", "Lynx Point-LP"),
        gpus: &[("8086-0A16", "Haswell", false)], network: &["8086-155A", "8086-08B2"], codec: "10EC-0292",
        storage: &[("8 Series SATA Controller 1 [AHCI mode]", "8086-9C03", "221417AA", SATA_OLD, &["EXAMPLE SSD 256GB"])] },
    Pc { name: "Skylake desktop", linux: false, laptop: false, simd: AVX2, cpu: ("Intel(R) Core(TM) i7-6700K CPU @ 4.00GHz", "Skylake-S", "04"), board: ("Example Z170", "Z170"),
        gpus: &[("8086-1912", "Skylake", false)], network: &["8086-15B8"], codec: "10EC-0900",
        storage: &[(AHCI, "8086-A102", "79701462", SATA, &["EXAMPLE HDD 1TB"]), (NVME, "144D-A802", "A801144D", M2, &["Samsung SSD 950 PRO 256GB"])] },
    Pc { name: "Kaby Lake laptop", linux: false, laptop: true, simd: AVX2, cpu: ("Intel(R) Core(TM) i5-7200U CPU @ 2.50GHz", "Kaby Lake-U", "02"), board: ("Example 80XL", "Sunrise Point-LP"),
        gpus: &[("8086-5916", "Kaby Lake", false)], network: &["10EC-8168", "168C-0042"], codec: "10EC-0236",
        storage: &[(AHCI, "8086-9D03", "380217AA", SATA, &["EXAMPLE SSD 256GB"])] },
    Pc { name: "Coffee Lake desktop with NVMe", linux: false, laptop: false, simd: AVX2, cpu: ("Intel(R) Core(TM) i5-8400 CPU @ 2.80GHz", "Coffee Lake-S", "06"), board: ("Example B360M", "B360"),
        gpus: &[("8086-3E92", "Coffee Lake", false)], network: &["8086-15BC"], codec: "10EC-0887", storage: &[(NVME, "15B7-5006", "500615B7", M2, &["WDS500G3X0C-00SJG0"])] },
    Pc { name: "Coffee Lake desktop with SATA", linux: false, laptop: false, simd: AVX2, cpu: ("Intel(R) Core(TM) i5-8400 CPU @ 2.80GHz", "Coffee Lake-S", "06"), board: ("Example B360M", "B360"),
        gpus: &[("8086-3E92", "Coffee Lake", false)], network: &["8086-15BC"], codec: "10EC-0887",
        storage: &[("Intel(R) 300 Series Chipset Family SATA AHCI Controller", "8086-A352", "86941043", SATA, &["CT500MX500SSD1"])] },
    Pc { name: "Coffee Lake with a card and a new drive", linux: false, laptop: false, simd: AVX2, cpu: ("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz", "Coffee Lake-S", "06"), board: ("Example Z370", "Z370"),
        gpus: &[("8086-3E92", "Coffee Lake", false), ("1002-731F", "Navi 10", true)], network: &["8086-15B8"], codec: "10EC-1168",
        // An id that no list has, of a maker that sells only drives.
        storage: &[(NVME, "15B7-5FFE", "5FFE15B7", M2, &["EXAMPLE NVME 2TB"])] },
    Pc { name: "Comet Lake desktop", linux: false, laptop: false, simd: AVX2, cpu: ("Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz", "Comet Lake-S", "06"), board: ("Example B460M", "B460"),
        gpus: &[("8086-9BC8", "Comet Lake", false)], network: &["10EC-8168"], codec: "10EC-0897",
        storage: &[(AHCI, "8086-A382", "86941043", SATA, &["EXAMPLE HDD 1TB"]), (NVME, "C0A9-540A", "5021C0A9", M2, &["CT500P2SSD8"])] },
    Pc { name: "Comet Lake laptop", linux: true, laptop: true, simd: AVX2, cpu: ("Intel(R) Core(TM) i5-10210U CPU @ 1.60GHz", "Comet Lake-U", "08"), board: ("Example 20U9", "Comet Lake"),
        gpus: &[("8086-9B41", "Comet Lake", false)], network: &["8086-0D4F", "8086-02F0"], codec: "10EC-0257",
        storage: &[("NVMe SSD Controller SM981/PM981/PM983", "144D-A808", "A801144D", M2, &["Samsung SSD 970 EVO 500GB"])] },
    Pc { name: "Ice Lake laptop", linux: false, laptop: true, simd: AVX2, cpu: ("Intel(R) Core(TM) i5-1035G1 CPU @ 1.00GHz", "Ice Lake-U", "04"), board: ("Example 81WE", "Ice Lake-LP"),
        gpus: &[("8086-8A56", "Ice Lake", false)], network: &["10EC-8168", "8086-34F0"], codec: "10EC-0236",
        storage: &[(AHCI, "8086-34D3", "380217AA", SATA, &[]), (NVME, "1E0F-0001", "00011E0F", M2, &["KBG40ZNV256G KIOXIA"])] },
    Pc { name: "Tiger Lake laptop without VMD", linux: false, laptop: true, simd: AVX2, cpu: ("11th Gen Intel(R) Core(TM) i7-1165G7 @ 2.80GHz", "Tiger Lake-UP3", "04"), board: ("Example 20XW", "Tiger Lake-LP"),
        gpus: &[("8086-9A49", "Tiger Lake", false)], network: &["8086-15FC", "8086-A0F0"], codec: "10EC-0287",
        storage: &[(NVME, "144D-A80A", "A801144D", "06.0/00.0", &["SAMSUNG MZVL2512HCJQ"])] },
    Pc { name: "Alder Lake desktop", linux: false, laptop: false, simd: AVX2, cpu: ("12th Gen Intel(R) Core(TM) i5-12400", "Alder Lake-S", "06"), board: ("Example B660M", "B660"),
        gpus: &[("8086-4692", "Alder Lake-S", false), ("1002-73FF", "Navi 23", true)], network: &["10EC-8125"], codec: "10EC-0897",
        storage: &[(AHCI, "8086-7AE2", "7D421462", SATA, &["EXAMPLE HDD 2TB"]), (NVME, "1987-5018", "50181987", "06.0/00.0", &["EXAMPLE NVME 1TB"])] },
    Pc { name: "Raptor Lake desktop", linux: false, laptop: false, simd: AVX2, cpu: ("13th Gen Intel(R) Core(TM) i5-13600K", "Raptor Lake-S", "14"), board: ("Example Z790", "Z790"),
        gpus: &[("8086-A780", "Raptor Lake-S", false), ("1002-73BF", "Navi 21", true)], network: &["8086-125C"], codec: "10EC-0897",
        // A chip and a drive that no list has. The names of the Windows drivers tell the class.
        storage: &[(AHCI, "8086-7AFE", "7D911462", SATA, &["EXAMPLE SSD 1TB"]), (NVME, "1FFE-0001", "00011FFE", M2, &["EXAMPLE NVME 1TB"])] },
    // A gaming laptop. Its screen hangs on the graphics in the processor, and the card helps in games.
    Pc { name: "Raptor Lake laptop with a card", linux: false, laptop: true, simd: AVX2, cpu: ("13th Gen Intel(R) Core(TM) i7-13620H", "Raptor Lake-H", "10"), board: ("Example A16", "HM770"),
        gpus: &[("8086-A7A8", "Raptor Lake-P", false), ("10DE-28A1", "AD107", true)], network: &["10EC-8168", "8086-51F1"], codec: "10EC-0245",
        storage: &[(NVME, "15B7-5041", "504115B7", "06.0/00.0", &["WD Blue SN580 1TB"]), (NVME, "2646-501A", "501A2646", M2, &["EXAMPLE NVME 1TB"])] },
    Pc { name: "FX desktop", linux: false, laptop: false, simd: FX, cpu: ("AMD FX(tm)-8350 Eight-Core Processor", "Unknown", "08"), board: ("Example 970A", "970"),
        gpus: &[("1002-67DF", "Ellesmere", true)], network: &["10EC-8168"], codec: "10EC-0887", storage: &[(AHCI, "1002-4391", "B0021458", "11.0", &["EXAMPLE SSD 250GB"])] },
    Pc { name: "Ryzen 5 2600 desktop", linux: false, laptop: false, simd: RYZEN, cpu: ("AMD Ryzen 5 2600 Six-Core Processor", "Pinnacle Ridge", "06"), board: ("Example B450M", "B450"),
        gpus: &[("1002-67DF", "Ellesmere", true)], network: &["10EC-8168"], codec: "10EC-0887",
        storage: &[(AHCI, "1022-43C8", "10621B21", SATA_AMD, &["EXAMPLE HDD 1TB"]), (AHCI, "1022-7901", "79011022", "08.1/00.2", &[]), (NVME, "2646-2263", "22632646", M2_AMD, &["KINGSTON SA2000M8500G"])] },
    Pc { name: "Ryzen 5 5600X desktop", linux: false, laptop: false, simd: RYZEN, cpu: ("AMD Ryzen 5 5600X 6-Core Processor", "Vermeer", "06"), board: ("Example B550", "B550"),
        gpus: &[("1002-73FF", "Navi 23", true)], network: &["10EC-8125"], codec: "10EC-0897",
        storage: &[(AHCI, "1022-43EB", "10621B21", SATA_AMD, &["EXAMPLE SSD 1TB"]), (NVME, "144D-A80A", "A801144D", M2_AMD, &["Samsung SSD 980 PRO 1TB"])] },
    Pc { name: "Ryzen 7 5800X on Linux", linux: true, laptop: false, simd: RYZEN, cpu: ("AMD Ryzen 7 5800X 8-Core Processor", "Vermeer", "16"), board: ("Example X570", "X570"),
        gpus: &[("1002-73BF", "Navi 21", true)], network: &["8086-1539"], codec: "10EC-1168",
        storage: &[("FCH SATA Controller [AHCI mode]", "1022-7901", "79011022", "01.2/00.0/09.0/00.0", &["EXAMPLE HDD 4TB"]), ("Platinum P41/PC801 NVMe Solid State Drive", "1C5C-1959", "19591C5C", M2_AMD, &["EXAMPLE NVME 1TB"])] },
    Pc { name: "Ryzen laptop", linux: false, laptop: true, simd: RYZEN, cpu: ("AMD Ryzen 5 5500U with Radeon Graphics", "Lucienne", "06"), board: ("Example 82KU", "FCH"),
        gpus: &[("1002-164C", "Lucienne", false)], network: &["10EC-8168", "10EC-C822"], codec: "10EC-0257",
        storage: &[(NVME, "1CC4-6303", "63031CC4", "02.4/00.0", &["EXAMPLE NVME 512GB"])] },
    Pc { name: "Ryzen 7 7700X desktop", linux: false, laptop: false, simd: RYZEN, cpu: ("AMD Ryzen 7 7700X 8-Core Processor", "Raphael", "08"), board: ("Example B650", "B650"),
        gpus: &[("1002-73BF", "Navi 21", true), ("1002-164E", "Raphael", false)], network: &["10EC-8125"], codec: "10EC-0897",
        storage: &[(AHCI, "1022-43F6", "10621B21", "02.1/00.0/0c.0/00.0", &["EXAMPLE HDD 1TB"]), (NVME, "15B7-5030", "503015B7", M2_AMD, &["WD_BLACK SN850X 1000GB"])] },
    Pc { name: "First Core i7 desktop", linux: false, laptop: false, simd: NO_AVX, cpu: ("Intel(R) Core(TM) i7 CPU         920  @ 2.67GHz", "Bloomfield", "04"), board: ("Example X58", "X58"),
        gpus: &[("1002-67DF", "Ellesmere", true)], network: &["10EC-8168"], codec: "10EC-0889", storage: &[(AHCI, "8086-3A22", "82771043", SATA_OLD, &["EXAMPLE HDD 1TB"])] },
    Pc { name: "First Core i5 laptop", linux: false, laptop: true, simd: NO_AVX, cpu: ("Intel(R) Core(TM) i5 CPU       M 520  @ 2.40GHz", "Arrandale", "02"), board: ("Example 2537", "QM57"),
        gpus: &[("8086-0046", "Ironlake", false)], network: &["8086-10EA", "8086-4239"], codec: "14F1-5069", storage: &[(AHCI, "8086-3B2F", "216817AA", SATA_OLD, &["EXAMPLE SSD 240GB"])] },
    Pc { name: "Ivy Bridge desktop", linux: false, laptop: false, simd: AVX, cpu: ("Intel(R) Core(TM) i7-3770 CPU @ 3.40GHz", "Ivy Bridge", "04"), board: ("Example Z77", "Z77"),
        gpus: &[("8086-0162", "Ivy Bridge", false), ("10DE-1C03", "Pascal", true)], network: &["10EC-8168"], codec: "10EC-0892", storage: &[(AHCI, "8086-1E02", "84CA1043", SATA_OLD, &["EXAMPLE SSD 500GB"])] },
    Pc { name: "Sandy Bridge workstation", linux: false, laptop: false, simd: AVX, cpu: ("Intel(R) Xeon(R) CPU E5-2670 0 @ 2.60GHz", "Sandy Bridge-E", "08"), board: ("Example X79", "C600/X79"),
        gpus: &[("1002-67DF", "Ellesmere", true)], network: &["8086-1502"], codec: "10EC-0892", storage: &[(AHCI, "8086-1D02", "84EF1043", SATA_OLD, &["EXAMPLE SSD 500GB"])] },
    Pc { name: "Haswell Pentium desktop", linux: false, laptop: false, simd: NO_AVX, cpu: ("Intel(R) Pentium(R) CPU G3258 @ 3.20GHz", "Haswell", "02"), board: ("Example H81M", "H81"),
        gpus: &[("8086-0402", "Haswell", false), ("1002-67DF", "Ellesmere", true)], network: &["10EC-8168"], codec: "10EC-0887", storage: &[(AHCI, "8086-8C02", "85341043", SATA_OLD, &["EXAMPLE HDD 1TB"])] },
    Pc { name: "Kaby Lake Pentium desktop", linux: false, laptop: false, simd: NO_AVX, cpu: ("Intel(R) Pentium(R) CPU G4560 @ 3.50GHz", "Kaby Lake", "02"), board: ("Example B250M", "B250"),
        gpus: &[("8086-5902", "Kaby Lake", false), ("1002-67DF", "Ellesmere", true)], network: &["10EC-8168"], codec: "10EC-0887", storage: &[(AHCI, "8086-A282", "86941043", SATA, &["EXAMPLE SSD 250GB"])] },
];

fn path(steps: &str) -> String {
    let steps = steps.split('/').map(|step| {
        let (device, function) = step.split_once('.').unwrap();
        format!("/Pci(0x{:x},0x{function})", u8::from_str_radix(device, 16).unwrap())
    });
    format!("PciRoot(0x0){}", steps.collect::<String>())
}

impl Pc {
    pub fn is_amd(&self) -> bool {
        self.cpu.0.contains("AMD")
    }

    /// Whether the processor has a feature, in the spelling of the report: `AVX2`.
    pub fn has(&self, feature: &str) -> bool {
        self.simd.split(", ").any(|own| own == feature)
    }

    pub fn report(&self) -> Value {
        let (bridge, sound) = if self.is_amd() { ("1022-1483", "1022-1487") } else { ("8086-A330", "8086-A348") };
        let mut system = Map::new();
        system.insert("High Definition Audio Controller".into(), json!({"Bus Type": "PCI", "Device ID": sound, "PCI Path": path("1f.3")}));
        let mut storage = Map::new();
        for (name, id, subsystem, place, drives) in self.storage {
            let mut device = json!({"Bus Type": "PCI", "Device ID": id, "Subsystem ID": subsystem, "PCI Path": path(place)});
            if !drives.is_empty() {
                device["Disk Drives"] = json!(drives);
            }
            let name = if storage.contains_key(*name) { format!("{name}_#{}", storage.len()) } else { (*name).to_owned() };
            storage.insert(name, device);
            for (end, _) in place.match_indices('/') {
                system.insert(format!("PCI Express Root Port - {}", &place[..end]), json!({"Bus Type": "PCI", "Device ID": bridge, "PCI Path": path(&place[..end])}));
            }
        }
        let mut gpus = Map::new();
        for (index, (id, codename, card)) in self.gpus.iter().enumerate() {
            let maker = if id.starts_with("8086") { "Intel" } else if id.starts_with("10DE") { "NVIDIA" } else { "AMD" };
            let place = if *card { path("01.0/00.0") } else { path("02.0") };
            gpus.insert(format!("Example graphics {index}"), json!({"Manufacturer": maker, "Codename": codename, "Device ID": id, "PCI Path": place,
                "Device Type": if *card { "Discrete GPU" } else { "Integrated GPU" }}));
        }
        let network: Map<String, Value> = self.network.iter().enumerate()
            .map(|(index, id)| (format!("Example network {index}"), json!({"Bus Type": "PCI", "Device ID": id}))).collect();
        let screen = if self.laptop { json!({"Connector Type": "eDP", "Resolution": "1920x1080", "Connected GPU": "Example graphics 0"}) }
            else { json!({"Connector Type": "HDMI", "Resolution": "1920x1080", "Connected GPU": format!("Example graphics {}", self.gpus.iter().position(|gpu| gpu.2).unwrap_or(0))}) };
        let mut bios = json!({"Version": "F1", "Firmware Type": "UEFI", "Secure Boot": "Disabled"});
        if self.linux {
            bios["Release Date"] = json!("03/04/2021");
            bios["Above 4G Decoding"] = json!("Enabled");
        } else {
            bios["Release Date"] = json!("20210304000000.000000+000");
            bios["System Type"] = json!("x64-based PC");
        }
        json!({
            "Motherboard": {"Name": self.board.0, "Chipset": self.board.1, "Platform": if self.laptop { "Laptop" } else { "Desktop" }},
            "BIOS": bios,
            "CPU": {"Manufacturer": if self.is_amd() { "AMD" } else { "Intel" }, "Processor Name": self.cpu.0, "Codename": self.cpu.1, "Core Count": self.cpu.2, "CPU Count": "01",
                "SIMD Features": self.simd},
            "GPU": gpus,
            "Monitor": {"Example screen": screen},
            "Network": network,
            "Sound": {"Example codec": {"Bus Type": "HDAUDIO", "Device ID": self.codec, "Controller Device ID": sound}},
            "USB Controllers": {"Example xHCI": {"Bus Type": "PCI", "Device ID": if self.is_amd() { "1022-149C" } else { "8086-A36D" }}},
            "Input": {"Keyboard": {"Bus Type": "ACPI", "Device": "PNP0303"}},
            "Storage Controllers": storage,
            "System Devices": system
        })
    }
}
