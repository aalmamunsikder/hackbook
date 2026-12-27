//! Progress and cancelling.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use hackbook_types::ComponentId;
use serde::Serialize;

use crate::{Clock, FetchError};

/// Tells running work to stop. Clones belong together.
///
/// Waiting for a server can't be broken off. It ends with the next byte, and otherwise
/// by itself: after 15 seconds of looking for the server, 15 seconds of connecting or
/// 30 seconds of silence. The work stops there and sends nothing more.
#[derive(Clone, Debug, Default)]
pub struct Cancel {
    own: Arc<AtomicBool>,
    /// The job that this work belongs to.
    parent: Option<Arc<AtomicBool>>,
}

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.own.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.own.load(Ordering::Relaxed) || self.parent.as_ref().is_some_and(|parent| parent.load(Ordering::Relaxed))
    }

    /// Stops when this one stops, but not the other way round.
    pub(crate) fn child(&self) -> Self {
        Cancel { own: Arc::default(), parent: Some(self.own.clone()) }
    }

    pub(crate) fn check(&self) -> Result<(), FetchError> {
        if self.is_cancelled() { Err(FetchError::Cancelled) } else { Ok(()) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FetchStage {
    /// Hashing a file that is already here.
    Check,
    Download,
    Unpack,
    /// macOS from Apple.
    Recovery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StageState {
    Running,
    /// The internet is away. The work goes on by itself as soon as it is back.
    Waiting,
    Done,
    Failed,
    Cancelled,
}

/// One step forward. The owner of the job adds the job id and the number of the
/// event (07, section 2.5). All amounts are bytes, and all work can be cancelled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchEvent {
    pub stage: FetchStage,
    pub state: StageState,
    pub item: Option<ComponentId>,
    /// Never goes back, even if a download starts again (07, rule E4).
    pub done: u64,
    /// `None` if we do not know it. Never invented.
    pub total: Option<u64>,
}

/// Receives progress. It is called from several threads and must return quickly.
pub trait Progress: Sync {
    fn event(&self, event: FetchEvent);
}

/// Nobody is watching.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoProgress;

impl Progress for NoProgress {
    fn event(&self, _: FetchEvent) {}
}

/// Sends the progress of one item, at most ten times a second (07, rule E3).
pub(crate) struct Meter<'a> {
    progress: &'a dyn Progress,
    clock: &'a dyn Clock,
    event: FetchEvent,
    sent: Duration,
}

impl<'a> Meter<'a> {
    const PAUSE: Duration = Duration::from_millis(100);

    pub fn start(
        progress: &'a dyn Progress,
        clock: &'a dyn Clock,
        stage: FetchStage,
        item: Option<ComponentId>,
        total: Option<u64>,
    ) -> Self {
        let event = FetchEvent { stage, state: StageState::Running, item, done: 0, total };
        progress.event(event.clone());
        Meter { progress, clock, event, sent: clock.now() }
    }

    #[cfg(feature = "recovery")]
    pub fn set_total(&mut self, total: u64) {
        self.event.total = Some(total);
    }

    /// The connection is gone, and nothing comes until it is back.
    #[cfg(feature = "recovery")]
    pub fn wait(&mut self) {
        self.event.state = StageState::Waiting;
        self.progress.event(self.event.clone());
    }

    /// It is back. Said at once, although nothing new has come yet.
    pub fn go_on(&mut self) {
        if self.event.state == StageState::Waiting {
            self.event.state = StageState::Running;
            self.sent = self.clock.now();
            self.progress.event(self.event.clone());
        }
    }

    pub fn at(&mut self, done: u64) {
        self.go_on();
        if done <= self.event.done {
            return;
        }
        self.event.done = done;
        let now = self.clock.now();
        if now.saturating_sub(self.sent) >= Self::PAUSE {
            self.sent = now;
            self.progress.event(self.event.clone());
        }
    }

    /// The last event. It is always sent.
    pub fn finish<T>(mut self, result: Result<T, FetchError>) -> Result<T, FetchError> {
        self.event.state = match &result {
            Ok(_) => {
                self.event.done = self.event.total.unwrap_or(self.event.done);
                StageState::Done
            }
            Err(FetchError::Cancelled) => StageState::Cancelled,
            Err(_) => StageState::Failed,
        };
        self.progress.event(self.event);
        result
    }
}
