//! Which kexts are in the plan (04, sections 3.2 to 3.10).
//!
//! The rules only ask for kexts. After that, dependencies are added, kexts that don't
//! support the release are taken out, and one member of each group is kept. Something that
//! was taken out never comes back, so the loop always ends.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_data::UsbGroup;
use hackbook_types::{
    AudioPlan, BlockStrategy, Bus, Bytes, ChoiceSource, ConfigRequest, ConfigSetting, DarwinVersion, DeviceKey, Evidence, GpuVendor, GraphicsDriver, InputKind, KernelQuirk, KernelRange,
    KextId, KextTier, MacRelease, Message, MessageKey, Need, PropertyValue, RuleId,
};

use crate::facts::{is_chip, Facts, Hit, Touch};
use crate::sound::{rank_layouts, RankedLayout};
use crate::table::{Group, KextRow};
use crate::missing::{must_have, Missing};
use crate::order::uses;
use crate::{network, ChosenKext, KextError, KextSelection};

/// A chosen kext and why.
#[derive(Clone, Debug)]
pub(crate) struct Pick<'a> {
    pub row: &'a KextRow,
    /// Where the kext is needed, not yet what it supports.
    pub kernel: KernelRange,
    pub rule: RuleId,
    pub reason: MessageKey,
    pub evidence: Evidence,
    pub devices: Vec<DeviceKey>,
    by_user: bool,
}

pub(crate) type PickMap<'a> = BTreeMap<KextId, Pick<'a>>;

/// The final choice, and what has to be said about kexts that were left out.
#[derive(Debug, Default)]
pub(crate) struct Picks<'a> {
    map: PickMap<'a>,
    /// Wanted, but the catalogue does not have them.
    pub missing: Missing<'a>,
    notices: Vec<Message>,
    /// Extras and experiments that fit this PC, in use or not, with their devices.
    offers: Vec<(KextId, Vec<DeviceKey>)>,
}

impl Picks<'_> {
    pub fn offers(&self) -> Vec<KextId> {
        self.offers.iter().map(|(kext, _)| kext.clone()).collect()
    }

    /// An extra or an experiment would drive this device.
    pub fn offered_for(&self, device: &DeviceKey) -> bool {
        self.offers.iter().any(|(_, devices)| devices.contains(device))
    }
}

impl<'a> std::ops::Deref for Picks<'a> {
    type Target = PickMap<'a>;

    fn deref(&self) -> &PickMap<'a> {
        &self.map
    }
}

fn id(name: &'static str) -> KextId {
    KextId::from_static(name)
}

/// The smallest range that covers both.
pub(crate) fn hull(a: &KernelRange, b: &KernelRange) -> KernelRange {
    KernelRange {
        min: a.min.min(b.min),
        max: match (a.max, b.max) {
            (Some(a), Some(b)) => Some(a.max(b)),
            _ => None,
        },
    }
}

/// With `planning`, a kext that the catalogue does not have is left out, or refused if macOS
/// needs it.
pub(crate) fn choose<'a>(facts: &Facts<'a>, planning: bool) -> Result<Picks<'a>, KextError> {
    let mut picks = Picks::default();
    let mut wanted = PickMap::new();
    for row in &facts.table.kexts {
        if let Some(pick) = ask_rules(facts, row, &mut picks.notices) {
            wanted.insert(row.id.clone(), pick);
        }
    }
    picks.offers = offers(facts, planning);
    let choices = facts.input.choices;
    let asked: BTreeSet<_> = choices.add.iter().chain(&choices.experimental).collect();
    for kext in asked {
        if facts.table.row(kext).is_none() {
            // Known to us or not: this version of the app can't add it.
            let known = facts.table.later.iter().any(|row| row.id == *kext);
            let key = if known { "kexts.notInThisVersion" } else { "kexts.notInTable" };
            picks.notices.push(Message::warning(key).with("name", kext));
        }
    }
    two_choices_in_a_group(facts, &wanted)?;

    let mut out: BTreeSet<KextId> = BTreeSet::new();
    for kext in &choices.remove {
        let Some(row) = facts.table.row(kext) else { continue };
        if must_have(facts, row) {
            picks.notices.push(Message::info("kexts.cannotRemove").with("name", kext));
        } else {
            out.insert(kext.clone());
        }
    }
    loop {
        let mut map: PickMap = wanted.iter().filter(|(kext, _)| !out.contains(*kext)).map(|(k, p)| (k.clone(), p.clone())).collect();
        if let Some((kext, missing)) = add_dependencies(facts, &mut map, &out)? {
            if !picks.missing.contains_key(&missing) {
                picks.notices.push(Message::info("kexts.removedTogether").with("name", &kext).with("because", missing));
            } else if let Some(pick) = map.get(&kext) {
                if must_have(facts, pick.row) {
                    return Err(picks.missing.refuse(facts, pick));
                }
                picks.missing.insert(kext.clone(), pick.clone());
            }
            out.insert(kext);
            continue;
        }
        if let Some(pick) = map.values().find(|pick| !supported(facts, pick.row).overlaps(&facts.target)) {
            let row = pick.row;
            if row.tier == KextTier::Boot {
                return Err(KextError::NotForRelease { kext: row.id.clone(), release: facts.release });
            }
            // Network devices get their own message.
            if !row.checks_device || pick.by_user {
                picks.notices.push(Message::info("kexts.leftOut").with("name", &row.id).with("macos", facts.release));
            }
            out.insert(row.id.clone());
            continue;
        }
        // Before the groups, so that the other driver of a group can take the place.
        if let Some(pick) = map.values().find(|pick| planning && !in_catalogue(facts, pick, &map)) {
            if must_have(facts, pick.row) {
                return Err(picks.missing.refuse(facts, pick));
            }
            picks.missing.insert(pick.row.id.clone(), pick.clone());
            out.insert(pick.row.id.clone());
            continue;
        }
        if let Some(loser) = group_loser(&map) {
            out.insert(loser);
            continue;
        }
        picks.map = map;
        return Ok(picks);
    }
}

/// Whether the catalogue has every bundle that this kext would bring. We write some ourselves.
fn in_catalogue(facts: &Facts, pick: &Pick, map: &PickMap) -> bool {
    let mut builds = pick.row.builds.iter().filter(|build| facts.takes(build));
    builds.all(|build| {
        let Some(component) = &build.component else { return true };
        let mut used = build.bundles.iter().filter(|bundle| uses(bundle.policy, facts, map));
        used.all(|bundle| facts.input.catalogue.get(component, &bundle.path).is_some())
    })
}

/// The extras and experiments that have something to do in this PC and can be had.
fn offers(facts: &Facts, planning: bool) -> Vec<(KextId, Vec<DeviceKey>)> {
    let extra = |row: &&KextRow| match row.tier {
        KextTier::Optional | KextTier::Experimental => true,
        // Some touchpads get this driver by themselves, others only if the person asks.
        _ => row.id == id("VoodooRMI") && facts.has_touch(Touch::SynapticsPerhaps),
    };
    let there = |row: &KextRow, pick: &Pick| {
        let needed = row.requires.iter().filter_map(|kext| facts.table.row(kext));
        let mut all = needed.map(|row| Pick { row, ..pick.clone() }).chain([pick.clone()]);
        !planning || all.all(|pick| in_catalogue(facts, &pick, &PickMap::new()))
    };
    let mut rows: Vec<_> = facts.table.kexts.iter().filter(extra).filter(|row| supported(facts, row).overlaps(&facts.target)).collect();
    rows.sort_by_key(|row| row.order);
    let fitting = rows.into_iter().filter_map(|row| Some((row, rules(facts, row, true)?)));
    fitting.filter(|(row, pick)| there(row, pick)).map(|(row, pick)| (row.id.clone(), pick.devices)).collect()
}

/// Asks all rules of one kext. `None` if nobody needs it.
fn ask_rules<'a>(facts: &Facts<'a>, row: &'a KextRow, notices: &mut Vec<Message>) -> Option<Pick<'a>> {
    let choices = facts.input.choices;
    let by_user = match row.tier {
        KextTier::Experimental => choices.experimental.contains(&row.id),
        _ => choices.add.contains(&row.id),
    };
    if matches!(row.tier, KextTier::Optional | KextTier::Experimental) && !by_user {
        return None;
    }
    let pick = rules(facts, row, by_user);
    if by_user && pick.is_none() {
        notices.push(Message::info("kexts.notNeeded").with("name", &row.id));
    }
    pick
}

fn rules<'a>(facts: &Facts<'a>, row: &'a KextRow, by_user: bool) -> Option<Pick<'a>> {
    let mut pick: Option<Pick> = None;
    for rule in &row.rules {
        if !rule.covers(facts.release) || !rule.kernel.overlaps(&facts.target) || (rule.only_if_asked && !by_user) {
            continue;
        }
        let hits = facts.hits(&rule.when).into_iter().filter(|hit| knows_device(facts, row, hit));
        for hit in hits {
            let evidence = Evidence::weakest([rule.evidence, row.evidence, hit.sure]);
            let new = Pick {
                row,
                kernel: rule.kernel,
                rule: rule.rule.clone(),
                reason: rule.reason.clone(),
                evidence,
                devices: hit.device.into_iter().collect(),
                by_user,
            };
            pick = Some(match pick {
                None => new,
                Some(old) => {
                    // The best proven reason is shown. Needed for both: cover both.
                    let kernel = hull(&old.kernel, &new.kernel);
                    let mut devices: Vec<_> = old.devices.iter().chain(&new.devices).cloned().collect();
                    devices.sort();
                    devices.dedup();
                    let best = if new.evidence > old.evidence { new } else { old };
                    Pick { kernel, devices, ..best }
                }
            });
        }
    }
    pick
}

/// OpenCore doesn't check whether a driver knows the chip, so we do. Without a list in the
/// catalogue the answer is "maybe", and the rule decides alone.
fn knows_device(facts: &Facts, row: &KextRow, hit: &Hit) -> bool {
    let Some(pci) = hit.id.and_then(|id| id.pci()).filter(|_| row.checks_device) else { return true };
    let builds = row.builds.iter().filter(|build| facts.takes(build));
    let answers: Vec<_> = builds
        .filter_map(|build| {
            let meta = facts.input.catalogue.get(build.component.as_ref()?, &build.bundles.first()?.path);
            meta?.takes(pci)
        })
        .collect();
    answers.is_empty() || answers.contains(&true)
}

/// Two drivers for the same job, both chosen by the user, and both possible.
fn two_choices_in_a_group(facts: &Facts, wanted: &PickMap) -> Result<(), KextError> {
    let mut chosen: BTreeMap<Group, &KextId> = BTreeMap::new();
    for pick in wanted.values().filter(|pick| pick.by_user && supported(facts, pick.row).overlaps(&facts.target)) {
        let Some(group) = pick.row.group else { continue };
        if let Some(other) = chosen.insert(group, &pick.row.id) {
            return Err(KextError::ChoiceConflict { a: other.clone(), b: pick.row.id.clone() });
        }
    }
    Ok(())
}

/// Adds everything that the kexts need. If something needed was taken out, returns the
/// kext that can't stay, and why.
fn add_dependencies<'a>(
    facts: &Facts<'a>,
    map: &mut PickMap<'a>,
    out: &BTreeSet<KextId>,
) -> Result<Option<(KextId, KextId)>, KextError> {
    let mut open: Vec<KextId> = map.keys().cloned().collect();
    while let Some(next) = open.pop() {
        let Some(pick) = map.get(&next).cloned() else { continue };
        for needed in &pick.row.requires {
            if out.contains(needed) {
                return Ok(Some((next, needed.clone())));
            }
            if map.contains_key(needed) {
                continue;
            }
            let row = facts.table.row(needed).ok_or_else(|| KextError::Table(format!("{needed} is missing")))?;
            let new = Pick {
                row,
                kernel: pick.kernel,
                rule: RuleId::from_static("04.3.10"),
                reason: MessageKey::from_static("kexts.why.neededByOther"),
                evidence: Evidence::weakest([pick.evidence, row.evidence]),
                devices: pick.devices.clone(),
                by_user: false,
            };
            map.insert(needed.clone(), new);
            open.push(needed.clone());
        }
    }
    // A dependency has to be there for every kext that needs it. The dependency may have
    // been added for a narrower range, so widen it until nothing changes.
    loop {
        let mut changes = Vec::new();
        for pick in map.values() {
            for needed in &pick.row.requires {
                if let Some(other) = map.get(needed) {
                    let wide = hull(&other.kernel, &pick.kernel);
                    if wide != other.kernel {
                        changes.push((needed.clone(), wide));
                    }
                }
            }
        }
        if changes.is_empty() {
            return Ok(None);
        }
        for (needed, wide) in changes {
            if let Some(pick) = map.get_mut(&needed) {
                pick.kernel = hull(&pick.kernel, &wide);
            }
        }
    }
}

/// The versions that a kext and everything it needs support. The table has no circles.
pub(crate) fn supported(facts: &Facts, row: &KextRow) -> KernelRange {
    let mut builds = row.builds.iter().map(|build| build.kernel);
    let first = builds.next().unwrap_or_default();
    let own = row.kernel.intersect(&builds.fold(first, |all, next| hull(&all, &next)));
    let needed = row.requires.iter().filter_map(|kext| facts.table.row(kext));
    needed.fold(own, |range, row| range.intersect(&supported(facts, row)))
}

/// A kext that has to go because another one of its group is better: chosen by the user,
/// then by priority. The order of devices never decides.
fn group_loser(map: &PickMap) -> Option<KextId> {
    let mut best: BTreeMap<Group, &Pick> = BTreeMap::new();
    for pick in map.values() {
        let Some(group) = pick.row.group else { continue };
        let Some(other) = best.insert(group, pick) else { continue };
        let rank = |pick: &Pick| (pick.by_user, pick.row.priority);
        let loser = if rank(pick) > rank(other) { other } else { pick };
        return Some(loser.row.id.clone());
    }
    None
}

/// The summary: reasons, requests to the config module and messages.
pub(crate) fn describe(facts: &Facts, picks: &Picks) -> KextSelection {
    let mut kexts: Vec<_> = picks
        .values()
        .map(|pick| {
            let chosen = ChosenKext {
                id: pick.row.id.clone(),
                tier: pick.row.tier,
                kernel: pick.kernel.intersect(&supported(facts, pick.row)),
                rule: pick.rule.clone(),
                reason: pick.reason.clone(),
                evidence: pick.evidence,
                devices: pick.devices.clone(),
            };
            (pick.row.order, chosen)
        })
        .collect();
    kexts.sort_by_key(|(order, _)| *order);

    let mut notices = picks.notices.clone();
    notices.extend(picks.missing.notices(facts, picks));
    notices.extend(network::notices(facts, picks));
    let audio = sound(facts, picks, &mut notices);
    other_notices(facts, picks, &mut notices);
    notices.sort_by(|a, b| (b.severity, &a.key, &a.args).cmp(&(a.severity, &b.key, &b.args)));
    notices.dedup();
    KextSelection { kexts: kexts.into_iter().map(|(_, kext)| kext).collect(), audio, requests: requests(facts, picks), notices }
}

fn sound(facts: &Facts, picks: &Picks, notices: &mut Vec<Message>) -> Option<AudioPlan> {
    let profile = facts.input.profile;
    let Some(chip) = facts.sound else {
        if let Some(chip) = facts.refused_sound {
            notices.push(Message::warning("kexts.audioVersionNo").with("device", &chip.name));
            return None;
        }
        // A chip that our table doesn't know. No chip at all is nothing to talk about.
        if let Some(chip) = profile.audio.iter().filter(|chip| is_chip(chip) && facts.is_on(&chip.key)).min_by_key(|chip| &chip.key) {
            notices.push(Message::warning("kexts.audioUnknown").with("device", &chip.name));
        }
        return None;
    };
    let mut drivers = [id("AppleALC"), id("SimpleHDA")].into_iter().filter_map(|kext| picks.get(&kext));
    let Some(driver) = drivers.next() else {
        if facts.release == MacRelease::Tahoe {
            notices.push(Message::warning("kexts.audioTahoe").with("device", &chip.name));
        }
        return None;
    };
    let codec = chip.id.and_then(|id| id.codec())?;
    if facts.release == MacRelease::Tahoe {
        let own = driver.row.id.as_str() == "AppleALC";
        notices.push(Message::warning(if own { "kexts.audioAfterPatches" } else { "kexts.audioUnofficial" }).with("device", &chip.name));
    }
    let ranked = rank_layouts(facts.input.data.codecs.get(&codec)?, &profile.board, facts.laptop);
    let asked = facts.input.choices.audio_layout;
    let chosen = asked.and_then(|id| ranked.iter().find(|layout| layout.id == id));
    if let (Some(asked), None) = (asked, chosen) {
        notices.push(Message::warning("kexts.audioLayoutNotThere").with("layout", asked));
    }
    let layout: RankedLayout = *chosen.or(ranked.first())?;
    let source = if chosen.is_some() { ChoiceSource::UserOverride } else { ChoiceSource::Automatic };
    notices.push(Message::info("kexts.audioTry").with("device", &chip.name));
    Some(AudioPlan {
        driver: driver.row.id.clone(),
        codec,
        controller: chip.controller.clone(),
        layout: layout.id,
        alternatives: ranked.iter().map(|other| other.id).filter(|other| *other != layout.id).collect(),
        source,
        evidence: Evidence::weakest([layout.evidence(), driver.evidence]),
    })
}

fn other_notices(facts: &Facts, picks: &Picks, notices: &mut Vec<Message>) {
    let (profile, plan) = (facts.input.profile, facts.input.plan);
    let display = profile.gpu(&plan.gpu.display);
    let name = display.map(|gpu| gpu.name.as_str()).unwrap_or_default();
    // Its licence forbids what Hackbook does (see `kexts.json`).
    if plan.needs.contains(&Need::GraphicsDriver(GraphicsDriver::NootRx)) {
        // The picture depends on a driver that this version does not add (00, B01).
        notices.push(Message::blocker("kexts.gpuDriverNotYet").with("device", name));
    }
    // What it says is about WhateverGreen.
    if facts.release == MacRelease::Tahoe && picks.contains_key(&id("WhateverGreen")) && display.is_some_and(|gpu| gpu.vendor() == GpuVendor::Amd) {
        notices.push(Message::warning("kexts.tahoeAmdGraphics").with("device", name));
    }
    if facts.surface {
        notices.push(Message::warning("kexts.surfaceUntried"));
    }
    if picks.contains_key(&id("NativeTouchID")) {
        notices.push(Message::info("kexts.touchIdProgram"));
    }
    if facts.laptop {
        // No touchpad rule is proven, so always (00, R07).
        notices.push(Message::info("kexts.keepUsbMouse"));
    } else if profile.input.iter().any(|device| device.kind == InputKind::Keyboard && device.transport == Bus::Ps2) {
        // Many mainboards report such a keyboard without one, so this is only a hint.
        notices.push(Message::info("kexts.roundKeyboard"));
    }
    if facts.is_i2c_unknown() || facts.has_touch(Touch::AlpsI2c) && !picks.contains_key(&id("AlpsHID")) {
        notices.push(Message::info("kexts.touchpadLimited"));
    }
    let chips = |group| {
        let listed = move |usb| facts.input.data.usb_in(group, usb);
        profile.bluetooth.iter().filter(move |d| facts.is_on(&d.key) && d.id.and_then(|id| id.usb()).is_some_and(listed))
    };
    if !picks.contains_key(&id("Ath3kBT")) {
        notices.extend(chips(UsbGroup::BluetoothAtheros).map(|chip| Message::info("kexts.bluetoothNoDriver").with("device", &chip.name)));
    }
    if picks.contains_key(&id("RealtekBluetoothFirmware")) {
        notices.extend(chips(UsbGroup::BluetoothRealtek).map(|chip| Message::info("kexts.bluetoothYoung").with("device", &chip.name)));
    }
    match facts.input.usb_map {
        None => notices.push(Message::info("kexts.usbNotMapped")),
        Some(map) => {
            let left_out = map.left_out + map.controllers.iter().map(|controller| controller.split_ports().1.len()).sum::<usize>();
            if left_out > 0 {
                notices.push(Message::warning("kexts.usbPortsLeftOut").with("count", left_out));
            }
            if map.by_hand {
                notices.push(Message::info("kexts.usbByHand"));
            }
        }
    }
    if picks.values().any(|pick| pick.row.tier == KextTier::Experimental) {
        notices.push(Message::warning("kexts.experimentalChosen"));
    }
}

/// What the kexts need in `config.plist` (04, section 3.12). `SecureBootModel` and
/// `revpatch` are not here: `config` owns them (00, C01 and C02).
fn requests(facts: &Facts, picks: &Picks) -> Vec<ConfigRequest> {
    use Evidence::{ReferenceOnly, Verified};
    let mut out = Vec::new();
    let mut ask = |kext: &'static str, rule: &'static str, evidence, setting| {
        out.push(ConfigRequest { kext: id(kext), setting, rule: RuleId::from_static(rule), evidence });
    };
    let has = |kext: &'static str| picks.contains_key(&id(kext));
    if has("Lilu") {
        ask("Lilu", "04.REQ-1", Verified, ConfigSetting::KernelQuirk(KernelQuirk::DisableLinkeditJettison));
    }
    if has("BlueToolFixup") {
        let guid = "7C436110-AB2A-4BBB-A880-FE41995C9F82";
        for (name, len) in [("bluetoothExternalDongleFailed", 1), ("bluetoothInternalControllerInfo", 14)] {
            let setting = ConfigSetting::Nvram { guid: guid.into(), name: name.into(), value: Bytes(vec![0; len]) };
            ask("BlueToolFixup", "04.REQ-2", Verified, setting);
        }
    }
    if has("IntelBTPatcher") && facts.release == MacRelease::Tahoe {
        ask("IntelBTPatcher", "00.8", Verified, ConfigSetting::BootArgument("-ibtcompatbeta".into()));
    }
    if has("BTLEAdvFixup") {
        ask("BTLEAdvFixup", "04.WIFI-6", ReferenceOnly, ConfigSetting::BootArgument("-btleadv".into()));
    }
    let instead = |identifier: &str, major| ConfigSetting::BlockKext {
        identifier: identifier.into(),
        kernel: KernelRange { min: Some(DarwinVersion::new(major, 0, 0)), max: None },
        strategy: BlockStrategy::Exclude,
    };
    if has("IOSkywalkFamily") {
        ask("IOSkywalkFamily", "04.WIFI-8", ReferenceOnly, instead("com.apple.iokit.IOSkywalkFamily", 23));
        if has("RTL812xLucy") && facts.release == MacRelease::Tahoe {
            // Apple's own driver for the same chip stops macOS beside the older part.
            ask("IOSkywalkFamily", "04.WIFI-8", ReferenceOnly, instead("com.apple.driver.AppleEthernetRL", 25));
        }
    }
    if has("CatalinaBCM5701Ethernet") {
        // Lets it drive the chips that pose as one it knows. The same bytes as in OpenCore Legacy Patcher.
        let setting = ConfigSetting::KernelPatch {
            comment: "Broadcom BCM577XX Patch".into(),
            identifier: "com.apple.iokit.CatalinaBCM5701Ethernet".into(),
            find: Bytes(vec![0xE8, 0xCA, 0x9E, 0xFF, 0xFF, 0x66, 0x89, 0x83, 0x00, 0x05, 0x00, 0x00]),
            replace: Bytes(vec![0xB8, 0xB4, 0x16, 0x00, 0x00, 0x66, 0x89, 0x83, 0x00, 0x05, 0x00, 0x00]),
            kernel: KernelRange { min: Some(DarwinVersion::new(20, 0, 0)), max: None },
        };
        ask("CatalinaBCM5701Ethernet", "04.NET-10", ReferenceOnly, setting);
    }
    // Asking the touchpad again and again always works. It only costs some battery.
    if has("VoodooI2C") && !facts.input.acpi.gpio_trackpad_ready.is_yes() {
        ask("VoodooI2C", "04.REQ-4", Verified, ConfigSetting::BootArgument("-vi2c-force-polling".into()));
    }
    if has("SimpleBCM") {
        // Its driver starts ten seconds later. It may help against the panics of its issue 23, where a PC ran for three
        // minutes with it and nobody waited longer. It costs only this time.
        ask("SimpleBCM", "04.WIFI-7", Evidence::Uncertain, ConfigSetting::BootArgument("sbcmdelay=10000".into()));
    }
    if let Some(pick) = picks.get(&id("AirportBrcmFixup")) {
        for device in &pick.devices {
            let (device, value) = (device.clone(), PropertyValue::Text("pci14e4,43a0".into()));
            ask("AirportBrcmFixup", "04.REQ-6", ReferenceOnly, ConfigSetting::DeviceProperty { device, name: "IOName".into(), value });
        }
    }
    out
}
