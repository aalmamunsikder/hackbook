//! Turns what UDisks2 and the kernel say into facts (07, U4). Only reads.
//!
//! UDisks2 alone is not enough: the kernel is asked the same, and if the two don't agree,
//! the fact is unknown.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use hackbook_types::Tri;
use zbus::zvariant::{Array, OwnedObjectPath, OwnedValue, Value};

use super::{is_real, path_of, BLOCK, DRIVE, FILESYSTEM, TABLE};
use crate::drive::{Drive, Facts, Hardware, Part, Reading, Volume};
use crate::rules::kinds;

type Interfaces = HashMap<String, Properties>;
type Properties = HashMap<String, OwnedValue>;
pub(super) type Objects = HashMap<OwnedObjectPath, Interfaces>;

const PARTITION: &str = "org.freedesktop.UDisks2.Partition";
const LOOP: &str = "org.freedesktop.UDisks2.Loop";
const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";

/// Where to look on this computer.
pub(crate) struct Places {
    /// `/`, or a made-up tree with `sys` and `proc`.
    pub root: PathBuf,
    /// Where the desktop shows sticks. A volume that is used anywhere else belongs to the
    /// running system, for example to a Linux that was started from a stick.
    pub media: Vec<PathBuf>,
    /// This program and the files that it reads.
    pub ours: Vec<PathBuf>,
}

impl Places {
    pub fn of_this_computer(ours: &[PathBuf]) -> Self {
        let full = |path: &PathBuf| fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        Places {
            root: "/".into(),
            media: ["/run/media", "/media", "/mnt"].map(PathBuf::from).into(),
            ours: ours.iter().chain(std::env::current_exe().ok().as_ref()).map(full).collect(),
        }
    }

    fn block(&self, name: &str) -> PathBuf {
        self.root.join("sys/block").join(name)
    }

    /// What a USB drive did not answer in time, as the kernel counts it. Its other number, `ioerr_cnt`, is no sign of a
    /// bad contact: it grows with every question that a drive refuses, and good sticks refuse some.
    pub fn errors(&self, name: &str) -> Option<u64> {
        let text = fs::read_to_string(self.block(name).join("device/iotmo_cnt")).ok()?;
        u64::from_str_radix(text.trim().strip_prefix("0x")?, 16).ok()
    }
}

fn get<T: TryFrom<OwnedValue>>(properties: &Properties, name: &str) -> Option<T> {
    properties.get(name)?.try_clone().ok()?.try_into().ok()
}

fn text(properties: &Properties, name: &str) -> Option<String> {
    get(properties, name)
}

/// The name of another object. `/` means "none".
fn link(properties: &Properties, name: &str) -> Option<OwnedObjectPath> {
    get(properties, name)
}

fn points_nowhere(properties: &Properties, name: &str) -> Tri {
    link(properties, name).map(|object| !is_real(&object)).into()
}

/// `/etc/fstab` and `/etc/crypttab` don't mention it.
fn is_unconfigured(block: &Properties) -> Tri {
    block.get("Configuration").and_then(|value| match &**value {
        Value::Array(list) => Some(Array::is_empty(list)),
        _ => None,
    })
    .into()
}

fn paths(properties: &Properties, name: &str) -> Option<Vec<PathBuf>> {
    let list: Vec<Vec<u8>> = get(properties, name)?;
    Some(list.iter().map(|bytes| path_of(bytes)).collect())
}

pub(super) fn reading(objects: &Objects, places: &Places) -> Reading {
    let mut reading = Reading::default();
    for (object, interfaces) in objects {
        let Some(drive) = interfaces.get(DRIVE) else { continue };
        match one_drive(object, drive, objects, places) {
            Some(drive) => reading.drives.push(drive),
            None => reading.unclear.push(object.as_str().to_owned()),
        }
    }
    reading.drives.sort_by(|a, b| a.identity.hardware.block.cmp(&b.identity.hardware.block));
    reading
}

/// `None` if it is not even clear which disk this is.
fn one_drive(object: &OwnedObjectPath, drive: &Properties, objects: &Objects, places: &Places) -> Option<Drive> {
    // Two disks behind one drive, for example two ways to the same one: hands off.
    let mut disks = objects.iter().filter(|(_, interfaces)| {
        let is_ours = |block: &Properties| link(block, "Drive").as_ref() == Some(object);
        interfaces.get(BLOCK).is_some_and(is_ours) && !interfaces.contains_key(PARTITION)
    });
    let (disk_name, disk) = disks.next().filter(|_| disks.next().is_none())?;
    let block = disk.get(BLOCK)?;
    let device = path_of(&get::<Vec<u8>>(block, "Device")?);
    let name = device.strip_prefix("/dev").ok()?.to_str().filter(|name| !name.contains('/'))?;
    let folder = places.block(name);

    let hardware = Hardware {
        drive: object.as_str().to_owned(),
        block: disk_name.as_str().to_owned(),
        number: get(block, "DeviceNumber")?,
        id: text(drive, "Id")?,
        vendor: text(drive, "Vendor")?,
        model: text(drive, "Model")?,
        revision: text(drive, "Revision")?,
        serial: text(drive, "Serial")?,
        size: get(block, "Size")?,
        sector: number(&folder.join("queue/logical_block_size")).and_then(|size| u32::try_from(size).ok())?,
        seen_at: get(drive, "TimeDetected")?,
        medium_at: get(drive, "TimeMediaDetected")?,
    };

    // Every part of the disk, also the ones that UDisks2 connects to another drive.
    let parts: Vec<(&OwnedObjectPath, &Interfaces)> = objects
        .iter()
        .filter(|(_, i)| i.get(PARTITION).is_some_and(|part| link(part, "Table").as_ref() == Some(disk_name)))
        .collect();
    let mut volumes = parts.iter().map(|(name, part)| volume(name, part)).collect::<Option<Vec<_>>>()?;
    let table = disk.get(TABLE);
    let whole = volume(disk_name, disk)?;
    if table.is_none() || !whole.usage.is_empty() || whole.can_mount {
        volumes.push(whole);
    }
    volumes.sort_by(|a, b| a.object.cmp(&b.object));

    let all: Vec<&Interfaces> = parts.iter().map(|(_, part)| *part).chain([disk]).collect();
    let blocks: Vec<&Properties> = all.iter().filter_map(|part| part.get(BLOCK)).collect();
    let every = |fact: &dyn Fn(&Properties) -> Tri| blocks.iter().fold(Tri::Yes, |sum, block| sum.and(fact(block)));

    let way = fs::read_link(&folder).ok();
    let bus = text(drive, "ConnectionBus");
    let removable = number(&folder.join("removable")).map(|n| n == 1);
    let sizes = [Some(hardware.size), get(drive, "Size"), sectors(&folder)];
    let is_kind = |test: &dyn Fn(&Volume) -> bool| Tri::from(volumes.iter().any(test));
    let part_kind = |v: &Volume, kinds: &[&str]| v.part.as_ref().is_some_and(|part| kinds.contains(&part.kind.as_str()));

    // The numbers of the disk and of all its partitions, as the kernel sees them.
    let mut numbers: BTreeSet<u64> = volumes.iter().map(|volume| volume.number).collect();
    numbers.insert(hardware.number);
    let kernel_mounts = mounts_of(&places.root, &numbers);

    let facts = Facts {
        whole_disk: Tri::from(!disk.contains_key(LOOP))
            .and(way.as_deref().map(|way| !has_part(way, |part| part == "virtual")).into())
            .and(get::<bool>(drive, "Optical").map(|optical| !optical).into())
            .and(every(&|block| points_nowhere(block, "MDRaid")))
            .and(every(&|block| points_nowhere(block, "CryptoBackingDevice")))
            .and(is_empty_folder(&folder.join("slaves")))
            .and(kernel_agrees(&folder, name, hardware.number, &parts)),
        in_use: in_use(block, &every, &volumes, (&numbers, kernel_mounts.as_deref()), &folder, places),
        // No bus at all is normal for a SATA disk, and still not USB. A no needs no second source.
        usb: Tri::from(bus.map(|bus| bus == "usb"))
            .and(way.as_deref().map(|way| has_part(way, is_usb_port)).into())
            .and(same_drive(&blocks, object)),
        removable: agree(get(drive, "MediaRemovable"), removable),
        has_medium: get::<bool>(drive, "MediaAvailable").into(),
        size: sizes.iter().all(|size| *size == sizes[0]).then_some(hardware.size),
        read_only: every(&|block| get::<bool>(block, "ReadOnly").map(|locked| !locked).into())
            .and(number(&folder.join("ro")).map(|n| n == 0).into())
            .not(),
        sector: Some(hardware.sector),
        encrypted: is_kind(&|v| {
            v.usage == "crypto" || v.kind == "BitLocker" || v.kind.starts_with("crypto_") || part_kind(v, &[kinds::CORE_STORAGE])
        })
        .or(Tri::from(all.iter().any(|part| part.contains_key(ENCRYPTED)))),
        // A swap partition is a sign of an installed Linux.
        // 1 is also what the kernel writes down for a drive that says nothing.
        spins: if number(&folder.join("queue/rotational")) == Some(0) { Tri::No } else { Tri::Unknown },
        important: is_kind(&|v| {
            matches!(v.kind.as_str(), "apfs" | "swap" | "swsuspend") || part_kind(v, &[kinds::APFS, kinds::WINDOWS_RECOVERY])
        }),
        // Some of these need only one disk, but this can't be seen from here.
        shared: is_kind(&|v| {
            let several = ["LVM", "zfs", "btrfs", "bcache", "linux_raid", "ReFS"];
            v.usage == "raid" || several.iter().any(|kind| v.kind.starts_with(kind)) || part_kind(v, &kinds::WINDOWS_SHARED)
        })
        .or(every(&|block| points_nowhere(block, "MDRaidMember")).not()),
    };
    let table_kind = table.map_or(Some(String::new()), |table| text(table, "Type"))?;
    let mounted = kernel_mounts.is_none_or(|mounts| !mounts.is_empty());
    Some(Drive { kernel_mounts: mounted, ..Drive::new(hardware, facts, volumes, table_kind) })
}

/// `None` if something about it could not be read.
fn volume(name: &OwnedObjectPath, interfaces: &Interfaces) -> Option<Volume> {
    let block = interfaces.get(BLOCK)?;
    let part = match interfaces.get(PARTITION) {
        None => None,
        Some(part) => Some(Part {
            number: get(part, "Number")?,
            offset: get(part, "Offset")?,
            size: get(part, "Size")?,
            kind: text(part, "Type")?.to_ascii_lowercase(),
            uuid: text(part, "UUID")?.to_ascii_lowercase(),
            container: get(part, "IsContainer")?,
        }),
    };
    let files = interfaces.get(FILESYSTEM);
    Some(Volume {
        object: name.as_str().to_owned(),
        number: get(block, "DeviceNumber")?,
        part,
        size: get(block, "Size")?,
        usage: text(block, "IdUsage")?,
        kind: text(block, "IdType")?,
        version: text(block, "IdVersion")?,
        label: text(block, "IdLabel")?,
        uuid: text(block, "IdUUID")?,
        mounts: files.map_or(Some(Vec::new()), |files| paths(files, "MountPoints"))?,
        can_mount: files.is_some(),
        ignored: get(block, "HintIgnore")?,
    })
}

/// All parts belong to the same drive.
fn same_drive(blocks: &[&Properties], drive: &OwnedObjectPath) -> Tri {
    blocks.iter().fold(Tri::Yes, |sum, block| sum.and(link(block, "Drive").map(|own| own == *drive).into()))
}

/// Both sources have to say the same.
fn agree(a: Option<bool>, b: Option<bool>) -> Tri {
    match (a, b) {
        (Some(a), Some(b)) if a == b => a.into(),
        _ => Tri::Unknown,
    }
}

fn in_use(
    disk: &Properties,
    every: &dyn Fn(&dyn Fn(&Properties) -> Tri) -> Tri,
    volumes: &[Volume],
    (numbers, kernel_mounts): (&BTreeSet<u64>, Option<&[PathBuf]>),
    folder: &Path,
    places: &Places,
) -> Tri {
    let system = every(&|block| get::<bool>(block, "HintSystem").map(|system| !system).into()).not();
    let ignored = Tri::from(get::<bool>(disk, "HintIgnore"));
    let configured = every(&is_unconfigured).not();

    let mut mounts: Vec<PathBuf> = volumes.iter().flat_map(|volume| volume.mounts.clone()).collect();
    mounts.extend(kernel_mounts.into_iter().flatten().cloned());
    let inside = |path: &Path| mounts.iter().any(|mount| path.starts_with(mount));

    let elsewhere = mounts.iter().any(|mount| !places.media.iter().any(|media| mount != media && mount.starts_with(media)));
    let holds_ours = places.ours.iter().any(|path| inside(path));
    let images = images(&places.root).map(|files| files.iter().any(|file| inside(file) || is_device(file, folder)));
    let swap = swap(&places.root, folder, &inside);
    let sleeping = sleep_place(&places.root).map(|number| number.is_some_and(|number| numbers.contains(&number)));

    system
        .or(ignored)
        .or(configured)
        .or(holders(folder).map(|used| used > 0).into())
        .or(if kernel_mounts.is_some() { Tri::No } else { Tri::Unknown })
        .or((elsewhere || holds_ours).into())
        .or(images.into())
        .or(swap.into())
        .or(sleeping.into())
}

// --- the kernel ------------------------------------------------------------

fn number(file: &Path) -> Option<u64> {
    fs::read_to_string(file).ok()?.trim().parse().ok()
}

/// The kernel always counts in 512 bytes here.
fn sectors(folder: &Path) -> Option<u64> {
    number(&folder.join("size"))?.checked_mul(512)
}

/// "8:17" as one number.
fn device_number(text: &str) -> Option<u64> {
    let (major, minor) = text.trim().split_once(':')?;
    Some(rustix::fs::makedev(major.parse().ok()?, minor.parse().ok()?))
}

fn has_part(path: &Path, test: impl Fn(&str) -> bool) -> bool {
    path.components().any(|part| part.as_os_str().to_str().is_some_and(&test))
}

/// `usb1` and so on: a USB controller in the way to the device.
fn is_usb_port(part: &str) -> bool {
    part.strip_prefix("usb").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn names(folder: &Path) -> io::Result<Vec<String>> {
    fs::read_dir(folder)?.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned())).collect()
}

fn is_empty_folder(folder: &Path) -> Tri {
    names(folder).ok().map(|names| names.is_empty()).into()
}

/// The folders of the partitions of a disk.
fn kernel_parts(folder: &Path) -> Option<Vec<PathBuf>> {
    let disk = folder.file_name()?.to_str()?;
    let all = names(folder).ok()?;
    let parts = all.iter().filter(|name| name.starts_with(disk)).map(|name| folder.join(name));
    Some(parts.filter(|part| part.join("partition").exists()).collect())
}

/// UDisks2 and the kernel know the same partitions. Not so for a moment after a change.
fn kernel_agrees(folder: &Path, name: &str, number: u64, parts: &[(&OwnedObjectPath, &Interfaces)]) -> Tri {
    let own = fs::read_to_string(folder.join("dev")).ok().and_then(|text| device_number(&text));
    let kernel: Option<BTreeSet<u64>> = kernel_parts(folder).and_then(|parts| {
        parts.iter().map(|part| device_number(&fs::read_to_string(part.join("dev")).ok()?)).collect()
    });
    let service: Option<BTreeSet<u64>> =
        parts.iter().map(|(_, part)| get::<u64>(part.get(BLOCK)?, "DeviceNumber")).collect();
    // The name must still belong to a disk.
    let same = own == Some(number) && !name.is_empty() && kernel.is_some() && kernel == service;
    if same { Tri::Yes } else { Tri::Unknown }
}

/// How many other devices are built on this disk or on a part of it.
fn holders(folder: &Path) -> Option<usize> {
    let count = |folder: &Path| names(&folder.join("holders")).ok().map(|names| names.len());
    kernel_parts(folder)?.iter().try_fold(count(folder)?, |sum, part| sum.checked_add(count(part)?))
}

/// Folders in which a device with one of these numbers is used.
fn mounts_of(root: &Path, numbers: &BTreeSet<u64>) -> Option<Vec<PathBuf>> {
    let list = fs::read(root.join("proc/self/mountinfo")).ok()?;
    let mut found = Vec::new();
    for line in list.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
        let fields: Vec<&[u8]> = line.split(|byte| *byte == b' ').collect();
        let number = device_number(std::str::from_utf8(fields.get(2)?).ok()?)?;
        if numbers.contains(&number) {
            found.push(unescape(fields.get(4)?));
        }
    }
    Some(found)
}

/// The kernel writes a space in a path as `\040`.
fn unescape(field: &[u8]) -> PathBuf {
    let mut out = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((first, tail)) = rest.split_first() {
        let digits = tail.get(..3).and_then(|digits| std::str::from_utf8(digits).ok());
        match digits.and_then(|digits| u8::from_str_radix(digits, 8).ok()) {
            Some(byte) if *first == b'\\' => {
                out.push(byte);
                rest = tail.get(3..).unwrap_or_default();
            }
            _ => {
                out.push(*first);
                rest = tail;
            }
        }
    }
    path_of(&out)
}

/// Files that are used like drives, for example by a Linux that was started from a stick.
fn images(root: &Path) -> Option<Vec<PathBuf>> {
    let blocks = root.join("sys/block");
    let mut files = Vec::new();
    for name in names(&blocks).ok()?.iter().filter(|name| name.starts_with("loop")) {
        match fs::read(blocks.join(name).join("loop/backing_file")) {
            Ok(text) => files.push(path_of(text.strip_suffix(b"\n").unwrap_or(&text))),
            // Not in use.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    Some(files)
}

/// The system keeps memory on the disk, or in a file on it.
fn swap(root: &Path, folder: &Path, inside: &dyn Fn(&Path) -> bool) -> Option<bool> {
    let list = fs::read(root.join("proc/swaps")).ok()?;
    let used = list.split(|byte| *byte == b'\n').skip(1).filter_map(|line| line.split(|byte| *byte == b' ').next());
    let mut used = used.filter(|field| !field.is_empty()).map(unescape);
    Some(used.any(|path| is_device(&path, folder) || inside(&path)))
}

/// `/dev/sdb` and its parts, `/dev/sdb1`.
fn is_device(path: &Path, folder: &Path) -> bool {
    let disk = folder.file_name().unwrap_or_default().as_bytes();
    path.strip_prefix("/dev").is_ok_and(|name| name.as_os_str().as_bytes().starts_with(disk))
}

/// Where the computer keeps its memory while it is switched off. `Some(None)`: nowhere.
fn sleep_place(root: &Path) -> Option<Option<u64>> {
    match fs::read_to_string(root.join("sys/power/resume")) {
        Ok(text) => device_number(&text).map(Some),
        // This kernel can't do it.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some(None),
        Err(_) => None,
    }
}

trait Not {
    fn not(self) -> Tri;
}

impl Not for Tri {
    fn not(self) -> Tri {
        match self {
            Tri::Yes => Tri::No,
            Tri::No => Tri::Yes,
            Tri::Unknown => Tri::Unknown,
        }
    }
}
