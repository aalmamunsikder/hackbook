//! What the rules and the job know about a drive, and the only way to touch one.

use std::any::Any;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use hackbook_types::{RelPath, Tri};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::Problem;

/// Who a drive is. Compared before every step that changes something (07, P4).
///
/// It holds serial numbers and device paths, so it prints as `[hidden]`.
#[derive(Clone, PartialEq, Eq)]
pub struct Identity {
    pub(crate) hardware: Hardware,
    /// SHA-256 of everything that is known about the volumes. Changes with the erase.
    pub(crate) table: [u8; 32],
}

/// The part of [`Identity`] that stays the same when the drive is erased.
///
/// The only JSON of it goes from the app to its own writer on Windows.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Hardware {
    /// The name of the drive in the service of the system.
    pub drive: String,
    /// The name of the whole disk in the same service. Only this one is ever erased.
    pub block: String,
    pub number: u64,
    pub id: String,
    pub vendor: String,
    pub model: String,
    pub revision: String,
    pub serial: String,
    pub size: u64,
    pub sector: u32,
    /// When the system saw the drive, and when it saw its medium.
    pub seen_at: u64,
    pub medium_at: u64,
}

impl Hardware {
    /// "SanDisk Ultra". Empty if the drive doesn't say.
    pub fn name(&self) -> String {
        let (vendor, model) = (clean(&self.vendor), clean(&self.model));
        if model.starts_with(&vendor) { model } else { format!("{vendor} {model}").trim().to_owned() }
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[hidden]")
    }
}

impl fmt::Debug for Hardware {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[hidden]")
    }
}

/// A text from a drive as it can be shown: one line, no control characters, no characters
/// that turn the direction of the writing, and not endless.
pub(crate) fn clean(text: &str) -> String {
    let odd = |c: char| {
        c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let line: String = text.chars().map(|c| if odd(c) { ' ' } else { c }).collect();
    let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut short: String = words.chars().take(60).collect();
    if short.len() < words.len() {
        short.push_str("...");
    }
    short
}

/// Everything the rules look at (07, U2). What could not be read is `Unknown` or `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// One whole physical disk, not a partition, image, RAID or the like.
    pub whole_disk: Tri,
    /// The running system, this app or its files use a part of it.
    pub in_use: Tri,
    /// All sources say that it is connected by USB.
    pub usb: Tri,
    pub removable: Tri,
    pub has_medium: Tri,
    /// In bytes, and all sources agree.
    pub size: Option<u64>,
    pub read_only: Tri,
    /// Logical sector size in bytes.
    pub sector: Option<u32>,
    pub encrypted: Tri,
    /// An installed system or a backup.
    pub important: Tri,
    /// A volume that also uses another disk, or that could.
    pub shared: Tri,
    /// It has turning disks inside. Only for its picture: many USB cases don't say it, or say it wrongly.
    pub spins: Tri,
}

/// One partition, or the whole disk if it has a file system without partitions.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Volume {
    /// The name in the service of the system.
    pub object: String,
    pub number: u64,
    pub part: Option<Part>,
    pub size: u64,
    /// `filesystem`, `crypto`, `raid`, `other`, or empty if the system knows nothing.
    pub usage: String,
    /// `vfat`, `ntfs` and so on.
    pub kind: String,
    pub version: String,
    pub label: String,
    pub uuid: String,
    pub mounts: Vec<PathBuf>,
    pub can_mount: bool,
    /// The system was told to leave it alone, so nobody sees it.
    pub ignored: bool,
}

/// Where a partition is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    pub number: u32,
    pub offset: u64,
    pub size: u64,
    pub kind: String,
    pub uuid: String,
    /// Only holds other partitions.
    pub container: bool,
}

impl fmt::Debug for Volume {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Volume").field("kind", &self.kind).field("size", &self.size).finish_non_exhaustive()
    }
}

/// One drive as it is right now.
#[derive(Clone, Debug)]
pub struct Drive {
    pub(crate) identity: Identity,
    pub(crate) facts: Facts,
    pub(crate) volumes: Vec<Volume>,
    /// `gpt`, `dos`, or empty.
    pub(crate) table_kind: String,
    /// The kernel uses the disk or a part of it in some folder. The volumes may not know of it.
    pub(crate) kernel_mounts: bool,
}

impl Drive {
    /// In macOS, Hackbook writes no sticks.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(crate) fn new(hardware: Hardware, facts: Facts, volumes: Vec<Volume>, table_kind: String) -> Self {
        let mut lines = vec![table_kind.clone()];
        for v in &volumes {
            let place = v.part.as_ref().map(|p| (p.number, p.offset, p.size, &p.kind, &p.uuid, p.container));
            // Debug puts quotes around every text, so two different lists can't look the same.
            lines.push(format!("{:?}", (&v.object, v.number, place, v.size, &v.usage, &v.kind, &v.version, &v.uuid)));
        }
        lines.sort();
        let table = Sha256::digest(lines.join("\n")).into();
        Drive { identity: Identity { hardware, table }, facts, volumes, table_kind, kernel_mounts: false }
    }
}

/// All drives at one moment.
#[derive(Clone, Default)]
pub struct Reading {
    pub(crate) drives: Vec<Drive>,
    /// Drives of which not even the size or the disk was clear, by their name in the service.
    /// They are only counted.
    pub(crate) unclear: Vec<String>,
    /// Which run of the service told us. After a restart it reports every drive as new.
    pub(crate) service: String,
}

impl fmt::Debug for Reading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Reading({} drives, {} unclear)", self.drives.len(), self.unclear.len())
    }
}

/// A volume in a folder.
#[derive(Clone, PartialEq, Eq)]
pub struct Mounted {
    pub(crate) folder: PathBuf,
    /// The device number that every file in it must have.
    pub(crate) number: u64,
}

impl fmt::Debug for Mounted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Mounted([hidden])")
    }
}

/// The one partition that we make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewVolume {
    pub(crate) offset: u64,
    pub(crate) size: u64,
    /// Lower case, as in the partition table.
    pub(crate) kind: &'static str,
    pub(crate) uuid: String,
    pub(crate) label: &'static str,
}

/// The second partition, right behind the first. It holds the whole installer of macOS in a format that neither Linux
/// nor Windows can make by itself, so it is written byte by byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewArea {
    pub(crate) offset: u64,
    pub(crate) size: u64,
    pub(crate) kind: &'static str,
    pub(crate) uuid: String,
}

/// An open [`NewArea`]. Nothing outside of it can be reached. All places and lengths are multiples of 4096.
pub trait Area {
    fn put(&mut self, at: u64, bytes: &[u8]) -> io::Result<()>;
    /// Returns when the stick has the bytes. What is read after this comes from the stick and not from the memory of the
    /// system.
    fn flush(&mut self) -> io::Result<()>;
    fn get(&mut self, at: u64, bytes: &mut [u8]) -> io::Result<()>;
}

/// What the system answered. No texts of the system, because they hold names and paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum DriveError {
    #[error("making a stick is not there yet on this system")]
    NotYetHere,
    #[error("the drive service of the system does not answer")]
    NoService,
    /// So it has not even heard the question.
    #[error("there is no drive service")]
    NotRunning,
    #[error("the system does not allow it")]
    Refused,
    #[error("another program is using the volume")]
    Busy,
    #[error("the volume is mounted already")]
    Mounted,
    #[error("the volume is not mounted")]
    NotMounted,
    #[error("the drive is gone")]
    Gone,
    /// Seen only by the writer, right before it would begin.
    #[error("the drive is encrypted")]
    Encrypted,
    #[error("the system could not do it")]
    Failed,
}

/// A new file on the stick.
pub trait Output: Write {
    /// Returns when the stick has the bytes, not only the memory of the system.
    fn flush_to_stick(&mut self) -> io::Result<()>;
}

impl Output for File {
    fn flush_to_stick(&mut self) -> io::Result<()> {
        self.sync_all()
    }
}

/// Tells whether a drive was taken out since the watch began.
pub trait Watch: Send {
    fn is_gone(&self) -> bool;
    /// Nobody can tell any more.
    fn is_deaf(&self) -> bool {
        false
    }
}

impl dyn Watch + '_ {
    pub(crate) fn still_there(&self) -> Result<(), Problem> {
        if self.is_gone() {
            Err(Problem::Removed)
        } else if self.is_deaf() {
            Err(Problem::NoService)
        } else {
            Ok(())
        }
    }
}

/// The drives of a computer. The rules and the order of the steps are not in here: an
/// implementation only does what it is told, and never tries again or in another way.
///
/// On Windows a second process with administrator rights does the work (07, 7.4). It does the checks of
/// `erase` once more by itself.
pub trait Drives: Send + Sync {
    /// Reads all drives. Changes nothing.
    fn read(&self) -> Result<Reading, DriveError>;
    /// Waits until something may have changed, or until `limit` is over.
    fn wait_for_change(&self, limit: Duration);
    fn watch(&self, drive: &Drive) -> Box<dyn Watch>;
    /// Asks the person for everything that the system wants to know before a drive can be changed. Comes before the
    /// last look at the drive, because files can arrive while the question is open.
    fn ask_first(&self) -> Result<(), DriveError> {
        Ok(())
    }
    /// Without programs, devices and special rights.
    fn mount(&self, volume: &str, read_only: bool) -> Result<Mounted, DriveError>;
    /// Never by force.
    fn unmount(&self, volume: &str) -> Result<(), DriveError>;
    /// Everything on the drive is gone after this. Leaves an empty partition table.
    fn erase(&self, drive: &Identity) -> Result<(), DriveError>;
    /// Finds out whether an [`Area`] could be written, before anything is erased. On Linux the system asks for the
    /// password of the computer here.
    fn ask_for_area(&self, _drive: &Identity) -> Result<(), DriveError> {
        Ok(())
    }
    /// Makes one partition with FAT32 and gives its name in the service. With `area`, there is an empty second one.
    fn make_volume(&self, drive: &Identity, new: &NewVolume, area: Option<&NewArea>) -> Result<String, DriveError>;
    /// `volume` is its name in the service.
    fn open_area(&self, drive: &Identity, area: &NewArea, volume: &str) -> Result<Box<dyn Area + '_>, DriveError>;
    /// Makes it safe to take the stick out.
    fn release(&self, drive: &Identity) -> Result<(), DriveError>;
    /// The computer does not go to sleep until this is dropped. `None` if it can't be asked.
    fn keep_awake(&self) -> Option<Box<dyn Any + Send>>;

    /// How often the drive did not answer in time since it was plugged in, as the system has counted it. Only for comparing two
    /// moments. `None` if nobody counts. `disk` is the name of the whole disk in the service.
    fn errors(&self, _disk: &str) -> Option<u64> {
        None
    }

    /// [`Self::make_volume`] itself waits until the drive is ready after the erase, and knows better than a look from outside
    /// when that is.
    fn waits_after_erase(&self) -> bool {
        false
    }

    /// Where the last job stopped, with the number that the system gave. For a report, not for the person.
    fn where_it_stopped(&self) -> Option<String> {
        None
    }

    /// The job is over, in whatever way. Gives back everything that was taken for it.
    fn done(&self) {}

    /// Everything that was written to this volume is on the stick after this.
    fn flush(&self, _volume: &str, on: &Mounted) -> io::Result<()> {
        flush_volume(&on.folder)
    }

    /// A new file below a mounted volume. Fails if it is there, or if the folder does not
    /// belong to that volume any more.
    fn create(&self, on: &Mounted, path: &RelPath) -> io::Result<Box<dyn Output>> {
        create_file(on, path).map(|file| Box::new(file) as Box<dyn Output>)
    }
}

pub(crate) fn create_file(on: &Mounted, path: &RelPath) -> io::Result<File> {
    // Looked at before, so that nothing is made in a folder that the stick has left, and
    // after, because the stick could have left it in between.
    belongs(on, device_at(&on.folder))?;
    let file = OpenOptions::new().write(true).create_new(true).open(on.folder.join(path.as_str()))?;
    belongs(on, device_of(&file))?;
    Ok(file)
}

/// The folder still shows this volume and not the drive below it.
pub(crate) fn is_there(on: &Mounted) -> bool {
    fs::symlink_metadata(&on.folder).is_ok_and(|data| data.is_dir()) && belongs(on, device_at(&on.folder)).is_ok()
}

fn belongs(on: &Mounted, device: Option<u64>) -> io::Result<()> {
    if device == Some(on.number) { Ok(()) } else { Err(io::ErrorKind::NotFound.into()) }
}

/// The number of the volume that a folder is on. A link is not followed.
#[cfg(unix)]
pub(crate) fn device_at(folder: &Path) -> Option<u64> {
    fs::symlink_metadata(folder).ok().map(|data| std::os::unix::fs::MetadataExt::dev(&data))
}

#[cfg(unix)]
fn device_of(file: &File) -> Option<u64> {
    file.metadata().ok().map(|data| std::os::unix::fs::MetadataExt::dev(&data))
}

#[cfg(windows)]
pub(crate) use crate::windows::system::{device_at, device_of, free_bytes, used_bytes};

/// Bytes that can still be written.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn free_bytes(folder: &Path) -> Option<u64> {
    let stat = rustix::fs::statvfs(folder).ok()?;
    stat.f_bavail.checked_mul(stat.f_frsize)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn used_bytes(folder: &Path) -> Option<u64> {
    let stat = rustix::fs::statvfs(folder).ok()?;
    stat.f_blocks.checked_sub(stat.f_bfree)?.checked_mul(stat.f_frsize)
}

#[cfg(target_os = "linux")]
fn flush_volume(folder: &Path) -> io::Result<()> {
    Ok(rustix::fs::syncfs(File::open(folder)?)?)
}

/// Nothing is written there yet.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub(crate) fn free_bytes(_: &Path) -> Option<u64> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub(crate) fn used_bytes(_: &Path) -> Option<u64> {
    None
}

/// macOS has no such step for a single drive, so all of them get their bytes.
#[cfg(target_os = "macos")]
fn flush_volume(_: &Path) -> io::Result<()> {
    rustix::fs::sync();
    Ok(())
}

/// Every file was flushed by itself. The rest needs the rights of an administrator on Windows: see `windows::client`.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn flush_volume(_: &Path) -> io::Result<()> {
    Ok(())
}
