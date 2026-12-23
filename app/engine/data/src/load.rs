//! Reads the table files. Everything is an error here that could make a table smaller
//! than it looks: a misspelled name, a wrong id, an id that is there twice.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_types::{
    ChipsetClass, Evidence, GpuFamily, GpuKind, HwId, MacModelId, MacRelease, NetworkSupport, Offer, PciId,
    PlatformMatch, SubsystemId, SupportMatrix, SupportRow, Tri, UsbId,
};
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::{
    AudioLayout, ChipsetTable, DataError, GpuFacts, GpuPrefix, GpuTable, HardwareData, MacModel, NetworkFacts,
    NetworkRow, NvmeNames, PciGroup, PointRelease, ReleaseFacts, SubsystemGroup, TableInfo, TouchpadGroup, UsbGroup,
};

macro_rules! table {
    ($info:ident, $name:literal) => {
        read($name, include_str!(concat!("../tables/", $name, ".json")), &mut $info)?
    };
}

pub(crate) fn load() -> Result<HardwareData, DataError> {
    let mut info = Vec::new();
    let releases: Releases = table!(info, "macos_releases");
    let gpus: Gpus = table!(info, "gpus");
    let groups: Groups = table!(info, "device_groups");
    let gpu_identities = table!(info, "gpu_identities");
    let unsupported_nvme = table!(info, "nvme_unsupported");
    let nvme_names: NvmeNames = table!(info, "nvme_names");
    let codecs: BTreeMap<PciId, Vec<AudioLayout>> = table!(info, "audio_codecs");
    let codec_revisions: BTreeMap<PciId, Vec<String>> = table!(info, "codec_revisions");
    let chipsets: Chipsets = table!(info, "chipsets");
    let touchpads: BTreeMap<TouchpadGroup, Vec<String>> = table!(info, "touchpads");
    let mac_models: BTreeMap<MacModelId, MacModel> = table!(info, "mac_models");
    let network: Vec<NetworkText> = table!(info, "network_support");
    let support: Matrix = table!(info, "support_matrix");

    let maker = |(vendor, others): (String, _)| u16::from_str_radix(&vendor, 16).map(|vendor| (vendor, others));
    let nvme_makers = groups.nvme_makers.clone().into_iter().map(maker).collect::<Result<_, _>>();
    let data = HardwareData {
        as_of: info.iter().map(|table| table.as_of.clone()).max().unwrap_or_default(),
        releases: releases.releases,
        point_releases: releases.point_releases,
        gpus: gpus.table()?,
        network: network.into_iter().map(|row| row.resolve(&groups)).collect::<Result<_, _>>()?,
        pci_groups: groups.pci,
        usb_groups: groups.usb,
        subsystem_groups: groups.with_subsystem,
        gpu_identities,
        unsupported_nvme,
        nvme_names,
        nvme_makers: nvme_makers.map_err(|error| invalid("device_groups", error))?,
        codecs,
        codec_revisions: codec_revisions.into_iter().map(revisions).collect::<Result<_, _>>()?,
        chipsets: chipsets.into(),
        touchpads: touchpads.into_iter().flat_map(|(group, ids)| ids.into_iter().map(move |id| (id, group))).collect(),
        mac_models,
        support: support.expand(),
        tables: info,
    };
    data.check()?;
    Ok(data)
}

pub(crate) fn invalid(file: &'static str, problem: impl ToString) -> DataError {
    DataError::Invalid { file, problem: problem.to_string() }
}

fn revisions((codec, list): (PciId, Vec<String>)) -> Result<(PciId, BTreeSet<u32>), DataError> {
    let read = |text: &String| u32::from_str_radix(text, 16).map_err(|error| invalid("codec_revisions", error));
    Ok((codec, list.iter().map(read).collect::<Result<_, _>>()?))
}

/// Reads one file and adds its head to `tables`.
fn read<T: DeserializeOwned>(name: &'static str, text: &str, tables: &mut Vec<TableInfo>) -> Result<T, DataError> {
    #[derive(Deserialize)]
    struct Format {
        schema: u32,
    }
    #[derive(Deserialize)]
    struct Body<T> {
        data: T,
    }
    fn part<T: DeserializeOwned>(name: &'static str, text: &str) -> Result<T, DataError> {
        serde_json::from_str(text).map_err(|error| invalid(name, error))
    }
    let Format { schema } = part(name, text)?;
    if schema != 1 {
        return Err(invalid(name, format!("format {schema} is not known")));
    }
    let info: TableInfo = part(name, text)?;
    if info.table != name {
        return Err(invalid(name, format!("this is the table {:?}", info.table)));
    }
    tables.push(info);
    Ok(part::<Body<T>>(name, text)?.data)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Releases {
    releases: BTreeMap<MacRelease, ReleaseFacts>,
    point_releases: Vec<PointRelease>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Groups {
    pci: BTreeMap<PciGroup, BTreeSet<PciId>>,
    usb: BTreeMap<UsbGroup, BTreeSet<UsbId>>,
    with_subsystem: BTreeMap<SubsystemGroup, BTreeMap<PciId, Vec<SubsystemId>>>,
    #[serde(default)]
    nvme_makers: BTreeMap<String, BTreeSet<PciId>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Gpus {
    devices: Vec<GpuText>,
    prefixes: Vec<GpuText>,
}

/// One chip. `devices` are full ids, or their first digits in a prefix row.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GpuText {
    vendor: String,
    codename: String,
    family: GpuFamily,
    kind: GpuKind,
    devices: Vec<String>,
}

impl Gpus {
    fn table(self) -> Result<GpuTable, DataError> {
        const FILE: &str = "gpus";
        let mut table = GpuTable::default();
        for row in self.devices {
            let facts = GpuFacts { family: row.family, codename: row.codename, kind: row.kind };
            for device in row.devices {
                let id = format!("{}-{device}", row.vendor).parse().map_err(|error| invalid(FILE, error))?;
                if table.exact.insert(id, facts.clone()).is_some() {
                    return Err(invalid(FILE, format!("{id} is there twice")));
                }
            }
        }
        for row in self.prefixes {
            let facts = GpuFacts { family: row.family, codename: row.codename, kind: row.kind };
            let vendor = u16::from_str_radix(&row.vendor, 16).map_err(|error| invalid(FILE, error))?;
            let prefix = |prefix| GpuPrefix { vendor, prefix, facts: facts.clone() };
            table.prefixes.extend(row.devices.into_iter().map(prefix));
        }
        Ok(table)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Chipsets {
    by_bridge: BTreeMap<PciId, String>,
    amd_series: BTreeMap<PciId, String>,
    amd_names: BTreeSet<String>,
    classes: BTreeMap<String, ChipsetClass>,
    follows_coffee_lake: BTreeSet<String>,
}

impl From<Chipsets> for ChipsetTable {
    fn from(file: Chipsets) -> Self {
        ChipsetTable {
            by_bridge: file.by_bridge,
            amd_series: file.amd_series,
            amd_names: file.amd_names,
            classes: file.classes,
            follows_coffee_lake: file.follows_coffee_lake,
        }
    }
}

/// A network row as people write it: groups instead of ids, ranges instead of releases.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NetworkText {
    rule: String,
    #[serde(default)]
    groups: Buses<PciGroup, UsbGroup>,
    #[serde(default)]
    ids: Buses<PciId, UsbId>,
    releases: Vec<NetworkRange>,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Buses<P, U> {
    #[serde(default = "Vec::new")]
    pci: Vec<P>,
    #[serde(default = "Vec::new")]
    usb: Vec<U>,
}

impl<P, U> Default for Buses<P, U> {
    fn default() -> Self {
        Buses { pci: Vec::new(), usb: Vec::new() }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NetworkRange {
    from: MacRelease,
    to: MacRelease,
    installer: Tri,
    macos: Tri,
    driver: Option<String>,
    evidence: Evidence,
}

impl NetworkText {
    fn resolve(self, groups: &Groups) -> Result<NetworkRow, DataError> {
        const FILE: &str = "network_support";
        let missing = |group: &dyn std::fmt::Debug| invalid(FILE, format!("{}: no group {group:?}", self.rule));
        let mut devices = BTreeSet::new();
        for group in &self.groups.pci {
            let ids = groups.pci.get(group).ok_or_else(|| missing(group))?;
            devices.extend(ids.iter().copied().map(HwId::Pci));
        }
        for group in &self.groups.usb {
            let ids = groups.usb.get(group).ok_or_else(|| missing(group))?;
            devices.extend(ids.iter().copied().map(HwId::Usb));
        }
        devices.extend(self.ids.pci.iter().copied().map(HwId::Pci));
        devices.extend(self.ids.usb.iter().copied().map(HwId::Usb));

        let mut releases = BTreeMap::new();
        for range in self.releases {
            let facts = NetworkFacts {
                support: NetworkSupport { works_in_installer: range.installer, works_in_macos: range.macos },
                driver: range.driver,
                evidence: range.evidence,
            };
            for release in MacRelease::ALL.into_iter().filter(|release| (range.from..=range.to).contains(release)) {
                if releases.insert(release, facts.clone()).is_some() {
                    return Err(invalid(FILE, format!("{}: two answers for {release}", self.rule)));
                }
            }
        }
        Ok(NetworkRow { rule: self.rule, devices, releases, note: self.note })
    }
}

/// The support matrix as people write it: one row for many graphics and releases.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Matrix {
    version: u32,
    rows: Vec<MatrixText>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MatrixText {
    #[serde(default, rename = "note")]
    _note: String,
    platform: PlatformMatch,
    gpus: Vec<GpuFamily>,
    releases: Vec<MacRelease>,
    offer: Offer,
    evidence: Evidence,
    tested_on: Vec<String>,
}

impl Matrix {
    fn expand(self) -> SupportMatrix {
        let mut rows = Vec::new();
        for text in self.rows {
            for &gpu in &text.gpus {
                rows.extend(text.releases.iter().map(|&release| SupportRow {
                    platform: text.platform.clone(),
                    gpu,
                    release,
                    offer: text.offer.clone(),
                    evidence: text.evidence,
                    tested_on: text.tested_on.clone(),
                }));
            }
        }
        SupportMatrix { version: self.version, rows }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = r#""table":"example","about":"","asOf":"2026-01-02","sources":[],"evidence":"uncertain","notes":[]"#;

    fn example(schema: u32, name: &'static str, data: &str) -> Result<BTreeMap<PciId, PciId>, DataError> {
        read(name, &format!(r#"{{"schema":{schema},{HEAD},"data":{data}}}"#), &mut Vec::new())
    }

    #[test]
    fn a_damaged_file_is_an_error_with_a_name() {
        assert_eq!(example(1, "example", r#"{"8086-0001":"8086-0002"}"#).map(|rows| rows.len()), Ok(1));
        for (schema, name, data) in [
            (2, "example", "{}"),
            (1, "other", "{}"),
            (1, "example", "[]"),
            (1, "example", r#"{"8086-0001":"8086"}"#),
            (1, "example", "{"),
        ] {
            let error = example(schema, name, data).unwrap_err();
            assert!(error.to_string().starts_with(name), "{error}");
        }
    }

    #[test]
    fn wrong_names_and_gaps_are_errors() {
        let groups = Groups { pci: BTreeMap::new(), usb: BTreeMap::new(), with_subsystem: BTreeMap::new(), nvme_makers: BTreeMap::new() };
        let row = |text: &str| serde_json::from_str::<NetworkText>(text).map(|row| row.resolve(&groups));
        let range = r#"{"from":"mojave","to":"catalina","installer":"no","macos":"yes","evidence":"uncertain"}"#;
        let good = row(&format!(r#"{{"rule":"a","ids":{{"usb":["0BDA-8153"]}},"releases":[{range}]}}"#)).unwrap().unwrap();
        assert_eq!(good.releases.keys().copied().collect::<Vec<_>>(), [MacRelease::Mojave, MacRelease::Catalina]);
        assert!(good.devices.contains(&HwId::Usb(UsbId::new(0x0bda, 0x8153))));
        // The same release twice, a group without ids, and a group that does not exist.
        assert!(row(&format!(r#"{{"rule":"a","releases":[{range},{range}]}}"#)).unwrap().is_err());
        assert!(row(r#"{"rule":"a","groups":{"pci":["wifiIntel"]},"releases":[]}"#).unwrap().is_err());
        assert!(row(r#"{"rule":"a","groups":{"pci":["wifiIntl"]},"releases":[]}"#).is_err());
    }
}
