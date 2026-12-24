//! The startup files of the running macOS, and those on the rescue stick. macOS hides the small partition that has them,
//! and asks for the password in its own window. Before anything else happens there is a copy of them.

use super::{failed, Home, Known};
use crate::editor::{Desk, Frame};
use hackbook_build::{Host, RealHost};
use hackbook_core::make::{Failure, FailureKind};
use hackbook_efi::save::Copies;
use hackbook_efi::{find, Spot};
use hackbook_host::mac::{self, disks, Area};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

/// One change that a repair makes. Always only one at a time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum Change {
    Sound { number: u16 },
    /// Only the power button wakes the PC.
    StayAsleep,
    /// OpenCore puts itself in front of Windows again.
    First,
}

impl Change {
    /// For the copy of the files from before.
    fn reason(&self) -> &'static str {
        match self {
            Change::Sound { .. } => "Before other sound settings",
            Change::StayAsleep => "Before the change for sleep",
            Change::First => "Before OpenCore went in front",
        }
    }
}

/// A change that the person has tried.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Try {
    #[serde(flatten)]
    pub change: Change,
    /// Seconds since 1970.
    pub at: u64,
    pub stick: bool,
    /// "SanDisk Ultra"
    pub drive: String,
}

/// A copy of the files, as the page Backups shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    /// Nothing for the files in use now.
    pub id: Option<String>,
    pub title: String,
    /// Seconds since 1970. The window says it in the time of this place.
    pub at: Option<u64>,
    /// macOS has started with them. Nothing means that Hackbook has not seen it.
    pub started: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Stick {
    pub name: String,
    /// It has the same files as the drive.
    pub same: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Backups {
    pub drive: String,
    pub list: Vec<Kept>,
    pub stick: Option<Stick>,
    /// The files that are in use are on the stick themselves.
    pub on_stick: bool,
}

/// The name of the copy that Hackbook makes when it sees the files for the first time.
const FIRST: &str = "The first files";

fn has_files(folder: &Path) -> bool {
    folder.join("EFI/OC").is_dir()
}

fn spot(folder: &Path) -> Result<Spot, Failure> {
    find(&RealHost, folder).map_err(|error| failed(error.words().0, error.words().1))
}

fn copy_failed(error: hackbook_efi::save::SaveError) -> Failure {
    let (title, body) = error.words();
    failed(title, &body)
}

/// `list` is oldest first: when each copy was made. The files in a copy were in use since the one before it.
pub(super) fn started(boots: &[u64], from: Option<u64>, until: Option<u64>) -> bool {
    boots.iter().any(|boot| from.is_none_or(|from| *boot > from) && until.is_none_or(|until| *boot < until))
}

impl Home {
    fn areas(&self) -> Vec<Area> {
        disks::areas(self.programs.as_ref())
    }

    /// The stick or drive with a cable that has startup files, if it is plugged in.
    pub(super) fn stick(&self) -> Option<Area> {
        self.areas().into_iter().find(|area| area.drive.usb && area.folder.as_deref().is_some_and(has_files))
    }

    fn folder(&self, area: &Area) -> Result<PathBuf, Failure> {
        if let Some(folder) = &area.folder {
            return Ok(folder.clone());
        }
        disks::open(self.programs.as_ref(), &area.partition).ok_or_else(|| Failure::new(FailureKind::Stopped, "The startup files stay closed", "macOS did not open them. Nothing was changed. You can try it again at any time."))
    }

    /// Where they can be, the most likely place first.
    fn candidates(&self) -> Vec<Area> {
        let empty = self.empty.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut areas = self.areas();
        // Nobody is asked for a password for a drive that has nothing to do with this macOS.
        areas.retain(|area| (area.folder.is_some() || area.started || area.home) && !empty.contains(&area.partition));
        areas.sort_by_key(|area| match (area.drive.usb, area.started, area.home) {
            (false, true, _) => 0,
            (false, _, true) => 1,
            (true, true, _) => 2,
            _ => 3,
        });
        areas
    }

    /// Whether the files can be opened without a password.
    pub fn can_open(&self) -> bool {
        self.candidates().iter().map(|area| area.folder.as_deref()).find(|folder| folder.is_none_or(has_files)).is_some_and(|folder| folder.is_some())
    }

    /// Where the files are that this macOS starts with every day. After a try from the stick these are the ones on the drive.
    fn used(&self) -> Result<(Area, PathBuf), Failure> {
        for area in self.candidates() {
            let closed = area.folder.is_none();
            let folder = self.folder(&area)?;
            if has_files(&folder) {
                return Ok((area, folder));
            }
            if closed {
                disks::close(self.programs.as_ref(), &area.partition);
                self.empty.lock().unwrap_or_else(PoisonError::into_inner).push(area.partition);
            }
        }
        Err(failed("Hackbook found no startup files", "They may be on your USB stick. Plug it in and try again."))
    }

    /// Opens them for the pages and for the editor. The first time, Hackbook makes a copy.
    pub fn open_files(&self, desk: &Desk) -> Result<Frame, Failure> {
        let (area, folder) = self.used()?;
        let sub = if area.started { "macOS started from here" } else if area.home { "On the drive with macOS" } else { "Startup files" };
        let frame = desk.open_used(&folder, &area.drive.name, sub, area.drive.usb)?;
        // Nothing has been changed yet, so this copy is always a way back.
        let spot = spot(&folder)?;
        self.copies().first(&spot, FIRST).map_err(copy_failed)?;
        let copied = self.copies().list(&spot).first().map(|copy| copy.made_at);
        self.change_known(|known| {
            known.copied = copied;
            known.opened = Some(Opened { drive: area.drive.name.clone(), usb: area.drive.usb, place: area.uuid.clone() });
        });
        Ok(frame)
    }

    pub(super) fn change_known(&self, change: impl FnOnce(&mut Known)) {
        let mut known = self.known();
        change(&mut known);
        let _ = self.keep(&known);
    }

    fn copies(&self) -> Copies<'static> {
        static HOST: RealHost = RealHost;
        Copies::new(&HOST, &self.backups)
    }

    pub fn backups(&self, desk: &Desk) -> Result<Backups, Failure> {
        let folder = desk.folder()?;
        let spot = spot(&folder)?;
        let known = self.known();
        let opened = known.opened.unwrap_or_default();
        let boots: Vec<u64> = known.boots.iter().filter(|boot| boot.place.as_deref() == Some(opened.place.as_str())).map(|boot| boot.at).collect();
        // Newest first.
        let copies = self.copies().list(&spot);
        // The first copy came without a change, so the files of the time before it are still the same.
        let changes: Vec<u64> = copies.iter().filter(|copy| copy.reason.as_deref() != Some(FIRST)).map(|copy| copy.made_at).collect();
        let last = changes.first().copied();
        let mut list = vec![Kept { id: None, title: "In use now".into(), at: last, started: started(&boots, last, None) }];
        for copy in &copies {
            let before = changes.iter().copied().find(|change| *change < copy.made_at);
            let after = changes.iter().rev().copied().find(|change| *change >= copy.made_at);
            let title = match &copy.reason {
                Some(reason) => reason.clone(),
                None if copy.first => FIRST.into(),
                None => "Before a change".into(),
            };
            list.push(Kept { id: Some(copy.id.clone()), title, at: Some(copy.made_at), started: started(&boots, before, after) });
        }
        let stick = self.stick().filter(|_| !opened.usb).and_then(|area| {
            let there = find(&RealHost, area.folder.as_deref()?).ok()?;
            Some(Stick { same: self.copies().same(&spot, &there), name: area.drive.name })
        });
        Ok(Backups { drive: opened.drive, list, stick, on_stick: opened.usb })
    }

    /// The stick gets the files of the drive, and keeps a copy of its own ones on this PC.
    pub fn update_stick(&self, desk: &Desk) -> Result<(), Failure> {
        let from = spot(&desk.folder()?)?;
        let to = self.stick().ok_or_else(no_stick)?;
        let to = spot(&to.folder.ok_or_else(no_stick)?)?;
        self.copies().over(&from, &to, "Before the files of the drive").map_err(copy_failed)
    }

    /// A folder EFI below the folder that the person has chosen.
    pub fn export(&self, desk: &Desk, folder: &Path) -> Result<(), Failure> {
        if folder.join("EFI").exists() {
            return Err(failed("There is a folder EFI already", "Hackbook replaces nothing. Choose another folder, or make a new one."));
        }
        self.copies().export(&spot(&desk.folder()?)?, folder).map_err(copy_failed)
    }

    /// Makes one change: on the stick if it is plugged in, and else on the drive.
    pub fn change(&self, id: super::repairs::Problem, change: Change) -> Result<Try, Failure> {
        let stick = self.stick();
        let done = match stick {
            Some(area) => {
                let folder = area.folder.clone().ok_or_else(no_stick)?;
                if !self.put(&folder, &area.drive.name, &change)? {
                    return Err(has_it(&area.drive.name));
                }
                Try { change, at: RealHost.now(), stick: true, drive: area.drive.name }
            }
            None => {
                let (area, folder) = self.used()?;
                if !self.put(&folder, &area.drive.name, &change)? {
                    return Err(has_it(&area.drive.name));
                }
                Try { change, at: RealHost.now(), stick: false, drive: area.drive.name }
            }
        };
        self.change_known(|known| known.tries.entry(id).or_default().push(done.clone()));
        Ok(done)
    }

    /// The change that helped goes on the drive too.
    pub fn change_drive(&self, id: super::repairs::Problem) -> Result<(), Failure> {
        let last = self.known().tries.get(&id).and_then(|tries| tries.last().cloned()).ok_or_else(|| failed("There is nothing to copy", "Try the repair from the stick first."))?;
        let (area, folder) = self.used()?;
        if area.drive.usb {
            return Err(failed("The drive has no startup files yet", "macOS starts from the stick here. Open Start without the stick on it first."));
        }
        self.put(&folder, &area.drive.name, &last.change).map(drop)
    }

    /// Puts the files from before the last change back, if nobody has changed anything after it.
    pub(super) fn take_back(&self, id: super::repairs::Problem) -> Result<(), Failure> {
        let Some(last) = self.known().tries.get(&id).and_then(|tries| tries.last().cloned()) else { return Ok(()) };
        let folder = if last.stick { self.stick().and_then(|area| area.folder).ok_or_else(no_stick)? } else { self.used()?.1 };
        let spot = spot(&folder)?;
        match self.copies().list(&spot).first() {
            Some(copy) if copy.reason.as_deref() == Some(last.change.reason()) => self.copies().restore(&spot, &copy.id).map_err(copy_failed),
            // Something else was changed too, and that must not get lost.
            _ => Err(failed("The files were changed again since then", "Open Backups and choose the files that you want to go back to.")),
        }
    }

    /// In files of their own, so that changes which wait in the editor don't get in.
    fn put(&self, folder: &Path, name: &str, change: &Change) -> Result<bool, Failure> {
        let desk = Desk::default();
        desk.open_used(folder, name, "", false)?;
        let because = change.reason();
        match change {
            Change::Sound { number } => desk.edit(&hackbook_efi::Edit::Sound { number: *number })?,
            Change::First => desk.edit(&hackbook_efi::Edit::Set { path: desk.way_to("Misc/Boot/LauncherOption")?, to: hackbook_efi::To::Text("Full".into()) })?,
            Change::StayAsleep => {
                let plan = self.asleep().ok_or_else(|| failed("This PC needs another repair", "Hackbook found nothing in its hardware tables that could keep it asleep."))?;
                desk.add_tables(&plan)?;
            }
        }
        desk.save_plain(because)
    }

    /// The table that keeps this PC asleep, made from its own tables.
    pub(super) fn asleep(&self) -> Option<hackbook_types::AcpiPlan> {
        let tables: Vec<_> = mac::tables(self.programs.as_ref()).into_iter().map(hackbook_acpi::RawTable).collect();
        hackbook_acpi::stay_asleep(&tables)
    }
}

/// The files that Hackbook has opened last.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    pub drive: String,
    pub usb: bool,
    /// The name of the partition, which stays.
    pub place: String,
}

fn has_it(name: &str) -> Failure {
    failed("The files have this change already", &format!("There is nothing to change on {name}. Start macOS from it and see if it helps."))
}

fn no_stick() -> Failure {
    failed("The stick is not there", "Plug in the USB stick that starts macOS, and try again.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_files_have_started_macos() {
        let boots = [100, 200, 300];
        assert!(started(&boots, None, Some(150)) && started(&boots, Some(150), Some(250)) && started(&boots, Some(250), None));
        assert!(!started(&boots, Some(300), None) && !started(&boots, Some(210), Some(290)) && !started(&[], None, None));
    }

    /// An answer that is saved now is read by a later Hackbook too.
    #[test]
    fn a_try_is_kept_as_words() {
        let tried = Try { change: Change::Sound { number: 11 }, at: 5, stick: true, drive: "SanDisk Ultra".into() };
        let text = serde_json::to_string(&tried).unwrap();
        assert_eq!(text, r#"{"is":"sound","number":11,"at":5,"stick":true,"drive":"SanDisk Ultra"}"#);
        assert_eq!(serde_json::from_str::<Try>(&text).unwrap(), tried);
    }
}
