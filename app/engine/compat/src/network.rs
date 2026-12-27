//! Network devices (spec 02, step 6.1). Which device works where is a table in
//! `hackbook-data`, shared with the step that picks the drivers (00, B06). It has two
//! answers per release: Apple's installer, and the finished macOS.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_data::{HardwareData, NetworkFacts, NetworkRow, PciGroup};
use hackbook_types::{
    MacRelease, NetKind, NetworkDevice, NetworkSupport, PciId, RuleId, SupportCell, SupportMap, Tri,
};

use crate::cells::{Cells, Kind, KC, KS, KX, NS, OC, OX};

pub(crate) struct NetView {
    /// False: no table knows it, so nothing is said about it.
    pub known: bool,
    pub cells: SupportMap,
    pub support: BTreeMap<MacRelease, NetworkSupport>,
    pub family: NetFamily,
    /// Here the Wi-Fi menu of macOS stays empty, and the HeliPort app takes its place.
    pub own_app: BTreeSet<MacRelease>,
    /// Here its driver may lose the connection.
    pub unstable: BTreeSet<MacRelease>,
    /// The text for a part that only a driver of other people knows, and Hackbook does not add it.
    pub own_words: Option<&'static str>,
}

/// Only what the messages need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NetFamily {
    IntelWifi,
    /// Apple removed its driver in Sonoma, and only a changed system brings it back.
    RemovedWifi,
    Other,
}

/// The one Wi-Fi driver that macOS takes for a network cable (04, section 3.7).
const WITH_OWN_APP: &str = "itlwm";
/// The driver for a network cable that is not stable on every PC. The note in the table says why.
const UNSTABLE: &str = "AppleIGB";

/// The ids come from the table alone. OpenCore Legacy Patcher can bring back the Broadcom
/// Wi-Fi cards that worked before Sonoma (02, rules N4 to N6).
fn family(id: PciId, row: &NetworkRow, data: &HardwareData) -> NetFamily {
    let worked = |(release, facts): (&MacRelease, &NetworkFacts)| {
        *release < MacRelease::Sonoma && facts.support.works_in_macos.is_yes()
    };
    if data.pci_in(PciGroup::WifiIntel, id) {
        NetFamily::IntelWifi
    } else if data.pci_in(PciGroup::WifiBroadcom, id) && row.releases.iter().any(worked) {
        NetFamily::RemovedWifi
    } else {
        NetFamily::Other
    }
}

pub(crate) fn check(device: &NetworkDevice, data: &HardwareData) -> NetView {
    let Some((id, row)) = device.id.and_then(|id| Some((id, data.network_row(id)?))) else {
        return NetView {
            known: false,
            cells: SupportMap::new(),
            support: BTreeMap::new(),
            family: NetFamily::Other,
            own_app: BTreeSet::new(),
            unstable: BTreeSet::new(),
            own_words: None,
        };
    };
    let family = id.pci().map_or(NetFamily::Other, |id| family(id, row, data));
    let rule: RuleId = row.rule.parse().unwrap_or(RuleId::from_static("00.B06"));
    let mut cells = SupportMap::new();
    for (release, facts) in &row.releases {
        let Some(kind) = kind(*release, facts, family) else { continue };
        let major = release.darwin_major();
        for (release, cell) in Cells::new("00.B06", facts.evidence, &[(major..=major, kind)]).0 {
            cells.insert(release, SupportCell { rule: rule.clone(), ..cell });
        }
    }
    let support = row.releases.keys().map(|release| (*release, data.network_support(id, *release))).collect();
    let driven_by = |name| {
        let facts = row.releases.iter().filter(move |(_, facts)| facts.driver.as_deref() == Some(name));
        facts.map(|(release, _)| *release).collect()
    };
    let own_words = match row.rule.as_str() {
        "wifiMediaTek7921" => Some("compat.device.wifiMediaTek"),
        "wifiMediaTek7925" => Some("compat.device.wifiMediaTekNew"),
        "wifiRealtekStick" => Some("compat.device.wifiStick"),
        _ => None,
    };
    NetView { known: true, cells, support, family, own_app: driven_by(WITH_OWN_APP), unstable: driven_by(UNSTABLE), own_words }
}

/// `None` means that it does not work.
fn kind(release: MacRelease, facts: &NetworkFacts, family: NetFamily) -> Option<Kind> {
    match (facts.support.works_in_macos, facts.driver.is_some()) {
        (Tri::Yes, false) => Some(NS),
        (Tri::Yes, true) if family == NetFamily::IntelWifi || facts.driver.as_deref() == Some(UNSTABLE) => Some(KC),
        (Tri::Yes, true) => Some(KS),
        // Neither a yes nor a no.
        (Tri::Unknown, _) => Some(KX),
        (Tri::No, _) if family == NetFamily::RemovedWifi => match release {
            MacRelease::Sonoma | MacRelease::Sequoia => Some(OC),
            MacRelease::Tahoe => Some(OX),
            _ => None,
        },
        (Tri::No, _) => None,
    }
}

/// The device that Apple's installer should use, following the order of 08, S09: a cable
/// with a signal, any cable socket, then Wi-Fi.
pub(crate) fn preference(device: &NetworkDevice) -> u8 {
    match (device.kind, device.link) {
        (NetKind::Ethernet, Tri::Yes) => 0,
        (NetKind::Ethernet, _) => 1,
        (NetKind::WiFi, _) => 2,
        (NetKind::Cellular | NetKind::Unknown, _) => 3,
    }
}
