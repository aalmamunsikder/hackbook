//! Where downloads are kept (07, section 3.5).
//!
//! ```text
//! <root>/catalogue/                          the refreshed catalogue and the withdrawn files
//! <root>/cache/blobs/<first 2 hex>/<sha256>  finished files
//! <root>/cache/recovery/                     macOS from Apple: the part that starts
//! <root>/cache/full/                         macOS from Apple: the whole installer
//! <root>/partial/<sha256>.part               unfinished files
//! ```

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use hackbook_types::Sha256Hash;
use serde::{Deserialize, Serialize};

use crate::download::{Gate, Slot};
use crate::tree::hash_reader;
use crate::trust::read_up_to;
use crate::{Cancel, FetchError, HttpsUrl};

/// Shows that a folder is ours. Nothing is deleted in a folder without it.
const MARKER: &str = ".hackbook-folder";
/// What the folder of one macOS holds: the recovery, or the whole installer.
const IMAGE_FILES: [&str; 5] = ["BaseSystem.dmg", "BaseSystem.chunklist", "info.json", "InstallAssistant.pkg", "parts.chunklist"];
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// The folder with all downloads. Only one can be open at a time (07, rule C3).
#[derive(Debug)]
pub struct Cache {
    root: PathBuf,
    revoked: BTreeSet<Sha256Hash>,
    /// The lock below keeps other programs out. This is for the threads of this one.
    turns: Gate,
    /// Locked as long as this value lives.
    _lock: File,
}

/// What [`Cache::clean`] removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    pub files: u64,
    pub bytes: u64,
}

/// What we know about an unfinished file, next to it as JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PartNote {
    pub url: HttpsUrl,
    pub etag: String,
    pub size: u64,
}

impl Cache {
    /// Files that no current download needs are kept up to this size in total.
    pub const MAX_UNUSED_BYTES: u64 = 2 * 1024 * 1024 * 1024;

    /// Creates the folders below `root` if needed. Fails with
    /// [`FetchError::AlreadyRunning`] if another window has them open.
    pub fn open(root: &Path) -> Result<Cache, FetchError> {
        Self::open_within(root, Self::PATIENCE)
    }

    /// Nobody notices this at the start, and a busy PC needs some of it.
    const PATIENCE: Duration = Duration::from_millis(250);

    pub(crate) fn open_within(root: &Path, patience: Duration) -> Result<Cache, FetchError> {
        for name in ["catalogue", "cache", "partial"] {
            claim(&root.join(name))?;
        }
        let lock = open_lock(&root.join("cache/.lock"))?;
        let mut result = lock.try_lock();
        // A program that starts at this moment has a copy of every lock of ours until it really runs.
        let began = Instant::now();
        while matches!(result, Err(TryLockError::WouldBlock)) && began.elapsed() < patience {
            std::thread::sleep(Duration::from_millis(5));
            result = lock.try_lock();
        }
        match result {
            Ok(()) => Ok(Cache { root: root.to_owned(), revoked: BTreeSet::new(), turns: Gate::default(), _lock: lock }),
            Err(TryLockError::WouldBlock) => Err(FetchError::AlreadyRunning),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// These files are never used again, in the cache or new (07, rule T6).
    pub fn revoke(&mut self, hashes: impl IntoIterator<Item = Sha256Hash>) {
        self.revoked.extend(hashes);
    }

    pub fn is_revoked(&self, sha256: &Sha256Hash) -> bool {
        self.revoked.contains(sha256)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn catalogue_file(&self) -> PathBuf {
        self.root.join("catalogue/saved.json")
    }

    /// Every withdrawn file that we ever heard of.
    pub(crate) fn revoked_file(&self) -> PathBuf {
        self.root.join("catalogue/revoked.json")
    }

    /// Where such lists go that can't be read any more. They stay there for good.
    pub(crate) fn damaged_revoked_files(&self) -> impl Iterator<Item = PathBuf> + '_ {
        (1..=9).map(|number| self.root.join(format!("catalogue/revoked-damaged-{number}.json")))
    }

    #[cfg(feature = "recovery")]
    pub(crate) fn recovery_folder(&self) -> PathBuf {
        self.root.join("cache/recovery")
    }

    #[cfg(feature = "recovery")]
    pub(crate) fn full_folder(&self) -> PathBuf {
        self.root.join("cache/full")
    }

    fn blob(&self, sha256: &Sha256Hash) -> PathBuf {
        let name = sha256.to_string();
        self.root.join("cache/blobs").join(name.get(..2).unwrap_or_default()).join(name)
    }

    pub(crate) fn part(&self, name: &str) -> PathBuf {
        self.root.join("partial").join(format!("{name}.part"))
    }

    /// Opens a finished file at its start, after hashing all of it again (07, rule
    /// C2). A wrong or revoked file is deleted. `None` means: download it.
    ///
    /// Use this handle, and do not open the file a second time.
    pub fn use_blob(&self, sha256: &Sha256Hash, size: u64, cancel: &Cancel) -> Result<Option<File>, FetchError> {
        let _turn = self.turn(sha256, cancel)?;
        self.find_blob(sha256, size, cancel)
    }

    /// Waits until no other thread works with this file.
    pub(crate) fn turn(&self, sha256: &Sha256Hash, cancel: &Cancel) -> Result<Slot<'_>, FetchError> {
        self.turns.enter(&sha256.to_string(), 1, cancel)
    }

    /// Waits until no other thread works with the images of macOS. There is one turn for all
    /// of them, because each download deletes old ones.
    #[cfg(feature = "recovery")]
    pub(crate) fn recovery_turn(&self, cancel: &Cancel) -> Result<Slot<'_>, FetchError> {
        self.turns.enter("recovery", 1, cancel)
    }

    /// [`Cache::use_blob`] for a thread that has its [`Cache::turn`].
    pub(crate) fn find_blob(
        &self,
        sha256: &Sha256Hash,
        size: u64,
        cancel: &Cancel,
    ) -> Result<Option<File>, FetchError> {
        let path = self.blob(sha256);
        if self.is_revoked(sha256) {
            remove(&path)?;
            return Err(FetchError::Revoked);
        }
        if !is_plain_file(&path) {
            return Ok(None);
        }
        let mut file = OpenOptions::new().read(true).write(true).open(&path)?;
        if hash_reader(&file, cancel)? != (size, *sha256) {
            drop(file);
            remove(&path)?;
            return Ok(None);
        }
        // Cleaning goes by the time of the last use. If this fails, nothing is lost.
        let _ = file.set_modified(SystemTime::now());
        file.rewind()?;
        Ok(Some(file))
    }

    /// Whether a file of the right size is there. Quick, and not a proof.
    pub(crate) fn has_blob(&self, sha256: &Sha256Hash, size: u64) -> bool {
        let right = |meta: fs::Metadata| meta.is_file() && meta.len() == size;
        !self.is_revoked(sha256) && fs::symlink_metadata(self.blob(sha256)).is_ok_and(right)
    }

    /// Flushes a checked file and moves it into the cache in one step (07, rule D10).
    /// `file` is the open `part`.
    pub(crate) fn keep(&self, file: File, part: &Path, sha256: &Sha256Hash) -> Result<(), FetchError> {
        flush(&file, part)?;
        drop(file);
        let path = self.blob(sha256);
        let folder = path.parent().unwrap_or(&self.root);
        make_folder(&self.root.join("cache/blobs"))?;
        make_folder(folder)?;
        fs::rename(part, &path)?;
        flush_folder(folder);
        remove(&note_of(part))
    }

    /// Bytes of all downloads, finished or not.
    pub fn size(&self) -> Result<u64, FetchError> {
        let mut size = 0u64;
        for file in self.all_files()? {
            size = size.saturating_add(file.bytes);
        }
        Ok(size)
    }

    /// Deletes all downloads, because the person wants the room. Only files with names that we
    /// give, and never the lists of withdrawn files. They are downloaded again when needed.
    pub fn clear(&self) -> Result<Cleaned, FetchError> {
        let mut cleaned = Cleaned::default();
        for file in self.all_files()? {
            remove(&file.path)?;
            cleaned.files = cleaned.files.saturating_add(1);
            cleaned.bytes = cleaned.bytes.saturating_add(file.bytes);
        }
        for folder in self.image_folders()? {
            // It stays if somebody has put something else in it.
            let _ = fs::remove_dir(folder);
        }
        Ok(cleaned)
    }

    fn all_files(&self) -> Result<Vec<OldFile>, FetchError> {
        let now = SystemTime::now();
        let mut files = Vec::new();
        for file in old_files(&self.root.join("partial"), now)? {
            let ours = [".part", ".part.json", ".part.new"].iter().find_map(|end| file.name.strip_suffix(end));
            if ours.map(|name| name.strip_prefix("recovery-").unwrap_or(name)).is_some_and(is_hash) {
                files.push(file);
            }
        }
        for folder in folders(&self.root.join("cache/blobs"))? {
            files.extend(old_files(&folder, now)?.into_iter().filter(|file| is_hash(&file.name)));
        }
        for folder in self.image_folders()? {
            files.extend(old_files(&folder, now)?.into_iter().filter(|file| IMAGE_FILES.contains(&file.name.as_str())));
        }
        Ok(files)
    }

    /// One for each macOS, and unfinished ones.
    fn image_folders(&self) -> Result<Vec<PathBuf>, FetchError> {
        let mut found = folders(&self.root.join("cache/recovery"))?;
        found.extend(folders(&self.root.join("cache/full"))?);
        found.extend(folders(&self.root.join("partial"))?.into_iter().filter(|folder| {
            let name = folder.file_name().and_then(|name| name.to_str());
            name.and_then(|name| name.strip_prefix("recovery-")?.strip_suffix(".new")).is_some_and(is_hash)
        }));
        Ok(found)
    }

    /// Removes old files (07, rule C5): unfinished ones after 14 days, and finished
    /// ones that are not in `needed` after 90 days or above [`Cache::MAX_UNUSED_BYTES`].
    pub fn clean(&self, needed: &BTreeSet<Sha256Hash>, now: SystemTime) -> Result<Cleaned, FetchError> {
        let mut cleaned = Cleaned::default();
        let mut drop_file = |file: &OldFile| -> Result<(), FetchError> {
            remove(&file.path)?;
            cleaned.files = cleaned.files.saturating_add(1);
            cleaned.bytes = cleaned.bytes.saturating_add(file.bytes);
            Ok(())
        };
        for file in old_files(&self.root.join("partial"), now)? {
            let ours = [".part", ".part.json", ".part.new"].iter().find_map(|end| file.name.strip_suffix(end));
            let ours = ours.map(|name| name.strip_prefix("recovery-").unwrap_or(name));
            if ours.is_some_and(is_hash) && file.age > 14 * DAY {
                drop_file(&file)?;
            }
        }
        for folder in folders(&self.root.join("partial"))? {
            let age = now.duration_since(fs::symlink_metadata(&folder)?.modified()?).unwrap_or_default();
            let name = folder.file_name().and_then(|name| name.to_str());
            let ours = name.and_then(|name| name.strip_prefix("recovery-")?.strip_suffix(".new"));
            if ours.is_some_and(is_hash) && age > 14 * DAY {
                fs::remove_dir_all(&folder)?;
            }
        }
        let mut unused = Vec::new();
        for folder in folders(&self.root.join("cache/blobs"))? {
            let spare = |hash: Sha256Hash| !needed.contains(&hash) || self.is_revoked(&hash);
            let files = old_files(&folder, now)?.into_iter();
            unused.extend(files.filter(|file| is_hash(&file.name) && file.name.parse().is_ok_and(spare)));
        }
        unused.sort_by_key(|file| file.age);
        let mut kept = 0u64;
        for file in &unused {
            let total = kept.saturating_add(file.bytes);
            let revoked = file.name.parse().is_ok_and(|hash| self.is_revoked(&hash));
            if revoked || file.age > 90 * DAY || total > Self::MAX_UNUSED_BYTES {
                drop_file(file)?;
            } else {
                kept = total;
            }
        }
        Ok(cleaned)
    }
}

/// Reads and writes the note next to an unfinished file.
fn note_of(part: &Path) -> PathBuf {
    part.with_extension("part.json")
}

impl PartNote {
    pub fn read(part: &Path) -> Option<PartNote> {
        serde_json::from_slice(&read_plain(&note_of(part), 16 * 1024)?).ok()
    }

    pub fn write(note: Option<&PartNote>, part: &Path) -> Result<(), FetchError> {
        match note {
            Some(note) => write_whole(&note_of(part), &serde_json::to_vec(note).unwrap_or_default()),
            None => remove(&note_of(part)),
        }
    }
}

/// Deletes an unfinished file and its note.
pub(crate) fn drop_part(part: &Path) -> Result<(), FetchError> {
    remove(&note_of(part))?;
    remove(part)
}

/// Deletes a file. It is fine if there is none.
pub(crate) fn remove(path: &Path) -> Result<(), FetchError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Opens an unfinished file for reading and writing, and makes it if there is none.
///
/// Nothing outside our folders may change. So a link in this place is removed, not
/// followed, and the same goes for a file that has a second name somewhere else.
pub(crate) fn open_own(path: &Path) -> Result<File, FetchError> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && has_one_name(&meta)) {
        let file = options.open(path)?;
        return if is_itself(&file, path) { Ok(file) } else { Err(swapped()) };
    }
    remove(path)?;
    // This never follows a link and never opens an existing file.
    Ok(options.create_new(true).open(path)?)
}

/// Waits until the disk has a finished file, and makes sure that `path` still is this
/// file. Do this before the file gets its final name.
pub(crate) fn flush(file: &File, path: &Path) -> Result<(), FetchError> {
    file.sync_all()?;
    if is_itself(file, path) { Ok(()) } else { Err(swapped()) }
}

fn swapped() -> FetchError {
    FetchError::Storage(ErrorKind::InvalidData)
}

/// `path` is the open file, not a link to it and not another file by now.
fn is_itself(file: &File, path: &Path) -> bool {
    let (Ok(open), Ok(named)) = (file.metadata(), fs::symlink_metadata(path)) else { return false };
    #[cfg(unix)]
    let same = {
        use std::os::unix::fs::MetadataExt;
        (open.dev(), open.ino()) == (named.dev(), named.ino())
    };
    // The standard library can't tell on Windows.
    #[cfg(not(unix))]
    let same = open.len() == named.len();
    named.is_file() && has_one_name(&named) && same
}

/// Not a hard link. The standard library can't tell on Windows, so there this check
/// finds nothing.
fn has_one_name(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    let one = std::os::unix::fs::MetadataExt::nlink(meta) <= 1;
    #[cfg(not(unix))]
    let one = meta.is_file();
    one
}

/// The content of a small plain file. `None` if it is something else, too long or not
/// readable. A pipe is not opened, because that could wait for ever.
pub(crate) fn read_plain(path: &Path, most: usize) -> Option<Vec<u8>> {
    if !is_plain_file(path) {
        return None;
    }
    read_up_to(File::open(path).ok()?, most)
}

/// Makes a folder inside one of ours. It may be there already, but not as a link.
pub(crate) fn make_folder(path: &Path) -> Result<(), FetchError> {
    match fs::create_dir(path) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error.into()),
        _ if fs::symlink_metadata(path)?.is_dir() => Ok(()),
        _ => Err(FetchError::FolderNotOurs),
    }
}

/// Writes a small file so that it is either the old one or the new one, never half.
pub(crate) fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), FetchError> {
    let new = path.with_extension("new");
    // One may be left from a crash.
    remove(&new)?;
    let mut file = OpenOptions::new().write(true).create_new(true).open(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&new, path)?;
    if let Some(folder) = path.parent() {
        flush_folder(folder);
    }
    Ok(())
}

/// After a sudden power loss, the new name of a file is only safe once its folder is
/// flushed. Windows can't do this and does not need it.
pub(crate) fn flush_folder(folder: &Path) {
    #[cfg(unix)]
    let _ = File::open(folder).and_then(|folder| folder.sync_all());
    #[cfg(not(unix))]
    let _ = folder;
}

/// Something has this name, and be it a link to nowhere.
pub(crate) fn is_there(path: &Path) -> bool {
    !fs::symlink_metadata(path).is_err_and(|error| error.kind() == ErrorKind::NotFound)
}

/// A real file, not a link to one.
pub(crate) fn is_plain_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

/// Creates a folder with our marker. An existing folder must have the marker or be empty.
/// Several windows may do this at the same moment, because it comes before the lock.
fn claim(folder: &Path) -> Result<(), FetchError> {
    let marker = folder.join(MARKER);
    let is_folder = || fs::symlink_metadata(folder).is_ok_and(|meta| meta.is_dir());
    let is_ours = || is_folder() && is_plain_file(&marker);
    if is_ours() {
        return Ok(());
    }
    fs::create_dir_all(folder)?;
    if is_folder() && fs::read_dir(folder)?.next().is_none() {
        match OpenOptions::new().write(true).create_new(true).open(&marker) {
            Ok(mut file) => {
                file.write_all(b"Made by Hackbook. Old files in this folder are deleted automatically.\n")?;
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    // What is in there now may be the marker of another window that was faster.
    if is_ours() { Ok(()) } else { Err(FetchError::FolderNotOurs) }
}

/// A lock file must never be replaced, because another window may hold it. So
/// anything strange in its place is refused.
fn open_lock(path: &Path) -> Result<File, FetchError> {
    let mut options = OpenOptions::new();
    // Windows does not lock a file that was opened only for adding to its end.
    options.read(true).append(true);
    match options.clone().create_new(true).open(path) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        lock => return Ok(lock?),
    }
    if is_plain_file(path) { Ok(options.open(path)?) } else { Err(FetchError::FolderNotOurs) }
}

fn is_hash(name: &str) -> bool {
    name.parse::<Sha256Hash>().is_ok_and(|hash| hash.to_string() == name)
}

struct OldFile {
    path: PathBuf,
    name: String,
    bytes: u64,
    age: Duration,
}

/// Plain files directly in `folder`. Links are not followed.
fn old_files(folder: &Path, now: SystemTime) -> Result<Vec<OldFile>, FetchError> {
    let mut files = Vec::new();
    for item in entries(folder)? {
        let meta = fs::symlink_metadata(item.path())?;
        if let (true, Ok(name)) = (meta.is_file(), item.file_name().into_string()) {
            let age = now.duration_since(meta.modified()?).unwrap_or_default();
            files.push(OldFile { path: item.path(), name, bytes: meta.len(), age });
        }
    }
    Ok(files)
}

/// Real folders directly in `folder`.
pub(crate) fn folders(folder: &Path) -> Result<Vec<PathBuf>, FetchError> {
    let mut folders = Vec::new();
    for item in entries(folder)? {
        if item.file_type()?.is_dir() {
            folders.push(item.path());
        }
    }
    Ok(folders)
}

fn entries(folder: &Path) -> Result<Vec<fs::DirEntry>, FetchError> {
    match fs::read_dir(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        items => Ok(items?.collect::<Result<_, _>>()?),
    }
}
