//! The screen "Pick the stick": which sticks there are, which one was just plugged in,
//! what is on it, and what the person has confirmed (07, 7.2 and 7.3).
//!
//! The window only ever gets random names. Which drive a name means is known only here.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hackbook_types::{MacRelease, Message, MessageKey, Severity};
use serde::{Deserialize, Serialize};

use crate::contents::{look, Look};
use crate::drive::{clean, Drive, Drives, Hardware, Identity, Reading};
use crate::error::{block_words, Problem, UsbError};
use crate::marker::Marker;
use crate::rules::{is_enough, is_external, is_ssd, size_text, smallest_stick, verdict, Allowed, Block, Contents, Hide, Needed, Room, Verdict};
use crate::write::find_drive;

/// So long after it was plugged in, a stick may be used.
const ARRIVAL_LIMIT: Duration = Duration::from_secs(15 * 60);
/// So long after the confirmation, the job has to begin.
const CONFIRM_LIMIT: Duration = Duration::from_secs(2 * 60);
/// After waking up, the system finds drives again that were there all the time.
const SETTLE_TIME: Duration = Duration::from_secs(30);
/// A stick that is plugged in so often within this time has no good connection. Once or twice is what we ask for.
const ARRIVALS_MANY: usize = 3;
const ARRIVALS_TIME: Duration = Duration::from_secs(3 * 60);
/// So long a job that ended because the stick was gone still counts against its connection.
const LOSS_TIME: Duration = Duration::from_secs(60 * 60);
/// The two clocks differ by more than this only if the computer has slept.
const SLEEP_NOTICED: Duration = Duration::from_secs(2);

/// One moment on two clocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    /// Without the time in which the computer slept.
    pub awake: Duration,
    /// With it.
    pub all: Duration,
}

pub trait Clock: Send + Sync {
    fn now(&self) -> Moment;
}

/// The clocks of this computer. They only go forward.
#[derive(Clone, Copy, Debug, Default)]
pub struct RealClock;

impl Clock for RealClock {
    #[cfg(target_os = "linux")]
    fn now(&self) -> Moment {
        use rustix::time::{clock_gettime, ClockId};
        let read = |id| Duration::try_from(clock_gettime(id)).unwrap_or_default();
        Moment { awake: read(ClockId::Monotonic), all: read(ClockId::Boottime) }
    }

    #[cfg(windows)]
    fn now(&self) -> Moment {
        crate::windows::system::now()
    }

    /// Does not notice sleep yet. Nothing can be written there anyway.
    #[cfg(not(any(target_os = "linux", windows)))]
    fn now(&self) -> Moment {
        use std::sync::OnceLock;
        use std::time::Instant;
        static START: OnceLock<Instant> = OnceLock::new();
        let time = START.get_or_init(Instant::now).elapsed();
        Moment { awake: time, all: time }
    }
}

/// A stick as the window shows it. No serial number, no device name and no folder.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StickView {
    /// Send this back to choose it.
    pub id: String,
    /// "SanDisk Ultra". Empty if the stick doesn't say.
    pub name: String,
    /// "32 GB", as it is printed on the stick.
    pub size: String,
    pub size_bytes: u64,
    /// `Eligible`, `NeedsReplug` or `Blocked`.
    pub verdict: Verdict,
    /// Why it can't be used, or that its connection is not steady. The text is in [`crate::texts`].
    pub message: Option<Message>,
    pub volumes: Vec<VolumeView>,
    /// A hard drive, an SSD or a very large stick. Only with [`Allowed::ExternalToo`].
    pub external: bool,
    /// An external drive without turning disks, as far as it says so. Only for its picture.
    pub ssd: bool,
    /// Only after [`Sticks::look`].
    pub contents: Option<Contents>,
    /// The macOS on a stick that we made. Only after [`Sticks::look`].
    pub made_for: Option<MacRelease>,
    /// The whole installer of macOS is on it, so it needs no internet. Only after [`Sticks::look`].
    pub whole: bool,
    /// An older Hackbook put the whole installer on it in a way that macOS refuses. Only after [`Sticks::look`].
    pub refused: bool,
    /// What the person has to do before the stick is erased. Only after [`Sticks::look`].
    pub before_erase: Option<Needed>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeView {
    pub label: String,
    pub size: String,
    /// `None` before looking, and if it could not be read.
    pub inside: Option<InsideView>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsideView {
    pub used_bytes: Option<u64>,
    /// Up to eight names, for the person only. Never log them.
    pub names: Vec<String>,
    /// How many more there are.
    pub more: usize,
}

/// The names of the person's files stay out of every log.
impl fmt::Debug for StickView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StickView")
            .field("size", &self.size)
            .field("verdict", &self.verdict)
            .field("contents", &self.contents)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StickList {
    /// The app never chooses one, even if there is only one.
    pub sticks: Vec<StickView>,
    /// Never named, only counted.
    pub hidden: Vec<HiddenDrives>,
    /// What the screen says: how to go on, or that there is no stick.
    pub message: MessageKey,
}

impl StickList {
    /// For "2 other drives are hidden to protect them".
    pub fn hidden_count(&self) -> usize {
        self.hidden.iter().fold(0, |sum, hidden| sum.saturating_add(hidden.count))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HiddenDrives {
    pub why: Hide,
    pub count: usize,
    /// For the link "Why?".
    pub message: MessageKey,
}

/// What the person has chosen on the page with the confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice<'a> {
    /// Erase everything. `saved` is the tick, `typed` the word. See [`StickView::before_erase`].
    Erase { saved: bool, typed: &'a str },
    /// Replace only the startup files on a stick that we made.
    Update,
    /// Finish or take back an update that was interrupted.
    Repair,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Task {
    Erase,
    Update,
    Repair,
}

/// Good for one job, one stick and two minutes. Only [`Sticks::confirm`] makes one.
pub struct Confirmed {
    pub(crate) task: Task,
    pub(crate) identity: Identity,
    pub(crate) service: String,
    pub(crate) marker: Option<Marker>,
    /// What the person knew when they decided.
    pub(crate) seen: Look,
    at: Moment,
}

impl fmt::Debug for Confirmed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Confirmed").field("task", &self.task).finish_non_exhaustive()
    }
}

struct Known {
    id: String,
    hardware: Hardware,
    arrived: Option<Moment>,
    looked: Option<Looked>,
}

struct Looked {
    identity: Identity,
    look: Look,
}

/// Maker, model, serial number and size.
type Who = (String, String, String, u64);

#[derive(Default)]
struct State {
    known: Vec<Known>,
    /// Drives that were there from the start, but could not be read then.
    unclear: BTreeSet<String>,
    /// When a drive was plugged in.
    arrivals: BTreeMap<Who, Vec<Duration>>,
    /// When a job ended because a drive was gone.
    losses: BTreeMap<Who, Vec<Duration>>,
    service: String,
    slept: Duration,
    /// Until then nothing counts as plugged in.
    settling: Option<Duration>,
}

/// Open this before the screen asks for a stick, and drop it when the screen closes: only
/// a stick that is plugged in after that can be used (rule U1).
pub struct Sticks {
    pub(crate) drives: Box<dyn Drives>,
    clock: Box<dyn Clock>,
    /// What the job will write.
    needed: Room,
    allowed: Mutex<Allowed>,
    state: Mutex<State>,
    working: AtomicBool,
}

impl Sticks {
    /// `needed` is [`crate::Load::needed`], or a careful guess.
    pub fn open(drives: Box<dyn Drives>, needed: impl Into<Room>, allowed: Allowed) -> Result<Self, UsbError> {
        Self::with_clock(drives, needed, allowed, Box::new(RealClock))
    }

    /// Where the last job stopped, for a report. `None` if the system did not say.
    pub fn where_it_stopped(&self) -> Option<String> {
        self.drives.where_it_stopped()
    }

    pub(crate) fn with_clock(drives: Box<dyn Drives>, needed: impl Into<Room>, allowed: Allowed, clock: Box<dyn Clock>) -> Result<Self, UsbError> {
        let reading = drives.read()?;
        let now = clock.now();
        let mut state = State {
            service: reading.service.clone(),
            slept: now.all.saturating_sub(now.awake),
            unclear: reading.unclear.iter().cloned().collect(),
            ..State::default()
        };
        for drive in &reading.drives {
            state.known.push(Known::new(drive, None)?);
        }
        Ok(Sticks { drives, clock, needed: needed.into(), allowed: Mutex::new(allowed), state: Mutex::new(state), working: AtomicBool::new(false) })
    }

    /// The person changed their mind. What was plugged in while this was open still counts.
    pub fn allow(&self, allowed: Allowed) {
        *self.allowed.lock().unwrap_or_else(PoisonError::into_inner) = allowed;
    }

    fn allowed(&self) -> Allowed {
        *self.allowed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns when a drive may have come or gone, or after `limit`. Then call [`Self::list`].
    pub fn wait_for_change(&self, limit: Duration) {
        self.drives.wait_for_change(limit);
    }

    /// The sticks to show. Only reads, and mounts nothing.
    pub fn list(&self) -> Result<StickList, UsbError> {
        let reading = self.drives.read()?;
        let mut state = self.state();
        self.refresh(&mut state, &reading)?;
        let mut sticks = Vec::new();
        let mut hidden: BTreeMap<Hide, usize> = BTreeMap::new();
        if !reading.unclear.is_empty() {
            hidden.insert(Hide::NotSure, reading.unclear.len());
        }
        let state = &*state;
        for drive in &reading.drives {
            let Some(known) = state.known.iter().find(|known| known.hardware == drive.identity.hardware) else { continue };
            match self.judge(drive, known) {
                Verdict::Hidden(why) => {
                    let count = hidden.entry(why).or_default();
                    *count = count.saturating_add(1);
                }
                verdict => sticks.push(self.view(drive, known, verdict, self.came_often(state, &drive.identity.hardware))),
            }
        }
        let hidden = hidden.into_iter().map(|(why, count)| HiddenDrives { why, count, message: hidden_key(why) }).collect();
        let message = MessageKey::from_static(match (self.allowed(), sticks.is_empty()) {
            (Allowed::Sticks, true) => "usb.list.none",
            (Allowed::Sticks, false) => "usb.list.choose",
            (Allowed::ExternalToo, true) => "usb.list.noneExternal",
            (Allowed::ExternalToo, false) => "usb.list.chooseExternal",
        });
        Ok(StickList { sticks, hidden, message })
    }

    /// Looks at what is on one stick, for the page that asks before erasing. A volume that is
    /// not mounted is mounted for reading for a moment. Only for a stick that may be used.
    pub fn look(&self, id: &str) -> Result<StickView, UsbError> {
        let _working = self.start_work()?;
        let before = self.current(id)?;
        let found = look(&*self.drives, &before)?;
        // Still the same after looking?
        let after = self.current(id)?;
        if after.identity != before.identity {
            return Err(Problem::Changed.into());
        }
        let mut state = self.state();
        let often = self.came_often(&state, &after.identity.hardware);
        let known = state.known.iter_mut().find(|known| known.id == id).ok_or(Problem::UnknownStick)?;
        known.looked = Some(Looked { identity: after.identity.clone(), look: found });
        let verdict = self.judge(&after, known);
        Ok(self.view(&after, known, verdict, often))
    }

    /// The person has decided. [`Self::look`] has to come first.
    pub fn confirm(&self, id: &str, choice: Choice<'_>) -> Result<Confirmed, UsbError> {
        let drive = self.current(id)?;
        let state = self.state();
        let known = state.known.iter().find(|known| known.id == id).ok_or(Problem::UnknownStick)?;
        let looked = known.looked.as_ref().ok_or(Problem::NotConfirmed)?;
        if looked.identity != drive.identity {
            return Err(Problem::Changed.into());
        }
        let contents = looked.look.contents;
        let task = match choice {
            Choice::Erase { saved, typed } if is_enough(contents.before_erase(is_external(&drive.facts)), saved, typed) => Task::Erase,
            Choice::Erase { .. } => return Err(Problem::NotConfirmed.into()),
            Choice::Update if contents == Contents::MadeByUs => Task::Update,
            Choice::Repair if contents == Contents::HalfUpdated => Task::Repair,
            Choice::Update | Choice::Repair => return Err(Problem::CannotUpdate.into()),
        };
        Ok(Confirmed {
            task,
            identity: drive.identity,
            service: state.service.clone(),
            marker: looked.look.marker.clone(),
            seen: looked.look.clone(),
            at: self.clock.now(),
        })
    }

    /// Is it time to begin, and is this the right job?
    pub(crate) fn accept(&self, confirmed: &Confirmed, task: Task) -> Result<(), Problem> {
        let old = self.clock.now().all.saturating_sub(confirmed.at.all) > CONFIRM_LIMIT;
        if old || confirmed.task != task { Err(Problem::NotConfirmed) } else { Ok(()) }
    }

    /// Reads everything again and runs all rules again. The stick has to be the one that was
    /// confirmed, with the same volumes (rule P4). There is no search for a similar one.
    pub(crate) fn recheck(&self, confirmed: &Confirmed, needed: impl Into<Room>) -> Result<Drive, Problem> {
        let drive = self.recheck_hardware(confirmed, needed.into(), true)?;
        if drive.identity == confirmed.identity { Ok(drive) } else { Err(Problem::Changed) }
    }

    /// The same without the volumes, for the time after the erase. Then it is also too late
    /// to ask for the stick to be plugged in again, so `just_arrived` is `false`.
    pub(crate) fn recheck_hardware(
        &self,
        confirmed: &Confirmed,
        needed: Room,
        just_arrived: bool,
    ) -> Result<Drive, Problem> {
        let reading = self.drives.read()?;
        if reading.service != confirmed.service {
            return Err(Problem::Changed);
        }
        let hardware = &confirmed.identity.hardware;
        let drive = find_drive(&reading.drives, hardware)?.clone();
        let mut state = self.state();
        self.refresh(&mut state, &reading).map_err(|error| error.problem)?;
        let known = state.known.iter().find(|known| known.hardware == *hardware).ok_or(Problem::Changed)?;
        match verdict(&drive.facts, needed, !just_arrived || self.has_arrived(known), self.allowed()) {
            Verdict::Eligible => Ok(drive),
            verdict => Err(not_allowed(verdict, needed)),
        }
    }

    /// One job at a time, and nobody looks into a stick while it is being made.
    pub(crate) fn start_work(&self) -> Result<Working<'_>, Problem> {
        match self.working.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => Ok(Working(self)),
            Err(_) => Err(Problem::Working),
        }
    }

    /// The stick with this name, if it may be used right now.
    fn current(&self, id: &str) -> Result<Drive, Problem> {
        let reading = self.drives.read()?;
        let mut state = self.state();
        self.refresh(&mut state, &reading).map_err(|error| error.problem)?;
        let known = state.known.iter().find(|known| known.id == id).ok_or(Problem::UnknownStick)?;
        let drive = find_drive(&reading.drives, &known.hardware)?;
        match self.judge(drive, known) {
            Verdict::Eligible => Ok(drive.clone()),
            verdict => Err(not_allowed(verdict, self.needed)),
        }
    }

    fn judge(&self, drive: &Drive, known: &Known) -> Verdict {
        let mut facts = drive.facts.clone();
        if let Some(looked) = known.looked.as_ref().filter(|looked| looked.identity == drive.identity) {
            facts.important = facts.important.or(looked.look.important);
        }
        verdict(&facts, self.needed, self.has_arrived(known), self.allowed())
    }

    /// It came and went several times a moment ago, or it was lost in the middle of a job.
    pub(crate) fn has_left(&self, hardware: &Hardware) -> bool {
        let state = self.state();
        self.came_often(&state, hardware) || self.count(&state.losses, hardware, LOSS_TIME) > 0
    }

    /// How the job with this drive ended. The next one has to know if its connection was lost.
    pub(crate) fn note_end<T>(&self, hardware: &Hardware, result: Result<T, Problem>) -> Result<T, Problem> {
        let mut state = self.state();
        match &result {
            Err(Problem::Removed) => state.losses.entry(who(hardware)).or_default().push(self.clock.now().all),
            Ok(_) => drop(state.losses.remove(&who(hardware))),
            Err(_) => {}
        }
        result
    }

    fn came_often(&self, state: &State, hardware: &Hardware) -> bool {
        self.count(&state.arrivals, hardware, ARRIVALS_TIME) >= ARRIVALS_MANY || self.count(&state.losses, hardware, LOSS_TIME) > 1
    }

    fn count(&self, all: &BTreeMap<Who, Vec<Duration>>, hardware: &Hardware, within: Duration) -> usize {
        let now = self.clock.now().all;
        all.get(&who(hardware)).into_iter().flatten().filter(|at| now.saturating_sub(**at) <= within).count()
    }

    fn has_arrived(&self, known: &Known) -> bool {
        known.arrived.is_some_and(|at| self.clock.now().all.saturating_sub(at.all) <= ARRIVAL_LIMIT)
    }

    /// Finds out which drives are new. After sleep, and after a restart of the service, the
    /// system reports old drives as new ones, so nothing counts as plugged in for a while.
    fn refresh(&self, state: &mut State, reading: &Reading) -> Result<(), UsbError> {
        let now = self.clock.now();
        let slept = now.all.saturating_sub(now.awake);
        let woke_up = slept.saturating_sub(state.slept) > SLEEP_NOTICED;
        if woke_up || reading.service != state.service {
            state.known.iter_mut().for_each(|known| known.arrived = None);
            state.settling = Some(now.all.saturating_add(SETTLE_TIME));
            state.service.clone_from(&reading.service);
        }
        state.slept = slept;
        let settling = state.settling.is_some_and(|until| now.all < until);

        // One that could not be read this time is still the same drive. It can't be chosen meanwhile, but it does not
        // arrive again later.
        state.known.retain(|known| {
            reading.unclear.contains(&known.hardware.drive) || reading.drives.iter().any(|drive| drive.identity.hardware == known.hardware)
        });
        let is_there = |name: &String| {
            reading.unclear.contains(name) || reading.drives.iter().any(|drive| drive.identity.hardware.drive == *name)
        };
        state.unclear.retain(is_there);
        if settling {
            state.unclear.extend(reading.unclear.iter().cloned());
        }
        for drive in &reading.drives {
            let hardware = &drive.identity.hardware;
            if !state.known.iter().any(|known| known.hardware == *hardware) {
                let was_there = settling || state.unclear.remove(&hardware.drive);
                if !was_there {
                    state.arrivals.entry(who(hardware)).or_default().push(now.all);
                }
                state.known.push(Known::new(drive, (!was_there).then_some(now))?);
            }
        }
        Ok(())
    }

    fn view(&self, drive: &Drive, known: &Known, verdict: Verdict, often: bool) -> StickView {
        let looked = known.looked.as_ref().filter(|looked| looked.identity == drive.identity).map(|looked| &looked.look);
        let volumes = drive.volumes.iter().enumerate().filter(|(_, volume)| !volume.part.as_ref().is_some_and(|p| p.container));
        let volumes = volumes.map(|(at, volume)| VolumeView {
            label: clean(&volume.label),
            size: size_text(volume.size),
            inside: looked.and_then(|look| look.volumes.get(at)?.as_ref()).map(|inside| InsideView {
                used_bytes: inside.used,
                names: inside.names.clone(),
                more: inside.more,
            }),
        });
        StickView {
            id: known.id.clone(),
            name: drive.identity.hardware.name(),
            size: size_text(drive.identity.hardware.size),
            size_bytes: drive.identity.hardware.size,
            verdict,
            message: self.why(verdict).or_else(|| often.then(|| Message::info("usb.stick.unsteady"))),
            external: is_external(&drive.facts),
            ssd: is_external(&drive.facts) && is_ssd(&drive.facts, &drive.identity.hardware.name()),
            volumes: volumes.collect(),
            contents: looked.map(|look| look.contents),
            made_for: looked.and_then(|look| look.marker.as_ref()).map(|marker| marker.release),
            whole: looked.and_then(|look| look.marker.as_ref()).is_some_and(|marker| marker.area.is_some() && marker.signed),
            refused: looked.and_then(|look| look.marker.as_ref()).is_some_and(|marker| marker.area.is_some() && !marker.signed),
            before_erase: looked.map(|look| look.contents.before_erase(is_external(&drive.facts))),
        }
    }

    fn why(&self, verdict: Verdict) -> Option<Message> {
        let message = |key| Message::new(Severity::Blocker, MessageKey::from_static(key));
        match verdict {
            Verdict::Eligible | Verdict::Hidden(_) => None,
            Verdict::NeedsReplug => Some(Message::info("usb.stick.needsReplug")),
            Verdict::Blocked(Block::TooSmall) => {
                Some(message(block_words(Block::TooSmall).1).with("size", smallest_stick(self.needed)))
            }
            Verdict::Blocked(block) => Some(message(block_words(block).1)),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Known {
    fn new(drive: &Drive, arrived: Option<Moment>) -> Result<Self, Problem> {
        Ok(Known { id: random_hex()?, hardware: drive.identity.hardware.clone(), arrived, looked: None })
    }
}

pub(crate) struct Working<'a>(&'a Sticks);

impl Drop for Working<'_> {
    fn drop(&mut self) {
        self.0.drives.done();
        self.0.working.store(false, Ordering::SeqCst);
    }
}

/// The same drive, whenever it was plugged in. Two sticks without a serial number can look like one, so this never
/// decides anything about a drive.
fn who(hardware: &Hardware) -> Who {
    (hardware.vendor.clone(), hardware.model.clone(), hardware.serial.clone(), hardware.size)
}

fn not_allowed(verdict: Verdict, needed: Room) -> Problem {
    match verdict {
        Verdict::Blocked(Block::TooSmall) => Problem::TooSmall { needed },
        verdict => Problem::NotAllowed(verdict),
    }
}

pub(crate) fn hidden_key(why: Hide) -> MessageKey {
    MessageKey::from_static(match why {
        Hide::NotADisk => "usb.hidden.notADisk",
        Hide::InUse => "usb.hidden.inUse",
        Hide::NotUsb => "usb.hidden.notUsb",
        Hide::NotAStick => "usb.hidden.notAStick",
        Hide::NoMedium => "usb.hidden.noMedium",
        Hide::NotSure => "usb.hidden.notSure",
    })
}

/// 128 random bits of the operating system. Without them nothing gets a name.
fn random_bytes() -> Result<[u8; 16], Problem> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| Problem::NoService)?;
    Ok(bytes)
}

fn random_hex() -> Result<String, Problem> {
    Ok(random_bytes()?.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// A random id for a partition (UUID, version 4).
pub(crate) fn random_uuid() -> Result<String, Problem> {
    let number = u128::from_be_bytes(random_bytes()?);
    let number = number & !(0xf000 << 64) | 0x4000 << 64;
    let number = number & !(0xc000 << 48) | 0x8000 << 48;
    let hex = format!("{number:032x}");
    let part = |from: usize, to: usize| hex.get(from..to).unwrap_or_default().to_owned();
    Ok([part(0, 8), part(8, 12), part(12, 16), part(16, 20), part(20, 32)].join("-"))
}
