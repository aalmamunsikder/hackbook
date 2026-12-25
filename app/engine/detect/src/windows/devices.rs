//! Network, sound, Bluetooth, input devices, readers and the list of ACPI devices.

use std::collections::BTreeMap;

use hackbook_data::{HardwareData, TouchpadGroup};
use hackbook_types::{
    AcpiDevice, AudioDevice, AudioEndpoint, AudioRole, BluetoothDevice, Bus, ChildKind, DeviceKey, HwId, InputDevice, InputKind, NetKind,
    NetworkDevice, PciId, PeripheralDevice, PeripheralKind, SubsystemId, Tri, UsbId,
};

use super::nodes::{acpi_place, after, pair, Pci, Usb};
use super::{upwards, Device};
use crate::clean;
use crate::linux::{codec_role, is_hid, is_usb_wifi, other_radio, pci_net_kind, usb_sound, UsbDevice};

// The setup classes that Microsoft documents.
const KEYBOARD: &str = "4d36e96b-e325-11ce-bfc1-08002be10318";
const MOUSE: &str = "4d36e96f-e325-11ce-bfc1-08002be10318";
const NET: &str = "4d36e972-e325-11ce-bfc1-08002be10318";
const BLUETOOTH: &str = "e0cbf06c-cd8b-4647-bb8a-263b43f0f974";
const BIOMETRIC: &str = "53d29ef7-377c-4d14-864b-eb3a85769359";

/// `PNP0C0A` and its relatives, the device's own name first. Windows writes a name that the firmware gives as a number
/// as `*PNP0303`, and one that it gives as a text as `ACPI\PNP0C50`. The latter is how every I2C touchpad has it.
pub(super) fn acpi_ids(device: &Device) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for id in device.ids().filter_map(|id| id.strip_prefix('*').or_else(|| id.strip_prefix(r"ACPI\")).map(str::to_owned)) {
        if is_hid(&id) && !found.contains(&id) {
            found.push(id);
        }
    }
    found
}

/// A stick that is newer than our table still says what it is, in its own words or in those of its driver.
fn is_wifi_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["802.11", "wireless", "wlan", "wi-fi", "wifi"].iter().any(|word| name.contains(word))
}

fn says_wifi(card: &Device) -> bool {
    card.name.iter().chain(&card.product).any(|name| is_wifi_name(name))
}

/// Whether the plug of a cable is in is not read, because Windows only tells it together with
/// the network address.
pub(super) fn network(devices: &[Device], pci: &Pci, usb: &Usb, data: &HardwareData) -> Vec<NetworkDevice> {
    let mut found = Vec::new();
    for node in pci.nodes.iter().filter(|node| node.class() >> 8 == 0x02 || matches!(node.class(), 0x0d40 | 0x0d41)) {
        let id = node.function.id;
        found.push(NetworkDevice {
            name: node.function.name.clone(),
            subsystem: node.function.subsystem,
            removable: node.function.removable,
            ..NetworkDevice::new(node.function.key.clone(), pci_net_kind(id, node.class(), data), HwId::Pci(id))
        });
    }
    // A phone or a Bluetooth chip can bring a network of its own. Only the first one is on USB.
    let has_network = |key: &DeviceKey| {
        let cards = devices.iter().enumerate().filter(|(_, device)| device.is_on("USB") && device.has_class(NET));
        cards.filter_map(|(at, _)| usb.above(devices, at)).any(|device| &device.key == key)
    };
    for device in &usb.list {
        let wifi = is_usb_wifi(device.id, data);
        if wifi || has_network(&device.key) {
            let own = devices.iter().enumerate().filter(|(_, card)| card.is_on("USB") && card.has_class(NET));
            let own = own.filter(|(at, _)| usb.above(devices, *at).is_some_and(|above| above.key == device.key)).map(|(_, card)| card);
            // Everything else that makes a network interface on USB behaves like a cable.
            let kind = if wifi || own.into_iter().any(says_wifi) || is_wifi_name(&device.name) { NetKind::WiFi } else { NetKind::Ethernet };
            found.push(NetworkDevice {
                name: device.name.clone(),
                removable: device.removable,
                ..NetworkDevice::new(device.key.clone(), kind, HwId::Usb(device.id))
            });
        }
    }
    found
}

/// Sound chips are on the bus `HDAUDIO`, or on `INTELAUDIO` with Intel's newer driver.
/// Windows shows neither the whole revision nor what the jacks are for.
pub(super) fn audio(devices: &[Device], pci: &Pci, usb: &[UsbDevice], data: &HardwareData) -> Vec<AudioDevice> {
    let mut chips = Vec::new();
    for (at, device) in devices.iter().enumerate().filter(|(_, device)| device.is_on("HDAUDIO") || device.is_on("INTELAUDIO")) {
        // 01 is sound. A modem is 02.
        let is_sound = device.ids().any(|id| id.contains("\\FUNC_01&"));
        let Some((vendor, id)) = pair(device, "&VEN_", "&DEV_").filter(|_| is_sound) else {
            continue;
        };
        chips.push((pci.above(devices, at).map(|node| node.function.key.clone()), device.address, at, PciId::new(vendor, id)));
    }
    // In the order of the controllers, and there in the order of the chips.
    let place = |key: &Option<DeviceKey>| pci.nodes.iter().position(|node| Some(&node.function.key) == key.as_ref());
    chips.sort_by_key(|(controller, address, at, _)| (controller.is_none(), place(controller), *address, *at));
    let mut numbers: BTreeMap<Option<DeviceKey>, u16> = BTreeMap::new();
    let mut found = Vec::new();
    for (controller, _, at, id) in chips {
        let number = numbers.entry(controller.clone()).or_default();
        let device = devices.get(at);
        let role = codec_role(id);
        found.push(AudioDevice {
            key: match &controller {
                Some(parent) => DeviceKey::child(parent, ChildKind::Codec, *number),
                None => DeviceKey::numbered(ChildKind::Codec, *number),
            },
            name: chip_name(id, data).or_else(|| device.and_then(Device::display_name)).unwrap_or_else(|| "Sound chip".into()),
            bus: Bus::HdAudio,
            id: Some(HwId::Codec(id)),
            subsystem: device.and_then(|device| device.ids().find_map(|id| after(&id, "&SUBSYS_", 8))).filter(|id| *id != 0).map(SubsystemId::from_hda),
            revision: None,
            controller,
            role,
            endpoints: if role == AudioRole::DisplayAudio { vec![AudioEndpoint::Display] } else { Vec::new() },
        });
        *number = number.saturating_add(1);
    }
    found.extend(usb_sound(usb));
    found
}

/// Windows says "Realtek Audio" for every chip of this maker. The table of layouts knows them by name.
fn chip_name(id: PciId, data: &HardwareData) -> Option<String> {
    if id.vendor != 0x10EC {
        return None;
    }
    // `ALC256`, `ALC269VB` or `ALC S1220A`.
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    for layout in data.codecs.get(&id)? {
        for rest in layout.comment.split("ALC").skip(1) {
            let rest = rest.trim_start();
            let (kind, rest) = rest.strip_prefix('S').map_or(("", rest), |rest| ("S", rest));
            let number: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if (3..=4).contains(&number.len()) {
                *names.entry(format!("ALC{kind}{number}")).or_default() += 1;
            }
        }
    }
    // Some chips have a second name for one maker of PCs. The shorter one is Realtek's.
    let (name, _) = names.into_iter().max_by_key(|(name, count)| (*count, std::cmp::Reverse(name.len())))?;
    Some(format!("Realtek {name}"))
}

/// Tablets and some laptops connect the radio in another way than USB.
pub(super) fn other_radios(devices: &[Device], count: usize) -> Vec<BluetoothDevice> {
    let is_radio = |at: usize, device: &Device| {
        device.has_class(BLUETOOTH) && !upwards(devices, at).any(|(_, above)| above.is_on("USB") || above.is_bluetooth())
    };
    let radios = devices.iter().enumerate().filter(|(at, device)| is_radio(*at, device));
    radios.enumerate().map(|(number, _)| other_radio(count + number)).collect()
}

/// Fingerprint readers that are not in the table, but that Windows knows as such.
pub(super) fn add_fingerprint_readers(devices: &[Device], usb: &Usb, found: &mut Vec<PeripheralDevice>) {
    for (at, _) in devices.iter().enumerate().filter(|(_, device)| device.has_class(BIOMETRIC)) {
        let Some(device) = usb.above(devices, at).filter(|device| !found.iter().any(|known| known.key == device.key)) else {
            continue;
        };
        found.push(PeripheralDevice {
            key: device.key.clone(),
            name: device.name.clone(),
            kind: PeripheralKind::FingerprintReader,
            bus: Bus::Usb,
            id: Some(HwId::Usb(device.id)),
            subsystem: None,
            pci: None,
            acpi_hid: None,
        });
    }
}

// ---- input --------------------------------------------------------------

/// `HID_DEVICE_UP:000D_U:0005` says what one part of a device is.
fn hid_kind(device: &Device) -> Option<InputKind> {
    match device.ids().find_map(|id| Some((after(&id, "UP:", 4)?, after(&id, "_U:", 4)?)))? {
        (0x01, 0x06) => Some(InputKind::Keyboard),
        (0x01, 0x02) => Some(InputKind::Mouse),
        (0x0d, 0x05) => Some(InputKind::Touchpad),
        (0x0d, 0x04) => Some(InputKind::Touchscreen),
        _ => None,
    }
}

/// `SYN1234`, but not the general names of keyboards and mice.
fn own_name(ids: &[String]) -> Option<&String> {
    ids.iter().find(|id| !id.starts_with("PNP0F") && !id.starts_with("PNP03"))
}

pub(super) fn input(devices: &[Device], usb: &Usb, portable: Tri, data: &HardwareData) -> Vec<InputDevice> {
    let mut found: Vec<(usize, InputDevice, Option<DeviceKey>)> = Vec::new();
    for (at, device) in devices.iter().enumerate() {
        // A HID device can have many parts. What counts is the device that they belong to.
        let hid = if device.is_on("HID") { hid_kind(device) } else { None };
        let owner = upwards(devices, at).find(|(_, above)| !above.is_on("HID"));
        let Some((mut place, owner)) = owner else {
            continue;
        };
        let names = if owner.is_on("ACPI") { acpi_ids(owner) } else { Vec::new() };
        let mut usb_device = None;
        let ps2 = device.is_on("ACPI") && (device.has_class(KEYBOARD) || device.has_class(MOUSE));
        let (mut kind, transport) = match hid {
            Some(kind) if owner.is_on("USB") => {
                let Some(device) = usb.above(devices, place) else {
                    continue;
                };
                place = usb.at.iter().zip(&usb.list).find(|(_, own)| own.key == device.key).map_or(place, |(at, _)| *at);
                usb_device = Some(device);
                (kind, Bus::Usb)
            }
            Some(kind) if names.iter().any(|name| name == "PNP0C50" || name == "ACPI0C50") => (kind, Bus::I2c),
            Some(kind) if owner.is_bluetooth() => (kind, Bus::Other),
            None if ps2 => (if device.has_class(KEYBOARD) { InputKind::Keyboard } else { InputKind::Mouse }, Bus::Ps2),
            _ => continue,
        };
        let acpi_hid = own_name(&names).filter(|name| !name.ends_with("0C50")).cloned();
        let group = acpi_hid.as_ref().and_then(|hid| data.touchpads.get(hid));
        // Windows sees every PS/2 touchpad as a mouse. Those of laptops have a name of their own.
        if transport == Bus::Ps2 && kind == InputKind::Mouse && (group.is_some() || portable.is_yes() && acpi_hid.is_some()) {
            kind = InputKind::Touchpad;
        }
        let name = match (transport, usb_device) {
            (Bus::Other, _) => clean::BLUETOOTH_DEVICE.to_owned(),
            (_, Some(device)) => device.name.clone(),
            _ => owner.display_name().unwrap_or_default(),
        };
        // Two numbers in one id: `HID\VID_1234&PID_5678`.
        let id = usb_device.map(|device| device.id);
        let id = id.or_else(|| pair(device, "\\VID_", "&PID_").filter(|_| transport == Bus::I2c).map(|(vendor, product)| UsbId::new(vendor, product)));
        let input = InputDevice {
            key: DeviceKey::numbered(ChildKind::Input, 0),
            name,
            kind,
            transport,
            acpi_path: acpi_place(owner).filter(|_| matches!(transport, Bus::I2c | Bus::Ps2)).and_then(|place| place.exact().cloned()),
            id: id.map(HwId::Usb),
            internal: match transport {
                Bus::I2c => Tri::Yes,
                // Desktops have a round PS/2 connector outside. Laptops have the keyboard on it.
                Bus::Ps2 => portable,
                Bus::Usb => usb_device.map_or(Tri::Unknown, |device| match device.removable {
                    Tri::Yes => Tri::No,
                    Tri::No => Tri::Yes,
                    Tri::Unknown => Tri::Unknown,
                }),
                _ => Tri::No,
            },
            smbus_capable: match (kind, transport, group) {
                (InputKind::Touchpad, Bus::Ps2, Some(TouchpadGroup::ElanSmbus | TouchpadGroup::SynapticsRmi)) => Tri::Yes,
                (InputKind::Touchpad, Bus::Ps2, _) => Tri::Unknown,
                _ => Tri::No,
            },
            acpi_hid,
        };
        found.push((place, input, usb_device.map(|device| device.key.clone())));
    }
    // One touchpad shows up twice: as a touchpad and as a simple mouse for old programs.
    let touch = |kind| matches!(kind, InputKind::Touchpad | InputKind::Touchscreen);
    let touched: Vec<usize> = found.iter().filter(|(_, device, _)| touch(device.kind)).map(|(place, _, _)| *place).collect();
    found.retain(|(place, device, _)| device.kind != InputKind::Mouse || !touched.contains(place));
    for (_, device, _) in &mut found {
        // Nobody makes a mouse for I2C. This is a touchpad that speaks no newer language.
        if device.transport == Bus::I2c && device.kind == InputKind::Mouse {
            device.kind = InputKind::Touchpad;
        }
    }
    found.sort_by_key(|(place, device, _)| (device.kind, device.transport, *place));
    found.dedup_by(|b, a| (a.0, a.1.kind) == (b.0, b.1.kind));

    let mut loose = 0;
    let mut numbers: BTreeMap<DeviceKey, u16> = BTreeMap::new();
    let with_key = |(_, mut device, parent): (usize, InputDevice, Option<DeviceKey>)| {
        let number = parent.as_ref().map_or(&mut loose, |parent| numbers.entry(parent.clone()).or_default());
        device.key = match &parent {
            Some(parent) => DeviceKey::child(parent, ChildKind::Input, *number),
            None => DeviceKey::numbered(ChildKind::Input, *number),
        };
        *number = number.saturating_add(1);
        device
    };
    found.into_iter().map(with_key).collect()
}

// ---- ACPI ---------------------------------------------------------------

/// Windows shows the number of a device among equal ones only inside its instance id, which we
/// don't read, so `uid` stays empty.
pub(super) fn acpi(devices: &[Device]) -> Vec<AcpiDevice> {
    let read = |device: &Device| {
        let mut ids = acpi_ids(device).into_iter();
        let path = acpi_place(device).and_then(|place| place.exact().cloned());
        Some(AcpiDevice { hid: ids.next()?, cids: ids.take(16).collect(), uid: None, path })
    };
    let mut found: Vec<AcpiDevice> = devices.iter().filter(|device| device.is_on("ACPI")).filter_map(read).collect();
    found.sort_by(|a, b| (&a.hid, &a.path).cmp(&(&b.hid, &b.path)));
    found
}
