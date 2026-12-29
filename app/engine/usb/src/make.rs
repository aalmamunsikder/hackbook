//! Making a new stick: check, erase, write, read back (07, 7.5 and 7.6).

use std::cell::Cell;
use std::io;
use std::time::{Duration, Instant};

use hackbook_offline::Installer;
use hackbook_types::{MacRelease, MessageKey, RelPath};
use serde::{Deserialize, Serialize};

use crate::contents::look;
use crate::drive::{Area, Drive, DriveError, NewArea, NewVolume, Volume, Watch};
use crate::error::{Problem, StickState, UsbError};
use crate::load::{bytes, length, Load, StickFile, BOOT_FILE};
use crate::marker::{Marker, MarkerState};
use crate::progress::{Counter, Run, Step, StickEvent, Stop};
use crate::rules::{partition_size, Room, AREA_KIND, LABEL, PART_KIND, PART_START};
use crate::sticks::{random_uuid, Confirmed, Sticks, Task};
use crate::write::{find_drive, lost, wait_for_loss, Stick};

/// So long the system may take to show what we have just made.
const SETTLE_LIMIT: Duration = Duration::from_secs(10);
const SETTLE_PAUSE: Duration = Duration::from_millis(200);
/// The desktop opens a new volume by itself, maybe right before the stick is let go.
const RELEASE_TRIES: u32 = 6;
const RELEASE_PAUSE: Duration = Duration::from_millis(500);
/// So long the system may take to tell that a stick is gone which it could not let go.
const GONE_LIMIT: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 1000 });
const GONE_PAUSE: Duration = Duration::from_millis(20);
/// So much of the second partition may wait in the memory of the system.
const AREA_UNFLUSHED: u64 = 32 << 20;

/// The stick is written, and every file on it was read back and compared. Nobody has started
/// a PC with it, so never say more than that.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Made {
    pub what: MadeWhat,
    /// `BuildInfo::id` of the startup files that are on it now. After a repair these can be other ones than the newest.
    pub build_id: String,
    pub release: MacRelease,
    /// The whole installer of macOS is on it, so it needs no internet.
    pub whole: bool,
    /// The stick can be pulled out. Otherwise the person has to eject it first.
    pub released: bool,
    /// Everything was written and checked, and then the stick was gone before we let it go.
    pub gone: bool,
    /// It came and went before the job, something had to be written once more, or it did not answer in time. What is
    /// on it was read back and is right, but the person must know.
    pub unsteady: bool,
    /// Only after an update: the person had changed the startup files, so the old ones were
    /// kept on the stick in the folder with this name.
    pub kept_old: Option<String>,
    /// Only after a repair: files that did not fit were moved to the folder with this name. They may be damaged.
    pub aside: Option<String>,
    /// Only after a repair: the guide or a program for macOS was lost, so it is not on the stick.
    pub incomplete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MadeWhat {
    NewStick,
    Updated,
    /// An interrupted update was finished.
    RepairedNew,
    /// An interrupted update was taken back.
    RepairedOld,
}

impl Made {
    /// What to tell the person, in this order. The texts are in [`crate::texts`].
    pub fn messages(&self) -> Vec<MessageKey> {
        let what = match self.what {
            MadeWhat::NewStick => "usb.done.newStick",
            MadeWhat::Updated => "usb.done.updated",
            MadeWhat::RepairedNew => "usb.done.repairedNew",
            MadeWhat::RepairedOld => "usb.done.repairedOld",
        };
        let all = [
            Some(what),
            // Pulling it out too early is the only thing that can still go wrong.
            (!self.released).then_some("usb.done.ejectFirst"),
            self.gone.then_some("usb.done.gone"),
            self.unsteady.then_some("usb.done.unsteady"),
            self.kept_old.is_some().then_some("usb.done.keptOld"),
            self.aside.is_some().then_some("usb.done.setAside"),
            self.incomplete.then_some("usb.done.incomplete"),
            (self.released && !self.gone).then_some("usb.done.released"),
        ];
        all.into_iter().flatten().map(MessageKey::from_static).collect()
    }
}

/// How the job let go of the stick.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ending {
    Released,
    /// The computer still holds it.
    Held,
    /// It is not there any more.
    Gone,
}

impl Sticks {
    /// Erases the confirmed stick and makes the installer. `listener` gets every event on
    /// this thread, so it should be quick. Everything that can fail before the erase is done
    /// before the erase.
    pub fn make(
        &self,
        confirmed: Confirmed,
        load: &Load<'_>,
        stop: &Stop,
        listener: &dyn Fn(&StickEvent),
    ) -> Result<Made, UsbError> {
        let _working = self.start_work()?;
        self.accept(&confirmed, Task::Erase)?;
        let mut state = StickState::NothingChanged;
        let made = self.new_stick(&confirmed, load, &Run { stop, listener }, &mut state);
        self.note_end(&confirmed.identity.hardware, made).map_err(|problem| UsbError { problem, state })
    }

    fn new_stick(
        &self,
        confirmed: &Confirmed,
        load: &Load<'_>,
        run: &Run<'_>,
        state: &mut StickState,
    ) -> Result<Made, Problem> {
        run.step(Step::CheckFiles, Some(load.bytes()), |counter| load.check(counter))?;
        let watch = run.step(Step::CheckStick, None, |_| self.free_stick(confirmed, load.needed()))?;
        // Held until the end, on every way out.
        let _awake = self.drives.keep_awake();
        let new = run.step(Step::Erase, None, |_| self.erase(confirmed, load.needed(), &*watch, state))?;

        let mut stick = self.stick(confirmed, &*watch, new.first);
        let area = new.area.map(|(area, volume)| (area.uuid.clone(), self.drives.open_area(&confirmed.identity, &area, &volume).map_err(no_password)));
        let written = write_all(&mut stick, area, load, run, state);
        if written.is_err() {
            // It must not start a PC. If this fails too, the text still says "not ready".
            let _ = disarm(&mut stick, load);
            let _ = stick.unmount();
        }
        written?;
        let unsteady = stick.is_unsteady();
        let ending = run.step(Step::Finish, None, |_| Ok(self.finish(&mut stick, confirmed, load.whole.is_some())))?;
        Ok(Made {
            what: MadeWhat::NewStick,
            build_id: load.info().id.clone(),
            release: load.info().release,
            whole: load.whole.is_some(),
            released: ending != Ending::Held,
            gone: ending == Ending::Gone,
            unsteady,
            kept_old: None,
            aside: None,
            incomplete: false,
        })
    }

    /// Checks that this is still the stick, begins to watch it, and unmounts its volumes.
    pub(crate) fn free_stick(&self, confirmed: &Confirmed, needed: impl Into<Room>) -> Result<Box<dyn Watch>, Problem> {
        let needed = needed.into();
        // First without a question: nobody should say yes to something that can't be done.
        self.recheck(confirmed, needed)?;
        self.drives.ask_first()?;
        if needed.area > 0 {
            self.drives.ask_for_area(&confirmed.identity).map_err(no_password)?;
        }
        let drive = self.recheck(confirmed, needed)?;
        let watch = self.drives.watch(&drive);
        // Files can come at any time, also after the question was answered.
        let now = look(&*self.drives, &drive)?;
        let same = if confirmed.task == Task::Erase { confirmed.seen.is_still(&now) } else { now.marker == confirmed.marker };
        if !same {
            return Err(Problem::NewFiles);
        }
        for volume in &drive.volumes {
            for _ in &volume.mounts {
                match self.drives.unmount(&volume.object) {
                    Ok(()) | Err(DriveError::NotMounted) => {}
                    Err(DriveError::Failed) => return Err(Problem::Busy),
                    Err(error) => return Err(error.into()),
                }
            }
        }
        Ok(watch)
    }

    /// The last look, the point of no return, and the new partition.
    fn erase(
        &self,
        confirmed: &Confirmed,
        needed: Room,
        watch: &dyn Watch,
        state: &mut StickState,
    ) -> Result<New, Problem> {
        let size = partition_size(confirmed.identity.hardware.size, needed.area);
        let new = NewVolume {
            offset: PART_START,
            size,
            kind: PART_KIND,
            uuid: random_uuid()?,
            label: LABEL,
        };
        let area = match needed.area {
            0 => None,
            bytes => Some(NewArea { offset: PART_START.saturating_add(size), size: bytes, kind: AREA_KIND, uuid: random_uuid()? }),
        };
        let drive = self.recheck(confirmed, needed)?;
        // The service does not tell of every mount, so the kernel has a say too.
        if drive.kernel_mounts || drive.volumes.iter().any(|volume| !volume.mounts.is_empty()) {
            return Err(Problem::Busy);
        }
        watch.still_there()?;
        // Nothing may come between the look above and this call.
        let erased = self.drives.erase(&confirmed.identity);
        let result = match erased {
            Ok(()) => {
                *state = StickState::Erased;
                self.format(confirmed, needed, watch, &new, area)
            }
            // The system asks for permission before it begins, and without a service or a stick
            // nothing begins. The writer on Windows also looks for BitLocker and open volumes before.
            Err(
                error @ (DriveError::Refused
                | DriveError::NotRunning
                | DriveError::Gone
                | DriveError::Encrypted
                | DriveError::Mounted),
            ) => return Err(error.into()),
            Err(_) => {
                *state = StickState::MaybeErased;
                Err(Problem::Format)
            }
        };
        result.map_err(|problem| self.after_erase(confirmed, watch, problem))
    }

    /// Makes the partitions on the empty stick.
    fn format(
        &self,
        confirmed: &Confirmed,
        needed: Room,
        watch: &dyn Watch,
        new: &NewVolume,
        area: Option<NewArea>,
    ) -> Result<New, Problem> {
        if self.drives.waits_after_erase() {
            watch.still_there()?;
        } else {
            self.settle(confirmed, needed, watch, |drive| {
                (drive.table_kind == "gpt" && drive.volumes.is_empty()).then_some(true)
            })?;
        }
        let made = self.drives.make_volume(&confirmed.identity, new, area.as_ref()).map_err(|_| Problem::Format)?;
        let drive = self.settle(confirmed, needed, watch, |drive| {
            if drive.volumes.len() != 1 + usize::from(area.is_some()) {
                return None;
            }
            if let Some(area) = &area {
                let part = at(drive, area.offset)?.part.as_ref()?;
                if (part.size, part.kind.as_str()) != (area.size, area.kind) || part.uuid.is_empty() {
                    return Some(false);
                }
            }
            let volume = at(drive, new.offset)?;
            let part = volume.part.as_ref()?;
            // The system reads the new file system a moment later.
            if volume.kind.is_empty() || !volume.can_mount {
                return None;
            }
            Some(
                volume.object == made
                    && (part.offset, part.size, part.kind.as_str()) == (new.offset, new.size, new.kind)
                    && !part.uuid.is_empty()
                    && volume.usage == "filesystem"
                    && volume.kind == "vfat"
                    && volume.version == "FAT32",
            )
        })?;
        // An older service ignores the id that we asked for, so take the real one.
        let real = |offset| at(&drive, offset).and_then(|volume| Some((volume.object.clone(), volume.part.as_ref()?.uuid.clone()))).ok_or(Problem::Format);
        let area = match area {
            Some(area) => {
                let (volume, uuid) = real(area.offset)?;
                Some((NewArea { uuid, ..area }, volume))
            }
            None => None,
        };
        Ok(New { first: (made, real(new.offset)?.1), area })
    }

    /// Waits until the stick looks as it should. `None` means "not yet", `false` means "wrong".
    fn settle(
        &self,
        confirmed: &Confirmed,
        needed: Room,
        watch: &dyn Watch,
        is_ready: impl Fn(&Drive) -> Option<bool>,
    ) -> Result<Drive, Problem> {
        let start = Instant::now();
        loop {
            watch.still_there()?;
            // For a moment the system and the kernel may not agree. That is "not yet" too.
            match self.recheck_hardware(confirmed, needed, false) {
                Ok(drive) => match is_ready(&drive) {
                    Some(true) => return Ok(drive),
                    Some(false) => return Err(Problem::Format),
                    None => {}
                },
                // The same if it can't be read right now. `still_there` knows when it was really pulled out.
                Err(Problem::NotAllowed(_) | Problem::Removed) => {}
                Err(problem) => return Err(problem),
            }
            if start.elapsed() > SETTLE_LIMIT {
                return Err(Problem::Format);
            }
            std::thread::sleep(SETTLE_PAUSE);
        }
    }

    fn after_erase(&self, confirmed: &Confirmed, watch: &dyn Watch, problem: Problem) -> Problem {
        if problem == Problem::NoService {
            return problem;
        }
        let gone = || lost(&*self.drives, watch, &confirmed.identity.hardware, &confirmed.service);
        wait_for_loss(gone).unwrap_or(if problem == Problem::Changed { problem } else { Problem::Format })
    }

    pub(crate) fn stick<'a>(&'a self, confirmed: &Confirmed, watch: &'a dyn Watch, volume: (String, String)) -> Stick<'a> {
        Stick {
            drives: &*self.drives,
            watch,
            hardware: confirmed.identity.hardware.clone(),
            service: confirmed.service.clone(),
            volume: volume.0,
            uuid: volume.1,
            mounted: None,
            unsteady: Cell::new(self.has_left(&confirmed.identity.hardware)),
            errors: self.drives.errors(&confirmed.identity.hardware.block),
            lost: Cell::new(None),
            waited: Cell::new(false),
        }
    }

    /// Everything is written and checked. If this fails, the person ejects the stick. `whole`: there is a second partition.
    pub(crate) fn finish(&self, stick: &mut Stick<'_>, confirmed: &Confirmed, whole: bool) -> Ending {
        match stick.unmount() {
            Ok(()) => {}
            Err(Problem::Removed) => return Ending::Gone,
            Err(_) => return held(stick.watch),
        }
        if !whole {
            return if self.drives.release(&confirmed.identity).is_ok() { Ending::Released } else { held(stick.watch) };
        }
        // The volume with the installer is one that the desktop may open by itself.
        for _ in 0..RELEASE_TRIES {
            for volume in self.volumes(confirmed).iter().filter(|volume| !volume.mounts.is_empty()) {
                let _ = self.drives.unmount(&volume.object);
            }
            if self.drives.release(&confirmed.identity).is_ok() {
                return Ending::Released;
            }
            if stick.watch.is_gone() {
                return Ending::Gone;
            }
            std::thread::sleep(RELEASE_PAUSE);
        }
        held(stick.watch)
    }

    fn volumes(&self, confirmed: &Confirmed) -> Vec<Volume> {
        let drives = self.drives.read().map(|reading| reading.drives).unwrap_or_default();
        find_drive(&drives, &confirmed.identity.hardware).map(|drive| drive.volumes.clone()).unwrap_or_default()
    }
}

/// The system could not let the stick go. Maybe because it is gone, and it says so only a moment later.
fn held(watch: &dyn Watch) -> Ending {
    let start = Instant::now();
    while !watch.is_gone() {
        if start.elapsed() > GONE_LIMIT {
            return Ending::Held;
        }
        std::thread::sleep(GONE_PAUSE);
    }
    Ending::Gone
}

/// The new partitions.
struct New {
    /// Name in the service, and id.
    first: (String, String),
    /// The second one, with its name in the service.
    area: Option<(NewArea, String)>,
}

fn at(drive: &Drive, offset: u64) -> Option<&Volume> {
    drive.volumes.iter().find(|volume| volume.part.as_ref().is_some_and(|part| part.offset == offset))
}

fn no_password(error: DriveError) -> Problem {
    if error == DriveError::Refused { Problem::NoPassword } else { error.into() }
}

type OpenArea<'a> = (String, Result<Box<dyn Area + 'a>, Problem>);

/// In the order of rule V1, and then everything back from the stick. The marker says that the
/// stick is complete only after that.
fn write_all(stick: &mut Stick<'_>, area: Option<OpenArea<'_>>, load: &Load<'_>, run: &Run<'_>, state: &mut StickState) -> Result<(), Problem> {
    let (macos, startup): (Vec<&StickFile>, Vec<&StickFile>) = load.files.iter().partition(|file| file.is_macos());
    let id = area.as_ref().map(|(uuid, _)| uuid.clone());
    let marker = |state| Marker::new(load.info(), &stick.uuid.clone(), id.as_deref(), &load.files, state);
    let (begin, complete) = (marker(MarkerState::Incomplete), marker(MarkerState::Complete));

    stick.mount(false)?;
    *state = StickState::PartlyWritten;
    stick.write_marker(&begin)?;
    let mut area = area.map(|(_, opened)| opened).transpose()?;
    let whole = load.whole.map_or(0, Installer::bytes);
    if !macos.is_empty() {
        run.step(Step::CopyMacos, Some(bytes(macos.iter().copied()).saturating_add(whole)), |counter| {
            macos.iter().try_for_each(|file| stick.write(file, &file.path, counter))?;
            if let (Some(area), Some(installer)) = (&mut area, load.whole) {
                fill(stick, &mut **area, installer, counter)?;
            }
            Ok(())
        })?;
    }
    run.step(Step::CopyStartup, Some(bytes(startup.iter().copied())), |counter| {
        startup.iter().try_for_each(|file| stick.write(file, &file.path, counter))?;
        stick.flush()
    })?;
    run.step(Step::CheckCopy, Some(load.bytes().saturating_add(whole)), |counter| {
        let files: Vec<(RelPath, &StickFile)> = load.files.iter().map(|file| (file.path.clone(), file)).collect();
        stick.verify("", &files, counter)?;
        if let (Some(mut area), Some(installer)) = (area, load.whole) {
            compare(stick, &mut *area, installer, counter)?;
        }
        // The marker is not in the list.
        stick.has_marker(&begin)?;
        counter.check()?;
        // Only now: a stick that is pulled out before must never count as finished.
        stick.mount(false)?;
        stick.finish_with(&complete)?;
        counter.check()
    })
}

/// The errors of [`Installer::write`] can only be those of files, so ours goes around it.
fn walk(installer: &Installer, mut take: impl FnMut(u64, &[u8]) -> Result<(), Problem>) -> Result<(), Problem> {
    let mut why = Problem::Files;
    let done = installer.write(&mut |at: u64, bytes: &[u8]| {
        take(at, bytes).map_err(|problem| {
            why = problem;
            io::ErrorKind::Other.into()
        })
    });
    done.map_err(|_| why)
}

/// Writes the second partition.
fn fill(stick: &Stick<'_>, area: &mut dyn Area, installer: &Installer, counter: &mut Counter<'_>) -> Result<(), Problem> {
    stick.check()?;
    let mut unflushed = 0_u64;
    walk(installer, |at, bytes| {
        stick.watch.still_there()?;
        area.put(at, bytes).map_err(|_| stick.reason(Problem::Write))?;
        unflushed = unflushed.saturating_add(length(bytes));
        if unflushed >= AREA_UNFLUSHED {
            area.flush().map_err(|_| stick.reason(Problem::Write))?;
            unflushed = 0;
        }
        counter.add(length(bytes), installer.app())
    })?;
    area.flush().map_err(|_| stick.reason(Problem::Write))
}

/// Reads the second partition back. A wrong piece is written once more, and then it has to be right (rule V5).
fn compare(stick: &Stick<'_>, area: &mut dyn Area, installer: &Installer, counter: &mut Counter<'_>) -> Result<(), Problem> {
    let mut found = Vec::new();
    walk(installer, |at, bytes| {
        stick.watch.still_there()?;
        found.resize(bytes.len(), 0);
        let mut is_right = |area: &mut dyn Area| area.get(at, &mut found).is_ok() && found == bytes;
        if !is_right(area) {
            stick.unsteady.set(true);
            area.put(at, bytes).and_then(|()| area.flush()).map_err(|_| stick.reason(Problem::Verify))?;
            if !is_right(area) {
                return Err(stick.reason(Problem::Verify));
            }
        }
        counter.add(length(bytes), installer.app())
    })
}

/// Takes away the file that the firmware starts, and says in the marker that the stick is
/// not complete.
fn disarm(stick: &mut Stick<'_>, load: &Load<'_>) -> Result<(), Problem> {
    stick.mount(false)?;
    stick.remove_file(&BOOT_FILE.parse().map_err(|_| Problem::Write)?)?;
    stick.write_marker(&Marker::new(load.info(), &stick.uuid, None, &load.files, MarkerState::Incomplete))?;
    stick.flush()
}
