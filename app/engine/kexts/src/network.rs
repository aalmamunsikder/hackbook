//! What to say about network devices, once the kexts are chosen. Whether a device works is
//! in the shared table of `hackbook-data`, not here (00, B06). This only checks that the
//! driver that the table names is really in the plan.

use hackbook_types::{InternetPlan, KextId, KextTier, MacRelease, Message, NetKind, NetworkDevice, NetworkSupport, Tri};

use crate::choose::{PickMap, Picks};
use crate::facts::Facts;

/// `None` if we don't know the device.
pub(crate) fn support(facts: &Facts, picks: &PickMap, device: &NetworkDevice) -> Option<NetworkSupport> {
    let row = facts.network_facts(device)?;
    // Drivers that a person asked for as an experiment. Nobody knows whether they work here.
    if trying(picks, device) {
        return Some(NetworkSupport { works_in_installer: Tri::Unknown, works_in_macos: Tri::Unknown });
    }
    let mut drivers = picks.values().filter(|pick| pick.devices.contains(&device.key)).peekable();
    if row.driver.is_some() && drivers.peek().is_none() {
        return Some(NetworkSupport { works_in_installer: Tri::No, works_in_macos: Tri::No });
    }
    // The table speaks of the driver that it names. This one may be in its place, and it
    // never works in the installer (04, section 3.7).
    let other = drivers.any(|pick| pick.row.id.as_str() == "itlwm");
    Some(if other { NetworkSupport { works_in_installer: Tri::No, ..row.support } } else { row.support })
}

fn trying(picks: &PickMap, device: &NetworkDevice) -> bool {
    picks.values().any(|pick| pick.row.tier == KextTier::Experimental && pick.devices.contains(&device.key))
}

/// OpenCore Legacy Patcher brings the card back, together with the graphics.
fn after_patches(facts: &Facts, picks: &PickMap, device: &NetworkDevice) -> bool {
    let parts = picks.get(&KextId::from_static("IO80211FamilyLegacy"));
    facts.is_patched() && parts.is_some_and(|pick| pick.devices.contains(&device.key))
}

/// Apple had a driver or ours worked in Ventura, and Sonoma took that away.
fn lost_in_sonoma(facts: &Facts, device: &NetworkDevice) -> bool {
    let row = device.id.and_then(|id| facts.input.data.network_row(id));
    let before = row.and_then(|row| row.releases.get(&MacRelease::Ventura));
    device.kind == NetKind::WiFi
        && facts.release >= MacRelease::Sonoma
        && before.is_some_and(|facts| facts.support.works_in_macos.is_yes())
}

const NO_NAME: &str = "your network adapter";

fn name(device: &NetworkDevice) -> &str {
    if device.name.trim().is_empty() { NO_NAME } else { &device.name }
}

/// The driver works, but the person has to know something about it. `online`: another device
/// works in the installer.
fn with_limits(facts: &Facts, picks: &Picks, device: &NetworkDevice, in_macos: Tri, online: bool) -> Option<Message> {
    let driven_by = |kext: &'static str| {
        picks.get(&KextId::from_static(kext)).is_some_and(|pick| pick.devices.contains(&device.key))
    };
    let planned = matches!(&facts.input.plan.internet, InternetPlan::Cable { device: way } if *way == device.key);
    Some(if driven_by("itlwm") {
        match (in_macos.is_yes(), online) {
            (true, true) => Message::info("kexts.wifiAfterwards"),
            (true, false) => Message::warning("kexts.wifiAfterwards"),
            (false, true) => Message::info("kexts.wifiMaybeAfterwards"),
            (false, false) => Message::warning("kexts.wifiMaybeAfterwards"),
        }
    } else if driven_by("AirportItlwm") && facts.release == MacRelease::Sonoma {
        Message::info("kexts.wifiSonoma")
    } else if driven_by("AirportItlwm") {
        Message::info("kexts.airdropNo")
    } else if driven_by("AppleIGB") && (planned || !online) {
        Message::warning("kexts.cableOnlyUnstable")
    } else if driven_by("AppleIGB") {
        Message::info("kexts.cableUnstable")
    } else {
        return None;
    })
}

pub(crate) fn notices(facts: &Facts, picks: &Picks) -> Vec<Message> {
    let mut out = Vec::new();
    let devices: Vec<_> = facts.network().into_iter().map(|d| (d, support(facts, picks, d))).collect();
    let in_macos = |support: &Option<NetworkSupport>| support.map(|s| s.works_in_macos).unwrap_or_default();
    let left_out = |device: &NetworkDevice| {
        let drives = |picks: &PickMap| picks.values().any(|pick| pick.devices.contains(&device.key));
        drives(&picks.missing) && !drives(picks)
    };
    let cable_works = devices.iter().any(|(d, s)| d.kind == NetKind::Ethernet && in_macos(s).is_yes());
    for (device, support) in &devices {
        // It has a driver, but we don't have it yet. That has a notice of its own.
        if left_out(device) {
            continue;
        }
        // One note for each card that says everything about it.
        let mut others = devices.iter().filter(|(other, _)| other.key != device.key);
        let online = others.any(|(_, support)| support.is_some_and(|support| support.works_in_installer.is_yes()));
        if let Some(message) = with_limits(facts, picks, device, in_macos(support), online) {
            out.push(message.with("device", name(device)).with("macos", facts.release));
            continue;
        }
        let message = match (support, in_macos(support)) {
            _ if trying(picks, device) => Message::info("kexts.netTrying"),
            _ if after_patches(facts, picks, device) => Message::warning("kexts.wifiAfterPatches"),
            (_, Tri::Yes) => continue,
            (Some(_), _) if picks.offered_for(&device.key) && !lost_in_sonoma(facts, device) => Message::warning("kexts.netTry"),
            // Not in any table. "Not supported" would be a guess.
            (None, _) => Message::info("kexts.netUnknown"),
            (_, Tri::Unknown) => Message::info("kexts.netUnproven"),
            (_, Tri::No) if lost_in_sonoma(facts, device) && picks.offered_for(&device.key) => Message::warning("kexts.wifiRemovedTry"),
            (_, Tri::No) if lost_in_sonoma(facts, device) => Message::warning("kexts.wifiRemovedByApple"),
            (_, Tri::No) if device.kind == NetKind::Ethernet && !cable_works => Message::warning("kexts.netNoDriver"),
            (_, Tri::No) => Message::info("kexts.netNoDriver"),
        };
        out.push(message.with("device", name(device)).with("macos", facts.release));
    }
    if !devices.iter().any(|(_, support)| in_macos(support).is_yes()) {
        let unsure = devices.iter().any(|(_, support)| in_macos(support).is_unknown());
        out.push(Message::warning(if unsure { "kexts.netUnsure" } else { "kexts.netNone" }));
    } else if devices.iter().all(|(_, support)| support.is_some_and(|support| support.works_in_installer.is_no())) {
        out.push(Message::warning("kexts.netNoneInstalling"));
    }

    // The device that the installer is supposed to use must have a driver there. Otherwise
    // the user would find out only after the PC has started from the stick.
    let planned = match &facts.input.plan.internet {
        InternetPlan::Cable { device } | InternetPlan::WifiInInstaller { device } => Some(device),
        InternetPlan::UsbAdapter | InternetPlan::NotSolved => None,
    };
    if let Some(key) = planned {
        let found = devices.iter().find(|(device, _)| device.key == *key);
        // If only our catalogue lacks the driver, the person already learns to get an adapter.
        if found.is_none_or(|(device, support)| !left_out(device) && support.is_none_or(|support| support.works_in_installer.is_no())) {
            out.push(Message::blocker("kexts.internetNoDriver").with("device", found.map_or(NO_NAME, |(device, _)| name(device))));
        }
    }
    out
}
