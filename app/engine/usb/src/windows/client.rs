//! The side of the app.

use std::any::Any;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::facts::{reading, still_the_same, Files};
use super::pipe::{Answer, Ask, Reply, Second, ARGUMENT, LONGEST, PIPE};
use super::system::{self, Closed, Handle, Listener};
use crate::drive::{Area, Drive, DriveError, Drives, Hardware, Identity, Mounted, NewArea, NewVolume, Reading, Watch};
use crate::sticks::random_uuid;

/// The writer connects as soon as it runs. The time in which Windows asks the person does not count.
const START_LIMIT: Duration = Duration::from_secs(30);
/// Opening a volume that was closed takes a moment.
const OPEN_LIMIT: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(100);
const LOOK_AGAIN: Duration = Duration::from_millis(400);

pub(crate) struct WindowsDrives {
    ours: Vec<PathBuf>,
    images: bool,
    /// Held while the writer works.
    writer: Mutex<Option<Writer>>,
    closed: Mutex<Closed>,
    /// What was there when the drives were read the last time.
    there: Mutex<Vec<u16>>,
    /// The drive was let go, with everything on it closed.
    leaving: AtomicBool,
    /// The drive that this job has erased.
    erased: Mutex<Option<Hardware>>,
    stopped: Mutex<Option<String>>,
}

struct Writer {
    process: Handle,
    pipe: BufReader<Connection>,
    /// See [`Reply::at`].
    at: Option<String>,
}

/// `Read` is only there for a borrowed handle.
struct Connection(Handle);

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (&self.0).read(buffer)
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Writer {
    fn start(images: bool) -> Result<Self, DriveError> {
        // 122 random bits, so nobody can wait behind the name.
        let name = format!("{PIPE}{}", random_uuid().map_err(|_| DriveError::NotRunning)?);
        let listener = Listener::new(&name)?;
        #[allow(unused_mut)]
        let mut arguments = format!("{ARGUMENT} {name}");
        #[cfg(debug_assertions)]
        if images {
            arguments = format!("{arguments} {}", super::pipe::IMAGES);
        }
        #[cfg(not(debug_assertions))]
        let _ = images;
        let process = system::start_as_administrator(&arguments)?;
        let pipe = listener.wait_for(&process, START_LIMIT)?;
        Ok(Writer { process, pipe: BufReader::new(Connection(pipe)), at: None })
    }

    fn ask(&mut self, ask: &Ask) -> Answer {
        self.ask_with(ask, &[])
    }

    /// `more` is what [`Ask::Put`] announces.
    fn ask_with(&mut self, ask: &Ask, more: &[u8]) -> Answer {
        let mut line = serde_json::to_vec(ask).map_err(|_| DriveError::Failed)?;
        line.push(b'\n');
        let mut pipe = &self.pipe.get_ref().0;
        pipe.write_all(&line).and_then(|()| pipe.write_all(more)).map_err(|_| DriveError::NoService)?;
        let mut answer = String::new();
        (&mut self.pipe).take(LONGEST).read_line(&mut answer).map_err(|_| DriveError::NoService)?;
        let reply: Reply = serde_json::from_str(&answer).map_err(|_| DriveError::NoService)?;
        if reply.done.is_err() {
            self.at = reply.at;
        }
        reply.done
    }
}

impl WindowsDrives {
    pub fn of_this_computer(ours: &[PathBuf]) -> Self {
        system::hold_own_program();
        WindowsDrives {
            ours: ours.to_vec(),
            images: false,
            writer: Mutex::default(),
            closed: Mutex::default(),
            there: Mutex::default(),
            leaving: AtomicBool::new(false),
            erased: Mutex::default(),
            stopped: Mutex::default(),
        }
    }

    /// A disk that is a file counts as a USB drive. Not in release builds.
    #[cfg(debug_assertions)]
    pub fn with_images(ours: &[PathBuf]) -> Self {
        WindowsDrives { images: true, ..Self::of_this_computer(ours) }
    }

    /// The writer, started if this is the first step of the job that needs it.
    fn writer(&self) -> Result<MutexGuard<'_, Option<Writer>>, DriveError> {
        let mut writer = lock(&self.writer);
        if writer.is_none() {
            *lock(&self.stopped) = None;
            *writer = Some(Writer::start(self.images)?);
        }
        Ok(writer)
    }

    fn ask(&self, ask: &Ask) -> Answer {
        let mut writer = self.writer()?;
        writer.as_mut().map_or(Err(DriveError::NotRunning), |writer| writer.ask(ask))
    }

    fn end_writer(&self) {
        if let Some(Writer { process, pipe, at }) = lock(&self.writer).take() {
            *lock(&self.stopped) = at;
            drop(pipe);
            system::wait_for_end(&process, Duration::from_secs(10));
        }
        lock(&self.closed).clear();
    }

    fn volume(&self, name: &str) -> Result<(Files, Option<PathBuf>), DriveError> {
        let reading = system::snapshot(&self.ours, &lock(&self.closed).clone(), self.images)?;
        let found = reading.volumes.into_iter().flatten().find(|volume| volume.name == name).ok_or(DriveError::Gone)?;
        let letter = found.places.iter().find(|place| super::facts::is_letter(place));
        let folder = PathBuf::from(letter.unwrap_or(&found.name));
        Ok((found.files, (!found.closed).then_some(folder)))
    }
}

impl Drives for WindowsDrives {
    fn read(&self) -> Result<Reading, DriveError> {
        let closed = lock(&self.closed).clone();
        *lock(&self.there) = system::everything_there();
        let mut now = reading(&system::snapshot(&self.ours, &closed, self.images)?, self.images);
        if let Some(erased) = &*lock(&self.erased) {
            still_the_same(&mut now, erased);
        }
        Ok(now)
    }

    fn wait_for_change(&self, limit: Duration) {
        let (start, before) = (Instant::now(), lock(&self.there).clone());
        while system::everything_there() == before {
            let left = limit.saturating_sub(start.elapsed());
            if left.is_zero() {
                return;
            }
            std::thread::sleep(left.min(LOOK_AGAIN));
        }
    }

    fn watch(&self, drive: &Drive) -> Box<dyn Watch> {
        let hardware = &drive.identity.hardware;
        Box::new(StillThere {
            path: hardware.id.clone(),
            arrived: hardware.seen_at,
            gone: AtomicBool::new(false),
            looked: Mutex::new(None),
        })
    }

    fn ask_first(&self) -> Result<(), DriveError> {
        self.writer().map(drop)
    }

    /// Windows can't open a volume only for reading. But nothing of it is left in the memory of the system after it was
    /// closed, and that is what reading back needs.
    fn mount(&self, volume: &str, _read_only: bool) -> Result<Mounted, DriveError> {
        if !lock(&self.closed).contains_key(volume) {
            return Err(DriveError::Mounted);
        }
        self.ask(&Ask::Open { volume: volume.to_owned() })?;
        lock(&self.closed).remove(volume);
        let start = Instant::now();
        loop {
            if let (_, Some(folder)) = self.volume(volume)? {
                if let Some(number) = system::device_at(&folder) {
                    return Ok(Mounted { folder, number });
                }
            }
            if start.elapsed() > OPEN_LIMIT {
                return Err(DriveError::Failed);
            }
            std::thread::sleep(PAUSE);
        }
    }

    fn unmount(&self, volume: &str) -> Result<(), DriveError> {
        // Everything was closed before the drive was let go. Closing again would need the writer, and so another
        // question for the password of the administrator.
        if self.leaving.load(Ordering::SeqCst) || lock(&self.closed).contains_key(volume) {
            return Err(DriveError::NotMounted);
        }
        // Nobody can ask that while it is closed.
        let (files, _) = self.volume(volume)?;
        self.ask(&Ask::Close { volume: volume.to_owned() })?;
        lock(&self.closed).insert(volume.to_owned(), files);
        Ok(())
    }

    fn erase(&self, drive: &Identity) -> Result<(), DriveError> {
        let answer = self.ask(&Ask::Erase { disk: drive.hardware.clone() });
        if answer.is_ok() {
            // They are gone.
            lock(&self.closed).clear();
            *lock(&self.erased) = Some(drive.hardware.clone());
        }
        answer.map(drop)
    }

    fn make_volume(&self, drive: &Identity, new: &NewVolume, area: Option<&NewArea>) -> Result<String, DriveError> {
        let second = area.map(|area| Second { size: area.size, uuid: area.uuid.clone() });
        self.ask(&Ask::Make { disk: drive.hardware.clone(), uuid: new.uuid.clone(), second })
    }

    fn open_area(&self, drive: &Identity, area: &NewArea, volume: &str) -> Result<Box<dyn Area + '_>, DriveError> {
        // Windows may show it as a volume without a file system. Then nobody else gets it from here on.
        let is_open = self.volume(volume).is_ok() && !lock(&self.closed).contains_key(volume);
        if is_open {
            self.unmount(volume)?;
        }
        self.ask(&Ask::Area { disk: drive.hardware.clone(), uuid: area.uuid.clone() })?;
        Ok(Box::new(WriterArea(self)))
    }

    fn release(&self, drive: &Identity) -> Result<(), DriveError> {
        // Everything is on the drive since the volume was closed. Now nobody may hold it.
        self.end_writer();
        self.leaving.store(true, Ordering::SeqCst);
        let mut result = Err(DriveError::Failed);
        for _ in 0..5 {
            result = system::eject(&drive.hardware.id);
            if result != Err(DriveError::Busy) {
                break;
            }
            std::thread::sleep(LOOK_AGAIN);
        }
        result
    }

    fn keep_awake(&self) -> Option<Box<dyn Any + Send>> {
        system::keep_awake("Making a USB stick").map(|awake| Box::new(awake) as Box<dyn Any + Send>)
    }

    fn waits_after_erase(&self) -> bool {
        true
    }

    fn where_it_stopped(&self) -> Option<String> {
        lock(&self.stopped).clone()
    }

    fn done(&self) {
        self.end_writer();
        *lock(&self.erased) = None;
        self.leaving.store(false, Ordering::SeqCst);
    }

    fn flush(&self, volume: &str, _on: &Mounted) -> io::Result<()> {
        self.ask(&Ask::Flush { volume: volume.to_owned() }).map(drop).map_err(io::Error::other)
    }
}

struct WriterArea<'a>(&'a WindowsDrives);

impl WriterArea<'_> {
    fn with<T>(&self, work: impl FnOnce(&mut Writer) -> io::Result<T>) -> io::Result<T> {
        work(lock(&self.0.writer).as_mut().ok_or(io::ErrorKind::NotConnected)?)
    }
}

fn length(bytes: &[u8]) -> io::Result<u32> {
    u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidInput.into())
}

impl Area for WriterArea<'_> {
    fn put(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let ask = Ask::Put { at, length: length(bytes)? };
        self.with(|writer| writer.ask_with(&ask, bytes).map(drop).map_err(io::Error::other))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.with(|writer| writer.ask(&Ask::FlushArea).map(drop).map_err(io::Error::other))
    }

    /// Whole drives are read without the memory of the system.
    fn get(&mut self, at: u64, bytes: &mut [u8]) -> io::Result<()> {
        let ask = Ask::Get { at, length: length(bytes)? };
        self.with(|writer| {
            writer.ask(&ask).map_err(io::Error::other)?;
            writer.pipe.read_exact(bytes)
        })
    }
}

/// Asked before every piece that is written, so it does not look every time.
struct StillThere {
    path: String,
    arrived: u64,
    gone: AtomicBool,
    looked: Mutex<Option<Instant>>,
}

impl Watch for StillThere {
    fn is_gone(&self) -> bool {
        let mut looked = lock(&self.looked);
        if !self.gone.load(Ordering::SeqCst) && looked.is_none_or(|at| at.elapsed() > LOOK_AGAIN) {
            let same = system::arrived(&self.path) == Some(self.arrived) && system::has_medium(&self.path) != Some(false);
            self.gone.store(!same, Ordering::SeqCst);
            *looked = Some(Instant::now());
        }
        self.gone.load(Ordering::SeqCst)
    }
}
