//! Hashes of files and folders (07, rule C6).

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use hackbook_types::{Sha256Hash, TreeEntry, TreeManifest};
use sha2::{Digest, Sha256};

use crate::{Cancel, FetchError, UnpackProblem};

pub(crate) const BUFFER: usize = 64 * 1024;

pub(crate) fn finish(hasher: Sha256) -> Sha256Hash {
    Sha256Hash(hasher.finalize().into())
}

/// Reads to the end. Gives the number of bytes and their hash.
pub(crate) fn hash_reader(mut from: impl Read, cancel: &Cancel) -> Result<(u64, Sha256Hash), FetchError> {
    let mut hasher = Sha256::new();
    let mut size = 0u64;
    let mut buffer = vec![0; BUFFER];
    loop {
        cancel.check()?;
        match read_some(&mut from, &mut buffer)? {
            [] => return Ok((size, finish(hasher))),
            bytes => {
                hasher.update(bytes);
                size = size.saturating_add(bytes.len() as u64);
            }
        }
    }
}

/// One read into the buffer. An empty result is the end.
pub(crate) fn read_some<'a>(from: &mut dyn Read, buffer: &'a mut [u8]) -> io::Result<&'a [u8]> {
    loop {
        match from.read(buffer) {
            Ok(count) => return buffer.get(..count).ok_or_else(|| io::ErrorKind::InvalidData.into()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// Reads to the end, but at most `most` bytes. For answers of a server, which can come
/// one byte at a time.
#[cfg(feature = "recovery")]
pub(crate) fn read_bytes(from: &mut dyn Read, most: u64, cancel: &Cancel) -> Result<Vec<u8>, FetchError> {
    read_counted(from, most, &mut |_| {}, cancel)
}

/// [`read_bytes`] that says how many bytes it has so far.
#[cfg(feature = "recovery")]
pub(crate) fn read_counted(
    from: &mut dyn Read,
    most: u64,
    count: &mut dyn FnMut(u64),
    cancel: &Cancel,
) -> Result<Vec<u8>, FetchError> {
    let mut from = from.take(most);
    let mut bytes = Vec::new();
    let mut buffer = vec![0; BUFFER];
    loop {
        cancel.check()?;
        match read_some(&mut from, &mut buffer)? {
            [] => return Ok(bytes),
            more => bytes.extend_from_slice(more),
        }
        count(bytes.len() as u64);
    }
}

/// The hash of a whole folder: SHA-256 of [`TreeManifest::hash_input`].
pub fn tree_hash(tree: &TreeManifest) -> Sha256Hash {
    finish(Sha256::new().chain_update(tree.hash_input()))
}

/// Reads every file below `folder` from the disk again. Paths in the result start
/// below `folder`. Links, special files and names that don't fit on a stick are
/// refused. Empty folders are not seen. The build uses this for its own checks too.
pub fn hash_folder(folder: &Path, cancel: &Cancel) -> Result<TreeManifest, FetchError> {
    let mut entries = Vec::new();
    let mut open = vec![(folder.to_owned(), String::new())];
    while let Some((folder, prefix)) = open.pop() {
        for item in fs::read_dir(&folder)? {
            let item = item?;
            let name = item.file_name().into_string().map_err(|_| UnpackProblem::UnsafeName)?;
            let path = format!("{prefix}{name}");
            // This does not follow links.
            let kind = item.file_type()?;
            if kind.is_dir() {
                open.push((item.path(), format!("{path}/")));
            } else if kind.is_file() {
                let (size, sha256) = hash_reader(File::open(item.path())?, cancel)?;
                let path = path.parse().map_err(|_| UnpackProblem::UnsafeName)?;
                entries.push(TreeEntry { path, size, sha256 });
            } else {
                return Err(UnpackProblem::Link.into());
            }
        }
    }
    TreeManifest::new(entries).map_err(|_| UnpackProblem::SameName.into())
}
