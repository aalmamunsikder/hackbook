//! The side with administrator rights. It lives for one job, believes nothing that the app says about a drive, and ends
//! when the app closes the pipe. Then Windows opens every volume again that it held.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_sys::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_DISK_CREATE_DISK, IOCTL_DISK_DELETE_DRIVE_LAYOUT,
    IOCTL_DISK_SET_DRIVE_LAYOUT_EX, IOCTL_DISK_UPDATE_PROPERTIES,
};

use super::facts::{self, reading, Entry};
use super::pipe::{Answer, Ask, Second, ARGUMENT, AREA_PIECE, LONGEST, PIPE};
use super::system::{self, meaning, Closed, Handle};
use crate::drive::{Drive, DriveError, Hardware};
use crate::fat32::{Fat32, PIECE};
use crate::rules::{partition_size, verdict, Allowed, Block, Verdict, AREA_KIND, LABEL, PART_KIND, PART_START};
use crate::sticks::random_uuid;

/// Other programs look at a drive for a moment, above all when it is new. Two seconds.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(200);
/// So long Windows may take to show the new volume.
const NEW_LIMIT: Duration = Duration::from_secs(20);

/// `true` if this process was started as the writer, also if it could not do anything.
pub(crate) fn run_if_asked() -> bool {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    if !arguments.iter().any(|argument| argument == ARGUMENT) {
        return false;
    }
    let texts: Vec<&str> = arguments.iter().filter_map(|argument| argument.to_str()).collect();
    match texts.as_slice() {
        [ARGUMENT, name] => run(name, false),
        #[cfg(debug_assertions)]
        [ARGUMENT, name, super::pipe::IMAGES] => run(name, true),
        _ => {}
    }
    true
}

fn run(name: &str, images: bool) {
    if !name.starts_with(PIPE) {
        return;
    }
    let Ok(pipe) = Handle::pipe(name) else { return };
    if !system::is_from_us(&pipe) {
        return;
    }
    let mut work = Work { images, held: Vec::new(), closed: Closed::new(), area: None };
    let mut lines = BufReader::new(&pipe);
    loop {
        let mut line = String::new();
        match (&mut lines).take(LONGEST).read_line(&mut line) {
            Ok(length) if length > 0 && line.ends_with('\n') => {}
            _ => return,
        }
        // Something that we don't know: then the app is not ours.
        let Ok(ask) = serde_json::from_str::<Ask>(&line) else { return };
        // The bytes come in any case, so they have to be taken out of the pipe in any case.
        let mut more = Aligned::new(0);
        if let Ask::Put { length, .. } | Ask::Get { length, .. } = ask {
            let Some(length) = usize::try_from(length).ok().filter(|_| length <= AREA_PIECE && length % 4096 == 0) else { return };
            more = Aligned::new(length);
            let Some(bytes) = more.first(length) else { return };
            if matches!(ask, Ask::Put { .. }) && lines.read_exact(bytes).is_err() {
                return;
            }
        }
        let reads = matches!(ask, Ask::Get { .. });
        let done = work.do_it(ask, &mut more);
        let Ok(mut answer) = serde_json::to_vec(&done) else { return };
        answer.push(b'\n');
        if reads && done.is_ok() {
            answer.extend_from_slice(more.all());
        }
        if (&pipe).write_all(&answer).is_err() {
            return;
        }
    }
}

struct Work {
    images: bool,
    /// Volumes that nobody else can open as long as they are in here.
    held: Vec<(String, Handle)>,
    closed: Closed,
    /// Our second partition: the disk, and where it begins and how long it is.
    area: Option<(Handle, u64, u64)>,
}

impl Work {
    /// `more` are the bytes of [`Ask::Put`] and [`Ask::Get`].
    fn do_it(&mut self, ask: Ask, more: &mut Aligned) -> Answer {
        match ask {
            Ask::Close { volume } => self.close(volume),
            Ask::Open { volume } => {
                let before = self.held.len();
                self.held.retain(|(name, _)| *name != volume);
                self.closed.remove(&volume);
                if self.held.len() < before { Ok(String::new()) } else { Err(DriveError::NotMounted) }
            }
            Ask::Flush { volume } => {
                self.drive_with(&volume)?;
                open_volume(&volume)?.flush_all().map_err(meaning)?;
                Ok(String::new())
            }
            Ask::Erase { disk } => self.erase(&disk),
            Ask::Make { disk, uuid, second } => self.make(&disk, &uuid, second),
            Ask::Area { disk, uuid } => {
                self.area = None;
                let (drive, handle) = self.open(&disk)?;
                let parts = drive.volumes.iter().filter_map(|volume| volume.part.as_ref());
                let part = parts.into_iter().find(|part| part.uuid == uuid && part.kind == AREA_KIND).ok_or(DriveError::Gone)?;
                self.area = Some((handle, part.offset, part.size));
                Ok(String::new())
            }
            Ask::Put { at, .. } => {
                let mut disk = self.in_area(at, more.all().len())?;
                disk.write_all(more.all()).map_err(|_| DriveError::Failed)?;
                Ok(String::new())
            }
            Ask::Get { at, .. } => {
                let mut disk = self.in_area(at, more.all().len())?;
                disk.read_exact(more.all_mut()).map_err(|_| DriveError::Failed)?;
                Ok(String::new())
            }
            Ask::FlushArea => {
                let (disk, _, _) = self.area.as_ref().ok_or(DriveError::Gone)?;
                disk.flush_all().map_err(meaning)?;
                Ok(String::new())
            }
        }
    }

    /// The disk, at this place of our second partition. Never outside of it.
    fn in_area(&self, at: u64, length: usize) -> Result<&Handle, DriveError> {
        let (disk, from, size) = self.area.as_ref().ok_or(DriveError::Gone)?;
        let end = u64::try_from(length).ok().and_then(|length| at.checked_add(length));
        if at % 4096 != 0 || end.is_none_or(|end| end > *size) {
            return Err(DriveError::Refused);
        }
        disk.seek(from.saturating_add(at)).map_err(meaning)?;
        Ok(disk)
    }

    fn read(&self) -> Result<Vec<Drive>, DriveError> {
        Ok(reading(&system::snapshot(&[], &self.closed, self.images)?, self.images).drives)
    }

    /// Exactly this drive, and the rules allow it. The app has checked more: the size, and that the person plugged it in.
    fn allowed(&self, is_it: impl Fn(&Drive) -> bool) -> Result<Drive, DriveError> {
        let drive = self.read()?.into_iter().find(is_it).ok_or(DriveError::Gone)?;
        match verdict(&drive.facts, 0, true, Allowed::ExternalToo) {
            Verdict::Eligible => Ok(drive),
            Verdict::Blocked(Block::Encrypted) => Err(DriveError::Encrypted),
            _ => Err(DriveError::Refused),
        }
    }

    fn drive_with(&self, volume: &str) -> Result<Drive, DriveError> {
        self.allowed(|drive| drive.volumes.iter().any(|own| own.object == volume))
    }

    fn close(&mut self, volume: String) -> Answer {
        if self.closed.contains_key(&volume) {
            return Err(DriveError::NotMounted);
        }
        self.drive_with(&volume)?;
        // What is on it, before nobody can ask any more.
        let now = system::snapshot(&[], &self.closed, self.images)?;
        let files = now.volumes.into_iter().flatten().find(|own| own.name == volume).ok_or(DriveError::Gone)?.files;
        let handle = open_volume(&volume)?;
        // Fails for a volume without a file system, and that has nothing to flush.
        let _ = handle.flush_all();
        let mut tries = 0_u32;
        while let Err(error) = handle.ask(FSCTL_LOCK_VOLUME, &[], 0) {
            tries = tries.saturating_add(1);
            if tries >= TRIES {
                // This is what Windows says if somebody has a file open.
                return Err(if error == ERROR_ACCESS_DENIED { DriveError::Busy } else { meaning(error) });
            }
            sleep(PAUSE);
        }
        handle.ask(FSCTL_DISMOUNT_VOLUME, &[], 0).map_err(meaning)?;
        self.closed.insert(volume.clone(), files);
        self.held.push((volume, handle));
        Ok(String::new())
    }

    /// Opens the disk for writing, and makes sure that it is the one that was meant.
    fn open(&self, disk: &Hardware) -> Result<(Drive, Handle), DriveError> {
        let drive = self.allowed(|drive| drive.identity.hardware == *disk)?;
        let handle = Handle::to_change(&disk.id).map_err(meaning)?;
        let same = handle.number().map(u64::from) == Some(disk.number) && system::arrived(&disk.id) == Some(disk.seen_at);
        if same { Ok((drive, handle)) } else { Err(DriveError::Gone) }
    }

    fn erase(&mut self, disk: &Hardware) -> Answer {
        self.area = None;
        let (drive, handle) = self.open(disk)?;
        if drive.volumes.iter().any(|volume| !volume.mounts.is_empty()) {
            return Err(DriveError::Mounted);
        }
        let starts = drive.volumes.iter().filter_map(|volume| volume.part.as_ref()).map(|part| part.offset);
        for start in [0].into_iter().chain(starts) {
            if facts::is_bitlocker(&first_bytes(&handle, start)?) {
                return Err(DriveError::Encrypted);
            }
        }
        let table = facts::new_table(&random_uuid().map_err(|_| DriveError::Refused)?).ok_or(DriveError::Refused)?;

        // From here on, what was on the drive is gone. An old table that can't be removed is overwritten anyway.
        let _ = handle.ask(IOCTL_DISK_DELETE_DRIVE_LAYOUT, &[], 0);
        let made = again(|| handle.ask(IOCTL_DISK_CREATE_DISK, &table, 0)).map_err(|_| DriveError::Failed);
        self.held.clear();
        self.closed.clear();
        made?;
        let _ = handle.ask(IOCTL_DISK_UPDATE_PROPERTIES, &[], 0);
        Ok(String::new())
    }

    fn make(&mut self, disk: &Hardware, uuid: &str, second: Option<Second>) -> Answer {
        let (drive, handle) = self.open(disk)?;
        if drive.table_kind != "gpt" || !drive.volumes.is_empty() {
            return Err(DriveError::Failed);
        }
        let area = second.as_ref().map_or(0, |second| second.size);
        let size = partition_size(disk.size, area);
        if area % (1 << 20) != 0 || size == 0 {
            return Err(DriveError::Failed);
        }
        let mut serial = [0; 4];
        getrandom::fill(&mut serial).map_err(|_| DriveError::Failed)?;
        let files = Fat32::new(PART_START, size, u32::from_le_bytes(serial), LABEL).ok_or(DriveError::Failed)?;
        let empty = system::layout(&handle).ok_or(DriveError::Failed)?;
        let mut entries = vec![Entry { offset: PART_START, size, kind: PART_KIND, uuid }];
        entries.extend(second.iter().map(|own| Entry { offset: PART_START.saturating_add(size), size: own.size, kind: AREA_KIND, uuid: &own.uuid }));
        let table = facts::partitions(&empty, &entries).ok_or(DriveError::Failed)?;

        // First the file system, while no volume is there that Windows would protect. So Windows finds it complete.
        let mut buffer = Aligned::new(PIECE);
        files.write(|at, bytes| {
            handle.seek(PART_START.saturating_add(at)).map_err(meaning)?;
            let piece = buffer.first(bytes.len()).ok_or(DriveError::Failed)?;
            piece.copy_from_slice(bytes);
            (&handle).write_all(piece).map_err(|_| DriveError::Failed)
        })?;
        handle.flush_all().map_err(meaning)?;
        again(|| handle.ask(IOCTL_DISK_SET_DRIVE_LAYOUT_EX, &table, 0)).map_err(meaning)?;
        let _ = handle.ask(IOCTL_DISK_UPDATE_PROPERTIES, &[], 0);
        drop(handle);

        let start = Instant::now();
        while start.elapsed() < NEW_LIMIT {
            let now = system::snapshot(&[], &self.closed, self.images)?;
            let ours = |on: &[(u32, u64, u64)]| matches!(on, [(on, from, _)] if (u64::from(*on), *from) == (disk.number, PART_START));
            if let Some(volume) = now.volumes.into_iter().flatten().find(|volume| ours(&volume.on)) {
                return Ok(volume.name);
            }
            sleep(PAUSE);
        }
        Err(DriveError::Failed)
    }
}

/// Another program may have the drive for a moment.
fn again<T, E>(mut step: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    for _ in 1..TRIES {
        if let Ok(done) = step() {
            return Ok(done);
        }
        sleep(PAUSE);
    }
    step()
}

fn open_volume(name: &str) -> Result<Handle, DriveError> {
    // Without the last character, the name means the volume and not its main folder.
    Handle::to_change(name.strip_suffix('\\').unwrap_or(name)).map_err(meaning)
}

fn first_bytes(disk: &Handle, at: u64) -> Result<Vec<u8>, DriveError> {
    let mut buffer = Aligned::new(4096);
    let bytes = buffer.first(4096).ok_or(DriveError::Refused)?;
    disk.seek(at).map_err(meaning)?;
    let mut disk = disk;
    // Nothing was changed yet, and a drive that can't be read is not a good one.
    disk.read_exact(bytes).map_err(|_| DriveError::Refused)?;
    Ok(bytes.to_vec())
}

/// Whole drives accept only memory that starts at certain addresses. Which ones depends on the driver, and the start of a
/// page is right for all of them.
struct Aligned {
    bytes: Vec<u8>,
    start: usize,
    size: usize,
}

impl Aligned {
    const PAGE: usize = 4096;

    fn new(size: usize) -> Self {
        let bytes = vec![0_u8; size.saturating_add(Self::PAGE)];
        let start = bytes.as_ptr().align_offset(Self::PAGE);
        Aligned { bytes, start, size }
    }

    /// Everything that was asked for in `new`.
    fn all(&self) -> &[u8] {
        self.bytes.get(self.start..self.start.saturating_add(self.size)).unwrap_or_default()
    }

    fn all_mut(&mut self) -> &mut [u8] {
        self.bytes.get_mut(self.start..self.start.saturating_add(self.size)).unwrap_or_default()
    }

    fn first(&mut self, length: usize) -> Option<&mut [u8]> {
        self.bytes.get_mut(self.start..self.start.checked_add(length)?)
    }
}
