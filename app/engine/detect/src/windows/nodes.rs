//! PCI functions and USB devices, and their places.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_data::{HardwareData, PciGroup};
use hackbook_types::{
    AcpiLocation, ChildKind, DeviceKey, Fact, PciAddress, PciClass, PciDevicePath, PciFunction, PciId, SubsystemId, Tri, UnknownReason, UsbId,
};

use super::{upwards, Device};
use crate::linux::{is_thunderbolt, is_usb_host, maker_name, Node, UsbDevice};
use crate::clean;

/// The PCI functions in the order of their addresses.
pub(super) struct Pci {
    pub nodes: Vec<Node>,
    /// From the position of a device to that of its node.
    places: BTreeMap<usize, usize>,
}

/// Hexadecimal digits after `start` inside an id: `8086` in `PCI\VEN_8086&DEV_A348`.
pub(super) fn after(id: &str, start: &str, digits: usize) -> Option<u32> {
    let text = id.split_once(start)?.1.get(..digits)?;
    text.bytes().all(|b| b.is_ascii_hexdigit()).then(|| u32::from_str_radix(text, 16).ok()).flatten()
}

fn after16(id: &str, start: &str) -> Option<u16> {
    after(id, start, 4).and_then(|value| u16::try_from(value).ok())
}

/// The first id with these two numbers.
pub(super) fn pair(device: &Device, first: &str, second: &str) -> Option<(u16, u16)> {
    device.ids().find_map(|id| Some((after16(&id, first)?, after16(&id, second)?)))
}

/// `PCIROOT(0)#PCI(1C04)` to its steps with their names.
fn steps(path: &str) -> Option<Vec<(&str, &str)>> {
    path.split('#').map(|step| step.strip_suffix(')')?.split_once('(')).collect()
}

fn pci_step(step: &(&str, &str)) -> Option<(u8, u8)> {
    let value = u16::from_str_radix(step.1, 16).ok().filter(|_| step.0 == "PCI" && step.1.len() == 4)?;
    let [device, function] = value.to_be_bytes();
    (device < 32 && function < 8).then_some((device, function))
}

/// The number of the root and the way from there. `None` if something else is on the way,
/// such as Intel VMD.
fn pci_place(device: &Device) -> Option<(u32, Vec<(u8, u8)>)> {
    let all = device.location_paths.iter().filter_map(|path| steps(path));
    let path = all.into_iter().find(|path| path.first().is_some_and(|step| step.0 == "PCIROOT"))?;
    let (root, rest) = path.split_first()?;
    Some((u32::from_str_radix(root.1, 16).ok()?, rest.iter().map(pci_step).collect::<Option<_>>()?))
}

/// `ACPI(_SB_)#ACPI(PCI0)#ACPI(PEG0)#PCI(0000)`: the nearest ACPI name and the steps below it.
pub(super) fn acpi_place(device: &Device) -> Option<AcpiLocation> {
    let all = device.location_paths.iter().filter_map(|path| steps(path));
    let path = all.into_iter().find(|path| path.first().is_some_and(|step| step.0 == "ACPI"))?;
    let names: Vec<&str> = path.iter().take_while(|step| step.0 == "ACPI").map(|step| step.1).collect();
    let below = path.iter().skip(names.len()).map(pci_step).collect::<Option<_>>()?;
    Some(AcpiLocation { path: format!("\\{}", names.join(".")).parse().ok()?, below })
}

/// Windows puts the segment above the 8 bits of the bus.
fn address(device: &Device) -> Option<PciAddress> {
    let (bus, place) = (device.bus_number?, device.address?);
    let (slot, function) = (u8::try_from(place >> 16).ok()?, u8::try_from(place & 0xffff).ok()?);
    (slot < 32 && function < 8).then_some(PciAddress { segment: bus >> 8, bus: (bus & 0xff) as u8, device: slot, function })
}

/// Only "no" is certain. Windows calls a device removable whenever its socket could allow it,
/// also for built-in drives and Bluetooth chips.
fn removable(devices: &[Device], at: usize, data: &HardwareData) -> Tri {
    let ways = upwards(devices, at).filter(|(_, device)| device.is_on("PCI") || device.is_on("USB"));
    let fixed = ways.map(|(step, device)| {
        let name = device.display_name().unwrap_or_default();
        let socket = step != at && pci_id(device).is_some_and(|id| is_thunderbolt(id, &name, data));
        if device.removal_policy == Some(1) && !socket { Tri::No } else { Tri::Unknown }
    });
    fixed.reduce(Tri::or).unwrap_or(Tri::Unknown)
}

fn pci_id(device: &Device) -> Option<PciId> {
    let (vendor, id) = pair(device, "PCI\\VEN_", "&DEV_").filter(|_| device.is_on("PCI"))?;
    (vendor != 0 && vendor != 0xffff).then(|| PciId::new(vendor, id))
}

impl Pci {
    pub fn new(devices: &[Device], data: &HardwareData) -> Pci {
        let mut count: BTreeMap<PciAddress, usize> = BTreeMap::new();
        devices.iter().filter(|device| pci_id(device).is_some()).filter_map(address).for_each(|place| *count.entry(place).or_default() += 1);
        let roots: BTreeSet<u32> = devices.iter().filter_map(pci_place).map(|(root, _)| root).collect();
        let read = |(at, device): (usize, &Device)| {
            let id = pci_id(device)?;
            // Two devices with one address: then the address means something else than we think.
            let place = address(device).filter(|place| count.get(place) == Some(&1));
            let is_vmd = |id| data.pci_in(PciGroup::IntelVmd, id);
            let behind_vmd = upwards(devices, at).skip(1).filter_map(|(_, above)| pci_id(above)).any(is_vmd);
            Some((at, node(device, at, id, place, behind_vmd, &roots, removable(devices, at, data))))
        };
        let mut found: Vec<(usize, Node)> = devices.iter().enumerate().filter_map(read).collect();
        found.sort_by_key(|(_, node)| node.address);
        let places = found.iter().enumerate().map(|(node, (device, _))| (*device, node)).collect();
        Pci { nodes: found.into_iter().map(|(_, node)| node).collect(), places }
    }

    pub fn node_of(&self, device: usize) -> Option<&Node> {
        self.nodes.get(*self.places.get(&device)?)
    }

    pub fn device_of<'a>(&self, devices: &'a [Device], key: &DeviceKey) -> Option<&'a Device> {
        let node = self.nodes.iter().position(|node| &node.function.key == key)?;
        devices.get(*self.places.iter().find(|(_, place)| **place == node)?.0)
    }

    /// The nearest PCI function: the device itself or one above it.
    pub fn above(&self, devices: &[Device], at: usize) -> Option<&Node> {
        upwards(devices, at).find_map(|(at, _)| self.node_of(at))
    }
}

fn node(device: &Device, at: usize, id: PciId, place: Option<PciAddress>, behind_vmd: bool, roots: &BTreeSet<u32>, removable: Tri) -> Node {
    let number = u32::try_from(at).unwrap_or(u32::MAX);
    // Only for the order inside this scan. It never leaves it.
    let address = place.unwrap_or(PciAddress { segment: u32::MAX - number, bus: 0, device: 0, function: 0 });
    let way = pci_place(device).filter(|_| !behind_vmd);
    let root_uid = match &way {
        None => Fact::unknown(UnknownReason::NotExposed),
        // The number is that of the ACPI name in every guide, and 0 on all PCs with one root.
        Some((0, _)) => Fact::inferred(0, if roots.len() == 1 { "only one root bridge" } else { "windows.locationPath" }),
        // With several roots, nobody could check yet what Windows counts here.
        Some(_) => Fact::unknown(UnknownReason::Conflict),
    };
    let ends_here = |steps: &Vec<(u8, u8)>| place.is_some_and(|place| steps.last() == Some(&(place.device, place.function)));
    let steps = way.map(|(_, steps)| steps).filter(ends_here);
    let find = |start: &str, digits| device.ids().find_map(|id| after(&id, start, digits));
    // `SUBSYS_` has the device first, then the vendor.
    let subsystem = find("&SUBSYS_", 8).map(|value| SubsystemId::new(value as u16, (value >> 16) as u16));
    let function = PciFunction {
        name: name(device, id),
        subsystem: subsystem.filter(|id| id.vendor != 0),
        revision: find("&REV_", 2).and_then(|value| u8::try_from(value).ok()),
        class: find("&CC_", 6).map(PciClass),
        address: place,
        path: root_uid.value().zip(steps).and_then(|(root, steps)| PciDevicePath::new(*root, steps)),
        acpi: acpi_place(device),
        root_uid,
        removable,
        enabled_in_os: match device.problem {
            Some(0) => Tri::Yes,
            // Switched off by the user.
            Some(22) => Tri::No,
            _ => Tri::Unknown,
        },
        ..PciFunction::new(place.map_or(DeviceKey::numbered(ChildKind::Other, key_number(at)), DeviceKey::pci), id)
    };
    Node { dir: String::new(), address, function, behind_vmd, is_vmd: false, boot_display: Tri::Unknown }
}

/// Far away from the numbers of other devices without an address.
fn key_number(at: usize) -> u16 {
    u16::try_from(at).unwrap_or(u16::MAX).saturating_add(1000)
}

fn name(device: &Device, id: PciId) -> String {
    let maker = maker_name(id.vendor);
    let model = device.display_name().filter(|_| !device.has_basic_display());
    match (maker, model) {
        (maker, Some(model)) => clean::maker_and_model(maker.as_deref(), Some(&model)),
        (Some(maker), None) => format!("{maker} device ({id})"),
        (None, None) => format!("Unknown device ({id})"),
    }
}

// ---- USB ----------------------------------------------------------------

pub(super) struct Usb {
    pub list: Vec<UsbDevice>,
    /// The position of each one in the tree.
    pub at: Vec<usize>,
}

impl Usb {
    /// The device that `at` is a part of: itself or one above it.
    pub fn above(&self, devices: &[Device], at: usize) -> Option<&UsbDevice> {
        let place = upwards(devices, at).find_map(|(at, _)| self.at.iter().position(|own| *own == at))?;
        self.list.get(place)
    }
}

/// `USB\Class_e0&SubClass_01&Prot_01`: what the device can do.
fn interface(id: &str) -> Option<[u32; 3]> {
    let id = id.strip_prefix("USB\\")?;
    Some([after(id.strip_prefix("CLASS_").map(|_| id)?, "CLASS_", 2)?, after(id, "&SUBCLASS_", 2)?, after(id, "&PROT_", 2)?])
}

/// Like Linux, without the hubs. The first number of a key is that of the controller here,
/// from 1, because Windows does not count buses.
pub(super) fn usb_devices(devices: &[Device], pci: &Pci, data: &HardwareData) -> Usb {
    let hosts: Vec<&DeviceKey> = pci.nodes.iter().filter(|node| is_usb_host(node)).map(|node| &node.function.key).collect();
    let is_part = |device: &Device| device.ids().any(|id| id.contains("&MI_"));
    let (mut used, mut list, mut places) = (BTreeSet::new(), Vec::new(), Vec::new());
    for (at, device) in devices.iter().enumerate().filter(|(_, device)| device.is_on("USB") && !is_part(device)) {
        let Some((vendor, product)) = pair(device, "USB\\VID_", "&PID_") else {
            continue;
        };
        if device.ids().any(|id| id.starts_with("USB\\CLASS_09")) {
            continue;
        }
        let parts = devices.iter().filter(|part| part.parent == Some(at) && part.is_on("USB") && is_part(part));
        let mut interfaces: Vec<[u32; 3]> = parts.chain([device]).filter_map(|part| part.ids().find_map(|id| interface(&id))).collect();
        interfaces.sort_unstable();
        let id = UsbId::new(vendor, product);
        let host = pci.above(devices, at).and_then(|node| hosts.iter().position(|key| **key == node.function.key));
        let key = host.and_then(|host| Some(DeviceKey::usb(u16::try_from(host + 1).ok()?, &ports(device)?)));
        let key = key.filter(|key| !used.contains(key)).unwrap_or_else(|| DeviceKey::numbered(ChildKind::Other, key_number(at)));
        used.insert(key.clone());
        list.push(UsbDevice {
            dir: String::new(),
            key,
            id,
            name: device.product.as_deref().and_then(clean::name).unwrap_or_else(|| format!("USB device ({id})")),
            interfaces,
            removable: removable(devices, at, data),
        });
        places.push(at);
    }
    Usb { list, at: places }
}

/// `PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(4)#USB(2)` to the ports 4 and 2.
fn ports(device: &Device) -> Option<Vec<u8>> {
    let path = device.location_paths.iter().find_map(|path| path.split_once("#USBROOT("))?.1;
    let (_, path) = path.split_once('#')?;
    steps(path)?.into_iter().map(|(name, number)| number.parse().ok().filter(|_| name == "USB")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(paths: &[&str]) -> Device {
        Device { location_paths: paths.iter().map(|path| (*path).to_owned()).collect(), ..Device::default() }
    }

    #[test]
    fn places() {
        let place = |path: &str| pci_place(&at(&[path]));
        assert_eq!(place("PCIROOT(0)#PCI(1C04)#PCI(0000)"), Some((0, vec![(0x1c, 4), (0, 0)])));
        assert_eq!(place("PCIROOT(B2)#PCI(0000)"), Some((0xb2, vec![(0, 0)])));
        for other in ["PCIROOT(0)#PCI(0E00)#VMD(0)#PCI(1D00)", "PCIROOT(0)#PCI(1C0)", "PCIROOT(0)#PCI(FF00)", "PCIROOT(x)", "PCIROOT", "", "ACPI(_SB_)"] {
            assert_eq!(place(other), None, "{other}");
        }
        let acpi = |path: &str| acpi_place(&at(&["PCIROOT(0)#PCI(0100)", path])).map(|place| (place.path.as_str().to_owned(), place.below));
        assert_eq!(acpi("ACPI(_SB_)#ACPI(PCI0)#ACPI(LPC_)"), Some((r"\_SB.PCI0.LPC".into(), vec![])));
        assert_eq!(acpi("ACPI(_SB_)#ACPI(PCI0)#ACPI(PEG0)#PCI(0000)"), Some((r"\_SB.PCI0.PEG0".into(), vec![(0, 0)])));
        assert_eq!(acpi("ACPI(_SB_)#PCI(0000)#ACPI(PEG0)"), None);
        assert_eq!(ports(&at(&["PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(4)#USB(12)"])), Some(vec![4, 12]));
        assert_eq!(ports(&at(&["PCIROOT(0)#PCI(1400)#USBROOT(0)"])), None);
        assert_eq!(ports(&at(&["PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(4)#USBMI(0)"])), None);
    }

    #[test]
    fn addresses_with_segments() {
        let place = |bus, place| address(&Device { bus_number: Some(bus), address: Some(place), ..Device::default() }).map(|a| a.to_string());
        assert_eq!(place(0, 0x1f_0003).as_deref(), Some("0000:00:1f.3"));
        assert_eq!(place(0x1_02, 0).as_deref(), Some("0001:02:00.0"));
        assert_eq!(place(0, 0x20_0000), None);
        assert_eq!(place(0, 0xffff_ffff), None);
    }

    #[test]
    fn parts_of_usb_devices() {
        assert_eq!(interface(r"USB\CLASS_E0&SUBCLASS_01&PROT_01"), Some([0xe0, 1, 1]));
        assert_eq!(interface(r"USB\DEVCLASS_00&SUBCLASS_00&PROT_00"), None);
        assert_eq!(interface(r"USB\CLASS_03"), None);
        assert_eq!(after(r"PCI\VEN_80é", "VEN_", 4), None);
    }
}
