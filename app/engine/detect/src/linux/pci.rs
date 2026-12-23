//! PCI functions, their UEFI paths and ACPI names (spec 01, section 3.4).

use std::collections::BTreeMap;

use hackbook_data::HardwareData;
use hackbook_types::{
    AcpiLocation, AcpiPath, Bar, DeviceKey, Fact, PciAddress, PciClass, PciDevicePath, PciFunction, PciId, SubsystemId,
    Tri, UnknownReason,
};

use super::tree::{parse_hex, Tree};
use super::unplug::Unplug;

/// A PCI function with what the other parts of the scan need to know about it.
pub(crate) struct Node {
    /// Folder below the root, with all links followed.
    pub dir: String,
    pub address: PciAddress,
    pub function: PciFunction,
    /// It sits behind an Intel VMD controller, which gives it a second root bridge.
    pub behind_vmd: bool,
    /// It has such a root bridge below it, so it is a VMD controller.
    pub is_vmd: bool,
    /// Graphics devices only: the first picture after the start came from here.
    pub boot_display: Tri,
}

impl Node {
    pub fn class(&self) -> u16 {
        self.function.class.map_or(0, PciClass::base_and_sub)
    }

    pub fn interface(&self) -> u8 {
        self.function.class.map_or(0, PciClass::interface)
    }
}

/// `pci0000:00`, the folder of a root bridge.
fn root_bridge(name: &str) -> Option<(u32, u32)> {
    let (segment, bus) = name.strip_prefix("pci")?.split_once(':')?;
    let ok = (4..=8).contains(&segment.len()) && bus.len() == 2;
    ok.then(|| Some((parse_hex(segment)?, parse_hex(bus)?))).flatten()
}

/// The nearest PCI function on the way up from a folder with all links followed.
pub(crate) fn nearest_function(dir: &str) -> Option<PciAddress> {
    dir.split('/').rev().find_map(|part| part.parse().ok())
}

/// The numbers of the root bridges, by folder name. The UEFI path must contain the
/// `_UID` of the bridge, not its bus number.
fn root_numbers(tree: &Tree) -> BTreeMap<String, Fact<u32>> {
    let names: Vec<String> = tree.list("sys/devices").into_iter().filter(|name| root_bridge(name).is_some()).collect();
    let read = |name: &String| {
        let uid = tree.text(&format!("sys/devices/{name}/firmware_node/uid"))?;
        uid.parse().ok().or_else(|| uid.starts_with("0x").then(|| parse_hex(&uid)).flatten())
    };
    let found: Vec<Option<u32>> = names.iter().map(read).collect();
    let number = |uid: &Option<u32>| match uid {
        // Two bridges with the same number: one of them must be wrong.
        Some(uid) if found.iter().filter(|other| **other == Some(*uid)).count() > 1 => Fact::unknown(UnknownReason::Conflict),
        Some(uid) => Fact::measured(*uid, "sysfs.uid"),
        None if names.len() == 1 => Fact::inferred(0, "only one root bridge"),
        None => Fact::unknown(UnknownReason::NotExposed),
    };
    names.iter().cloned().zip(found.iter().map(number)).collect()
}

pub(crate) fn scan(tree: &Tree, data: &HardwareData) -> (Vec<Node>, Unplug) {
    let roots = root_numbers(tree);
    let mut nodes: Vec<Node> = tree
        .list("sys/bus/pci/devices")
        .iter()
        .filter_map(|name| read_function(tree, name.parse().ok()?, &format!("sys/bus/pci/devices/{name}"), &roots))
        .collect();
    nodes.sort_by_key(|node| node.address);
    let unplug = Unplug::find(tree, &nodes, data);
    for node in &mut nodes {
        node.function.removable = unplug.answer(tree, &node.dir);
    }
    (nodes, unplug)
}

fn read_function(tree: &Tree, address: PciAddress, link: &str, roots: &BTreeMap<String, Fact<u32>>) -> Option<Node> {
    let dir = tree.real(link)?;
    let id16 = |file: &str| tree.hex(&format!("{dir}/{file}")).and_then(|value| u16::try_from(value).ok());
    let id = PciId::new(id16("vendor")?, id16("device")?);
    // A device that no longer answers reads as all ones.
    if id.vendor == 0xffff || id.vendor == 0 {
        return None;
    }
    let parts: Vec<&str> = dir.split('/').collect();
    let bridges = parts.iter().filter(|part| root_bridge(part).is_some()).count();
    let behind_vmd = bridges > 1;
    let root = parts.iter().find(|part| root_bridge(part).is_some()).and_then(|name| roots.get(*name));
    let root_uid = match root {
        _ if behind_vmd => Fact::unknown(UnknownReason::NotExposed),
        Some(uid) => uid.clone(),
        None => Fact::unknown(UnknownReason::NotExposed),
    };
    let chain: Vec<PciAddress> = parts.iter().filter_map(|part| part.parse().ok()).collect();
    // The chain must end at the device itself. Otherwise the folder is not what we think it is.
    let steps: Vec<(u8, u8)> = chain.iter().map(|step| (step.device, step.function)).collect();
    let path = root_uid.value().filter(|_| chain.last() == Some(&address)).and_then(|uid| PciDevicePath::new(*uid, steps));

    let (name, bars) = (name(tree, address, id), read_bars(tree, &dir));
    let function = PciFunction {
        name,
        subsystem: id16("subsystem_vendor").zip(id16("subsystem_device")).filter(|(vendor, _)| *vendor != 0).map(|(v, d)| SubsystemId::new(v, d)),
        revision: tree.hex(&format!("{dir}/revision")).and_then(|value| u8::try_from(value).ok()),
        class: tree.hex(&format!("{dir}/class")).filter(|class| *class <= 0xff_ffff).map(PciClass),
        address: Some(address),
        path,
        acpi: acpi_location(tree, &parts),
        root_uid,
        // 0 only means that no driver uses it now.
        enabled_in_os: if tree.number(&format!("{dir}/enable")).is_some_and(|n| n > 0) { Tri::Yes } else { Tri::Unknown },
        bars,
        ..PciFunction::new(DeviceKey::pci(address), id)
    };
    let is_vmd = tree.list(&dir).iter().any(|name| root_bridge(name).is_some());
    let boot_display = super::switch(tree, &format!("{dir}/boot_vga"));
    Some(Node { dir, address, function, behind_vmd, is_vmd, boot_display })
}

/// The ACPI name of the device, or of its nearest parent with the steps down from there.
fn acpi_location(tree: &Tree, parts: &[&str]) -> Option<AcpiLocation> {
    let mut below = Vec::new();
    for end in (1..=parts.len()).rev() {
        let last = parts.get(end - 1)?;
        let dir = parts.get(..end)?.join("/");
        if let Some(path) = tree.text(&format!("{dir}/firmware_node/path")).and_then(|path| path.parse::<AcpiPath>().ok()) {
            below.reverse();
            return Some(AcpiLocation { path, below });
        }
        // Not past the root bridge: the made-up bridge of VMD has no place in the ACPI tree.
        let address: PciAddress = last.parse().ok()?;
        below.push((address.device, address.function));
    }
    None
}

/// The first six lines of `resource` are the memory windows of the device.
fn read_bars(tree: &Tree, dir: &str) -> Vec<Bar> {
    let text = tree.text(&format!("{dir}/resource")).unwrap_or_default();
    let read = |(index, line): (usize, &str)| {
        let mut numbers = line.split_whitespace().map(|text| u64::from_str_radix(text.trim_start_matches("0x"), 16).ok());
        let (start, end, flags) = (numbers.next()??, numbers.next()??, numbers.next()??);
        let is_memory = flags & 0x200 != 0;
        let bytes = end.checked_sub(start)?.checked_add(1)?;
        (is_memory && end > 0).then_some(Bar {
            index: u8::try_from(index).ok()?,
            bytes,
            above_4g: start >= 1 << 32,
            prefetchable: flags & 0x2000 != 0,
        })
    };
    text.lines().take(6).enumerate().filter_map(read).collect()
}

/// A name for people. The system keeps names in the database of udev; if it is missing,
/// maker and class have to do.
fn name(tree: &Tree, address: PciAddress, id: PciId) -> String {
    let [maker, model] = tree.udev(&format!("+pci:{address}"), ["ID_VENDOR_FROM_DATABASE", "ID_MODEL_FROM_DATABASE"]);
    let maker = maker_name(id.vendor).or_else(|| maker.map(|maker| crate::clean::maker(&maker)));
    match model {
        Some(model) => crate::clean::maker_and_model(maker.as_deref(), Some(&model)),
        None => maker.map_or_else(|| format!("Unknown device ({id})"), |maker| format!("{maker} device ({id})")),
    }
}

/// Makers of the parts that matter most, by their PCI number.
pub(crate) fn maker_name(vendor: u16) -> Option<String> {
    let name = match vendor {
        0x8086 => "Intel",
        0x1002 | 0x1022 => "AMD",
        0x10de => "NVIDIA",
        0x10ec => "Realtek",
        0x14e4 => "Broadcom",
        0x168c | 0x1969 => "Qualcomm Atheros",
        0x14c3 => "MediaTek",
        0x144d => "Samsung",
        0x15b7 => "SanDisk",
        0x1b21 => "ASMedia",
        0x1b4b => "Marvell",
        0x1d6a => "Aquantia",
        0x106b => "Apple",
        _ => return None,
    };
    Some(name.to_owned())
}
