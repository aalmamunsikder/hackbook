//! Kexts that a plan wants and the catalogue does not have yet. Without some of them macOS
//! does not start. Then there is no plan. Any other one is left out, and the person learns
//! which part will not work. That is also so for the only way to the internet: a USB network
//! adapter helps, and a refusal would treat a known chip worse than one without any driver.

use std::collections::BTreeMap;
use std::ops::Deref;

use hackbook_data::{PciGroup, UsbGroup};
use hackbook_types::{KextId, KextTier, Message, Need, NetKind};

use crate::choose::{Pick, PickMap, Picks};
use crate::facts::Facts;
use crate::table::{KextRow, When};
use crate::KextError;

/// What a kext is for, in the words of a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Purpose {
    Base,
    Graphics,
    Processor,
    Usb,
    Drive,
    Cable,
    Wifi,
    Bluetooth,
    Sound,
    Touchpad,
    Keyboard,
    Battery,
    Brightness,
    CardReader,
    Other,
}

/// What was left out because the catalogue does not have it.
#[derive(Debug, Default)]
pub(crate) struct Missing<'a>(PickMap<'a>);

impl<'a> Deref for Missing<'a> {
    type Target = PickMap<'a>;

    fn deref(&self) -> &PickMap<'a> {
        &self.0
    }
}

/// Without it macOS does not start, or `config` would have to refuse the build.
pub(crate) fn must_have(facts: &Facts, row: &KextRow) -> bool {
    let start = row.tier == KextTier::Boot && row.removable_from.is_none_or(|from| facts.release < from);
    start || (row.id.as_str() == "NVMeFix" && facts.input.plan.needs.contains(&Need::NvmeFix))
        || (row.id.as_str() == "PC711Probe" && facts.input.plan.needs.contains(&Need::SkHynixDrive))
}

impl<'a> Missing<'a> {
    pub fn insert(&mut self, kext: KextId, pick: Pick<'a>) {
        self.0.insert(kext, pick);
    }

    /// There is no plan without this one.
    pub fn refuse(&self, facts: &Facts, pick: &Pick) -> KextError {
        let notice = match purpose(facts, pick) {
            Purpose::Graphics => Message::blocker("kexts.missing.graphics"),
            Purpose::Processor => Message::blocker("kexts.missing.processor"),
            Purpose::Usb => Message::blocker("kexts.missing.usb"),
            Purpose::Drive => Message::blocker("kexts.missing.drive"),
            _ => Message::blocker("kexts.missing.base"),
        };
        KextError::NotYet { kext: pick.row.id.clone(), notice: Box::new(with_names(facts, pick, notice)) }
    }

    /// One notice for each part that will not work. A part with another driver is fine.
    pub fn notices(&self, facts: &Facts, picks: &Picks) -> Vec<Message> {
        let mut told = BTreeMap::new();
        for pick in self.values() {
            if pick.row.group.is_some_and(|group| picks.values().any(|other| other.row.group == Some(group))) {
                continue;
            }
            let purpose = purpose(facts, pick);
            let notice = match purpose {
                Purpose::Cable => Message::warning("kexts.without.cable"),
                Purpose::Wifi => Message::warning("kexts.without.wifi"),
                Purpose::Bluetooth => Message::warning("kexts.without.bluetooth"),
                Purpose::Sound => Message::warning("kexts.without.sound"),
                Purpose::Touchpad => Message::warning("kexts.without.touchpad"),
                Purpose::Keyboard => Message::warning("kexts.without.keyboard"),
                Purpose::Battery => Message::warning("kexts.without.battery"),
                Purpose::Brightness => Message::info("kexts.without.brightness"),
                Purpose::CardReader => Message::info("kexts.without.cardReader"),
                Purpose::Drive => Message::info("kexts.without.drive"),
                _ => Message::info("kexts.without.other"),
            };
            // Two network adapters are two parts.
            let part = pick.devices.first().filter(|_| matches!(purpose, Purpose::Cable | Purpose::Wifi));
            told.entry((purpose, part)).or_insert_with(|| with_names(facts, pick, notice));
        }
        told.into_values().collect()
    }
}

fn purpose(facts: &Facts, pick: &Pick) -> Purpose {
    match pick.row.id.as_str() {
        "WhateverGreen" | "WhateverXe" | "NootedRed" | "HackbookRadeon" | "AMFIAnchor" | "AMFIAnchorInjector" | "AMFIPass" => return Purpose::Graphics,
        "USBToolBox" => return Purpose::Usb,
        "SMCBatteryManager" => return Purpose::Battery,
        "BrightnessKeys" => return Purpose::Brightness,
        "VoodooPS2Controller" => return Purpose::Keyboard,
        "RestrictEvents" | "AsusSMC" | "YogaSMC" => return Purpose::Other,
        "LegacyWiFiCompat" | "IOSkywalkFamily" | "IO80211FamilyLegacy" | "corecaptureElCap" | "AirPortAtheros40-Tahoe" => return Purpose::Wifi,
        "BTLEAdvFixup" => return Purpose::Bluetooth,
        "PC711Probe" => return Purpose::Drive,
        _ => {}
    }
    let mut kinds = pick.row.rules.iter().map(|rule| match &rule.when {
        When::Always if pick.row.tier == KextTier::Boot => Purpose::Base,
        When::ArrowLake | When::SeveralSockets | When::NoAvx2 | When::IntelBigPlatform | When::AsusIntelLaptop | When::OldIntelClocks | When::AmdLaptopClocks | When::SandyBridge | When::SandyOrIvyBridge | When::HybridIntel => Purpose::Processor,
        When::AmdCpu if pick.row.tier == KextTier::Boot => Purpose::Processor,
        When::UsbMap | When::NoUsbMap | When::UsbToolBox => Purpose::Usb,
        When::Pci(PciGroup::XhciUnsupported) => Purpose::Usb,
        When::Pci(PciGroup::CardReaderRealtek) => Purpose::CardReader,
        When::AmdLaptopUsb => Purpose::Usb,
        When::NvmeDrive | When::SataOnList => Purpose::Drive,
        When::SoundChip | When::SoundAfterPatches | When::SoundWithoutPatches => Purpose::Sound,
        When::WideEcFields => Purpose::Battery,
        When::Usb(UsbGroup::CardReaderRealtek) => Purpose::CardReader,
        When::FingerprintReader | When::PretendNetwork => Purpose::Other,
        When::Usb(_) => Purpose::Bluetooth,
        When::I2cTouchpad | When::I2cHidTouchpad | When::SynapticsOverI2c | When::SynapticsOverSmbus | When::SynapticsPerhaps | When::ElanOverSmbus | When::AlpsTouchpad => {
            Purpose::Touchpad
        }
        When::Network(_) | When::NetworkPci(_) | When::AfterPatches(_) => {
            let device = facts.input.profile.network.iter().find(|device| pick.devices.contains(&device.key));
            if device.is_some_and(|device| device.kind == NetKind::WiFi) { Purpose::Wifi } else { Purpose::Cable }
        }
        _ => Purpose::Other,
    });
    kinds.find(|kind| *kind != Purpose::Other).unwrap_or(Purpose::Other)
}

/// The kext, and the network adapter that needs it. A PC can have several of them.
fn with_names(facts: &Facts, pick: &Pick, notice: Message) -> Message {
    let notice = notice.with("name", &pick.row.id);
    let device = facts.input.profile.network.iter().find(|device| pick.devices.contains(&device.key));
    match device {
        Some(device) if device.name.trim().is_empty() => notice.with("device", "your network adapter"),
        Some(device) => notice.with("device", &device.name),
        None => notice,
    }
}
