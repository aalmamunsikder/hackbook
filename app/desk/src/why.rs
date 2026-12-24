//! After an installer drive was made: did macOS start, and if not, why. This is what the window asks for.
//!
//! The log is explained by `hackbook-startlog`, and the files on the drive are changed by the
//! editor, with a copy from before. What is remembered between two starts of the PC is in one small file
//! without serial numbers, paths or names of a person: see [`Memory`].

mod words;

use crate::editor::Desk;
use crate::logs::{self, Look, Starts};
use crate::real::open_store;
use crate::{ago, open};
use hackbook_build::{DriveKind, Host, RealHost};
use hackbook_core::make::{Failure, FailureKind};
use hackbook_core::versions::Release;
use hackbook_efi::{At, Edit, Finding, Level, StartLogs, To};
use hackbook_host::{Folders, IdentityStore};
use hackbook_startlog::{Line, Stage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
pub use words::{Step, Why};

/// Lines of the log for the window. The whole file is on the drive.
const LINES: usize = 400;

/// An installer drive that Hackbook has finished on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installer {
    /// `BuildInfo::id` of the files on it.
    pub build: String,
    pub release: Release,
    /// "Home PC"
    pub pc: String,
    /// "SanDisk Ultra"
    pub drive: String,
    /// "32 GB"
    pub size: String,
    /// The key for the list of drives, if we know the maker of the PC.
    pub key: Option<String>,
    pub laptop: bool,
    pub made_at: u64,
    /// The person has said that macOS runs.
    pub runs: bool,
    /// All of macOS is on it.
    #[serde(default)]
    pub whole: bool,
}

/// A change on a drive, to compare the next start with the one before it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Tried {
    /// See [`mark`].
    place: String,
    /// Names of the logs and crash reports from before the change.
    seen: Vec<String>,
    stage: Option<Stage>,
    /// [`REPAIR`] or the name of a try.
    change: String,
    /// Tries that were made on this drive, the last one included.
    all: Vec<String>,
}

/// What Hackbook keeps about the last drive.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    installer: Option<Installer>,
    tried: Option<Tried>,
}

fn memory() -> Memory {
    open_store().and_then(|(_, store)| store.starts()).unwrap_or_default()
}

/// Nothing depends on it: without it Hackbook only doesn't ask or compare.
fn remember(change: impl FnOnce(&mut Memory)) {
    if let Some((folders, _)) = open_store() {
        remember_in(&folders, change);
    }
}

fn remember_in(folders: &Folders, change: impl FnOnce(&mut Memory)) {
    let Ok(store) = IdentityStore::open(&folders.identities) else { return };
    let mut memory = store.starts().unwrap_or_default();
    change(&mut memory);
    let _ = store.remember_starts(&memory);
}

/// Right before a drive is erased or changed. What was on it does not count any more.
/// What was known goes back to the caller, for [`put_back`].
pub fn forget_installer(folders: &Folders) -> Memory {
    let mut before = Memory::default();
    remember_in(folders, |memory| before = std::mem::take(memory));
    before
}

/// The drive was not changed after all, so what was made before is still good. `before`: what [`forget_installer`] gave back.
pub fn put_back(folders: &Folders, before: Memory) {
    remember_in(folders, |memory| *memory = before);
}

/// The person wants to begin again.
pub fn start_over() {
    remember(|memory| *memory = Memory::default());
}

/// A drive is finished.
pub fn made_installer(folders: &Folders, installer: Installer) {
    remember_in(folders, |memory| *memory = Memory { installer: Some(installer), tried: None });
}

/// The finished files were changed in the same way as those on the drive.
pub(crate) fn follow(old: &str, new: &str) {
    remember(|memory| {
        if let Some(installer) = memory.installer.as_mut().filter(|installer| installer.build == old) {
            installer.build = new.to_owned();
        }
    });
}

pub fn macos_runs() {
    remember(|memory| {
        if let Some(installer) = &mut memory.installer {
            installer.runs = true;
        }
    });
}

pub fn installer() -> Option<Installer> {
    memory().installer
}

/// What the window says about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Return {
    pub release: Release,
    /// "Sequoia"
    pub name: &'static str,
    pub pc: String,
    pub drive: String,
    pub size: String,
    pub laptop: bool,
    /// "2 hours ago"
    pub made: String,
}

/// The question "Did macOS start?" is open.
pub fn returning() -> Option<Return> {
    let Installer { release, pc, drive, size, laptop, made_at, .. } = installer().filter(|installer| !installer.runs)?;
    Some(Return { release, name: release.name(), pc, drive, size, laptop, made: ago(made_at, RealHost.now()) })
}

/// Recognises a place without its path. The same stick can get another path, and then it counts as a new one.
fn mark(folder: &Path) -> String {
    let volume = RealHost.volume(folder).unwrap_or_default();
    let hash = Sha256::digest([folder.as_os_str().as_encoded_bytes(), b"\0", volume.as_bytes()].concat());
    hash.iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

/// A drive with startup files or logs on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub detail: &'static str,
    #[serde(skip)]
    outside: bool,
}

impl Place {
    fn promise(&self) -> String {
        if self.outside {
            format!("This changes the startup files on {}. The installer on it stays, and the drives inside this PC are not touched.", self.name)
        } else {
            format!("This changes only the startup files on {}. Everything else on it stays.", self.name)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    pub drives: Vec<Place>,
    /// Only one drive can be meant, so nobody has to choose.
    pub one: Option<String>,
}

fn found(mut drives: Vec<Place>) -> Found {
    drives.sort_by_key(|place| !place.outside);
    let mut outside = drives.iter().filter(|place| place.outside);
    let one = outside.next().filter(|_| outside.next().is_none()).map(|place| place.id.clone());
    Found { one, drives }
}

pub(crate) fn name_of(folder: &Path) -> String {
    let last = || folder.file_name().map(|name| name.to_string_lossy().into_owned());
    RealHost.drive_name(folder).filter(|_| !made_up()).or_else(last).unwrap_or_else(|| {
        // The top of a drive on Windows: `E:\`
        let letter = folder.to_string_lossy().trim_end_matches('\\').to_owned();
        if letter.is_empty() { "The drive".into() } else { format!("Drive {letter}") }
    })
}

/// In a test build the drives are folders.
fn made_up() -> bool {
    cfg!(debug_assertions) && std::env::var_os("HACKBOOK_DRIVES").is_some()
}

/// A USB stick or another drive with a cable.
pub(crate) fn is_outside(folder: &Path) -> bool {
    #[cfg(debug_assertions)]
    if let Some(folders) = std::env::var_os("HACKBOOK_DRIVES") {
        return std::env::split_paths(&folders).any(|drive| !drive.as_os_str().is_empty() && folder.starts_with(hackbook_host::real_place(&drive)));
    }
    RealHost.drive_kind(folder) == DriveKind::Removable
}

/// What to do after an update of OpenCore, and how to start from the drive.
pub(crate) fn try_update(folder: &Path, stick: bool) -> (Vec<Step>, String) {
    let (memory, name) = (memory(), name_of(folder));
    let copies = folder.join(hackbook_build::COPY_FILE).is_file();
    words::try_update(&words::About { name: &name, key: memory.installer.as_ref().and_then(|installer| installer.key.as_deref()) }, stick, copies)
}

fn place(folder: &Path) -> Place {
    let kind = if made_up() { DriveKind::Removable } else { RealHost.drive_kind(folder) };
    let detail = match kind {
        DriveKind::Removable => "A drive outside this PC",
        // Windows also says this about some drives on a USB cable.
        DriveKind::Internal if cfg!(unix) => "A drive inside this PC",
        _ => "A drive with startup files",
    };
    Place { id: mark(folder), name: name_of(folder), detail, outside: kind == DriveKind::Removable }
}

/// The change that the first button makes.
pub const REPAIR: &str = "repair";

/// Another number for the sound chip: `sound:12`. macOS runs already, so this is no try for the start.
pub const SOUND: &str = "sound:";

fn sound(change: &str) -> Option<u16> {
    change.strip_prefix(SOUND)?.parse().ok()
}

/// What the change needs.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Work {
    Get(Vec<String>),
    Fix(String),
    /// Paths of settings and start options.
    Set(Vec<Setting>),
    Logs,
    /// The settings can't be read, so an earlier version comes back.
    Earlier { id: String, when: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Setting {
    Switch(&'static str, bool),
    Text(&'static str, &'static str),
    Option { word: &'static str, value: Option<&'static str> },
}

/// What the files on the drive are like, as far as the explanation needs it.
#[derive(Clone, Debug, Default)]
struct Files {
    /// They can be read.
    open: bool,
    can_change: bool,
    logs: Option<StartLogs>,
    findings: Vec<Finding>,
    amd: bool,
    /// Reasons whose settings are right already, so a repair would change nothing.
    settled: Vec<&'static str>,
    /// `CpuTscSync.kext` is there, so adding it again would not help.
    has_clock_driver: bool,
    /// Tries that would change something here.
    tries: Vec<&'static str>,
    /// The newest version from before, if the settings are damaged.
    earlier: Option<(String, String)>,
}

fn is_on(desk: &Desk, path: &str) -> bool {
    desk.is_on(path).unwrap_or(false)
}

impl Files {
    fn read(desk: &Desk, folder: &Path) -> Files {
        let opened = match desk.open_folder(folder) {
            Ok(opened) => opened,
            Err(_) => return Files::default(),
        };
        let Some(frame) = opened.frame else {
            let earlier = opened.broken.and_then(|broken| broken.versions.into_iter().find(|version| !version.unsure)).map(|version| (version.id, version.when));
            return Files { earlier, ..Files::default() };
        };
        let mut tries = Vec::new();
        if desk.is_on("Booter/Quirks/EnableWriteUnprotector").is_some() {
            tries.push("otherMemorySettings");
        }
        if desk.is_on("Booter/Quirks/SetupVirtualMap").is_some() {
            tries.push("flipVirtualMap");
        }
        let amd = is_on(desk, "Kernel/Emulate/DummyPowerManagement");
        // Intel mainboards need it, and only those for Threadripper may do without.
        if amd && is_on(desk, "Booter/Quirks/DevirtualiseMmio") {
            tries.insert(0, "fewerMemoryChanges");
        }
        if !desk.has_option("npci") {
            tries.push("pciAddresses");
        }
        let right = |setting: &Setting| match setting {
            Setting::Switch(path, on) => desk.is_on(path).is_none_or(|now| now == *on),
            Setting::Text(path, text) => desk.text(path).is_none_or(|now| now == *text),
            Setting::Option { word, .. } => desk.has_option(word),
        };
        let settled = words::BY_SETTING.into_iter().filter(|id| words::settings(id, amd).is_some_and(|all| all.iter().all(right))).collect();
        Files { open: true, settled, can_change: frame.status.read_only.is_none(), logs: Some(frame.status.logs), findings: frame.findings, amd, has_clock_driver: desk.has_kext(words::CLOCK_DRIVER), tries, earlier: None }
    }

    fn finding(&self, name: &str) -> Option<&Finding> {
        let below = format!("{name}:");
        self.findings.iter().find(|one| one.id == name || one.id.starts_with(&below))
    }

    /// Nothing in them stops a start.
    fn in_order(&self) -> bool {
        self.open && !self.findings.iter().any(|one| one.level != Level::Advice)
    }
}

/// The settings of one try. `back`: as they were before it.
fn settings_of(desk: &Desk, id: &str, back: bool) -> Vec<Setting> {
    let on = |path: &str| is_on(desk, path);
    match id {
        "otherMemorySettings" => {
            let old = !on("Booter/Quirks/EnableWriteUnprotector");
            vec![Setting::Switch("Booter/Quirks/EnableWriteUnprotector", old), Setting::Switch("Booter/Quirks/RebuildAppleMemoryMap", !old), Setting::Switch("Booter/Quirks/SyncRuntimePermissions", !old)]
        }
        "flipVirtualMap" => vec![Setting::Switch("Booter/Quirks/SetupVirtualMap", !on("Booter/Quirks/SetupVirtualMap"))],
        "fewerMemoryChanges" => vec![Setting::Switch("Booter/Quirks/DevirtualiseMmio", back)],
        "pciAddresses" => {
            let word = if on("Kernel/Emulate/DummyPowerManagement") { "npci=0x3000" } else { "npci=0x2000" };
            vec![Setting::Option { word, value: if back { None } else { Some("") } }]
        }
        _ => Vec::new(),
    }
}

fn set(desk: &Desk, settings: &[Setting]) -> Result<(), Failure> {
    let path = |text: &str| -> Vec<At> { text.split('/').map(|part| At::Key(part.to_owned())).collect() };
    settings.iter().try_for_each(|setting| desk.edit(&match setting {
        Setting::Switch(place, on) => Edit::Set { path: path(place), to: To::On(*on) },
        Setting::Text(place, text) => Edit::Set { path: path(place), to: To::Text((*text).to_owned()) },
        Setting::Option { word, value } => Edit::Option { word: (*word).to_owned(), value: value.map(str::to_owned) },
    }))
}

/// The drive that the page is about.
struct Here {
    folder: PathBuf,
    place: Place,
    stage: Option<Stage>,
    /// Names of all logs. Another drive at the same place has others.
    seen: Vec<String>,
    repair: Option<Work>,
    tries: Vec<&'static str>,
    /// The last try did not help, so the next one takes its place.
    in_vain: Option<String>,
    /// Nobody but the person can say if it helped.
    ask: bool,
    all: Vec<String>,
    log: Vec<Line>,
    crash: Vec<Line>,
    /// What waits for the person's yes.
    plan: Option<Planned>,
    /// The version from before the last change, and what was remembered then.
    undo: Option<(String, Option<Tried>)>,
}

struct Planned {
    change: String,
    mark: String,
    earlier: Option<String>,
}

/// One line of the question before a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Change {
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub title: String,
    pub body: String,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Done {
    pub drive: String,
    pub title: String,
    pub body: String,
    pub steps: Vec<Step>,
    /// How to start from the drive, for the button.
    pub restart: String,
    pub undo: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LogText {
    pub title: String,
    pub lines: Vec<Line>,
}

/// The pages after a start. Only one drive at a time.
#[derive(Default)]
pub struct Visit {
    desk: Desk,
    here: Mutex<Option<Here>>,
    /// A folder that the person has pointed to, because the system does not open drives by itself.
    chosen: Mutex<Option<PathBuf>>,
    writes: AtomicBool,
    /// Somebody wanted to close the window in the meantime.
    leaves: AtomicBool,
}

/// Files on a drive are being changed until this is dropped.
struct Writes<'a>(&'a AtomicBool);

impl<'a> Writes<'a> {
    fn begin(writes: &'a AtomicBool) -> Writes<'a> {
        writes.store(true, Ordering::SeqCst);
        Writes(writes)
    }
}

impl Drop for Writes<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn failure(title: &str, body: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Other, title, body)
}

fn gone() -> Failure {
    failure("The drive is gone", "Plug it in again and wait a moment. Nothing on it was changed.")
}

/// The same drive is still at its place, and nothing was started from it since the page was opened.
fn still_there(here: &Here) -> Result<(), Failure> {
    if !here.folder.join("EFI").is_dir() {
        return Err(gone());
    }
    if mark(&here.folder) != here.place.id || names_on(&here.folder) != here.seen {
        return Err(failure("The drive has changed", "It is another drive, or it was used in between. Go back and open it again. Nothing on it was changed."));
    }
    Ok(())
}

fn names_on(folder: &Path) -> Vec<String> {
    logs::all(folder).into_iter().map(|name| name.file).collect()
}

fn nothing_to_do() -> Failure {
    failure("There is nothing to change", "The files on the drive have this change already. Plug the drive in again and look once more.")
}

impl Visit {
    /// Files on a drive are being changed. If so, the window stays until [`Visit::may_leave`].
    pub fn holds(&self) -> bool {
        let writes = self.writes.load(Ordering::SeqCst);
        if writes {
            self.leaves.store(true, Ordering::SeqCst);
        }
        writes
    }

    /// Once after a change: somebody wanted to close the window while it was made.
    pub fn may_leave(&self) -> bool {
        self.leaves.swap(false, Ordering::SeqCst)
    }

    pub fn drives() -> Found {
        found(logs::places().iter().map(|folder| place(folder)).collect())
    }

    /// The same again as soon as a drive has come or gone, and otherwise after `most`.
    pub fn wait(most: Duration) -> Found {
        let (first, end) = (Self::drives(), Instant::now() + most);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(500));
            let now = Self::drives();
            if now != first {
                return now;
            }
        }
        first
    }

    /// A drive or folder that the person has chosen. Gives its id.
    pub fn choose(&self, folder: &Path) -> Result<String, Failure> {
        let folder = logs::place_of(folder).ok_or_else(|| failure("There is nothing from OpenCore here", "Choose the drive that you started from. It has a folder EFI on it."))?;
        let id = mark(&folder);
        *open(&self.chosen) = Some(folder);
        Ok(id)
    }

    /// Reads the newest start from this drive and explains it. Changes nothing.
    pub fn why(&self, id: &str) -> Result<Why, Failure> {
        let chosen = open(&self.chosen).clone().filter(|folder| logs::place_of(folder).is_some());
        let folder = logs::places().into_iter().chain(chosen).find(|folder| mark(folder) == id).ok_or_else(gone)?;
        let place = place(&folder);
        self.why_in(&folder, place, memory())
    }

    fn why_in(&self, folder: &Path, place: Place, memory: Memory) -> Result<Why, Failure> {
        let tried = memory.tried.filter(|tried| tried.place == place.id);
        let names = logs::all(folder);
        let new = tried.as_ref().and_then(|tried| logs::newest_since(&names, &tried.seen));
        let starts = logs::read(folder, Look { file: new, search: "", lines: LINES });
        let files = Files::read(&self.desk, &starts.folder);
        let about = words::About { name: &place.name, key: memory.installer.as_ref().and_then(|installer| installer.key.as_deref()) };
        let (why, repair) = words::explain(&starts, &files, tried.as_ref(), &about);
        let Starts { lines, crash_lines, diagnosis, .. } = starts;
        let in_vain = tried.as_ref().filter(|_| why.in_vain || why.ask).map(|tried| tried.change.clone());
        *open(&self.here) = Some(Here {
            folder: folder.to_owned(),
            place,
            stage: diagnosis.stage,
            seen: names.into_iter().map(|name| name.file).collect(),
            repair,
            tries: why.tries.iter().map(|one| one.id).collect(),
            in_vain,
            ask: why.ask,
            all: tried.map(|tried| tried.all).unwrap_or_default(),
            log: lines,
            crash: crash_lines,
            plan: None,
            undo: None,
        });
        Ok(why)
    }

    /// Opens this drive for a change that has nothing to do with the last start.
    pub fn look(&self, id: &str) -> Result<(), Failure> {
        let chosen = open(&self.chosen).clone().filter(|folder| logs::place_of(folder).is_some());
        let folder = logs::places().into_iter().chain(chosen).find(|folder| mark(folder) == id).ok_or_else(gone)?;
        self.look_in(&folder);
        Ok(())
    }

    fn look_in(&self, folder: &Path) {
        *open(&self.here) = Some(Here {
            folder: folder.to_owned(),
            place: place(folder),
            stage: None,
            seen: names_on(folder),
            repair: None,
            tries: Vec::new(),
            in_vain: None,
            ask: false,
            all: Vec::new(),
            log: Vec::new(),
            crash: Vec::new(),
            plan: None,
            undo: None,
        });
    }

    fn here<T>(&self, work: impl FnOnce(&mut Here) -> Result<T, Failure>) -> Result<T, Failure> {
        work(open(&self.here).as_mut().ok_or_else(gone)?)
    }

    /// The last lines of the log, or of the crash report if there is one.
    pub fn log(&self) -> Result<LogText, Failure> {
        self.here(|here| Ok(if here.crash.is_empty() {
            LogText { title: "What OpenCore wrote".into(), lines: here.log.clone() }
        } else {
            LogText { title: "What macOS wrote when it crashed".into(), lines: here.crash.clone() }
        }))
    }

    /// What a change would do. It can need a download. Nothing is on the drive before [`Visit::apply`].
    /// `helped`: the person says that macOS came further with the last try. Only asked for if [`Why::ask`].
    pub fn plan(&self, change: &str, helped: bool) -> Result<Plan, Failure> {
        let (folder, body, work, in_vain) = self.here(|here| {
            here.plan = None;
            let work = if change == REPAIR { here.repair.clone() } else { None };
            if work.is_none() && !here.tries.contains(&change) && sound(change).is_none() {
                return Err(nothing_to_do());
            }
            still_there(here)?;
            Ok((here.folder.clone(), here.place.promise(), work, here.in_vain.clone().filter(|_| change != REPAIR && !(here.ask && helped))))
        })?;
        let title = if change == REPAIR { "Repair the installer drive?" } else if sound(change).is_some() { "Try other sound settings?" } else { "Try this change?" };
        if let Some(Work::Earlier { id, when }) = work {
            self.here(|here| {
                here.plan = Some(Planned { change: change.to_owned(), mark: String::new(), earlier: Some(id) });
                Ok(())
            })?;
            return Ok(Plan { title: title.into(), body, changes: vec![Change { title: "The files from before come back".into(), detail: format!("Hackbook kept them {when}.") }] });
        }
        // What an earlier plan has changed in the memory of the editor is gone with this.
        self.desk.open_folder(&folder)?.frame.ok_or_else(gone)?;
        match work {
            Some(Work::Get(files)) => self.desk.get_drivers(&files)?,
            Some(Work::Fix(id)) => self.desk.edit(&Edit::Fix { id })?,
            Some(Work::Set(settings)) => set(&self.desk, &settings)?,
            Some(Work::Logs) => self.desk.start_logs(true)?,
            Some(Work::Earlier { .. }) => return Err(nothing_to_do()),
            None if sound(change).is_some() => self.desk.edit(&Edit::Sound { number: sound(change).unwrap_or_default() })?,
            None => {
                if let Some(last) = &in_vain {
                    set(&self.desk, &settings_of(&self.desk, last, true))?;
                }
                set(&self.desk, &settings_of(&self.desk, change, false))?;
            }
        }
        let (changes, mark) = self.desk.changes()?;
        if changes.is_empty() {
            return Err(nothing_to_do());
        }
        self.here(|here| {
            here.plan = Some(Planned { change: change.to_owned(), mark, earlier: None });
            Ok(())
        })?;
        Ok(Plan { title: title.into(), body, changes: changes.into_iter().map(words::change).collect() })
    }

    pub fn stop(&self) {
        self.desk.stop_getting();
    }

    /// Makes the change that the person has seen. Every new file is read back.
    pub fn apply(&self) -> Result<Done, Failure> {
        let _writes = Writes::begin(&self.writes);
        let (Planned { change, mark: seen, earlier }, folder) = self.here(|here| {
            still_there(here)?;
            Ok((here.plan.take().ok_or_else(nothing_to_do)?, here.folder.clone()))
        })?;
        let memory = memory();
        let undo = match earlier {
            Some(id) => {
                self.desk.open_folder(&folder)?;
                self.desk.repair(&id)?;
                None
            }
            None => {
                // The clock can go back, so the newest version is not always the one of this change.
                let before = self.desk.versions()?;
                self.desk.save(&seen)?;
                self.desk.versions()?.into_iter().find(|version| !before.iter().any(|old| old.id == version.id)).map(|version| version.id)
            }
        };
        if let Some(number) = sound(&change) {
            return self.here(|here| Ok(words::sound_done(&here.place.name, number)));
        }
        let old = memory.tried.filter(|tried| tried.place == mark(&folder));
        self.here(|here| {
            let mut all = here.all.clone();
            if change != REPAIR {
                all.push(change.clone());
            }
            let tried = Tried { place: mark(&folder), seen: here.seen.clone(), stage: here.stage, change: change.clone(), all };
            remember(|memory| memory.tried = Some(tried));
            here.undo = undo.map(|id| (id, old));
            let about = words::About { name: &here.place.name, key: memory.installer.as_ref().and_then(|installer| installer.key.as_deref()) };
            Ok(words::done(&about, &change, here.repair.as_ref(), here.undo.is_some()))
        })
    }

    /// Puts the files from before the last change back.
    pub fn undo(&self) -> Result<(), Failure> {
        let _writes = Writes::begin(&self.writes);
        let (id, old, folder) = self.here(|here| {
            let (id, old) = here.undo.clone().ok_or_else(nothing_to_do)?;
            still_there(here)?;
            Ok((id, old, here.folder.clone()))
        })?;
        self.desk.open_folder(&folder)?.frame.ok_or_else(gone)?;
        self.desk.restore(&id)?;
        remember(|memory| memory.tried = old);
        self.here(|here| {
            here.undo = None;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests;
