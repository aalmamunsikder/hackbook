//! The editor for startup files: what the window and an agent can ask for. The rules, the words and the
//! careful saving are in `hackbook-efi`.
//!
//! Files that Hackbook made are never changed. A change makes a new set of them, and the old one
//! is the way back. Files from elsewhere are changed where they are, after a copy.

mod newer;

pub use newer::{Updated, Where};

use crate::real::{host, http, open_cache, Space, TURN};
use crate::system::System;
use crate::{ago, open};
use hackbook_build::{BuildFolder, BuildStopped, DriveKind, EditedFiles, FinishedBuild, Host, Job, Kind, Part, RealHost, UnpackedPart};
use hackbook_config::{MENU_THEME, OPENCORE, OPENCORE_WITH_LOGS};
use hackbook_core::make::{Failure, FailureKind};
use hackbook_core::pc::Pc;
use hackbook_core::versions::Release;
use hackbook_efi::save::{Copies, Earlier};
use hackbook_efi::{broken, driver_words, find, At, ChangeLine, Edit, Editor, Finding, Known, KnownDriver, KnownOpenCore, Level, List, NewFile, OpenError, Page, Section, Spot, Status, Writing, APPLE_HFS, APPLE_HFS_OLD, OPENCORE_FILE, PICTURE_MENU};
use hackbook_fetch::{Cache, Cancel, Catalogue, FetchError, FetchFailure, Fetcher, NoProgress, Payload, SystemClock, Unpacked};
use hackbook_host::{Folders, IdentityStore, SettingsChecker};
use hackbook_types::ComponentId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError, TryLockError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const OWN_DRIVERS: [&str; 4] = ["OpenRuntime.efi", "OpenHfsPlus.efi", "ResetNvramEntry.efi", PICTURE_MENU];
/// Apple's own drivers, of which our builds use one. They belong to no version of OpenCore.
const APPLE_DRIVERS: [(&str, &str); 2] = [(APPLE_HFS, "hfsplus"), (APPLE_HFS_OLD, "hfspluslegacy")];
const FILE_MOST: u64 = 128 << 20;
const FILES_MOST: usize = 4_000;
const CHECK_WAIT: Duration = Duration::from_secs(40);

/// The files that are open. Only one set at a time.
#[derive(Default)]
pub struct Desk {
    open: Mutex<Option<Open>>,
    /// Stops the download of a driver.
    getting: Mutex<Option<Cancel>>,
    /// Files with damaged settings that have earlier versions.
    broken: Mutex<Option<Spot>>,
}

struct Open {
    /// Another one for every set that is opened.
    number: u64,
    editor: Editor,
    /// Hackbook made them, and nobody has changed them since.
    own: Option<FinishedBuild>,
    title: String,
    sub: String,
    /// In macOS: the name of the drive, and whether it is a stick.
    used: Option<(String, bool)>,
}

fn number() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed)
}

fn folders() -> Result<Folders, Failure> {
    Folders::of_this_user().map_err(|e| host(e.user_error()))
}

fn failure(title: &str, body: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Other, title, body)
}

fn not_open() -> Failure {
    failure("No files are open", "Open the startup files again.")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

fn random() -> Option<[u8; hackbook_smbios::identity::RANDOM_LEN]> {
    hackbook_host::fresh_random().ok()
}

fn builds(folders: &Folders) -> Result<BuildFolder<'static>, Failure> {
    static HOST: RealHost = RealHost;
    BuildFolder::open(&HOST, &folders.builds).map_err(|error| Failure::from(&hackbook_prepare::PrepareError::from(error)))
}

/// The newest OpenCore that Hackbook knows.
pub(crate) fn newest_opencore() -> String {
    known().opencore.into_iter().next().map(|opencore| opencore.version).unwrap_or_default()
}

/// What the list of downloads says about OpenCore and its drivers.
pub(crate) fn known() -> Known {
    let Some(catalogue) = hackbook_core::pc::catalogue() else { return Known::default() };
    known_from(catalogue)
}

fn known_from(catalogue: &Catalogue) -> Known {
    let part = |id: &str| id.parse().ok().and_then(|id: ComponentId| catalogue.component(&id));
    let opencore = part(OPENCORE);
    let main = [(OPENCORE, false), (OPENCORE_WITH_LOGS, true)].into_iter().filter_map(|(id, logs)| {
        let item = part(id)?;
        let Payload::ZipArchive { extract, .. } = &item.payload else { return None };
        let rule = extract.iter().find(|rule| rule.output.as_str() == OPENCORE_FILE)?;
        Some(KnownOpenCore { hash: rule.tree_sha256, version: item.version.clone(), logs })
    }).collect();
    let kernel = |version: Option<hackbook_types::DarwinVersion>| version.map(|version| version.to_string()).unwrap_or_default();
    let mut drivers: Vec<KnownDriver> = Vec::new();
    for download in hackbook_kexts::downloads().unwrap_or_default() {
        let Some(item) = catalogue.component(&download.component) else { continue };
        let Payload::ZipArchive { kexts, .. } = &item.payload else { continue };
        let Some(info) = kexts.iter().find(|kext| kext.path == download.file) else { continue };
        let file = download.file.to_string();
        drivers.push(KnownDriver {
            list: List::Kexts,
            name: file.trim_end_matches(".kext").to_owned(),
            version: info.bundle_version.clone(),
            note: driver_words(&file).unwrap_or_default().to_owned(),
            component: download.component.to_string(),
            min: kernel(download.kernel.min),
            max: kernel(download.kernel.max),
            file,
        });
    }
    let efi_driver = |file: &str, component: &str, version: &str| KnownDriver {
        list: List::Drivers,
        name: file.to_owned(),
        version: version.to_owned(),
        note: driver_words(file).unwrap_or_default().to_owned(),
        component: component.to_owned(),
        min: String::new(),
        max: String::new(),
        file: file.to_owned(),
    };
    if let Some(item) = opencore {
        drivers.extend(OWN_DRIVERS.map(|file| efi_driver(file, OPENCORE, &item.version)));
    }
    drivers.extend(APPLE_DRIVERS.into_iter().filter(|(_, component)| part(component).is_some()).map(|(file, component)| efi_driver(file, component, "")));
    Known { opencore: main, drivers, no_rdrand: false }
}

/// Asks the processor itself, because its generation doesn't tell. On some old ones Linux hides the command, although
/// they have it, so this is never sure.
fn lacks_rdrand() -> bool {
    #[cfg(target_arch = "x86_64")]
    let has = std::arch::is_x86_feature_detected!("rdrand");
    #[cfg(not(target_arch = "x86_64"))]
    let has = true;
    !has
}

/// The download with the files of OpenCore.
fn variant(logs: bool) -> &'static str {
    if logs { OPENCORE_WITH_LOGS } else { OPENCORE }
}

/// Startup files that Hackbook has made on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OwnFiles {
    pub id: String,
    /// "macOS Sequoia"
    pub title: String,
    /// "Made 2 hours ago, in use"
    pub sub: String,
    pub used: bool,
}

fn made(build: &FinishedBuild) -> String {
    let word = if build.info.edited_from.is_some() { "Changed" } else { "Made" };
    format!("{word} {}", ago(build.info.made_at, now()))
}

fn title_of(build: &FinishedBuild) -> String {
    format!("macOS {}", build.info.release.name())
}

/// Newest first. Of a set that was changed only the one that the app uses now.
fn own_files(folders: &Folders) -> Result<Vec<FinishedBuild>, Failure> {
    let mut all = builds(folders)?.finished().map_err(|error| Failure::from(&hackbook_prepare::PrepareError::from(error)))?;
    all.sort_by_key(|build| std::cmp::Reverse(build.info.made_at));
    Ok(all)
}

/// The set where a chain of changes began.
fn root_of(all: &[FinishedBuild], build: &FinishedBuild) -> String {
    let mut id = build.info.id.clone();
    let mut from = build.info.edited_from.clone();
    for _ in 0..all.len() {
        let Some(before) = from.and_then(|from| all.iter().find(|build| build.info.id == from)) else { break };
        id = before.info.id.clone();
        from = before.info.edited_from.clone();
    }
    id
}

fn open_own(folders: &Folders, known: Known, id: &str) -> Result<Open, Failure> {
    let gone = || failure("The files are not there any more", "Somebody moved, deleted or changed them. If you have changed them yourself, use Choose Folder to open them.");
    let build = own_files(folders)?.into_iter().find(|build| build.info.id == id).ok_or_else(gone)?;
    builds(folders)?.verify(&build).map_err(|_| gone())?;
    // Hackbook makes files only for the PC that it runs on. Those from elsewhere can be for any PC.
    let editor = open_at(&build.folder, Known { no_rdrand: lacks_rdrand(), ..known })?;
    Ok(Open { number: number(), editor, title: title_of(&build), sub: made(&build), own: Some(build), used: None })
}

fn open_at(folder: &Path, known: Known) -> Result<Editor, Failure> {
    try_open(folder, known).map_err(wrong)
}

fn wrong(error: OpenError) -> Failure {
    failure(error.words().0, error.words().1)
}

fn try_open(folder: &Path, known: Known) -> Result<Editor, OpenError> {
    Editor::open(&RealHost, find(&RealHost, folder)?, known)
}

fn open_any(folders: &Folders, known: Known, folder: &Path) -> Result<Open, OpenError> {
    // Links on the way would hide that it is one of our own folders.
    let real = hackbook_host::real_place;
    let editor = try_open(&real(folder), known.clone())?;
    let efi = &editor.spot.efi;
    // The files that were found count, not the folder that was chosen: it can be the one above.
    if efi.starts_with(real(&folders.builds)) {
        let all = own_files(folders).unwrap_or_default();
        if let Some(build) = all.iter().find(|build| efi.starts_with(real(&build.folder))) {
            if let Ok(open) = open_own(folders, known, &build.info.id) {
                return Ok(open);
            }
        }
    }
    let name = |path: &Path| path.file_name().map(|name| name.to_string_lossy().into_owned());
    let title = efi.parent().and_then(name).or_else(|| name(efi)).unwrap_or_else(|| "Startup files".into());
    let sub = if RealHost.drive_kind(efi) == DriveKind::Removable { "On a USB drive" } else { "In a folder" };
    Ok(Open { number: number(), title, sub: sub.into(), own: None, editor, used: None })
}

/// The frame around every page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Frame {
    pub title: String,
    pub sub: String,
    pub own: bool,
    #[serde(flatten)]
    pub status: Status,
    /// Mistakes and tips. For the number beside "Overview".
    pub findings: Vec<Finding>,
    /// Drivers with a newer version.
    pub updates: usize,
    /// Their names.
    pub newer_drivers: Vec<String>,
    pub place: Where,
}

impl Open {
    /// Belongs to exactly this content.
    fn mark(&self) -> String {
        format!("{}.{}", self.number, self.editor.mark())
    }

    fn frame(&self) -> Frame {
        Frame {
            title: self.title.clone(),
            sub: self.sub.clone(),
            own: self.own.is_some(),
            status: self.editor.status(),
            findings: self.editor.findings(),
            updates: self.editor.updates().len(),
            newer_drivers: self.editor.updates().into_iter().map(|driver| driver.name).collect(),
            place: newer::place_of(self),
        }
    }
}

impl Desk {
    /// Startup files that Hackbook has made on this computer.
    pub fn places() -> Result<Vec<OwnFiles>, Failure> {
        let folders = folders()?;
        let used = IdentityStore::open(&folders.identities).map(|store| store.in_use()).unwrap_or_default();
        Ok(places(&own_files(&folders)?, &used))
    }

    pub fn open_own(&self, id: &str) -> Result<Frame, Failure> {
        Ok(self.put(open_own(&folders()?, known(), id)?))
    }

    /// The files for this version and drive. Nothing if they are gone.
    pub fn open_made(&self, pc: &Pc, release: Release, drive: &str) -> Result<Option<Frame>, Failure> {
        let Ok(ready) = System::of_this_computer()?.ready(pc, release, drive) else { return Ok(None) };
        Ok(Some(self.put(open_own(&folders()?, known(), &ready.build.info.id)?)))
    }

    pub fn open_folder(&self, folder: &Path) -> Result<Opened, Failure> {
        open_picked(&folders()?, self, folder)
    }

    /// Puts an earlier version in the place of files with damaged settings, and opens it.
    pub fn repair(&self, id: &str) -> Result<Frame, Failure> {
        repair(&folders()?, self, id)
    }

    /// The files that this PC starts with, or those on its stick, with a name for them.
    pub(crate) fn open_used(&self, folder: &Path, title: &str, sub: &str, stick: bool) -> Result<Frame, Failure> {
        let mut new = open_any(&folders()?, known(), folder).map_err(wrong)?;
        (new.title, new.sub, new.used) = (title.to_owned(), sub.to_owned(), Some((title.to_owned(), stick)));
        Ok(self.put(new))
    }

    pub(crate) fn see<T>(&self, look: impl FnOnce(&Editor) -> T) -> Result<T, Failure> {
        self.with(|open| Ok(look(&open.editor)))
    }

    /// How many drivers have a newer version. Nothing if no files are open.
    pub(crate) fn newer_drivers(&self) -> Option<usize> {
        self.see(|editor| editor.updates().len()).ok()
    }

    /// What the files have of the repair for a PC that wakes up by itself.
    pub(crate) fn asleep(&self) -> Result<hackbook_efi::Asleep, Failure> {
        self.see(|editor| editor.asleep(&RealHost))
    }

    pub(crate) fn keep_asleep(&self, plan: &hackbook_types::AcpiPlan) -> Result<(), Failure> {
        self.with(|open| open.editor.keep_asleep(&RealHost, plan).map_err(refused))
    }

    /// Saves files from elsewhere at once, for a repair that the person has seen. `false` if they had all of it already.
    pub(crate) fn save_plain(&self, reason: &str) -> Result<bool, Failure> {
        let folders = folders()?;
        self.with(|open| {
            if !open.editor.is_changed() {
                return Ok(false);
            }
            Copies::new(&RealHost, &folders.backups).save_as(&open.editor, Some(reason)).map_err(|e| failure(e.words().0, e.words().1))?;
            open.editor.saved();
            Ok(true)
        })
    }

    pub fn close(&self) {
        *open(&self.open) = None;
    }

    pub fn is_open(&self) -> bool {
        open(&self.open).is_some()
    }

    /// The folder EFI of the files that are open.
    pub fn folder(&self) -> Result<PathBuf, Failure> {
        self.with(|open| Ok(open.editor.spot.efi.clone()))
    }

    /// The id of the files, if Hackbook has made them.
    pub fn id(&self) -> Option<String> {
        open(&self.open).as_ref()?.own.as_ref().map(|build| build.info.id.clone())
    }

    /// Belongs to exactly the files that are on the drive now, also if the settings can't be read. Nothing if somebody took
    /// the drive out.
    pub fn print(&self) -> Option<String> {
        let spot = open(&self.open).as_ref().map(|open| open.editor.spot.clone());
        spot.or_else(|| open(&self.broken).clone())?.print(&RealHost)
    }

    pub fn way_to(&self, text: &str) -> Result<Vec<At>, Failure> {
        self.with(|open| Ok(open.editor.way_to(text)))
    }

    /// What must not be shown to anybody: see [`Editor::secrets`].
    pub fn secrets(&self) -> Vec<String> {
        open(&self.open).as_ref().map(|open| open.editor.secrets()).unwrap_or_default()
    }

    /// Belongs to exactly these files with exactly these changes, in every process. The same request
    /// on the same files gives the same one, until something is saved: that makes a new earlier version.
    /// So nobody can repeat a change that the person has taken back.
    pub fn seal(&self) -> Result<String, Failure> {
        let folders = folders()?;
        self.with(|open| {
            let versions = versions(&folders, open)?;
            let editor = &open.editor;
            let mut hash = Sha256::new();
            let mut add = |part: &[u8]| {
                hash.update((part.len() as u64).to_le_bytes());
                hash.update(part);
            };
            add(editor.spot.efi.to_string_lossy().as_bytes());
            // The settings are in it as a whole, so another base gives another seal.
            let changed = editor.changed_files();
            for (name, bytes) in &changed.puts {
                add(name.as_bytes());
                add(bytes);
            }
            add(&[]);
            for name in &changed.gone {
                add(name.as_bytes());
            }
            add(&[]);
            for version in &versions {
                add(version.id.as_bytes());
            }
            Ok(hash.finalize().iter().take(12).map(|byte| format!("{byte:02x}")).collect())
        })
    }

    /// `reveal` shows serial numbers. Without `ask` it is only the frame, for the overview.
    pub fn page(&self, ask: Option<Ask>, reveal: bool) -> Result<Shown, Failure> {
        self.with(|open| {
            let page = ask.map(|ask| match ask {
                Ask::Section(section) => open.editor.section(section, reveal),
                Ask::Path(path) => open.editor.page(&path, reveal),
                Ask::Search(words) => open.editor.search(&words),
            });
            Ok(Shown { frame: open.frame(), page })
        })
    }

    pub fn edit(&self, edit: &Edit) -> Result<(), Failure> {
        self.with(|open| open.editor.edit(edit, &random).map_err(refused))
    }

    pub fn undo(&self) -> Result<bool, Failure> {
        self.with(|open| Ok(open.editor.undo()))
    }

    pub fn redo(&self) -> Result<bool, Failure> {
        self.with(|open| Ok(open.editor.redo()))
    }

    /// A driver, table or tool from this computer.
    pub fn add_file(&self, list: List, picked: &Path) -> Result<(), Failure> {
        self.with(|open| add_picked(open, list, picked))
    }

    pub fn offers(&self, list: List) -> Result<Vec<Offer>, Failure> {
        self.with(|open| {
            let editor = &open.editor;
            let fits = |driver: &&KnownDriver| driver.list == list && editor.fits(driver);
            Ok(editor.known.drivers.iter().filter(fits).map(|driver| Offer {
                versions: hackbook_efi::versions(&driver.min, &driver.max),
                here: editor.version_of(driver).is_some(),
                driver: driver.clone(),
            }).collect())
        })
    }

    /// Switches the start logs on or off. Files of a known OpenCore are exchanged for those of
    /// the other variant, which are downloaded if they are not here yet.
    pub fn start_logs(&self, on: bool) -> Result<(), Failure> {
        let (number, change) = self.with(|open| {
            let change = open.editor.opencore().filter(|now| now.logs != on).is_some();
            if !change {
                open.editor.use_logs(on, Vec::new()).map_err(refused)?;
            }
            Ok((open.number, change))
        })?;
        if !change {
            return Ok(());
        }
        let id: ComponentId = variant(on).parse().map_err(|_| not_open())?;
        self.getting(|cancel| {
            let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
            unpacked(&folders()?, std::slice::from_ref(&id), cancel, |_, parts| {
                let mut files = newer::programs(parts.first().ok_or_else(not_open)?)?;
                // The start program is the same in both variants.
                files.retain(|file| file.path != hackbook_efi::START_FILE);
                self.with(|open| {
                    if cancel.is_cancelled() || open.number != number {
                        return Err(Failure::new(FailureKind::Stopped, "Stopped", "Nothing was changed."));
                    }
                    open.editor.use_logs(on, files).map_err(refused)
                })
            })
        })
    }

    /// Runs a download that [`Desk::stop_getting`] can stop.
    fn getting<T>(&self, work: impl FnOnce(&Cancel) -> Result<T, Failure>) -> Result<T, Failure> {
        let cancel = Cancel::new();
        *open(&self.getting) = Some(cancel.clone());
        let result = work(&cancel);
        *open(&self.getting) = None;
        result
    }

    /// Downloads drivers from GitHub, if they are not here yet, and puts them into the files.
    /// The file `OpenCore.efi` stands for the variant with start logs.
    pub fn get_drivers(&self, files: &[String]) -> Result<(), Failure> {
        if files.iter().any(|file| file == OPENCORE_FILE) {
            return self.start_logs(true);
        }
        get(self, |editor| {
            let logs = editor.opencore().is_some_and(|now| now.logs);
            let own = |mut driver: KnownDriver| {
                if driver.component == OPENCORE {
                    driver.component = variant(logs).into();
                }
                driver
            };
            editor.known.drivers.iter().filter(|driver| files.contains(&driver.file)).cloned().map(own).collect()
        })
    }

    /// All drivers that have a newer version, or only this one.
    pub fn update_drivers(&self, file: Option<&str>) -> Result<(), Failure> {
        get(self, |editor| editor.updates().into_iter().filter(|driver| file.is_none_or(|file| driver.file.eq_ignore_ascii_case(file))).collect())
    }

    /// Another look for the start menu. Hackbook's own one brings its files.
    pub(crate) fn use_look(&self, look: &str) -> Result<(), Failure> {
        let files = if look.eq_ignore_ascii_case(MENU_THEME) { pictures() } else { Vec::new() };
        self.with(|open| open.editor.use_look(look, files).map_err(refused))
    }

    pub fn stop_getting(&self) {
        if let Some(cancel) = &*open(&self.getting) {
            cancel.cancel();
        }
    }

    pub fn review(&self) -> Result<Review, Failure> {
        let folders = folders()?;
        self.with(|open| {
            let editor = &open.editor;
            let stops = editor.findings().into_iter().filter(|finding| finding.level == Level::Stop).map(|finding| finding.title);
            Ok(Review { changes: editor.changes(), check: check(&folders, editor), stops: stops.collect(), own: open.own.is_some(), mark: open.mark() })
        })
    }

    /// The changes and their mark, without OpenCore's own check, which can need a download.
    pub(crate) fn changes(&self) -> Result<(Vec<ChangeLine>, String), Failure> {
        self.with(|open| Ok((open.editor.changes(), open.mark())))
    }

    /// Whether a setting is on. Nothing if it is not there.
    pub(crate) fn is_on(&self, path: &str) -> Option<bool> {
        self.with(|open| Ok(open.editor.is_switched_on(path))).ok()?
    }

    /// A setting that is a text. Nothing if it is not there.
    pub(crate) fn text(&self, path: &str) -> Option<String> {
        self.with(|open| Ok(open.editor.text(path))).ok()?
    }

    /// Whether a start option is there: `npci`.
    pub(crate) fn has_kext(&self, bundle: &str) -> bool {
        self.with(|open| Ok(open.editor.has_kext(bundle))).unwrap_or(false)
    }

    pub(crate) fn has_option(&self, word: &str) -> bool {
        self.with(|open| Ok(open.editor.has_option(word))).unwrap_or(false)
    }

    /// Also gives the new folder, if the other pages use it from now on.
    pub fn save(&self, mark: &str) -> Result<(Saved, Option<PathBuf>), Failure> {
        save(&folders()?, self, mark)
    }

    pub fn versions(&self) -> Result<Vec<Version>, Failure> {
        let folders = folders()?;
        self.with(|open| versions(&folders, open))
    }

    /// Also gives the folder, if the other pages use it from now on.
    pub fn restore(&self, id: &str) -> Result<(Saved, Option<PathBuf>), Failure> {
        restore(&folders()?, self, id)
    }

    fn with<T>(&self, work: impl FnOnce(&mut Open) -> Result<T, Failure>) -> Result<T, Failure> {
        work(open(&self.open).as_mut().ok_or_else(not_open)?)
    }

    fn put(&self, new: Open) -> Frame {
        let frame = new.frame();
        *open(&self.open) = Some(new);
        frame
    }
}

/// Older sets of a chain are in "Earlier versions", but not one that the person went back to.
fn places(all: &[FinishedBuild], used: &[String]) -> Vec<OwnFiles> {
    let is_used = |build: &&FinishedBuild| used.contains(&build.info.id);
    let is_old = |build: &&FinishedBuild| all.iter().any(|other| other.info.edited_from.as_ref() == Some(&build.info.id));
    let mut shown: Vec<&FinishedBuild> = all.iter().filter(|build| is_used(build) || !is_old(build)).collect();
    shown.sort_by_key(|build| !is_used(build));
    shown.into_iter().map(|build| OwnFiles {
        id: build.info.id.clone(),
        title: title_of(build),
        sub: format!("{}{}", made(build), if is_used(&build) { ", in use" } else { "" }),
        used: is_used(&build),
    }).collect()
}

/// One of them.
#[derive(Serialize)]
pub struct Opened {
    pub frame: Option<Frame>,
    pub broken: Option<BrokenFiles>,
}

/// The settings can't be read, but there are earlier versions.
#[derive(Serialize)]
pub struct BrokenFiles {
    pub title: &'static str,
    pub body: &'static str,
    pub versions: Vec<Version>,
}

fn open_picked(folders: &Folders, desk: &Desk, folder: &Path) -> Result<Opened, Failure> {
    let error = match open_any(folders, known(), folder) {
        Ok(new) => return Ok(Opened { frame: Some(desk.put(new)), broken: None }),
        Err(error) => error,
    };
    if matches!(error, OpenError::Damaged(_) | OpenError::NoConfig) {
        if let Some(spot) = broken(&RealHost, &hackbook_host::real_place(folder)) {
            let versions = copies_of(folders, &spot);
            if !versions.is_empty() {
                *open(&desk.broken) = Some(spot);
                return Ok(Opened { frame: None, broken: Some(BrokenFiles { title: error.words().0, body: error.words().1, versions }) });
            }
        }
    }
    Err(wrong(error))
}

fn repair(folders: &Folders, desk: &Desk, id: &str) -> Result<Frame, Failure> {
    let spot = open(&desk.broken).clone().ok_or_else(not_open)?;
    Copies::new(&RealHost, &folders.backups).restore(&spot, id).map_err(|e| failure(e.words().0, e.words().1))?;
    *open(&desk.broken) = None;
    Ok(desk.put(open_any(folders, known(), &spot.efi).map_err(wrong)?))
}

/// What the interface wants to see. Only one of them.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ask {
    Section(Section),
    Path(Vec<At>),
    Search(String),
}

#[derive(Serialize)]
pub struct Shown {
    pub frame: Frame,
    pub page: Option<Page>,
}

fn refused(error: hackbook_efi::EditError) -> Failure {
    failure("This can't be changed like that", error.to_string())
}

/// Every file below a folder, with names from `name` on. Files that macOS hides beside others are
/// left out.
fn read_files(folder: &Path, name: &str, files: &mut Vec<NewFile>, room: &mut u64) -> Result<(), Failure> {
    let wrong = |_| failure("The files can't be read", "Copy them to your own folder first, and try again.");
    for (inner, kind) in RealHost.list(folder).map_err(wrong)? {
        let Some(inner) = inner.to_str().map(str::to_owned) else { return Err(refused(hackbook_efi::EditError::WrongFile)) };
        if inner == ".DS_Store" || inner.starts_with("._") {
            continue;
        }
        let (place, path) = (folder.join(&inner), format!("{name}/{inner}"));
        match kind {
            Kind::Folder if path.matches('/').count() < 20 => read_files(&place, &path, files, room)?,
            Kind::File => {
                let bytes = RealHost.read(&place, *room).map_err(wrong)?;
                *room = room.saturating_sub(bytes.len() as u64);
                files.push(NewFile { path, bytes });
            }
            _ => return Err(refused(hackbook_efi::EditError::WrongFile)),
        }
        if *room == 0 || files.len() > FILES_MOST {
            return Err(failure("This is too large", "Choose only the driver itself. Its name ends with .kext."));
        }
    }
    Ok(())
}

/// A driver is a folder. The person can also choose the folder with the drivers in it.
fn picked_kexts(picked: &Path) -> Result<Vec<Vec<NewFile>>, Failure> {
    let is_kext = |name: &str| name.to_ascii_lowercase().ends_with(".kext");
    let name = picked.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let found = if is_kext(name) {
        vec![(picked.to_owned(), name.to_owned())]
    } else {
        let list = RealHost.list(picked).map_err(|_| failure("The folder can't be read", "Copy it to your own folder first, and try again."))?;
        let mut found: Vec<_> = list.into_iter().filter(|(_, kind)| *kind == Kind::Folder).filter_map(|(name, _)| {
            let name = name.into_string().ok()?;
            is_kext(&name).then(|| (picked.join(&name), name))
        }).collect();
        found.sort();
        found
    };
    if found.is_empty() {
        return Err(failure("There is no driver in this folder", "Drivers for macOS are folders whose name ends with .kext. If you have downloaded a zip file, unpack it first."));
    }
    let mut room = FILE_MOST;
    found.into_iter().map(|(folder, name)| {
        let mut files = Vec::new();
        read_files(&folder, &name, &mut files, &mut room).map(|()| files)
    }).collect()
}

fn add_picked(open: &mut Open, list: List, picked: &Path) -> Result<(), Failure> {
    if list == List::Kexts {
        for files in picked_kexts(picked)? {
            open.editor.add(list, files, None).map_err(refused)?;
        }
        return Ok(());
    }
    let name = picked.file_name().and_then(|name| name.to_str()).unwrap_or_default().to_owned();
    let bytes = RealHost.read(picked, FILE_MOST).map_err(|_| failure("The file can't be read", "Copy it to your own folder first, and try again."))?;
    open.editor.add(list, vec![NewFile { path: name, bytes }], None).map_err(|_| {
        let what = if list == List::Tables { "Hardware tables end with .aml. A file that ends with .dsl has to be compiled first." } else { "Choose a program for the start menu. Its name ends with .efi." };
        failure("This is not the right kind of file", what)
    })
}

/// A driver that Hackbook can download.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Offer {
    #[serde(flatten)]
    pub driver: KnownDriver,
    /// "macOS Sonoma and newer"
    pub versions: String,
    /// It is in the files already.
    pub here: bool,
}

struct Temporary(PathBuf);

impl Temporary {
    fn new(folders: &Folders) -> Result<Temporary, Failure> {
        let folder = folders.temporary.join(format!("editor-{:016x}", RealHost.random()));
        RealHost.create_folder(&folder).map_err(|_| failure("Not enough room", "Hackbook could not write to its own folder. Check that your drive has free space."))?;
        Ok(Temporary(folder))
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        // Only what was unpacked into our own new folder.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Downloads parts if they are not here, and gives them out unpacked.
fn unpacked<T>(folders: &Folders, ids: &[ComponentId], cancel: &Cancel, work: impl FnOnce(&Catalogue, Vec<Unpacked>) -> Result<T, Failure>) -> Result<T, Failure> {
    let failed = |e: FetchFailure| Failure::known(&e.user_error());
    let (catalogue, cache) = open_cache(folders)?;
    let (http, clock) = (http()?, SystemClock::default());
    let fetcher = Fetcher { catalogue, cache: &cache, http: &http, clock: &clock, space: &Space };
    fetcher.fetch(&ids.iter().cloned().collect(), &NoProgress, cancel).map_err(failed)?;
    let temporary = Temporary::new(folders)?;
    let parts = ids.iter().map(|id| fetcher.unpack(id, &temporary.0, &NoProgress, cancel).map_err(failed)).collect::<Result<_, _>>()?;
    work(catalogue, parts)
}

/// The look of the start menu, which is part of the program.
fn pictures() -> Vec<NewFile> {
    hackbook_menu::files().map(|(path, bytes)| NewFile { path, bytes: bytes.to_vec() }).collect()
}

/// Holds the Wi-Fi networks that itlwm connects to.
const ITLWM_INFO: &str = "itlwm.kext/Contents/Info.plist";

/// The files of a driver from its download.
fn driver_files(part: &Unpacked, driver: &KnownDriver) -> Result<Vec<NewFile>, Failure> {
    let inside = format!("{}/", driver.file);
    let wrong = || failure("The driver can't be used", "The download is not what Hackbook expected. Nothing was changed.");
    let files = part.files.entries().iter().filter(|entry| entry.path.as_str() == driver.file || entry.path.as_str().starts_with(&inside));
    files.map(|entry| {
        let mut bytes = RealHost.read(&part.folder.join(entry.path.as_str()), entry.size + 1).map_err(|_| wrong())?;
        // It comes with networks of its author.
        if entry.path.as_str() == ITLWM_INFO {
            bytes = hackbook_kexts::clean_itlwm_plist(&bytes, None).map_err(|_| wrong())?.expose().clone();
        }
        Ok(NewFile { path: entry.path.to_string(), bytes })
    }).collect()
}

fn get_drivers(folders: &Folders, desk: &Desk, number: u64, drivers: &[KnownDriver], cancel: &Cancel) -> Result<(), Failure> {
    let mut ids: Vec<ComponentId> = drivers.iter().filter_map(|driver| driver.component.parse().ok()).collect();
    ids.sort();
    ids.dedup();
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    unpacked(folders, &ids, cancel, |_, parts| {
        let part = |driver: &KnownDriver| ids.iter().position(|id| id.as_str() == driver.component).and_then(|at| parts.get(at));
        let files = drivers.iter().map(|driver| {
            let mut files = driver_files(part(driver).ok_or_else(not_open)?, driver)?;
            if driver.file == PICTURE_MENU {
                files.extend(pictures());
            }
            Ok(files)
        }).collect::<Result<Vec<_>, Failure>>()?;
        desk.with(|open| {
            // The person may have pressed Stop at the very end, or opened other files.
            if cancel.is_cancelled() || open.number != number {
                return Err(Failure::new(FailureKind::Stopped, "Stopped", "Nothing was added."));
            }
            drivers.iter().zip(files).try_for_each(|(driver, mut files)| {
                // The person's own networks are in the file that is replaced.
                if let Some(info) = files.iter_mut().find(|file| file.path == ITLWM_INFO) {
                    let old = open.editor.content(&RealHost, driver.list, ITLWM_INFO);
                    if let Some(kept) = old.and_then(|old| hackbook_kexts::keep_itlwm_networks(&old, &info.bytes)) {
                        info.bytes = kept.expose().clone();
                    }
                }
                open.editor.add_known(driver, files).map_err(refused)
            })
        })
    })
}

fn get(desk: &Desk, choose: impl FnOnce(&Editor) -> Vec<KnownDriver>) -> Result<(), Failure> {
    let (number, drivers) = desk.with(|open| Ok((open.number, choose(&open.editor))))?;
    if drivers.is_empty() {
        return Err(failure("This driver is not in the list", "Open the page again."));
    }
    desk.getting(|cancel| get_drivers(&folders()?, desk, number, &drivers, cancel))
}

/// What OpenCore's own check program says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Check {
    Fine,
    Problems { count: u32, lines: Vec<String> },
    /// Not a mistake: nobody could look.
    Unknown { why: &'static str },
}

const BUSY: &str = "Hackbook is busy with a download, so it could not check the settings now.";

fn check(folders: &Folders, editor: &Editor) -> Check {
    if !hackbook_host::CAN_CHECK {
        return Check::Unknown { why: "OpenCore's check program does not run on this system." };
    }
    if editor.version().is_none() {
        return Check::Unknown { why: "These files have another OpenCore than the one Hackbook brings, so its check program does not fit." };
    }
    let _turn = match TURN.try_lock() {
        Ok(turn) => turn,
        Err(TryLockError::Poisoned(turn)) => turn.into_inner(),
        Err(TryLockError::WouldBlock) => return Check::Unknown { why: BUSY },
    };
    // The same in another window of Hackbook, or an agent downloads something.
    if matches!(Cache::open(&folders.downloads), Err(FetchError::AlreadyRunning)) {
        return Check::Unknown { why: BUSY };
    }
    let Ok(id) = variant(editor.opencore().is_some_and(|now| now.logs)).parse::<ComponentId>() else { return Check::Unknown { why: "The check program is missing." } };
    // The program comes with OpenCore. Without a network nobody should wait for long.
    let cancel = Cancel::new();
    let late = cancel.clone();
    let (done, wait) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        if wait.recv_timeout(CHECK_WAIT) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            late.cancel();
        }
    });
    let opinion = unpacked(folders, std::slice::from_ref(&id), &cancel, |catalogue, parts| {
        let version = catalogue.component(&id).map(|item| item.version.clone()).unwrap_or_default();
        let part = parts.into_iter().next().ok_or_else(not_open)?;
        let part = UnpackedPart { folder: part.folder, part: Part { version, files: part.files } };
        Ok(SettingsChecker::new(&part, &folders.temporary).opinion(editor.config(), &editor.secrets()))
    });
    drop(done);
    match opinion {
        Ok(Some(opinion)) if opinion.problems == 0 => Check::Fine,
        Ok(Some(opinion)) => Check::Problems { count: opinion.problems, lines: opinion.lines },
        _ => Check::Unknown { why: "The check program of OpenCore could not be downloaded or started." },
    }
}

#[derive(Serialize)]
pub struct Review {
    pub changes: Vec<ChangeLine>,
    pub check: Check,
    /// Findings that stop the start.
    pub stops: Vec<String>,
    pub own: bool,
    /// What the person has seen. Only this can be saved.
    pub mark: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Saved {
    pub title: &'static str,
    pub body: String,
    pub frame: Frame,
    /// The other pages use these files.
    pub used: Option<Used>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Used {
    pub release: Release,
    pub edited: bool,
}

/// Makes a new set of our own files with the changes in it.
fn save_own(folders: &Folders, build: &FinishedBuild, editor: &Editor) -> Result<(FinishedBuild, Option<Used>), Failure> {
    let changed = editor.changed_files();
    let path = |path: &String| path.parse().map_err(|_| failure("This name can't be used", format!("“{path}” has characters that a USB stick can't store, or it is too long. Rename the file first.")));
    let edited = EditedFiles {
        opencore: editor.version().map(str::to_owned),
        puts: changed.puts.into_iter().map(|(name, bytes)| Ok((path(&name)?, bytes))).collect::<Result<_, Failure>>()?,
        gone: changed.gone.iter().map(path).collect::<Result<_, _>>()?,
    };
    let job = Job::new("edit", |_| {});
    // The new set counts only after the app has noted it.
    let _writing = Writing::begin();
    let new = builds(folders)?.save_edit(build, &edited, &job).map_err(|BuildStopped { error, .. }| Failure::from(&hackbook_prepare::PrepareError::from(error)))?.build;
    let used = follow(folders, build, &new)?;
    Ok((new, used))
}

/// The other pages use this set from now on.
fn follow(folders: &Folders, old: &FinishedBuild, new: &FinishedBuild) -> Result<Option<Used>, Failure> {
    let follow = || IdentityStore::open(&folders.identities)?.follow_edit(&old.info.id, &new.info.id);
    let is_used = follow().map_err(|e| host(e.user_error()))?;
    let release = Release::PREFERRED.into_iter().find(|release| hackbook_core::pc::mac(*release) == new.info.release);
    Ok(release.filter(|_| is_used).map(|release| Used { release, edited: new.info.edited_from.is_some() }))
}

fn save(folders: &Folders, desk: &Desk, mark: &str) -> Result<(Saved, Option<PathBuf>), Failure> {
    desk.with(|open| {
        if open.mark() != mark {
            return Err(failure("There is another change", "Something was changed after you looked at the list. Look at it again before you save. Nothing was saved."));
        }
        if !open.editor.is_changed() {
            return Err(failure("Nothing to save", "You have not changed anything."));
        }
        let (body, folder, used) = if let Some(build) = &open.own {
            let (new, used) = save_own(folders, build, &open.editor)?;
            let known = open.editor.known.clone();
            *open = open_own(folders, known, &new.info.id)?;
            if used.is_some() {
                ("Hackbook uses these files from now on, and keeps the ones from before. A USB stick that you made earlier still has the old files, so make it again.", Some(new.folder), used)
            } else {
                ("Your changes are in a new set of files, and the one from before is still there. For the USB stick, Hackbook goes on using another set: the one that says “in use” when you open startup files.", None, None)
            }
        } else {
            let reason = open.editor.other_opencore().map(|version| format!("Before OpenCore {version}"));
            Copies::new(&RealHost, &folders.backups).save_as(&open.editor, reason.as_deref()).map_err(|e| failure(e.words().0, e.words().1))?;
            open.editor.saved();
            ("The files are changed where they are. A copy of the ones from before is on this computer, so you can go back.", None, None)
        };
        Ok((Saved { title: "Saved", body: body.into(), frame: open.frame(), used }, folder))
    })
}

/// An earlier version of the files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Version {
    pub id: String,
    /// "2 hours ago"
    pub when: String,
    pub first: bool,
    /// iMac20,1. Only for files from elsewhere.
    pub model: Option<String>,
    /// "Before OpenCore 1.0.8"
    pub reason: Option<String>,
    /// It can be from another stick.
    pub unsure: bool,
}

/// "5 minutes ago", because several can be from the same hour.
fn exact(time: u64) -> String {
    match now().saturating_sub(time) / 60 {
        0 => "a moment ago".to_owned(),
        1 => "1 minute ago".to_owned(),
        minutes @ 2..60 => format!("{minutes} minutes ago"),
        _ => ago(time, now()),
    }
}

fn copies_of(folders: &Folders, spot: &Spot) -> Vec<Version> {
    let list = Copies::new(&RealHost, &folders.backups).list(spot);
    list.into_iter().map(|Earlier { id, made_at, first, model, reason, unsure }| Version { id, when: exact(made_at), first, model, reason, unsure }).collect()
}

fn versions(folders: &Folders, open: &Open) -> Result<Vec<Version>, Failure> {
    let Some(build) = &open.own else { return Ok(copies_of(folders, &open.editor.spot)) };
    let all = own_files(folders)?;
    let root = root_of(&all, build);
    let same = all.iter().filter(|other| other.info.id != build.info.id && root_of(&all, other) == root);
    Ok(same.map(|other| Version { id: other.info.id.clone(), when: exact(other.info.made_at), first: other.info.edited_from.is_none(), model: None, reason: None, unsure: false }).collect())
}

fn restore(folders: &Folders, desk: &Desk, id: &str) -> Result<(Saved, Option<PathBuf>), Failure> {
    desk.with(|open| {
        let known = open.editor.known.clone();
        let (folder, used) = if let Some(build) = &open.own {
            let old = open_own(folders, known, id)?;
            let used = old.own.as_ref().map(|new| follow(folders, build, new)).transpose()?.flatten();
            let folder = old.own.as_ref().filter(|_| used.is_some()).map(|build| build.folder.clone());
            *open = old;
            (folder, used)
        } else {
            let place = open.editor.spot.clone();
            Copies::new(&RealHost, &folders.backups).restore(&place, id).map_err(|e| failure(e.words().0, e.words().1))?;
            let editor = open_at(&place.efi, known)?;
            open.editor = editor;
            open.number = number();
            (None, None)
        };
        let body = "You can come back to the other ones in the same way.".to_owned();
        Ok((Saved { title: "The earlier files are back", body, frame: open.frame(), used }, folder))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn every_driver_that_we_offer_is_explained() {
        let known = known();
        assert_eq!(known.opencore.iter().map(|known| (known.version.as_str(), known.logs)).collect::<Vec<_>>(), [("1.0.8", false), ("1.0.8", true)]);
        assert!(known.drivers.len() > 40, "{}", known.drivers.len());
        for driver in &known.drivers {
            assert!(driver.note.ends_with('.') && driver.version.is_empty() == APPLE_DRIVERS.iter().any(|(file, _)| driver.file == *file) && driver.component.parse::<ComponentId>().is_ok(), "{driver:?}");
            assert_eq!(known.drivers.iter().filter(|other| other.file == driver.file).count(), 1, "{}", driver.file);
        }
        // Both of Apple's can be added, and nothing is said about a processor that nobody has asked.
        assert!(APPLE_DRIVERS.iter().all(|(file, _)| known.drivers.iter().any(|driver| driver.file == *file)) && !known.no_rdrand);
    }

    #[test]
    fn a_driver_or_a_folder_with_drivers_can_be_chosen() {
        let folder = std::env::temp_dir().join(format!("hackbook-pick-{}", std::process::id()));
        for name in ["A.kext/Contents/Info.plist", "A.kext/Contents/MacOS/A", "A.kext/.DS_Store", "A.kext/Contents/._Info.plist", "b.KEXT/Contents/Info.plist", "other/readme.txt"] {
            let file = folder.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, name).unwrap();
        }
        let names = |picked: &Path| picked_kexts(picked).map(|all| all.into_iter().map(|files| files.into_iter().map(|file| file.path).collect::<Vec<_>>()).collect::<Vec<_>>());
        let mut one = names(&folder.join("A.kext")).unwrap();
        one[0].sort();
        assert_eq!(one, [["A.kext/Contents/Info.plist", "A.kext/Contents/MacOS/A"]]);
        assert_eq!(names(&folder).unwrap().len(), 2);
        assert!(names(&folder.join("other")).unwrap_err().body.contains(".kext"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", folder.join("A.kext/link")).unwrap();
            assert!(names(&folder.join("A.kext")).is_err(), "links lead out of the folder");
        }
        fs::remove_dir_all(&folder).unwrap();
    }

    fn set(id: &str, from: Option<&str>) -> FinishedBuild {
        let info = hackbook_build::BuildInfo {
            format: 1,
            id: id.into(),
            app_version: "0.1.0".into(),
            made_at: 1_797_000_000,
            profile: hackbook_types::BuildProfile::Install,
            release: hackbook_types::MacRelease::Sequoia,
            untested: false,
            opencore_version: "1.0.8".into(),
            components: Default::default(),
            catalogue_sequence: None,
            tree_hash: hackbook_types::Sha256Hash([0; 32]),
            tree: hackbook_types::TreeManifest::new(Vec::new()).unwrap(),
            edited_from: from.map(str::to_owned),
        };
        FinishedBuild { folder: PathBuf::from(id), info }
    }

    #[test]
    fn the_set_in_use_is_always_shown() {
        // B was made from A, and then the person went back to A.
        let all = [set("b", Some("a")), set("a", None)];
        let ids = |used: &[&str]| places(&all, &used.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>()).into_iter().map(|own| (own.id, own.sub.ends_with(", in use"))).collect::<Vec<_>>();
        assert_eq!(ids(&["b"]), [("b".to_owned(), true)]);
        assert_eq!(ids(&["a"]), [("a".to_owned(), true), ("b".to_owned(), false)]);
    }

    /// Another window or an agent has the downloads. The settings are not wrong because of that.
    #[test]
    fn a_check_during_a_download_says_so() {
        if !hackbook_host::CAN_CHECK {
            return;
        }
        let root = std::env::temp_dir().join(format!("hackbook-busy-{}", std::process::id()));
        let oc = root.join("stick/EFI/OC");
        fs::create_dir_all(&oc).unwrap();
        fs::write(oc.join("OpenCore.efi"), "MZ").unwrap();
        fs::write(oc.join("config.plist"), "<plist version=\"1.0\"><dict/></plist>").unwrap();
        let hash = Sha256::digest(format!("OpenCore.efi\x002\0{}\n", hackbook_types::Sha256Hash(Sha256::digest("MZ").into())));
        let known = Known { opencore: vec![KnownOpenCore { hash: hackbook_types::Sha256Hash(hash.into()), version: "1.0.8".into(), logs: true }], ..Known::default() };
        let editor = Editor::open(&RealHost, find(&RealHost, &root.join("stick")).unwrap(), known).unwrap();
        let folders = Folders { builds: root.join("a"), downloads: root.join("b"), identities: root.join("c"), backups: root.join("d"), temporary: root.join("e") };
        let _other = Cache::open(&folders.downloads).unwrap();
        assert_eq!(check(&folders, &editor), Check::Unknown { why: BUSY });
        fs::remove_dir_all(&root).unwrap();
    }
}
