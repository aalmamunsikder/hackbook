//! Makes an empty FAT32 file system. For Windows, which has no function for it: its own
//! format window stops at 32 GB and can't be told where the volume begins.
//!
//! Pure: it says which bytes go where, and the caller writes them. Everything that belongs to the file system is
//! written, so nothing of an older one can show through.

const SECTOR: u64 = 512;
/// Data begins at a whole MiB, which suits the memory in sticks.
const ALIGNED: u64 = 2048;
const LEAST_RESERVED: u64 = 32;
/// With fewer it would be FAT16.
const LEAST_CLUSTERS: u64 = 65_525;
const MOST_CLUSTERS: u64 = 0x0fff_fff5 - 2;
const END: u32 = 0x0fff_ffff;
pub(crate) const PIECE: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fat32 {
    sectors: u32,
    /// Sectors before the volume.
    before: u32,
    per_cluster: u8,
    reserved: u16,
    /// Sectors of one of the two tables.
    table: u32,
    clusters: u32,
    serial: u32,
    label: [u8; 11],
}

impl Fat32 {
    /// For a volume of `size` bytes that begins at `offset` on the drive. `None` if it is too small or too large, or if
    /// the label can't be written.
    pub fn new(offset: u64, size: u64, serial: u32, label: &str) -> Option<Self> {
        let mut name = [b' '; 11];
        let fits = label.len() <= name.len() && label.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        if !fits || label.is_empty() || offset % SECTOR != 0 || size % SECTOR != 0 {
            return None;
        }
        name.iter_mut().zip(label.bytes()).for_each(|(to, from)| *to = from);
        let sectors = size / SECTOR;
        // As Windows does it.
        let per_cluster: u8 = match size >> 30 {
            0..=7 => 8,
            8..=15 => 16,
            16..=31 => 32,
            _ => 64,
        };
        let each = u64::from(per_cluster);
        // For a few clusters more than there will be, because the tables need room too.
        let entries = sectors.checked_sub(LEAST_RESERVED)?.div_euclid(each).checked_add(2)?;
        let table = entries.checked_mul(4)?.div_ceil(SECTOR);
        let data = LEAST_RESERVED.checked_add(table.checked_mul(2)?)?.next_multiple_of(ALIGNED);
        let reserved = data.checked_sub(table.checked_mul(2)?)?;
        let clusters = sectors.checked_sub(data)?.div_euclid(each);
        if !(LEAST_CLUSTERS..=MOST_CLUSTERS).contains(&clusters) {
            return None;
        }
        Some(Fat32 {
            sectors: sectors.try_into().ok()?,
            before: (offset / SECTOR).try_into().ok()?,
            per_cluster,
            reserved: reserved.try_into().ok()?,
            table: table.try_into().ok()?,
            clusters: clusters.try_into().ok()?,
            serial,
            label: name,
        })
    }

    /// Gives all pieces to `write`, with their place from the beginning of the volume. The first sector is the last piece:
    /// until then no system sees a volume.
    pub fn write<E>(&self, mut write: impl FnMut(u64, &[u8]) -> Result<(), E>) -> Result<(), E> {
        let table = u64::from(self.table).saturating_mul(SECTOR);
        let first = u64::from(self.reserved).saturating_mul(SECTOR);
        let data = first.saturating_add(table.saturating_mul(2));
        let end = data.saturating_add(u64::from(self.per_cluster).saturating_mul(SECTOR));

        let zeros = vec![0_u8; PIECE];
        let mut at = 0;
        while at < end {
            let length = end.saturating_sub(at).min(PIECE as u64);
            write(at, zeros.get(..usize::try_from(length).unwrap_or(PIECE)).unwrap_or(&zeros))?;
            at = at.saturating_add(length);
        }
        // The kind of the drive, the mark of a clean volume, and the end of the main folder.
        let mut begin = Sector::new();
        begin.put(0, &0x0fff_fff8_u32.to_le_bytes());
        begin.put(4, &END.to_le_bytes());
        begin.put(8, &END.to_le_bytes());
        write(first, &begin.0)?;
        write(first.saturating_add(table), &begin.0)?;

        let mut folder = Sector::new();
        folder.put(0, &self.label);
        folder.put(11, &[0x08]);
        write(data, &folder.0)?;

        let (boot, info) = (self.boot(), self.info());
        write(7 * SECTOR, &info.0)?;
        write(6 * SECTOR, &boot.0)?;
        write(SECTOR, &info.0)?;
        write(0, &boot.0)
    }

    fn boot(&self) -> Sector {
        let mut s = Sector::new();
        s.put(0, &[0xeb, 0x58, 0x90]);
        s.put(3, b"MSDOS5.0");
        s.put(11, &512_u16.to_le_bytes());
        s.put(13, &[self.per_cluster]);
        s.put(14, &self.reserved.to_le_bytes());
        // Two tables on a drive that stays as it is.
        s.put(16, &[2]);
        s.put(21, &[0xf8]);
        s.put(24, &63_u16.to_le_bytes());
        s.put(26, &255_u16.to_le_bytes());
        s.put(28, &self.before.to_le_bytes());
        s.put(32, &self.sectors.to_le_bytes());
        s.put(36, &self.table.to_le_bytes());
        // The main folder, the free space and the second copy.
        s.put(44, &2_u32.to_le_bytes());
        s.put(48, &1_u16.to_le_bytes());
        s.put(50, &6_u16.to_le_bytes());
        s.put(64, &[0x80, 0, 0x29]);
        s.put(67, &self.serial.to_le_bytes());
        s.put(71, &self.label);
        s.put(82, b"FAT32   ");
        // An old firmware that starts this waits here, because there is nothing to start.
        s.put(90, &[0xf4, 0xeb, 0xfd]);
        s.sign()
    }

    fn info(&self) -> Sector {
        let mut s = Sector::new();
        s.put(0, b"RRaA");
        s.put(484, b"rrAa");
        // The main folder has the first cluster.
        s.put(488, &self.clusters.saturating_sub(1).to_le_bytes());
        s.put(492, &3_u32.to_le_bytes());
        s.sign()
    }
}

struct Sector([u8; SECTOR as usize]);

impl Sector {
    fn new() -> Self {
        Sector([0; SECTOR as usize])
    }

    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.0.iter_mut().skip(at).zip(bytes).for_each(|(to, from)| *to = *from);
    }

    fn sign(mut self) -> Self {
        self.put(510, &[0x55, 0xaa]);
        self
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::fs::{self, File};
    use std::io::{Seek, SeekFrom, Write};

    use super::*;
    use crate::rules::{partition_size, PART_START};

    /// The checking program of Linux finds nothing wrong, also if something else was there before.
    #[test]
    fn the_system_accepts_it() {
        let Some(program) = ["/usr/sbin/fsck.fat", "/sbin/fsck.fat"].into_iter().find(|p| fs::metadata(p).is_ok()) else { return };
        let gib = 1_u64 << 30;
        for size in [300 << 20, partition_size(3_500_000_000, 0), partition_size(8_000_000_000, 0), 8 * gib, 16 * gib, 40 * gib] {
            let place = std::env::temp_dir().join(format!("hackbook-fat32-{}-{size}", std::process::id()));
            let mut file = File::create(&place).unwrap();
            // It stays almost empty on the disk.
            file.set_len(size).unwrap();
            file.write_all(&vec![0xa5; 3 << 20]).unwrap();
            let fat = Fat32::new(PART_START, size, 0x1234_abcd, "MACSETUP").unwrap();
            let mut last = u64::MAX;
            fat.write(|at, bytes| {
                last = at;
                file.seek(SeekFrom::Start(at))?;
                file.write_all(bytes)
            })
            .unwrap();
            drop(file);
            let said = std::process::Command::new(program).args(["-n", "-v"]).arg(&place).output().unwrap();
            fs::remove_file(&place).unwrap();
            let text = String::from_utf8_lossy(&said.stdout).into_owned();
            assert!(said.status.success(), "{size}: {text}");
            assert!(text.contains("32 bit entries"), "{text}");
            assert_eq!(last, 0, "the first sector comes last");
        }
    }

    #[test]
    fn data_begins_at_a_whole_mib_and_the_tables_are_long_enough() {
        for size in [300 << 20, 3_492_806_656, 7_998_537_728, 17_179_869_184_u64] {
            let fat = Fat32::new(PART_START, size, 1, "MACSETUP").unwrap();
            let data = u64::from(fat.reserved) + 2 * u64::from(fat.table);
            assert_eq!(data % ALIGNED, 0);
            assert!(fat.reserved >= 32);
            assert!(u64::from(fat.table) * 128 >= u64::from(fat.clusters) + 2);
            assert!(data + u64::from(fat.clusters) * u64::from(fat.per_cluster) <= size / 512);
        }
    }

    #[test]
    fn what_can_not_work_is_refused() {
        assert_eq!(Fat32::new(PART_START, 100 << 20, 1, "MACSETUP"), None, "too small");
        assert_eq!(Fat32::new(PART_START, 3 << 40, 1, "MACSETUP"), None, "too large");
        assert_eq!(Fat32::new(PART_START, (300 << 20) + 1, 1, "MACSETUP"), None);
        for label in ["", "mac", "TOO LONG LABEL", "A/B"] {
            assert_eq!(Fat32::new(PART_START, 300 << 20, 1, label), None, "{label}");
        }
    }
}
