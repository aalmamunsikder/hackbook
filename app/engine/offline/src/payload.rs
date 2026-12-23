//! The installer app inside the package: an old archive (cpio), cut into pieces that are packed one by one (pbzx).

use crate::Unreadable;

/// A real app has 58 MB.
const MAX_OPEN: usize = 512 * 1024 * 1024;
const MAX_PIECE: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File(Vec<u8>),
    /// Points to this path.
    Link(String),
}

/// `Applications/Install macOS Sequoia.app/Contents`, with its rights such as `0o755`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub rights: u16,
    pub kind: Kind,
}

pub fn read(packed: &[u8]) -> Result<Vec<Entry>, Unreadable> {
    entries(&unpacked(packed)?)
}

fn unpacked(packed: &[u8]) -> Result<Vec<u8>, Unreadable> {
    let bad = Unreadable("its installer app is packed in a new way");
    let mut rest = packed.strip_prefix(b"pbzx").and_then(|rest| rest.get(8..)).ok_or(bad)?;
    let mut open = Vec::new();
    while !rest.is_empty() {
        let size = |at: usize| Some(u64::from_be_bytes(rest.get(at..at + 8)?.try_into().ok()?));
        let (plain, length) = (size(0).ok_or(bad)?, size(8).ok_or(bad)?);
        let length = usize::try_from(length).map_err(|_| bad)?;
        let piece = rest.get(16..).and_then(|rest| rest.get(..length)).ok_or(bad)?;
        if plain > MAX_PIECE || open.len() > MAX_OPEN {
            return Err(Unreadable("its installer app is too large"));
        }
        if piece.starts_with(b"\xfd7zXZ\0") {
            lzma_rs::xz_decompress(&mut std::io::Cursor::new(piece), &mut open).map_err(|_| Unreadable("its installer app is damaged"))?;
        } else {
            open.extend_from_slice(piece);
        }
        rest = rest.get(16 + length..).unwrap_or_default();
    }
    Ok(open)
}

/// The form `odc`: every number is written with octal digits.
fn entries(archive: &[u8]) -> Result<Vec<Entry>, Unreadable> {
    let bad = Unreadable("the list of its installer app");
    let mut found = Vec::new();
    let mut rest = archive;
    loop {
        let number = |from: usize, to: usize| std::str::from_utf8(rest.get(from..to)?).ok().and_then(|text| u64::from_str_radix(text, 8).ok());
        if !rest.starts_with(b"070707") {
            return Err(bad);
        }
        let mode = number(18, 24).ok_or(bad)?;
        let name = usize::try_from(number(59, 65).ok_or(bad)?).map_err(|_| bad)?;
        let size = usize::try_from(number(65, 76).ok_or(bad)?).map_err(|_| bad)?;
        let path = rest.get(76..).and_then(|rest| rest.get(..name)).and_then(|path| path.strip_suffix(b"\0")).ok_or(bad)?;
        let path = std::str::from_utf8(path).map_err(|_| bad)?;
        let content = rest.get(76 + name..).and_then(|rest| rest.get(..size)).ok_or(bad)?;
        if path == "TRAILER!!!" {
            return Ok(found);
        }
        let kind = match mode & 0o170000 {
            0o040000 => Kind::Folder,
            0o100000 => Kind::File(content.to_vec()),
            0o120000 => Kind::Link(std::str::from_utf8(content).map_err(|_| bad)?.trim_end_matches('\0').to_owned()),
            _ => return Err(Unreadable("its installer app has a file of an unknown kind")),
        };
        let path = path.trim_start_matches("./");
        if path.split('/').any(|part| part == "..") || path.starts_with('/') {
            return Err(bad);
        }
        if !path.is_empty() && path != "." {
            found.push(Entry { path: path.to_owned(), rights: (mode & 0o7777) as u16, kind });
        }
        rest = rest.get(76 + name + size..).ok_or(bad)?;
    }
}
