//! The files for a stick: which ones, whether they fit, and whether they are still right.
//! All of this happens before a stick is touched.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use hackbook_build::{BuildFolder, BuildInfo, FinishedBuild};
use hackbook_offline::Installer;
use hackbook_types::{BuildProfile, RelPath, Sha256Hash};
use sha2::{Digest, Sha256};

use crate::error::Problem;
use crate::marker::{MARKER, MARKER_MAX};
use crate::progress::Counter;
use crate::rules::{partition_size, Room, USB_MAX_BYTES, WRITE_HEADROOM};

pub(crate) const BOOT_FILE: &str = "EFI/BOOT/BOOTx64.efi";
const RECOVERY_FOLDER: &str = "com.apple.recovery.boot";
/// FAT32 can't hold a larger file.
const FAT_FILE_MAX: u64 = u32::MAX as u64;
/// The largest unit in which FAT32 gives out space on a volume of ours.
const UNIT: u64 = 32 << 10;
/// Files are read and written in pieces of this size.
pub(crate) const PIECE: usize = 1 << 20;

/// macOS from Apple, as the download has checked it.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryFiles {
    /// `BaseSystem.dmg`
    pub image: RecoveryFile,
    /// `BaseSystem.chunklist`
    pub list: RecoveryFile,
}

#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryFile {
    pub path: PathBuf,
    pub size: u64,
    pub sha256: Sha256Hash,
}

/// Without the path.
impl std::fmt::Debug for RecoveryFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecoveryFiles").field("bytes", &self.image.size).finish_non_exhaustive()
    }
}

pub(crate) const GUIDE: &str = "START HERE.html";

/// One file for the stick.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct StickFile {
    /// Below the root of the stick.
    pub path: RelPath,
    pub size: u64,
    pub sha256: Sha256Hash,
    /// On this computer.
    pub from: PathBuf,
}

impl StickFile {
    pub fn is_efi(&self) -> bool {
        self.path.first_part() == "EFI"
    }

    /// The page that tells which drive to erase.
    pub fn is_guide(&self) -> bool {
        self.path.as_str() == GUIDE
    }

    pub fn is_macos(&self) -> bool {
        self.path.first_part() == RECOVERY_FOLDER
    }

    pub fn facts(&self) -> (String, u64, Sha256Hash) {
        (self.path.to_string(), self.size, self.sha256)
    }

    /// The order of rule V1. The file that the firmware starts comes last, so a stick that
    /// is not finished can't start a PC.
    fn rank(&self) -> u8 {
        match self.path.as_str() {
            _ if self.is_macos() => 0,
            BOOT_FILE => 3,
            _ if self.is_efi() => 2,
            _ => 1,
        }
    }
}

/// Everything that goes on the stick, in the order of writing.
pub struct Load<'a> {
    builds: &'a BuildFolder<'a>,
    build: &'a FinishedBuild,
    pub(crate) files: Vec<StickFile>,
    /// For the second partition.
    pub(crate) whole: Option<&'a Installer>,
}

impl std::fmt::Debug for Load<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Load").field("build", &self.build.info.id).field("files", &self.files.len()).finish()
    }
}

impl<'a> Load<'a> {
    /// Makes the list and checks names and sizes. Reads no file yet. `build` must be one of
    /// `builds`. An installer needs `recovery`, and a build for a finished Mac has none.
    pub fn new(
        builds: &'a BuildFolder<'a>,
        build: &'a FinishedBuild,
        recovery: Option<&RecoveryFiles>,
    ) -> Result<Self, Problem> {
        if recovery.is_some() != (build.info.profile == BuildProfile::Install) {
            return Err(Problem::Files);
        }
        let mut files: Vec<StickFile> = Vec::new();
        for entry in build.info.tree.entries() {
            let from = build.folder.join(entry.path.as_str());
            files.push(StickFile { path: entry.path.clone(), size: entry.size, sha256: entry.sha256, from });
        }
        for (name, file) in recovery.iter().flat_map(|r| [("BaseSystem.dmg", &r.image), ("BaseSystem.chunklist", &r.list)]) {
            let path = format!("{RECOVERY_FOLDER}/{name}").parse().map_err(|_| Problem::FilesDoNotFit)?;
            files.push(StickFile { path, size: file.size, sha256: file.sha256, from: file.path.clone() });
        }
        if !fits_fat(&files) || !files.iter().any(|file| file.path.as_str() == BOOT_FILE) {
            return Err(Problem::FilesDoNotFit);
        }
        files.sort_by(|a, b| (a.rank(), &a.path).cmp(&(b.rank(), &b.path)));
        let load = Load { builds, build, files, whole: None };
        load.fits()
    }

    /// The whole installer of macOS goes on the stick too, so that the installation needs no internet.
    pub fn with_installer(self, installer: &'a Installer) -> Result<Self, Problem> {
        if self.build.info.profile != BuildProfile::Install {
            return Err(Problem::Files);
        }
        Load { whole: Some(installer), ..self }.fits()
    }

    fn fits(self) -> Result<Self, Problem> {
        let Room { files, area } = self.needed();
        if files.saturating_add(WRITE_HEADROOM) > partition_size(USB_MAX_BYTES, area) { Err(Problem::FilesDoNotFit) } else { Ok(self) }
    }

    pub(crate) fn info(&self) -> &BuildInfo {
        &self.build.info
    }

    /// The space on the stick. For the rule about the size, see [`crate::verdict`].
    pub fn needed(&self) -> Room {
        Room { files: space(self.files.iter()), area: self.whole.map_or(0, Installer::size) }
    }

    /// Without the whole installer.
    pub(crate) fn bytes(&self) -> u64 {
        bytes(self.files.iter())
    }

    /// Is every file still the one that was checked when it was made or downloaded?
    pub(crate) fn check(&self, counter: &mut Counter<'_>) -> Result<(), Problem> {
        // Only a folder with a valid manifest may go to a stick.
        let known = self.builds.finished().map_err(|_| Problem::Files)?;
        if !known.contains(self.build) {
            return Err(Problem::Files);
        }
        self.builds.verify(self.build).map_err(|_| Problem::Files)?;
        for file in &self.files {
            if !is_right(&file.from, file, counter)? {
                return Err(Problem::Files);
            }
        }
        // The download has checked every part of it a moment ago, and reading 16 GB again takes minutes.
        if self.whole.is_some_and(|whole| !whole.is_there()) {
            return Err(Problem::Files);
        }
        Ok(())
    }
}

pub(crate) fn bytes<'a>(files: impl Iterator<Item = &'a StickFile>) -> u64 {
    files.fold(0, |sum, file| sum.saturating_add(file.size))
}

/// Every file takes whole units, and so does its folder.
pub(crate) fn space<'a>(files: impl Iterator<Item = &'a StickFile>) -> u64 {
    files.fold(UNIT + MARKER_MAX, |sum, file| {
        sum.saturating_add(file.size.div_ceil(UNIT).saturating_add(1).saturating_mul(UNIT))
    })
}

/// Reads a file and compares size and SHA-256. A file that can't be read is not right.
pub(crate) fn is_right(at: &Path, file: &StickFile, counter: &mut Counter<'_>) -> Result<bool, Problem> {
    let Ok(source) = open_plain(at) else { return Ok(false) };
    let mut hasher = Sha256::new();
    let mut size = 0_u64;
    let whole = pieces(source, |piece| {
        hasher.update(piece);
        size = size.saturating_add(length(piece));
        counter.add(length(piece), name_of(&file.path))
    });
    match whole {
        Ok(()) => Ok(size == file.size && Sha256Hash(hasher.finalize().into()) == file.sha256),
        Err(PieceError::Read) => Ok(false),
        Err(PieceError::Other(problem)) => Err(problem),
    }
}

pub(crate) enum PieceError {
    Read,
    Other(Problem),
}

/// Hands over a file in pieces.
pub(crate) fn pieces(
    mut from: impl Read,
    mut take: impl FnMut(&[u8]) -> Result<(), Problem>,
) -> Result<(), PieceError> {
    let mut buffer = vec![0; PIECE];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => take(buffer.get(..count).unwrap_or_default()).map_err(PieceError::Other)?,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(PieceError::Read),
        }
    }
}

/// No link and no device.
pub(crate) fn open_plain(path: &Path) -> io::Result<File> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    File::open(path)
}

pub(crate) fn name_of(path: &RelPath) -> &str {
    path.as_str().rsplit('/').next().unwrap_or_default()
}

pub(crate) fn length(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

/// [`RelPath`] allows only names that FAT32 can hold. Here: is every file small enough, and
/// does no name appear twice, or in two spellings that are the same to FAT32?
fn fits_fat(files: &[StickFile]) -> bool {
    // Every file and every folder above it, without case.
    let mut seen: BTreeMap<String, (&str, bool)> = BTreeMap::from([(MARKER.to_owned(), (MARKER, true))]);
    files.iter().all(|file| {
        let path = file.path.as_str();
        let folders = path.match_indices('/').filter_map(|(end, _)| path.get(..end)).map(|folder| (folder, false));
        let mut names = folders.chain([(path, true)]);
        file.size <= FAT_FILE_MAX
            && names.all(|(name, is_file)| {
                let before = seen.insert(name.to_ascii_lowercase(), (name, is_file));
                before.is_none_or(|before| !is_file && before == (name, false))
            })
    })
}
