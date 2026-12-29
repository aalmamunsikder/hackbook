//! The real USB stick: which ones there are, what is on the chosen one, what the person has to
//! confirm, and the job that makes it. `hackbook-usb` decides and works. This file gives sticks a
//! number for the window, finds the words and draws the bar.

use crate::guide::{line, Line};
use crate::macos::Macos;
use crate::make::{amount, Failure, FailureKind, Now};
use crate::paper::has_guide;
use crate::pc::{mac, Question};
use crate::progress::Bar;
use crate::words::{in_one, listed, says, says_key};
use crate::Release;
use hackbook_build::{BuildFolder, FinishedBuild};
use hackbook_types::{MacRelease, MessageKey};
use hackbook_usb::texts::{ERASE_WARNING, ERASE_WARNING_EXTERNAL, SAVED_EVERYTHING, SAVED_EVERYTHING_EXTERNAL};
use hackbook_usb::{
    Allowed, Choice, Contents, Drives, Hide, Load, Made, Needed, Problem, RecoveryFile, RecoveryFiles, Room, Step, StepState, StickEvent, StickState, StickView, Sticks,
    Stop, UsbError, Verdict, ERASE_WORD,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// The page that asks for a stick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Page {
    pub title: String,
    pub body: String,
    /// Nobody may choose one for the person, even if there is only one.
    pub list: Vec<Row>,
    pub hidden: Option<Hidden>,
    /// Hackbook can't make a stick here. Then the list is empty.
    pub problem: Option<Failure>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    /// Means something only to [`Desk`].
    pub id: String,
    pub name: String,
    pub size: String,
    pub state: RowState,
    /// Why it can't be used now, and what to do. For one that can be used: its connection is not steady.
    pub note: Option<Question>,
    /// The names of what is on it, such as "PHOTOS".
    pub labels: Vec<String>,
    /// A hard drive, an SSD or a very large stick. Only there if the person has allowed it.
    pub external: bool,
    /// Its picture is that of an SSD, not of a hard drive.
    pub ssd: bool,
    /// More about a stick of the demo.
    #[serde(flatten)]
    pub demo: Option<Demo>,
}

/// What the demo shows on the page at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Demo {
    pub letter: String,
    pub files: u32,
    pub examples: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RowState {
    /// The only one that can be chosen.
    Ready,
    /// The person has to take it out and put it back in.
    Replug,
    Blocked,
}

/// "2 other drives are hidden to protect them", and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Hidden {
    pub count: usize,
    /// Some of them are external drives, which the person can allow.
    pub external: bool,
    pub title: String,
    pub reasons: Vec<Reason>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Reason {
    pub count: usize,
    pub title: String,
    pub body: String,
}

/// One stick, right before the question.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Look {
    pub id: String,
    pub name: String,
    pub size: String,
    pub holds: Holds,
    pub title: String,
    pub body: String,
    /// Up to eight names of files and folders. Only for the person.
    pub names: Vec<String>,
    /// How many more there are.
    pub more: usize,
    /// What can be done with it. The first one is the best.
    pub offers: Vec<How>,
    /// Before it is erased, the person has to tick `tick` and type `word`.
    pub ask: bool,
    pub warning: &'static str,
    pub tick: &'static str,
    pub word: &'static str,
    /// What the system will ask once the job has begun.
    pub password: Option<&'static str>,
}

/// The names of the person's files stay out of every log.
impl std::fmt::Debug for Look {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Look").field("holds", &self.holds).field("ask", &self.ask).finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Holds {
    Nothing,
    Files,
    /// This computer can't read it, so there may be files.
    Unknown,
    /// Hackbook made it.
    OurStick,
    /// Hackbook made it, and changing it was interrupted.
    HalfDone,
}

/// What to do with a stick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    /// Erases everything and makes a new installer.
    Erase,
    /// Replaces only the startup files on a stick of ours.
    Update,
    /// Ends an update that was interrupted.
    Repair,
}

/// Open it when the page that asks for a stick opens, and drop it with the page: only a stick that
/// is plugged in while it is open can be used. No name of a drive ever leaves it.
pub struct Desk {
    sticks: Sticks,
    /// What goes on the stick.
    release: Release,
    /// All of macOS goes on it, so that the installation needs no internet.
    whole: bool,
    given: Mutex<Given>,
}

#[derive(Default)]
struct Given {
    /// The numbers that were given out, with the names in `Sticks`.
    names: Vec<(usize, String)>,
    /// What the person has to do before the sticks that they looked at are erased.
    asked: Vec<(usize, Needed)>,
}

/// No number is used twice, also not by the next desk. So a page that is still open from before
/// can never mean another stick.
static NEXT: AtomicUsize = AtomicUsize::new(1);

const NO_STICK: Problem = Problem::UnknownStick;

impl Desk {
    pub fn open(drives: Box<dyn Drives>, needed: Room, release: Release, external: bool) -> Result<Desk, Failure> {
        Ok(Desk { release, whole: needed.area > 0, sticks: Sticks::open(drives, needed, allowed(external)).map_err(failure)?, given: Mutex::default() })
    }

    /// Whether external hard drives and SSDs are offered too.
    pub fn allow_external(&self, yes: bool) {
        self.sticks.allow(allowed(yes));
    }

    /// Comes back when a drive has come or gone, or after `limit`.
    pub fn wait(&self, limit: Duration) {
        self.sticks.wait_for_change(limit);
    }

    pub fn page(&self) -> Result<Page, Failure> {
        let found = self.sticks.list().map_err(failure)?;
        let words = says_key(&found.message);
        let reasons: Vec<_> = found.hidden.iter().map(|hidden| (hidden.count, says_key(&hidden.message))).map(|(count, q)| Reason { count, title: q.title, body: q.body }).collect();
        let hidden = match found.hidden_count() {
            0 => None,
            1 => Some("1 other drive is hidden to protect it".to_owned()),
            count => Some(format!("{count} other drives are hidden to protect them")),
        };
        Ok(Page {
            title: words.title,
            body: words.body,
            list: found.sticks.iter().map(|stick| self.row(stick)).collect(),
            hidden: hidden.map(|title| Hidden {
                count: found.hidden_count(),
                external: found.hidden.iter().any(|hidden| hidden.why == Hide::NotAStick),
                title, reasons,
            }),
            problem: None,
        })
    }

    fn row(&self, stick: &StickView) -> Row {
        let state = match stick.verdict {
            Verdict::Eligible => RowState::Ready,
            Verdict::NeedsReplug => RowState::Replug,
            Verdict::Blocked(_) | Verdict::Hidden(_) => RowState::Blocked,
        };
        Row {
            id: self.number(&stick.id),
            name: name(stick),
            size: stick.size.clone(),
            state,
            note: stick.message.as_ref().map(says),
            labels: stick.volumes.iter().map(|volume| volume.label.clone()).filter(|label| !label.is_empty()).collect(),
            external: stick.external,
            ssd: stick.ssd,
            demo: None,
        }
    }

    /// Looks at what is on it. That has to come before every confirmation.
    pub fn look(&self, id: &str) -> Result<Look, Failure> {
        let (at, own) = self.known(id)?;
        let stick = self.sticks.look(&own).map_err(failure)?;
        let (Some(contents), Some(needed)) = (stick.contents, stick.before_erase) else { return Err(failure(Problem::Changed.into())) };
        let mut given = self.given();
        given.asked.retain(|(other, _)| *other != at);
        given.asked.push((at, needed));
        drop(given);
        let mut names = Vec::new();
        let mut more = 0;
        for inside in stick.volumes.iter().filter_map(|volume| volume.inside.as_ref()) {
            names.extend(inside.names.iter().cloned());
            more += inside.more;
        }
        more += names.len().saturating_sub(NAMES);
        names.truncate(NAMES);
        // Apple's files on the stick stay when it is updated, so they have to be the right ones.
        let other = stick.made_for.filter(|made| contents == Contents::MadeByUs && *made != mac(self.release));
        let this = if stick.external { "drive" } else { "stick" };
        // The second partition is only made together with the first.
        let too_little = contents == Contents::MadeByUs && self.whole && !stick.whole;
        let (holds, title, body) = match contents {
            Contents::Empty => (Holds::Nothing, format!("This {this} is empty"), String::new()),
            Contents::HasFiles => (Holds::Files, format!("This {this} has files on it"), for_example(&names, more)),
            Contents::CannotRead if !names.is_empty() => (Holds::Unknown, format!("This computer can't read everything on this {this}"), "There may be more files than these.".into()),
            Contents::CannotRead => (Holds::Unknown, format!("This computer can't read what is on this {this}"), "It may still contain files.".into()),
            Contents::MadeByUs if other.is_some() => (Holds::OurStick, format!("This {this} is for another macOS"), format!("Hackbook made it for macOS {}. It has to be erased for macOS {}.", other.map_or("", name_of), self.release.name())),
            Contents::MadeByUs if too_little && stick.refused => (Holds::OurStick, format!("The installer on this {this} doesn't work"), format!("An older Hackbook left out Apple's signature, and macOS says that the installer is damaged. The {this} has to be erased and made again.")),
            Contents::MadeByUs if too_little => (Holds::OurStick, format!("This {this} needs internet"), format!("Hackbook made it for an installation with internet. It has to be erased, so that all of macOS {} can go on it.", self.release.name())),
            Contents::MadeByUs => (Holds::OurStick, format!("Hackbook made this {this}"), format!("You can replace only the startup files. Everything else on the {this} stays as it is.")),
            Contents::HalfUpdated => (Holds::HalfDone, format!("This {this} is not finished"), format!("Replacing its startup files was interrupted. Hackbook can repair that without erasing the {this}.")),
        };
        let offers = match contents {
            Contents::MadeByUs if other.is_none() && !too_little => vec![How::Update, How::Erase],
            Contents::HalfUpdated => vec![How::Repair, How::Erase],
            _ => vec![How::Erase],
        };
        Ok(Look {
            id: id.into(),
            name: name(&stick),
            size: stick.size,
            holds,
            title,
            body,
            names,
            more,
            offers,
            ask: needed == Needed::TickAndType,
            warning: if stick.external { ERASE_WARNING_EXTERNAL } else { ERASE_WARNING },
            tick: if stick.external { SAVED_EVERYTHING_EXTERNAL } else { SAVED_EVERYTHING },
            word: ERASE_WORD,
            // Windows asks its usual question for every stick.
            password: (self.whole && cfg!(target_os = "linux")).then_some("Your computer asks for your password after this. All of macOS goes on a second part of the drive, and only an administrator may write there."),
        })
    }

    /// For the button of the page. The real check comes with [`write`].
    pub fn may_erase(&self, id: &str, saved: bool, typed: &str) -> Result<bool, Failure> {
        let (at, _) = self.known(id)?;
        let needed = self.given().asked.iter().find(|(other, _)| *other == at).map(|(_, needed)| *needed);
        Ok(match needed {
            None => false,
            Some(Needed::Press) => true,
            Some(Needed::TickAndType) => saved && typed.trim().eq_ignore_ascii_case(ERASE_WORD),
        })
    }

    fn given(&self) -> MutexGuard<'_, Given> {
        self.given.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn number(&self, own: &str) -> String {
        let mut given = self.given();
        let known = given.names.iter().find(|(_, name)| name == own).map(|(number, _)| *number);
        known.unwrap_or_else(|| {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            given.names.push((number, own.to_owned()));
            number
        })
        .to_string()
    }

    /// Only a number that this desk has given out.
    fn known(&self, id: &str) -> Result<(usize, String), Failure> {
        let wanted = id.parse::<usize>().ok();
        self.given().names.iter().find(|(number, _)| Some(*number) == wanted).cloned().ok_or_else(|| failure(NO_STICK.into()))
    }
}

fn name_of(release: MacRelease) -> &'static str {
    Release::PREFERRED.into_iter().find(|r| mac(*r) == release).map_or("", Release::name)
}

const fn allowed(external: bool) -> Allowed {
    if external { Allowed::ExternalToo } else { Allowed::Sticks }
}

const NAMES: usize = 8;

pub(crate) fn for_example(names: &[String], more: usize) -> String {
    match (names, more) {
        ([], _) => String::new(),
        (names, 0) => format!("{}.", listed(names)),
        (names, more) => format!("{} and {more} more.", names.join(", ")),
    }
}

fn name(stick: &StickView) -> String {
    if stick.name.trim().is_empty() { "USB stick without a name".into() } else { stick.name.clone() }
}

/// The list on the page of this job.
pub fn tasks(how: How) -> &'static [&'static str] {
    match how {
        How::Erase => &["Check your files", "Erase the stick", "Copy the macOS installer", "Copy your startup files and guide", "Read everything back to check"],
        How::Update => &["Check your files", "Copy your startup files and guide", "Read the startup files back to check"],
        How::Repair => &["Check the stick", "Repair the startup files"],
    }
}

fn share(how: How, whole: bool) -> &'static [f64] {
    match how {
        How::Erase if whole => &[0.03, 0.02, 0.58, 0.01, 0.36],
        How::Erase => &[0.08, 0.04, 0.55, 0.05, 0.28],
        How::Update => &[0.2, 0.4, 0.4],
        How::Repair => &[0.2, 0.8],
    }
}

/// The task of a step, where the step begins in it, and how much of it the step is.
fn place(how: How, step: Step) -> (usize, f64, f64) {
    use Step::*;
    match (how, step) {
        (How::Erase, CheckFiles) => (0, 0.0, 1.0),
        (How::Erase, CheckStick) => (1, 0.0, 0.3),
        (How::Erase, Erase) => (1, 0.3, 0.7),
        (How::Erase, CopyMacos) => (2, 0.0, 1.0),
        (How::Erase, CopyStartup) => (3, 0.0, 1.0),
        (How::Erase, CheckCopy) => (4, 0.0, 0.95),
        (How::Erase, Finish) => (4, 0.95, 0.05),
        (How::Update, CheckFiles) => (0, 0.0, 0.9),
        (How::Update, CheckStick) => (0, 0.9, 0.1),
        (How::Update, Finish) => (2, 0.9, 0.1),
        (How::Update, CheckCopy) => (2, 0.0, 0.9),
        (How::Update, _) => (1, 0.0, 1.0),
        (How::Repair, CheckStick) => (0, 0.0, 1.0),
        (How::Repair, Finish) => (1, 0.9, 0.1),
        (How::Repair, _) => (1, 0.0, 0.9),
    }
}

fn now(how: How, bar: &Bar, event: &StickEvent) -> Now {
    let (task, from, of) = place(how, event.step);
    let total = event.total.filter(|total| *total > 0);
    let inside = total.map_or(if event.state == StepState::Done { 1.0 } else { 0.0 }, |total| event.done as f64 / total as f64);
    let (task, part) = bar.at(task, from + of * inside);
    let words = says_key(&event.message);
    let detail = match (how, event.step) {
        // The rest of the stick stays as it is, and nobody looks at it.
        (How::Update, Step::CheckCopy) => "We read the new startup files back and compare them.".into(),
        _ => words.body,
    };
    Now {
        task,
        part,
        title: words.title,
        detail,
        amount: total.map_or_else(String::new, |total| amount(event.done, total)),
        left: total.map_or_else(String::new, |total| bar.left(step_name(event.step), event.done, total)),
        can_stop: event.can_stop,
        about: None,
    }
}

/// A name for each step that is measured.
fn step_name(step: Step) -> &'static str {
    match step {
        Step::CheckFiles => "files",
        Step::CopyMacos => "macos",
        Step::CopyStartup => "startup",
        Step::CheckCopy => "copy",
        _ => "",
    }
}

/// What goes on the stick.
#[derive(Clone, Copy)]
pub struct Files<'a> {
    pub builds: &'a BuildFolder<'a>,
    pub build: &'a FinishedBuild,
    pub macos: &'a Macos,
}

impl<'a> Files<'a> {
    fn load(&self) -> Result<Load<'a>, Failure> {
        let macos = &self.macos.files;
        if !macos.dmg.is_file() || !macos.chunklist.is_file() {
            return Err(Failure::new(FailureKind::NoMacos, "macOS is not on this PC any more", "The download was deleted. Hackbook has to get it from Apple again. The stick was not touched."));
        }
        // The page in the folder is the guide on the stick. An older Hackbook wrote another one.
        if !has_guide(&self.build.folder) {
            return Err(Failure::new(FailureKind::NoFiles, "Make the startup files again", "They were made by an older version of Hackbook, and the guide for the installation is missing. The stick was not touched."));
        }
        let image = RecoveryFile { path: macos.dmg.clone(), size: macos.dmg_size, sha256: macos.dmg_sha256 };
        let list = RecoveryFile { path: macos.chunklist.clone(), size: macos.chunklist_size, sha256: macos.chunklist_sha256 };
        let whole = self.macos.whole.as_ref();
        if whole.is_some_and(|whole| !whole.is_there()) {
            return Err(Failure::new(FailureKind::NoMacos, "macOS is not on this PC any more", "The download was deleted. Hackbook has to get it from Apple again. The stick was not touched."));
        }
        let load = Load::new(self.builds, self.build, Some(&RecoveryFiles { image, list }));
        let load = load.and_then(|load| match whole {
            Some(whole) => load.with_installer(whole),
            None => Ok(load),
        });
        load.map_err(|problem| failure(problem.into()))
    }

    /// For [`Desk::open`]. Finds out early if something is missing.
    pub fn needed(&self) -> Result<Room, Failure> {
        Ok(self.load()?.needed())
    }
}

/// What the person has decided about a stick.
#[derive(Clone, Copy, Debug)]
pub struct Order<'a> {
    pub id: &'a str,
    pub how: How,
    /// The tick, and the word.
    pub saved: bool,
    pub typed: &'a str,
}

/// A finished stick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Done {
    pub title: String,
    pub body: String,
    /// What else to know, in the order of importance.
    pub notes: Vec<Question>,
    /// The person can take it out. If not, the first note says what to do.
    pub released: bool,
    /// All of macOS is on it. New startup files change nothing about that.
    pub whole: bool,
    /// The files on it are not the ones of this job, although nothing is wrong with the stick. Says what to do. The page
    /// must not go on to the guide with it.
    #[serde(skip)]
    pub older: Option<Failure>,
}

/// For everything that is found out before the stick is written to.
fn untouched(mut failure: Failure) -> Failure {
    failure.stick.get_or_insert(StickState::NothingChanged);
    failure
}

/// From the files on this PC to a finished stick. `began` is called right before the stick is
/// changed for the first time. macOS is here before this, so nothing is erased for a download that
/// never ends.
pub fn write(desk: &Desk, order: Order<'_>, files: &Files<'_>, show: &dyn Fn(Now), stop: &Stop, began: &dyn Fn()) -> Result<Done, Failure> {
    let (_, own) = desk.known(order.id).map_err(untouched)?;
    let load = files.load().map_err(untouched)?;
    let choice = match order.how {
        How::Erase => Choice::Erase { saved: order.saved, typed: order.typed },
        How::Update => Choice::Update,
        How::Repair => Choice::Repair,
    };
    // It counts for this job only: nothing keeps it.
    let confirmed = desk.sticks.confirm(&own, choice).map_err(failure)?;
    let bar = Bar::new(share(order.how, desk.whole));
    let listener = |event: &StickEvent| {
        // The last event before the stick is changed.
        let last = match order.how {
            How::Erase => (Step::Erase, StepState::Running),
            How::Update | How::Repair => (Step::CheckStick, StepState::Done),
        };
        if (event.step, event.state) == last {
            began();
        }
        if matches!(event.state, StepState::Running | StepState::Done) {
            show(now(order.how, &bar, event));
        }
    };
    let made = match order.how {
        How::Erase => desk.sticks.make(confirmed, &load, stop, &listener),
        How::Update => desk.sticks.update(confirmed, &load, stop, &listener),
        How::Repair => desk.sticks.repair(confirmed, stop, &listener),
    };
    made.map(|made| {
        let info = &files.build.info;
        // After a repair the old files can be on it, or those for another choice.
        let is_this = made.build_id == info.id && made.release == info.release;
        let older = match made.whole || !desk.whole {
            _ if !is_this => Some(older(&made, "But these are not the startup files that you have now.", "to get your new files on it")),
            false => Some(older(&made, "It has the startup files that you have now, but it can't install macOS without internet.", "to put all of macOS on it. It has to be erased for that")),
            true => None,
        };
        Done { older, ..done(&made, files.macos.note.as_ref()) }
    })
    .map_err(|error| with_place(failure(error), desk.sticks.where_it_stopped()))
}

/// The code alone does not say which step of the system failed. For a report it has to be there.
fn with_place(mut failure: Failure, at: Option<String>) -> Failure {
    if let (Some(at), Some(before)) = (at, failure.body.strip_suffix(')')) {
        failure.body = format!("{before}, {at})");
    }
    failure
}

/// The stick is good, but not what the person wanted. `but`: what it is instead. `again`: why to choose it once more.
fn older(made: &Made, but: &str, again: &str) -> Failure {
    let messages = made.messages();
    let mut words = messages.iter().filter(|key| key.as_str() != "usb.done.released").map(says_key);
    let first = words.next().unwrap_or_else(|| Question::new("", ""));
    // The next step of the engine leads to the guide, or to an update that begins with the choice of the stick anyway.
    let first_body = messages.first().and_then(|key| hackbook_usb::texts::text(key)).map_or(first.body, |text| text.body.to_owned());
    let mut body = vec![format!("{first_body} {but}")];
    body.extend(words.map(in_one));
    body.push(format!("Put the stick back in and choose it again {again}."));
    Failure { stick: Some(StickState::NothingChanged), ..Failure::new(FailureKind::Stick, first.title, body.join("\n\n")) }
}

fn done(made: &Made, note: Option<&Question>) -> Done {
    let messages = made.messages();
    let (first, rest) = messages.split_first().map_or((None, &[][..]), |(first, rest)| (Some(first), rest));
    let words = first.map_or_else(|| Question::new("", ""), says_key);
    let mut notes: Vec<_> = rest.iter().map(says_key).collect();
    notes.extend(note.cloned());
    // The page shows only the first note at once, and nobody may miss this.
    let body = match made.unsteady {
        true => format!("{} But its connection was not steady. Use another cable or another USB socket before you start from it.", words.body),
        false => words.body,
    };
    Done { title: words.title, body, notes, released: made.released, whole: made.whole, older: None }
}

/// Every text ends with what the stick is good for now.
pub fn failure(error: UsbError) -> Failure {
    let user = error.for_user();
    let kind = match error.problem {
        Problem::Stopped => FailureKind::Stopped,
        Problem::NotYetHere | Problem::NoService | Problem::Refused => FailureKind::ByHand,
        Problem::Files => FailureKind::NoFiles,
        Problem::FilesDoNotFit => FailureKind::Other,
        _ => FailureKind::Stick,
    };
    let words = match kind {
        // The page has the steps for this, so the usual next step is left out.
        FailureKind::ByHand => hackbook_usb::texts::fill(&user.message).map_or_else(|| says(&user.message), |t| Question::new(t.title, format!("{} You can still make the stick by hand.", t.body))),
        _ => says(&user.message),
    };
    let state = says_key(&error.state.message()).body;
    let mut failure = Failure::new(kind, words.title, format!("{} {state} (Code {})", words.body, user.code));
    failure.stick = Some(error.state);
    if kind == FailureKind::ByHand {
        failure.by_hand = by_hand();
    }
    failure
}

/// The stick without us. The two folders open with "Show Files" and "Show macOS".
pub fn by_hand() -> Vec<Line> {
    vec![
        line("Format a USB stick", "Use one of 4 GB or more, on any computer. Choose the format FAT32, which some programs call FAT or MS-DOS. This deletes everything on it, so check its name and size twice.", None),
        line("Copy your startup files", "Choose Show Files. Copy everything in that folder to the stick, not the folder itself.", None),
        line("Copy macOS", "Choose Show macOS. Copy BaseSystem.dmg and BaseSystem.chunklist into the folder com.apple.recovery.boot on the stick.", None),
        line("Eject the stick", "Wait until your computer says that you can take it out. Hackbook can't check a stick that you make by hand.", None),
    ]
}

/// Hackbook ended while it changed a stick. To say at the next start.
pub fn interrupted() -> Question {
    says_key(&MessageKey::from_static("usb.error.interrupted"))
}

/// The page if there is no list.
pub fn no_page(problem: Failure) -> Page {
    Page { title: problem.title.clone(), body: problem.body.clone(), list: Vec::new(), hidden: None, problem: Some(problem) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_says_which_step_failed() {
        let error = || failure(UsbError { problem: Problem::Format, state: StickState::Erased });
        assert!(error().body.ends_with("(Code US-FORMAT)"));
        assert!(with_place(error(), Some("partitions 87".into())).body.ends_with("(Code US-FORMAT, partitions 87)"));
        assert_eq!(with_place(error(), None).body, error().body);
    }
}
