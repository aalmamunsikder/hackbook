//! Drives and the chips they are connected to (spec 01, section 3.9).

use std::collections::{BTreeMap, BTreeSet};

use hackbook_data::{HardwareData, PciGroup};
use hackbook_types::{
    ChildKind, DeviceKey, Drive, Fact, PciAddress, StorageController, StorageMode, Tri, UnknownReason,
};

use super::pci::{nearest_function, Node};
use super::tree::Tree;
use crate::{clean, facts};

pub(super) fn scan(tree: &Tree, nodes: &[Node], data: &HardwareData) -> (Vec<StorageController>, Vec<Drive>) {
    let disks: Vec<Disk> = tree.list("sys/block").into_iter().filter_map(|name| Disk::read(tree, name, nodes)).collect();
    let mounts = Mounts::read(tree);
    let running = Running::find(tree, &mounts, &disks);
    let used = Used::find(tree, &mounts, &running, &disks);
    let mut controllers: BTreeMap<PciAddress, StorageController> = BTreeMap::new();
    let mut loose: Vec<StorageController> = Vec::new();

    // Without a readable class, the id can still tell the mode.
    let by_id = |id| facts::storage_mode_by_id(id, data).unwrap_or(StorageMode::Other);
    for node in nodes {
        let has_disk = disks.iter().any(|disk| disk.function == Some(node.address) && !disk.on_usb);
        let chip = || disks.iter().find(|disk| disk.function == Some(node.address) && disk.is_mmc).map(Disk::mmc_mode);
        if let Some(mode) = mode(node, chip, data).or_else(|| has_disk.then(|| by_id(node.function.id))) {
            let mut controller = StorageController::new(node.function.key.clone(), mode);
            controller.name = node.function.name.clone();
            controller.id = Some(node.function.id);
            controller.hides_nvme = hides_nvme(tree, node, mode);
            controllers.insert(node.address, controller);
        }
    }

    let mut drives = Vec::new();
    let mut numbers: BTreeMap<DeviceKey, u16> = BTreeMap::new();
    for disk in &disks {
        let node = disk.function.and_then(|address| nodes.iter().find(|node| node.address == address));
        let controller = match node {
            Some(node) => Some(node.function.key.clone()),
            // Some small PCs have an eMMC chip that is not on the PCI bus.
            None if disk.is_mmc => {
                let key = DeviceKey::numbered(ChildKind::Other, loose.len() as u16);
                loose.push(StorageController::new(key.clone(), disk.mmc_mode()));
                Some(key)
            }
            None => None,
        };
        let key = match &controller {
            Some(controller) => {
                let number = numbers.entry(controller.clone()).or_default();
                *number = number.saturating_add(1);
                DeviceKey::child(controller, ChildKind::Drive, *number - 1)
            }
            None => DeviceKey::numbered(ChildKind::Drive, drives.len() as u16),
        };
        let mode = node.and_then(|node| controllers.get(&node.address)).map(|controller| controller.mode);
        let mut drive = Drive { controller, ..Drive::new(key, disk.model.clone()) };
        drive.bytes = disk.bytes;
        drive.firmware = disk.firmware.clone();
        if let Some(node) = node.filter(|_| mode == Some(StorageMode::Nvme)) {
            drive.pci = Some(node.function.id);
            drive.subsystem = node.function.subsystem;
        }
        drive.external = disk.is_external(node);
        drive.rotational = disk.rotational;
        let parts = partitions(tree, &disk.name);
        drive.holds_running_os = running.uses(&disk.name, &parts);
        drive.in_use = used.answer(tree, &disk.name, &parts);
        drive.holds_windows = holds_windows(tree, &disk.name, &parts);
        (drive.holds_linux, drive.has_start_area) = (linux_in(&parts), start_area_in(&parts));
        drive.behind_vmd_or_raid = behind_vmd_or_raid(mode, node, disk.on_usb || disk.is_mmc);
        drives.push(drive);
    }

    // A controller holds the running system if one of its drives does. A drive behind
    // VMD counts for the VMD controller too.
    for (address, controller) in &mut controllers {
        let above = nodes.iter().filter(|node| node.address == *address && node.is_vmd).map(|node| format!("{}/", node.dir)).next();
        let below = disks.iter().zip(&drives).filter(|(disk, _)| {
            disk.function == Some(*address) || above.as_ref().is_some_and(|dir| disk.dir.starts_with(dir))
        });
        // No drive below it: then "no", as long as we know all places the system runs from.
        let none = if running.complete { Tri::No } else { Tri::Unknown };
        controller.holds_running_os = below.map(|(_, drive)| drive.holds_running_os).fold(none, Tri::or);
    }
    for controller in &mut loose {
        let own = drives.iter().find(|drive| drive.controller.as_ref() == Some(&controller.key));
        controller.holds_running_os = own.map_or(Tri::Unknown, |drive| drive.holds_running_os);
    }
    (controllers.into_values().chain(loose).collect(), drives)
}

/// `loose` is a drive on USB or on a chip of its own, where no such controller can be.
pub(crate) fn behind_vmd_or_raid(mode: Option<StorageMode>, node: Option<&Node>, loose: bool) -> Tri {
    match mode {
        _ if node.is_some_and(|node| node.behind_vmd) => Tri::Yes,
        Some(StorageMode::RaidRst | StorageMode::Vmd) => Tri::Yes,
        // Class 0104 of another maker is a RAID card as well.
        Some(StorageMode::Other) if node.is_some_and(|node| node.class() == 0x0104) => Tri::Yes,
        Some(StorageMode::Other | StorageMode::Sas) => Tri::Unknown,
        Some(_) => Tri::No,
        None if loose => Tri::No,
        None => Tri::Unknown,
    }
}

/// How a storage chip works, by its PCI class. `None` if it is not one.
/// `chip` is what a card reader chip carries: a card, or a drive that is built in.
pub(crate) fn mode(node: &Node, chip: impl FnOnce() -> Option<StorageMode>, data: &HardwareData) -> Option<StorageMode> {
    // The id wins over the class, and the second root bridge below it is proof as well.
    if node.is_vmd || data.pci_in(PciGroup::IntelVmd, node.function.id) {
        return Some(StorageMode::Vmd);
    }
    Some(match (node.class(), node.interface()) {
        (0x0108, _) => StorageMode::Nvme,
        (0x0106, 1) => StorageMode::Ahci,
        (0x0106, _) => StorageMode::Other,
        (0x0104, _) if node.function.id.vendor == 0x8086 => StorageMode::RaidRst,
        (0x0104, _) => StorageMode::Other,
        (0x0101, _) => StorageMode::Ide,
        (0x0107, _) => StorageMode::Sas,
        // The class could not be read, but these ids only exist in RAID mode.
        (0, _) if data.pci_in(PciGroup::IntelRaid, node.function.id) => StorageMode::RaidRst,
        // Card readers are not storage controllers for us, only the chip with a built-in drive.
        (0x0805, _) => chip()?,
        _ => return None,
    })
}

fn hides_nvme(tree: &Tree, node: &Node, mode: StorageMode) -> Fact<bool> {
    // The kernel counts the NVMe drives that Intel RST hides behind the SATA controller.
    let file = format!("{}/remapped_nvme", node.dir);
    let hidden = tree.number(&file).map(|count| count > 0);
    match (mode, hidden) {
        (StorageMode::Vmd, _) => Fact::inferred(true, "vmd"),
        (_, Some(hidden)) => Fact::measured(hidden, "sysfs.remapped_nvme"),
        // It is there, so the kernel has something to say, but we could not read it.
        _ if tree.exists(&file) => Fact::unknown(UnknownReason::ReadFailed),
        (StorageMode::Nvme | StorageMode::Ahci, None) => Fact::inferred(false, "pci class"),
        _ => Fact::unknown(UnknownReason::NotExposed),
    }
}

struct Disk {
    name: String,
    /// Folder with all links followed.
    dir: String,
    function: Option<PciAddress>,
    model: String,
    bytes: Option<u64>,
    firmware: Option<String>,
    rotational: Tri,
    /// The kernel says that it can be pulled out.
    removable: Tri,
    on_usb: bool,
    is_mmc: bool,
    /// An SD card and not a built-in eMMC chip.
    is_card: Tri,
}

impl Disk {
    /// `None` for everything that is not a real drive with something in it.
    fn read(tree: &Tree, name: String, nodes: &[Node]) -> Option<Disk> {
        let no_drive = ["loop", "ram", "zram", "dm-", "md", "sr", "fd", "nbd", "zd", "bcache", "drbd", "rbd"];
        let part_of_mmc = name.starts_with("mmcblk") && (name.contains("boot") || name.contains("rpmb"));
        if part_of_mmc || no_drive.iter().any(|start| name.starts_with(start)) {
            return None;
        }
        let mut dir = tree.real(&format!("sys/block/{name}"))?;
        // Drives with two paths have one entry each, and one for both. The single ones are hidden.
        if tree.text(&format!("{dir}/hidden")).as_deref() == Some("1") {
            return None;
        }
        if dir.starts_with("sys/devices/virtual/") {
            if !dir.contains("/nvme-subsystem/") {
                return None;
            }
            // `nvme-subsys0/nvme0` is a link to the real controller.
            let (subsystem, _) = dir.rsplit_once('/')?;
            let is_controller = |entry: &String| entry.strip_prefix("nvme").is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
            let controller = tree.list(subsystem).into_iter().find(is_controller)?;
            dir = tree.real(&format!("{subsystem}/{controller}"))?;
        }
        let file = |file: &str| tree.text(&format!("sys/block/{name}/{file}"));
        let sectors: Option<u64> = file("size").and_then(|text| text.parse().ok());
        // An empty card reader is there, but has no size.
        if sectors == Some(0) {
            return None;
        }
        let function = nearest_function(&dir).filter(|address| nodes.iter().any(|node| node.address == *address));
        let is_mmc = name.starts_with("mmcblk");
        let on_usb = dir.split('/').any(|part| part.strip_prefix("usb").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));

        // sysfs cuts long names after 16 characters. udev has the full text, with `\x20` for a space.
        let record = file("dev").filter(|dev| dev.bytes().all(|b| b.is_ascii_digit() || b == b':')).map(|dev| format!("b{dev}"));
        let [encoded, revision] = record.map_or([None, None], |record| tree.udev(&record, ["ID_MODEL_ENC", "ID_REVISION"]));
        let short = file("device/model").or_else(|| file("device/name"));
        let vendor = file("device/vendor").filter(|vendor| on_usb && vendor != "ATA");
        let model = encoded.map(|text| unescape(&text)).filter(|text| !text.trim().is_empty()).or(short).unwrap_or_default();
        let model = clean::text(&model);
        // USB sticks call themselves "Ultra". The maker makes the name useful.
        let model = match vendor.map(|vendor| clean::text(&vendor)) {
            Some(vendor) if !vendor.is_empty() && !model.to_lowercase().starts_with(&vendor.to_lowercase()) => format!("{vendor} {model}"),
            _ => model,
        };
        let firmware = file("device/firmware_rev").or(revision).or_else(|| file("device/rev")).or_else(|| file("device/fwrev"));
        let spins = super::switch(tree, &format!("sys/block/{name}/queue/rotational"));
        Some(Disk {
            function,
            model,
            bytes: sectors.and_then(|sectors| sectors.checked_mul(512)),
            firmware: firmware.map(|text| clean::text(&text)).filter(|text| !text.is_empty()),
            // USB sticks often claim to spin.
            rotational: if on_usb && spins.is_yes() { Tri::Unknown } else { spins },
            removable: super::switch(tree, &format!("sys/block/{name}/removable")),
            on_usb,
            is_mmc,
            is_card: match file("device/type").as_deref() {
                _ if !is_mmc => Tri::No,
                Some("SD" | "SDcombo") => Tri::Yes,
                Some("MMC") => Tri::No,
                // Only built-in chips have separate start areas.
                _ if tree.exists(&format!("sys/block/{name}boot0")) => Tri::No,
                _ => Tri::Unknown,
            },
            name,
            dir,
        })
    }

    /// macOS can use neither of the two. If the type is missing, the mode is that of the
    /// chip, and `external` says that we don't know.
    fn mmc_mode(&self) -> StorageMode {
        if self.is_card.is_yes() { StorageMode::SdCard } else { StorageMode::Emmc }
    }

    /// "No" needs an answer from every part: the drive, its kind and its place.
    fn is_external(&self, node: Option<&Node>) -> Tri {
        if self.on_usb {
            return Tri::Yes;
        }
        let place = match node {
            // FireWire. The controller is built in, but its drives are not.
            Some(node) if node.class() == 0x0c00 => Tri::Yes,
            Some(node) if self.is_mmc || node.class() >> 8 == 0x01 => node.function.removable,
            // A chip on the main board that is not on the PCI bus.
            None if self.is_mmc && nearest_function(&self.dir).is_none() => Tri::No,
            _ => Tri::Unknown,
        };
        self.is_card.or(self.removable).or(place)
    }
}

/// udev writes special characters as `\x20`.
fn unescape(text: &str) -> String {
    let mut parts = text.split("\\x");
    let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        match (part.get(..2).and_then(|code| u8::from_str_radix(code, 16).ok()), part.get(2..)) {
            (Some(code), Some(rest)) => {
                bytes.push(code);
                bytes.extend_from_slice(rest.as_bytes());
            }
            _ => bytes.extend_from_slice(part.as_bytes()),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The drives that hold a part of the running system.
#[derive(Default)]
struct Running {
    names: BTreeSet<String>,
    /// All of them were found. Otherwise nobody can say "no" about another drive.
    complete: bool,
    /// The place that the firmware starts from was not among them.
    start_unseen: bool,
}

/// A line of `mountinfo`.
struct Mount<'a> {
    number: &'a str,
    place: &'a str,
    kind: &'a str,
    source: &'a str,
    options: &'a str,
}

impl<'a> Mount<'a> {
    fn read(line: &'a str) -> Option<Self> {
        let (left, right) = line.split_once(" - ")?;
        let (mut left, mut right) = (left.split(' ').skip(2), right.split(' '));
        Some(Mount { number: left.next()?, place: left.nth(1)?, kind: right.next()?, source: right.next()?, options: right.next().unwrap_or_default() })
    }
}

/// All file systems that this program can see.
#[derive(Default)]
struct Mounts {
    text: Option<String>,
}

impl Mounts {
    fn read(tree: &Tree) -> Mounts {
        Mounts { text: tree.long_text("proc/self/mountinfo") }
    }

    /// `None` in the place of a line that nobody can read.
    fn all(&self) -> Vec<Option<Mount<'_>>> {
        self.text.iter().flat_map(|text| text.lines()).map(Mount::read).collect()
    }
}

/// The mount that a file lies in: the deepest place above it, and there the last one.
fn mount_of<'m, 'a>(mounts: &'m [Mount<'a>], file: &str) -> Option<&'m Mount<'a>> {
    let holds = |mount: &&Mount| below(file, mount.place);
    mounts.iter().filter(holds).max_by_key(|mount| mount.place.trim_end_matches('/').len())
}

/// Whether `path` is `place` or something in it.
fn below(path: &str, place: &str) -> bool {
    path.strip_prefix(place.trim_end_matches('/')).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// File systems that are made up by the kernel, lie in memory or come over the network.
/// The parts of an overlay and of the other stacked ones are mounted themselves.
const NOT_ON_A_DRIVE: [&str; 47] = [
    "9p", "afs", "aufs", "autofs", "binder", "binfmt_misc", "bpf", "ceph", "cgroup", "cgroup2", "cifs", "configfs", "cpuset", "debugfs",
    "devpts", "devtmpfs", "ecryptfs", "efivarfs", "erofs", "fusectl", "hugetlbfs", "mqueue", "nfs", "nfs4", "nfsd", "nsfs", "nullfs", "overlay", "prl_fs",
    "proc", "pstore", "ramfs", "resctrl", "rootfs", "rpc_pipefs", "securityfs", "selinuxfs", "smackfs", "smb3", "squashfs", "sysfs",
    "tmpfs", "tracefs", "usbfs", "vboxsf", "virtiofs", "xenfs",
];

/// Like [`add_disks`], for any mount and not only the main parts of the system. Most of
/// them are on no drive, and an image file is on the drive of the mount that it lies in.
fn add_any(tree: &Tree, mounts: &[Mount], mount: &Mount, depth: u8, names: &mut BTreeSet<String>) -> Option<()> {
    if depth > 8 {
        return None;
    }
    if mount.number.starts_with("0:") {
        // A FUSE program says what it reads. Everything but a device is a network place or a folder.
        let is_fuse = mount.kind == "fuse" || mount.kind.starts_with("fuse.");
        let reads_device = mount.source.starts_with("/dev/") && mount.source != "/dev/fuse";
        if NOT_ON_A_DRIVE.contains(&mount.kind) || is_fuse && !reads_device {
            return Some(());
        }
        return add_disks(tree, mount, names);
    }
    if !mount.number.starts_with("7:") {
        return add_disks(tree, mount, names);
    }
    let file = tree.text(&format!("sys/dev/block/{}/loop/backing_file", mount.number))?;
    add_file(tree, mounts, &file, depth, names)
}

/// The drives below an image file, a swap file, or a device that is used as one.
fn add_file(tree: &Tree, mounts: &[Mount], file: &str, depth: u8, names: &mut BTreeSet<String>) -> Option<()> {
    // The kernel adds a word to the name of a deleted file. Its mount is still the same.
    let file = file.trim_end_matches(" (deleted)");
    if file.starts_with("/dev/") {
        return collect_disks(tree, &block_folder(tree, file)?, 0, names);
    }
    add_any(tree, mounts, mount_of(mounts, file)?, depth + 1, names)
}

/// The drives that the running system uses for anything.
struct Used {
    names: BTreeSet<String>,
    /// Everything that can use a drive was found and understood.
    complete: bool,
}

impl Used {
    fn find(tree: &Tree, all: &Mounts, running: &Running, disks: &[Disk]) -> Used {
        let mounts: Vec<Mount> = all.all().into_iter().flatten().collect();
        let mut used = Used { names: running.names.clone(), complete: running.complete };
        let mut also = |found: Option<()>| used.complete &= found.is_some();
        for mount in &mounts {
            also(add_any(tree, &mounts, mount, 0, &mut used.names));
        }

        // A swap file is in one of the mounts above. zram is memory, and can write to a drive.
        let swaps = tree.long_text("proc/swaps");
        also(swaps.as_ref().map(|_| ()));
        for line in swaps.iter().flat_map(|text| text.lines().skip(1)) {
            let mut words = line.split_whitespace();
            let (Some(place), Some(kind)) = (words.next(), words.next()) else {
                also(None);
                continue;
            };
            let Some(device) = place.strip_prefix("/dev/").filter(|_| kind == "partition") else {
                also((kind == "file").then_some(()));
                continue;
            };
            let place = if device.starts_with("zram") {
                tree.text(&format!("sys/class/block/{device}/backing_dev")).filter(|place| place != "none")
            } else {
                Some(place.to_owned())
            };
            also(place.map_or(Some(()), |place| add_file(tree, &mounts, &place, 0, &mut used.names)));
        }

        // The kernel lists what is mounted, also for programs in a sandbox that cannot see it.
        // An id of Btrfs is only a step on the way here and is not kept.
        let mut members: Vec<String> = Vec::new();
        for kind in ["ext4", "xfs", "f2fs"] {
            members.extend(tree.list(&format!("sys/fs/{kind}")).into_iter().map(|name| format!("sys/class/block/{name}")));
        }
        for id in tree.list("sys/fs/btrfs") {
            let list = format!("sys/fs/btrfs/{id}/devices");
            members.extend(tree.list(&list).into_iter().map(|name| format!("{list}/{name}")));
        }
        for member in members {
            // Other entries are settings of the file system and no devices.
            if let Some(dir) = tree.real(&member) {
                also(collect_disks(tree, &dir, 0, &mut used.names).or_else(|| dir.contains("/block/loop").then_some(())));
            }
        }

        // Empty readers and discs are no drives here. Any other strange name is a drive that we missed.
        let known = |name: &String| disks.iter().any(|disk| &disk.name == name) || ["sr", "fd"].iter().any(|start| name.starts_with(start));
        used.complete &= used.names.iter().all(known);
        used
    }

    fn answer(&self, tree: &Tree, disk: &str, parts: &[Part]) -> Tri {
        if self.names.contains(disk) {
            return Tri::Yes;
        }
        // Decrypted and joined volumes, also those that are open but not mounted.
        let dir = format!("sys/block/{disk}");
        let places = std::iter::once(dir.clone()).chain(parts.iter().map(|part| format!("{dir}/{}", part.name)));
        let mut readable = true;
        for place in places.map(|place| format!("{place}/holders")) {
            if !tree.list(&place).is_empty() {
                return Tri::Yes;
            }
            readable &= tree.exists(&place);
        }
        // The kernel does not tell which drives an open ZFS pool uses.
        let fits_zfs = |part: &Part| part.content.as_deref().is_none_or(|content| content == "zfs_member");
        let maybe_zfs = tree.exists("proc/spl/kstat/zfs") && (parts.is_empty() || parts.iter().any(fits_zfs));
        if self.complete && readable && !maybe_zfs { Tri::No } else { Tri::Unknown }
    }
}

impl Running {
    fn find(tree: &Tree, all: &Mounts, disks: &[Disk]) -> Running {
        // A live system or a sandboxed app has a made-up root folder. The other places show the real one.
        const ROOTS: [&str; 8] = ["/", "/sysroot", "/run/host", "/var/lib/snapd/hostfs", "/cdrom", "/run/live/medium", "/run/archiso/bootmnt",
            "/run/initramfs/live"];
        // These can be on other drives than the rest of the system.
        const START: [&str; 4] = ["/boot", "/boot/efi", "/boot/firmware", "/efi"];
        const PARTS: [&str; 6] = ["/usr", "/var", "/etc", "/opt", "/nix", "/nix/store"];
        // Everything mounted below these belongs to the system, except the places where some
        // systems keep the files of people. Those only make a drive "in use".
        // `/gnu` is Guix, `/sysroot` and `/ostree` are Silverblue and its relatives.
        const BELOW: [&str; 13] =
            ["/boot", "/usr", "/var", "/etc", "/opt", "/nix", "/gnu", "/sysroot", "/ostree", "/lib", "/lib64", "/bin", "/sbin"];
        const PEOPLE: [&str; 3] = ["/var/home", "/var/mnt", "/var/media"];

        if all.text.is_none() {
            return Running::default();
        }
        let lines = all.all();
        let readable = lines.iter().all(Option::is_some);
        let mounts: Vec<Mount> = lines.into_iter().flatten().collect();
        // The last mount on a place covers the earlier ones.
        let mount = |place: &str| mounts.iter().rev().find(|mount| mount.place == place);
        let mut running = Running { complete: readable, ..Running::default() };

        let root = ROOTS.iter().find_map(|place| {
            let mut names = BTreeSet::new();
            let complete = add_disks(tree, mount(place)?, &mut names).is_some();
            (!names.is_empty()).then_some((*place, names, complete))
        });
        let mut inside = "";
        if let Some((place, names, complete)) = root {
            running.names = names;
            // This sandbox shows the root folder of the system, but not what is mounted in it.
            running.complete &= complete && place != "/run/host";
            if place == "/var/lib/snapd/hostfs" {
                inside = place;
            }
        } else {
            running.complete = false;
        }
        let mut start_seen = false;
        for place in START.into_iter().chain(PARTS) {
            // A folder in memory is on no drive. Everything else must lead to one, also a
            // place that is only opened when somebody looks into it.
            let Some(mount) = mount(&format!("{inside}{place}")).filter(|mount| !matches!(mount.kind, "tmpfs" | "ramfs")) else {
                continue;
            };
            let complete = add_disks(tree, mount, &mut running.names).is_some();
            running.complete &= complete;
            start_seen |= complete && mount.kind == "vfat" && START.contains(&place);
        }
        let last: BTreeMap<&str, usize> = mounts.iter().enumerate().map(|(at, mount)| (mount.place, at)).collect();
        for (at, mount) in mounts.iter().enumerate() {
            let Some(place) = mount.place.strip_prefix(inside).filter(|place| place.starts_with('/')) else {
                continue;
            };
            let main = START.contains(&place) || PARTS.contains(&place);
            let ours = BELOW.iter().any(|part| below(place, part)) && !PEOPLE.iter().any(|part| below(place, part));
            if main || !ours || last.get(mount.place) != Some(&at) {
                continue;
            }
            // Opened when somebody looks into it, so there is something that we cannot see.
            running.complete &= mount.kind != "autofs" && add_any(tree, &mounts, mount, 0, &mut running.names).is_some();
        }
        running.start_unseen = tree.exists("sys/firmware/efi") && !start_seen;
        // A name that is not in our list: then something about the way there was wrong.
        running.complete &= running.names.iter().all(|name| disks.iter().any(|disk| &disk.name == name));
        running
    }

    fn uses(&self, disk: &str, parts: &[Part]) -> Tri {
        if self.names.contains(disk) {
            return Tri::Yes;
        }
        // Some systems don't mount the partition they start from. It could be this one.
        let may_start = self.start_unseen && parts.iter().any(|part| part.kind.as_deref().is_none_or(|kind| kind == EFI || kind == "0xef"));
        if self.complete && !may_start { Tri::No } else { Tri::Unknown }
    }
}

/// Adds the drives below a mounted place. `None` if one of them may be missing, for
/// example with ZFS or on a network drive. What was found until then stays in `names`.
fn add_disks(tree: &Tree, mount: &Mount, names: &mut BTreeSet<String>) -> Option<()> {
    let start = tree.real(&format!("sys/dev/block/{}", mount.number)).or_else(|| block_folder(tree, mount.source))?;
    if !mount.number.starts_with("0:") {
        // XFS and ext4 can keep their log on another drive.
        let elsewhere = mount.options.split(',').any(|option| ["logdev=", "rtdev=", "journal_dev=", "journal_path="].iter().any(|start| option.starts_with(start)));
        return collect_disks(tree, &start, 0, names).filter(|()| !elsewhere);
    }
    // A made-up number: the file system can lie on several drives, and the source names
    // only one of them. Btrfs has a list. Its folder is named after an id, which we do not keep.
    let (_, member) = start.rsplit_once('/')?;
    let lists = tree.list("sys/fs/btrfs").into_iter().map(|id| format!("sys/fs/btrfs/{id}/devices"));
    let Some(list) = lists.into_iter().find(|list| mount.kind == "btrfs" && tree.exists(&format!("{list}/{member}"))) else {
        collect_disks(tree, &start, 0, names);
        return None;
    };
    let mut complete = Some(());
    for device in tree.list(&list) {
        let found = tree.real(&format!("{list}/{device}")).and_then(|dir| collect_disks(tree, &dir, 0, names));
        complete = complete.and(found);
    }
    complete
}

/// The folder for `/dev/sda2` or `/dev/mapper/name`. Btrfs shows only the name.
fn block_folder(tree: &Tree, source: &str) -> Option<String> {
    let name = source.strip_prefix("/dev/")?;
    match name.strip_prefix("mapper/") {
        Some(mapped) => {
            let is_it = |entry: &String| tree.text(&format!("sys/class/block/{entry}/dm/name")).as_deref() == Some(mapped);
            tree.real(&format!("sys/class/block/{}", tree.list("sys/class/block").into_iter().find(is_it)?))
        }
        None if name.contains('/') => None,
        None => tree.real(&format!("sys/class/block/{name}")),
    }
}

/// Walks from a partition, a decrypted or a joined volume down to real drives. `None`
/// if a part of the way is not clear.
fn collect_disks(tree: &Tree, dir: &str, depth: u8, names: &mut BTreeSet<String>) -> Option<()> {
    if depth > 8 {
        return None;
    }
    let (parent, name) = dir.rsplit_once('/')?;
    if tree.exists(&format!("{dir}/partition")) {
        return collect_disks(tree, parent, depth + 1, names);
    }
    let below = tree.list(&format!("{dir}/slaves"));
    if below.is_empty() {
        // A file or a network place that acts as a drive, or a joined volume whose parts
        // we cannot see. Only an NVMe drive with two ways to it is real and still in there.
        if dir.starts_with("sys/devices/virtual/") && !dir.contains("/nvme-subsystem/") {
            return None;
        }
        names.insert(name.to_owned());
        return Some(());
    }
    let mut complete = Some(());
    for link in below {
        // One that is not clear must not hide the others.
        let found = tree.real(&format!("{dir}/slaves/{link}")).and_then(|dir| collect_disks(tree, &dir, depth + 1, names));
        complete = complete.and(found);
    }
    complete
}

/// Drives that Windows joins into one: two types for dynamic disks and one for Storage Spaces.
pub(crate) const JOINED: [&str; 3] =
    ["5808c8aa-7e8f-42e0-85d2-e1e90434cfb3", "af9b60a0-1431-4f62-bc68-3311714a69ad", "e75caf8f-f680-4cee-afa3-b001e56efc2d"];
pub(crate) const EFI: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";

/// What the system tells about a partition.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Part {
    /// Linux only.
    pub name: String,
    /// `c12a7328-...`, or `0x7` on a drive with the old kind of table.
    pub kind: Option<String>,
    /// The file system. Linux only.
    pub content: Option<String>,
    pub is_active: bool,
    /// Of 512 bytes.
    pub sectors: Option<u64>,
}

fn partitions(tree: &Tree, disk: &str) -> Vec<Part> {
    let dir = format!("sys/block/{disk}");
    let read = |name: String| {
        let dir = format!("{dir}/{name}");
        if !tree.exists(&format!("{dir}/partition")) {
            return None;
        }
        let [kind, content, flags] = tree
            .text(&format!("{dir}/dev"))
            .map_or([None, None, None], |dev| tree.udev(&format!("b{dev}"), ["ID_PART_ENTRY_TYPE", "ID_FS_TYPE", "ID_PART_ENTRY_FLAGS"]));
        Some(Part {
            kind: kind.map(|kind| kind.trim().to_ascii_lowercase()),
            content,
            is_active: flags.as_deref() == Some("0x80"),
            sectors: tree.number(&format!("{dir}/size")),
            name,
        })
    };
    tree.list(&dir).into_iter().filter_map(read).collect()
}

/// Whether Windows can be in something with this content. Unknown if udev did not
/// recognise it, which is also the case for a drive that is locked, and for a part of a
/// volume that the firmware joins.
fn fits_windows(content: Option<&str>) -> Tri {
    match content.map(str::to_ascii_lowercase).as_deref() {
        Some("ntfs" | "bitlocker" | "refs") => Tri::Yes,
        Some("linux_raid_member") => Tri::No,
        Some(other) if other.ends_with("_raid_member") => Tri::Unknown,
        Some(_) => Tri::No,
        None => Tri::Unknown,
    }
}

/// Looks at the types and contents of the partitions, which udev has already read for
/// us. We never open the drive. "Yes" needs a data partition big enough for Windows next
/// to one of its helper partitions. A disk that was only prepared by Windows stays unknown.
fn holds_windows(tree: &Tree, disk: &str, parts: &[Part]) -> Tri {
    if parts.is_empty() {
        // Empty, locked, or used as a whole. "No" needs a content that is something else.
        let record = tree.text(&format!("sys/block/{disk}/dev")).map(|dev| format!("b{dev}"));
        let [table, content] = record.map_or([None, None], |record| tree.udev(&record, ["ID_PART_TABLE_TYPE", "ID_FS_TYPE"]));
        return if table.is_none() && fits_windows(content.as_deref()).is_no() { Tri::No } else { Tri::Unknown };
    }
    windows_in(parts)
}

pub(crate) fn windows_in(parts: &[Part]) -> Tri {
    const RESERVED: &str = "e3c9e316-0b5c-4db8-817d-f92df00215ae";
    const RECOVERY: &str = "de94bba4-06d1-4d40-a16a-bfd50179d6ac";
    const DATA: &str = "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7";
    /// Windows does not fit into 16 GB.
    const MIN_SECTORS: u64 = 16 * 1024 * 1024 * 2;

    if parts.is_empty() {
        return Tri::Unknown;
    }
    let (mut any_microsoft, mut all_known, mut big_data, mut helper, mut active) = (false, true, false, false, false);
    let mut efi = false;
    let mut reserved = false;
    for part in parts {
        let fits = fits_windows(part.content.as_deref());
        let is_big = part.sectors.map(|sectors| sectors >= MIN_SECTORS);
        // The content counts whatever the type says. Types can be wrong or changed to hide it.
        any_microsoft |= fits.is_yes();
        all_known &= part.kind.is_some() && !(fits.is_unknown() && is_big != Some(false));
        match part.kind.as_deref().unwrap_or_default() {
            EFI => efi = true,
            RESERVED => reserved = true,
            RECOVERY | "0x27" => helper = true,
            kind @ (DATA | "0x7") => {
                any_microsoft |= !fits.is_no();
                big_data |= is_big == Some(true) && !fits.is_no();
                active |= kind == "0x7" && part.is_active;
            }
            // Drives that Windows has joined. We cannot see what is in them.
            other if JOINED.contains(&other) || other == "0x42" => any_microsoft = true,
            _ => {}
        }
    }
    any_microsoft |= reserved || helper;
    if big_data && (helper || active || (efi && reserved)) {
        Tri::Yes
    } else if all_known && !any_microsoft {
        Tri::No
    } else {
        Tri::Unknown
    }
}

/// The partitions of Linux have types of their own, and Windows never makes one of them.
pub(crate) fn linux_in(parts: &[Part]) -> Tri {
    // Files, the root of a PC with 64 bits, home, joined, encrypted, and the part that systemd reads the kernel from.
    const KINDS: [&str; 8] = [
        "0fc63daf-8483-4772-8e79-3d69d8477de4", "4f68bce3-e8cd-4db1-96e7-fbcaf984b709", "933ac7e1-2eb4-4f13-b844-0e14e2aef915",
        "e6d6d379-f507-44c2-a23c-238f2a3df928", "ca7d7ccb-63ed-4c53-861c-1742536059cc", "bc13c2ff-59e6-4262-a352-b275fd6f7172", "0x83", "0x8e",
    ];
    any_kind(parts, &KINDS)
}

pub(crate) fn start_area_in(parts: &[Part]) -> Tri {
    any_kind(parts, &[EFI, "0xef"])
}

/// "No" needs the type of every partition.
fn any_kind(parts: &[Part], kinds: &[&str]) -> Tri {
    if parts.iter().any(|part| part.kind.as_deref().is_some_and(|kind| kinds.contains(&kind))) {
        Tri::Yes
    } else if !parts.is_empty() && parts.iter().all(|part| part.kind.is_some()) {
        Tri::No
    } else {
        Tri::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::unescape;

    #[test]
    fn names_from_udev() {
        assert_eq!(unescape(r"EXAMPLE\x20SSD\x20\x20"), "EXAMPLE SSD  ");
        assert_eq!(unescape(r"a\x"), "a");
        assert_eq!(unescape(r"\xzz\xé"), "zzé");
        assert_eq!(unescape(""), "");
    }
}
