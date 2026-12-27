//! The rows in `data/*.json`: platform ids, memory settings by chipset, and settings for
//! single devices. Each file names its sources. Rules read the first row that fits.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use hackbook_types::{
    Bytes, ChipsetClass, CpuGeneration, DarwinVersion, Evidence, GpuFamily, KernelRange, MacRelease, PciId, PropertyValue,
    RuleId, SubsystemId,
};
use serde::Deserialize;

/// The shape as far as OpenCore's settings depend on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Shape {
    /// Also all-in-one PCs and small servers.
    Desktop,
    MiniPc,
    /// Also tablets.
    Laptop,
}

/// Makers whose firmware needs something special.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Maker {
    Asus,
    Hp,
    Lenovo,
    Google,
    Other,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum IgpuRole {
    Display,
    /// Helps with video, shows no picture.
    Headless,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ExtraMemory {
    #[default]
    None,
    Stolen,
    Both,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct IgpuRow {
    pub rule: RuleId,
    pub families: BTreeSet<GpuFamily>,
    pub shapes: BTreeSet<Shape>,
    /// Only for a mini PC that is called NUC.
    #[serde(default)]
    pub nuc: bool,
    pub role: IgpuRole,
    #[serde(default)]
    pub min_release: Option<MacRelease>,
    #[serde(default)]
    pub max_release: Option<MacRelease>,
    /// Only for ids that start like this. Empty means all.
    #[serde(default)]
    pub device_prefixes: Vec<String>,
    /// Only if the built-in screen has at least 1600 x 900 points.
    #[serde(default)]
    pub wide_panel: bool,
    #[serde(default = "platform_key")]
    pub platform_key: String,
    pub platform_id: Bytes,
    #[serde(default)]
    pub spoof: Option<Spoof>,
    #[serde(default)]
    pub memory: ExtraMemory,
    #[serde(default)]
    pub extra: BTreeMap<String, Bytes>,
    /// The platform id to try after a black screen.
    #[serde(default)]
    pub next: Option<Bytes>,
    pub evidence: Evidence,
    /// If the source of `extra` is weaker than the one of the row.
    #[serde(default)]
    extra_evidence: Option<Evidence>,
}

fn platform_key() -> String {
    "AAPL,ig-platform-id".to_owned()
}

/// The device id that macOS gets to see. The lists hold device ids as four hex digits.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Spoof {
    pub to: Bytes,
    #[serde(default)]
    unless: Vec<String>,
    #[serde(default)]
    only: Vec<String>,
    /// If its source is weaker than the one of the row.
    #[serde(default)]
    evidence: Option<Evidence>,
}

/// One entry in the list of connectors that belongs to a platform id: its bus and its kind. Its place in the list is
/// the number in `framebuffer-conX`, not the number that the manual of WhateverGreen shows before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Connector(pub u8, pub ConnectorKind);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ConnectorKind {
    Panel,
    Dp,
    Hdmi,
    Unused,
}

/// Graphics that macOS accepts only under the id of another model.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OtherIdRow {
    #[serde(rename = "rule")]
    _rule: RuleId,
    device_prefixes: Vec<String>,
    #[serde(default)]
    max_release: Option<MacRelease>,
}

impl Spoof {
    fn for_device(&self, id: PciId) -> Option<&Bytes> {
        let device = format!("{:04X}", id.device);
        let wanted = self.only.is_empty() || self.only.contains(&device);
        (wanted && !self.unless.contains(&device)).then_some(&self.to)
    }
}

pub(crate) struct IgpuCase {
    pub family: GpuFamily,
    pub id: PciId,
    pub shape: Shape,
    pub nuc: bool,
    pub role: IgpuRole,
    pub release: MacRelease,
    pub wide_panel: bool,
}

impl IgpuRow {
    pub fn extra_evidence(&self) -> Evidence {
        Evidence::weakest([self.evidence, self.extra_evidence.unwrap_or(self.evidence)])
    }

    /// The id to pretend, if this device needs one, and how sure we are.
    pub fn spoof_for(&self, id: PciId) -> Option<(&Bytes, Evidence)> {
        let spoof = self.spoof.as_ref()?;
        let evidence = Evidence::weakest([self.evidence, spoof.evidence.unwrap_or(self.evidence)]);
        Some((spoof.for_device(id)?, evidence))
    }

    fn fits(&self, case: &IgpuCase) -> bool {
        let device = format!("{:04X}", case.id.device);
        self.families.contains(&case.family)
            && self.shapes.contains(&case.shape)
            && (!self.nuc || case.nuc)
            && self.role == case.role
            && self.min_release.is_none_or(|min| min <= case.release)
            && self.max_release.is_none_or(|max| case.release <= max)
            && (self.device_prefixes.is_empty() || self.device_prefixes.iter().any(|p| device.starts_with(p.as_str())))
            && (!self.wide_panel || case.wide_panel)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BooterRow {
    pub classes: BTreeSet<ChipsetClass>,
    /// Processors whose boards have no class of their own.
    #[serde(default)]
    pub generations: BTreeSet<CpuGeneration>,
    #[serde(default)]
    pub shapes: BTreeSet<Shape>,
    #[serde(default)]
    pub chipsets: BTreeSet<String>,
    /// A 9th generation processor or newer.
    #[serde(default, rename = "newCore")]
    pub new_core: bool,
    #[serde(default)]
    pub maker: Option<Maker>,
    #[serde(rename = "DevirtualiseMmio")]
    pub devirtualise_mmio: bool,
    #[serde(rename = "EnableWriteUnprotector")]
    pub enable_write_unprotector: bool,
    #[serde(rename = "SetupVirtualMap")]
    pub setup_virtual_map: bool,
    #[serde(rename = "ProtectUefiServices")]
    pub protect_uefi_services: bool,
    #[serde(default)]
    pub mmio: Vec<MmioRow>,
    /// The addresses can only be read from a start log.
    #[serde(default, rename = "mmioFromLog")]
    pub mmio_from_log: bool,
    evidence: Evidence,
    /// Settings with weaker evidence than the row.
    #[serde(default)]
    weaker: BTreeMap<String, Evidence>,
}

impl BooterRow {
    pub fn evidence(&self, setting: &str) -> Evidence {
        Evidence::weakest([self.evidence, self.weaker.get(setting).copied().unwrap_or(self.evidence)])
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MmioRow {
    pub rule: RuleId,
    pub address: i64,
    pub evidence: Evidence,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PropertyRow {
    pub rule: RuleId,
    ids: BTreeSet<PciId>,
    #[serde(default)]
    min_darwin: Option<DarwinVersion>,
    #[serde(default)]
    max_darwin: Option<DarwinVersion>,
    pub set: BTreeMap<String, PropertyValue>,
    pub evidence: Evidence,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArgumentRow {
    pub rule: RuleId,
    pub ids: BTreeSet<PciId>,
    pub argument: String,
    pub evidence: Evidence,
}

/// A device that gives away a certain computer model.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarkerRow {
    id: PciId,
    /// As in the reference: device first, then vendor.
    subsystems: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DeviceFile {
    #[serde(rename = "about")]
    _about: String,
    #[serde(rename = "sources")]
    _sources: Vec<String>,
    properties: Vec<PropertyRow>,
    arguments: Vec<ArgumentRow>,
    flash_protected_thinkpads: Vec<MarkerRow>,
    amd_usb4: BTreeSet<PciId>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IgpuFile {
    #[serde(rename = "about")]
    _about: String,
    #[serde(rename = "sources")]
    _sources: Vec<String>,
    rows: Vec<IgpuRow>,
    /// By platform id.
    connectors: BTreeMap<String, Vec<Connector>>,
    need_other_id: Vec<OtherIdRow>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RowFile<T> {
    #[serde(rename = "about")]
    _about: String,
    #[serde(rename = "sources")]
    _sources: Vec<String>,
    rows: Vec<T>,
}

#[derive(Debug)]
pub(crate) struct Tables {
    igpu: Vec<IgpuRow>,
    connectors: BTreeMap<String, Vec<Connector>>,
    need_other_id: Vec<OtherIdRow>,
    pub booter: Vec<BooterRow>,
    devices: DeviceFile,
}

impl Tables {
    /// Read once, then kept. An error means a damaged program, not a problem of the PC.
    pub fn bundled() -> Result<&'static Tables, String> {
        static TABLES: OnceLock<Result<Tables, String>> = OnceLock::new();
        TABLES.get_or_init(Tables::load).as_ref().map_err(Clone::clone)
    }

    fn load() -> Result<Tables, String> {
        fn rows<T: for<'de> Deserialize<'de>>(name: &str, text: &str) -> Result<T, String> {
            serde_json::from_str(text).map_err(|error| format!("{name}: {error}"))
        }
        let igpu: IgpuFile = rows("igpu.json", include_str!("../data/igpu.json"))?;
        let booter: RowFile<BooterRow> = rows("booter.json", include_str!("../data/booter.json"))?;
        let devices = rows("devices.json", include_str!("../data/devices.json"))?;
        Ok(Tables { igpu: igpu.rows, connectors: igpu.connectors, need_other_id: igpu.need_other_id, booter: booter.rows, devices })
    }

    pub fn igpu(&self, case: &IgpuCase) -> Option<&IgpuRow> {
        self.igpu.iter().find(|row| row.fits(case))
    }

    /// Empty for a platform id that shows no picture.
    pub fn connectors(&self, platform_id: &Bytes) -> &[Connector] {
        self.connectors.get(&platform_id.to_string()).map_or(&[], Vec::as_slice)
    }

    /// macOS does not accept Intel graphics with this device id as they are.
    pub fn needs_other_id(&self, device: u16, release: MacRelease) -> bool {
        let device = format!("{device:04X}");
        self.need_other_id.iter().any(|row| {
            row.max_release.is_none_or(|max| release <= max)
                && row.device_prefixes.iter().any(|prefix| device.starts_with(prefix.as_str()))
        })
    }

    pub fn properties(&self, id: PciId, target: DarwinVersion) -> Option<&PropertyRow> {
        self.devices.properties.iter().find(|row| {
            let range = KernelRange { min: row.min_darwin, max: row.max_darwin };
            row.ids.contains(&id) && range.contains(target)
        })
    }

    pub fn arguments(&self, id: PciId) -> impl Iterator<Item = &ArgumentRow> {
        self.devices.arguments.iter().filter(move |row| row.ids.contains(&id))
    }

    pub fn is_flash_protected(&self, id: PciId, subsystem: SubsystemId) -> bool {
        let text = subsystem.to_pci_legacy();
        self.devices.flash_protected_thinkpads.iter().any(|row| row.id == id && row.subsystems.contains(&text))
    }

    pub fn is_amd_usb4(&self, id: PciId) -> bool {
        self.devices.amd_usb4.contains(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_are_sound() {
        let tables = Tables::bundled().unwrap();
        let digits = |text: &String, max| (1..=max).contains(&text.len()) && text.bytes().all(|b| b"0123456789ABCDEF".contains(&b));
        for row in &tables.igpu {
            assert_eq!(row.platform_id.len(), 4, "{:?}", row.rule);
            assert!(row.next.as_ref().is_none_or(|next| next.len() == 4 && *next != row.platform_id), "{:?}", row.rule);
            assert!(row.device_prefixes.iter().all(|p| digits(p, 4)), "{:?}", row.rule);
            if let Some(spoof) = &row.spoof {
                assert_eq!(spoof.to.len(), 4, "{:?}", row.rule);
                assert!(spoof.only.iter().chain(&spoof.unless).all(|id| digits(id, 4) && id.len() == 4));
            }
            // Weaker evidence, never stronger.
            let spoof = row.spoof.as_ref().and_then(|spoof| spoof.evidence);
            assert!([spoof, row.extra_evidence].into_iter().flatten().all(|own| own < row.evidence || row.evidence == Evidence::Uncertain), "{:?}", row.rule);
            // A picture-less device gets the platform id and nothing else (05, 3.3).
            if row.role == IgpuRole::Headless {
                assert!(row.memory == ExtraMemory::None && row.extra.is_empty(), "{:?}", row.rule);
            }
        }
        assert!(tables.need_other_id.iter().flat_map(|row| &row.device_prefixes).all(|p| digits(p, 4)));
        for row in &tables.booter {
            assert!(row.mmio.is_empty() || row.devirtualise_mmio);
        }
        // Nothing in our tables may claim a test on a real PC.
        let evidence = (tables.igpu.iter().map(|r| r.evidence)).chain(tables.booter.iter().map(|r| r.evidence));
        assert!(evidence.max() == Some(Evidence::Verified));
    }

    #[test]
    fn every_platform_id_with_a_picture_has_its_connectors() {
        let tables = Tables::bundled().unwrap();
        for row in &tables.igpu {
            for id in [Some(&row.platform_id), row.next.as_ref()].into_iter().flatten() {
                let list = tables.connectors(id);
                assert_eq!(list.is_empty(), row.role == IgpuRole::Headless, "{id}");
                // Ice Lake has places for six, all others for four.
                assert!(list.len() <= if row.families.contains(&GpuFamily::IceLake) { 6 } else { 4 }, "{id}");
                // Every socket has a bus of its own.
                let buses: Vec<u8> = list.iter().filter(|c| matches!(c.1, ConnectorKind::Dp | ConnectorKind::Hdmi)).map(|c| c.0).collect();
                assert!(buses.iter().all(|bus| *bus != 0) && buses.iter().collect::<BTreeSet<_>>().len() == buses.len(), "{id}");
            }
        }
    }

    #[test]
    fn every_class_has_a_row_and_unknown_ones_have_none() {
        let tables = Tables::bundled().unwrap();
        for class in ChipsetClass::ALL {
            let general = tables.booter.iter().any(|row| {
                row.classes.contains(class) && row.shapes.is_empty() && row.chipsets.is_empty() && !row.new_core && row.maker.is_none()
            });
            assert_eq!(general, !matches!(class, ChipsetClass::Unknown | ChipsetClass::Unsupported), "{class:?}");
        }
    }

    #[test]
    fn every_supported_family_can_show_a_picture() {
        use GpuFamily as G;
        let tables = Tables::bundled().unwrap();
        let families = [
            G::SandyBridge, G::IvyBridge, G::Haswell, G::Broadwell, G::Skylake, G::KabyLake, G::CoffeeLake, G::CometLake,
        ];
        for family in families {
            for shape in [Shape::Desktop, Shape::MiniPc, Shape::Laptop] {
                for release in MacRelease::ALL {
                    let id = PciId::new(0x8086, 0xffff);
                    let case = IgpuCase { family, id, shape, nuc: false, role: IgpuRole::Display, release, wide_panel: false };
                    assert!(tables.igpu(&case).is_some(), "{family:?} {shape:?} {release}");
                }
            }
        }
    }
}
