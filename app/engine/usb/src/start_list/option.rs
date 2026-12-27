//! One entry of the start list, as the firmware keeps it: `EFI_LOAD_OPTION` of the UEFI specification, 3.1.3.

/// The program that such an entry starts. It works beside other systems, because it needs no file of theirs.
const PROGRAM: &str = r"\EFI\OC\OpenCore.efi";
/// The name that the BIOS shows. Plain letters, because some show nothing else.
pub(super) const NAME: &str = "macOS (OpenCore)";
/// The entry is in use.
const ACTIVE: u32 = 1;
const END: [u8; 4] = [0x7f, 0xff, 4, 0];

/// Where a partition is. `start` and `size` count in blocks of the drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    pub number: u32,
    pub start: u64,
    pub size: u64,
    /// As on the drive: the first three groups are turned around.
    pub guid: [u8; 16],
}

/// What we understand of an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub active: bool,
    pub name: String,
    pub guid: Option<[u8; 16]>,
    pub program: Option<String>,
}

impl Entry {
    pub fn starts(&self, part: &Part) -> bool {
        self.active && self.guid == Some(part.guid) && self.starts_ours()
    }

    /// It starts OpenCore from the partition with this name, whoever has made it.
    pub fn starts_from(&self, id: &str) -> bool {
        self.active && self.starts_ours() && self.guid.is_some_and(|guid| super::guid_text(&guid) == id)
    }

    fn starts_ours(&self) -> bool {
        self.program.as_deref().is_some_and(|program| program.eq_ignore_ascii_case(PROGRAM))
    }

    /// One that Hackbook has made.
    pub fn is_ours(&self) -> bool {
        self.name == NAME && self.starts_ours()
    }
}

fn text(words: &str) -> Vec<u8> {
    words.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn node(kind: u8, sub: u8, inside: &[u8]) -> Vec<u8> {
    let length = u16::try_from(inside.len() + 4).unwrap_or(u16::MAX).to_le_bytes();
    [&[kind, sub], &length[..], inside].concat()
}

/// The entry that starts OpenCore from this partition.
pub(super) fn write(part: &Part) -> Vec<u8> {
    let drive = [&part.number.to_le_bytes()[..], &part.start.to_le_bytes(), &part.size.to_le_bytes(), &part.guid, &[2, 2]].concat();
    let path = [node(4, 1, &drive), node(4, 4, &text(PROGRAM)), END.to_vec()].concat();
    let length = u16::try_from(path.len()).unwrap_or(u16::MAX).to_le_bytes();
    [&ACTIVE.to_le_bytes()[..], &length, &text(NAME), &path].concat()
}

/// `None` if it does not have the form of an entry.
pub(super) fn read(bytes: &[u8]) -> Option<Entry> {
    let active = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) & ACTIVE != 0;
    let length = usize::from(u16::from_le_bytes(bytes.get(4..6)?.try_into().ok()?));
    let units: Vec<u16> = bytes.get(6..)?.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).take_while(|unit| *unit != 0).collect();
    let from = 6 + (units.len() + 1) * 2;
    let mut path = bytes.get(from..from.checked_add(length)?)?;
    let mut entry = Entry { active, name: String::from_utf16_lossy(&units), guid: None, program: None };
    while let [kind, sub, low, high, ..] = *path {
        let inside = path.get(4..usize::from(u16::from_le_bytes([low, high])))?;
        match (kind, sub) {
            // Only GPT: the signature is the name of the partition.
            (4, 1) if inside.len() == 38 && inside[37] == 2 => entry.guid = inside[20..36].try_into().ok(),
            (4, 4) => {
                let units: Vec<u16> = inside.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).take_while(|unit| *unit != 0).collect();
                entry.program = Some(String::from_utf16_lossy(&units));
            }
            (0x7f, _) => break,
            _ => {}
        }
        path = &path[inside.len() + 4..];
    }
    Some(entry)
}
