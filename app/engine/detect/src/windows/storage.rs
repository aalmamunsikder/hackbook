//! Drives and the chips they are connected to.

use std::collections::BTreeMap;

use hackbook_data::HardwareData;
use hackbook_types::{ChildKind, DeviceKey, Drive, Fact, PciAddress, StorageController, StorageMode, Tri, UnknownReason};

use super::nodes::Pci;
use super::{upwards, Disk, Snapshot};
use crate::linux::{behind_vmd_or_raid, linux_in, mode, start_area_in, windows_in, Node, Part, EFI, JOINED};
use crate::{clean, facts};

/// `STORAGE_BUS_TYPE`. Microsoft added numbers at the end over the years, and never changed one.
mod bus {
    pub const FIREWIRE: u32 = 4;
    pub const USB: u32 = 7;
    pub const NETWORK: u32 = 9;
    pub const SD: u32 = 12;
    pub const MMC: u32 = 13;
    pub const VIRTUAL: u32 = 14;
    pub const FILE: u32 = 15;
    pub const SPACES: u32 = 16;
    pub const NVME: u32 = 17;
}

/// A drive with what we know of its place.
struct Found<'a> {
    disk: &'a Disk,
    node: Option<&'a Node>,
    on_usb: bool,
    /// On a chip for cards: what it is.
    chip: Option<StorageMode>,
    says_nvme: bool,
    /// All PCI functions between the drive and the main board.
    way: Vec<PciAddress>,
}

impl<'a> Found<'a> {
    /// `None` for everything that is not a real drive with something in it.
    fn new(disk: &'a Disk, snapshot: &Snapshot, pci: &'a Pci, data: &HardwareData) -> Option<Self> {
        let kind = disk.descriptor.bus;
        if disk.is_empty || disk.bytes == Some(0) || matches!(kind, Some(bus::NETWORK | bus::VIRTUAL | bus::FILE | bus::SPACES)) {
            return None;
        }
        let devices = &snapshot.devices;
        let above = || disk.device.into_iter().flat_map(|at| upwards(devices, at));
        // With VMD and some RAID chips, there are helper devices between the drive and the chip.
        let functions = || above().filter_map(|(at, _)| pci.node_of(at));
        let node = functions().find(|node| mode(node, || None, data).is_some()).or_else(|| functions().next());
        Some(Found {
            disk,
            node,
            on_usb: kind == Some(bus::USB) || above().any(|(_, device)| device.is_on("USB") || device.is_on("USBSTOR")),
            chip: match kind {
                Some(bus::SD) => Some(StorageMode::SdCard),
                Some(bus::MMC) => Some(StorageMode::Emmc),
                _ => None,
            },
            way: functions().map(|node| node.address).collect(),
            says_nvme: kind == Some(bus::NVME) || disk.device.and_then(|at| devices.get(at)).is_some_and(|device| device.ids().any(|id| id.contains("NVME"))),
        })
    }

    /// "No" needs an answer from the drive and from its place.
    fn is_external(&self) -> Tri {
        if self.on_usb || self.disk.descriptor.bus == Some(bus::FIREWIRE) || self.chip == Some(StorageMode::SdCard) {
            return Tri::Yes;
        }
        let place = match self.node {
            Some(node) if self.chip.is_some() || node.class() >> 8 == 0x01 => node.function.removable,
            _ => Tri::Unknown,
        };
        Tri::from(self.disk.descriptor.media_comes_out).or(place)
    }

    fn parts(&self) -> Option<Vec<Part>> {
        let part = |part: &super::Partition| Part {
            kind: Some(part.kind.clone()),
            is_active: part.is_active,
            sectors: Some(part.bytes / 512),
            ..Part::default()
        };
        Some(self.disk.partitions.as_ref()?.iter().map(part).collect())
    }
}

/// Windows adds how the drive is connected to its name: `Example SSD ATA Device`.
fn model(name: Option<&str>) -> String {
    let name = clean::text(name.unwrap_or_default());
    let endings = [" SCSI Disk Device", " ATA Device", " USB Device"];
    let short = endings.iter().find_map(|ending| name.strip_suffix(ending));
    short.map_or(name.clone(), clean::text)
}

/// Which drives belong to the running system.
struct Running<'a> {
    snapshot: &'a Snapshot,
    /// The drives of the system itself are all known. Otherwise nobody can say "no" about
    /// another drive: a joined volume can lie on drives that Windows does not list.
    system_known: bool,
    /// The same for everything that has a letter.
    all_known: bool,
}

impl<'a> Running<'a> {
    fn new(snapshot: &'a Snapshot, found: &[Found]) -> Self {
        let volumes = &snapshot.volumes;
        let known = |number: &u32| found.iter().any(|found| found.disk.number == Some(*number));
        let all = |list: &Option<Vec<u32>>| list.iter().flatten().all(known);
        let system_known = all(&volumes.windows) && all(&volumes.start);
        Running { snapshot, system_known, all_known: system_known && all(&volumes.mounted) }
    }

    fn holds(list: &Option<Vec<u32>>, disk: &Disk) -> Tri {
        match (list, disk.number) {
            (Some(list), Some(number)) => list.contains(&number).into(),
            _ => Tri::Unknown,
        }
    }

    fn uses(&self, disk: &Disk, parts: Option<&[Part]>) -> Tri {
        let volumes = &self.snapshot.volumes;
        // Only a partition of these kinds can have started the PC.
        let may_start = |part: &Part| part.is_active || part.kind.as_deref().is_none_or(|kind| kind == EFI || kind == "0xef");
        let start = match Self::holds(&volumes.start, disk) {
            Tri::Unknown if parts.is_some_and(|parts| !parts.is_empty() && !parts.iter().any(may_start)) => Tri::No,
            answer => answer,
        };
        certain(Self::holds(&volumes.windows, disk).or(start), self.system_known)
    }

    fn uses_for_anything(&self, disk: &Disk, running: Tri, parts: Option<&[Part]>) -> Tri {
        let joined = |part: &Part| part.kind.as_deref().is_some_and(|kind| kind == "0x42" || JOINED.contains(&kind));
        let clear = parts.is_some_and(|parts| !parts.iter().any(joined));
        running.or(certain(Self::holds(&self.snapshot.volumes.mounted, disk), self.all_known && clear))
    }
}

/// A "no" that is not certain is no answer.
fn certain(answer: Tri, sure: bool) -> Tri {
    if answer.is_no() && !sure { Tri::Unknown } else { answer }
}

pub(super) fn scan(snapshot: &Snapshot, pci: &Pci, data: &HardwareData) -> (Vec<StorageController>, Vec<Drive>) {
    let disks = || snapshot.disks.iter().flatten();
    let mut found: Vec<Found> = disks().filter_map(|disk| Found::new(disk, snapshot, pci, data)).collect();
    // In the order that Windows counts them. People know it from its drive tool.
    found.sort_by_key(|found| (found.disk.number.is_none(), found.disk.number));
    let running = Running::new(snapshot, &found);

    let mut controllers: BTreeMap<PciAddress, StorageController> = BTreeMap::new();
    for node in &pci.nodes {
        let own = || found.iter().filter(|found| found.node.is_some_and(|own| own.address == node.address) && !found.on_usb);
        let by_id = || facts::storage_mode_by_id(node.function.id, data).unwrap_or(StorageMode::Other);
        let Some(mode) = mode(node, || own().find_map(|found| found.chip), data).or_else(|| own().next().map(|_| by_id())) else {
            continue;
        };
        let mut controller = StorageController::new(node.function.key.clone(), mode);
        controller.name = node.function.name.clone();
        controller.id = Some(node.function.id);
        controller.hides_nvme = match mode {
            StorageMode::Vmd => Fact::inferred(true, "vmd"),
            StorageMode::Nvme | StorageMode::Ahci => Fact::inferred(false, "pci class"),
            StorageMode::RaidRst if own().any(|found| found.says_nvme) => Fact::measured(true, "windows.disk"),
            _ => Fact::unknown(UnknownReason::NotExposed),
        };
        controllers.insert(node.address, controller);
    }

    let mut loose: Vec<StorageController> = Vec::new();
    let mut drives: Vec<Drive> = Vec::new();
    let mut numbers: BTreeMap<DeviceKey, u16> = BTreeMap::new();
    for found in &found {
        let controller = match (found.node, found.chip) {
            (Some(node), _) => Some(node.function.key.clone()),
            // Some small PCs have an eMMC chip that is not on the PCI bus.
            (None, Some(mode)) => {
                let key = DeviceKey::numbered(ChildKind::Other, loose.len() as u16);
                loose.push(StorageController::new(key.clone(), mode));
                Some(key)
            }
            (None, None) => None,
        };
        let key = match &controller {
            Some(controller) => {
                let number = numbers.entry(controller.clone()).or_default();
                *number = number.saturating_add(1);
                DeviceKey::child(controller, ChildKind::Drive, *number - 1)
            }
            None => DeviceKey::numbered(ChildKind::Drive, drives.len() as u16),
        };
        let mode = found.node.and_then(|node| controllers.get(&node.address)).map(|controller| controller.mode);
        let parts = found.parts();
        let mut drive = Drive { controller, ..Drive::new(key, model(found.disk.name.as_deref())) };
        drive.bytes = found.disk.bytes;
        if let Some(node) = found.node.filter(|_| mode == Some(StorageMode::Nvme)) {
            drive.pci = Some(node.function.id);
            drive.subsystem = node.function.subsystem;
        }
        drive.external = found.is_external();
        // USB sticks often claim to spin.
        drive.rotational = if found.on_usb && found.disk.spins == Some(true) { Tri::Unknown } else { found.disk.spins.into() };
        drive.holds_running_os = running.uses(found.disk, parts.as_deref());
        drive.in_use = running.uses_for_anything(found.disk, drive.holds_running_os, parts.as_deref());
        // Windows is what runs here, so its own drive is certain.
        drive.holds_windows = match Running::holds(&snapshot.volumes.windows, found.disk) {
            Tri::Yes => Tri::Yes,
            _ => parts.as_deref().map_or(Tri::Unknown, windows_in),
        };
        drive.holds_linux = parts.as_deref().map_or(Tri::Unknown, linux_in);
        drive.has_start_area = parts.as_deref().map_or(Tri::Unknown, start_area_in);
        drive.behind_vmd_or_raid = behind_vmd_or_raid(mode, found.node, found.on_usb || found.chip.is_some());
        drives.push(drive);
    }

    // No drive below a controller: then "no", as long as we know all drives of the system.
    let seen = snapshot.disks.is_some() && running.system_known && snapshot.volumes.windows.is_some() && snapshot.volumes.start.is_some();
    let none = if seen { Tri::No } else { Tri::Unknown };
    for (address, controller) in &mut controllers {
        // A drive behind VMD counts for the VMD controller too.
        let is_below = |found: &Found| {
            found.node.is_some_and(|node| node.address == *address) || controller.mode == StorageMode::Vmd && found.way.contains(address)
        };
        let below = found.iter().zip(&drives).filter(|(found, _)| is_below(found));
        controller.holds_running_os = below.map(|(_, drive)| drive.holds_running_os).fold(none, Tri::or);
    }
    for controller in &mut loose {
        let own = drives.iter().find(|drive| drive.controller.as_ref() == Some(&controller.key));
        controller.holds_running_os = own.map_or(Tri::Unknown, |drive| drive.holds_running_os);
    }
    (controllers.into_values().chain(loose).collect(), drives)
}

#[cfg(test)]
mod tests {
    use super::model;

    #[test]
    fn names_of_drives() {
        assert_eq!(model(Some("SanDisk Ultra USB Device")), "SanDisk Ultra");
        assert_eq!(model(Some("EXAMPLE  SSD 500GB ATA Device")), "EXAMPLE SSD 500GB");
        assert_eq!(model(Some("NVMe EXAMPLE SCSI Disk Device")), "NVMe EXAMPLE");
        assert_eq!(model(Some("Example USB Device Pro")), "Example USB Device Pro");
        assert_eq!(model(None), "");
    }
}
