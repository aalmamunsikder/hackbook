//! Apple's chunklist: the signed list of the hashes of an image (07, rule R6).
//!
//! The way the types are split makes the order certain: an [`UncheckedList`] shows
//! nothing of its content, and only a valid signature turns it into a [`Chunklist`].

use hackbook_types::Sha256Hash;
use sha2::{Digest, Sha256};

use super::AppleKey;
use crate::FetchError;

const HEADER: usize = 36;
const RECORD: usize = 36;
const SIGNATURE: usize = 256;
/// Our own limit. Real lists have some dozens.
const MAX_CHUNKS: u64 = 10_000;
/// The largest chunk that we keep in memory (rule R7). Apple uses 10 MB.
const MAX_CHUNK: u32 = 64 * 1024 * 1024;
/// FAT32 can't hold a larger file.
pub const MAX_IMAGE: u64 = u32::MAX as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub size: u32,
    pub sha256: Sha256Hash,
}

/// A chunklist with the right shape. Nobody knows yet who made it.
pub struct UncheckedList<'a> {
    /// Header and records: everything that is signed.
    signed: &'a [u8],
    /// As stored: the least significant byte comes first.
    signature: [u8; SIGNATURE],
}

/// The signed hashes of an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunklist {
    chunks: Vec<Chunk>,
    total: u64,
}

fn number<const N: usize>(bytes: &[u8], at: usize) -> Option<u64> {
    let part: [u8; N] = bytes.get(at..at.checked_add(N)?)?.try_into().ok()?;
    Some(part.iter().rev().fold(0, |sum, byte| (sum << 8) | u64::from(*byte)))
}

/// Header and records of a list, and what comes after them.
fn split(bytes: &[u8], method: u64) -> Result<(&[u8], &[u8]), FetchError> {
    let bad = FetchError::AppleSignature;
    let is = |at, value| number::<1>(bytes, at) == Some(value);
    if !bytes.starts_with(b"CNKL") || number::<4>(bytes, 4) != Some(HEADER as u64) || !is(8, 1) || !is(9, 1) {
        return Err(bad("not a chunklist that we know"));
    }
    if !is(10, method) {
        return Err(bad("the chunklist is not signed"));
    }
    let count = number::<8>(bytes, 12).filter(|count| (1..=MAX_CHUNKS).contains(count));
    let count = count.and_then(|count| usize::try_from(count).ok()).ok_or(bad("the number of chunks"))?;
    let end = count.checked_mul(RECORD).and_then(|n| n.checked_add(HEADER)).ok_or(bad("the number of chunks"))?;
    if number::<8>(bytes, 20) != Some(HEADER as u64) || number::<8>(bytes, 28) != Some(end as u64) {
        return Err(bad("the places in the chunklist"));
    }
    bytes.split_at_checked(end).ok_or(bad("the length of the chunklist"))
}


/// The chunks, and the sum of their sizes.
fn records(list: &[u8]) -> Result<Chunklist, FetchError> {
    let bad = FetchError::AppleSignature;
    let mut chunks = Vec::new();
    let mut total = 0u64;
    for record in list.get(HEADER..).unwrap_or_default().chunks_exact(RECORD) {
        let size = number::<4>(record, 0).and_then(|size| u32::try_from(size).ok());
        let sha256 = record.get(4..).and_then(|hash| hash.try_into().ok()).map(Sha256Hash);
        let (Some(size), Some(sha256)) = (size, sha256) else { return Err(bad("a chunk")) };
        if !(1..=MAX_CHUNK).contains(&size) {
            return Err(bad("the size of a chunk"));
        }
        total = total.saturating_add(u64::from(size));
        chunks.push(Chunk { size, sha256 });
    }
    Ok(Chunklist { chunks, total })
}

impl<'a> UncheckedList<'a> {
    pub fn read(bytes: &'a [u8]) -> Result<Self, FetchError> {
        // Method 2 has only a hash. Anybody can make one.
        let (signed, signature) = split(bytes, 1)?;
        let signature = signature.try_into().map_err(|_| FetchError::AppleSignature("the length of the chunklist"))?;
        Ok(UncheckedList { signed, signature })
    }

    pub fn verify(self, key: &dyn AppleKey) -> Result<Chunklist, FetchError> {
        let bad = FetchError::AppleSignature;
        let mut signature = self.signature;
        signature.reverse();
        if !key.is_valid(self.signed, &signature) {
            return Err(bad("the signature"));
        }
        let list = records(self.signed)?;
        if list.total > MAX_IMAGE {
            return Err(FetchError::AppleTooBig);
        }
        Ok(list)
    }
}

impl Chunklist {
    /// A list without a signature, only with a hash of itself. Apple has these for its large files. It proves that the
    /// file came as it should, and is as good as the way that the list came: over `https`, from Apple. macOS checks
    /// Apple's signature of the installer by itself.
    pub fn without_signature(bytes: &[u8]) -> Result<Self, FetchError> {
        let (list, end) = split(bytes, 2)?;
        if Sha256::digest(list).as_slice() != end {
            return Err(FetchError::AppleSignature("the end of the chunklist"));
        }
        records(list)
    }

    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }

    /// The exact length of the image.
    pub fn total(&self) -> u64 {
        self.total
    }
}
