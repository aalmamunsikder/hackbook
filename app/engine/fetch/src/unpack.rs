//! Safe unpacking (07, section 3.6). Every archive is treated as hostile, even
//! after its hash was right.
//!
//! The list of files in the archive is read here first, by our own small reader. The
//! `zip` package keeps only one of two entries with the same name and says nothing,
//! so it can't be asked whether an archive is clean. It only unpacks the bytes.

use std::collections::btree_map::{BTreeMap, Entry as Place};
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;

use hackbook_types::{RelPath, TreeEntry, TreeManifest};
use zip::ZipArchive;

use crate::tree::{hash_folder, read_some, tree_hash, BUFFER};
use crate::{Cancel, ExtractRule, FetchError, UnpackProblem};

/// Far more than any real archive has. Without these two limits, one long name could
/// make a lot of work.
const MAX_NAME: usize = 1000;
const MAX_PARTS: usize = 64;

/// 07, rule X3. The numbers count for one download, inner zip files included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnpackLimits {
    /// Files and folders, also folders that only show up in the names of files.
    pub entries: usize,
    pub total_bytes: u64,
    pub file_bytes: u64,
    /// An inner zip file is unpacked in memory, so it has a lower limit.
    pub nested_bytes: u64,
}

impl Default for UnpackLimits {
    fn default() -> Self {
        const MIB: u64 = 1024 * 1024;
        UnpackLimits { entries: 20_000, total_bytes: 1024 * MIB, file_bytes: 512 * MIB, nested_bytes: 128 * MIB }
    }
}

/// What is left of the limits.
struct Budget<'a> {
    entries: usize,
    bytes: u64,
    limits: UnpackLimits,
    cancel: &'a Cancel,
    unpacked: &'a mut dyn FnMut(u64),
}

pub(crate) trait Archive: Read + Seek {}
impl<T: Read + Seek> Archive for T {}

/// Copies what `rules` name into `folder`, which must be new and empty, and compares
/// every tree hash with the files on the disk. The caller removes `folder` if this
/// fails. The result has all files, and each path starts with the output of its rule.
pub(crate) fn unpack(
    archive: &mut dyn Archive,
    rules: &[ExtractRule],
    folder: &Path,
    limits: UnpackLimits,
    cancel: &Cancel,
    unpacked: &mut dyn FnMut(u64),
) -> Result<TreeManifest, FetchError> {
    extract(archive, rules, folder, limits, cancel, unpacked)?;
    let mut files = Vec::new();
    for rule in rules {
        let tree = tree_of(rule, folder, cancel)?;
        if tree_hash(&tree) != rule.tree_sha256 {
            return Err(UnpackProblem::WrongTree.into());
        }
        for entry in tree.entries() {
            let path = if rule.is_dir {
                format!("{}/{}", rule.output, entry.path).parse().map_err(|_| UnpackProblem::UnsafeName)?
            } else {
                rule.output.clone()
            };
            files.push(TreeEntry { path, ..entry.clone() });
        }
    }
    TreeManifest::new(files).map_err(|_| UnpackProblem::SameName.into())
}

/// The files of an unpacked output, read from the disk, with the paths of rule C6.
pub(crate) fn tree_of(rule: &ExtractRule, folder: &Path, cancel: &Cancel) -> Result<TreeManifest, FetchError> {
    let place = folder.join(rule.output.as_str());
    if rule.is_dir {
        return hash_folder(&place, cancel);
    }
    let name = rule.output.as_str().rsplit('/').next().unwrap_or_default();
    let (size, sha256) = crate::tree::hash_reader(fs::File::open(&place)?, cancel)?;
    let path = name.parse().map_err(|_| UnpackProblem::UnsafeName)?;
    TreeManifest::new(vec![TreeEntry { path, size, sha256 }]).map_err(|_| UnpackProblem::SameName.into())
}

/// Everything but the comparison of tree hashes. The maintainers' tool uses it to
/// find out what they are.
pub(crate) fn extract(
    archive: &mut dyn Archive,
    rules: &[ExtractRule],
    folder: &Path,
    limits: UnpackLimits,
    cancel: &Cancel,
    unpacked: &mut dyn FnMut(u64),
) -> Result<(), FetchError> {
    let mut budget = Budget { entries: limits.entries, bytes: limits.total_bytes, limits, cancel, unpacked };
    // Each archive is opened once: the outer one, then every inner one.
    let mut by_zip: BTreeMap<Option<&RelPath>, Vec<&ExtractRule>> = BTreeMap::new();
    for rule in rules {
        by_zip.entry(rule.nested_zip.as_ref()).or_default().push(rule);
    }
    let mut outer = OpenZip::open(archive, &mut budget)?;
    for (nested, rules) in by_zip {
        match nested {
            None => rules.iter().try_for_each(|rule| outer.copy_out(rule, folder, &mut budget))?,
            Some(path) => {
                let mut bytes = Vec::new();
                let at = outer.find(path.as_str())?;
                outer.read(at, &mut bytes, limits.nested_bytes, &mut budget)?;
                let mut inner = Cursor::new(bytes);
                let mut inner = OpenZip::open(&mut inner, &mut budget)?;
                rules.iter().try_for_each(|rule| inner.copy_out(rule, folder, &mut budget))?;
            }
        }
    }
    Ok(())
}

struct OpenZip<'a> {
    zip: ZipArchive<&'a mut dyn Archive>,
    /// In the order of the archive. Folders and junk have `None`.
    files: Vec<Option<String>>,
}

impl<'a> OpenZip<'a> {
    fn open(archive: &'a mut dyn Archive, budget: &mut Budget<'_>) -> Result<Self, FetchError> {
        let listed = list(archive, budget.entries, budget.cancel)?;
        let names = check_names(&listed, budget.entries, budget.cancel)?;
        budget.entries = budget.entries.saturating_sub(names.max(listed.len()));
        archive.rewind()?;
        let mut zip = ZipArchive::new(archive).map_err(|_| UnpackProblem::Unreadable)?;
        // Both readers must have seen the same list.
        if zip.len() != listed.len() {
            return Err(UnpackProblem::Unreadable.into());
        }
        for (at, entry) in listed.iter().enumerate() {
            let file = zip.by_index_raw(at).map_err(|_| UnpackProblem::Unreadable)?;
            if file.name_raw() != entry.name.as_bytes() {
                return Err(UnpackProblem::Unreadable.into());
            }
            if file.is_symlink() {
                return Err(UnpackProblem::Link.into());
            }
        }
        let files = listed.into_iter().map(|e| if e.is_dir || is_junk(&e.name) { None } else { Some(e.name) });
        Ok(OpenZip { zip, files: files.collect() })
    }

    fn find(&self, path: &str) -> Result<usize, UnpackProblem> {
        self.files.iter().position(|file| file.as_deref() == Some(path)).ok_or(UnpackProblem::Missing)
    }

    /// Unpacks one entry and counts the real bytes, whatever the archive claims.
    fn read(&mut self, at: usize, to: &mut dyn Write, most: u64, budget: &mut Budget<'_>) -> Result<(), FetchError> {
        let mut file = self.zip.by_index(at).map_err(|_| UnpackProblem::Unreadable)?;
        let mut buffer = vec![0; BUFFER];
        let mut size = 0u64;
        loop {
            budget.cancel.check()?;
            // The error at the end of a damaged entry is a wrong checksum.
            let bytes = read_some(&mut file, &mut buffer).map_err(|_| UnpackProblem::Unreadable)?;
            if bytes.is_empty() {
                return Ok(());
            }
            let count = bytes.len() as u64;
            size = size.saturating_add(count);
            budget.bytes = budget.bytes.checked_sub(count).ok_or(UnpackProblem::TooBig)?;
            if size > most {
                return Err(UnpackProblem::TooBig.into());
            }
            to.write_all(bytes)?;
            (budget.unpacked)(count);
        }
    }

    /// Copies one file, or all files of one folder, to its output place.
    fn copy_out(&mut self, rule: &ExtractRule, folder: &Path, budget: &mut Budget<'_>) -> Result<(), FetchError> {
        let source = rule.source.as_str();
        let mut wanted = Vec::new();
        for (at, name) in self.files.iter().enumerate() {
            let Some(name) = name else { continue };
            let inside = name.strip_prefix(source).and_then(|rest| rest.strip_prefix('/'));
            if !rule.is_dir && name == source {
                wanted.push((at, rule.output.clone()));
            } else if let (true, Some(rest)) = (rule.is_dir, inside) {
                let path = format!("{}/{rest}", rule.output);
                // Stricter than the check of the archive: it must also fit on a stick.
                wanted.push((at, path.parse::<RelPath>().map_err(|_| UnpackProblem::UnsafeName)?));
            }
        }
        if wanted.is_empty() {
            return Err(UnpackProblem::Missing.into());
        }
        for (at, path) in wanted {
            let place = folder.join(path.as_str());
            if let Some(parent) = place.parent() {
                fs::create_dir_all(parent)?;
            }
            // `create_new` never follows a link and never replaces a file.
            let mut file = OpenOptions::new().write(true).create_new(true).open(&place)?;
            self.read(at, &mut file, budget.limits.file_bytes, budget)?;
        }
        Ok(())
    }
}

// --- the list of files in a zip archive -------------------------------------

struct Entry {
    /// As written. A folder ends in `/`.
    name: String,
    is_dir: bool,
}

fn number<const N: usize>(bytes: &[u8], at: usize) -> Option<u64> {
    let part: [u8; N] = bytes.get(at..at.checked_add(N)?)?.try_into().ok()?;
    Some(part.iter().rev().fold(0, |sum, byte| (sum << 8) | u64::from(*byte)))
}

/// Reads the central directory. Archives in several parts, with something in front,
/// or in the 64-bit format are refused: none of our files needs that.
fn list(archive: &mut dyn Archive, most: usize, cancel: &Cancel) -> Result<Vec<Entry>, FetchError> {
    const END: usize = 22;
    let length = archive.seek(SeekFrom::End(0))?;
    // The end record is followed by a comment of up to 65535 bytes.
    let tail_length = length.min(END as u64 + 0xFFFF);
    archive.seek(SeekFrom::Start(length.saturating_sub(tail_length)))?;
    let mut tail = Vec::new();
    archive.take(tail_length).read_to_end(&mut tail)?;
    let ends_here = |at: &usize| {
        tail.get(*at..).is_some_and(|record| {
            let comment = record.len().checked_sub(END).map(|n| n as u64);
            record.starts_with(b"PK\x05\x06") && comment.is_some() && number::<2>(record, 20) == comment
        })
    };
    let at = (0..tail.len()).rev().find(ends_here).ok_or(UnpackProblem::Unreadable)?;
    let record = tail.get(at..).unwrap_or_default();
    let field = |at| number::<2>(record, at).ok_or(UnpackProblem::Unreadable);
    let (disk, first_disk, here, count) = (field(4)?, field(6)?, field(8)?, field(10)?);
    let size = number::<4>(record, 12).ok_or(UnpackProblem::Unreadable)?;
    let start = number::<4>(record, 16).ok_or(UnpackProblem::Unreadable)?;
    let end = length.saturating_sub(tail_length).saturating_add(at as u64);
    if disk != 0 || first_disk != 0 || here != count || start.checked_add(size) != Some(end) {
        return Err(UnpackProblem::Unreadable.into());
    }
    if count > most as u64 {
        return Err(UnpackProblem::TooManyFiles.into());
    }
    // An entry has 46 bytes and three texts. 64 MiB is far more than 20,000 need.
    if size > 64 * 1024 * 1024 {
        return Err(UnpackProblem::TooBig.into());
    }
    archive.seek(SeekFrom::Start(start))?;
    let mut directory = Vec::new();
    archive.take(size).read_to_end(&mut directory)?;
    let mut entries = Vec::new();
    let mut rest = directory.as_slice();
    while !rest.is_empty() {
        cancel.check()?;
        let (entry, length) = read_entry(rest)?;
        entries.push(entry);
        rest = rest.get(length..).ok_or(UnpackProblem::Unreadable)?;
        if entries.len() > most {
            return Err(UnpackProblem::TooManyFiles.into());
        }
    }
    if entries.len() as u64 != count { Err(UnpackProblem::Unreadable.into()) } else { Ok(entries) }
}

/// One record of the central directory, and its length.
fn read_entry(record: &[u8]) -> Result<(Entry, usize), UnpackProblem> {
    const HEAD: usize = 46;
    let field = |at| number::<2>(record, at).ok_or(UnpackProblem::Unreadable);
    if !record.starts_with(b"PK\x01\x02") {
        return Err(UnpackProblem::Unreadable);
    }
    let (flags, method) = (field(8)?, field(10)?);
    let texts = [field(28)?, field(30)?, field(32)?].map(|n| usize::try_from(n).unwrap_or(usize::MAX));
    let mode = field(40)?;
    let name = texts.first().and_then(|n| record.get(HEAD..HEAD.checked_add(*n)?)).ok_or(UnpackProblem::Unreadable)?;
    let length = texts.iter().fold(HEAD, |sum, n| sum.saturating_add(*n));
    // Bits 0, 6 and 13: encrypted, strongly encrypted, encrypted list.
    if flags & 0x2041 != 0 {
        return Err(UnpackProblem::Encrypted);
    }
    if !matches!(method, 0 | 8) {
        return Err(UnpackProblem::Method);
    }
    let parts = name.strip_suffix(b"/").unwrap_or(name).split(|byte| *byte == b'/').count();
    if name.len() > MAX_NAME || parts > MAX_PARTS {
        return Err(UnpackProblem::UnsafeName);
    }
    let name = std::str::from_utf8(name).map_err(|_| UnpackProblem::UnsafeName)?;
    let is_dir = name.ends_with('/');
    // The Unix file type: none, a plain file, or a folder.
    match mode & 0xF000 {
        0 | 0x8000 => {}
        0x4000 if is_dir => {}
        _ => return Err(UnpackProblem::Link),
    }
    Ok((Entry { name: name.to_owned(), is_dir }, length))
}

/// Rule X2: refuse the whole archive if one name is not safe. Gives the number of
/// different files and folders, which may be at most `most`.
fn check_names(entries: &[Entry], most: usize, cancel: &Cancel) -> Result<usize, FetchError> {
    // Every file and folder once: the number of the folder that holds it, and its own
    // part of the name in lower case. Whole paths would need far more memory than the
    // archive has bytes. The value is its own number, its spelling, and "is a folder".
    let mut seen: BTreeMap<(usize, String), (usize, &str, bool)> = BTreeMap::new();
    for entry in entries {
        cancel.check()?;
        let name = entry.name.strip_suffix('/').unwrap_or(&entry.name);
        if name.is_empty() || !name.split('/').all(is_safe) {
            return Err(UnpackProblem::UnsafeName.into());
        }
        // The top has number 0.
        let mut folder = 0;
        let mut parts = name.split('/').peekable();
        while let Some(part) = parts.next() {
            let is_dir = parts.peek().is_some() || entry.is_dir;
            let number = seen.len().saturating_add(1);
            folder = match seen.entry((folder, part.to_lowercase())) {
                Place::Vacant(_) if number > most => return Err(UnpackProblem::TooManyFiles.into()),
                Place::Vacant(place) => place.insert((number, part, is_dir)).0,
                // The same folder may come up often, but always in the same spelling,
                // and never as a file.
                Place::Occupied(known) => match *known.get() {
                    (number, spelling, true) if is_dir && spelling == part => number,
                    _ => return Err(UnpackProblem::SameName.into()),
                },
            };
        }
    }
    Ok(seen.len())
}

/// One part of a path. Letters outside ASCII are fine here, because the readme of a
/// project may have them. What we take out must also be a [`RelPath`].
fn is_safe(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    // Windows takes the small raised digits for real ones.
    let digit = |rest: &str| rest.len() == 1 && rest.bytes().all(|b| b.is_ascii_digit())
        || matches!(rest, "\u{b9}" | "\u{b2}" | "\u{b3}");
    let numbered = |name: &str| stem.strip_prefix(name).is_some_and(digit);
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT");
    let bad = |c: char| c.is_control() || matches!(c, '\\' | ':');
    // This also covers `.` and `..`.
    !device && !part.is_empty() && !part.ends_with([' ', '.']) && !part.chars().any(bad)
}

/// Files that macOS leaves in archives (rule X4).
fn is_junk(name: &str) -> bool {
    name.split('/').any(|part| part == "__MACOSX" || part == ".DS_Store" || part.starts_with("._"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{entry, zip};

    // Both can take long for a list with thousands of files.
    #[test]
    fn looking_at_the_names_can_be_cancelled() {
        let cancel = Cancel::new();
        let mut archive = Cursor::new(zip(&[entry("a", b""), entry("b", b"")]));
        let entries = list(&mut archive, 9, &cancel).ok().unwrap();
        assert_eq!(check_names(&entries, 9, &cancel), Ok(2));
        cancel.cancel();
        assert_eq!(list(&mut archive, 9, &cancel).err(), Some(FetchError::Cancelled));
        assert_eq!(check_names(&entries, 9, &cancel), Err(FetchError::Cancelled));
    }
}
