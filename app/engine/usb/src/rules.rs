//! Which drives may be used (07, 7.2), and the fixed numbers of 07, 5.2. Pure: facts in,
//! verdict out. The person can allow external hard drives and SSDs ([`Allowed`]). No other
//! setting and no build switch changes anything here.

use hackbook_types::Tri;
use serde::{Deserialize, Serialize};

use crate::drive::Facts;

pub const USB_MIN_BYTES: u64 = 3_500_000_000;
/// 256 GiB. Allows sticks that are sold as 256 GB and keeps most backup drives out.
pub const USB_MAX_BYTES: u64 = 274_877_906_944;
/// The partition starts here.
pub const PART_START: u64 = MIB;
/// 16 GiB
pub const PART_MAX: u64 = 17_179_869_184;
/// Room for later changes of the startup files.
pub const WRITE_HEADROOM: u64 = 268_435_456;
/// "Microsoft basic data". Windows gives drive letters only to this type.
pub(crate) const PART_KIND: &str = "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7";
pub(crate) const LABEL: &str = "MACSETUP";
/// The second partition, with the whole installer of macOS (HFS+). Windows gives no letter to this type, and so nobody
/// is asked to format it.
pub(crate) const AREA_KIND: &str = "48465300-0000-11aa-aa11-00306543ecac";
const MIB: u64 = 1 << 20;

/// Partition types that say something about a drive, as text in small letters. In macOS nobody asks for them.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) mod kinds {
    /// Partition types of Apple (GPT): encrypted Core Storage, and APFS.
    pub const CORE_STORAGE: &str = "53746f72-6167-11aa-aa11-00306543ecac";
    pub const APFS: &str = "7c3457ef-0000-11aa-aa11-00306543ecac";
    /// Partition types of Windows: its recovery tools, and disks that belong together.
    /// Windows may make this one by itself in a new table. No volume is ever on it, and it holds nothing of anybody.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub const WINDOWS_RESERVED: &str = "e3c9e316-0b5c-4db8-817d-f92df00215ae";
    pub const WINDOWS_RECOVERY: &str = "de94bba4-06d1-4d40-a16a-bfd50179d6ac";
    pub const WINDOWS_SHARED: [&str; 4] = [
        "5808c8aa-7e8f-42e0-85d2-e1e90434cfb3",
        "af9b60a0-1431-4f62-bc68-3311714a69ad",
        "e75caf8f-f680-4cee-afa3-b001e56efc2d",
        "0x42",
    ];
}

/// Which kinds of USB drives the person wants to see.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Allowed {
    /// Sticks up to [`USB_MAX_BYTES`].
    #[default]
    Sticks,
    /// Also external hard drives, SSDs and large sticks. They have to be connected by USB, and
    /// every other rule stays as it is.
    ExternalToo,
}

/// More likely to hold somebody's backup than a stick, so it always takes the tick and the word.
pub(crate) fn is_external(facts: &Facts) -> bool {
    facts.removable != Tri::Yes || facts.size.is_none_or(|size| size > USB_MAX_BYTES)
}

/// Which picture an external drive gets. Linux calls every USB drive a hard drive that doesn't say
/// what it is, so only a clear no counts, or its own name. A very large stick has no disks either.
pub(crate) fn is_ssd(facts: &Facts, name: &str) -> bool {
    let named = name.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| ["SSD", "PSSD", "NVME"].iter().any(|kind| word.eq_ignore_ascii_case(kind)));
    named || facts.spins == Tri::No || facts.removable == Tri::Yes
}

/// The space that a job needs on a drive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Room {
    /// For files on the first partition.
    pub files: u64,
    /// The second partition, for the whole installer of macOS. 0 without it.
    pub area: u64,
}

impl From<u64> for Room {
    fn from(files: u64) -> Self {
        Room { files, area: 0 }
    }
}

/// May this drive be used?
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    Eligible,
    /// Everything is fine, but we did not see it being plugged in.
    NeedsReplug,
    /// Shown with the reason. It can't be chosen.
    Blocked(Block),
    /// Only counted, never named.
    Hidden(Hide),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Block {
    TooSmall,
    TooLarge,
    ReadOnly,
    /// The sector size is not 512 bytes.
    Unsupported,
    Encrypted,
    /// A system, a backup, or a volume that shares its data with another drive.
    Important,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hide {
    NotADisk,
    InUse,
    NotUsb,
    /// An external hard drive or SSD.
    NotAStick,
    NoMedium,
    /// Something could not be found out, or two sources disagree.
    NotSure,
}

/// The tests of rule U2, in their order. `needed` is what this job writes, and `arrived`
/// says that we saw the stick being plugged in.
pub fn verdict(facts: &Facts, needed: impl Into<Room>, arrived: bool, allowed: Allowed) -> Verdict {
    first_failure(facts, needed.into(), allowed).unwrap_or(if arrived { Verdict::Eligible } else { Verdict::NeedsReplug })
}

fn first_failure(facts: &Facts, needed: Room, allowed: Allowed) -> Option<Verdict> {
    use Verdict::{Blocked, Hidden};
    let not_sure = Some(Hidden(Hide::NotSure));
    let want = |fact: Tri, good: Tri, bad: Verdict| match fact {
        Tri::Unknown => not_sure,
        fact if fact == good => None,
        _ => Some(bad),
    };
    // 1 to 5
    want(facts.whole_disk, Tri::Yes, Hidden(Hide::NotADisk))
        .or_else(|| want(facts.in_use, Tri::No, Hidden(Hide::InUse)))
        .or_else(|| want(facts.usb, Tri::Yes, Hidden(Hide::NotUsb)))
        .or_else(|| match (allowed, facts.removable) {
            (Allowed::ExternalToo, Tri::No) => None,
            _ => want(facts.removable, Tri::Yes, Hidden(Hide::NotAStick)),
        })
        .or_else(|| want(facts.has_medium, Tri::Yes, Hidden(Hide::NoMedium)))
        // 5 to 7
        .or_else(|| match facts.size {
            None => not_sure,
            Some(0) => Some(Hidden(Hide::NoMedium)),
            Some(size) if size < USB_MIN_BYTES || !has_room(size, needed) => Some(Blocked(Block::TooSmall)),
            Some(size) if size > USB_MAX_BYTES && allowed == Allowed::Sticks => Some(Blocked(Block::TooLarge)),
            Some(_) => None,
        })
        // 8 to 12
        .or_else(|| want(facts.read_only, Tri::No, Blocked(Block::ReadOnly)))
        .or_else(|| match facts.sector {
            None => not_sure,
            Some(512) => None,
            Some(_) => Some(Blocked(Block::Unsupported)),
        })
        .or_else(|| want(facts.encrypted, Tri::No, Blocked(Block::Encrypted)))
        .or_else(|| want(facts.important, Tri::No, Blocked(Block::Important)))
        .or_else(|| want(facts.shared, Tri::No, Blocked(Block::Important)))
}

/// The first partition on a disk of this size, always whole MiB. `area` is the size of the second one, right behind it.
pub fn partition_size(disk: u64, area: u64) -> u64 {
    (disk / MIB).saturating_sub(2).saturating_sub(area.div_ceil(MIB)).saturating_mul(MIB).min(PART_MAX)
}

fn has_room(disk: u64, needed: Room) -> bool {
    needed.files.checked_add(WRITE_HEADROOM).is_some_and(|all| partition_size(disk, needed.area) >= all)
}

/// The size in the form that is printed on the stick, for the text "You need ... or more".
pub fn smallest_stick(needed: impl Into<Room>) -> String {
    let Room { files, area } = needed.into();
    let least = files.saturating_add(area).saturating_add(WRITE_HEADROOM).saturating_add(3 * MIB).max(USB_MIN_BYTES);
    let fits = PRINTED.iter().find(|gb| gb.saturating_mul(GB / 100 * 88) >= least);
    fits.map_or_else(|| size_text(least), |gb| format!("{gb} GB"))
}

const GB: u64 = 1_000_000_000;
/// Real sticks hold up to 12 percent less than this.
const PRINTED: [u64; 9] = [1, 2, 4, 8, 16, 32, 64, 128, 256];

/// "32 GB" as on the stick, although it holds a little less.
pub fn size_text(bytes: u64) -> String {
    let printed = PRINTED.iter().find(|gb| (gb.saturating_mul(GB / 100 * 88)..=gb.saturating_mul(GB / 100 * 103)).contains(&bytes));
    match printed {
        Some(gb) if *gb < 1000 => format!("{gb} GB"),
        None if bytes < GB => format!("{} MB", bytes / 1_000_000),
        // 1 TB, 1.5 TB and 2 TB, as on the box.
        _ if bytes >= 995 * GB => {
            let tenths = bytes.saturating_add(50 * GB) / (100 * GB);
            if tenths % 10 == 0 { format!("{} TB", tenths / 10) } else { format!("{}.{} TB", tenths / 10, tenths % 10) }
        }
        _ => format!("{} GB", (bytes.saturating_add(GB / 2)) / GB),
    }
}

/// What the person has to do before a stick is erased (rule U6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Needed {
    /// Press "Erase and create".
    Press,
    /// Tick "I have saved everything I need from this stick", type the word, then press.
    TickAndType,
}

/// What the person must type. The app may translate it.
pub const ERASE_WORD: &str = "ERASE";

/// What is on a stick (rule U5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Contents {
    /// Every volume could be read and has no files.
    Empty,
    HasFiles,
    /// There may be files that this computer can't show.
    CannotRead,
    /// We made it, and it is complete.
    MadeByUs,
    /// We made it, and replacing its startup files was interrupted.
    HalfUpdated,
}

impl Contents {
    pub(crate) const fn before_erase(self, external: bool) -> Needed {
        match self {
            Contents::Empty if !external => Needed::Press,
            Contents::Empty | Contents::HasFiles | Contents::CannotRead | Contents::MadeByUs | Contents::HalfUpdated => {
                Needed::TickAndType
            }
        }
    }
}

/// The answer of the person fits what was needed.
pub(crate) fn is_enough(needed: Needed, ticked: bool, typed: &str) -> bool {
    match needed {
        Needed::Press => true,
        Needed::TickAndType => ticked && typed.trim().eq_ignore_ascii_case(ERASE_WORD),
    }
}
