//! The table of kexts: `data/kexts.json`, read once and checked.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use hackbook_data::{PciGroup, UsbGroup};
use hackbook_types::{
    ComponentId, Evidence, KernelRange, KextId, KextTier, MacRelease, MessageKey, RelPath, RuleId,
};
use serde::Deserialize;

use crate::KextError;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Table {
    #[allow(dead_code)]
    about: String,
    #[allow(dead_code)]
    as_of: String,
    #[allow(dead_code)]
    credit: BTreeMap<String, String>,
    pub kexts: Vec<KextRow>,
    pub later: Vec<LaterRow>,
}

/// A kext that this version of the app does not add.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LaterRow {
    pub id: KextId,
    why: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct KextRow {
    pub id: KextId,
    /// The place in the load order, as far as nothing else decides it.
    pub order: u16,
    pub tier: KextTier,
    /// The macOS versions that the kext supports.
    #[serde(default)]
    pub kernel: KernelRange,
    /// Only one member of a group can be in a plan.
    #[serde(default)]
    pub group: Option<Group>,
    #[serde(default)]
    pub priority: u8,
    /// Chosen as well. Says nothing about the load order.
    #[serde(default)]
    pub requires: Vec<KextId>,
    /// The catalogue must show that the kext knows the PCI device.
    #[serde(default)]
    pub checks_device: bool,
    /// A kext of the tier `boot` can be removed from this release on.
    #[serde(default)]
    pub removable_from: Option<MacRelease>,
    source: String,
    /// `None`: nobody has established it yet.
    #[allow(dead_code)]
    licence: Option<String>,
    pub evidence: Evidence,
    #[serde(default)]
    #[allow(dead_code)]
    note: String,
    pub rules: Vec<RuleRow>,
    /// Usually one. AirportItlwm has one for each macOS.
    pub builds: Vec<BuildRow>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Group {
    Graphics,
    Audio,
    IntelWifi,
    IntelEthernet,
    Realtek25,
    UsbMap,
    /// They change the same function of macOS, and Lilu allows only one.
    BluetoothPatch,
    CardReader,
    /// The older Wi-Fi parts of macOS, and a driver that must not run beside them.
    WifiParts,
    Tsc,
    I2cHid,
}

/// One reason to add the kext.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RuleRow {
    pub rule: RuleId,
    pub when: When,
    /// Another driver is our own choice here. The user can ask for this one.
    #[serde(default)]
    pub only_if_asked: bool,
    #[serde(default)]
    pub first: Option<MacRelease>,
    #[serde(default)]
    pub last: Option<MacRelease>,
    /// The kext is needed only on these versions. Goes into `MinKernel` and `MaxKernel`.
    #[serde(default)]
    pub kernel: KernelRange,
    pub reason: MessageKey,
    pub evidence: Evidence,
}

impl RuleRow {
    pub fn covers(&self, release: MacRelease) -> bool {
        self.first.is_none_or(|first| first <= release) && self.last.is_none_or(|last| release <= last)
    }
}

/// The question that a rule asks about the PC. `facts.rs` answers it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum When {
    Always,
    IntelCpu,
    AmdCpu,
    ArrowLake,
    SeveralSockets,
    NoAvx2,
    IntelBigPlatform,
    /// Their BIOS changes the clocks of the cores. From Haswell on, and older ones before macOS 12.
    AsusIntelLaptop,
    /// The same laptops and the big platforms, where CpuTscSync does not work: older processors from macOS 12 on.
    OldIntelClocks,
    /// Laptops with an AMD processor by ASUS, or with the driver NootedRed (the reference).
    AmdLaptopClocks,
    SandyBridge,
    SandyOrIvyBridge,
    /// Fast and slow cores together, and many of them.
    HybridIntel,
    CpuNameNeeded,
    /// macOS 13.3 and newer would crash on it without a word for RestrictEvents.
    TakenForAvx2,
    /// The Mac model shows false warnings about memory and cards.
    MacProWarnings,
    TouchIdModel,
    SoundChip,
    /// A sound chip in a PC that needs OpenCore Legacy Patcher for its graphics, or not.
    SoundAfterPatches,
    SoundWithoutPatches,
    NvmeDrive,
    /// Any but a Surface.
    Laptop,
    Surface,
    WideEcFields,
    UsbMap,
    NoUsbMap,
    /// No map, or one beside a map of Apple for the same controller.
    UsbToolBox,
    I2cTouchpad,
    I2cHidTouchpad,
    SynapticsOverI2c,
    SynapticsOverSmbus,
    /// The same, but not sure enough to do it without asking.
    SynapticsPerhaps,
    ElanOverSmbus,
    AlpsTouchpad,
    AsusLaptop,
    DellLaptop,
    /// The tables of the PC describe the special keys of a Lenovo laptop.
    LenovoKeys,
    LightSensor,
    /// USB controllers of some AMD laptops, by the maker of the laptop.
    AmdLaptopUsb,
    /// By its USB id, or by its name in the tables of the PC.
    FingerprintReader,
    /// A SATA controller that newer versions of macOS don't know, not in RAID mode.
    SataOnList,
    /// Our tables have a pretended network port, because macOS can use no card in this PC.
    PretendNetwork,
    /// Never by itself, only because another kext requires it.
    WithOthers,
    /// Never by itself. It is only in the list of the editor.
    ByHand,
    /// The person asked for this other kext.
    Asked(KextId),
    /// A device in a group of `hackbook-data`.
    Pci(PciGroup),
    Usb(UsbGroup),
    /// A network device in a group of `hackbook-data`, whatever the network table says.
    NetworkPci(PciGroup),
    /// The same, but only in a PC that needs OpenCore Legacy Patcher for its graphics.
    AfterPatches(PciGroup),
    /// A Broadcom card that SimpleBCM can drive, unless OpenCore Legacy Patcher brings the older Wi-Fi parts back.
    SimpleBcm,
    /// The person asked for SimpleBCM, and it finds this card only together with AirportBrcmFixup.
    BesideSimpleBcm,
    /// The network table of `hackbook-data` names this driver for the device. It is the
    /// same table that `compat` uses, so both give the same answer (00, B06).
    Network(KextId),
    /// The plan of `compat` needs it.
    Need(hackbook_types::Need),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BuildRow {
    /// `None`: we write the kext ourselves.
    #[serde(default)]
    pub component: Option<ComponentId>,
    #[serde(default)]
    pub kernel: KernelRange,
    #[serde(default, rename = "for")]
    pub pcs: Pcs,
    /// The kext first, then its plug-ins in their load order.
    pub bundles: Vec<BundleRow>,
}

/// Two builds of one kext for the same macOS: the PC decides which one it gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Pcs {
    #[default]
    All,
    /// Only the newer VoodooI2C knows the I2C controller, by the lists of both in the catalogue.
    NewI2c,
    OtherI2c,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BundleRow {
    pub path: RelPath,
    /// From a primary source. The catalogue must agree.
    #[serde(default)]
    pub identifier: Option<String>,
    /// The kext may have no executable file.
    #[serde(default)]
    pub codeless: bool,
    #[serde(default, rename = "use")]
    pub policy: Policy,
    /// Bundles that must load first, if they are in the plan.
    #[serde(default)]
    pub after: Vec<RelPath>,
    /// A plug-in that its parent needs, so it does not wait for the parent.
    #[serde(default)]
    pub before_parent: bool,
}

/// When a nested plug-in is used. OpenCore loads none of them by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Policy {
    #[default]
    Always,
    Never,
    /// Exactly one VoodooInput may run, and VoodooRMI needs its own.
    WithoutRmi,
    WithoutVoodooSmbus,
    WithSynapticsI2c,
    WithSynapticsSmbus,
    BeforeTahoe,
    /// A Broadcom card that OpenCore Legacy Patcher brings back.
    WithPatchedBroadcom,
}

impl Table {
    pub fn bundled() -> Result<&'static Table, KextError> {
        static TABLE: OnceLock<Result<Table, KextError>> = OnceLock::new();
        TABLE.get_or_init(|| Table::read(include_str!("../data/kexts.json"))).as_ref().map_err(Clone::clone)
    }

    pub fn read(json: &str) -> Result<Table, KextError> {
        let table: Table = serde_json::from_str(json).map_err(|e| KextError::Table(e.to_string()))?;
        match table.problem() {
            Some(problem) => Err(KextError::Table(problem)),
            None => Ok(table),
        }
    }

    pub fn row(&self, id: &KextId) -> Option<&KextRow> {
        self.kexts.iter().find(|row| row.id == *id)
    }

    /// What a file format cannot check. The first mistake, or `None`.
    fn problem(&self) -> Option<String> {
        let (mut ids, mut orders, mut paths) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let mut priorities = BTreeSet::new();
        for row in &self.kexts {
            let id = &row.id;
            if !ids.insert(id) || !orders.insert(row.order) {
                return Some(format!("{id}: the name or the order is used twice"));
            }
            if row.source.is_empty() || row.rules.is_empty() || row.builds.is_empty() || row.kernel.is_empty() {
                return Some(format!("{id}: the row is not complete"));
            }
            if row.evidence == Evidence::HardwareTested || row.rules.iter().any(|r| r.evidence == Evidence::HardwareTested) {
                return Some(format!("{id}: nothing was tested on hardware yet"));
            }
            if row.group.is_some_and(|group| !priorities.insert((group, row.priority))) {
                return Some(format!("{id}: the priority is used twice in its group"));
            }
            for bundle in row.builds.iter().flat_map(|build| &build.bundles) {
                if !paths.insert(bundle.path.without_case()) || !bundle.path.as_str().ends_with(".kext") {
                    return Some(format!("{id}: a path is used twice or is not a kext"));
                }
            }
            if row.builds.iter().any(|build| build.bundles.is_empty() || build.kernel.is_empty()) {
                return Some(format!("{id}: a build is empty"));
            }
            let mut drivers = row.rules.iter().filter_map(|rule| match &rule.when {
                When::Network(kext) | When::Asked(kext) => Some(kext),
                _ => None,
            });
            if let Some(missing) = drivers.find(|kext| self.row(kext).is_none()) {
                return Some(format!("{id}: the driver {missing} is missing"));
            }
        }
        for row in &self.kexts {
            // No kext may need itself, not even through others.
            let mut open: Vec<&KextId> = row.requires.iter().collect();
            let mut seen = BTreeSet::new();
            while let Some(next) = open.pop() {
                let Some(needed) = self.row(next) else { return Some(format!("{}: needs {next}, which is missing", row.id)) };
                if *next == row.id {
                    return Some(format!("{}: needs itself", row.id));
                }
                if seen.insert(next) {
                    open.extend(&needed.requires);
                }
            }
            let mut after = row.builds.iter().flat_map(|build| &build.bundles).flat_map(|bundle| &bundle.after);
            if let Some(missing) = after.find(|path| !paths.contains(&path.without_case())) {
                return Some(format!("{}: {missing} is not in the table", row.id));
            }
        }
        let mut later = self.later.iter();
        let bad = later.find(|row| ids.contains(&row.id) || row.why.is_empty());
        bad.map(|row| format!("{}: bad row in the list of later kexts", row.id))
    }
}
