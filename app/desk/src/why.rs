//! After an installer drive was made: did macOS start, and if not, why. This is what the window asks for.
//!
//! The log is explained by `hackbook-startlog`, and the files on the drive are changed by the
//! editor, with a copy from before. What is remembered between two starts of the PC is in one small file
//! without serial numbers, paths or names of a person: see [`Memory`]. What the person saw on the screen after the log
//! had ended goes through the table in `hackbook_startlog::seen`, and `screen.rs` has the words for it.

mod agent;
mod screen;
mod words;

use crate::editor::Desk;
use crate::logs::{self, Look, Starts};
use crate::real::open_store;
use crate::{ago, open};
use hackbook_build::{DriveKind, Host, RealHost};
use hackbook_core::make::{Failure, FailureKind};
use hackbook_core::versions::Release;
use hackbook_efi::{At, Control, Edit, Finding, Level, StartLogs, To, SHORT_CRASH};
use hackbook_host::firmware::started_the_old_way;
use hackbook_host::{Folders, IdentityStore};
use hackbook_startlog::seen::{self, Facts, Seen};
use hackbook_startlog::{Diagnosis, Line, Reports, Stage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
pub use agent::{try_next, Proposal};
pub use screen::Answer;
pub use words::{Step, Why};

/// The start was good: the installer of macOS, or macOS itself, was on the screen.
const INSTALLER: &str = "installer";

/// What the screen can have shown last.
pub const SEEN: [&str; 9] = {
    let [one, two, three, four, five, six, seven, eight] = Seen::NAMES;
    [one, two, three, four, five, six, seven, eight, INSTALLER]
};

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
    /// What the screen showed before the change.
    #[serde(default)]
    saw: Option<Sight>,
    /// The value from before, if the change can't tell it itself.
    #[serde(default)]
    was: Option<String>,
    /// The person, or the picture that was chosen after it, has said it.
    #[serde(default)]
    helped: Option<bool>,
}

/// What the screen showed last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Sight {
    seen: Seen,
    /// Without serial numbers, see [`seen::clean`].
    line: String,
}

/// What the person has said about the starts from a drive.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Said {
    /// See [`mark`].
    place: String,
    /// Nothing after a change: then the next start is a new question.
    sight: Option<Sight>,
    /// Names of steps that did not help, see [`Facts::vain`]. The last one is the newest.
    vain: Vec<String>,
    /// Steps by hand after which the screen showed something else. They stay, so they are not offered again.
    #[serde(default)]
    done: Vec<String>,
    /// Names of the logs and crash reports from before the answer. After a newer start it is an old answer.
    #[serde(default)]
    seen: Vec<String>,
}

/// What Hackbook keeps about the last drive.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    installer: Option<Installer>,
    tried: Option<Tried>,
    #[serde(default)]
    said: Option<Said>,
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
    remember_in(folders, |memory| *memory = Memory { installer: Some(installer), ..Memory::default() });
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
    /// Surely inside the PC.
    #[serde(skip)]
    inside: bool,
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

pub fn name_of(folder: &Path) -> String {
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
pub fn is_outside(folder: &Path) -> bool {
    #[cfg(debug_assertions)]
    if let Some(folders) = std::env::var_os("HACKBOOK_DRIVES") {
        return std::env::split_paths(&folders).any(|drive| !drive.as_os_str().is_empty() && folder.starts_with(hackbook_host::real_place(&drive)));
    }
    RealHost.drive_kind(folder) == DriveKind::Removable
}

/// What to do after an update of OpenCore, and how to start from the drive.
pub(crate) fn try_update(folder: &Path, name: &str, stick: bool) -> (Vec<Step>, String) {
    let memory = memory();
    let copies = folder.join(hackbook_build::COPY_FILE).is_file();
    words::try_update(&words::About { name, key: memory.installer.as_ref().and_then(|installer| installer.key.as_deref()) }, stick, copies)
}

/// The same for files in a folder, from which no PC starts.
pub(crate) fn copy_update() -> (Vec<Step>, String) {
    words::copy_update()
}

fn place(folder: &Path) -> Place {
    let kind = if made_up() { DriveKind::Removable } else { RealHost.drive_kind(folder) };
    let detail = match kind {
        DriveKind::Removable => "A drive outside this PC",
        // Windows also says this about some drives on a USB cable.
        DriveKind::Internal if cfg!(unix) => "A drive inside this PC",
        _ => "A drive with startup files",
    };
    Place { id: mark(folder), name: name_of(folder), detail, outside: kind == DriveKind::Removable, inside: kind == DriveKind::Internal && is_top(folder) }
}

/// The top of a drive. Any other folder can be a copy from a stick, so it does not say where macOS starts from.
#[cfg(unix)]
fn is_top(folder: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let drive = |folder: &Path| std::fs::metadata(folder).map(|about| about.dev());
    folder.parent().is_none_or(|above| matches!((drive(folder), drive(above)), (Ok(one), Ok(other)) if one != other))
}

/// Windows also calls some drives on a USB cable a drive inside the PC.
#[cfg(not(unix))]
fn is_top(_: &Path) -> bool {
    false
}

/// Whether it surely is a USB stick, and not another drive with a cable. Only Linux says it.
fn is_stick(folder: &Path) -> bool {
    if made_up() {
        return true;
    }
    let mounts = std::fs::read_to_string(crate::root().join("proc/mounts")).unwrap_or_default();
    let Some(part) = mounts.lines().rev().find_map(|line| {
        let mut parts = line.split(' ');
        let (device, at) = (parts.next()?, parts.next()?.replace("\\040", " "));
        (Path::new(&at) == folder).then(|| device.strip_prefix("/dev/").map(str::to_owned))?
    }) else { return false };
    let Ok(part) = std::fs::canonicalize(crate::root().join("sys/class/block").join(part)) else { return false };
    let says = |folder: &Path| std::fs::read_to_string(folder.join("removable")).is_ok_and(|text| text.trim() == "1");
    let usb = part.components().any(|name| name.as_os_str().to_string_lossy().starts_with("usb"));
    usb && (says(&part) || part.parent().is_some_and(says))
}

/// The change that the first button makes.
pub const REPAIR: &str = "repair";

/// Only takes the last change back, before something that the person does by hand.
pub const BACK: &str = "back";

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
    /// Bytes as hex digits.
    Data(&'static str, String),
    Option { word: &'static str, value: Option<&'static str> },
    /// The entry that hides the table of the BIOS about VT-d: there or not.
    HiddenTable(bool),
}

/// The same entry as in new files. Its note is its name.
const HIDDEN_TABLE: &str = "Hide the table about VT-d";

/// The number that says how the Intel graphics are wired. The older name is only on Sandy Bridge, which has no next one.
const PLATFORM: &str = "DeviceProperties/Add/PciRoot(0x0)/Pci(0x2,0x0)/AAPL,ig-platform-id";

/// The next number after another, as in `igpu.json` of the engine, which has the sources. A test compares them. Only
/// used if the engine has offered it for the files on the drive.
fn next_platform(now: &str, laptop: bool) -> Option<&'static str> {
    Some(match now {
        "00001B59" | "00001E59" | "0000C087" => "00001659",
        "00001659" => "00001B59",
        "07009B3E" => "00009B3E",
        "00009B3E" if laptop => "0900A53E",
        "00009B3E" => "07009B3E",
        "0000528A" => "0200518A",
        _ => return None,
    })
}

/// The number in the files: `07009B3E`.
fn platform(desk: &Desk) -> Option<String> {
    let path = desk.way_to(PLATFORM).ok()?;
    let page = desk.see(|editor| editor.page(path.split_last().map(|(_, above)| above).unwrap_or_default(), false)).ok()?;
    page.groups.iter().flat_map(|group| &group.rows).find(|row| row.key == "AAPL,ig-platform-id").and_then(|row| match &row.control {
        Control::Data { text } => Some(text.split_whitespace().collect::<String>().to_uppercase()),
        _ => None,
    })
}

/// The changes that the engine has offered for these files: it knows the graphics of the PC, and nothing on the drive does.
fn offered(folders: &Folders, build: &str) -> Vec<String> {
    let read = |file: PathBuf| -> Option<Vec<String>> {
        let last: serde_json::Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        let files = last.get("files").filter(|files| files.get("build").and_then(|id| id.as_str()) == Some(build))?;
        let free = files.get("advice")?.get("tries")?.as_array()?.iter().filter(|one| one.get("used").and_then(|used| used.as_bool()) == Some(false));
        Some(free.filter_map(|one| one.get("id")?.as_str().map(str::to_owned)).collect())
    };
    let files = std::fs::read_dir(&folders.identities).into_iter().flatten().flatten().map(|entry| entry.path());
    files.filter(|file| file.extension().is_some_and(|end| end == "last")).find_map(read).unwrap_or_default()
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
    /// The same for `AppleMCEReporterDisabler.kext`.
    has_mce_driver: bool,
    /// Whether OpenCore can save the crash reports of macOS.
    reports: Reports,
    /// Tries that would change something here.
    tries: Vec<&'static str>,
    /// The screen shows text while macOS starts.
    text: bool,
    npci: bool,
    /// The person has chosen the USB ports, so the stick can be in one that is off.
    usb_by_hand: bool,
    /// See [`platform`].
    platform: Option<String>,
    /// The newest version from before, if the settings are damaged.
    earlier: Option<(String, String)>,
}

fn is_on(desk: &Desk, path: &str) -> bool {
    desk.is_on(path).unwrap_or(false)
}

/// More would not be a map of ours.
const MAP_MOST: u64 = 1024 * 1024;

fn usb_by_hand(folder: &Path) -> bool {
    RealHost.read(&folder.join(hackbook_kexts::USB_MAP_INFO), MAP_MOST).is_ok_and(|info| hackbook_kexts::is_usb_map_by_hand(&info))
}

impl Files {
    fn read(desk: &Desk, folder: &Path) -> Files {
        // A PC looks for them only at the top. A copy in another folder of the drive starts nothing.
        if !folder.join("EFI/OC").is_dir() {
            return Files::default();
        }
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
        // The log says whether these two are for the processor of this PC.
        if is_on(desk, "Kernel/Quirks/ProvideCurrentCpuInfo") {
            tries.push("noProcessorInfo");
        }
        // Apple's driver for some network chips needs the table.
        if !is_on(desk, "Kernel/Quirks/ForceAquantiaEthernet") && !hides_table(desk) {
            tries.push("noIsolationTable");
        }
        let right = |setting: &Setting| match setting {
            Setting::Switch(path, on) => desk.is_on(path).is_none_or(|now| now == *on),
            Setting::Text(path, text) => desk.text(path).is_none_or(|now| now == *text),
            Setting::Data(..) => false,
            Setting::Option { word, .. } => desk.has_option(word),
            Setting::HiddenTable(there) => hides_table(desk) == *there,
        };
        let settled = words::BY_SETTING.into_iter().filter(|id| words::settings(id, amd).is_some_and(|all| all.iter().all(right))).collect();
        Files { open: true, settled, can_change: frame.status.read_only.is_none(), logs: Some(frame.status.logs), findings: frame.findings, amd, has_clock_driver: desk.has_kext(words::CLOCK_DRIVER), has_mce_driver: desk.has_kext(words::MCE_DRIVER), reports: logs::reports(desk), tries, text: desk.has_option("-v"), npci: desk.has_option("npci"), usb_by_hand: usb_by_hand(folder), platform: platform(desk), earlier: None }
    }

    fn finding(&self, name: &str) -> Option<&Finding> {
        let below = format!("{name}:");
        self.findings.iter().find(|one| one.id == name || one.id.starts_with(&below))
    }

    /// What the table for the screen may use. `offered`: see [`offered`]. Without `installer` nobody knows the PC.
    fn facts(&self, place: &Place, chosen: Option<&str>, installer: Option<&Installer>, offered: &[String]) -> Facts {
        let mut changes = Vec::new();
        if self.can_change {
            changes.clone_from(&self.tries);
            let fits = |id: &str| offered.iter().any(|one| one == id);
            let laptop = installer.is_some_and(|installer| installer.laptop);
            let more = [
                (CLOCKS, !self.has_clock_driver && !self.amd),
                (SHOW_TEXT, !self.text),
                (SAVE_REPORT, self.reports == Reports::Lost),
                ("noStartText", self.text && fits("noStartText")),
                (NEXT_PLATFORM, fits(NEXT_PLATFORM) && self.platform.as_deref().is_some_and(|now| next_platform(now, laptop).is_some())),
            ];
            changes.extend(more.into_iter().filter(|(_, there)| *there).map(|(id, _)| id));
        }
        // The second part of an installation, and macOS itself, start from the drive that was chosen for macOS.
        let inside = place.inside || chosen.is_some_and(|name| ["macOS Installer", "Macintosh HD"].iter().any(|own| name.starts_with(own)));
        Facts { changes, laptop: installer.map(|installer| installer.laptop), inside, npci: self.npci, usb_by_hand: self.usb_by_hand, reports: self.reports == Reports::Saved, vain: Vec::new() }
    }

    /// Nothing in them stops a start.
    fn in_order(&self) -> bool {
        self.open && !self.findings.iter().any(|one| one.level != Level::Advice)
    }
}

const CLOCKS: &str = "clockDriver";
/// Only shows more, so nobody asks if it has helped.
const SHOW_TEXT: &str = "showStartText";
/// The same: it only lets OpenCore save the reason of the next crash.
const SAVE_REPORT: &str = "saveReport";
/// The person starts once more, so that OpenCore saves the report.
const CRASH_REPORT: &str = "crashReport";
const NEXT_PLATFORM: &str = "nextPlatformId";
/// The options for text on the screen, as in new files. The last two keep the reason of a crash there.
const START_TEXT: [(&str, &str, &str); 3] = [("-v", "-v", "-v"), ("debug=0x100", "debug", "debug="), ("keepsyms=1", "keepsyms", "keepsyms=")];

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
        "noProcessorInfo" => vec![Setting::Switch("Kernel/Quirks/ProvideCurrentCpuInfo", back)],
        "noIsolationTable" => vec![Setting::HiddenTable(!back)],
        "pciAddresses" => {
            let word = if on("Kernel/Emulate/DummyPowerManagement") { "npci=0x3000" } else { "npci=0x2000" };
            vec![Setting::Option { word, value: if back { None } else { Some("") } }]
        }
        SAVE_REPORT => vec![Setting::Switch(logs::APPLE_PANIC, !back), Setting::Switch(SHORT_CRASH, back)],
        SHOW_TEXT | "noStartText" => {
            let on = (id == SHOW_TEXT) != back;
            let wanted = START_TEXT.into_iter().filter(|(_, name, _)| desk.has_option(name) != on);
            wanted.map(|(word, _, any)| if on { Setting::Option { word, value: Some("") } } else { Setting::Option { word: any, value: None } }).collect()
        }
        _ => Vec::new(),
    }
}

/// Whether something is at this place in the settings.
fn is_there(desk: &Desk, path: &[At]) -> bool {
    desk.see(|editor| editor.page(path, false)).is_ok_and(|page| page.exists)
}

fn hides_table(desk: &Desk) -> bool {
    desk.way_to(&format!("ACPI/Delete/{HIDDEN_TABLE}")).is_ok_and(|path| is_there(desk, &path))
}

fn hide_table(desk: &Desk, hide: bool) -> Result<(), Failure> {
    if hides_table(desk) == hide {
        return Ok(());
    }
    if !hide {
        return desk.edit(&Edit::Remove { path: desk.way_to(&format!("ACPI/Delete/{HIDDEN_TABLE}"))? });
    }
    let list = desk.way_to("ACPI/Delete")?;
    let entry = |at: usize| [list.clone(), vec![At::Index(at)]].concat();
    let new = (0..).find(|at| !is_there(desk, &entry(*at))).unwrap_or_default();
    desk.edit(&Edit::AddEntry { path: list.clone() })?;
    let parts = [("Comment", To::Text(HIDDEN_TABLE.into())), ("TableSignature", To::Text("44 4D 41 52".into())), ("All", To::On(true)), ("Enabled", To::On(true))];
    parts.into_iter().try_for_each(|(key, to)| desk.edit(&Edit::Set { path: [entry(new), vec![At::Key(key.into())]].concat(), to }))
}

fn set(desk: &Desk, settings: &[Setting]) -> Result<(), Failure> {
    let path = |text: &str| -> Vec<At> { text.split('/').map(|part| At::Key(part.to_owned())).collect() };
    settings.iter().try_for_each(|setting| desk.edit(&match setting {
        Setting::HiddenTable(hide) => return hide_table(desk, *hide),
        Setting::Data(place, bytes) => Edit::Set { path: desk.way_to(place)?, to: To::Text(bytes.clone()) },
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
    /// The last try, if it did not help or nobody knows it yet. Then the next one takes its place.
    last: Option<String>,
    /// Nobody but the person can say if it helped.
    ask: bool,
    /// The answer to that.
    helped: Option<bool>,
    /// What the screen showed before the last try, and the value that it has changed.
    before: Option<Sight>,
    was: Option<String>,
    all: Vec<String>,
    log: Vec<Line>,
    crash: Vec<Line>,
    screen: Screen,
    /// What waits for the person's yes.
    plan: Option<Planned>,
    /// The version from before the last change, and what was remembered then.
    undo: Option<(String, Option<Tried>, Option<Said>)>,
}

/// For the question about the screen.
#[derive(Default)]
struct Screen {
    /// The log leaves it open, so the question makes sense.
    open: bool,
    diagnosis: Option<Diagnosis>,
    files: Files,
    facts: Facts,
    key: Option<String>,
    stick: bool,
    sight: Option<Sight>,
    vain: Vec<String>,
    done: Vec<String>,
    /// The system that is running needs CSM.
    old_way: bool,
    /// The change that the page offers now.
    offer: Option<&'static str>,
}

impl Here {
    /// A drive of which nothing is known yet.
    fn at(folder: &Path, place: Place) -> Here {
        Here {
            folder: folder.to_owned(), place, stage: None, seen: Vec::new(), repair: None, tries: Vec::new(), last: None, ask: false, helped: None,
            before: None, was: None, all: Vec::new(), log: Vec::new(), crash: Vec::new(), screen: Screen::default(), plan: None, undo: None,
        }
    }

    /// The last try, if the next one takes its place. `helped`: what the person says, if nobody has said it before.
    fn in_vain(&self, helped: bool) -> Option<&str> {
        self.last.as_deref().filter(|_| !(self.ask && self.helped.unwrap_or(helped)))
    }

    /// A driver does no harm and stays.
    fn goes_back(&self, helped: bool) -> Option<&str> {
        self.in_vain(helped).filter(|id| *id != CLOCKS)
    }

    /// Everything that did not help, the newest last.
    fn vain(&self) -> Vec<String> {
        let mut vain = self.screen.vain.clone();
        if let Some(last) = self.in_vain(true).filter(|last| !vain.iter().any(|old| old == last)) {
            vain.insert(0, last.to_owned());
        }
        vain
    }

    /// What the table says about the answer. A change that is in the files already is no next one either.
    fn found(&self) -> Option<seen::Answer> {
        let Sight { seen, line } = self.screen.sight.as_ref()?;
        let facts = Facts { vain: self.vain().into_iter().chain(self.all.iter().chain(&self.screen.done).cloned()).collect(), ..self.screen.facts.clone() };
        Some(seen::answer(*seen, line, &[], self.screen.diagnosis.as_ref()?, &facts))
    }

    /// What to try after the answer about the screen. Nothing if there is none.
    fn answer(&mut self) -> Option<Answer> {
        let (found, vain) = (self.found()?, self.vain());
        let about = words::About { name: &self.place.name, key: self.screen.key.as_deref() };
        if let Some(cause) = &found.reason {
            let (why, work) = words::typed(cause, &self.screen.files, &self.all, &about, self.stage, !self.log.is_empty());
            self.repair = work;
            self.tries.extend(why.tries.iter().map(|one| one.id));
            return Some(screen::reason(&found, why, &vain));
        }
        let drive = screen::Drive { stick: self.screen.stick, laptop: self.screen.facts.laptop, inside: self.screen.facts.inside, untouched: self.all.is_empty(), usb_by_hand: self.screen.facts.usb_by_hand, old_way: self.screen.old_way };
        let answer = screen::answer(&found, &about, &drive, &vain, self.goes_back(true).is_some(), !self.log.is_empty());
        self.screen.offer = answer.card.as_ref().filter(|card| card.act == Some(screen::Act::Change)).map(|card| card.id);
        Some(answer)
    }

    /// The step on the page, if it is for the person.
    fn by_hand(&mut self) -> Option<&'static str> {
        self.answer()?.card.filter(|card| card.act != Some(screen::Act::Change)).map(|card| card.id)
    }

    fn said(&self) -> Said {
        Said { place: self.place.id.clone(), sight: self.screen.sight.clone(), vain: self.screen.vain.clone(), done: self.screen.done.clone(), seen: self.seen.clone() }
    }
}

struct Planned {
    change: String,
    /// The person has said that the last change helped.
    helped: bool,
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
    /// What to know besides the steps.
    pub note: Step,
    /// How to start from the drive, for the button.
    pub restart: String,
    pub undo: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LogText {
    pub title: String,
    pub lines: Vec<Line>,
    /// What counts is at the top, and not at the end.
    pub from_top: bool,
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
        let said = memory.said.filter(|said| said.place == place.id).unwrap_or_default();
        let names = logs::all(folder);
        let fresh = logs::without_repeats(folder, &names);
        let new = tried.as_ref().and_then(|tried| logs::newest_since(&fresh, &tried.seen, |name| logs::another_system(folder, name)));
        // The person has seen a crash, and has started once more only to get its report. There is none, so the crash is
        // still what this is about.
        let crashed = said.sight.as_ref().is_some_and(|sight| seen::crashed(sight.seen, &sight.line));
        let waited = logs::only_waited(folder, &fresh, &said.seen).filter(|_| crashed);
        let starts = logs::read(folder, Look { file: waited.or(new), search: "", lines: LINES });
        let files = Files::read(&self.desk, &starts.folder);
        let key = memory.installer.as_ref().and_then(|installer| installer.key.clone());
        let (mut why, repair) = words::explain(&starts, &files, tried.as_ref(), &words::About { name: &place.name, key: key.as_deref() });
        // The files of the last installer are only those on this drive if it is the same one.
        let installer = memory.installer.as_ref().filter(|installer| made_up() || installer.drive == place.name);
        let offered = installer.and_then(|installer| Some(offered(&open_store()?.0, &installer.build))).unwrap_or_default();
        let facts = files.facts(&place, starts.chosen.as_deref(), installer, &offered);
        // A start of Windows can't be compared with a later one of macOS.
        let stage = starts.diagnosis.stage.filter(|_| !starts.another_system);
        let Starts { lines, crash_lines, diagnosis, .. } = starts;
        // The PC has started from the drive since the answer, so the screen can have shown something else.
        let (waited, mut vain) = (waited.is_some(), said.vain);
        if waited && !vain.iter().any(|id| id == CRASH_REPORT) {
            vain.push(CRASH_REPORT.to_owned());
        }
        let sight = said.sight.filter(|_| waited || names.iter().all(|name| said.seen.contains(&name.file)));
        let screen = Screen { open: why.question, diagnosis: Some(diagnosis), files, facts, key, stick: is_stick(folder), sight, vain, done: said.done, old_way: started_the_old_way(&crate::root()), offer: None };
        let mut here = Here {
            stage,
            seen: names.into_iter().map(|name| name.file).collect(),
            repair: repair.clone(),
            tries: why.tries.iter().map(|one| one.id).collect(),
            last: tried.as_ref().filter(|_| why.in_vain || why.ask).map(|tried| tried.change.clone()),
            ask: why.ask,
            before: tried.as_ref().and_then(|tried| tried.saw.clone()),
            was: tried.as_ref().and_then(|tried| tried.was.clone()),
            all: tried.map(|tried| tried.all).unwrap_or_default(),
            log: lines,
            crash: crash_lines,
            screen,
            ..Here::at(folder, place)
        };
        why.stick = here.screen.stick;
        // The person has answered before and comes back, so the page goes on there.
        if why.question {
            let tries = here.tries.clone();
            match here.answer().filter(|answer| answer.why.is_none()) {
                Some(answer) => why.answer = Some(Box::new(answer)),
                None => (here.repair, here.tries) = (repair, tries),
            }
        }
        *open(&self.here) = Some(here);
        Ok(why)
    }

    /// What the person has seen on the screen, and the last line if it can be read. `helped`: whether macOS came further
    /// with the last change. Without it, [`Answer::ask`] can come back, and then nothing is kept yet.
    pub fn saw(&self, seen: &str, line: &str, helped: Option<bool>) -> Result<Answer, Failure> {
        let seen = Seen::of(seen).ok_or_else(nothing_to_do)?;
        let line = seen::clean(line, &self.desk.secrets());
        let (answer, said, helped) = self.here(|here| {
            if !here.screen.open {
                return Err(nothing_to_do());
            }
            if here.ask {
                let known = here.before.as_ref().and_then(|before| seen::further((before.seen, &before.line), (seen, &line)));
                here.helped = helped.or(known);
                if here.helped.is_none() {
                    return Ok((screen::ask(seen, &line), None, None));
                }
            }
            here.screen.sight = Some(Sight { seen, line });
            let answer = here.answer().ok_or_else(nothing_to_do)?;
            Ok((answer, Some(here.said()), here.helped))
        })?;
        if let Some(said) = said {
            remember(|memory| {
                if let Some(tried) = memory.tried.as_mut().filter(|tried| tried.place == said.place && helped.is_some()) {
                    tried.helped = helped;
                }
                memory.said = Some(said);
            });
        }
        Ok(answer)
    }

    /// The same answer again, after the last change was taken back.
    pub fn answer(&self) -> Result<Answer, Failure> {
        self.here(|here| here.answer().ok_or_else(nothing_to_do))
    }

    /// After the step `id`, which the person has done by hand, the screen shows something else. So it has helped, unless
    /// this is the same place or an earlier one. It is remembered together with the answer, by [`Visit::saw`].
    pub fn helped(&self, id: &str, seen: &str, line: &str) -> Result<(), Failure> {
        let seen = Seen::of(seen).ok_or_else(nothing_to_do)?;
        let line = seen::clean(line, &self.desk.secrets());
        self.here(|here| {
            let by_hand = here.by_hand().filter(|now| *now == id);
            let further = here.screen.sight.as_ref().and_then(|before| seen::further((before.seen, &before.line), (seen, &line)));
            if let Some(now) = by_hand.filter(|_| further != Some(false)) {
                here.screen.done.push(now.to_owned());
            }
            Ok(())
        })
    }

    /// What the person did by hand did not help. `shown`: the step that the page has shown. If another one is next already,
    /// it was a second press, and nothing changes. `missing`: the BIOS does not have the setting.
    pub fn did_not_help(&self, shown: &str, missing: bool) -> Result<Answer, Failure> {
        let (answer, said) = self.here(|here| {
            let now = here.by_hand().ok_or_else(nothing_to_do)?;
            if now != shown {
                return Ok((here.answer().ok_or_else(nothing_to_do)?, here.said()));
            }
            here.screen.vain.push(if missing { format!("{now}{}", seen::MISSING) } else { now.to_owned() });
            Ok((here.answer().ok_or_else(nothing_to_do)?, here.said()))
        })?;
        remember(|memory| memory.said = Some(said));
        Ok(answer)
    }

    /// The installer or macOS was on the screen. So the start was good, and the last change stays.
    pub fn appeared(&self) -> Result<(), Failure> {
        let said = self.here(|here| {
            here.helped = Some(true);
            here.screen.sight = None;
            Ok(here.said())
        })?;
        remember(|memory| {
            if let Some(tried) = memory.tried.as_mut().filter(|tried| tried.place == said.place) {
                tried.helped = Some(true);
            }
            memory.said = Some(said);
        });
        Ok(())
    }

    /// The person says that the PC never started from the drive the last time.
    pub fn passed_by(&self) -> Result<Why, Failure> {
        self.here(|here| Ok(words::passed_by(&here.screen.files, &words::About { name: &here.place.name, key: here.screen.key.as_deref() })))
    }

    /// How to start from the drive once more, to see what the screen shows.
    pub fn how_to_restart(&self) -> Result<String, Failure> {
        self.here(|here| Ok(words::restart(&words::About { name: &here.place.name, key: here.screen.key.as_deref() })))
    }

    /// Opens this drive for a change that has nothing to do with the last start.
    pub fn look(&self, id: &str) -> Result<(), Failure> {
        let chosen = open(&self.chosen).clone().filter(|folder| logs::place_of(folder).is_some());
        let folder = logs::places().into_iter().chain(chosen).find(|folder| mark(folder) == id).ok_or_else(gone)?;
        self.look_in(&folder);
        Ok(())
    }

    fn look_in(&self, folder: &Path) {
        *open(&self.here) = Some(Here { seen: names_on(folder), ..Here::at(folder, place(folder)) });
    }

    fn here<T>(&self, work: impl FnOnce(&mut Here) -> Result<T, Failure>) -> Result<T, Failure> {
        work(open(&self.here).as_mut().ok_or_else(gone)?)
    }

    /// The last lines of the log, or the crash report if there is one.
    pub fn log(&self) -> Result<LogText, Failure> {
        self.here(|here| Ok(if here.crash.is_empty() {
            LogText { title: "What OpenCore wrote".into(), lines: here.log.clone(), from_top: false }
        } else {
            LogText { title: "What macOS wrote when it crashed".into(), lines: here.crash.clone(), from_top: true }
        }))
    }

    /// What a change would do. It can need a download. Nothing is on the drive before [`Visit::apply`].
    /// `helped`: the person says that macOS came further with the last try. Only asked for if [`Why::ask`].
    pub fn plan(&self, change: &str, helped: bool) -> Result<Plan, Failure> {
        let (folder, body, work, in_vain, was) = self.here(|here| {
            here.plan = None;
            let work = if change == REPAIR { here.repair.clone() } else { None };
            if work.is_none() && !here.tries.contains(&change) && here.screen.offer != Some(change) && sound(change).is_none() {
                return Err(nothing_to_do());
            }
            still_there(here)?;
            let in_vain = here.goes_back(helped).filter(|_| change != REPAIR && sound(change).is_none()).map(str::to_owned);
            Ok((here.folder.clone(), here.place.promise(), work, in_vain, here.was.clone()))
        })?;
        let title = if change == REPAIR { "Repair the installer drive?" } else if change == BACK { "Take the last change back?" } else if sound(change).is_some() { "Try other sound settings?" } else { "Try this change?" };
        if let Some(Work::Earlier { id, when }) = work {
            self.here(|here| {
                here.plan = Some(Planned { change: change.to_owned(), helped, mark: String::new(), earlier: Some(id) });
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
                match (in_vain.as_deref(), was) {
                    (Some(NEXT_PLATFORM), Some(was)) => set(&self.desk, &[Setting::Data(PLATFORM, was)])?,
                    (Some(last), _) => set(&self.desk, &settings_of(&self.desk, last, true))?,
                    _ => {}
                }
                match change {
                    BACK => {}
                    CLOCKS => self.desk.get_drivers(&[words::CLOCK_DRIVER.to_owned()])?,
                    NEXT_PLATFORM => {
                        let laptop = self.here(|here| Ok(here.screen.facts.laptop == Some(true)))?;
                        let next = platform(&self.desk).and_then(|now| next_platform(&now, laptop)).ok_or_else(nothing_to_do)?;
                        set(&self.desk, &[Setting::Data(PLATFORM, next.to_owned())])?;
                    }
                    _ => set(&self.desk, &settings_of(&self.desk, change, false))?,
                }
            }
        }
        let (changes, mark) = self.desk.changes()?;
        if changes.is_empty() {
            return Err(nothing_to_do());
        }
        self.here(|here| {
            here.plan = Some(Planned { change: change.to_owned(), helped, mark, earlier: None });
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
        let (Planned { change, helped: planned_helped, mark: seen, earlier }, folder) = self.here(|here| {
            still_there(here)?;
            Ok((here.plan.take().ok_or_else(nothing_to_do)?, here.folder.clone()))
        })?;
        let memory = memory();
        // The files on the drive, as they are before the change.
        let was = self.here(|here| Ok(here.screen.files.platform.clone().filter(|_| change == NEXT_PLATFORM)))?;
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
            let (id, back) = (mark(&folder), change == BACK);
            let mut said = here.said();
            // What the change takes the place of did not help.
            if let Some(last) = here.in_vain(here.helped.unwrap_or(planned_helped)).filter(|last| !said.vain.iter().any(|old| old == last)) {
                said.vain.push(last.to_owned());
            }
            let saw = if back { None } else { said.sight.take() };
            if change != REPAIR && !back {
                here.all.push(change.clone());
            }
            let tried = Tried { place: id.clone(), seen: here.seen.clone(), stage: here.stage, change: change.clone(), all: here.all.clone(), saw, was, helped: None };
            if back {
                (here.last, here.ask) = (None, false);
                here.screen.vain.clone_from(&said.vain);
                here.screen.files.platform = here.was.take().or(here.screen.files.platform.take());
                // Whether the text is on now would have to be read again.
                here.screen.facts.changes.retain(|id| ![SHOW_TEXT, "noStartText"].contains(id));
            }
            let old_said = memory.said.filter(|said| said.place == id);
            remember(|memory| (memory.tried, memory.said) = (Some(tried), Some(said)));
            here.undo = undo.map(|undo| (undo, old, old_said));
            let about = words::About { name: &here.place.name, key: memory.installer.as_ref().and_then(|installer| installer.key.as_deref()) };
            Ok(words::done(&about, &change, here.repair.as_ref(), here.undo.is_some()))
        })
    }

    /// Puts the files from before the last change back.
    pub fn undo(&self) -> Result<(), Failure> {
        let _writes = Writes::begin(&self.writes);
        let (id, old, said, folder) = self.here(|here| {
            let (id, old, said) = here.undo.clone().ok_or_else(nothing_to_do)?;
            still_there(here)?;
            Ok((id, old, said, here.folder.clone()))
        })?;
        self.desk.open_folder(&folder)?.frame.ok_or_else(gone)?;
        self.desk.restore(&id)?;
        remember(|memory| (memory.tried, memory.said) = (old, said));
        self.here(|here| {
            here.undo = None;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests;
