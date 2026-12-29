//! Turns what Windows says about drives into facts (07, U4). Pure, so that it can be tested everywhere.
//! What Windows did not say is unknown, and then the drive is not offered.

use hackbook_types::Tri;

use crate::drive::{Drive, Facts, Hardware, Part, Reading, Volume};
use crate::rules::kinds;

/// Everything that was asked at one moment.
#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshot {
    pub disks: Vec<Disk>,
    /// `None` if one of them could not be read.
    pub volumes: Option<Vec<Vol>>,
    /// The numbers of the disks that hold Windows, its start files, its memory files, this program or the files of the job.
    /// `None` if one of these could not be found out.
    pub used: Option<Vec<u32>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Disk {
    /// The name with which Windows opens this device. It holds the serial number.
    pub path: String,
    /// The 3 of `\\.\PhysicalDrive3`.
    pub number: Option<u32>,
    pub about: Option<About>,
    /// `Some(false)` for a card reader without a card.
    pub has_medium: Option<bool>,
    pub size: Option<u64>,
    pub sector: Option<u32>,
    /// What the driver says about the medium. A second source beside [`About::removable`].
    pub removable: Option<bool>,
    /// Goes up when a card is changed.
    pub changes: Option<u32>,
    /// There is a USB device above it in the device tree.
    pub below_usb: Option<bool>,
    /// When it was plugged in, in the time of Windows.
    pub arrived: Option<u64>,
    pub writable: Option<bool>,
    /// `DRIVE_LAYOUT_INFORMATION_EX` as it came.
    pub layout: Option<Vec<u8>>,
}

/// From `STORAGE_DEVICE_DESCRIPTOR`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct About {
    pub bus: u32,
    pub removable: bool,
    pub vendor: String,
    pub model: String,
    pub revision: String,
    pub serial: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Vol {
    /// `\\?\Volume{...}\`
    pub name: String,
    /// `E:\`, or a folder.
    pub places: Vec<String>,
    /// Disk, begin and length. Empty for discs and for readers without a card.
    pub on: Vec<(u32, u64, u64)>,
    pub files: Files,
    /// Our writer holds it, so `files` is what was there before.
    pub closed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Files {
    Known { system: String, label: String, serial: u32 },
    /// BitLocker, and nobody has given the password.
    Locked,
    /// Nothing that Windows can read.
    Nothing,
}

pub(crate) const BUS_USB: u32 = 7;
const BUS_VIRTUAL: u32 = 14;
pub(crate) const BUS_IMAGE: u32 = 15;
const BUS_SPACES: u32 = 16;

fn array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    array(bytes, at).map(u32::from_le_bytes)
}

pub(crate) fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    array(bytes, at).map(u64::from_le_bytes)
}

fn guid_at(bytes: &[u8], at: usize) -> Option<String> {
    let b: [u8; 16] = array(bytes, at)?;
    let (a, rest) = b.split_at(4);
    let first = u32::from_le_bytes(a.try_into().ok()?);
    let (second, third) = (u16::from_le_bytes(array(rest, 0)?), u16::from_le_bytes(array(rest, 2)?));
    let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    Some(format!("{first:08x}-{second:04x}-{third:04x}-{}-{}", hex(b.get(8..10)?), hex(b.get(10..16)?)))
}

/// The bytes of an id as Windows keeps them.
pub(crate) fn guid_parts(text: &str) -> Option<(u32, u16, u16, [u8; 8])> {
    let parts: Vec<&str> = text.split('-').collect();
    let [a, b, c, d, e] = parts.as_slice() else { return None };
    if [a.len(), b.len(), c.len(), d.len(), e.len()] != [8, 4, 4, 4, 12] {
        return None;
    }
    let last = u64::from_str_radix(&format!("{d}{e}"), 16).ok()?;
    Some((u32::from_str_radix(a, 16).ok()?, u16::from_str_radix(b, 16).ok()?, u16::from_str_radix(c, 16).ok()?, last.to_be_bytes()))
}

/// The texts are behind the fixed part, at places that the fixed part names.
pub(crate) fn about(bytes: &[u8]) -> Option<About> {
    let text = |at: usize| {
        let from = usize::try_from(u32_at(bytes, at)?).ok()?;
        if from == 0 {
            return Some(String::new());
        }
        let rest = bytes.get(from..)?;
        let end = rest.iter().position(|byte| *byte == 0)?;
        Some(String::from_utf8_lossy(rest.get(..end)?).trim().to_owned())
    };
    Some(About {
        removable: *bytes.get(10)? != 0,
        vendor: text(12)?,
        model: text(16)?,
        revision: text(20)?,
        serial: text(24)?,
        bus: u32_at(bytes, 28)?,
    })
}

/// `VOLUME_DISK_EXTENTS`: disk, begin and length.
pub(crate) fn extents(bytes: &[u8]) -> Option<Vec<(u32, u64, u64)>> {
    let count = usize::try_from(u32_at(bytes, 0)?).ok().filter(|count| *count <= 128)?;
    (0..count).map(|at| {
        let start = at.checked_mul(24)?.checked_add(8)?;
        Some((u32_at(bytes, start)?, u64_at(bytes, start.checked_add(8)?)?, u64_at(bytes, start.checked_add(16)?)?))
    }).collect()
}

/// The bytes at the beginning of a volume say that BitLocker is on it, also if it is open right now.
pub(crate) fn is_bitlocker(sector: &[u8]) -> bool {
    const GO: [u8; 16] = [0x3b, 0xd6, 0x67, 0x49, 0x29, 0x2e, 0xd8, 0x4a, 0x83, 0x99, 0xf6, 0xa3, 0x39, 0xe3, 0xd0, 0x01];
    let at = |from: usize, wanted: &[u8]| sector.get(from..).is_some_and(|rest| rest.starts_with(wanted));
    at(3, b"-FVE-FS-") || at(160, &GO) || at(424, &GO)
}

fn guid_bytes(text: &str) -> Option<[u8; 16]> {
    let (a, b, c, d) = guid_parts(text)?;
    let mut bytes = Vec::with_capacity(16);
    bytes.extend(a.to_le_bytes());
    bytes.extend(b.to_le_bytes());
    bytes.extend(c.to_le_bytes());
    bytes.extend(d);
    bytes.try_into().ok()
}

/// The start areas in `DRIVE_LAYOUT_INFORMATION_EX`, if the drive has a GPT.
pub(crate) fn start_parts(layout: &[u8], sector: u32) -> Vec<crate::start_list::Part> {
    const START_AREA: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
    let sector = u64::from(sector.max(512));
    if u32_at(layout, 0) != Some(1) {
        return Vec::new();
    }
    let part = |entry: &[u8]| {
        (u32_at(entry, 0)? == 1 && guid_at(entry, 32)? == START_AREA).then_some(())?;
        Some(crate::start_list::Part {
            number: u32_at(entry, 24)?,
            start: u64_at(entry, 8)? / sector,
            size: u64_at(entry, 16)? / sector,
            guid: array(entry, 48)?,
        })
    };
    let count = u32_at(layout, 4).and_then(|count| usize::try_from(count).ok()).unwrap_or(0);
    layout.get(LAYOUT_START..).unwrap_or_default().chunks_exact(LAYOUT_ENTRY).take(count).filter_map(part).collect()
}

/// `CREATE_DISK` for an empty GPT.
pub(crate) fn new_table(uuid: &str) -> Option<Vec<u8>> {
    let mut bytes = 1_u32.to_le_bytes().to_vec();
    bytes.extend(guid_bytes(uuid)?);
    bytes.extend(128_u32.to_le_bytes());
    Some(bytes)
}

/// One entry of the table.
pub(crate) struct Entry<'a> {
    pub offset: u64,
    pub size: u64,
    pub kind: &'a str,
    pub uuid: &'a str,
}

/// How many partitions a GPT has, if there are only those that Windows makes by itself. `None` for everything else.
pub(crate) fn only_reserved(now: &[u8]) -> Option<usize> {
    let found = layout(now).filter(|found| found.table == "gpt")?;
    found.parts.iter().all(|part| part.kind == kinds::WINDOWS_RESERVED).then_some(found.parts.len())
}

/// The beginning of an empty GPT on a disk of this size, as Windows would give it. For a Windows that says something else
/// about a drive that was just erased.
pub(crate) fn empty_table(uuid: &str, size: u64, sector: u32) -> Option<Vec<u8>> {
    // The table and its copy at the end: 34 and 33 sectors of 512 bytes.
    let (first, sector) = (u64::from(sector).checked_mul(34)?, u64::from(sector));
    let mut bytes = [1_u32.to_le_bytes(), 0_u32.to_le_bytes()].concat();
    bytes.extend(guid_bytes(uuid)?);
    bytes.extend(first.to_le_bytes());
    bytes.extend(size.checked_sub(first)?.checked_sub(sector.checked_mul(33)?)?.to_le_bytes());
    bytes.extend(128_u32.to_le_bytes());
    bytes.resize(LAYOUT_START, 0);
    Some(bytes)
}

/// Every one of our partitions is in the table that Windows gives now.
pub(crate) fn has_all(now: &[u8], entries: &[Entry<'_>]) -> bool {
    let Some(found) = layout(now) else { return false };
    let is = |own: &Entry<'_>| found.parts.iter().any(|part| (part.offset, part.size, part.kind.as_str(), part.uuid.as_str()) == (own.offset, own.size, own.kind, own.uuid));
    found.table == "gpt" && entries.iter().all(is)
}

/// `DRIVE_LAYOUT_INFORMATION_EX` with these partitions and no other. `now` is the GPT after the erase as Windows gave it. It
/// may have made a reserved partition in it, and that one goes.
pub(crate) fn partitions(now: &[u8], entries: &[Entry<'_>]) -> Option<Vec<u8>> {
    only_reserved(now)?;
    let mut bytes = now.get(..LAYOUT_START)?.to_vec();
    bytes.get_mut(4..8)?.copy_from_slice(&u32::try_from(entries.len()).ok()?.to_le_bytes());
    for (number, Entry { offset, size, kind, uuid }) in (1_u32..).zip(entries) {
        let mut entry = vec![0; LAYOUT_ENTRY];
        let mut put = |at: usize, what: &[u8]| entry.iter_mut().skip(at).zip(what).for_each(|(to, from)| *to = *from);
        put(0, &1_u32.to_le_bytes());
        put(8, &offset.to_le_bytes());
        put(16, &size.to_le_bytes());
        put(24, &number.to_le_bytes());
        // Write this entry.
        put(28, &[1]);
        put(32, &guid_bytes(kind)?);
        put(48, &guid_bytes(uuid)?);
        bytes.extend(entry);
    }
    Some(bytes)
}

struct Layout {
    /// `gpt`, `dos`, or empty.
    table: &'static str,
    parts: Vec<Part>,
}

const LAYOUT_START: usize = 48;
const LAYOUT_ENTRY: usize = 144;

fn layout(bytes: &[u8]) -> Option<Layout> {
    let (style, count) = (u32_at(bytes, 0)?, usize::try_from(u32_at(bytes, 4)?).ok()?);
    let table = match style {
        0 => "dos",
        1 => "gpt",
        2 => return Some(Layout { table: "", parts: Vec::new() }),
        _ => return None,
    };
    if count > 1024 {
        return None;
    }
    let mut parts = Vec::new();
    for at in 0..count {
        let start = at.checked_mul(LAYOUT_ENTRY)?.checked_add(LAYOUT_START)?;
        let entry = bytes.get(start..start.checked_add(LAYOUT_ENTRY)?)?;
        let (offset, size, number) = (u64_at(entry, 8)?, u64_at(entry, 16)?, u32_at(entry, 24)?);
        let (kind, uuid, container) = if style == 1 {
            (guid_at(entry, 32)?, guid_at(entry, 48)?, false)
        } else {
            let kind = *entry.get(32)?;
            // Windows always has four of them.
            if kind == 0 {
                continue;
            }
            (format!("0x{kind:02x}"), format!("{:08x}-{number:02x}", u32_at(bytes, 8)?), matches!(kind, 0x05 | 0x0f | 0x85))
        };
        if size == 0 {
            continue;
        }
        parts.push(Part { number, offset, size, kind, uuid, container });
    }
    // Without a table, Windows makes up a partition that begins with the disk.
    let whole = matches!(parts.as_slice(), [one] if one.offset == 0);
    Some(if whole { Layout { table: "", parts: Vec::new() } } else { Layout { table, parts } })
}

/// `images` counts a disk that is only a file as a USB drive. Only for tests.
pub(crate) fn reading(snapshot: &Snapshot, images: bool) -> Reading {
    let mut reading = Reading { service: "windows".into(), ..Reading::default() };
    for disk in &snapshot.disks {
        match one(disk, snapshot, images) {
            Some(drive) => reading.drives.push(drive),
            None => reading.unclear.push(disk.path.clone()),
        }
    }
    reading.drives.sort_by_key(|drive| drive.identity.hardware.number);
    reading
}

/// Windows can count a new table as another medium. The drive itself has not left since the erase, so it is still ours.
pub(crate) fn still_the_same(now: &mut Reading, erased: &Hardware) {
    for drive in &mut now.drives {
        let found = &mut drive.identity.hardware;
        if (&found.id, found.number, found.seen_at) == (&erased.id, erased.number, erased.seen_at) && found.size == erased.size {
            found.medium_at = erased.medium_at;
        }
    }
}

/// `None` if it is not even clear which disk this is.
fn one(disk: &Disk, snapshot: &Snapshot, images: bool) -> Option<Drive> {
    let number = disk.number?;
    // Two disks with one number: Windows is just changing something.
    if snapshot.disks.iter().filter(|other| other.number == Some(number)).count() != 1 {
        return None;
    }
    let about = disk.about.as_ref()?;
    // Without an answer about the medium, nobody knows whether it is still the same one. And a drive that keeps its
    // medium inside always has one: it only needs a moment to start.
    if disk.has_medium.is_none() || (disk.has_medium == Some(false) && !about.removable) {
        return None;
    }
    let empty = disk.has_medium == Some(false);
    let hardware = Hardware {
        drive: disk.path.clone(),
        block: format!(r"\\.\PhysicalDrive{number}"),
        number: number.into(),
        id: disk.path.clone(),
        vendor: about.vendor.clone(),
        model: about.model.clone(),
        revision: about.revision.clone(),
        serial: about.serial.clone(),
        size: if empty { 0 } else { disk.size? },
        sector: if empty { 0 } else { disk.sector? },
        seen_at: disk.arrived?,
        medium_at: disk.changes.unwrap_or(0).into(),
    };
    let mut layout = if empty { Layout { table: "", parts: Vec::new() } } else { layout(disk.layout.as_ref()?)? };
    layout.parts.retain(|part| part.kind != kinds::WINDOWS_RESERVED);

    // Windows can keep a volume for the letter of a removable drive although no partition is left. Nothing is on it.
    let is_rest = |v: &Vol| !layout.table.is_empty() && layout.parts.is_empty() && v.files == Files::Nothing && v.on.len() == 1;
    let here = snapshot.volumes.as_ref().map(|all| all.iter().filter(|v| v.on.iter().any(|(on, _, _)| *on == number) && !is_rest(v)).collect::<Vec<_>>());
    let known = here.as_deref().unwrap_or_default();
    let mut volumes: Vec<Volume> = layout.parts.iter().map(|part| {
        let own = known.iter().find(|v| v.on.iter().any(|(on, from, _)| (*on, *from) == (number, part.offset)));
        volume(part.size, Some(part), own.copied(), number)
    }).collect();
    if layout.table.is_empty() {
        volumes.extend(known.iter().map(|v| volume(hardware.size, None, Some(v), number)));
    }
    volumes.sort_by(|a, b| a.object.cmp(&b.object));

    let on_one = |v: &&Vol| v.on.iter().all(|(on, _, _)| *on == number) && v.on.len() == 1;
    let placed = |v: &&Vol| volumes.iter().any(|own| own.object == v.name);
    let is_kind = |wanted: &[&str]| volumes.iter().any(|v| v.part.as_ref().is_some_and(|part| wanted.contains(&part.kind.as_str())));
    let is_image = about.bus == BUS_IMAGE;
    let facts = Facts {
        whole_disk: Tri::from(!matches!(about.bus, BUS_VIRTUAL | BUS_SPACES) && (!is_image || images)),
        in_use: snapshot.used.as_ref().map(|used| used.contains(&number)).into(),
        usb: if images && is_image {
            Tri::Yes
        } else {
            // Another bus is a no by itself. A yes needs both.
            Tri::from(about.bus == BUS_USB).and(disk.below_usb.into())
        },
        removable: match disk.removable {
            Some(removable) if removable == about.removable => removable.into(),
            // Without a card, the driver knows nothing about the medium.
            None if empty => about.removable.into(),
            _ => Tri::Unknown,
        },
        has_medium: disk.has_medium.into(),
        size: if empty { Some(0) } else { disk.size },
        read_only: disk.writable.map(|writable| !writable).into(),
        sector: disk.sector,
        // What was opened with its password looks like any other volume here. The writer looks at the drive itself
        // before it changes anything.
        encrypted: Tri::from(known.iter().any(|v| v.files == Files::Locked) || is_kind(&[kinds::CORE_STORAGE])),
        spins: Tri::Unknown,
        important: Tri::from(is_kind(&[kinds::APFS, kinds::WINDOWS_RECOVERY])),
        shared: match &here {
            None => Tri::Unknown,
            Some(here) if !here.iter().all(on_one) || is_kind(&kinds::WINDOWS_SHARED) => Tri::Yes,
            Some(here) if here.iter().any(|v| matches!(&v.files, Files::Known { system, .. } if system.eq_ignore_ascii_case("refs"))) => Tri::Yes,
            // A volume at a place where no partition is.
            Some(here) if !here.iter().all(placed) => Tri::Unknown,
            Some(_) => Tri::No,
        },
    };
    let mounted = volumes.iter().any(|volume| !volume.mounts.is_empty());
    Some(Drive { kernel_mounts: mounted, ..Drive::new(hardware, facts, volumes, layout.table.to_owned()) })
}

fn volume(size: u64, part: Option<&Part>, own: Option<&Vol>, disk: u32) -> Volume {
    let place = part.map_or(0, |part| part.offset);
    let (usage, kind, version, label, serial) = match own.map(|v| &v.files) {
        Some(Files::Known { system, label, serial }) => {
            let lower = system.to_ascii_lowercase();
            let (kind, version) = match lower.as_str() {
                "fat32" => ("vfat", "FAT32"),
                "fat" | "fat12" | "fat16" => ("vfat", "FAT16"),
                "refs" => ("ReFS", ""),
                other => (other, ""),
            };
            ("filesystem", kind.to_owned(), version, label.clone(), *serial)
        }
        Some(Files::Locked) => ("crypto", "BitLocker".into(), "", String::new(), 0),
        Some(Files::Nothing) | None => ("", String::new(), "", String::new(), 0),
    };
    Volume {
        object: own.map_or_else(|| format!("{disk}/{place}"), |v| v.name.clone()),
        number: serial.into(),
        part: part.cloned(),
        size,
        usage: usage.into(),
        can_mount: !kind.is_empty() && usage == "filesystem",
        kind,
        version: version.into(),
        label,
        uuid: format!("{:04x}-{:04x}", serial >> 16, serial & 0xffff),
        // Windows opens every volume as soon as somebody looks at it, so each of them counts as in use until the writer
        // holds it. A letter understands `/` in a path, and the long name does not.
        mounts: own.filter(|v| !v.closed).map(|v| v.places.iter().find(|place| is_letter(place)).unwrap_or(&v.name).into()).into_iter().collect(),
        ignored: false,
    }
}

/// `E:\`
pub(crate) fn is_letter(place: &str) -> bool {
    matches!(place.as_bytes(), [letter, b':', b'\\'] if letter.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{verdict, Allowed, Block, Hide, Verdict, PART_KIND, PART_START};

    const UUID: &str = "0a1b2c3d-4e5f-4071-8293-a4b5c6d7e8f9";
    const GB: u64 = 1_000_000_000;

    fn one_partition(now: &[u8], offset: u64, size: u64, kind: &str, uuid: &str) -> Option<Vec<u8>> {
        partitions(now, &[Entry { offset, size, kind, uuid }])
    }

    fn empty_gpt() -> Vec<u8> {
        let mut bytes = vec![0; LAYOUT_START];
        bytes[0] = 1;
        bytes
    }

    fn gpt() -> Vec<u8> {
        one_partition(&empty_gpt(), PART_START, 8 * GB, PART_KIND, UUID).unwrap()
    }

    fn files(system: &str) -> Files {
        Files::Known { system: system.into(), label: "STICK".into(), serial: 0x1234_abcd }
    }

    fn vol(disk: u32) -> Vol {
        Vol {
            name: format!(r"\\?\Volume{{{disk}}}\"),
            places: vec![r"E:\".into()],
            on: vec![(disk, PART_START, 8 * GB)],
            files: files("FAT32"),
            closed: false,
        }
    }

    fn stick(number: u32) -> Disk {
        Disk {
            path: format!("stick{number}"),
            number: Some(number),
            about: Some(About { bus: BUS_USB, removable: true, vendor: "SanDisk".into(), model: "Ultra".into(), ..About::default() }),
            has_medium: Some(true),
            size: Some(16 * GB),
            sector: Some(512),
            removable: Some(true),
            changes: Some(1),
            below_usb: Some(true),
            arrived: Some(77),
            writable: Some(true),
            layout: Some(gpt()),
        }
    }

    fn all(disk: Disk, vol: Vol) -> Snapshot {
        Snapshot { disks: vec![disk], volumes: Some(vec![vol]), used: Some(vec![0]) }
    }

    fn judge(snapshot: &Snapshot) -> Verdict {
        let reading = reading(snapshot, false);
        verdict(&reading.drives.first().expect("unclear").facts, 0, true, Allowed::ExternalToo)
    }

    #[test]
    fn a_normal_stick() {
        let snapshot = all(stick(3), vol(3));
        assert_eq!(judge(&snapshot), Verdict::Eligible);
        let reading = reading(&snapshot, false);
        let drive = &reading.drives[0];
        assert_eq!((drive.table_kind.as_str(), drive.volumes.len(), drive.kernel_mounts), ("gpt", 1, true));
        let volume = &drive.volumes[0];
        assert_eq!((volume.kind.as_str(), volume.version.as_str(), volume.mounts.len()), ("vfat", "FAT32", 1));
        let part = volume.part.as_ref().unwrap();
        assert_eq!((part.offset, part.size, part.kind.as_str(), part.uuid.as_str()), (PART_START, 8 * GB, PART_KIND, UUID));
    }

    /// Otherwise the job would think that somebody has swapped the stick.
    #[test]
    fn a_closed_volume_is_the_same_volume() {
        let before = reading(&all(stick(3), vol(3)), false);
        let after = reading(&all(stick(3), Vol { closed: true, ..vol(3) }), false);
        assert!(before.drives[0].identity == after.drives[0].identity);
        assert!(after.drives[0].volumes[0].mounts.is_empty() && !after.drives[0].kernel_mounts);
    }

    #[test]
    fn drives_that_are_never_offered() {
        let hidden = |disk: Disk, vol: Vol| judge(&all(disk, vol));
        let about = |bus| Some(About { bus, removable: true, ..About::default() });
        assert_eq!(judge(&Snapshot { used: Some(vec![0, 3]), ..all(stick(3), vol(3)) }), Verdict::Hidden(Hide::InUse));
        assert_eq!(hidden(Disk { about: about(11), ..stick(3) }, vol(3)), Verdict::Hidden(Hide::NotUsb));
        for bus in [BUS_VIRTUAL, BUS_IMAGE, BUS_SPACES] {
            assert!(matches!(hidden(Disk { about: about(bus), ..stick(3) }, vol(3)), Verdict::Hidden(_)), "{bus}");
        }
        assert!(matches!(hidden(Disk { below_usb: Some(false), ..stick(3) }, vol(3)), Verdict::Hidden(_)));
        let locked = Vol { files: Files::Locked, ..vol(3) };
        assert_eq!(hidden(stick(3), locked), Verdict::Blocked(Block::Encrypted));
        let two = Vol { on: vec![(3, PART_START, GB), (4, PART_START, GB)], ..vol(3) };
        assert_ne!(hidden(stick(3), two), Verdict::Eligible);
        assert_ne!(hidden(stick(3), Vol { files: files("ReFS"), ..vol(3) }), Verdict::Eligible);
    }

    #[test]
    fn what_windows_did_not_say_is_never_a_yes() {
        let odd = |change: fn(&mut Snapshot)| {
            let mut snapshot = all(stick(3), vol(3));
            change(&mut snapshot);
            reading(&snapshot, false).drives.first().map(|drive| verdict(&drive.facts, 0, true, Allowed::ExternalToo))
        };
        assert_ne!(odd(|s| s.used = None), Some(Verdict::Eligible));
        assert_ne!(odd(|s| s.volumes = None), Some(Verdict::Eligible));
        assert_ne!(odd(|s| s.disks[0].below_usb = None), Some(Verdict::Eligible));
        assert_ne!(odd(|s| s.disks[0].writable = None), Some(Verdict::Eligible));
        assert_ne!(odd(|s| s.disks[0].has_medium = None), Some(Verdict::Eligible));
        // Not even clear which disk it is, or what is on it.
        assert_eq!(odd(|s| s.disks[0].number = None), None);
        assert_eq!(odd(|s| s.disks[0].about = None), None);
        assert_eq!(odd(|s| s.disks[0].arrived = None), None);
        assert_eq!(odd(|s| s.disks[0].layout = None), None);
        assert_eq!(odd(|s| s.disks.push(stick(3))), None);
    }

    #[test]
    fn an_erased_drive_and_a_drive_without_a_table() {
        let snapshot = Snapshot { disks: vec![Disk { layout: Some(empty_gpt()), ..stick(3) }], volumes: Some(vec![]), used: Some(vec![]) };
        let now = reading(&snapshot, false);
        assert!(now.drives[0].table_kind == "gpt" && now.drives[0].volumes.is_empty());
        // Windows makes up a partition that begins with the disk.
        let whole = one_partition(&empty_gpt(), 0, 16 * GB, PART_KIND, UUID).unwrap();
        let own = Vol { on: vec![(3, 0, 16 * GB)], ..vol(3) };
        let now = reading(&all(Disk { layout: Some(whole), ..stick(3) }, own), false);
        assert!(now.drives[0].table_kind.is_empty() && now.drives[0].volumes.len() == 1);
    }

    /// Windows 10 can do both: a partition of its own in the new table, and a volume that stays for the letter.
    #[test]
    fn what_windows_leaves_on_an_erased_drive() {
        let own = Entry { offset: 17 * 1024, size: 16 << 20, kind: kinds::WINDOWS_RESERVED, uuid: "2a1b2c3d-4e5f-4071-8293-a4b5c6d7e8f9" };
        let reserved = partitions(&empty_gpt(), &[own]).unwrap();
        assert_eq!((only_reserved(&empty_gpt()), only_reserved(&reserved), only_reserved(&gpt())), (Some(0), Some(1), None));
        let rest = Vol { on: vec![(3, 0, 16 * GB)], files: Files::Nothing, ..vol(3) };
        for table in [empty_gpt(), reserved.clone()] {
            for volumes in [vec![], vec![rest.clone()]] {
                let snapshot = Snapshot { disks: vec![Disk { layout: Some(table.clone()), ..stick(3) }], volumes: Some(volumes), used: Some(vec![]) };
                assert_eq!(judge(&snapshot), Verdict::Eligible);
                let now = reading(&snapshot, false);
                assert!(now.drives[0].table_kind == "gpt" && now.drives[0].volumes.is_empty() && !now.drives[0].kernel_mounts);
            }
        }
        // Files on it, or a partition beside it: then it is no rest.
        let real = Vol { files: files("FAT32"), ..rest.clone() };
        assert_ne!(judge(&all(Disk { layout: Some(empty_gpt()), ..stick(3) }, real)), Verdict::Eligible);
        assert_ne!(judge(&all(stick(3), rest)), Verdict::Eligible);

        // The new table can count as another medium, and only for the drive that we have erased.
        let before = reading(&all(stick(3), vol(3)), false).drives[0].identity.hardware.clone();
        let mut after = reading(&all(Disk { changes: Some(2), ..stick(3) }, vol(3)), false);
        assert!(after.drives[0].identity.hardware != before);
        still_the_same(&mut after, &before);
        assert!(after.drives[0].identity.hardware == before);
        let mut other = reading(&all(Disk { changes: Some(2), arrived: Some(78), ..stick(3) }, vol(3)), false);
        still_the_same(&mut other, &before);
        assert!(other.drives[0].identity.hardware != before);

        // Ours replace it.
        let ours = [Entry { offset: PART_START, size: 8 * GB, kind: PART_KIND, uuid: UUID }];
        let table = partitions(&reserved, &ours).unwrap();
        assert!(has_all(&table, &ours) && !has_all(&reserved, &ours) && layout(&table).unwrap().parts.len() == 1);
        assert!(partitions(&gpt(), &ours).is_none(), "somebody else's");
        let made = empty_table(UUID, 16 * GB, 512).unwrap();
        assert_eq!((made.len(), only_reserved(&made), u64_at(&made, 24), u64_at(&made, 32)), (LAYOUT_START, Some(0), Some(17408), Some(16 * GB - 67 * 512)));
        assert!(has_all(&partitions(&made, &ours).unwrap(), &ours));
    }

    /// Windows knows no file system on the second one.
    #[test]
    fn a_stick_with_the_whole_installer() {
        const SECOND: &str = "1a1b2c3d-4e5f-4071-8293-a4b5c6d7e8f9";
        let entry = |offset, kind, uuid| Entry { offset, size: 4 * GB, kind, uuid };
        let table = partitions(&empty_gpt(), &[entry(PART_START, PART_KIND, UUID), entry(5 * GB, crate::rules::AREA_KIND, SECOND)]).unwrap();
        let second = Vol { name: "raw".into(), places: vec![], on: vec![(3, 5 * GB, 4 * GB)], files: Files::Nothing, closed: false };
        for volumes in [vec![vol(3)], vec![vol(3), second]] {
            let snapshot = Snapshot { disks: vec![Disk { layout: Some(table.clone()), ..stick(3) }], volumes: Some(volumes), used: Some(vec![]) };
            assert_eq!(judge(&snapshot), Verdict::Eligible);
            let now = reading(&snapshot, false);
            let parts: Vec<_> = now.drives[0].volumes.iter().filter_map(|v| v.part.as_ref()).map(|p| (p.number, p.offset, p.uuid.as_str())).collect();
            assert!(parts.len() == 2 && parts.contains(&(1, PART_START, UUID)) && parts.contains(&(2, 5 * GB, SECOND)), "{parts:?}");
        }
    }

    #[test]
    fn a_disk_image_counts_only_in_tests() {
        let image = Disk { about: Some(About { bus: BUS_IMAGE, ..About::default() }), removable: Some(false), below_usb: Some(false), ..stick(3) };
        let snapshot = all(image, vol(3));
        assert_ne!(judge(&snapshot), Verdict::Eligible);
        let facts = &reading(&snapshot, true).drives[0].facts;
        assert_eq!(verdict(facts, 0, true, Allowed::ExternalToo), Verdict::Eligible);
    }

    #[test]
    fn texts_and_marks_in_raw_bytes() {
        let mut bytes = vec![0; 40];
        bytes[10] = 1;
        bytes[12..16].copy_from_slice(&40_u32.to_le_bytes());
        bytes[28..32].copy_from_slice(&BUS_USB.to_le_bytes());
        bytes.extend(b"SanDisk \0");
        let found = about(&bytes).unwrap();
        assert_eq!((found.vendor.as_str(), found.model.as_str(), found.bus, found.removable), ("SanDisk", "", BUS_USB, true));
        assert_eq!(about(&bytes[..44]), None, "the text has no end");

        let mut sector = vec![0; 512];
        assert!(!is_bitlocker(&sector) && !is_bitlocker(&[]));
        sector[3..11].copy_from_slice(b"-FVE-FS-");
        assert!(is_bitlocker(&sector));
        assert_eq!(guid_at(&guid_bytes(UUID).unwrap(), 0).as_deref(), Some(UUID));
        assert_eq!(new_table(UUID).unwrap().len(), 24);
        assert!(new_table("0a1b").is_none() && one_partition(&gpt(), 0, 1, PART_KIND, UUID).is_none(), "not empty");
    }
}
