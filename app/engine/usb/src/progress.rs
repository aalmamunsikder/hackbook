//! The steps of the job, their progress, and stopping (07, 2.5 and 7.8).

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hackbook_types::MessageKey;
use serde::{Deserialize, Serialize};

use crate::error::Problem;

/// At most ten progress events a second. Changes of state are always sent.
const PAUSE: Duration = Duration::from_millis(100);

/// In the order in which they run. The names never change, so the app can keep a text or a
/// picture for each of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    /// Reads all files on this computer once more, before the stick is touched.
    CheckFiles,
    /// Is it still the same stick? Then its volumes are unmounted.
    CheckStick,
    /// Erases and formats. Its first event comes before the point of no return, so an app
    /// that writes it down knows after a crash that a stick may be half finished.
    Erase,
    CopyMacos,
    CopyStartup,
    /// Reads everything back from the stick.
    CheckCopy,
    Finish,
}

impl Step {
    /// The steps of a new stick. An update has no `Erase` and no `CopyMacos`.
    pub const ALL: [Step; 7] = [
        Step::CheckFiles,
        Step::CheckStick,
        Step::Erase,
        Step::CopyMacos,
        Step::CopyStartup,
        Step::CheckCopy,
        Step::Finish,
    ];

    /// The text is in [`crate::texts`].
    pub const fn message(self) -> MessageKey {
        MessageKey::from_static(match self {
            Step::CheckFiles => "usb.step.checkFiles",
            Step::CheckStick => "usb.step.checkStick",
            Step::Erase => "usb.step.erase",
            Step::CopyMacos => "usb.step.copyMacos",
            Step::CopyStartup => "usb.step.copyStartup",
            Step::CheckCopy => "usb.step.checkCopy",
            Step::Finish => "usb.step.finish",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepState {
    Running,
    Done,
    Failed,
    Stopped,
}

/// What the app shows. Each step sends `Running` at least once and then one other state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StickEvent {
    pub step: Step,
    pub state: StepState,
    /// The name of a file that we write. Never a path of this computer, never a name of a
    /// file that was on the stick before.
    pub item: Option<String>,
    /// Bytes of this step. Never goes back.
    pub done: u64,
    /// `None` if there are no bytes to count.
    pub total: Option<u64>,
    /// `false` while the stick is being erased, and at the very end.
    pub can_stop: bool,
    pub message: MessageKey,
}

const ALLOWED: u8 = 0;
const REQUESTED: u8 = 1;
const REFUSED: u8 = 2;

/// Stops a job from any thread. Use a new one for every job.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<AtomicU8>);

impl Stop {
    /// `false` if the job can't be stopped at this moment, because the stick is being
    /// erased. The request is forgotten then, so ask again later.
    pub fn request(&self) -> bool {
        self.change(ALLOWED, REQUESTED) || self.is_requested()
    }

    pub(crate) fn is_requested(&self) -> bool {
        self.0.load(Ordering::SeqCst) == REQUESTED
    }

    /// From here on nobody can stop the job. Fails if somebody was faster.
    fn refuse(&self) -> bool {
        self.change(ALLOWED, REFUSED)
    }

    fn allow(&self) {
        self.change(REFUSED, ALLOWED);
    }

    fn change(&self, from: u8, to: u8) -> bool {
        self.0.compare_exchange(from, to, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }
}

/// One job with its listener.
pub(crate) struct Run<'a> {
    pub stop: &'a Stop,
    pub listener: &'a dyn Fn(&StickEvent),
}

impl Run<'_> {
    pub fn step<T>(
        &self,
        step: Step,
        total: Option<u64>,
        work: impl FnOnce(&mut Counter<'_>) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let can_stop = !matches!(step, Step::Erase | Step::Finish);
        // At the end everything is written and checked, so a late request changes nothing.
        let goes_on = match step {
            Step::Erase => self.stop.refuse(),
            Step::Finish => self.stop.refuse() || self.stop.is_requested(),
            _ => !self.stop.is_requested(),
        };
        if !goes_on {
            return Err(Problem::Stopped);
        }
        let mut counter = Counter { run: self, step, done: 0, total, can_stop, sent: Instant::now() };
        counter.send(StepState::Running, None);
        let result = work(&mut counter);
        counter.can_stop = false;
        let state = match &result {
            Ok(_) => {
                counter.done = total.unwrap_or(counter.done);
                StepState::Done
            }
            Err(Problem::Stopped) => StepState::Stopped,
            Err(_) => StepState::Failed,
        };
        counter.send(state, None);
        if !can_stop {
            self.stop.allow();
        }
        result
    }
}

/// How far one step is.
pub(crate) struct Counter<'a> {
    run: &'a Run<'a>,
    step: Step,
    done: u64,
    total: Option<u64>,
    can_stop: bool,
    sent: Instant,
}

impl Counter<'_> {
    /// Counts and looks whether to stop.
    pub fn add(&mut self, bytes: u64, item: &str) -> Result<(), Problem> {
        let done = self.done.saturating_add(bytes);
        self.done = self.total.map_or(done, |total| done.min(total));
        if self.sent.elapsed() >= PAUSE {
            self.sent = Instant::now();
            self.send(StepState::Running, Some(item));
        }
        self.check()
    }

    pub fn check(&self) -> Result<(), Problem> {
        if self.can_stop && self.run.stop.is_requested() { Err(Problem::Stopped) } else { Ok(()) }
    }

    fn send(&self, state: StepState, item: Option<&str>) {
        (self.run.listener)(&StickEvent {
            step: self.step,
            state,
            item: item.map(str::to_owned),
            done: self.done,
            total: self.total,
            can_stop: self.can_stop,
            message: self.step.message(),
        });
    }
}
