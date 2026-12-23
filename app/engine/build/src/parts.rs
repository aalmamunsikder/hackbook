//! Where the downloaded files come from. The crate `fetch` checks downloads and
//! unpacks them; this crate asks for one file at a time and checks it once more.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use hackbook_types::{ComponentId, RelPath, TreeManifest};

use crate::host::{Host, RealHost};

/// One unpacked download, as the catalogue describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// For example `1.0.8`.
    pub version: String,
    /// Every file with its size and SHA-256. Paths start with the output name of the
    /// catalogue: `Lilu.kext/Contents/Info.plist`.
    ///
    /// The catalogue has one tree hash for each output. So this must be the list that
    /// was compared with it while unpacking: `hackbook_fetch::Unpacked::files`. Never
    /// make a new list from the files, because it would accept every later change.
    pub files: TreeManifest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PartError {
    #[error("not there")]
    Missing,
    #[error("not the expected file")]
    Damaged,
    #[error("could not be read: {0}")]
    Disk(io::ErrorKind),
}

/// Gives out files that `fetch` has checked. `fetch` implements this, or fills an
/// [`UnpackedParts`].
pub trait PartSource {
    /// `None` if the download is not in the catalogue or not on this computer yet.
    fn part(&self, id: &ComponentId) -> Option<Part>;

    /// The content of one file of the part. The build compares it with the size and
    /// hash in [`Part::files`], so a mistake here can't reach the user.
    fn read(&self, id: &ComponentId, path: &RelPath) -> Result<Vec<u8>, PartError>;

    /// Which catalogue was used. Only for the record in the manifest.
    fn catalogue_sequence(&self) -> Option<u64> {
        None
    }
}

/// A download that was unpacked into its own folder.
#[derive(Clone, Debug)]
pub struct UnpackedPart {
    pub folder: PathBuf,
    pub part: Part,
}

/// The simplest [`PartSource`]: one folder for each download.
#[derive(Clone, Debug, Default)]
pub struct UnpackedParts {
    pub parts: BTreeMap<ComponentId, UnpackedPart>,
    pub catalogue_sequence: Option<u64>,
}

impl PartSource for UnpackedParts {
    fn part(&self, id: &ComponentId) -> Option<Part> {
        self.parts.get(id).map(|unpacked| unpacked.part.clone())
    }

    fn read(&self, id: &ComponentId, path: &RelPath) -> Result<Vec<u8>, PartError> {
        let unpacked = self.parts.get(id).ok_or(PartError::Missing)?;
        let expected = unpacked.part.files.get(path).ok_or(PartError::Missing)?;
        let file = unpacked.folder.join(path.as_str());
        let disk = |error: io::Error| match error.kind() {
            io::ErrorKind::NotFound => PartError::Missing,
            // A link, a pipe or a folder.
            io::ErrorKind::InvalidInput => PartError::Damaged,
            kind => PartError::Disk(kind),
        };
        // One byte more than expected is enough to notice a file that is too long.
        RealHost.read(&file, expected.size.saturating_add(1)).map_err(disk)
    }

    fn catalogue_sequence(&self) -> Option<u64> {
        self.catalogue_sequence
    }
}
