//! The answers of Windows that come as bytes. Pure functions. What is private in the bytes
//! (serial numbers, the id of the PC, of its drives and their partitions) is never taken out.
//!
//! `system` checks the places of the fields against `windows-sys` when it is compiled.

/// What the firmware says about the PC (SMBIOS), as the maker wrote it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub bios_vendor: Option<String>,
    pub bios_version: Option<String>,
    pub bios_date: Option<String>,
    pub system_manufacturer: Option<String>,
    pub system_model: Option<String>,
    pub system_family: Option<String>,
    pub board_manufacturer: Option<String>,
    pub board_model: Option<String>,
    pub chassis: Option<u8>,
    /// Real cores of all processors that are switched on in the firmware.
    pub cores: Option<u16>,
    pub threads: Option<u16>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

pub(super) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

pub(super) fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

/// `RawSMBIOSData`: 8 bytes about itself, then the table. Damaged tables give what was good
/// until there. Of the fields with serial numbers, not even the place is known here.
pub fn names(bytes: &[u8]) -> Names {
    let mut names = Names::default();
    let length = u32_at(bytes, 4).and_then(|length| usize::try_from(length).ok()).unwrap_or(0);
    let mut rest = bytes.get(8..).unwrap_or_default();
    rest = rest.get(..length).unwrap_or(rest);
    let (mut board_seen, mut system_seen, mut bios_seen) = (false, false, false);
    let (mut cores, mut threads) = (Some(0_u16), Some(0_u16));
    let mut sockets = 0;
    while let [kind, length, ..] = *rest {
        let length = usize::from(length);
        let (Some(fields), Some(after)) = (rest.get(..length).filter(|_| length >= 4), rest.get(length..)) else {
            break;
        };
        // The texts end with two zeros. Without any text, there are only the two zeros.
        let Some(end) = after.windows(2).position(|pair| pair == [0, 0]) else {
            break;
        };
        let texts = after.get(..end).unwrap_or_default();
        let text = |at: usize| {
            let number = usize::from(*fields.get(at)?);
            let text = texts.split(|byte| *byte == 0).nth(number.checked_sub(1)?)?;
            Some(String::from_utf8_lossy(text).trim().to_owned()).filter(|text| !text.is_empty())
        };
        match kind {
            0 if !bios_seen => {
                bios_seen = true;
                (names.bios_vendor, names.bios_version, names.bios_date) = (text(4), text(5), text(8));
            }
            1 if !system_seen => {
                system_seen = true;
                (names.system_manufacturer, names.system_model, names.system_family) = (text(4), text(5), text(0x1a));
            }
            // Servers and laptops can have several. The first one is the main board.
            2 if !board_seen => {
                board_seen = true;
                (names.board_manufacturer, names.board_model) = (text(4), text(5));
            }
            3 if names.chassis.is_none() => names.chassis = fields.get(5).copied(),
            // A processor (3) that is there (bit 6) and works (1).
            4 if fields.get(5) == Some(&3) && fields.get(0x18).is_some_and(|status| status & 0x47 == 0x41) => {
                sockets += 1;
                // 255 in the old field means that the number is in the new one. 0 means unknown.
                let count = |old: usize, new: usize| match fields.get(old).copied()? {
                    0 => None,
                    255 => u16_at(fields, new).filter(|count| (255..0xffff).contains(count)),
                    count => Some(u16::from(count)),
                };
                let add = |sum: Option<u16>, more: Option<u16>| sum?.checked_add(more?);
                (cores, threads) = (add(cores, count(0x24, 0x2c)), add(threads, count(0x25, 0x2e)));
            }
            127 => break,
            _ => {}
        }
        rest = after.get(end + 2..).unwrap_or_default();
    }
    if sockets > 0 {
        (names.cores, names.threads) = (cores, threads);
    }
    names
}

/// The processors that Windows uses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cores {
    pub packages: u16,
    /// One entry for each real core. A higher number is a faster kind.
    pub efficiency: Vec<u8>,
    pub threads: u16,
}

/// `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX`, all of them. `None` if the list is damaged:
/// a wrong number of cores stops macOS on AMD.
pub fn cores(bytes: &[u8]) -> Option<Cores> {
    let mut found = Cores::default();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (kind, size) = (u32_at(rest, 0)?, usize::try_from(u32_at(rest, 4)?).ok()?);
        let entry = rest.get(..size).filter(|_| size >= 8)?;
        match kind {
            // A core, with one bit for each thread. Groups have up to 64 threads each.
            0 => {
                found.efficiency.push(*entry.get(9)?);
                for group in 0..usize::from(u16_at(entry, 30)?) {
                    let threads = u64_at(entry, group.checked_mul(16)?.checked_add(32)?)?.count_ones();
                    found.threads = found.threads.checked_add(u16::try_from(threads).ok()?)?;
                }
            }
            3 => found.packages = found.packages.checked_add(1)?,
            _ => {}
        }
        rest = rest.get(size..)?;
    }
    (!found.efficiency.is_empty()).then_some(found)
}

/// One partition. Its name and its own id are left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Partition {
    /// `c12a7328-...`, or `0x7` on a drive with the old kind of table.
    pub kind: String,
    /// The old kind of start from here.
    pub is_active: bool,
    pub bytes: u64,
}

pub const LAYOUT_START: usize = 48;
pub const LAYOUT_ENTRY: usize = 144;

/// `DRIVE_LAYOUT_INFORMATION_EX`. `None` if it is cut off.
pub fn partitions(bytes: &[u8]) -> Option<Vec<Partition>> {
    let count = usize::try_from(u32_at(bytes, 4)?).ok()?;
    let entries = bytes.get(LAYOUT_START..).unwrap_or_default().chunks_exact(LAYOUT_ENTRY);
    if entries.len() < count {
        return None;
    }
    let read = |entry: &[u8]| {
        let (kind, is_active) = match u32_at(entry, 0)? {
            0 => (format!("0x{:x}", entry.get(32)?), *entry.get(33)? != 0),
            1 => (guid(entry.get(32..48)?)?, false),
            _ => return None,
        };
        Some(Partition { kind, is_active, bytes: u64_at(entry, 16)? })
    };
    let all: Option<Vec<Partition>> = entries.take(count).map(read).collect();
    // Unused lines of the old table, and those that only hold other partitions.
    let none = ["0x0", "0x5", "0xf", "0x85", "00000000-0000-0000-0000-000000000000"];
    Some(all?.into_iter().filter(|part| !none.contains(&part.kind.as_str())).collect())
}

/// `VOLUME_DISK_EXTENTS`: the numbers of the drives that a volume lies on.
pub fn disks_of_volume(bytes: &[u8]) -> Option<Vec<u32>> {
    let count = usize::try_from(u32_at(bytes, 0)?).ok()?;
    let entries = bytes.get(8..).unwrap_or_default().chunks_exact(24);
    let numbers: Vec<u32> = entries.take(count).filter_map(|entry| u32_at(entry, 0)).collect();
    (count > 0 && numbers.len() == count).then_some(numbers)
}

/// How a drive is connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Descriptor {
    /// `STORAGE_BUS_TYPE`
    pub bus: Option<u32>,
    pub media_comes_out: Option<bool>,
}

/// Only so much of `STORAGE_DEVICE_DESCRIPTOR` may be asked for. The texts with the serial number
/// of the drive come after it.
pub const DESCRIPTOR_LENGTH: usize = 36;

pub fn descriptor(bytes: &[u8]) -> Descriptor {
    let whole = bytes.len() >= 32;
    Descriptor {
        bus: u32_at(bytes, 28),
        media_comes_out: bytes.get(10).filter(|_| whole).map(|value| *value != 0),
    }
}

/// `MEM_DES` and `MEM_LARGE_DES`: a range of memory that a device has. Only its size and
/// whether it lies above 4 GB are kept.
pub fn memory_window(bytes: &[u8]) -> Option<super::MemoryWindow> {
    let (start, end) = (u64_at(bytes, 8)?, u64_at(bytes, 16)?);
    let size = end.checked_sub(start).filter(|size| *size > 0)?.checked_add(1)?;
    Some(super::MemoryWindow { bytes: size, above_4g: end > u64::from(u32::MAX) })
}

/// The text form in lower case, without brackets.
pub fn guid(bytes: &[u8]) -> Option<String> {
    let (a, b, c) = (u32_at(bytes, 0)?, u16_at(bytes, 4)?, u16_at(bytes, 6)?);
    let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    Some(format!("{a:08x}-{b:04x}-{c:04x}-{}-{}", hex(bytes.get(8..10)?), hex(bytes.get(10..16)?)))
}

/// Texts of Windows: each ends with a zero, and the list with another one.
pub fn texts(bytes: &[u8]) -> Vec<String> {
    let units: Vec<u16> = bytes.chunks_exact(2).filter_map(|pair| pair.try_into().ok()).map(u16::from_le_bytes).collect();
    units.split(|unit| *unit == 0).filter(|text| !text.is_empty()).map(String::from_utf16_lossy).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: u8, fields: &[u8], texts: &[&str]) -> Vec<u8> {
        let mut bytes = vec![kind, 4 + fields.len() as u8, 1, 0];
        bytes.extend(fields);
        for text in texts {
            bytes.extend(text.bytes().chain([0]));
        }
        bytes.extend(if texts.is_empty() { &[0, 0][..] } else { &[0][..] });
        bytes
    }

    fn table(entries: &[Vec<u8>]) -> Vec<u8> {
        let all = entries.concat();
        [&[0, 3, 2, 0][..], &(all.len() as u32).to_le_bytes(), &all].concat()
    }

    fn system() -> Vec<u8> {
        // Texts 3 and 5 are private: the serial number and the asset tag.
        let mut fields = [0u8; 23];
        (fields[0], fields[1], fields[3], fields[22]) = (1, 2, 3, 4);
        fields[4..20].copy_from_slice(b"SECRET-UUID-0123");
        entry(1, &fields, &["Example Inc.", "Example 15", "SECRET-SERIAL", "Family", "SECRET-TAG"])
    }

    fn processor(status: u8, enabled: u8, threads: u8, wide: [u16; 2]) -> Vec<u8> {
        let mut fields = [0u8; 44];
        (fields[1], fields[0x14], fields[0x1f], fields[0x20], fields[0x21]) = (3, status, 16, enabled, threads);
        fields[0x28..0x2a].copy_from_slice(&wide[0].to_le_bytes());
        fields[0x2a..0x2c].copy_from_slice(&wide[1].to_le_bytes());
        entry(4, &fields, &["Socket"])
    }

    #[test]
    fn names_without_serial_numbers() {
        let bios = entry(0, &[1, 2, 0, 0, 3], &["Example BIOS", "F1", "03/04/2021"]);
        let board = entry(2, &[1, 2, 0, 3], &["Example Boards", "B550", "SECRET-SERIAL"]);
        let second = entry(2, &[1, 2], &["Other", "Riser"]);
        let found = names(&table(&[bios, system(), board, second, entry(3, &[0, 0x8a], &[]), processor(0x41, 6, 12, [0; 2]), entry(127, &[], &[])]));
        let text = |name: &str| Some(name.to_owned());
        assert_eq!(found, Names {
            bios_vendor: text("Example BIOS"),
            bios_version: text("F1"),
            bios_date: text("03/04/2021"),
            system_manufacturer: text("Example Inc."),
            system_model: text("Example 15"),
            system_family: text("Family"),
            board_manufacturer: text("Example Boards"),
            board_model: text("B550"),
            chassis: Some(0x8a),
            cores: Some(6),
            threads: Some(12),
        });
        assert!(!format!("{found:?}").contains("SECRET"));
    }

    #[test]
    fn processors_of_the_firmware() {
        let count = |all: &[Vec<u8>]| {
            let names = names(&table(all));
            (names.cores, names.threads)
        };
        // Two sockets, and an empty one.
        assert_eq!(count(&[processor(0x41, 8, 16, [0; 2]), processor(0x41, 8, 16, [0; 2]), processor(0, 8, 16, [0; 2])]), (Some(16), Some(32)));
        assert_eq!(count(&[processor(0x41, 255, 255, [256, 512])]), (Some(256), Some(512)));
        // One of them does not say: then the sum is unknown too.
        assert_eq!(count(&[processor(0x41, 0, 16, [0; 2]), processor(0x41, 8, 16, [0; 2])]), (None, Some(32)));
        assert_eq!(count(&[system()]), (None, None));
    }

    #[test]
    fn damaged_tables_do_not_crash() {
        let good = table(&[system(), entry(3, &[0, 3], &[])]);
        for end in 0..good.len() {
            let _ = names(good.get(..end).unwrap());
        }
        assert_eq!(names(&table(&[vec![1, 0, 0, 0, 0, 0]])), Names::default());
        assert_eq!(names(&table(&[vec![1, 200, 0, 0]])), Names::default());
    }

    pub(crate) fn core(class: u8, masks: &[u64]) -> Vec<u8> {
        let mut bytes = vec![0u8; 32];
        bytes[4] = 32 + 16 * masks.len() as u8;
        (bytes[9], bytes[30]) = (class, masks.len() as u8);
        masks.iter().for_each(|mask| bytes.extend(mask.to_le_bytes().into_iter().chain([0; 8])));
        bytes
    }

    #[test]
    fn cores_are_not_threads() {
        let mut package = core(0, &[0xff]);
        package[0] = 3;
        let all = [core(1, &[0b11]), core(1, &[0b1100]), core(0, &[0b10000]), package].concat();
        assert_eq!(cores(&all), Some(Cores { packages: 1, efficiency: vec![1, 1, 0], threads: 5 }));
        for bad in [&all[..all.len() - 1], &all[..7], &[0; 8], &[]] {
            assert_eq!(cores(bad), None);
        }
    }

    #[test]
    fn partitions_without_their_names() {
        let line = |style: u8, start: &[u8], bytes: u64| {
            let mut line = vec![0u8; LAYOUT_ENTRY];
            line[0] = style;
            line[16..24].copy_from_slice(&bytes.to_le_bytes());
            line[32..32 + start.len()].copy_from_slice(start);
            line[80..96].copy_from_slice(b"S\0E\0C\0R\0E\0T\0N\0A\0");
            line
        };
        let layout = |style: u8, lines: &[Vec<u8>]| {
            let mut head = vec![0u8; LAYOUT_START];
            (head[0], head[4]) = (style, lines.len() as u8);
            [head, lines.concat()].concat()
        };
        let efi = [0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b];
        let new = partitions(&layout(1, &[line(1, &efi, 1 << 20)])).unwrap();
        assert_eq!(new, [Partition { kind: "c12a7328-f81f-11d2-ba4b-00a0c93ec93b".into(), is_active: false, bytes: 1 << 20 }]);
        let old = partitions(&layout(0, &[line(0, &[7, 1], 5), line(0, &[15, 0], 9), line(0, &[0, 0], 0)])).unwrap();
        assert_eq!(old, [Partition { kind: "0x7".into(), is_active: true, bytes: 5 }]);
        // Three were promised, but only one came.
        let mut cut = layout(1, &[line(1, &efi, 1)]);
        cut[4] = 3;
        assert_eq!(partitions(&cut), None);
        assert_eq!(partitions(&[]), None);
        assert_eq!(partitions(&layout(2, &[])), Some(vec![]));
    }

    #[test]
    fn drives_of_a_volume() {
        let volume = |count: u8, disks: &[u8]| {
            let mut bytes = vec![count, 0, 0, 0, 0, 0, 0, 0];
            disks.iter().for_each(|disk| bytes.extend([&[*disk][..], &[0; 23]].concat()));
            bytes
        };
        assert_eq!(disks_of_volume(&volume(2, &[1, 3])), Some(vec![1, 3]));
        assert_eq!(disks_of_volume(&volume(2, &[1])), None);
        assert_eq!(disks_of_volume(&volume(0, &[])), None);
        assert_eq!(disks_of_volume(&[1]), None);
    }

    #[test]
    fn a_drive_tells_how_it_is_connected() {
        let mut bytes = [0u8; DESCRIPTOR_LENGTH];
        (bytes[10], bytes[28]) = (1, 7);
        assert_eq!(descriptor(&bytes), Descriptor { bus: Some(7), media_comes_out: Some(true) });
        // Only the first two numbers came.
        assert_eq!(descriptor(&bytes[..8]), Descriptor::default());
        assert_eq!(descriptor(&bytes[..12]), Descriptor::default());
    }

    #[test]
    fn memory_of_a_card() {
        let window = |start: u64, end: u64| memory_window(&[[0; 8], start.to_le_bytes(), end.to_le_bytes()].concat());
        let expected = |bytes, above_4g| Some(crate::windows::MemoryWindow { bytes, above_4g });
        assert_eq!(window(0x40_0000_0000, 0x41_ffff_ffff), expected(8 << 30, true));
        assert_eq!(window(0xa000_0000, 0xafff_ffff), expected(256 << 20, false));
        assert_eq!(window(0, 0), None);
        assert_eq!(window(5, 4), None);
        assert_eq!(memory_window(&[0; 20]), None);
    }

    #[test]
    fn lists_of_texts() {
        let bytes: Vec<u8> = "PCI\\A\0PCI\\é\0\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(texts(&bytes), ["PCI\\A", "PCI\\é"]);
        assert_eq!(texts(&[]), Vec::<String>::new());
        assert_eq!(guid(&[1, 2, 3]), None);
    }
}
