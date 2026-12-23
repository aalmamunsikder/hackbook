//! A made-up stick that is only a folder. For the screen tests of the app, and for people
//! who work on the app without a stick to lose. It is not in release builds: see `lib.rs`.
//!
//! It never talks to the system about drives. All it touches are folders beside its own
//! description, and "erasing" only gives the old folder another name:
//!
//! ```json
//! { "sticks": [ { "folder": "stick", "name": "SanDisk Ultra", "sizeBytes": 32000000000, "pluggedIn": 1 } ] }
//! ```
//!
//! The file is read again every time. Another number in `pluggedIn` means that the stick was
//! taken out and put back in, and 0 means that it is not there. The other fields are in
//! [`Described`]. The second partition of a stick is a file beside the folder.

use std::any::Any;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hackbook_types::{RelPath, Tri};
use serde::Deserialize;

use crate::drive::{
    create_file, device_at, Area, Drive, DriveError, Drives, Facts, Hardware, Identity, Mounted, NewArea, NewVolume, Output, Part,
    Reading, Volume, Watch,
};
use crate::rules::{AREA_KIND, PART_KIND, PART_START};

/// One stick in the description.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Described {
    /// Beside the description. Made if it is missing.
    folder: String,
    name: String,
    size_bytes: u64,
    /// 0 if it is not there. Every other number is one time of plugging it in.
    plugged_in: u64,
    #[serde(default = "yes")]
    removable: bool,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    encrypted: bool,
    /// Makes one step fail.
    #[serde(default)]
    fault: Option<Fault>,
    /// Waits after every piece that is written, so that a screen can show the progress.
    #[serde(default)]
    pause_millis: u64,
}

const fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fault {
    /// Another program uses it, so it can't be unmounted.
    Busy,
    /// The system does not allow erasing.
    Refused,
    /// The person does not type the password for the second partition.
    NoPassword,
    /// Formatting fails after the erase.
    Format,
    /// Writing fails.
    Write,
    /// A file is always wrong when it is read back.
    Damaged,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Description {
    sticks: Vec<Described>,
}

/// What a description can't say, because it changes while a stick is made.
#[derive(Default)]
struct Now {
    is_empty: bool,
    is_mounted: bool,
}

/// Drives that are folders.
pub struct FolderSticks {
    description: PathBuf,
    now: Mutex<BTreeMap<String, Now>>,
}

impl FolderSticks {
    pub fn new(description: &Path) -> Self {
        FolderSticks { description: description.to_owned(), now: Mutex::default() }
    }

    fn described(&self) -> Result<Vec<Described>, DriveError> {
        let text = fs::read(&self.description).map_err(|_| DriveError::NoService)?;
        let all: Description = serde_json::from_slice(&text).map_err(|_| DriveError::NoService)?;
        // Only plain names, so that nothing outside of our own folder can be meant.
        let is_plain = |s: &Described| s.folder.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !s.folder.is_empty();
        if all.sticks.iter().all(is_plain) { Ok(all.sticks) } else { Err(DriveError::NoService) }
    }

    fn one(&self, name: &str) -> Result<Described, DriveError> {
        let all = self.described()?;
        all.into_iter().find(|stick| stick.folder == name && stick.plugged_in > 0).ok_or(DriveError::Gone)
    }

    fn beside(&self, name: &str) -> PathBuf {
        self.description.with_file_name(name)
    }

    fn now(&self) -> MutexGuard<'_, BTreeMap<String, Now>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The id of the partition is kept beside the folder, so that a stick that we made is
    /// still ours when the app starts again.
    fn id_file(&self, name: &str) -> PathBuf {
        self.beside(&format!("{name}.partition"))
    }

    fn drive(&self, stick: &Described) -> Result<Drive, DriveError> {
        let folder = self.beside(&stick.folder);
        fs::create_dir_all(&folder).map_err(|_| DriveError::Failed)?;
        let number = device_at(&folder).ok_or(DriveError::Failed)?;
        let mut now = self.now();
        let now = now.entry(stick.folder.clone()).or_default();
        let made = fs::read_to_string(self.id_file(&stick.folder)).ok();
        // The first partition, and the size and the id of the second.
        let mut words = made.iter().flat_map(|text| text.split(' '));
        let (made, second) = (words.next().map(str::to_owned), words.next().and_then(|size| size.parse::<u64>().ok()).zip(words.next()));
        let whole = stick.size_bytes.saturating_sub(PART_START);
        let size = if made.is_some() { crate::rules::partition_size(stick.size_bytes, second.map_or(0, |(size, _)| size)) } else { whole };
        let uuid = made.unwrap_or_else(|| "folder".to_owned());
        let volume = Volume {
            object: stick.folder.clone(),
            number,
            part: Some(Part { number: 1, offset: PART_START, size, kind: PART_KIND.to_owned(), uuid, container: false }),
            size,
            usage: "filesystem".to_owned(),
            kind: "vfat".to_owned(),
            version: "FAT32".to_owned(),
            label: "STICK".to_owned(),
            uuid: String::new(),
            mounts: if now.is_mounted || stick.fault == Some(Fault::Busy) { vec![folder] } else { Vec::new() },
            can_mount: true,
            ignored: false,
        };
        let area = second.map(|(bytes, uuid)| Volume {
            object: format!("{}.area", stick.folder),
            part: Some(Part {
                number: 2,
                offset: PART_START.saturating_add(size),
                size: bytes,
                kind: AREA_KIND.to_owned(),
                uuid: uuid.to_owned(),
                container: false,
            }),
            size: bytes,
            usage: String::new(),
            kind: String::new(),
            version: String::new(),
            label: String::new(),
            mounts: Vec::new(),
            can_mount: false,
            ..volume.clone()
        });
        let hardware = Hardware {
            drive: stick.folder.clone(),
            block: stick.folder.clone(),
            number,
            id: stick.folder.clone(),
            vendor: String::new(),
            model: stick.name.clone(),
            revision: String::new(),
            serial: String::new(),
            size: stick.size_bytes,
            sector: 512,
            seen_at: stick.plugged_in,
            medium_at: stick.plugged_in,
        };
        let facts = Facts {
            whole_disk: Tri::Yes,
            in_use: Tri::No,
            usb: Tri::Yes,
            removable: stick.removable.into(),
            has_medium: Tri::Yes,
            size: Some(stick.size_bytes),
            read_only: stick.read_only.into(),
            sector: Some(512),
            encrypted: stick.encrypted.into(),
            important: Tri::No,
            spins: Tri::Unknown,
            shared: Tri::No,
        };
        let volumes = if now.is_empty { Vec::new() } else { [Some(volume), area].into_iter().flatten().collect() };
        Ok(Drive::new(hardware, facts, volumes, "gpt".to_owned()))
    }

    fn all(&self) -> Result<Vec<Drive>, DriveError> {
        self.described()?.iter().filter(|stick| stick.plugged_in > 0).map(|stick| self.drive(stick)).collect()
    }

    fn set_mounted(&self, name: &str, mounted: bool) {
        self.now().entry(name.to_owned()).or_default().is_mounted = mounted;
    }
}

impl Drives for FolderSticks {
    fn read(&self) -> Result<Reading, DriveError> {
        Ok(Reading { drives: self.all()?, unclear: Vec::new(), service: "folders".to_owned() })
    }

    fn wait_for_change(&self, limit: Duration) {
        std::thread::sleep(limit.min(Duration::from_millis(300)));
    }

    fn watch(&self, drive: &Drive) -> Box<dyn Watch> {
        let hardware = &drive.identity.hardware;
        let own = FolderSticks::new(&self.description);
        Box::new(FolderWatch { own, name: hardware.block.clone(), plugged_in: hardware.seen_at })
    }

    fn mount(&self, volume: &str, read_only: bool) -> Result<Mounted, DriveError> {
        let stick = self.one(volume)?;
        let folder = self.beside(volume);
        if read_only && stick.fault == Some(Fault::Damaged) {
            let file = folder.join("EFI/OC/OpenCore.efi");
            let bytes = fs::read(&file).unwrap_or_default();
            if let Some((first, rest)) = bytes.split_first() {
                fs::write(&file, [&[first ^ 1], rest].concat()).map_err(|_| DriveError::Failed)?;
            }
        }
        let number = device_at(&folder).ok_or(DriveError::Failed)?;
        self.set_mounted(volume, true);
        Ok(Mounted { folder, number })
    }

    fn unmount(&self, volume: &str) -> Result<(), DriveError> {
        if self.one(volume)?.fault == Some(Fault::Busy) {
            return Err(DriveError::Busy);
        }
        self.set_mounted(volume, false);
        Ok(())
    }

    fn erase(&self, drive: &Identity) -> Result<(), DriveError> {
        let name = &drive.hardware.block;
        if self.one(name)?.fault == Some(Fault::Refused) {
            return Err(DriveError::Refused);
        }
        // Nothing is deleted, not even here.
        let old = (1..1000).map(|n| self.beside(&format!("{name}.erased-{n}"))).find(|path| !path.exists());
        fs::rename(self.beside(name), old.ok_or(DriveError::Failed)?).map_err(|_| DriveError::Failed)?;
        fs::create_dir(self.beside(name)).map_err(|_| DriveError::Failed)?;
        std::thread::sleep(Duration::from_millis(self.one(name)?.pause_millis));
        self.now().entry(name.clone()).or_default().is_empty = true;
        Ok(())
    }

    fn ask_for_area(&self, drive: &Identity) -> Result<(), DriveError> {
        if self.one(&drive.hardware.block)?.fault == Some(Fault::NoPassword) { Err(DriveError::Refused) } else { Ok(()) }
    }

    fn open_area(&self, drive: &Identity, _area: &NewArea, volume: &str) -> Result<Box<dyn Area + '_>, DriveError> {
        let stick = self.one(&drive.hardware.block)?;
        let file = File::options().read(true).write(true).open(self.beside(volume)).map_err(|_| DriveError::Failed)?;
        Ok(Box::new(SlowFile { file, pause: Duration::from_millis(stick.pause_millis), fails: false }))
    }

    fn make_volume(&self, drive: &Identity, new: &NewVolume, area: Option<&NewArea>) -> Result<String, DriveError> {
        let name = &drive.hardware.block;
        if self.one(name)?.fault == Some(Fault::Format) {
            return Err(DriveError::Failed);
        }
        let mut text = new.uuid.clone();
        if let Some(area) = area {
            text = format!("{text} {} {}", area.size, area.uuid);
            File::create(self.beside(&format!("{name}.area"))).and_then(|file| file.set_len(area.size)).map_err(|_| DriveError::Failed)?;
        }
        fs::write(self.id_file(name), text).map_err(|_| DriveError::Failed)?;
        self.now().entry(name.clone()).or_default().is_empty = false;
        Ok(name.clone())
    }

    fn release(&self, drive: &Identity) -> Result<(), DriveError> {
        self.one(&drive.hardware.block).map(drop)
    }

    fn keep_awake(&self) -> Option<Box<dyn Any + Send>> {
        None
    }

    fn create(&self, on: &Mounted, path: &RelPath) -> io::Result<Box<dyn Output>> {
        let name = on.folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let stick = self.one(&name).map_err(|_| io::ErrorKind::NotFound)?;
        let file = create_file(on, path)?;
        Ok(Box::new(SlowFile { file, pause: Duration::from_millis(stick.pause_millis), fails: stick.fault == Some(Fault::Write) }))
    }
}

struct FolderWatch {
    own: FolderSticks,
    name: String,
    plugged_in: u64,
}

impl Watch for FolderWatch {
    fn is_gone(&self) -> bool {
        !self.own.one(&self.name).is_ok_and(|stick| stick.plugged_in == self.plugged_in)
    }
}

struct SlowFile {
    file: File,
    pause: Duration,
    fails: bool,
}

impl Write for SlowFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.fails {
            return Err(io::ErrorKind::StorageFull.into());
        }
        std::thread::sleep(self.pause);
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Area for SlowFile {
    fn put(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(at))?;
        self.write_all(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }

    fn get(&mut self, at: u64, bytes: &mut [u8]) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(at))?;
        self.file.read_exact(bytes)
    }
}

impl Output for SlowFile {
    fn flush_to_stick(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }
}
