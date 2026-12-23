//! Where the ACPI tables of the PC come from. They need administrator rights on Linux.
//! This crate never asks for rights: the app brings the tables, or a folder with a copy.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::{fmt, io};

use hackbook_acpi::{RawTable, TableSource};
use hackbook_build::{Host, Kind, RealHost};
use hackbook_types::Tri;

/// The same limits as in `hackbook-acpi`, so that a wrong folder does not fill the memory.
const TABLE_MAX: u64 = 8 << 20;
const TOTAL_MAX: usize = 16 << 20;
const TABLES_MAX: usize = 512;
/// The licence of Windows (first two), the maker's picture and the log of the security
/// chip. We need none of them, so only their first four bytes are ever read.
const NOT_READ: [&[u8]; 4] = [b"MSDM", b"SLIC", b"BGRT", b"TPM2"];
/// The tables that the plan looks into. A copy without one of them could look complete.
const IMPORTANT: [&str; 4] = ["DSDT", "SSDT", "PSDT", "APIC"];
/// Of files that programs save tables in.
const ENDINGS: [&str; 3] = ["aml", "dat", "bin"];
/// Every table starts with this many bytes about itself.
const HEADER: usize = 36;

/// Every table of one PC, in the order of the firmware.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcTables {
    pub tables: Vec<RawTable>,
    pub source: TableSource,
}

/// The kind and the number in the name of a file, such as `SSDT 2` for `ssdt2.dat`. The rest
/// of the name could be anything, also something private, so it is not kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableName {
    kind: &'static str,
    number: Option<u32>,
}

impl TableName {
    /// `None` if this is not the name of one of the important tables. `stem` has no ending.
    fn of(stem: &str) -> Option<TableName> {
        let same = |kind: &&str| stem.get(..kind.len()).is_some_and(|start| start.eq_ignore_ascii_case(kind));
        let kind = IMPORTANT.into_iter().find(same)?;
        let rest = stem.get(kind.len()..)?;
        if rest.starts_with(|c: char| c.is_alphabetic()) {
            return None;
        }
        let digits = rest.trim_start_matches(['-', '_', ' ']);
        let digits = digits.split(|c: char| !c.is_ascii_digit()).next();
        Some(TableName { kind, number: digits.and_then(|digits| digits.parse().ok()) })
    }
}

impl fmt::Display for TableName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.number {
            Some(number) => write!(f, "{} {number}", self.kind),
            None => f.write_str(self.kind),
        }
    }
}

/// Why there are no tables. Never contains a path or the whole name of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TablesError {
    /// Nobody has read them yet.
    #[error("the ACPI tables of this PC were not read")]
    NotRead,
    #[error("reading the ACPI tables needs administrator rights")]
    NeedsRights,
    #[error("the folder is not there")]
    NoFolder,
    #[error("the folder has no ACPI tables")]
    Empty,
    #[error("the files are too many or too large for ACPI tables")]
    TooLarge,
    /// Of a copy that the user chose. `None`: a file that is not named like one of the
    /// important tables, but could be one.
    #[error("a file is damaged or can't be read: {}", .0.map_or_else(|| "name not known".into(), |name| name.to_string()))]
    BadFile(Option<TableName>),
    #[error("the ACPI tables could not be read: {0}")]
    Disk(io::ErrorKind),
    #[error("cancelled")]
    Cancelled,
}

/// Gives the tables. An implementation may use a helper that the user has allowed.
pub trait AcpiTables {
    /// `stopped` is asked between the files. After a yes, the answer is
    /// [`TablesError::Cancelled`].
    fn read(&self, stopped: &dyn Fn() -> bool) -> Result<PcTables, TablesError>;
}

/// Tables that the app has read already.
impl AcpiTables for PcTables {
    fn read(&self, _: &dyn Fn() -> bool) -> Result<PcTables, TablesError> {
        Ok(self.clone())
    }
}

/// For a PC whose tables nobody has read. Planning stops with a clear error.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoTables;

impl AcpiTables for NoTables {
    fn read(&self, _: &dyn Fn() -> bool) -> Result<PcTables, TablesError> {
        Err(TablesError::NotRead)
    }
}

/// A folder with one file for each table: `DSDT`, `SSDT1`, `dsdt.dat` or `DSDT.aml`. Files that
/// can't be a table, links and folders inside it are left out. A copy may have whole tables under
/// any name.
#[derive(Clone)]
pub struct TableFolder {
    folder: PathBuf,
    source: TableSource,
}

/// Without the path, which often contains the user's name.
impl fmt::Debug for TableFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TableFolder").field("source", &self.source).finish_non_exhaustive()
    }
}

impl TableFolder {
    /// Where Linux shows the tables. Only the administrator can read them.
    pub const LINUX: &'static str = "/sys/firmware/acpi/tables";

    /// A copy that the user chose. `same_pc` says whether its report fits the scanned PC.
    pub fn imported(folder: impl Into<PathBuf>, same_pc: Tri) -> Self {
        TableFolder { folder: folder.into(), source: TableSource::ImportedFolder { same_pc } }
    }

    /// The live tables of this PC, for example at [`TableFolder::LINUX`], or a copy that a
    /// helper of the app has made just now.
    pub fn live(folder: impl Into<PathBuf>) -> Self {
        TableFolder { folder: folder.into(), source: TableSource::LivePc }
    }

    fn is_copy(&self) -> bool {
        self.source != TableSource::LivePc
    }

    /// A password helps only with the live tables.
    fn disk(&self, error: io::Error) -> TablesError {
        match error.kind() {
            io::ErrorKind::PermissionDenied if !self.is_copy() => TablesError::NeedsRights,
            kind => TablesError::Disk(kind),
        }
    }

    fn table(&self, file: &OsStr) -> Result<Option<RawTable>, TablesError> {
        // The name comes first: nobody needs to open somebody's notes.
        let text = file.to_string_lossy();
        let Some((stem, has_ending)) = stem(&text) else { return Ok(None) };
        let name = TableName::of(stem);
        if !has_ending && name.is_none() && !is_bare_name(stem) {
            return Ok(None);
        }
        let read = |limit| {
            let bad = |error| if self.is_copy() { TablesError::BadFile(name) } else { self.disk(error) };
            RealHost.read(&self.folder.join(file), limit).map_err(bad)
        };
        let start = read(4)?;
        if NOT_READ.contains(&start.as_slice()) {
            return Ok(None);
        }
        // Without an ending, only a name that says the same as the content counts.
        let same = !start.is_empty() && text.as_bytes().get(..start.len()).is_some_and(|own| own.eq_ignore_ascii_case(&start));
        if !has_ending && name.is_none() && !same {
            return Ok(None);
        }
        let bytes = read(TABLE_MAX + 1)?;
        let whole = is_whole(&bytes);
        let name = name.or_else(|| TableName::of(std::str::from_utf8(&start).ok()?));
        if self.is_copy() && !whole && name.is_none() {
            // It only has the ending of a table. The plan needs nothing from it.
            return Ok(None);
        }
        if u64::try_from(bytes.len()).map_or(true, |length| length > TABLE_MAX) {
            return Err(TablesError::TooLarge);
        }
        if self.is_copy() && !whole {
            return Err(TablesError::BadFile(name));
        }
        Ok(Some(RawTable(bytes)))
    }
}

impl TableFolder {
    /// In a copy, a whole table can have any name, such as `SSDT4.old` or `CpuPm`. The plan must
    /// not miss it in silence. Of every other file, only the first four bytes are read.
    fn table_with_odd_name(&self, file: &OsStr) -> Option<RawTable> {
        if !self.is_copy() {
            return None;
        }
        let read = |limit| RealHost.read(&self.folder.join(file), limit).ok();
        let start = read(4)?;
        if !IMPORTANT.iter().any(|kind| kind.as_bytes() == start) {
            return None;
        }
        read(TABLE_MAX).filter(|bytes| is_whole(bytes)).map(RawTable)
    }
}

impl AcpiTables for TableFolder {
    fn read(&self, stopped: &dyn Fn() -> bool) -> Result<PcTables, TablesError> {
        let list = RealHost.list(&self.folder).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => TablesError::NoFolder,
            _ => self.disk(error),
        })?;
        let files = list.into_iter().filter(|(_, kind)| *kind == Kind::File);
        let mut names: Vec<OsString> = files.map(|(name, _)| name).collect();
        names.sort_by_cached_key(|name| (in_order(&name.to_string_lossy()), name.clone()));
        let (mut tables, mut odd): (Vec<RawTable>, Vec<RawTable>) = Default::default();
        let mut total = 0_usize;
        for name in &names {
            if stopped() {
                return Err(TablesError::Cancelled);
            }
            let (table, list) = match self.table(name)? {
                Some(table) => (table, &mut tables),
                None => match self.table_with_odd_name(name) {
                    Some(table) => (table, &mut odd),
                    None => continue,
                },
            };
            total = total.saturating_add(table.0.len());
            list.push(table);
            if total > TOTAL_MAX || tables.len().saturating_add(odd.len()) > TABLES_MAX {
                return Err(TablesError::TooLarge);
            }
        }
        for table in odd {
            // A second copy of a table that is there already says nothing new.
            if !tables.contains(&table) {
                tables.push(table);
            }
        }
        if tables.is_empty() {
            return Err(TablesError::Empty);
        }
        Ok(PcTables { tables, source: self.source })
    }
}

/// The name without its ending, and whether it had one. `None` for the endings of other files.
fn stem(name: &str) -> Option<(&str, bool)> {
    match name.rsplit_once('.') {
        None => Some((name, false)),
        Some((stem, ending)) => ENDINGS.iter().any(|known| ending.eq_ignore_ascii_case(known)).then_some((stem, true)),
    }
}

/// As Linux names all tables: four signs and maybe a number.
fn is_bare_name(name: &str) -> bool {
    name.bytes().skip(4).all(|byte| byte.is_ascii_digit())
}

/// The content has all the bytes that its own header promises.
fn is_whole(bytes: &[u8]) -> bool {
    let length = bytes.get(4..8).and_then(|length| length.try_into().ok()).map(u32::from_le_bytes);
    let length = length.and_then(|length| usize::try_from(length).ok());
    length.is_some_and(|length| (HEADER..=bytes.len()).contains(&length))
}

/// The order of the firmware: `SSDT2` comes before `SSDT10`, and `SSDT-2-X` before `SSDT-10-X`.
/// Every group of digits counts as one number, however long it is.
fn in_order(name: &str) -> Vec<(String, usize, String)> {
    let mut parts = Vec::new();
    let mut rest = stem(name).map_or(name, |(stem, _)| stem);
    while !rest.is_empty() {
        let text = rest.trim_start_matches(|c: char| !c.is_ascii_digit());
        let after = text.trim_start_matches(|c: char| c.is_ascii_digit());
        let word = rest.strip_suffix(text).unwrap_or_default().to_ascii_lowercase();
        let number = text.strip_suffix(after).unwrap_or_default().trim_start_matches('0');
        // Without zeros in front, the longer number is the larger one.
        parts.push((word, number.len(), number.to_owned()));
        rest = after;
    }
    parts
}
