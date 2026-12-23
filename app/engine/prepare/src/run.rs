//! Progress and stopping, with one form for all crates that do the work.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use hackbook_build::{CancelToken, Job, JobEvent, Stage, Unit};
use hackbook_fetch::{Cancel, Catalogue, FetchEvent, FetchStage};
use hackbook_types::{ComponentId, MessageKey};
use serde::{Deserialize, Serialize};

use crate::error::PrepareError;

/// Every step, in the order in which they run. The names never change, so the app can keep
/// a text or a picture for each of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    /// Checks the user's choices.
    Choices,
    MacModel,
    /// Gets the ACPI tables of the PC.
    PcTables,
    /// Plans our own ACPI tables.
    Acpi,
    Kexts,
    /// Reads the kernel patches. Only for AMD processors.
    AmdPatches,
    Config,
    /// Looks at the finished plan once more.
    PlanCheck,
    /// From here on it is a build.
    Folder,
    /// Also before the plan, if it needs a file from the internet.
    Download,
    Unpack,
    /// Compares the downloaded kexts with the plan.
    CheckDownloads,
    BuildStart,
    BuildFiles,
    BuildConfig,
    BuildCheck,
    BuildFinish,
}

impl Step {
    pub const ALL: [Step; 17] = [
        Step::Choices,
        Step::MacModel,
        Step::PcTables,
        Step::Acpi,
        Step::Kexts,
        Step::AmdPatches,
        Step::Config,
        Step::PlanCheck,
        Step::Folder,
        Step::Download,
        Step::Unpack,
        Step::CheckDownloads,
        Step::BuildStart,
        Step::BuildFiles,
        Step::BuildConfig,
        Step::BuildCheck,
        Step::BuildFinish,
    ];

    /// The same text as in JSON.
    pub const fn name(self) -> &'static str {
        match self {
            Step::Choices => "choices",
            Step::MacModel => "macModel",
            Step::PcTables => "pcTables",
            Step::Acpi => "acpi",
            Step::Kexts => "kexts",
            Step::AmdPatches => "amdPatches",
            Step::Config => "config",
            Step::PlanCheck => "planCheck",
            Step::Folder => "folder",
            Step::Download => "download",
            Step::Unpack => "unpack",
            Step::CheckDownloads => "checkDownloads",
            Step::BuildStart => "buildStart",
            Step::BuildFiles => "buildFiles",
            Step::BuildConfig => "buildConfig",
            Step::BuildCheck => "buildCheck",
            Step::BuildFinish => "buildFinish",
        }
    }

    /// The text is in [`crate::texts`].
    pub const fn message(self) -> MessageKey {
        MessageKey::from_static(match self {
            Step::Choices => "prepare.step.choices",
            Step::MacModel => "prepare.step.macModel",
            Step::PcTables => "prepare.step.pcTables",
            Step::Acpi => "prepare.step.acpi",
            Step::Kexts => "prepare.step.kexts",
            Step::AmdPatches => "prepare.step.amdPatches",
            Step::Config => "prepare.step.config",
            Step::PlanCheck => "prepare.step.planCheck",
            Step::Folder => "prepare.step.folder",
            Step::Download => "prepare.step.download",
            Step::Unpack => "prepare.step.unpack",
            Step::CheckDownloads => "prepare.step.checkDownloads",
            Step::BuildStart => "prepare.step.buildStart",
            Step::BuildFiles => "prepare.step.buildFiles",
            Step::BuildConfig => "prepare.step.buildConfig",
            Step::BuildCheck => "prepare.step.buildCheck",
            Step::BuildFinish => "prepare.step.buildFinish",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepState {
    Running,
    Done,
    Failed,
    Cancelled,
}

/// What the app shows. Each step sends `Running` at least once and then one other state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepEvent {
    pub step: Step,
    pub state: StepState,
    /// A download or a file of the build. Never a path of this computer.
    pub item: Option<String>,
    /// Of the whole step, and it never goes back.
    pub done: u64,
    /// `None` if nobody knows how much there is.
    pub total: Option<u64>,
    pub unit: Unit,
    pub can_cancel: bool,
    pub message: MessageKey,
}

type Listener = dyn Fn(&StepEvent) + Send + Sync;

/// Stops a [`Run`] from any thread. It stops soon, but not in the middle of a file that is
/// being written, and not once the build gets its final name.
#[derive(Clone, Debug, Default)]
pub struct Stop {
    fetch: Cancel,
    build: CancelToken,
}

impl Stop {
    pub fn stop(&self) {
        self.fetch.cancel();
        self.build.cancel();
    }

    pub fn is_stopped(&self) -> bool {
        self.fetch.is_cancelled()
    }
}

/// One try. A plan and the build that follows may share it. Use a new one after an error.
pub struct Run {
    listener: Arc<Listener>,
    pub(crate) job: Job,
    stop: Stop,
}

impl Run {
    /// `id` is any text that tells the runs apart. `listener` gets every event, sometimes on
    /// other threads, so it should be quick.
    pub fn new(id: impl Into<String>, listener: impl Fn(&StepEvent) + Send + Sync + 'static) -> Self {
        let listener: Arc<Listener> = Arc::new(listener);
        let to = Arc::clone(&listener);
        let job = Job::new(id, move |event| to(&from_build(event)));
        let stop = Stop { fetch: Cancel::new(), build: job.cancel_token() };
        Run { listener, job, stop }
    }

    /// For tests, and for a plan that nobody waits for.
    pub fn quiet() -> Self {
        Run::new("quiet", |_| {})
    }

    pub fn stopper(&self) -> Stop {
        self.stop.clone()
    }

    pub(crate) fn cancel(&self) -> &Cancel {
        &self.stop.fetch
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.stop.is_stopped()
    }

    pub(crate) fn send(&self, event: StepEvent) {
        (self.listener)(&event);
    }

    /// Does one step between its first and its last event. A run that was stopped does not
    /// begin the step, and a step that was finished after the stop does not count.
    pub(crate) fn step<T>(
        &self,
        step: Step,
        work: impl FnOnce(&Counter<'_>) -> Result<T, PrepareError>,
    ) -> Result<T, PrepareError> {
        let counter = Counter { run: self, step, state: Mutex::new((0, None, Unit::Steps)) };
        counter.send(StepState::Running, None);
        let result = if self.is_stopped() { Err(PrepareError::Cancelled) } else { work(&counter) };
        let result = if self.is_stopped() { Err(PrepareError::Cancelled) } else { result };
        counter.send(
            match &result {
                Ok(_) => StepState::Done,
                Err(PrepareError::Cancelled) => StepState::Cancelled,
                Err(_) => StepState::Failed,
            },
            None,
        );
        result
    }
}

/// How far one step is.
pub(crate) struct Counter<'a> {
    run: &'a Run,
    step: Step,
    /// Done, total and their unit.
    state: Mutex<(u64, Option<u64>, Unit)>,
}

impl Counter<'_> {
    pub fn total(&self, total: u64, unit: Unit) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = (0, Some(total), unit);
    }

    pub fn at(&self, done: u64, item: Option<String>) {
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.0 = state.0.max(done);
        }
        self.send(StepState::Running, item);
    }

    fn send(&self, state: StepState, item: Option<String>) {
        let (done, total, unit) = *self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let done = if state == StepState::Done { total.unwrap_or(done) } else { done };
        let can_cancel = state == StepState::Running;
        self.run.send(StepEvent { step: self.step, state, item, done, total, unit, can_cancel, message: self.step.message() });
    }
}

/// Adds up the bytes of all downloads, which come at the same time from several threads.
pub(crate) struct Downloads<'a> {
    counter: &'a Counter<'a>,
    done: Mutex<BTreeMap<ComponentId, u64>>,
}

impl<'a> Downloads<'a> {
    pub fn new<'b>(counter: &'a Counter<'a>, catalogue: &Catalogue, ids: impl Iterator<Item = &'b ComponentId>) -> Self {
        let sizes = ids.filter_map(|id| catalogue.component(id)).map(|item| item.size);
        counter.total(sizes.fold(0, u64::saturating_add), Unit::Bytes);
        Downloads { counter, done: Mutex::default() }
    }
}

impl hackbook_fetch::Progress for Downloads<'_> {
    fn event(&self, event: FetchEvent) {
        // A damaged file in the cache is hashed first and then downloaded. Its hash is not
        // progress, so only a finished check counts.
        let counts = event.stage == FetchStage::Download || event.state == hackbook_fetch::StageState::Done;
        let Some(id) = event.item else { return };
        // Held while sending, so that two threads can't send their sums in the wrong order.
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        if counts {
            let own = done.entry(id.clone()).or_default();
            *own = (*own).max(event.done);
        }
        let sum = done.values().copied().fold(0, u64::saturating_add);
        self.counter.at(sum, Some(id.to_string()));
    }
}

fn from_build(event: &JobEvent) -> StepEvent {
    let step = match event.stage {
        Stage::Preflight => Step::BuildStart,
        Stage::Assemble => Step::BuildFiles,
        Stage::Config => Step::BuildConfig,
        Stage::Check => Step::BuildCheck,
        Stage::Finish => Step::BuildFinish,
    };
    let state = match event.state {
        hackbook_build::StageState::Running => StepState::Running,
        hackbook_build::StageState::Done => StepState::Done,
        hackbook_build::StageState::Failed => StepState::Failed,
        hackbook_build::StageState::Cancelled => StepState::Cancelled,
    };
    StepEvent {
        step,
        state,
        item: event.item.clone(),
        done: event.done,
        total: event.total,
        unit: event.unit,
        can_cancel: event.can_cancel,
        message: step.message(),
    }
}
