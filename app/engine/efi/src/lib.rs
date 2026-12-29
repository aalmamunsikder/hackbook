//! Opens startup files that are finished already, also those of other people, and changes them.
//!
//! [`Editor`] holds the config and the names of the files in memory. Nothing is written before
//! [`save`]. What this crate does not know stays as it is, byte for byte.
//!
//! Serial numbers are never in an error, a debug text or the list of changes.

mod changes;
mod edit;
mod findings;
mod kext;
mod opencore;
mod place;
pub mod save;
mod sleep;
mod usb;
mod view;
mod words;
mod writing;

/// What a driver does, by the name of its file.
pub use words::{driver as driver_words, paths as setting_paths};

pub use changes::ChangeLine;
pub use edit::{Edit, EditError, List, NewFile, To};
pub use findings::{Finding, Level};
pub use kext::Kext;
pub use opencore::{Newer, START_FILE};
pub use place::{broken, find, OpenError, Spot};
pub use sleep::Asleep;
pub use view::{versions, Add, Bit, Control, Crumb, Group, Page, Place, Row, Section};
pub use writing::Writing;

use hackbook_build::{Host, LABELS_FROM_FILES, MENU_PICTURES};
use hackbook_config::{LOG_TO_FILE, LOG_TO_SCREEN};
use hackbook_plist::{Document, Entry, Kind, Step, Value};
use hackbook_types::Sha256Hash;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

pub(crate) const APPLE_NVRAM: &str = "7C436110-AB2A-4BBB-A880-FE41995C9F82";
const UNDO_MOST: usize = 200;

/// One step on the way to a value, as the window sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum At {
    Index(usize),
    Key(String),
}

pub(crate) fn steps(path: &[At]) -> Vec<Step> {
    path.iter().map(|at| match at {
        At::Index(index) => Step::Index(*index),
        At::Key(key) => Step::Key(key.clone()),
    }).collect()
}

pub(crate) fn ats(path: &[Step]) -> Vec<At> {
    path.iter().map(|step| match step {
        Step::Index(index) => At::Index(*index),
        Step::Key(key) => At::Key(key.clone()),
    }).collect()
}

/// The driver that shows the start menu with pictures. They are in the folder `Resources`.
pub const PICTURE_MENU: &str = "OpenCanopy.efi";
/// Keeps the list of drivers out of the text of a crash. OpenCore saves a crash report only if it finds that list.
pub const SHORT_CRASH: &str = "Kernel/Quirks/PanicNoKextDump";
pub(crate) const RESOURCES: &str = "Resources";
pub const OPENCORE_FILE: &str = "OpenCore.efi";

/// `Kernel/Add/*/Enabled`
pub(crate) fn pattern(path: &[Step]) -> String {
    path.iter().map(|step| match step {
        Step::Index(_) => "*",
        Step::Key(key) => key.as_str(),
    }).collect::<Vec<_>>().join("/")
}

/// The steps to a place without numbers, such as `Kernel/Add`.
pub(crate) fn way(place: &str) -> Vec<Step> {
    place.split('/').map(Step::from).collect()
}

pub(crate) fn below(path: &[Step], step: impl Into<Step>) -> Vec<Step> {
    let mut path = path.to_vec();
    path.push(step.into());
    path
}

/// What the list of downloads knows.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub opencore: Vec<KnownOpenCore>,
    pub drivers: Vec<KnownDriver>,
    /// The files are for a processor that does not say that it has the command RDRAND. [`APPLE_HFS`] needs it.
    pub no_rdrand: bool,
}

/// Apple's own driver for its older format.
pub const APPLE_HFS: &str = "HfsPlus.efi";
/// The same without the command RDRAND, so that it runs on every processor.
pub const APPLE_HFS_OLD: &str = "HfsPlusLegacy.efi";

/// A file `OpenCore.efi` that Hackbook knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownOpenCore {
    /// The tree hash of this file alone.
    pub hash: Sha256Hash,
    pub version: String,
    /// It can write every step of a start to a log. The other one knows only mistakes.
    pub logs: bool,
}

/// What OpenCore writes down about a start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StartLogs {
    Off,
    /// A file with mistakes only.
    Mistakes,
    /// A file with every step.
    Full,
    /// A file, but these are not files of a known OpenCore.
    Unknown,
}

/// A driver that Hackbook can download.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownDriver {
    pub list: List,
    /// `Lilu.kext`
    pub file: String,
    pub name: String,
    /// Empty for a file of `Drivers` that belongs to no version of OpenCore.
    pub version: String,
    pub note: String,
    #[serde(skip)]
    pub component: String,
    /// The first and last system core. Empty means all.
    pub min: String,
    pub max: String,
}

/// Why these files can only be looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadOnly {
    /// A change would break the seal, and then nothing starts.
    Sealed,
    /// A setting is there twice.
    Twice,
    /// A link, or a name that is no text.
    Strange,
}

impl Known {
    fn opencore_of(&self, bytes: &[u8]) -> Option<&KnownOpenCore> {
        let hash = place::file_hash(OPENCORE_FILE, bytes);
        self.opencore.iter().find(|known| known.hash == hash)
    }
}

impl ReadOnly {
    pub fn words(self) -> &'static str {
        match self {
            ReadOnly::Sealed => "These files have a seal (Vault). Any change would stop OpenCore, so you can only look at them.",
            ReadOnly::Twice => "A setting is in the file more than once, and nobody can say which one counts. So you can only look at it. Repair the file in a text editor first.",
            ReadOnly::Strange => "There are links or unreadable file names in this folder. Hackbook can't make a safe copy of them, so you can only look at the files.",
        }
    }
}

/// The config, and all files below the folder `EFI`. `None` is a file that is on the drive already.
#[derive(Clone)]
pub(crate) struct State {
    pub doc: Document,
    pub files: BTreeMap<String, Option<Arc<[u8]>>>,
    pub kexts: Vec<Kext>,
    /// The file `OpenCore.efi`, if Hackbook knows it.
    pub main: Option<KnownOpenCore>,
}

pub struct Editor {
    pub spot: Spot,
    pub known: Known,
    /// What another OpenCore said about itself when the files were opened.
    pub(crate) old: Option<opencore::Old>,
    /// The table that keeps a PC asleep, as it is on the drive.
    pub(crate) prw: Option<Arc<[u8]>>,
    pub(crate) first: State,
    pub(crate) now: State,
    undo: Vec<State>,
    redo: Vec<State>,
    /// Another number after every change, so that nobody saves something else than what was shown.
    mark: u64,
    pub(crate) read_only: Option<ReadOnly>,
}

impl std::fmt::Debug for Editor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Editor([hidden])")
    }
}

/// What the frame around the pages shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub can_undo: bool,
    pub can_redo: bool,
    pub changes: usize,
    pub read_only: Option<&'static str>,
    pub version: Option<String>,
    /// A newer OpenCore for these files.
    pub newer: Option<Newer>,
    pub logs: StartLogs,
    /// iMac20,1
    pub model: Option<String>,
    pub drivers: usize,
}

impl Editor {
    pub fn open(host: &dyn Host, spot: Spot, known: Known) -> Result<Editor, OpenError> {
        let bytes = host.read(&spot.efi.join(&spot.config), (hackbook_plist::MOST_BYTES as u64) + 1).map_err(|e| OpenError::Disk(e.kind()))?;
        let doc = Document::read(bytes).map_err(OpenError::Damaged)?;
        if doc.root().kind() != Kind::Dict {
            return Err(OpenError::NoConfig);
        }
        let read_only = if spot.sealed() {
            Some(ReadOnly::Sealed)
        } else if spot.strange {
            Some(ReadOnly::Strange)
        } else {
            (!doc.twice().is_empty()).then_some(ReadOnly::Twice)
        };
        let main = spot.files.iter().find(|file| file.eq_ignore_ascii_case(&format!("{}/{OPENCORE_FILE}", spot.oc)));
        let read = |file: &String| host.read(&spot.efi.join(file), 64 << 20).ok();
        let bytes = main.filter(|_| !known.opencore.is_empty()).and_then(read);
        let main = bytes.as_ref().and_then(|bytes| known.opencore_of(bytes).cloned());
        let old = bytes.filter(|_| main.is_none()).and_then(|bytes| {
            let start = spot.files.iter().find(|file| file.eq_ignore_ascii_case(&format!("BOOT/{START_FILE}"))).and_then(read);
            opencore::Old::read(&bytes, start.as_deref())
        });
        let kexts = kext::all(&spot, |file| host.read(&spot.efi.join(file), 4 << 20).ok());
        let files = spot.files.iter().map(|file| (file.clone(), None)).collect();
        let first = State { doc, files, kexts, main };
        let prw = sleep::on_drive(host, &spot);
        Ok(Editor { spot, known, old, prw, now: first.clone(), first, undo: Vec::new(), redo: Vec::new(), mark: 0, read_only })
    }

    /// The file `OpenCore.efi` as it is now, if Hackbook knows it.
    pub fn opencore(&self) -> Option<&KnownOpenCore> {
        self.now.main.as_ref()
    }

    /// `None` if it is another OpenCore than the one that Hackbook knows.
    pub fn version(&self) -> Option<&str> {
        self.opencore().map(|known| known.version.as_str())
    }

    /// OpenCore needs 1 to write anything, and 64 to write it to a file.
    pub fn start_logs(&self) -> StartLogs {
        let target = match self.at("Misc/Debug/Target").map(|entry| entry.value()) {
            Some(Value::Integer(target)) => target,
            _ => 0,
        };
        self.logs_with(target)
    }

    /// The same for a stick after it got these files with [`save::Goal::Stick`]. The log goes on there, but OpenCore stays the
    /// one of these files, and the one without logs writes only mistakes.
    pub fn start_logs_on_stick(&self) -> StartLogs {
        match self.at("Misc/Debug/Target").map(|entry| entry.value()) {
            Some(Value::Integer(target)) if target == LOG_TO_SCREEN.into() && self.can_change() => self.logs_with(LOG_TO_FILE.into()),
            _ => self.start_logs(),
        }
    }

    fn logs_with(&self, target: i128) -> StartLogs {
        match self.opencore() {
            _ if target & 0x41 != 0x41 => StartLogs::Off,
            None => StartLogs::Unknown,
            Some(known) if known.logs => StartLogs::Full,
            Some(_) => StartLogs::Mistakes,
        }
    }

    /// What is in a file below the folder of a list, as it will be saved.
    pub fn content(&self, host: &dyn Host, list: List, file: &str) -> Option<Vec<u8>> {
        let path = self.file(&self.spot.inside(list.folder(), file))?;
        match self.now.files.get(path)? {
            Some(bytes) => Some(bytes.to_vec()),
            None => host.read(&self.spot.efi.join(path), save::FILE_MOST).ok(),
        }
    }

    /// Whether every picture and font is there that the chosen look of the start menu needs.
    pub(crate) fn has_pictures(&self) -> bool {
        let there = |file: &str| self.file(&self.spot.inside(RESOURCES, file)).is_some();
        let icons = |look: &str| self.has_look(look);
        let look = self.text("Misc/Boot/PickerVariant").unwrap_or_default();
        let icons = match look.as_str() {
            "" | "Auto" => icons("Acidanthera/GoldenGate") || icons("Acidanthera/Chardonnay"),
            "Default" => icons("Acidanthera/GoldenGate"),
            look => icons(look),
        };
        let from_files = matches!(self.at("Misc/Boot/PickerAttributes").map(|entry| entry.value()), Some(Value::Integer(look)) if look & LABELS_FROM_FILES != 0);
        icons && ["1x.bin", "1x.png", "2x.bin", "2x.png"].iter().all(|name| there(&format!("Font/Font_{name}"))) && (!from_files || there("Label/Apple.lbl"))
    }

    fn has_look(&self, look: &str) -> bool {
        MENU_PICTURES.iter().all(|name| self.file(&self.spot.inside(RESOURCES, &format!("Image/{}/{name}.icns", look.replace('\\', "/")))).is_some())
    }

    /// The looks of the start menu that are complete in these files, as `PickerVariant` wants them.
    pub fn looks(&self) -> Vec<String> {
        let folder = self.spot.inside(RESOURCES, "Image");
        let all = self.now.files.keys().filter(|file| starts_in(file, &folder)).filter_map(|file| {
            let (look, name) = file[folder.len() + 1..].rsplit_once('/')?;
            (name.eq_ignore_ascii_case("Cursor.icns") && self.has_look(look)).then(|| look.replace('/', "\\"))
        });
        all.collect()
    }

    /// Whether these files can use it. OpenCore's own drivers have to come from the same version.
    pub fn fits(&self, driver: &KnownDriver) -> bool {
        driver.list != List::Drivers || driver.version.is_empty() || self.version() == Some(&driver.version)
    }

    /// The version of a driver that is there.
    pub fn version_of(&self, driver: &KnownDriver) -> Option<String> {
        if driver.file == PICTURE_MENU && !self.has_pictures() {
            return None;
        }
        if driver.list == List::Kexts {
            return self.kext(&driver.file).map(|kext| kext.version.clone());
        }
        self.file(&self.spot.inside(driver.list.folder(), &driver.file)).map(|_| String::new())
    }

    /// The drivers in the files that are older than those of our list.
    pub fn updates(&self) -> Vec<KnownDriver> {
        let older = |driver: &&KnownDriver| driver.list == List::Kexts && self.kext(&driver.file).is_some_and(|kext| kext::is_older(&kext.version, &driver.version) == Some(true));
        self.known.drivers.iter().filter(older).cloned().collect()
    }

    pub fn status(&self) -> Status {
        let model = mac_model(&self.now.doc);
        Status {
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
            changes: self.changes().len(),
            read_only: self.read_only.map(ReadOnly::words),
            version: self.version().map(str::to_owned),
            newer: self.newer(),
            logs: self.start_logs(),
            model: Some(model).filter(|model| !model.is_empty()),
            drivers: self.items("Kernel/Add").iter().filter(|(path, _)| self.is_on(path)).count(),
        }
    }

    /// The same number means the same content.
    pub fn mark(&self) -> u64 {
        self.mark
    }

    pub fn is_changed(&self) -> bool {
        self.now.doc != self.first.doc || self.now.files != self.first.files
    }

    /// Whether the setting at `Booter/Quirks/SetupVirtualMap` is on. Nothing if it is not there.
    pub fn is_switched_on(&self, place: &str) -> Option<bool> {
        match self.at(place)?.value() {
            Value::Bool(on) => Some(on),
            _ => None,
        }
    }

    /// Whether OpenCore should save crash reports and can't, because the text of a crash has no list of drivers.
    pub fn loses_reports(&self) -> bool {
        let on = |place| self.is_switched_on(place) == Some(true);
        on("Misc/Debug/ApplePanic") && on(SHORT_CRASH)
    }

    /// Whether the folder has this driver, switched on or not: `Lilu.kext`.
    pub fn has_kext(&self, bundle: &str) -> bool {
        self.kext(bundle).is_some()
    }

    /// Whether the start option `npci` is there, with any value.
    pub fn has_option(&self, word: &str) -> bool {
        edit::boot_line(&self.now.doc).ok().flatten().is_some_and(|line| edit::split_options(&line).iter().any(|known| known.split('=').next() == Some(word)))
    }

    /// The config as it would be saved. It holds serial numbers.
    pub fn config(&self) -> &[u8] {
        self.now.doc.bytes()
    }

    pub fn can_change(&self) -> bool {
        self.read_only.is_none()
    }

    pub fn undo(&mut self) -> bool {
        let Some(before) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.now, before));
        self.mark += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(after) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.now, after));
        self.mark += 1;
        true
    }

    /// Takes the new state, if it is a new one.
    pub(crate) fn step(&mut self, mut next: State) {
        let name = format!("{}/{OPENCORE_FILE}", self.spot.oc);
        let main = |state: &State| state.files.iter().find(|(file, _)| file.eq_ignore_ascii_case(&name)).map(|(_, bytes)| bytes.clone());
        let new = main(&next);
        if new != main(&self.now) {
            next.main = match new {
                Some(Some(bytes)) => self.known.opencore_of(&bytes).cloned(),
                Some(None) => self.first.main.clone(),
                None => None,
            };
        }
        self.maps_follow(&mut next);
        if next.doc == self.now.doc && next.files == self.now.files {
            return;
        }
        if self.undo.len() == UNDO_MOST {
            self.undo.remove(0);
        }
        self.undo.push(std::mem::replace(&mut self.now, next));
        self.mark += 1;
        self.redo.clear();
    }

    /// How many steps can be taken back.
    pub fn steps(&self) -> usize {
        self.undo.len()
    }

    /// Takes the last steps back for good, because only some of what belongs together was done.
    pub fn back_to(&mut self, steps: usize) {
        while self.undo.len() > steps && self.undo() {}
        self.redo.clear();
    }

    /// Values that must not be shown in a message: serial numbers and the like.
    pub fn secrets(&self) -> Vec<String> {
        fn walk(entry: Entry<'_>, path: &mut Vec<Step>, found: &mut Vec<String>) {
            if entry.kind() == Kind::Dict {
                for (key, inner) in entry.keys().zip(entry.items()) {
                    path.push(Step::from(key));
                    walk(inner, path, found);
                    path.pop();
                }
            } else if view::is_private(path) {
                found.push(entry.raw().trim().to_owned());
            }
        }
        let mut found = Vec::new();
        for state in [&self.first, &self.now] {
            walk(state.doc.root(), &mut Vec::new(), &mut found);
        }
        found.sort();
        found.retain(|text| text.len() >= 4);
        found.dedup();
        found
    }

    /// The way to a setting as one text: `Kernel/Add/Lilu.kext/Enabled`. An entry of a list has its number or
    /// the name of its file. Names can have the sign `/` in them, such as `PciRoot(0x0)/Pci(0x2,0x0)`.
    pub fn way_to(&self, text: &str) -> Vec<At> {
        let mut rest = text.trim().trim_matches('/');
        let mut path: Vec<Step> = Vec::new();
        while !rest.is_empty() {
            let here = self.get(&path);
            let known = here.filter(|entry| entry.kind() == Kind::Dict).and_then(|entry| {
                let fits = |key: &&str| rest.strip_prefix(*key).is_some_and(|after| after.is_empty() || after.starts_with('/'));
                entry.keys().filter(fits).max_by_key(|key| key.len()).map(str::to_owned)
            });
            let part = known.unwrap_or_else(|| rest.split('/').next().unwrap_or_default().to_owned());
            let index = here.filter(|entry| entry.kind() == Kind::Array).and_then(|entry| part.parse().ok().or_else(|| {
                let named = |item: Entry<'_>| ["BundlePath", "Path", "Comment"].iter().any(|key| {
                    item.kind() == Kind::Dict && item.keys().zip(item.items()).any(|(name, value)| name == *key && value.raw().trim().eq_ignore_ascii_case(&part))
                });
                entry.items().position(named)
            }));
            rest = rest.get(part.len()..).unwrap_or_default().trim_start_matches('/');
            path.push(index.map_or(Step::Key(part), Step::Index));
        }
        ats(&path)
    }

    /// Serial numbers and the like.
    pub fn is_private(path: &[At]) -> bool {
        view::is_private(&steps(path))
    }

    pub(crate) fn get(&self, path: &[Step]) -> Option<Entry<'_>> {
        self.now.doc.get(path).ok().flatten()
    }

    pub(crate) fn at(&self, place: &str) -> Option<Entry<'_>> {
        self.get(&way(place))
    }

    /// Whether the start menu with pictures can be used: its driver is there and on, with its pictures.
    pub fn can_show_pictures(&self) -> bool {
        let place = way(List::Drivers.place());
        let on = edit::entries(&self.now.doc, List::Drivers).iter().enumerate().any(|(index, file)| file.eq_ignore_ascii_case(PICTURE_MENU) && self.is_on(&below(&place, index)));
        on && self.has_pictures()
    }

    /// Whether the driver of the start menu with pictures is there. It can be off.
    pub fn has_picture_menu(&self) -> bool {
        let listed = edit::entries(&self.now.doc, List::Drivers).iter().any(|file| file.eq_ignore_ascii_case(PICTURE_MENU));
        listed && self.file(&self.spot.inside(List::Drivers.folder(), PICTURE_MENU)).is_some()
    }

    /// The version of OpenCore that the files had before the changes, if it is another one now.
    pub fn other_opencore(&self) -> Option<String> {
        let now = self.version()?;
        (self.first.main.as_ref().map(|known| known.version.as_str()) != Some(now)).then(|| now.to_owned())
    }

    pub fn text(&self, place: &str) -> Option<String> {
        text(self.at(place)?)
    }

    /// The number at `Misc/Boot/Timeout`.
    pub fn number(&self, place: &str) -> Option<i64> {
        match self.at(place)?.value() {
            Value::Integer(number) => i64::try_from(number).ok(),
            _ => None,
        }
    }

    pub(crate) fn text_in(&self, path: &[Step], key: &str) -> String {
        self.get(&below(path, key)).and_then(text).unwrap_or_default()
    }

    /// The entries of a list, with their paths.
    pub(crate) fn items(&self, place: &str) -> Vec<(Vec<Step>, Entry<'_>)> {
        let path = way(place);
        let list = self.get(&path).filter(|list| list.kind() == Kind::Array);
        list.into_iter().flat_map(|list| list.items()).enumerate().map(|(index, item)| (below(&path, index), item)).collect()
    }

    pub(crate) fn is_on(&self, entry: &[Step]) -> bool {
        match self.get(entry).and_then(text) {
            // OpenCore before 0.7.3 has only the names of its drivers.
            Some(name) => !name.starts_with('#'),
            None => matches!(self.get(&below(entry, "Enabled")).map(Entry::value), Some(Value::Bool(true))),
        }
    }

    /// The real name of a file, whatever the letters: the drive of a stick makes no difference
    /// between large and small ones.
    pub(crate) fn file(&self, file: &str) -> Option<&str> {
        self.now.files.keys().find(|known| known.eq_ignore_ascii_case(file)).map(String::as_str)
    }

    pub(crate) fn has_folder(&self, folder: &str) -> bool {
        self.now.files.keys().any(|file| starts_in(file, folder))
    }

    pub(crate) fn kext(&self, bundle: &str) -> Option<&Kext> {
        self.now.kexts.iter().find(|kext| kext.path.eq_ignore_ascii_case(bundle))
    }

    /// The files are on the drive now, so this is the new beginning.
    pub fn saved(&mut self) {
        self.prw = self.sleep_table();
        for bytes in self.now.files.values_mut() {
            *bytes = None;
        }
        self.spot.files = self.now.files.keys().cloned().collect();
        self.first = self.now.clone();
        self.mark += 1;
        self.undo.clear();
        self.redo.clear();
    }
}

pub(crate) fn starts_in(file: &str, folder: &str) -> bool {
    file.len() > folder.len() && file.as_bytes()[folder.len()] == b'/' && file.get(..folder.len()).is_some_and(|start| start.eq_ignore_ascii_case(folder))
}

/// Whether OpenCore fills in everything about the Mac from the group `Generic`. Not if it is told not to.
pub(crate) fn fills_in(doc: &Document) -> bool {
    !matches!(doc.get(&way("PlatformInfo/Automatic")).ok().flatten().map(|entry| entry.value()), Some(Value::Bool(false)))
}

/// The Mac model that macOS sees: iMac20,1. Empty if there is none.
pub(crate) fn mac_model(doc: &Document) -> String {
    let group = if fills_in(doc) { "Generic" } else { "SMBIOS" };
    doc.get(&way(&format!("PlatformInfo/{group}/SystemProductName"))).ok().flatten().and_then(text).unwrap_or_default()
}

pub(crate) fn text(entry: Entry<'_>) -> Option<String> {
    match entry.value() {
        Value::Text(text) => Some(text),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
