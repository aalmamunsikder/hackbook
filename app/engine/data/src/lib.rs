//! Tables of the engine: ids, codec layouts, chipsets, Mac models and the support
//! matrix. Data only, no decisions.
//!
//! Every other crate takes a [`HardwareData`] as an argument, so a test can pass a
//! small made-up one: `HardwareData { .., ..HardwareData::default() }`. The real
//! tables are JSON files in this crate's `tables` folder, built into the program.
//! Each file names its source, the source's version, its licence and how sure it is
//! ([`TableInfo`]). `convert.py` makes most of them from OpCore Simplify's data, and
//! `corrections.json` says where and why we differ from it.
//!
//! What a table says is a prediction. Nothing in it was tested by us.
//!
//! A lookup that finds nothing means "we do not know this device". It never means
//! "not supported".

mod check;
mod load;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use hackbook_types::{
    ChipsetClass, CpuGeneration, DarwinVersion, Evidence, GpuFamily, GpuKind, HwId, MacModelId, MacRelease, MacVersion,
    NetworkSupport, PciId, SubsystemId, SupportMatrix, Tri, UsbId,
};
use serde::{Deserialize, Serialize};

/// Bundled data that cannot be used. The app must stop: planning with half a table
/// would call good devices unknown.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DataError {
    #[error("{file}: {problem}")]
    Invalid { file: &'static str, problem: String },
}

/// Licence texts of the data in the tables, by project. The app must show them.
pub const LICENCES: [(&str, &str); 4] = [
    ("OpCore Simplify", include_str!("../tables/LICENSE-OpCore-Simplify.txt")),
    ("The PCI ID Project", include_str!("../tables/LICENSE-pci-ids.txt")),
    ("OpenCorePkg", include_str!("../tables/LICENSE-OpenCorePkg.txt")),
    ("AppleALC", include_str!("../tables/LICENSE-AppleALC.txt")),
];

/// All tables. `default()` is empty and knows nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HardwareData {
    /// Date of the tables, `YYYY-MM-DD`. Goes into `CompatReport::data_version`.
    pub as_of: String,
    pub releases: BTreeMap<MacRelease, ReleaseFacts>,
    /// Point versions whose kernel version we know, in any order.
    pub point_releases: Vec<PointRelease>,
    pub gpus: GpuTable,
    pub pci_groups: BTreeMap<PciGroup, BTreeSet<PciId>>,
    pub usb_groups: BTreeMap<UsbGroup, BTreeSet<UsbId>>,
    /// Real id of a graphics card, and the id that macOS accepts for it.
    pub gpu_identities: BTreeMap<PciId, PciId>,
    /// Devices that need special settings only in some PCs. An empty list means every subsystem.
    pub subsystem_groups: BTreeMap<SubsystemGroup, BTreeMap<PciId, Vec<SubsystemId>>>,
    /// NVMe drives that macOS cannot use. An empty list means every subsystem.
    pub unsupported_nvme: BTreeMap<PciId, Vec<SubsystemId>>,
    /// The same drives by name, for a drive whose id nobody could read.
    pub nvme_names: NvmeNames,
    /// PCI vendors whose storage controllers are all NVMe drives, each with the ids of its
    /// other devices. See [`HardwareData::is_nvme_drive`].
    pub nvme_makers: BTreeMap<u16, BTreeSet<PciId>>,
    /// Sound chips and the layouts that AppleALC has for them.
    pub codecs: BTreeMap<PciId, Vec<AudioLayout>>,
    /// The versions of a sound chip that AppleALC takes. A chip that is not here has no such limit.
    pub codec_revisions: BTreeMap<PciId, BTreeSet<u32>>,
    pub chipsets: ChipsetTable,
    /// Touchpads by ACPI name (`SYNA7DB5`) or USB vendor and product (`044E1207`).
    /// Keys are in upper case.
    pub touchpads: BTreeMap<String, TouchpadGroup>,
    pub mac_models: BTreeMap<MacModelId, MacModel>,
    /// Which network device works where, and with which driver. No device is in two rows.
    pub network: Vec<NetworkRow>,
    pub support: SupportMatrix,
    /// Where each table comes from.
    pub tables: Vec<TableInfo>,
}

impl HardwareData {
    /// The tables that ship with the app. Read and checked once, then kept.
    pub fn bundled() -> Result<&'static HardwareData, DataError> {
        static DATA: OnceLock<Result<HardwareData, DataError>> = OnceLock::new();
        DATA.get_or_init(load::load).as_ref().map_err(DataError::clone)
    }

    /// Checks what a file format cannot: all nine releases are there, no id is in two
    /// groups that exclude each other, every chipset has a class, and no row of the
    /// support matrix is bad (`SupportMatrix::bad_rows`).
    pub fn check(&self) -> Result<(), DataError> {
        check::check(self)
    }

    /// Whether an id is in a group.
    pub fn pci_in(&self, group: PciGroup, id: PciId) -> bool {
        self.pci_groups.get(&group).is_some_and(|ids| ids.contains(&id))
    }

    pub fn usb_in(&self, group: UsbGroup, id: UsbId) -> bool {
        self.usb_groups.get(&group).is_some_and(|ids| ids.contains(&id))
    }

    /// The kernel version of a public macOS version, only if a table row says so.
    pub fn darwin_of(&self, version: MacVersion) -> Option<DarwinVersion> {
        self.point_releases.iter().find(|row| row.macos == version).map(|row| row.darwin)
    }

    /// Whether an NVMe drive is on the list of drives that macOS cannot use. "No" only
    /// means that it is not listed. The subsystem matters, because good and bad drives
    /// share some ids: `Unknown` if a row needs it and we don't have it.
    pub fn nvme_unsupported(&self, id: PciId, subsystem: Option<SubsystemId>) -> Tri {
        listed(&self.unsupported_nvme, id, subsystem)
    }

    /// The same by the name that a drive gives itself, such as `PC711 NVMe SK hynix 1TB`. Only
    /// for a drive whose id is hidden: if there is an id, it decides. "Unknown" is a family with
    /// good and bad drives. "No" only means that no listed name is in it.
    pub fn nvme_unsupported_name(&self, model: &str) -> Tri {
        let upper = model.to_ascii_uppercase();
        if self.nvme_named(model).is_some() {
            Tri::Yes
        } else if self.nvme_names.unclear.keys().any(|part| upper.contains(part)) {
            Tri::Unknown
        } else {
            Tri::No
        }
    }

    /// The id of the bad drives that have a whole word of this name.
    pub fn nvme_named(&self, model: &str) -> Option<PciId> {
        let upper = model.to_ascii_uppercase();
        let mut words = upper.split(|c: char| !c.is_ascii_alphanumeric());
        words.find_map(|word| self.nvme_names.unsupported.get(word)).copied()
    }

    /// Whether a storage controller with this id is an NVMe drive: the id is in
    /// `PciGroup::NvmeDrive`, or it is new to us and its maker sells no other kind of
    /// storage controller. False only means that we do not know it.
    pub fn is_nvme_drive(&self, id: PciId) -> bool {
        self.pci_in(PciGroup::NvmeDrive, id) || self.nvme_makers.get(&id.vendor).is_some_and(|others| !others.contains(&id))
    }

    /// Whether AppleALC takes a sound chip in this version. On another version no layout gives
    /// sound. `Unknown` if the version matters and nobody could read it.
    pub fn codec_accepted(&self, id: PciId, revision: Option<u32>) -> Tri {
        // A chip that does not answer reads as all zeros or all ones.
        let revision = revision.filter(|revision| ![0, u32::MAX].contains(revision));
        match (self.codecs.contains_key(&id), self.codec_revisions.get(&id), revision) {
            (false, ..) => Tri::No,
            (true, None, _) => Tri::Yes,
            (true, Some(_), None) => Tri::Unknown,
            (true, Some(taken), Some(revision)) => taken.contains(&revision).into(),
        }
    }

    /// The same for the groups that depend on the maker of the PC.
    pub fn in_subsystem_group(&self, group: SubsystemGroup, id: PciId, subsystem: Option<SubsystemId>) -> Tri {
        self.subsystem_groups.get(&group).map_or(Tri::No, |rows| listed(rows, id, subsystem))
    }

    /// The row of a network device. `None` means that we do not know the device.
    pub fn network_row(&self, id: HwId) -> Option<&NetworkRow> {
        self.network.iter().find(|row| row.devices.contains(&id))
    }

    /// Whether a network device works in Apple's installer and in the finished macOS,
    /// with the drivers that the app may add. `Unknown` for a device we do not know.
    pub fn network_support(&self, id: HwId, release: MacRelease) -> NetworkSupport {
        let facts = self.network_row(id).and_then(|row| row.releases.get(&release));
        facts.map(|facts| facts.support).unwrap_or_default()
    }
}

fn listed(rows: &BTreeMap<PciId, Vec<SubsystemId>>, id: PciId, subsystem: Option<SubsystemId>) -> Tri {
    match (rows.get(&id), subsystem) {
        (None, _) => Tri::No,
        (Some(list), _) if list.is_empty() => Tri::Yes,
        (Some(list), Some(subsystem)) => list.contains(&subsystem).into(),
        (Some(_), None) => Tri::Unknown,
    }
}

/// Names of NVMe drives, all in upper case.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NvmeNames {
    /// A whole word in the name of a bad drive, and the id that drives of this name have.
    pub unsupported: BTreeMap<String, PciId>,
    /// A part of the name of a family with good and bad drives, and the ids of the family.
    pub unclear: BTreeMap<String, BTreeSet<PciId>>,
}

/// The head of a table file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableInfo {
    pub table: String,
    pub about: String,
    /// `YYYY-MM-DD`
    pub as_of: String,
    pub sources: Vec<TableSource>,
    /// How sure the table is as a whole. Single rows can be stronger or weaker.
    pub evidence: Evidence,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableSource {
    pub project: String,
    pub url: String,
    /// A commit, a version or the day we read it.
    pub version: String,
    pub licence: String,
}

/// Network devices that behave the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkRow {
    /// Name of the row, for "why?" texts and tests: `wifiIntel`.
    pub rule: String,
    /// PCI and USB ids.
    pub devices: BTreeSet<HwId>,
    /// All nine releases.
    pub releases: BTreeMap<MacRelease, NetworkFacts>,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkFacts {
    pub support: NetworkSupport,
    /// The kext that the answer is about. `None`: Apple's own driver, or none at all.
    pub driver: Option<String>,
    pub evidence: Evidence,
}

/// What changes over time about a release. Fixed facts are in [`MacRelease`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseFacts {
    /// The newest point version we know.
    pub latest: PointRelease,
    /// Apple still fixes security problems in it.
    pub gets_security_updates: bool,
    pub evidence: Evidence,
}

/// The same version in both number systems.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointRelease {
    pub macos: MacVersion,
    pub darwin: DarwinVersion,
}

/// Graphics devices by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuTable {
    pub exact: BTreeMap<PciId, GpuFacts>,
    /// Rows for a whole range of ids. Used only when `exact` has none.
    pub prefixes: Vec<GpuPrefix>,
}

impl GpuTable {
    /// An exact row wins, then the longest prefix. The order of rows does not matter.
    pub fn lookup(&self, id: PciId) -> Option<&GpuFacts> {
        self.exact.get(&id).or_else(|| {
            let device = format!("{:04X}", id.device);
            let fits = |row: &&GpuPrefix| row.vendor == id.vendor && device.starts_with(row.prefix.as_str());
            self.prefixes.iter().filter(fits).max_by_key(|row| row.prefix.len()).map(|row| &row.facts)
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuFacts {
    pub family: GpuFamily,
    /// The chip name in the reference tables, such as "Coffee Lake" or "Navi 23".
    pub codename: String,
    pub kind: GpuKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuPrefix {
    pub vendor: u16,
    /// One to four upper-case hex digits: `73E` covers 73E0 to 73EF.
    pub prefix: String,
    pub facts: GpuFacts,
}

/// Named sets of PCI ids. They replace the positions in the reference's lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PciGroup {
    /// Graphics that WhateverXe supports.
    GpuWhateverXe,
    /// Intel GT1 graphics, which macOS cannot use (02, section 4.3).
    GpuIntelGt1,
    /// The nine Ice Lake ids with a working driver (02, section 4.3).
    GpuIceLakeSupported,
    /// NVIDIA cards that the NullMoth driver lists.
    GpuNullMoth,
    EthernetIntelMausi,
    EthernetIntelI225,
    EthernetIntelIgb,
    EthernetIntelX500,
    EthernetBroadcom57xx,
    EthernetRealtek8100,
    EthernetRealtek8111,
    EthernetRealtek812x,
    EthernetAtherosE2200,
    EthernetAquantia,
    WifiIntel,
    WifiBroadcom,
    WifiAtheros,
    WifiRtw88,
    WifiRtw89,
    /// Intel VMD, the newer way to hide NVMe drives. None of these is in `IntelRaid`.
    IntelVmd,
    /// Intel SATA controllers in RAID mode (RST), by the names in pci.ids. NVMe drives can
    /// be hidden behind them. An id that is missing here can still be one: the PCI class
    /// 0104 also tells it.
    IntelRaid,
    /// AMD storage controllers in RAID mode, by the names in pci.ids. Not complete, and AMD
    /// processors have neither VMD nor RST.
    AmdRaid,
    /// SATA controllers in AHCI mode, which hide no drives. Of all makers.
    SataAhci,
    /// SATA and older controllers in IDE mode.
    SataIde,
    /// NVMe drives. Each is its own storage controller. See [`HardwareData::is_nvme_drive`].
    NvmeDrive,
    /// Bridges and root ports of Thunderbolt and USB4: what is below them can be outside the
    /// case. Newer ones are missing, so an id that is not here can still be one.
    ThunderboltBridge,
    /// Sound controllers that can run in Smart Sound mode.
    IntelSst,
    CardReaderRealtek,

    // Parts of the groups above, for drivers and settings that need only some of the ids.
    /// Broadcom 57xx chips that macOS needs under another id.
    EthernetBroadcom57xxFakeId,
    /// Broadcom Wi-Fi that macOS knows by itself, up to Ventura.
    WifiBroadcomNative,
    /// Broadcom Wi-Fi that needs AirportBrcmFixup, up to Ventura.
    WifiBroadcomFixup,
    /// Atheros Wi-Fi that High Sierra knows by itself.
    WifiAtherosHighSierra,

    /// Intel USB controllers that need the XHCI-unsupported kext.
    XhciUnsupported,
    /// SATA controllers that need CtlnaAHCIPort from Big Sur on, in AHCI mode only.
    SataCtlna,
    AmdUsb4,
    /// An ICH10 bridge together with an X58 host bridge means an X58 board. Alone it says nothing.
    IntelIch10Bridge,
    IntelX58HostBridge,
}

/// Devices that matter only together with the maker of the PC or board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SubsystemGroup {
    Chromebook,
    /// ThinkPad T430, X230 and similar.
    ThinkPadX30,
    /// AMD laptop USB controllers for which GenericUSBXHCI was written.
    AmdGenericXhci,
}

/// Named sets of USB ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UsbGroup {
    BluetoothIntel,
    BluetoothBroadcom,
    BluetoothAtheros,
    /// Chips that RealtekBluetoothFirmware drives.
    BluetoothRealtek,
    /// Everything else, also Apple's own modules and the CSR chip.
    BluetoothOther,
    /// The CSR8510 chip in cheap adapters. Also in `BluetoothOther`.
    BluetoothCsr,
    WifiRtw88,
    WifiRtw89,
    /// USB Wi-Fi sticks that we only recognise. No driver is known to us.
    WifiOther,
    CardReaderRealtek,
    Fingerprint,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioLayout {
    pub id: u16,
    pub comment: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TouchpadGroup {
    Alps,
    ElanSmbus,
    SynapticsRmi,
    /// In the reference list, but without a group in our specs.
    Other,
}

/// Chipset names and how to recognise them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChipsetTable {
    /// Intel: the id of the ISA bridge gives the name.
    pub by_bridge: BTreeMap<PciId, String>,
    /// AMD: ids of chipset parts that give away the series, such as "500 Series".
    pub amd_series: BTreeMap<PciId, String>,
    /// AMD names to look for in the name of the board, such as `X670E`.
    pub amd_names: BTreeSet<String>,
    pub classes: BTreeMap<String, ChipsetClass>,
    /// Older chips sold for 8th and 9th generation processors, such as `B365`.
    /// With a Coffee Lake processor they count as `Intel300` (05, section 4.1).
    pub follows_coffee_lake: BTreeSet<String>,
}

impl ChipsetTable {
    /// The class of a chipset name. A name we do not have gives `Unknown`.
    pub fn class_of(&self, name: &str, cpu: CpuGeneration) -> ChipsetClass {
        if cpu == CpuGeneration::CoffeeLake && self.follows_coffee_lake.contains(name) {
            return ChipsetClass::Intel300;
        }
        self.classes.get(name).copied().unwrap_or_default()
    }
}

/// One Mac model and the macOS versions it can run. There are no serial numbers here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacModel {
    /// The first version that knows the model. Already corrected for models whose
    /// first version was a special build (03, section 3.5).
    pub min_macos: MacVersion,
    /// The last release that supports it, whatever the point version.
    pub max_release: MacRelease,
    pub has_touch_id: bool,
    /// Apple's name for models with a T2 chip, such as `j137`.
    #[serde(default)]
    pub secure_boot_model: Option<String>,
    /// The board names of this Mac, such as `Mac-CFF7D910A743CAAF`, sorted. One model can
    /// have several. The real table has at least one for each model.
    #[serde(default)]
    pub board_ids: Vec<String>,
    /// How sure the row is for the releases that we cover.
    pub evidence: Evidence,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(family: GpuFamily) -> GpuFacts {
        GpuFacts { family, codename: "Example".into(), kind: GpuKind::Discrete }
    }

    #[test]
    fn exact_ids_win_and_then_the_longest_prefix() {
        let row = |prefix: &str, family| GpuPrefix { vendor: 0x1002, prefix: prefix.into(), facts: facts(family) };
        let mut table = GpuTable {
            exact: [(PciId::new(0x1002, 0x73ef), facts(GpuFamily::Navi23))].into(),
            prefixes: vec![row("73", GpuFamily::Navi21), row("73D", GpuFamily::Navi22)],
        };
        for _ in 0..2 {
            let family = |vendor, device| table.lookup(PciId::new(vendor, device)).map(|facts| facts.family);
            assert_eq!(family(0x1002, 0x73ef), Some(GpuFamily::Navi23));
            assert_eq!(family(0x1002, 0x73df), Some(GpuFamily::Navi22));
            assert_eq!(family(0x1002, 0x73bf), Some(GpuFamily::Navi21));
            // The same digits at another maker are another device.
            assert_eq!(family(0x10de, 0x73bf), None);
            table.prefixes.reverse();
        }
    }

    #[test]
    fn shared_drive_ids_need_the_subsystem() {
        let shared = PciId::new(0x144d, 0xa808);
        let bad = SubsystemId::new(0x144d, 0xa811);
        let data = HardwareData {
            unsupported_nvme: [(shared, vec![bad]), (PciId::new(0x1344, 0x5410), vec![])].into(),
            ..HardwareData::default()
        };
        assert_eq!(data.nvme_unsupported(shared, Some(bad)), Tri::Yes);
        assert_eq!(data.nvme_unsupported(shared, Some(SubsystemId::new(0x144d, 0xa801))), Tri::No);
        assert_eq!(data.nvme_unsupported(shared, None), Tri::Unknown);
        assert_eq!(data.nvme_unsupported(PciId::new(0x1344, 0x5410), None), Tri::Yes);
        assert_eq!(data.nvme_unsupported(PciId::new(0x15b7, 0x5006), None), Tri::No);
    }

    #[test]
    fn chipset_classes_can_follow_the_processor() {
        let table = ChipsetTable {
            classes: [("B365".to_owned(), ChipsetClass::IntelOld)].into(),
            follows_coffee_lake: ["B365".to_owned()].into(),
            ..ChipsetTable::default()
        };
        assert_eq!(table.class_of("B365", CpuGeneration::CoffeeLake), ChipsetClass::Intel300);
        assert_eq!(table.class_of("B365", CpuGeneration::KabyLake), ChipsetClass::IntelOld);
        assert_eq!(table.class_of("Z999", CpuGeneration::CoffeeLake), ChipsetClass::Unknown);
    }
}
