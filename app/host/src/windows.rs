//! The hardware tables on Windows, without administrator rights.
//!
//! Windows hands over tables by their name, and of several with the same name only the first
//! one. A PC has one table of most kinds but often many called SSDT. It keeps a copy of those in
//! the registry. So the tables come from two places, and here is checked whether that is all of
//! them. The firmware has a list with the place of every table (XSDT), and its length tells how
//! many there must be. If anything does not fit, there is no result: files made from a part of the
//! tables could be wrong without anybody noticing.
//!
//! **Nobody has tried this on a real PC yet**, only in a virtual machine. See `engine/detect/WINDOWS.md`.

#[cfg(any(windows, hackbook_check_windows))]
mod system;
#[cfg(any(windows, hackbook_check_windows))]
pub use system::own_setting;

use hackbook_acpi::RawTable;
use hackbook_prepare::TablesError;

use crate::AdminError;

type Name = [u8; 4];

/// The same limits as in `hackbook-prepare`.
const TABLE_MAX: usize = 8 << 20;
const TOTAL_MAX: usize = 16 << 20;
const TABLES_MAX: usize = 512;
/// The licence of Windows (first two), the maker's picture and the log of the security chip.
/// We need none of them, so we never ask for them.
const NOT_READ: [Name; 4] = [*b"MSDM", *b"SLIC", *b"BGRT", *b"TPM2"];
/// Not in the list of the firmware: two are the list itself, and the FADT leads to the others.
const NOT_LISTED: [Name; 4] = [*b"RSDT", *b"XSDT", *b"DSDT", *b"FACS"];
/// Every table starts with this many bytes about itself.
const HEADER: usize = 36;

/// What Windows can be asked.
pub(crate) trait Source {
    /// The names of all tables, some of them maybe more than once.
    fn names(&self) -> Option<Vec<Name>>;
    /// The first table with this name.
    fn table(&self, name: Name) -> Option<Vec<u8>>;
    /// All tables below `HKLM\HARDWARE\ACPI\<key>`. Empty if there is no such key.
    fn saved(&self, key: &str) -> Option<Vec<Vec<u8>>>;
}

#[cfg(any(windows, hackbook_check_windows))]
pub(crate) fn read(stopped: &dyn Fn() -> bool) -> Result<Vec<RawTable>, AdminError> {
    collect(&system::Windows, stopped)
}

/// All tables, or an error. The DSDT is the first one.
pub(crate) fn collect(source: &dyn Source, stopped: &dyn Fn() -> bool) -> Result<Vec<RawTable>, AdminError> {
    let go_on = || if stopped() { Err(AdminError::Stopped) } else { Ok(()) };
    let ask = |name: Name| {
        go_on()?;
        source.table(name).filter(|table| is_whole(table, name)).ok_or(AdminError::Incomplete)
    };
    go_on()?;
    let mut names = source.names().ok_or(AdminError::Incomplete)?;
    names.retain(|name| !NOT_LISTED.contains(name));
    let count = |wanted: &Name| names.iter().filter(|name| *name == wanted).count();

    let entries = match ask(*b"XSDT") {
        Ok(list) => entries(&list, 8),
        Err(AdminError::Incomplete) => entries(&ask(*b"RSDT")?, 4),
        Err(stopped) => return Err(stopped),
    };
    // Windows may name equal tables only once. Then the rest counts as SSDT: too many are asked
    // for in the worst case, and never too few.
    let ssdts = count(b"SSDT") + entries.saturating_sub(names.len());

    let mut found = vec![ask(*b"DSDT")?];
    if ssdts > 0 {
        found.extend(all_ssdts(source, ask(*b"SSDT")?, ssdts, &go_on)?);
    }
    let mut seen = vec![*b"SSDT"];
    for name in &names {
        if seen.contains(name) || NOT_READ.contains(name) {
            continue;
        }
        seen.push(*name);
        // The plan looks into these two. Nobody needs the second one of another kind.
        if [*b"PSDT", *b"APIC"].contains(name) && count(name) > 1 {
            return Err(AdminError::Incomplete);
        }
        found.push(ask(*name)?);
    }
    let total: usize = found.iter().map(Vec::len).sum();
    if total > TOTAL_MAX || found.len() > TABLES_MAX || found.iter().any(|table| table.len() > TABLE_MAX) {
        return Err(AdminError::Tables(TablesError::TooLarge));
    }
    Ok(found.into_iter().map(RawTable).collect())
}

/// `first` is the one that Windows hands over. It must be among those in the registry, which
/// proves that both are about the same tables.
fn all_ssdts(source: &dyn Source, first: Vec<u8>, count: usize, go_on: &dyn Fn() -> Result<(), AdminError>) -> Result<Vec<Vec<u8>>, AdminError> {
    if count == 1 {
        return Ok(vec![first]);
    }
    let mut found = Vec::new();
    // The registry can't have two keys with one name, so Windows counts on: `SSD1` to `SSDS`.
    let keys = ('1'..='9').chain('A'..='S').map(|last| format!("SSD{last}"));
    for key in std::iter::once("SSDT".to_owned()).chain(keys) {
        go_on()?;
        found.extend(source.saved(&key).ok_or(AdminError::Incomplete)?);
    }
    let whole = found.len() == count && found.contains(&first) && found.iter().all(|table| is_whole(table, *b"SSDT"));
    if whole { Ok(found) } else { Err(AdminError::Incomplete) }
}

/// The table has the right name and is as long as it says.
fn is_whole(table: &[u8], name: Name) -> bool {
    let length = table.get(4..8).and_then(|bytes| Some(u32::from_le_bytes(bytes.try_into().ok()?)));
    table.starts_with(&name) && table.len() >= HEADER && length.is_some_and(|length| usize::try_from(length) == Ok(table.len()))
}

/// How many tables are in the list of the firmware. Empty lines don't count. The addresses in
/// it are not kept.
fn entries(list: &[u8], size: usize) -> usize {
    let lines = list.get(HEADER..).unwrap_or_default().chunks_exact(size);
    lines.filter(|line| line.iter().any(|byte| *byte != 0)).count()
}
