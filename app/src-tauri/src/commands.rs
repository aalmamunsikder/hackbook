//! What the interface can ask for. Every decision is made in `hackbook-core` and the engine.
//!
//! The checked PC stays here. The interface gets a view of it with a number and sends only
//! that number back, so a decision never rests on data that went through the web view.

use crate::system::System;
pub use hackbook_desk::{ago, open, root};
use hackbook_core::advice::Advice;
use hackbook_core::pc::{self, Pc, Question, View};
use hackbook_core::renew::Gain;
use hackbook_desk::real::{OldPorts, Which};
use hackbook_core::{guide, job, make, report, sample, versions, Report};
use hackbook_detect::Detection;
use hackbook_types::FormFactor;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

#[derive(Default)]
pub struct Jobs {
    /// Counts jobs, so that stopping or starting one ends the job before it.
    count: Arc<AtomicU64>,
    /// What stops the job that is running.
    running: Arc<Mutex<Option<Running>>>,
    /// The last job that made a stick, with what the page has to know after it was drawn again.
    talk: Mutex<Option<Arc<Mutex<Heard>>>>,
    /// The program ends, so nobody reads the page any more.
    ends: Arc<AtomicBool>,
    read: Arc<crate::real::Read>,
    /// The folder of the last finished build, or of the one that `last_files` found. The interface never sees the path.
    pub made: Arc<Mutex<Option<PathBuf>>>,
}

pub enum Running {
    Build(hackbook_prepare::Stop),
    Macos(hackbook_fetch::Cancel),
    /// It can refuse to stop, and it always says what state the stick is in.
    Stick(hackbook_usb::Stop),
}

/// Nobody may leave a stick half finished without knowing it.
const MAKES_STICK: &str = "A USB stick is being made right now. Wait until it is finished, or stop it first.";

/// The number of one job.
#[derive(Clone)]
pub struct Mine {
    count: Arc<AtomicU64>,
    number: u64,
}

impl Mine {
    /// It was not stopped, and no newer job has begun.
    pub fn is_mine(&self) -> bool {
        self.count.load(Ordering::SeqCst) == self.number
    }
}

/// The events of a job that makes a stick.
pub struct Heard {
    events: Channel<JobEvent>,
    tasks: JobEvent,
    last: Option<JobEvent>,
}

/// Sends the events of a stick, whatever happens to the window.
pub struct Talk {
    heard: Arc<Mutex<Heard>>,
    running: Arc<Mutex<Option<Running>>>,
    ends: Arc<AtomicBool>,
    over: bool,
}

impl Talk {
    /// Whether the person can still read how it ends.
    pub fn is_heard(&self) -> bool {
        !self.ends.load(Ordering::SeqCst)
    }

    pub fn send(&self, event: JobEvent) {
        let mut heard = open(&self.heard);
        let _ = heard.events.send(event.clone());
        heard.last = Some(event);
    }

    pub fn end(mut self, event: JobEvent) {
        // The page can start the next job as soon as it hears the end.
        *open(&self.running) = None;
        self.over = true;
        self.send(event);
    }
}

/// Also after a fault in the job, so that it does not block the next one.
impl Drop for Talk {
    fn drop(&mut self) {
        if !self.over {
            *open(&self.running) = None;
            let body = "We don't know what is on the stick now. Make it again before you use it.";
            self.send(JobEvent::Failed(make::Failure::new(make::FailureKind::Stick, "Something went wrong on our side", body)));
        }
    }
}

impl Jobs {
    /// Ends the job that is running and begins the next one. A stick is never left that way.
    fn next(&self, running: Option<Running>) -> Result<Mine, String> {
        let mut slot = open(&self.running);
        match slot.take() {
            Some(Running::Build(stop)) => stop.stop(),
            Some(Running::Macos(cancel)) => cancel.cancel(),
            Some(stick) => {
                *slot = Some(stick);
                return Err(MAKES_STICK.into());
            }
            None => {}
        }
        *slot = running;
        Ok(Mine { number: self.count.fetch_add(1, Ordering::SeqCst) + 1, count: self.count.clone() })
    }

    pub fn start(&self, running: Running) -> Result<Mine, String> {
        self.begin(Some(running))
    }

    /// For every job that makes no stick. `running` can also be told later.
    pub fn begin(&self, running: Option<Running>) -> Result<Mine, String> {
        let mine = self.next(running)?;
        // How the last stick ended is old news now. After a fault of the window it would hide that this job was stopped.
        *open(&self.talk) = None;
        Ok(mine)
    }

    pub fn start_stick(&self, stop: hackbook_usb::Stop, tasks: JobEvent, events: Channel<JobEvent>) -> Result<Talk, String> {
        self.next(Some(Running::Stick(stop)))?;
        let _ = events.send(tasks.clone());
        let heard = Arc::new(Mutex::new(Heard { events, tasks, last: None }));
        *open(&self.talk) = Some(heard.clone());
        Ok(Talk { heard, running: self.running.clone(), ends: self.ends.clone(), over: false })
    }

    pub fn makes_stick(&self) -> bool {
        matches!(&*open(&self.running), Some(Running::Stick(_)))
    }

    /// Gives the events of the last stick to another page.
    pub fn watch(&self, events: Channel<JobEvent>) -> bool {
        let Some(heard) = open(&self.talk).clone() else { return false };
        let mut heard = open(&heard);
        for event in [Some(&heard.tasks), heard.last.as_ref()].into_iter().flatten() {
            let _ = events.send(event.clone());
        }
        heard.events = events;
        true
    }

    /// Asks the job to stop. `false` if a stick is at a point where that would do harm. Then the
    /// job goes on.
    pub fn stop(&self) -> bool {
        if let Some(Running::Stick(stop)) = &*open(&self.running) {
            return stop.request();
        }
        self.next(None).is_ok()
    }

    /// For a page that is gone. A stick is finished all the same: see `watch`.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn end(&self) {
        let _ = self.next(None);
    }

    /// Before the program ends: stops a stick as soon as that does no harm, and waits for it.
    pub fn wind_down(&self) {
        self.ends.store(true, Ordering::SeqCst);
        while self.makes_stick() {
            self.stop();
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Plays a job back. The demo only reports progress and does no work.
    pub fn play(&self, tasks: Vec<job::Task>, events: Channel<JobEvent>) -> Result<(), String> {
        let mine = self.begin(None)?;
        std::thread::spawn(move || {
            if events.send(JobEvent::Tasks(tasks.clone())).is_err() {
                return;
            }
            let start = Instant::now();
            while mine.is_mine() {
                let now = job::progress(&tasks, start.elapsed().as_millis() as u32);
                let done = now.done;
                if events.send(JobEvent::Progress(now)).is_err() || done {
                    return;
                }
                std::thread::sleep(Duration::from_millis(60));
            }
        });
        Ok(())
    }
}

/// Does the work of a job. A fault in it becomes a failure with these words, or the page would wait for ever.
pub fn told<T>(body: &str, work: impl FnOnce() -> Result<T, make::Failure>) -> Result<T, make::Failure> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(make::Failure::new(make::FailureKind::Other, "Something went wrong on our side", body)))
}

pub enum Source {
    Sample(Report),
    Real(Pc),
}

/// Every PC since the start of the program. The number is the place in the list.
#[derive(Default)]
pub struct Pcs(Mutex<Vec<Arc<Source>>>);

impl Pcs {
    fn list(&self) -> MutexGuard<'_, Vec<Arc<Source>>> {
        open(&self.0)
    }

    fn add(&self, source: Source) -> Checked {
        let (view, demo) = match &source {
            Source::Sample(report) => (View::from(report.clone()), true),
            Source::Real(pc) => (pc.view(), false),
        };
        let mut list = self.list();
        list.push(Arc::new(source));
        Checked { id: list.len() - 1, demo, view }
    }

    /// The PC that the person looks at now.
    pub fn newest(&self) -> Option<Arc<Source>> {
        self.list().last().cloned()
    }

    pub fn get(&self, id: usize) -> Result<Arc<Source>, String> {
        self.list().get(id).cloned().ok_or_else(|| "Check the PC again first.".into())
    }
}

#[derive(Serialize)]
pub struct Checked {
    id: usize,
    /// A made-up PC, not a real one.
    demo: bool,
    #[serde(flatten)]
    view: View,
}

/// The page is drawn, so the window can appear without a white flash.
#[tauri::command]
pub fn ready(window: WebviewWindow) -> Result<bool, String> {
    crate::frame::drawn(&window).map_err(|e| e.to_string())?;
    Ok(crate::frame::inset(&window))
}

/// What Hackbook can do on this system, for the first page.
#[tauri::command]
pub fn system() -> pc::Here {
    pc::here(crate::real::can_build())
}

/// The sample PC to start with, for tests and to look around.
#[tauri::command]
pub fn demo() -> Option<String> {
    std::env::var("HACKBOOK_DEMO").ok().filter(|name| !name.is_empty())
}

#[tauri::command]
pub fn sample(pcs: State<Pcs>, name: &str) -> Result<Checked, String> {
    let report = match name {
        "ready" => sample::ready(),
        "change" => sample::one_change(),
        "blocked" => sample::blocked(),
        _ => return Err(format!("There is no sample PC called {name}.")),
    };
    Ok(pcs.add(Source::Sample(report)))
}

/// Looks at this PC. It reads only and needs no administrator rights.
#[tauri::command(async)]
pub fn check(pcs: State<Pcs>) -> Result<Checked, String> {
    Ok(pcs.add(Source::Real(pc::check(&root())?)))
}

/// The same PC again after the person said whether it is a laptop or a desktop.
#[tauri::command(async)]
pub fn tell_shape(pcs: State<Pcs>, pc: usize, shape: FormFactor) -> Result<Checked, String> {
    let source = pcs.get(pc)?;
    let Source::Real(real) = &*source else { return Err("This is a sample PC.".into()) };
    Ok(pcs.add(Source::Real(real.with_shape(shape)?)))
}

/// What to ask before this number of cores is used. `null` if nothing speaks against it.
#[tauri::command(async)]
pub fn cores_in_doubt(pcs: State<Pcs>, pc: usize, cores: u16) -> Result<Option<Question>, String> {
    match &*pcs.get(pc)? {
        Source::Real(real) => Ok(real.doubt_about_cores(cores)),
        Source::Sample(_) => Err("This is a sample PC.".into()),
    }
}

/// The same PC again after the person said how many real cores its processor has. `sure` means
/// that they have said yes to the question of `cores_in_doubt`.
#[tauri::command(async)]
pub fn tell_cores(pcs: State<Pcs>, pc: usize, cores: u16, sure: Option<bool>) -> Result<Checked, String> {
    let source = pcs.get(pc)?;
    let Source::Real(real) = &*source else { return Err("This is a sample PC.".into()) };
    let told = if sure == Some(true) { real.with_confirmed_cores(cores) } else { real.with_cores(cores) };
    Ok(pcs.add(Source::Real(told?)))
}

/// The same PC again after the person chose the graphics for macOS.
#[tauri::command(async)]
pub fn tell_display(pcs: State<Pcs>, pc: usize, display: &str) -> Result<Checked, String> {
    let source = pcs.get(pc)?;
    let Source::Real(real) = &*source else { return Err("This is a sample PC.".into()) };
    Ok(pcs.add(Source::Real(real.with_display(display)?)))
}

/// What to ask before this version goes on this drive.
#[tauri::command(async)]
pub fn questions(pcs: State<Pcs>, pc: usize, release: versions::Release, drive: &str) -> Result<Vec<Question>, String> {
    match &*pcs.get(pc)? {
        Source::Sample(_) => Ok(Vec::new()),
        Source::Real(pc) => pc.questions(release, drive),
    }
}

/// The alternatives that the last finished files for this PC and version used.
#[tauri::command(async)]
pub fn tries_so_far(pcs: State<Pcs>, pc: usize, release: versions::Release) -> Result<Vec<String>, String> {
    Ok(remembered(&*pcs.get(pc)?, release))
}

fn remembered(source: &Source, release: versions::Release) -> Vec<String> {
    match source {
        // A report can come from another PC of the same kind.
        Source::Real(pc) if !pc.opened => crate::real::tries_so_far(pc, release),
        _ => Vec::new(),
    }
}

/// Finished startup files from before, also from before a restart.
#[derive(Serialize)]
pub struct LastFiles {
    release: versions::Release,
    /// Of the version: "Sequoia".
    name: &'static str,
    /// When they were made: "2 days ago".
    made: String,
    /// The drive that they were made for, if it is still in this PC.
    drive: Option<String>,
    /// The person has changed them in the editor.
    edited: bool,
    /// They are on the installer drive that was made last.
    on_drive: bool,
    /// Their number, to ask only once about them.
    id: String,
    /// The Hackbook that made them: "1.2.0".
    app: String,
    /// The number of this one.
    now: &'static str,
    /// What new files would have for this PC. Empty if they are from this version, or if nothing would be better.
    gains: Vec<Gain>,
    /// Why they have other USB ports than the person wants, or null.
    old_ports: Option<OldPorts>,
    advice: Advice,
}

/// The newest finished files for this PC. `show_files` opens them then. `on_drive`: rather those on the last installer drive.
/// `release`: only the last ones of this version.
#[tauri::command(async)]
pub fn last_files(jobs: State<Jobs>, pcs: State<Pcs>, pc: usize, on_drive: bool, release: Option<versions::Release>) -> Result<Option<LastFiles>, String> {
    let source = pcs.get(pc)?;
    let Source::Real(real) = &*source else { return Ok(None) };
    // A report can come from another PC of the same kind.
    let installer = hackbook_desk::why::installer().map(|installer| installer.build);
    let which = match (release, &installer) {
        (Some(release), _) => Which::Of(release),
        (None, Some(id)) if on_drive => Which::Rather(id),
        _ => Which::Newest,
    };
    let Some(last) = (!real.opened).then(|| crate::real::last_files(real, which)).flatten() else { return Ok(None) };
    *open(&jobs.made) = Some(last.folder);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs());
    Ok(Some(LastFiles { release: last.release, name: last.release.name(), made: ago(last.made_at, now), drive: last.drive, edited: last.edited, on_drive: installer.is_some_and(|build| build == last.id), id: last.id, app: last.app, now: env!("CARGO_PKG_VERSION"), gains: last.gains, old_ports: last.old_ports, advice: last.advice }))
}

/// The install guide. For a real PC it needs the finished files, because they decide on the BIOS
/// settings. `whole`: all of macOS is on the stick. Without it, the last stick decides.
#[tauri::command(async)]
pub fn guide(pcs: State<Pcs>, pc: usize, release: versions::Release, drive: &str, whole: Option<bool>) -> Result<guide::Guide, String> {
    match &*pcs.get(pc)? {
        Source::Sample(report) => make_guide(report, release, drive),
        Source::Real(real) => {
            let ready = System::of_this_computer().and_then(|system| system.ready(real, release, drive));
            let ready = ready.map_err(|failure| format!("{}. {}", failure.title, failure.body))?;
            let last = || hackbook_desk::why::installer().is_some_and(|last| last.whole && last.build == ready.build.info.id);
            real.guide(release, drive, &ready.advice, whole.unwrap_or_else(last))
        }
    }
}

fn make_guide(report: &Report, release: versions::Release, drive: &str) -> Result<guide::Guide, String> {
    if !versions::choices(report).iter().any(|c| c.id == release && c.possible) {
        return Err("This PC can't run that version of macOS.".into());
    }
    let target = report.drives.iter().find(|d| d.id == drive).ok_or("That drive is not in this PC.")?;
    Ok(guide::guide(report, release, target))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "data")]
pub enum JobEvent {
    Tasks(Vec<job::Task>),
    Progress(job::Progress),
    Now(make::Now),
    Failed(make::Failure),
    Finished(Finished),
}

/// What a job has made. Each job has only one of them.
#[derive(Clone, Serialize)]
#[serde(untagged)]
pub enum Finished {
    Files(Advice),
    Macos(crate::stick::GotMacos),
    Stick(hackbook_core::stick::Done),
}

impl JobEvent {
    pub fn tasks(titles: &[&'static str]) -> JobEvent {
        JobEvent::Tasks(titles.iter().map(|title| job::Task { title, ms: 0, steps: Vec::new() }).collect())
    }
}

#[tauri::command]
pub fn build(
    jobs: State<Jobs>,
    bench: State<Arc<crate::stick::Bench>>,
    pcs: State<Pcs>,
    pc: usize,
    release: versions::Release,
    drive: String,
    agreed: make::Agreed,
    tries: Vec<String>,
    pictures: bool,
    logs: bool,
    events: Channel<JobEvent>,
) -> Result<(), String> {
    let source = pcs.get(pc)?;
    match &*source {
        Source::Sample(report) if report.verdict() == report::Verdict::Blocked => {
            return Err("macOS can't run on this PC, so there is nothing to build.".into())
        }
        Source::Sample(report) => jobs.play(job::build(report), events)?,
        Source::Real(real) if real.opened => return Err("This report comes from another PC. Build the startup files on that PC.".into()),
        Source::Real(_) if !agreed.untested => return Err("Nobody has tested this yet, so you have to agree first.".into()),
        Source::Real(_) => {
            build_real(&jobs, source, Wanted { release, drive, agreed, tries, pictures, logs }, events)?;
            // The stick gets the new files, not the ones of before.
            bench.close();
        }
    }
    Ok(())
}

struct Wanted {
    release: versions::Release,
    drive: String,
    agreed: make::Agreed,
    tries: Vec<String>,
    pictures: bool,
    logs: bool,
}

fn build_real(jobs: &Jobs, source: Arc<Source>, wanted: Wanted, events: Channel<JobEvent>) -> Result<(), String> {
    let mine = jobs.begin(None)?;
    let (running, read, made) = (jobs.running.clone(), jobs.read.clone(), jobs.made.clone());
    std::thread::spawn(move || {
        let Source::Real(pc) = &*source else { return };
        let _ = events.send(JobEvent::tasks(&make::TASKS));
        let made_up = root();
        let made_up = (made_up != std::path::Path::new("/")).then_some(made_up);
        let show = { let (events, mine) = (events.clone(), mine.clone()); move |now| if mine.is_mine() { let _ = events.send(JobEvent::Now(now)); } };
        let order = make::Order { release: wanted.release, drive: &wanted.drive, agreed: wanted.agreed, tries: &wanted.tries, ports: None, pictures: wanted.pictures, logs: wanted.logs };
        let body = "The startup files were not finished, and nothing else was changed. Close Hackbook, open it again and try once more.";
        let result = told(body, || crate::real::build(pc, order, made_up.as_deref(), &read, show, |handle| {
            let mut slot = open(&running);
            // Stop was pressed, or a newer job began, before there was a handle for it.
            if mine.is_mine() { *slot = Some(Running::Build(handle)) } else { handle.stop() }
        }));
        if !mine.is_mine() {
            return;
        }
        let _ = events.send(match result {
            Ok(done) => {
                *open(&made) = Some(done.folder);
                JobEvent::Finished(Finished::Files(done.advice))
            }
            Err(failure) => JobEvent::Failed(failure),
        });
    });
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Shown {
    Shown,
    /// The person has moved, deleted or changed the files, or they are for another drive.
    Gone,
}

/// Shows startup files in the file manager. With a PC, a version and a drive it shows only the
/// files for exactly these, or says that they are gone. Without them it shows the ones that were
/// finished last, or that `last_files` has found.
#[tauri::command(async)]
pub fn show_files(jobs: State<Jobs>, pcs: State<Pcs>, pc: Option<usize>, release: Option<versions::Release>, drive: Option<&str>) -> Result<Shown, String> {
    let folder = match (pc, release, drive) {
        (Some(pc), Some(release), Some(drive)) => {
            let source = pcs.get(pc)?;
            let Source::Real(real) = &*source else { return Err("This is a sample PC, so there are no files.".into()) };
            match System::of_this_computer().and_then(|system| system.ready(real, release, drive)) {
                Ok(ready) => ready.build.folder,
                Err(_) => return Ok(Shown::Gone),
            }
        }
        _ => open(&jobs.made).clone().ok_or("There are no startup files yet.")?,
    };
    crate::show::open_folder(&folder).map(|()| Shown::Shown)
}

/// Stops the job that is running. `false` means that a stick is at a point where it can't be
/// stopped, so the job goes on. A stick that stops ends with the event `failed`.
#[tauri::command]
pub fn stop(jobs: State<Jobs>) -> bool {
    jobs.stop()
}

/// A saved report. It holds what was found, never the answer, so an old report gets today's rules.
#[derive(Serialize, serde::Deserialize)]
struct Saved {
    format: u32,
    detection: Detection,
}

impl Saved {
    /// 1 was the report of the demo.
    const FORMAT: u32 = 2;
}

/// Asks where to save the report. Returns the file name, or nothing if cancelled.
#[tauri::command]
pub async fn save_report(app: AppHandle, window: WebviewWindow, pcs: State<'_, Pcs>, pc: usize) -> Result<Option<String>, String> {
    let source = pcs.get(pc)?;
    let Source::Real(pc) = &*source else { return Err("This is a sample PC, so there is no report to save.".into()) };
    let text = serde_json::to_string_pretty(&Saved { format: Saved::FORMAT, detection: pc.detection.clone() }).map_err(|e| e.to_string())?;
    let picked = app
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Save Report")
        .set_file_name(format!("{} report.json", file_name(&pc.detection.profile.board.display_name)))
        .add_filter("Hackbook report", &["json"])
        .blocking_save_file();
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else { return Ok(None) };
    std::fs::write(&path, text).map_err(|e| format!("The report could not be saved. {e}"))?;
    Ok(path.file_name().map(|n| n.to_string_lossy().into_owned()))
}

/// The name of a PC without characters that a file name can't have.
fn file_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { ' ' }).take(60).collect();
    let clean = clean.trim_matches([' ', '.']);
    if clean.is_empty() { "PC".into() } else { clean.into() }
}

#[tauri::command]
pub async fn open_report(app: AppHandle, window: WebviewWindow, pcs: State<'_, Pcs>) -> Result<Option<Checked>, String> {
    let picked = crate::editor::made_up_choice().or_else(|| {
        let dialog = app.dialog().file().set_parent(&window).set_title("Open a Report");
        dialog.add_filter("Hackbook or Hardware Sniffer report", &["json"]).blocking_pick_file()?.into_path().ok()
    });
    let Some(path) = picked else { return Ok(None) };
    let mut pc = read_report(&path)?;
    pc.opened = true;
    Ok(Some(pcs.add(Source::Real(pc))))
}

#[derive(serde::Deserialize)]
struct Mark {
    format: u32,
}

/// Our own report, or the `Report.json` that Hardware Sniffer makes for OpCore Simplify.
fn read_report(path: &std::path::Path) -> Result<Pc, String> {
    const NOT_OURS: &str = "This file is not a report from Hackbook or Hardware Sniffer.";
    if std::fs::metadata(path).map_err(|e| format!("The report could not be opened. {e}"))?.len() > 5_000_000 {
        return Err(NOT_OURS.into());
    }
    let text = std::fs::read(path).map_err(|e| format!("The report could not be opened. {e}"))?;
    // The number comes first, because another version may have other fields.
    let Ok(mark) = serde_json::from_slice::<Mark>(&text) else {
        let found = hackbook_detect::import_sniffer_report(&text).map_err(|error| match error {
            hackbook_detect::ImportError::Incomplete { missing } if missing.len() < 3 => {
                "This report is not complete. Make it again with Hardware Sniffer, or check that PC with Hackbook.".to_owned()
            }
            _ => NOT_OURS.to_owned(),
        })?;
        return pc::from_detection(found);
    };
    if mark.format != Saved::FORMAT {
        return Err("This report was made by a different version of Hackbook.".into());
    }
    let saved: Saved = serde_json::from_slice(&text).map_err(|_| NOT_OURS)?;
    pc::from_detection(saved.detection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_reports_open() {
        let dir = std::env::temp_dir().join(format!("hackbook-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("r.json");
        let empty = Detection { profile: Default::default(), questions: vec![], issues: vec![] };
        std::fs::write(&file, serde_json::to_string(&Saved { format: Saved::FORMAT, detection: empty.clone() }).unwrap()).unwrap();
        assert!(read_report(&file).is_ok_and(|pc| pc.detection == empty));
        for old in [r#"{"format": 1, "pc": "from the demo"}"#, r#"{"format": 3, "machine": "from the future"}"#] {
            std::fs::write(&file, old).unwrap();
            assert!(read_report(&file).is_err_and(|e| e.contains("different version")));
        }
        for bad in ["", "{}", "[1,2]", "not json", r#"{"format": 2}"#] {
            std::fs::write(&file, bad).unwrap();
            assert!(read_report(&file).is_err());
        }
        std::fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read_report(&file).is_err());
        // The report of Hardware Sniffer, which OpCore Simplify uses. Windows may put a mark in front.
        let sniffer = r#"{"Motherboard": {"Name": "Example Board Z390", "Chipset": "Intel Z390", "Platform": "Desktop"},
            "BIOS": {"Firmware Type": "UEFI", "System Type": "x64-based PC"},
            "CPU": {"Manufacturer": "Intel", "Processor Name": "Intel Core i7-8700K", "Codename": "Coffee Lake-S", "Core Count": "6", "CPU Count": "1", "SIMD Features": "SSE4.2, AVX2"},
            "GPU": {"Intel UHD Graphics 630": {"Manufacturer": "Intel", "Codename": "Coffee Lake", "Device ID": "8086-3E92", "Device Type": "Integrated GPU"}}}"#;
        for text in [sniffer.to_owned(), format!("\u{feff}{sniffer}")] {
            std::fs::write(&file, text).unwrap();
            assert!(read_report(&file).unwrap().detection.profile.gpus.len() == 1);
        }
        std::fs::write(&file, r#"{"CPU": {"Processor Name": "Example"}}"#).unwrap();
        assert!(read_report(&file).is_err_and(|e| e.contains("not complete")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The page that is drawn again after a fault of the window must hear that the build was stopped, and nothing of an old stick.
    #[test]
    fn a_new_job_makes_the_end_of_the_last_stick_old_news() {
        let page = || Channel::new(|_| Ok(()));
        let jobs = Jobs::default();
        let stick = || jobs.start_stick(Default::default(), JobEvent::tasks(&["a"]), page()).unwrap();
        let end = || JobEvent::Failed(make::Failure::new(make::FailureKind::Stick, "a", "b"));
        stick().end(end());
        jobs.end();
        assert!(jobs.watch(page()), "no other job has begun");
        jobs.begin(None).unwrap();
        jobs.end();
        assert!(!jobs.watch(page()));
        stick().end(end());
        jobs.play(vec![], page()).unwrap();
        assert!(!jobs.watch(page()));
        let talk = stick();
        assert!(jobs.begin(None).is_err() && jobs.watch(page()), "a stick that is being made is never forgotten");
        talk.end(end());
    }

    #[test]
    fn a_fault_in_the_work_becomes_a_failure() {
        assert!(told("a", || Ok(1)).is_ok_and(|it| it == 1));
        let failure = told::<()>("a", || panic!("made up")).unwrap_err();
        assert!(failure.kind == make::FailureKind::Other && failure.body == "a" && !failure.stopped);
    }

    #[test]
    fn the_guide_needs_a_version_and_a_drive_that_fit() {
        assert!(make_guide(&sample::blocked(), versions::Release::Sequoia, "crucial").is_err());
        assert!(make_guide(&sample::ready(), versions::Release::HighSierra, "crucial").is_err());
        assert!(make_guide(&sample::ready(), versions::Release::Sequoia, "other").is_err());
        assert!(make_guide(&sample::ready(), versions::Release::Sequoia, "crucial").is_ok());
    }

    #[test]
    fn a_real_pc_never_gets_the_playback_of_the_demo() {
        let pcs = Pcs::default();
        let empty = Detection { profile: Default::default(), questions: vec![], issues: vec![] };
        let real = pcs.add(Source::Real(pc::from_detection(empty).unwrap()));
        let made_up = pcs.add(Source::Sample(sample::ready()));
        assert!(!real.demo && made_up.demo && real.id != made_up.id);
        assert!(matches!(&*pcs.get(real.id).unwrap(), Source::Real(_)) && matches!(&*pcs.get(made_up.id).unwrap(), Source::Sample(_)));
        assert!(pcs.get(7).is_err());
    }

    #[test]
    fn the_end_of_a_build_brings_the_advice_as_data() {
        use hackbook_core::advice::{Bios, Try};
        let line = guide::Line { title: "a".into(), detail: "b".into(), value: Some("c".into()) };
        let advice = Advice {
            notes: vec![],
            bios: Bios { must: vec![line.clone()], check: vec![], save: line, open: "d".into() },
            next: vec![],
            tries: vec![Try { id: "e".into(), title: "f".into(), body: "g".into(), purpose: "h".into(), symptom: "i".into(), symptom_text: "j".into(), used: true }],
            sounds: vec![],
        };
        let line = serde_json::json!({ "title": "a", "detail": "b", "value": "c" });
        assert_eq!(
            serde_json::to_value(JobEvent::Finished(Finished::Files(advice))).unwrap(),
            serde_json::json!({ "kind": "finished", "data": {
                "notes": [],
                "bios": { "must": [line], "check": [], "save": line, "open": "d" },
                "next": [],
                "tries": [{ "id": "e", "title": "f", "body": "g", "purpose": "h", "symptom": "i", "symptom_text": "j", "used": true }],
            } })
        );
    }

    #[test]
    fn the_last_files_come_as_data() {
        let advice: Advice = serde_json::from_value(serde_json::json!({
            "notes": [], "bios": { "must": [], "check": [], "save": { "title": "a", "detail": "b", "value": null }, "open": "c" }, "next": [], "tries": [],
        }))
        .unwrap();
        let last = LastFiles { release: versions::Release::BigSur, name: "Big Sur", made: ago(0, 7_200), drive: None, edited: true, on_drive: true, id: "a".into(), app: "1.2.0".into(), now: "1.3.0", gains: Vec::new(), old_ports: Some(OldPorts::DoesNotFit), advice: advice.clone() };
        assert_eq!(
            serde_json::to_value(last).unwrap(),
            serde_json::json!({ "release": "big-sur", "name": "Big Sur", "made": "2 hours ago", "drive": null, "edited": true, "on_drive": true, "id": "a", "app": "1.2.0", "now": "1.3.0", "gains": [], "old_ports": "doesNotFit", "advice": serde_json::to_value(advice).unwrap() })
        );
    }

    #[test]
    fn a_real_pc_answers_every_question_of_the_pages() {
        let empty = Detection { profile: Default::default(), questions: vec![], issues: vec![] };
        let checked = serde_json::to_value(Pcs::default().add(Source::Real(pc::from_detection(empty).unwrap()))).unwrap();
        for field in ["id", "demo", "report", "verdict", "focus", "choices", "drive", "words", "older", "asks_shape", "asks_cores", "cores", "notes", "missing", "limit", "displays"] {
            assert!(checked.get(field).is_some(), "{field}");
        }
    }

    #[test]
    fn a_failure_has_a_kind_that_does_not_depend_on_its_words() {
        let failure = make::Failure::new(make::FailureKind::DoesNotFit, "a", "b");
        assert_eq!(
            serde_json::to_value(JobEvent::Failed(failure)).unwrap(),
            serde_json::json!({ "kind": "failed", "data": { "kind": "does_not_fit", "title": "a", "body": "b", "stopped": false } })
        );
        assert!(make::Failure::new(make::FailureKind::Stopped, "a", "b").stopped);
    }

    #[test]
    fn the_time_of_the_last_files_is_told_in_words() {
        const DAY: u64 = 86_400;
        let now = 1_000 * DAY;
        for (passed, words) in [(0, "less than an hour ago"), (3_600, "1 hour ago"), (DAY - 1, "23 hours ago"), (DAY, "1 day ago"), (59 * DAY, "59 days ago"), (60 * DAY, "2 months ago"), (800 * DAY, "2 years ago")] {
            assert_eq!(ago(now - passed, now), words);
        }
        assert_eq!(ago(now + 1, now), "some time ago");
    }

    #[test]
    fn another_pc_does_not_get_the_tries_of_this_one() {
        let empty = Detection { profile: Default::default(), questions: vec![], issues: vec![] };
        let mut other = pc::from_detection(empty).unwrap();
        other.opened = true;
        for source in [Source::Real(other), Source::Sample(sample::ready())] {
            assert!(remembered(&source, versions::Release::Sequoia).is_empty());
        }
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name("ACME / X:1"), "ACME   X 1");
        assert_eq!(file_name("../.."), "PC");
    }
}
