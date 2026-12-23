//! Progress and cancelling (07, sections 2.5 and 6.4). The job owns the state; the
//! window only shows it, and can ask for all of it again after a reload.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use hackbook_types::MessageKey;
use serde::{Deserialize, Serialize};

/// At most ten progress events a second (07, E3). Changes of state are always sent.
const PROGRESS_PAUSE: Duration = Duration::from_millis(100);
/// How many events are kept for a window that comes back.
const KEPT_EVENTS: usize = 512;

/// The stages of this crate, in order. `Download` and `Unpack` of 07 come before
/// them and belong to `fetch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Preflight,
    Assemble,
    Config,
    Check,
    Finish,
}

impl Stage {
    fn message(self) -> MessageKey {
        MessageKey::from_static(match self {
            Stage::Preflight => "build.stage.preflight",
            Stage::Assemble => "build.stage.assemble",
            Stage::Config => "build.stage.config",
            Stage::Check => "build.stage.check",
            Stage::Finish => "build.stage.finish",
        })
    }
}

/// A stage that has not sent anything yet is waiting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StageState {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Unit {
    Bytes,
    Steps,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobEvent {
    pub job_id: String,
    /// Starts at 1, without gaps.
    pub seq: u64,
    pub stage: Stage,
    pub state: StageState,
    /// A file of the build, for example `Lilu.kext`. Never a path of this computer.
    pub item: Option<String>,
    pub done: u64,
    /// `None` if nobody knows how much there is.
    pub total: Option<u64>,
    pub unit: Unit,
    pub can_cancel: bool,
    pub message: MessageKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageSummary {
    pub stage: Stage,
    pub state: StageState,
    pub done: u64,
    pub total: Option<u64>,
    pub unit: Unit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobOutcome {
    Done,
    Failed,
    Cancelled,
}

/// All that a window needs after a reload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobSnapshot {
    pub job_id: String,
    pub last_seq: u64,
    pub stages: Vec<StageSummary>,
    pub finished: Option<JobOutcome>,
}

/// Asks a job to stop. It stops after the current file. Without effect once the job
/// is finishing, which [`JobEvent::can_cancel`] shows.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

type Listener = Box<dyn Fn(&JobEvent) + Send + Sync>;

/// One run of a build. Use a new job for every try.
pub struct Job {
    id: String,
    cancel: CancelToken,
    log: Mutex<Log>,
    listener: Listener,
}

#[derive(Default)]
struct Log {
    last_seq: u64,
    events: VecDeque<JobEvent>,
    stages: BTreeMap<Stage, StageSummary>,
    current: Option<Stage>,
    finished: Option<JobOutcome>,
    last_sent: Option<Instant>,
}

impl Job {
    /// `id` is any text that the app uses to tell its jobs apart. `listener` gets
    /// every event on the thread that builds, so it should be quick.
    pub fn new(id: impl Into<String>, listener: impl Fn(&JobEvent) + Send + Sync + 'static) -> Self {
        Job { id: id.into(), cancel: CancelToken::default(), log: Mutex::default(), listener: Box::new(listener) }
    }

    pub fn cancel_token(&self) -> CancelToken {
        self.cancel.clone()
    }

    pub fn snapshot(&self) -> JobSnapshot {
        let log = self.log();
        JobSnapshot {
            job_id: self.id.clone(),
            last_seq: log.last_seq,
            stages: log.stages.values().cloned().collect(),
            finished: log.finished,
        }
    }

    /// The events that a window has missed. `None` if some of them are gone: then ask
    /// for a new snapshot.
    pub fn events_after(&self, seq: u64) -> Option<Vec<JobEvent>> {
        let log = self.log();
        let oldest = log.events.front().map_or(log.last_seq.saturating_add(1), |event| event.seq);
        let complete = seq.saturating_add(1) >= oldest;
        complete.then(|| log.events.iter().filter(|event| event.seq > seq).cloned().collect())
    }

    pub(crate) fn start(&self, stage: Stage, unit: Unit, total: Option<u64>) {
        let summary = StageSummary { stage, state: StageState::Running, done: 0, total, unit };
        {
            let mut log = self.log();
            log.stages.insert(stage, summary);
            log.current = Some(stage);
        }
        self.send(None);
    }

    /// Adds to what is done. Sends an event only if the last one is old enough.
    pub(crate) fn advance(&self, amount: u64, item: &str) {
        let due = {
            let mut log = self.log();
            let Some(summary) = log.current.and_then(|stage| log.stages.get_mut(&stage)) else { return };
            summary.done = summary.done.saturating_add(amount);
            log.last_sent.is_none_or(|last| last.elapsed() >= PROGRESS_PAUSE)
        };
        if due {
            self.send(Some(item));
        }
    }

    pub(crate) fn finish_stage(&self) {
        self.set_state(StageState::Done);
    }

    /// The last word of the job. A stage that is still running gets the same state.
    pub(crate) fn end(&self, outcome: JobOutcome) {
        self.log().finished = Some(outcome);
        match outcome {
            JobOutcome::Done => self.set_state(StageState::Done),
            JobOutcome::Failed => self.set_state(StageState::Failed),
            JobOutcome::Cancelled => self.set_state(StageState::Cancelled),
        }
    }

    fn set_state(&self, state: StageState) {
        {
            let mut log = self.log();
            let Some(summary) = log.current.and_then(|stage| log.stages.get_mut(&stage)) else { return };
            summary.state = state;
        }
        self.send(None);
    }

    fn send(&self, item: Option<&str>) {
        let event = {
            let mut log = self.log();
            let Some(summary) = log.current.and_then(|stage| log.stages.get(&stage)).cloned() else { return };
            log.last_seq = log.last_seq.saturating_add(1);
            log.last_sent = Some(Instant::now());
            let event = JobEvent {
                job_id: self.id.clone(),
                seq: log.last_seq,
                stage: summary.stage,
                state: summary.state,
                item: item.map(str::to_owned),
                done: summary.done,
                total: summary.total,
                unit: summary.unit,
                can_cancel: summary.stage != Stage::Finish && summary.state == StageState::Running,
                message: summary.stage.message(),
            };
            if log.events.len() >= KEPT_EVENTS {
                log.events.pop_front();
            }
            log.events.push_back(event.clone());
            event
        };
        // The log is free again here, so the listener may ask for a snapshot.
        (self.listener)(&event);
    }

    fn log(&self) -> MutexGuard<'_, Log> {
        self.log.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
