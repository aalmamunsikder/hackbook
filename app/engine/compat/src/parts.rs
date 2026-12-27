//! Sound, Bluetooth, card readers and fingerprint readers (spec 02, steps 6.2 and 6.3).
//! They never decide about a release. Where spec 04 has no driver, a part counts as not working.

use hackbook_data::{HardwareData, PciGroup, UsbGroup};
use hackbook_types::{
    AudioDevice, AudioRole, BluetoothDevice, Evidence, HardwareProfile, HwId, PeripheralDevice, PeripheralKind, SupportMap, Tri,
};

use crate::cells::{Cells, ALL, KC, KS, KX, NS};

/// Whether we know the device, and where it works.
pub(crate) type Look = (bool, SupportMap);

fn look(cells: Option<Cells>) -> Look {
    (cells.is_some(), cells.unwrap_or_default().0)
}

const INTEL: u16 = 0x8086;
const AMD: u16 = 0x1002;

/// Cameras behind Intel's image processor (IPU). Apple has no driver for it, and we found none of other people. The
/// ids are the ones that Linux has in include/media/ipu6-pci-table.h, and those of its follower.
const CAMERAS: [u16; 9] = [0x9a19, 0x4e19, 0x465d, 0x462e, 0xa75d, 0x7d19, 0x645d, 0xb05d, 0xd719];

pub(crate) fn has_intel_camera(profile: &HardwareProfile) -> bool {
    profile.pci.iter().any(|part| part.id.vendor == INTEL && CAMERAS.contains(&part.id.device))
}

/// Whether AppleALC takes this version of the sound chip. `None` for a chip without layouts.
pub(crate) fn driver_takes(device: &AudioDevice, data: &HardwareData) -> Option<Tri> {
    let id = device.id.and_then(HwId::codec).filter(|id| data.codecs.contains_key(id))?;
    Some(data.codec_accepted(id, device.revision))
}

pub(crate) fn audio(device: &AudioDevice, data: &HardwareData) -> Look {
    use Evidence::{ReferenceOnly, Uncertain, Verified};
    let native = || Some(Cells::new("02.6.2", Verified, &[(ALL, NS)]));
    let vendor = match device.id {
        Some(HwId::Pci(id) | HwId::Codec(id)) => Some(id.vendor),
        Some(HwId::Usb(_)) | None => None,
    };
    let accepted = driver_takes(device, data);
    look(match device.role {
        AudioRole::Usb => native(),
        AudioRole::DisplayAudio if matches!(vendor, Some(INTEL | AMD)) => native(),
        // Microphones on Smart Sound or AMD ACP. macOS has nothing for either.
        AudioRole::DspMicrophones => Some(Cells::none()),
        // Known to AppleALC, but not in this version of the chip.
        AudioRole::AnalogueCodec | AudioRole::Unknown if accepted == Some(Tri::No) => Some(Cells::none()),
        // Apple removed the driver that AppleALC builds on in Tahoe.
        AudioRole::AnalogueCodec | AudioRole::Unknown if accepted.is_some() => {
            let sure = if accepted == Some(Tri::Yes) { ReferenceOnly } else { Uncertain };
            Some(Cells::new("02.6.2", sure, &[(17..=24, KS), (25..=25, KX)]))
        }
        _ => match device.id {
            Some(HwId::Pci(id)) if data.pci_in(PciGroup::IntelSst, id) => Some(Cells::none()),
            _ => None,
        },
    })
}

pub(crate) fn bluetooth(device: &BluetoothDevice, data: &HardwareData) -> Look {
    let Some(HwId::Usb(id)) = device.id else { return look(None) };
    let working = [UsbGroup::BluetoothIntel, UsbGroup::BluetoothBroadcom, UsbGroup::BluetoothOther];
    look(if working.iter().any(|group| data.usb_in(*group, id)) {
        Some(Cells::new("02.6.3", Evidence::ReferenceOnly, &[(ALL, KC)]))
    } else if data.usb_in(UsbGroup::BluetoothRealtek, id) {
        // The driver is from December 2026, and few chips were tried with it (04, BT-5).
        Some(Cells::new("02.6.3", Evidence::ReferenceOnly, &[(ALL, KX)]))
    } else {
        // Its loader ends with Big Sur, because Monterey no longer has the driver of Apple that it feeds.
        data.usb_in(UsbGroup::BluetoothAtheros, id).then(|| Cells::new("02.6.3", Evidence::ReferenceOnly, &[(17..=20, KC)]))
    })
}

pub(crate) fn peripheral(device: &PeripheralDevice, data: &HardwareData) -> Look {
    let realtek = match device.id {
        Some(HwId::Pci(id)) => data.pci_in(PciGroup::CardReaderRealtek, id),
        Some(HwId::Usb(id)) => data.usb_in(UsbGroup::CardReaderRealtek, id),
        Some(HwId::Codec(_)) | None => false,
    };
    look(match device.kind {
        // The driver calls itself a beta and starts at Mojave (04, section 3.9).
        PeripheralKind::CardReader if realtek => {
            Some(Cells::new("02.6.3", Evidence::ReferenceOnly, &[(18..=25, KX)]))
        }
        // One reader has a driver that a person can add (04, section 3.10).
        PeripheralKind::FingerprintReader if matches!(device.id, Some(HwId::Usb(id)) if data.usb_in(UsbGroup::Fingerprint, id)) => {
            Some(Cells::new("02.6.3", Evidence::ReferenceOnly, &[(22..=25, KX)]))
        }
        // A primary source says that macOS cannot use any of the others.
        PeripheralKind::FingerprintReader => Some(Cells::none()),
        _ => None,
    })
}
