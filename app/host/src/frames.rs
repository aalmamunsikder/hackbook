//! What the helper writes and the app reads:
//!
//! ```text
//! HKBKTBL1                         at once, so that the app knows that the password was right
//! T <length, 4 bytes> <table>      for each table
//! . <number of tables, 4 bytes>    the end, or instead:
//! ! <one byte>                     why there are no tables
//! ```
//!
//! Numbers are little endian. The reader believes nothing: it keeps the limits itself, and
//! takes memory only for bytes that have arrived.

use std::io::{self, ErrorKind, Read, Write};

use hackbook_acpi::RawTable;
use hackbook_prepare::TablesError;

const START: &[u8; 8] = b"HKBKTBL1";
const TABLE: u8 = b'T';
const END: u8 = b'.';
const ERROR: u8 = b'!';

/// The same as in `hackbook_prepare::TableFolder`.
const TABLE_MAX: u32 = 8 << 20;
const TOTAL_MAX: usize = 16 << 20;
const TABLES_MAX: usize = 512;
const NEVER_SENT: [&[u8]; 4] = [b"MSDM", b"SLIC", b"BGRT", b"TPM2"];

/// The kind of a disk error is not sent.
const ERRORS: [(u8, TablesError); 5] = [
    (1, TablesError::NeedsRights),
    (2, TablesError::NoFolder),
    (3, TablesError::Empty),
    (4, TablesError::TooLarge),
    (5, TablesError::Disk(ErrorKind::Other)),
];

pub fn write_start(out: &mut dyn Write) -> io::Result<()> {
    out.write_all(START)?;
    out.flush()
}

pub fn write_tables(out: &mut dyn Write, tables: &[RawTable]) -> io::Result<()> {
    let number = |count: usize| u32::try_from(count).map_err(|_| io::Error::from(ErrorKind::InvalidData));
    for RawTable(bytes) in tables {
        out.write_all(&[TABLE])?;
        out.write_all(&number(bytes.len())?.to_le_bytes())?;
        out.write_all(bytes)?;
    }
    out.write_all(&[END])?;
    out.write_all(&number(tables.len())?.to_le_bytes())?;
    out.flush()
}

pub fn write_error(out: &mut dyn Write, error: TablesError) -> io::Result<()> {
    let known = ERRORS.iter().find(|(_, known)| *known == error);
    out.write_all(&[ERROR, known.map_or(5, |(code, _)| *code)])?;
    out.flush()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// Not a single byte came. The helper never ran.
    NothingCame,
    Broken,
    /// The helper ran and could not read the tables.
    Tables(TablesError),
}

impl From<io::Error> for FrameError {
    fn from(_: io::Error) -> Self {
        FrameError::Broken
    }
}

pub fn read_start(from: &mut dyn Read) -> Result<(), FrameError> {
    let mut start = Vec::new();
    from.take(8).read_to_end(&mut start)?;
    match start.as_slice() {
        [] => Err(FrameError::NothingCame),
        start if start == START => Ok(()),
        _ => Err(FrameError::Broken),
    }
}

pub fn read_tables(from: &mut dyn Read) -> Result<Vec<RawTable>, FrameError> {
    let mut tables: Vec<RawTable> = Vec::new();
    let mut total = 0_usize;
    loop {
        match read::<1>(from)? {
            [TABLE] => {
                let length = u32::from_le_bytes(read(from)?);
                if length > TABLE_MAX || tables.len() >= TABLES_MAX {
                    return Err(FrameError::Broken);
                }
                let mut bytes = Vec::new();
                let came = from.take(u64::from(length)).read_to_end(&mut bytes)?;
                total = total.saturating_add(came);
                let complete = u32::try_from(came) == Ok(length);
                let forbidden = bytes.get(..4).is_none_or(|start| NEVER_SENT.contains(&start));
                if !complete || forbidden || total > TOTAL_MAX {
                    return Err(FrameError::Broken);
                }
                tables.push(RawTable(bytes));
            }
            [END] => {
                let count = u32::from_le_bytes(read(from)?);
                let complete = !tables.is_empty() && u32::try_from(tables.len()) == Ok(count);
                return if complete && is_over(from)? { Ok(tables) } else { Err(FrameError::Broken) };
            }
            [ERROR] => {
                let [code] = read(from)?;
                let known = ERRORS.iter().find(|(known, _)| *known == code);
                return match known {
                    Some((_, error)) if tables.is_empty() && is_over(from)? => Err(FrameError::Tables(*error)),
                    _ => Err(FrameError::Broken),
                };
            }
            _ => return Err(FrameError::Broken),
        }
    }
}

fn read<const N: usize>(from: &mut dyn Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn is_over(from: &mut dyn Read) -> io::Result<bool> {
    Ok(from.take(1).read_to_end(&mut Vec::new())? == 0)
}
