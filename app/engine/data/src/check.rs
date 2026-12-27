//! Checks between tables. A single table is checked while it is read.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use hackbook_types::{ChipsetClass, GpuFamily, HwId, MacRelease, Offer, PlatformMatch, SupportRow};

use crate::load::invalid;
use crate::{DataError, HardwareData, PciGroup, UsbGroup};

use PciGroup as P;
use UsbGroup as U;

/// A PCI network card is in exactly one of these. Each group has its own driver.
pub(crate) const NETWORK: [PciGroup; 15] = [
    P::EthernetIntelMausi,
    P::EthernetIntelI225,
    P::EthernetIntelIgb,
    P::EthernetIntelX500,
    P::EthernetBroadcom57xx,
    P::EthernetRealtek8100,
    P::EthernetRealtek8111,
    P::EthernetRealtek812x,
    P::EthernetAtherosE2200,
    P::EthernetAquantia,
    P::WifiIntel,
    P::WifiBroadcom,
    P::WifiAtheros,
    P::WifiRtw88,
    P::WifiRtw89,
];
pub(crate) const USB_NETWORK: [UsbGroup; 3] = [U::WifiRtw88, U::WifiRtw89, U::WifiOther];
const BLUETOOTH: [UsbGroup; 5] =
    [U::BluetoothIntel, U::BluetoothBroadcom, U::BluetoothAtheros, U::BluetoothRealtek, U::BluetoothOther];
/// Intel graphics that work, that work with another driver, and that never work.
const GRAPHICS: [PciGroup; 3] = [P::GpuWhateverXe, P::GpuIntelGt1, P::GpuIceLakeSupported];
/// A storage controller works in one way. Bridges are no storage controllers.
const STORAGE: [PciGroup; 7] =
    [P::IntelVmd, P::IntelRaid, P::AmdRaid, P::SataAhci, P::SataIde, P::NvmeDrive, P::ThunderboltBridge];
/// The first group is a part of the second.
const PARTS: [(PciGroup, PciGroup); 4] = [
    (P::EthernetBroadcom57xxFakeId, P::EthernetBroadcom57xx),
    (P::WifiBroadcomNative, P::WifiBroadcom),
    (P::WifiBroadcomFixup, P::WifiBroadcom),
    (P::WifiAtherosHighSierra, P::WifiAtheros),
];

pub(crate) fn check(data: &HardwareData) -> Result<(), DataError> {
    releases(data)?;
    groups(data)?;
    chipsets(data)?;
    devices(data)?;
    network(data)?;
    support(&data.support.rows, data.support.bad_rows())
}

/// An error unless `ok`. The text is made only when it is needed.
fn need(file: &'static str, ok: bool, problem: impl FnOnce() -> String) -> Result<(), DataError> {
    if ok { Ok(()) } else { Err(invalid(file, problem())) }
}

fn releases(data: &HardwareData) -> Result<(), DataError> {
    const FILE: &str = "macos_releases";
    for release in MacRelease::ALL {
        let latest = data.releases.get(&release).map(|facts| facts.latest);
        let latest = latest.ok_or_else(|| invalid(FILE, format!("{release} is missing")))?;
        let fits = latest.macos.release() == Some(release) && latest.darwin.release() == Some(release);
        need(FILE, fits, || format!("the latest version of {release} belongs to another release"))?;
        let newer = |row: &&crate::PointRelease| {
            row.macos.release() == Some(release) && (row.macos > latest.macos || row.darwin > latest.darwin)
        };
        let newer = data.point_releases.iter().find(newer);
        need(FILE, newer.is_none(), || format!("{release} has a version that is newer than the latest"))?;
    }
    let mut seen = BTreeSet::new();
    for row in &data.point_releases {
        let fits = row.macos.release().is_some() && row.macos.release() == row.darwin.release();
        need(FILE, fits, || format!("{} and kernel {} do not belong together", row.macos, row.darwin))?;
        need(FILE, seen.insert(row.macos), || format!("{} is there twice", row.macos))?;
    }
    Ok(())
}

/// An id must not be in two of the groups.
fn exclusive<G: Ord + Copy + Debug, I: Ord + Copy + Debug>(
    all: &BTreeMap<G, BTreeSet<I>>,
    groups: &[G],
) -> Result<(), DataError> {
    let mut owner = BTreeMap::new();
    for &group in groups {
        for &id in all.get(&group).into_iter().flatten() {
            if let Some(other) = owner.insert(id, group) {
                return Err(invalid("device_groups", format!("{id:?} is in {other:?} and in {group:?}")));
            }
        }
    }
    Ok(())
}

fn groups(data: &HardwareData) -> Result<(), DataError> {
    exclusive(&data.pci_groups, &NETWORK)?;
    exclusive(&data.pci_groups, &GRAPHICS)?;
    exclusive(&data.pci_groups, &STORAGE)?;
    exclusive(&data.pci_groups, &[P::WifiBroadcomNative, P::WifiBroadcomFixup])?;
    exclusive(&data.usb_groups, &USB_NETWORK)?;
    exclusive(&data.usb_groups, &BLUETOOTH)?;
    for (part, whole) in PARTS {
        let ids = data.pci_groups.get(&part).into_iter().flatten();
        let lost = ids.into_iter().find(|id| !data.pci_in(whole, **id));
        need("device_groups", lost.is_none(), || format!("{part:?} has an id that is not in {whole:?}"))?;
    }
    Ok(())
}

fn chipsets(data: &HardwareData) -> Result<(), DataError> {
    const FILE: &str = "chipsets";
    let table = &data.chipsets;
    let names = table.by_bridge.values().chain(table.amd_series.values());
    for name in names.chain(&table.amd_names).chain(&table.follows_coffee_lake) {
        need(FILE, table.classes.contains_key(name), || format!("{name} has no class"))?;
    }
    let unknown = table.classes.iter().find(|(_, class)| **class == ChipsetClass::Unknown);
    need(FILE, unknown.is_none(), || format!("{unknown:?}: this class does not exist"))
}

fn devices(data: &HardwareData) -> Result<(), DataError> {
    let unknown = data.gpus.exact.iter().find(|(_, facts)| facts.family == GpuFamily::Unknown);
    need("gpus", unknown.is_none(), || format!("{unknown:?}: this family does not exist"))?;
    for row in &data.gpus.prefixes {
        let digits = row.prefix.bytes().all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b));
        let ok = (1..=4).contains(&row.prefix.len()) && digits && row.facts.family != GpuFamily::Unknown;
        need("gpus", ok, || format!("bad range {:?}", row.prefix))?;
    }
    for (real, shown) in &data.gpu_identities {
        need("gpu_identities", real != shown && real.vendor == shown.vendor, || format!("{real} as {shown}"))?;
    }
    nvme(data)?;
    for (codec, layouts) in &data.codecs {
        let different: BTreeSet<_> = layouts.iter().map(|layout| layout.id).collect();
        let ok = !layouts.is_empty() && different.len() == layouts.len();
        need("audio_codecs", ok, || format!("{codec} has no layouts, or one twice"))?;
    }
    for (codec, taken) in &data.codec_revisions {
        let ok = !taken.is_empty() && data.codecs.contains_key(codec);
        need("codec_revisions", ok, || format!("{codec} has no versions, or no layouts"))?;
    }
    let small = data.touchpads.keys().find(|id| id.bytes().any(|b| b.is_ascii_lowercase()));
    need("touchpads", small.is_none(), || format!("{small:?} is not in upper case"))?;
    for (name, model) in &data.mac_models {
        // Models from before High Sierra have a first version that we do not cover.
        let first = model.min_macos.release();
        let ok = first.is_none_or(|first| first <= model.max_release);
        need("mac_models", ok, || format!("{name} ends before it starts"))?;
    }
    Ok(())
}

/// The three ways to recognise an NVMe drive must not contradict each other.
fn nvme(data: &HardwareData) -> Result<(), DataError> {
    let lost = data.unsupported_nvme.keys().find(|id| !data.pci_in(P::NvmeDrive, **id));
    need("nvme_unsupported", lost.is_none(), || format!("{lost:?} is not in the group of NVMe drives"))?;
    for (vendor, others) in &data.nvme_makers {
        let wrong = others.iter().find(|id| id.vendor != *vendor || data.pci_in(P::NvmeDrive, **id));
        need("device_groups", wrong.is_none(), || format!("{wrong:?} is no other device of the maker {vendor:04X}"))?;
    }
    let mut makers = STORAGE.iter().filter(|group| **group != P::NvmeDrive).filter_map(|group| data.pci_groups.get(group)).flatten();
    let wrong = makers.find(|id| data.is_nvme_drive(**id));
    need("device_groups", wrong.is_none(), || format!("{wrong:?} is a controller and counts as an NVMe drive"))?;

    const FILE: &str = "nvme_names";
    let names = &data.nvme_names;
    let good = |name: &String| !name.is_empty() && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let bad = names.unsupported.keys().chain(names.unclear.keys()).find(|name| !good(name));
    need(FILE, bad.is_none(), || format!("{bad:?} is not one word in upper case"))?;
    let mut ids = names.unsupported.values().chain(names.unclear.values().flatten());
    let lost = ids.find(|id| !data.unsupported_nvme.contains_key(id));
    need(FILE, lost.is_none(), || format!("{lost:?} is not in nvme_unsupported"))
}

fn network(data: &HardwareData) -> Result<(), DataError> {
    const FILE: &str = "network_support";
    let mut seen = BTreeSet::new();
    for row in &data.network {
        need(FILE, !row.devices.is_empty(), || format!("{} has no devices", row.rule))?;
        need(FILE, row.releases.len() == MacRelease::ALL.len(), || format!("{} misses a release", row.rule))?;
        let twice = row.devices.iter().find(|id| !seen.insert(**id));
        need(FILE, twice.is_none(), || format!("{twice:?} is in {} and in another row", row.rule))?;
    }
    let pci = NETWORK.iter().filter_map(|group| data.pci_groups.get(group)).flatten().map(|id| HwId::Pci(*id));
    let usb = USB_NETWORK.iter().filter_map(|group| data.usb_groups.get(group)).flatten().map(|id| HwId::Usb(*id));
    let missing = pci.chain(usb).find(|id| !seen.contains(id));
    need(FILE, missing.is_none(), || format!("{missing:?} has no row"))
}

fn support(rows: &[SupportRow], bad: Vec<usize>) -> Result<(), DataError> {
    const FILE: &str = "support_matrix";
    need(FILE, bad.is_empty(), || format!("rows {bad:?} claim more than a test shows, or have a misspelled name"))?;
    // Two rows with different reasons for the same PC: the order would decide which one is shown.
    for (at, row) in rows.iter().enumerate() {
        let rival = |other: &&SupportRow| {
            (row.gpu, row.release) == (other.gpu, other.release)
                && row.offer != other.offer
                && same_kind(&row.offer, &other.offer)
                && overlap(&row.platform, &other.platform)
        };
        let rival = rows.iter().skip(at + 1).find(rival);
        need(FILE, rival.is_none(), || format!("two reasons for {:?} on {}", row.gpu, row.release))?;
    }
    Ok(())
}

fn same_kind(a: &Offer, b: &Offer) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// True if some PC fits both.
fn overlap(a: &PlatformMatch, b: &PlatformMatch) -> bool {
    fn meet<T: Ord>(a: &BTreeSet<T>, b: &BTreeSet<T>) -> bool {
        a.is_empty() || b.is_empty() || !a.is_disjoint(b)
    }
    a.vendor.is_none_or(|vendor| b.vendor.is_none_or(|other| vendor == other))
        && meet(&a.generations, &b.generations)
        && meet(&a.form_factors, &b.form_factors)
        && meet(&a.chipsets, &b.chipsets)
}
