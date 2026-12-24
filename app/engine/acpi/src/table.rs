//! ACPI tables as the firmware gives them: headers, checksums and first checks (06, R0).

use std::collections::HashSet;
use std::fmt;

use hackbook_types::Tri;

/// Length of the header that every table starts with.
pub const HEADER: usize = 36;
const MAX_TABLE: usize = 8 << 20;
const MAX_TOTAL: usize = 16 << 20;
const MAX_TABLES: usize = 512;

/// The OEM id in the header of every table that we write.
pub const OUR_OEM_ID: [u8; 6] = *b"HACKBK";
/// Our id in the "creator" field.
pub const OUR_CREATOR_ID: [u8; 4] = *b"HKBK";

/// Makers of tables that are added by OpenCore builds: Acidanthera's samples,
/// Dortania's samples, SSDTTime, OpCore Simplify and this app. This is the one
/// shared list (00, B09). It can never be complete, so a miss proves nothing.
pub const KNOWN_TABLE_MAKERS: [&str; 5] = ["ACDT", "DRTNIA", "CORP", "ZPSS", "HACKBK"];

/// Names that well-known patches put in place of firmware names.
pub(crate) const PATCHED_NAMES: [[u8; 4]; 6] = [*b"XOSI", *b"XPRW", *b"XSTA", *b"XCRS", *b"XNLF", *b"XQBI"];

/// One table with its header. The bytes identify this PC, so they never print.
#[derive(Clone, PartialEq, Eq)]
pub struct RawTable(pub Vec<u8>);

impl fmt::Debug for RawTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RawTable({} bytes)", self.0.len())
    }
}

/// Where the tables came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableSource {
    /// Read from this PC just now.
    LivePc,
    /// A folder that the user chose. `same_pc` is the result of comparing its report
    /// (board, BIOS version, processor) with the hardware profile.
    ImportedFolder { same_pc: Tri },
}

/// A checked table. `bytes` is exactly as long as the header says.
#[derive(Clone)]
pub(crate) struct Table {
    pub signature: [u8; 4],
    pub oem_id: [u8; 6],
    pub oem_table_id: [u8; 8],
    pub bytes: Vec<u8>,
}

impl Table {
    /// The table contains AML code.
    pub fn has_code(&self) -> bool {
        [b"DSDT", b"SSDT", b"PSDT"].contains(&&self.signature)
    }

    pub fn read(bytes: &[u8]) -> Option<Table> {
        let length = u32::from_le_bytes(array(bytes, 4)?) as usize;
        let ok = bytes.len() >= HEADER && (HEADER..=MAX_TABLE).contains(&length);
        let bytes = if ok { bytes.get(..length)?.to_vec() } else { return None };
        Some(Table {
            signature: array(&bytes, 0)?,
            oem_id: array(&bytes, 10)?,
            oem_table_id: array(&bytes, 16)?,
            bytes,
        })
    }

    pub fn checksum_ok(&self) -> bool {
        checksum(&self.bytes) == 0
    }
}

/// `N` bytes at a place, or `None` past the end.
pub(crate) fn array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

/// The sum of all bytes. 0 in a correct table.
pub(crate) fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| sum.wrapping_add(*byte))
}

/// Why no rule can use these tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum LoadError {
    #[error("a table is cut off or has an impossible length")]
    Damaged,
    #[error("the main table is missing")]
    NoDsdt,
    #[error("there is more than one main table")]
    SeveralDsdts,
    #[error("the main table has a wrong checksum")]
    BadChecksum,
    #[error("the tables are too large or too many")]
    TooLarge,
}

pub(crate) struct Loaded {
    /// The DSDT first, then the others in firmware order.
    pub tables: Vec<Table>,
    pub bad_checksums: bool,
}

/// R0.1 to R0.3.
pub(crate) fn load(raw: &[RawTable], source: TableSource) -> Result<Loaded, LoadError> {
    let total = raw.iter().fold(0usize, |sum, table| sum.saturating_add(table.0.len()));
    if raw.len() > MAX_TABLES || total > MAX_TOTAL {
        return Err(LoadError::TooLarge);
    }
    let mut tables: Vec<Table> = Vec::new();
    let mut seen: HashSet<&[u8]> = HashSet::new();
    for RawTable(bytes) in raw {
        // FACS and RSDP have no normal header and OpenCore does not patch them. MSDM
        // and SLIC hold Windows licence data, which we do not even look at.
        if matches!(bytes.get(..4), Some(b"FACS" | b"RSD " | b"MSDM" | b"SLIC")) {
            continue;
        }
        match Table::read(bytes) {
            // The same table twice comes from the way it was read, not from the firmware.
            Some(table) if !seen.insert(bytes.get(..table.bytes.len()).unwrap_or(bytes)) => {}
            Some(table) => tables.push(table),
            None => return Err(LoadError::Damaged),
        }
    }
    let is_dsdt = |table: &Table| table.signature == *b"DSDT";
    match tables.iter().filter(|table| is_dsdt(table)).count() {
        0 => return Err(LoadError::NoDsdt),
        1 => tables.sort_by_key(|table| !is_dsdt(table)),
        _ => return Err(LoadError::SeveralDsdts),
    }
    let bad = |table: &Table| table.has_code() && !table.checksum_ok();
    if source != TableSource::LivePc && tables.first().is_some_and(bad) {
        return Err(LoadError::BadChecksum);
    }
    Ok(Loaded { bad_checksums: tables.iter().any(bad), tables })
}

/// The table was made for OpenCore, by us or by somebody else.
pub(crate) fn has_known_maker(table: &Table) -> bool {
    let end = table.oem_id.iter().rposition(|b| !matches!(b, 0 | b' ')).map_or(0, |last| last + 1);
    let maker = table.oem_id.get(..end).unwrap_or_default();
    KNOWN_TABLE_MAKERS.iter().any(|known| known.as_bytes() == maker)
}

/// (processor id, enabled) for each entry of the MADT, in order.
pub(crate) fn madt_processors(table: &Table) -> Vec<(u32, bool)> {
    let bytes = &table.bytes;
    let (mut found, mut at) = (Vec::new(), HEADER + 8);
    while let Some([kind, length]) = array::<2>(bytes, at) {
        let Some(entry) = bytes.get(at..at + usize::from(length)).filter(|e| e.len() >= 2) else { break };
        let word = |at| array(entry, at).map(u32::from_le_bytes);
        let processor = match kind {
            0 => entry.get(2).map(|id| u32::from(*id)).zip(word(4)),
            9 => word(12).zip(word(8)),
            _ => None,
        };
        found.extend(processor.map(|(id, flags)| (id, flags & 1 == 1)));
        at += usize::from(length);
    }
    found
}
