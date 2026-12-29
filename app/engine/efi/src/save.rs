//! Writes the changes, always after a copy of the files as they were.
//!
//! The copies are in a private folder on this computer. Each file is kept once, under its hash, so
//! that many copies need little room. Hackbook never deletes one by itself.
//!
//! Every file is first written beside the old one. Then all get their names, the settings last.
//! What is not needed any more goes at the very end. After a mistake everything is put back.
//!
//! The window and several agents are programs of their own. Only one of them at a time changes the files of one place, from
//! the last look at them until the check at the end.

use crate::place::{self, OpenError};
use crate::{Editor, Spot, Writing};
use hackbook_build::{DriveKind, Host, Kind};
use hackbook_config::{LOG_TO_FILE, LOG_TO_SCREEN};
use hackbook_plist::{Change, Document, NewValue, Step, Value};
use hackbook_types::Sha256Hash;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const FORMAT: u32 = 1;
pub(crate) const FILE_MOST: u64 = 512 << 20;
const NOTE_MOST: u64 = 16 << 20;
/// For names and folders.
const RESERVE: u64 = 1 << 20;
const BLOCK: u64 = 32 << 10;
/// The start of a name that a file has only until it is complete.
pub(crate) const NEW: &str = ".hackbook-new-";
const OBJECTS: &str = "files";

/// Whether OpenCore writes itself into the list of the PC. A stick must never do that, and a drive may need it beside
/// Windows, so these stay with the place and not with the files.
const OF_THE_PLACE: [&str; 2] = ["Misc/Boot/LauncherOption", "UEFI/Quirks/RequestBootVarRouting"];

/// What is only right on one of them, as Hackbook writes it: first on a stick, then on a drive. The menu of a stick waits for
/// ever, because macOS restarts while it installs, and every start from it leaves a log for an emergency. The file on the
/// stick that copies without Hackbook knows the same numbers (`without_stick.sh`). Any other value is a choice of the
/// person, and stays.
const STICK_AND_DRIVE: [(&str, i64, i64); 2] = [("Misc/Boot/Timeout", 0, 20), ("Misc/Debug/Target", LOG_TO_FILE, LOG_TO_SCREEN)];

/// Where files go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    Stick,
    Drive,
}

/// A stick whose own settings are gone or damaged can't say what is right there. It must never write itself into the list of
/// a PC, so it does not get that from the drive.
fn never_first(bytes: Vec<u8>) -> Vec<u8> {
    let Some(mut doc) = read(&bytes) else { return bytes };
    let path = crate::way(OF_THE_PLACE[0]);
    if matches!(doc.get(&path).ok().flatten().map(|entry| entry.value()), Some(Value::Text(text)) if text != "Disabled") {
        let _ = doc.apply(&[Change::Set { path, value: NewValue::Text("Disabled".into()) }]);
    }
    doc.bytes().to_vec()
}

fn read(bytes: &[u8]) -> Option<Document> {
    Document::read(bytes.to_vec()).ok()
}

/// The settings `from` with the values in [`OF_THE_PLACE`] that `there` has, and with those in [`STICK_AND_DRIVE`] that are
/// right at the goal. Settings that nobody can read stay as they are.
fn for_place(from: &[u8], there: Option<&[u8]>, goal: Goal) -> Vec<u8> {
    let Some(mut doc) = read(from) else { return from.to_vec() };
    let value = |doc: &Document, path: &[Step]| doc.get(path).ok().flatten().map(|entry| entry.value());
    let there = there.and_then(read);
    for place in OF_THE_PLACE {
        let path = crate::way(place);
        let own = there.as_ref().and_then(|there| value(there, &path));
        let new = match own.filter(|own| value(&doc, &path).is_some_and(|other| other != *own)) {
            Some(Value::Text(text)) => NewValue::Text(text),
            Some(Value::Bool(on)) => NewValue::Bool(on),
            _ => continue,
        };
        // Another type is a mistake in one of the two, and nothing to carry over.
        let _ = doc.apply(&[Change::Set { path, value: new }]);
    }
    for (place, stick, drive) in STICK_AND_DRIVE {
        let path = crate::way(place);
        let (old, new) = if goal == Goal::Drive { (stick, drive) } else { (drive, stick) };
        if value(&doc, &path) == Some(Value::Integer(old.into())) {
            // If it can't be changed, the files still work with the old number.
            let _ = doc.apply(&[Change::Set { path, value: NewValue::Integer(new) }]);
        }
    }
    doc.bytes().to_vec()
}

/// Whether two files with settings say the same, but for what belongs to the place. macOS writes the whole file anew with
/// other spaces and another order of the names if it changes one number.
fn same_settings(one: &[u8], other: &[u8]) -> bool {
    // As if both were for a stick.
    let (one, other) = (for_place(one, Some(other), Goal::Stick), for_place(other, None, Goal::Stick));
    one == other || match (read(&one), read(&other)) {
        // With a name twice, nobody knows which of the two counts.
        (Some(one), Some(other)) if one.twice().is_empty() && other.twice().is_empty() => says_the_same(one.root(), other.root()),
        _ => false,
    }
}

fn says_the_same(one: hackbook_plist::Entry<'_>, other: hackbook_plist::Entry<'_>) -> bool {
    if one.len() != other.len() {
        return false;
    }
    match (one.value(), other.value()) {
        (Value::Dict, Value::Dict) => one.keys().zip(one.items()).all(|(key, item)| {
            other.keys().zip(other.items()).find(|(known, _)| *known == key).is_some_and(|(_, there)| says_the_same(item, there))
        }),
        // Here the order counts.
        (Value::Array, Value::Array) => one.items().zip(other.items()).all(|(item, there)| says_the_same(item, there)),
        (Value::Unreadable(kind), Value::Unreadable(there)) => kind == there && one.raw() == other.raw(),
        (value, there) => value == there,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SaveError {
    #[error("somebody else has changed the files")]
    Changed,
    /// Another window of Hackbook, or an agent.
    #[error("another Hackbook is changing the files")]
    Busy,
    #[error("the files are gone")]
    Gone,
    #[error("there is not enough room")]
    NoSpace { needed: u64 },
    /// The drive of this computer, where the copies are.
    #[error("there is not enough room for the copy")]
    NoSpaceForCopy,
    /// The folder that the person has chosen for all files.
    #[error("there is not enough room in the chosen folder")]
    NoSpaceThere,
    #[error("the copy could not be made: {0}")]
    Copy(io::ErrorKind),
    /// Everything is as it was before.
    #[error("the files could not be written: {0}")]
    PutBack(io::ErrorKind),
    /// The copy on this computer is complete.
    #[error("the files are not complete: {0}")]
    Broken(io::ErrorKind),
    #[error("this copy is damaged")]
    Damaged,
}

impl SaveError {
    /// A title and a sentence for the person.
    pub fn words(self) -> (&'static str, String) {
        match self {
            SaveError::Changed => ("Somebody else changed the files", "The settings on the drive are not the ones that you opened. Close the editor and open the files again. Nothing was saved.".into()),
            SaveError::Busy => ("Hackbook is changing these files already", "Another window of Hackbook or an AI agent has not finished yet. Wait a moment, look at the files again and then try it once more. Nothing was changed.".into()),
            SaveError::Gone => ("The files are gone", "Maybe the stick was unplugged. Plug it in and try again. Nothing was saved.".into()),
            SaveError::NoSpace { needed } => ("Not enough room", format!("The drive needs {} MB more. Nothing was changed.", needed.div_ceil(1_000_000).max(1))),
            SaveError::NoSpaceForCopy => ("This computer's drive is full", "Hackbook keeps a copy of the files on this computer before it changes them, and there is no room for it. Free some space on this computer and try again. Nothing was changed.".into()),
            SaveError::NoSpaceThere => ("Not enough room", "The drive with the folder that you chose is full. Free some space there or choose another folder. If there is an unfinished folder EFI in it, delete that first.".into()),
            SaveError::Copy(_) => ("No copy could be made", "Hackbook changes nothing without a copy of the files as they are now, and it could not make one. Nothing was changed.".into()),
            SaveError::PutBack(io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem) => ("You can't write there", "The drive or the folder is locked. Everything is as it was before.".into()),
            SaveError::PutBack(_) => ("Saving did not work", "The drive gave an error. Everything is as it was before.".into()),
            SaveError::Broken(_) => ("The files are not complete", "The drive stopped in the middle, so don't start a PC with it. There is a complete copy on this computer: plug the drive in, open the files again and choose “Earlier versions”.".into()),
            SaveError::Damaged => ("This copy is damaged", "Hackbook can't use it. Nothing was changed.".into()),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    path: String,
    size: u64,
    sha256: Sha256Hash,
}

#[derive(Clone, Serialize, Deserialize)]
struct Note {
    format: u32,
    id: String,
    made_at: u64,
    /// What was changed afterwards: "Before OpenCore 1.0.8".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    files: Vec<Entry>,
}

impl Note {
    fn config(&self) -> Option<&Entry> {
        self.files.iter().find(|file| file.path.split_once('/').is_some_and(|(_, name)| name.eq_ignore_ascii_case("config.plist")))
    }
}

/// The files as they were before one change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Earlier {
    pub id: String,
    /// Seconds since 1970, UTC.
    pub made_at: u64,
    /// Before Hackbook changed anything.
    pub first: bool,
    /// iMac20,1
    pub model: Option<String>,
    pub reason: Option<String>,
    /// The system does not say which stick this is, so the copy can be from another one.
    pub unsure: bool,
}

fn hash(bytes: &[u8]) -> Sha256Hash {
    Sha256Hash(Sha256::digest(bytes).into())
}

/// What the Finder leaves in a folder: how its window looks, and what a stick has no place for. The file on the stick that
/// copies without Hackbook leaves them out too (`without_stick.sh`).
fn is_of_macos(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name == ".DS_Store" || name.starts_with("._")
}

/// Only names that stay in the folder.
fn is_inside(path: &str) -> bool {
    !path.is_empty() && path.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', '\0']) && !(cfg!(windows) && part.contains(':')))
}

/// The private folder with the copies.
pub struct Copies<'h> {
    host: &'h dyn Host,
    folder: PathBuf,
}

impl<'h> Copies<'h> {
    pub fn new(host: &'h dyn Host, folder: &Path) -> Copies<'h> {
        Copies { host, folder: folder.to_owned() }
    }

    fn named(&self, text: &[&[u8]]) -> PathBuf {
        let mark = hash(&text.concat()).to_string();
        self.folder.join(mark.get(..16).unwrap_or(&mark))
    }

    /// The copies of one place. Its name says nothing about the place. A stick is not always at the
    /// same path, so the drive counts and the place on it.
    fn notes(&self, efi: &Path) -> PathBuf {
        match (self.host.volume(efi), self.host.on_volume(efi)) {
            (Some(volume), Some(place)) => self.named(&[b"\0", volume.as_bytes(), b"\0", place.as_bytes()]),
            _ => self.notes_by_path(efi),
        }
    }

    /// Where Hackbook 1.1 and older had them, and where they are if the system does not name the drive.
    fn notes_by_path(&self, efi: &Path) -> PathBuf {
        let volume = self.host.volume(efi).unwrap_or_default();
        self.named(&[efi.as_os_str().as_encoded_bytes(), b"\0", volume.as_bytes()])
    }

    /// Nobody else changes the files of these places until the result is dropped, also not another program of Hackbook.
    fn hold(&self, spots: &[&Spot]) -> Result<Vec<Box<dyn Any + Send>>, SaveError> {
        let places: BTreeSet<PathBuf> = spots.iter().map(|spot| self.notes(&spot.efi).with_extension("lock")).collect();
        places.iter().map(|place| {
            let there = || self.host.lock(place, false);
            let lock = match there() {
                Err(error) if error.kind() == io::ErrorKind::NotFound => match self.host.lock(place, true) {
                    // Somebody else has made it in between.
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => there(),
                    new => new,
                },
                lock => lock,
            };
            lock.map_err(|error| if error.kind() == io::ErrorKind::WouldBlock { SaveError::Busy } else { no_copy(error) })
        }).collect()
    }

    fn folder_there(&self, folder: &Path) -> io::Result<()> {
        match self.host.kind(folder)? {
            Some(Kind::Folder) => Ok(()),
            Some(_) => Err(io::ErrorKind::AlreadyExists.into()),
            // Another program can make it at the same moment.
            None => self.host.create_folder(folder).or_else(|error| if self.host.kind(folder)? == Some(Kind::Folder) { Ok(()) } else { Err(error) }),
        }
    }

    fn object(&self, sha256: Sha256Hash) -> PathBuf {
        self.folder.join(OBJECTS).join(sha256.to_string())
    }

    fn read_object(&self, entry: &Entry) -> io::Result<Vec<u8>> {
        let bytes = self.host.read(&self.object(entry.sha256), FILE_MOST)?;
        if hash(&bytes) == entry.sha256 { Ok(bytes) } else { Err(io::ErrorKind::InvalidData.into()) }
    }

    fn keep(&self, bytes: &[u8]) -> io::Result<()> {
        let entry = Entry { path: String::new(), size: bytes.len() as u64, sha256: hash(bytes) };
        // Only this one look decides. What comes after it is from another program that keeps the same file for another
        // place, and that one counts on it.
        let missing = match self.read_object(&entry) {
            Ok(_) => return Ok(()),
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        };
        let place = self.object(entry.sha256);
        let new = self.folder.join(OBJECTS).join(format!("{NEW}{:016x}", self.host.random()));
        self.host.write_new(&new, bytes)?;
        // A damaged one, from a drive with mistakes, is replaced in one step, so that the file is never gone.
        let done = if missing { self.host.rename_new(&new, &place) } else { self.host.replace(&new, &place) };
        if let Err(error) = done {
            // It is of no use any more, whether this works or not.
            let _ = self.host.remove_file(&new);
            // The other program was faster.
            return self.read_object(&entry).map(drop).map_err(|_| error);
        }
        self.read_object(&entry).map(drop)
    }

    /// Copies the files as they are on the drive now.
    fn make(&self, spot: &Spot, reason: Option<&str>) -> io::Result<Note> {
        self.folder_there(&self.folder.join(OBJECTS))?;
        let notes = self.notes(&spot.efi);
        self.folder_there(&notes)?;
        let mut files = Vec::new();
        for path in &spot.files {
            let bytes = self.host.read(&spot.efi.join(path), FILE_MOST)?;
            if bytes.len() as u64 >= FILE_MOST {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            self.keep(&bytes)?;
            files.push(Entry { path: path.clone(), size: bytes.len() as u64, sha256: hash(&bytes) });
        }
        self.host.sync_folder(&self.folder.join(OBJECTS))?;
        // The number of the copy keeps the order when two are made in one second.
        let made_at = self.host.now();
        let number = self.all(&spot.efi).len();
        let note = Note { format: FORMAT, id: format!("{made_at:012}-{number:05}-{:08x}", self.host.random() & 0xffff_ffff), made_at, reason: reason.map(str::to_owned), files };
        let text = serde_json::to_vec(&note).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        let new = notes.join(format!("{NEW}{}", note.id));
        self.host.write_new(&new, &text)?;
        self.host.rename_new(&new, &notes.join(format!("{}.json", note.id)))?;
        self.host.sync_folder(&notes)?;
        Ok(note)
    }

    fn all(&self, efi: &Path) -> Vec<Note> {
        let folders = std::collections::BTreeSet::from([self.notes(efi), self.notes_by_path(efi)]);
        let names = folders.iter().flat_map(|folder| self.host.list(folder).unwrap_or_default().into_iter().map(move |(name, _)| (folder, name)));
        let mut notes: Vec<Note> = names.filter_map(|(folder, name)| {
            let id = name.to_str()?.strip_suffix(".json")?.to_owned();
            let note: Note = serde_json::from_slice(&self.host.read(&folder.join(name), NOTE_MOST).ok()?).ok()?;
            (note.format == FORMAT && note.id == id && note.files.iter().all(|file| is_inside(&file.path))).then_some(note)
        }).collect();
        notes.sort_by(|a, b| (a.made_at, &a.id).cmp(&(b.made_at, &b.id)));
        notes
    }

    /// The copies of this place, newest first.
    pub fn list(&self, spot: &Spot) -> Vec<Earlier> {
        let all = self.all(&spot.efi);
        let unsure = self.host.volume(&spot.efi).is_none() && self.host.drive_kind(&spot.efi) != DriveKind::Internal;
        // One without settings was made while a broken folder was repaired. It can't be opened, so nobody can go back to it.
        all.iter().enumerate().rev().filter(|(_, note)| note.config().is_some()).map(|(index, note)| Earlier { id: note.id.clone(), made_at: note.made_at, first: index == 0, model: self.model(note), reason: note.reason.clone(), unsure }).collect()
    }

    /// The Mac model in a copy. It helps to tell the copies apart.
    fn model(&self, note: &Note) -> Option<String> {
        let doc = Document::read(self.read_object(note.config()?).ok()?).ok()?;
        Some(crate::mac_model(&doc)).filter(|model| !model.is_empty())
    }

    /// `left` will be free before the first file is written.
    fn needs_room(&self, folder: &Path, bytes: u64, left: u64) -> Result<(), SaveError> {
        let needed = bytes.saturating_add(RESERVE);
        match self.host.free_bytes(folder).map(|free| free.saturating_add(left)) {
            Some(free) if free < needed => Err(SaveError::NoSpace { needed: needed - free }),
            // Writing notices a full drive too.
            _ => Ok(()),
        }
    }

    /// A copy of the files as they are, before anybody changes them. Nothing if there is one of exactly these already.
    pub fn first(&self, spot: &Spot, reason: &str) -> Result<(), SaveError> {
        // Two programs can open the files for the first time together, and the other one makes the same copy.
        let mut tries = 0;
        let _held = loop {
            if !self.all(&spot.efi).is_empty() {
                return Ok(());
            }
            match self.hold(&[spot]) {
                Err(SaveError::Busy) if tries < 50 => {
                    tries += 1;
                    self.host.pause(Duration::from_millis(100));
                }
                held => break held?,
            }
        };
        if !self.all(&spot.efi).is_empty() {
            return Ok(());
        }
        let now = place::look(self.host, spot.efi.clone(), spot.oc.clone()).map_err(gone)?;
        self.make(&now, Some(reason)).map(drop).map_err(no_copy)
    }

    /// Makes the files at `to` the same as those at `from`, but for [`OF_THE_PLACE`] and [`STICK_AND_DRIVE`]. Those at `to`
    /// become a copy first.
    pub fn over(&self, from: &Spot, to: &Spot, goal: Goal, reason: &str) -> Result<(), SaveError> {
        let _held = self.hold(&[from, to])?;
        let from = place::look(self.host, from.efi.clone(), from.oc.clone()).map_err(gone)?;
        let to = place::look_at_rest(self.host, to.efi.clone(), to.oc.clone()).map_err(gone)?;
        if from.strange || to.strange {
            return Err(SaveError::Changed);
        }
        // `OC` can be written in another way there.
        let named = |path: &str| to.files.iter().find(|there| there.eq_ignore_ascii_case(path)).cloned().unwrap_or_else(|| path.to_owned());
        let mut puts = Vec::new();
        let mut kept = BTreeSet::new();
        for path in &from.files {
            let mut bytes = self.host.read(&from.efi.join(path), FILE_MOST).map_err(|_| SaveError::Gone)?;
            let name = named(path);
            let there = self.host.read(&to.efi.join(&name), FILE_MOST).ok();
            // With a seal, OpenCore stops after any change.
            if *path == from.config && !from.sealed() {
                bytes = for_place(&bytes, there.as_deref(), goal);
                if goal == Goal::Stick && there.as_deref().and_then(read).is_none() {
                    bytes = never_first(bytes);
                }
            }
            if there.as_deref() != Some(&bytes[..]) {
                puts.push((name.clone(), bytes));
            }
            kept.insert(name);
        }
        puts.sort_by_key(|(path, _)| path.eq_ignore_ascii_case(&to.config));
        // The start program of another menu stays where it is.
        let gone = to.files.iter().filter(|path| !kept.contains(*path) && crate::starts_in(path, &to.oc)).cloned().collect();
        self.write(&to, puts, gone, Some(reason))
    }

    /// Whether both have the same files, but for [`OF_THE_PLACE`] and [`STICK_AND_DRIVE`]. Beside another system, one of them
    /// can be without the start program. macOS leaves files of its own in every folder that it shows, and these start nothing.
    pub fn same(&self, one: &Spot, other: &Spot) -> bool {
        let look = |spot: &Spot| {
            let mut now = place::look(self.host, spot.efi.clone(), spot.oc.clone()).ok()?;
            now.files.retain(|path| !is_of_macos(path));
            Some(now)
        };
        let (Some(one), Some(other)) = (look(one), look(other)) else { return false };
        let read = |spot: &Spot, path: &str| self.host.read(&spot.efi.join(path), FILE_MOST).ok();
        let own = |spot: &Spot| spot.files.iter().filter(|path| crate::starts_in(path, &spot.oc)).count();
        own(&one) == own(&other) && one.files.iter().all(|path| {
            let there = other.files.iter().find(|there| there.eq_ignore_ascii_case(path));
            if there.is_none() && !crate::starts_in(path, &one.oc) {
                return true;
            }
            there.and_then(|there| read(&one, path).zip(read(&other, there))).is_some_and(|(bytes, there)| {
                // With a seal every byte counts, and OpenCore stops at other numbers.
                bytes == there || *path == one.config && !one.sealed() && same_settings(&bytes, &there)
            })
        })
    }

    /// Writes all files into a new folder `EFI` below `folder`.
    pub fn export(&self, spot: &Spot, folder: &Path) -> Result<(), SaveError> {
        let _held = self.hold(&[spot])?;
        let now = place::look(self.host, spot.efi.clone(), spot.oc.clone()).map_err(gone)?;
        let top = folder.join("EFI");
        let _writing = Writing::begin();
        let write = || -> io::Result<()> {
            self.host.create_folder(&top)?;
            let mut made = BTreeSet::new();
            for path in &now.files {
                for (end, _) in path.match_indices('/') {
                    if made.insert(&path[..end]) {
                        self.host.create_folder(&top.join(&path[..end]))?;
                    }
                }
                self.host.write_new(&top.join(path), &self.host.read(&now.efi.join(path), FILE_MOST)?)?;
            }
            Ok(())
        };
        write().map_err(|error| if is_full(&error) { SaveError::NoSpaceThere } else { SaveError::Copy(error.kind()) })
    }

    /// Writes what the editor has changed. Call [`Editor::saved`] afterwards.
    pub fn save(&self, editor: &Editor) -> Result<(), SaveError> {
        self.save_as(editor, None)
    }

    /// The same. `reason` belongs to the copy from before: "Before OpenCore 1.0.8".
    pub fn save_as(&self, editor: &Editor, reason: Option<&str>) -> Result<(), SaveError> {
        let spot = &editor.spot;
        let _held = self.hold(&[spot])?;
        let now = place::look(self.host, spot.efi.clone(), spot.oc.clone()).map_err(gone)?;
        let config = self.host.read(&spot.efi.join(&spot.config), hackbook_plist::MOST_BYTES as u64 + 1).map_err(|_| SaveError::Gone)?;
        // Seals and links can be new too.
        if config != editor.first.doc.bytes() || now.sealed() || now.strange {
            return Err(SaveError::Changed);
        }
        let mut puts: Vec<(String, Vec<u8>)> = editor.now.files.iter()
            .filter_map(|(file, bytes)| Some((file.clone(), bytes.as_ref()?.to_vec()))).collect();
        if editor.now.doc != editor.first.doc {
            puts.push((spot.config.clone(), editor.config().to_vec()));
        }
        let gone: Vec<String> = editor.first.files.keys().filter(|file| !editor.now.files.contains_key(*file)).cloned().collect();
        self.write(&now, puts, gone, reason)
    }

    /// Puts an earlier version back. The files as they are now become a copy too.
    pub fn restore(&self, spot: &Spot, id: &str) -> Result<(), SaveError> {
        let _held = self.hold(&[spot])?;
        let note = self.all(&spot.efi).into_iter().find(|note| note.id == id && note.config().is_some()).ok_or(SaveError::Damaged)?;
        // Files without settings are what this is for. Everything else that is there still counts.
        let now = place::look_at_rest(self.host, spot.efi.clone(), spot.oc.clone()).map_err(gone)?;
        if now.strange {
            return Err(SaveError::Changed);
        }
        let mut puts = Vec::new();
        for file in &note.files {
            let bytes = self.read_object(file).map_err(|_| SaveError::Damaged)?;
            let there = now.files.get(&file.path).and_then(|path| self.host.read(&spot.efi.join(path), FILE_MOST).ok());
            if there.as_deref() != Some(&bytes[..]) {
                puts.push((file.path.clone(), bytes));
            }
        }
        puts.sort_by_key(|(path, _)| *path == spot.config);
        let gone = now.files.iter().filter(|path| !note.files.iter().any(|file| file.path == **path)).cloned().collect();
        self.write(&now, puts, gone, Some("Before you went back"))
    }

    /// `puts` in this order, then `gone`. The place is held.
    fn write(&self, now: &Spot, puts: Vec<(String, Vec<u8>)>, gone: Vec<String>, reason: Option<&str>) -> Result<(), SaveError> {
        let puts: Vec<_> = puts.into_iter().filter(|(path, _)| !place::is_foreign_start(self.host, &now.efi, path)).collect();
        if puts.is_empty() && gone.is_empty() && now.left.is_empty() {
            return Ok(());
        }
        if !puts.iter().all(|(path, _)| is_inside(path)) {
            return Err(SaveError::Damaged);
        }
        let room = |sizes: &mut dyn Iterator<Item = usize>| sizes.fold(0_u64, |sum, size| sum.saturating_add((size as u64).div_ceil(BLOCK).saturating_mul(BLOCK)));
        // What a crash has left goes before anything is written.
        let left = now.left.iter().filter_map(|path| self.host.read(&now.efi.join(path), FILE_MOST).ok()).fold(0_u64, |sum, bytes| sum.saturating_add(bytes.len() as u64));
        self.needs_room(&now.efi, room(&mut puts.iter().map(|(_, bytes)| bytes.len())), left)?;
        // On a stick, large and small letters are the same file. It must not go after it was written.
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let gone: Vec<String> = gone.into_iter().filter(|path| now.files.contains(path) && !puts.iter().any(|(put, _)| same(put, path))).collect();

        // Until everything is written, or put back after a mistake.
        let _writing = Writing::begin();
        let copy = self.make(now, reason).map_err(no_copy)?;
        let mut made = BTreeSet::new();
        // Never the names of somebody else.
        let names = format!("{NEW}{:016x}-", self.host.random());
        let result = self.change(now, &names, &puts, &gone, &mut made);
        let Err(error) = result else { return Ok(()) };
        // Back to the copy: first everything that was there, then what is new goes.
        let old: BTreeMap<&str, &Entry> = copy.files.iter().map(|file| (file.path.as_str(), file)).collect();
        match self.put_back(now, &names, &puts, &gone, &old, &made) {
            Ok(()) => Err(SaveError::PutBack(error.kind())),
            Err(_) => Err(SaveError::Broken(error.kind())),
        }
    }

    fn change(&self, spot: &Spot, names: &str, puts: &[(String, Vec<u8>)], gone: &[String], made: &mut BTreeSet<String>) -> io::Result<()> {
        // From a crash. The names are ours, and nobody else is at work here.
        for path in &spot.left {
            self.host.remove_file(&spot.efi.join(path))?;
        }
        let mut folders = BTreeSet::new();
        for (path, _) in puts {
            for (end, _) in path.match_indices('/') {
                let folder = &path[..end];
                if folders.insert(folder.to_owned()) && self.host.kind(&spot.efi.join(folder))?.is_none() {
                    self.host.create_folder(&spot.efi.join(folder))?;
                    made.insert(folder.to_owned());
                }
            }
        }
        for (index, (path, bytes)) in puts.iter().enumerate() {
            self.host.write_new(&beside(spot, names, path, index), bytes)?;
        }
        for (index, (path, _)) in puts.iter().enumerate() {
            self.host.replace(&beside(spot, names, path, index), &spot.efi.join(path))?;
        }
        for path in gone {
            self.host.remove_file(&spot.efi.join(path))?;
        }
        self.remove_empty(spot, gone.iter().chain(&spot.left).map(String::as_str))?;
        for folder in &folders {
            self.host.sync_folder(&spot.efi.join(folder))?;
        }
        // The names of the letters may be old on a stick, so read them with the new ones.
        for (path, bytes) in puts {
            if self.host.read(&spot.efi.join(path), bytes.len() as u64 + 1)? != *bytes {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Ok(())
    }

    /// Folders of files that are gone, from the inside to the outside. One with something in it stays.
    fn remove_empty<'a>(&self, spot: &Spot, gone: impl Iterator<Item = &'a str>) -> io::Result<()> {
        // `OC` and `OC/Kexts` stay in any case.
        let folders: BTreeSet<&str> = gone.flat_map(|path| path.match_indices('/').skip(2).map(|(end, _)| &path[..end])).collect();
        for folder in folders.into_iter().rev() {
            let folder = spot.efi.join(folder);
            if self.host.kind(&folder)? == Some(Kind::Folder) && self.host.list(&folder)?.is_empty() {
                self.host.remove_folder(&folder)?;
            }
        }
        Ok(())
    }

    fn put_back(&self, spot: &Spot, names: &str, puts: &[(String, Vec<u8>)], gone: &[String], old: &BTreeMap<&str, &Entry>, made: &BTreeSet<String>) -> io::Result<()> {
        for (index, (path, _)) in puts.iter().enumerate() {
            let new = beside(spot, names, path, index);
            if self.host.kind(&new)?.is_some() {
                self.host.remove_file(&new)?;
            }
        }
        // The settings first, because they name the files.
        for path in puts.iter().rev().map(|(path, _)| path).chain(gone) {
            let place = spot.efi.join(path);
            let before = old.iter().find(|(known, _)| known.eq_ignore_ascii_case(path));
            let Some((_, entry)) = before else {
                if self.host.kind(&place)?.is_some() {
                    self.host.remove_file(&place)?;
                }
                continue;
            };
            let bytes = self.read_object(entry)?;
            if self.host.read(&place, FILE_MOST).is_ok_and(|now| now == bytes) {
                continue;
            }
            for (end, _) in path.match_indices('/') {
                let folder = spot.efi.join(&path[..end]);
                if self.host.kind(&folder)?.is_none() {
                    self.host.create_folder(&folder)?;
                }
            }
            let new = beside(spot, names, path, usize::MAX);
            self.host.write_new(&new, &bytes)?;
            self.host.replace(&new, &place)?;
            if self.host.read(&place, bytes.len() as u64 + 1)? != bytes {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        for folder in made.iter().rev() {
            let folder = spot.efi.join(folder);
            if self.host.kind(&folder)?.is_some() && self.host.list(&folder)?.is_empty() {
                self.host.remove_folder(&folder)?;
            }
        }
        Ok(())
    }
}

/// Where a file is until it is complete.
fn beside(spot: &Spot, names: &str, path: &str, index: usize) -> PathBuf {
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    spot.efi.join(folder).join(format!("{names}{index}"))
}

/// The second one: this person may not use more of the drive.
fn is_full(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)
}

fn no_copy(error: io::Error) -> SaveError {
    if is_full(&error) { SaveError::NoSpaceForCopy } else { SaveError::Copy(error.kind()) }
}

fn gone(error: OpenError) -> SaveError {
    match error {
        OpenError::Disk(_) | OpenError::NotFound | OpenError::NoConfig => SaveError::Gone,
        _ => SaveError::Changed,
    }
}

/// The changes for a copy of our own finished files, with paths from the folder `EFI` on.
pub struct Changed {
    pub puts: Vec<(String, Vec<u8>)>,
    pub gone: Vec<String>,
}

impl Editor {
    pub fn changed_files(&self) -> Changed {
        let mut puts: Vec<_> = self.now.files.iter().filter_map(|(file, bytes)| Some((format!("EFI/{file}"), bytes.as_ref()?.to_vec()))).collect();
        if self.now.doc != self.first.doc {
            puts.push((format!("EFI/{}", self.spot.config), self.config().to_vec()));
        }
        let gone = self.first.files.keys().filter(|file| !self.now.files.contains_key(*file)).map(|file| format!("EFI/{file}")).collect();
        Changed { puts, gone }
    }
}
