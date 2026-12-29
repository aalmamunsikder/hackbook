//! The startup files of the running macOS, and those on the rescue stick. macOS hides the small partition that has them,
//! and asks for the password in its own window. Before anything else happens there is a copy of them.

use super::repairs::CanSleep;
use super::{failed, Boot, Home, InFiles};
use crate::editor::{Desk, Frame};
use hackbook_acpi::NotRead;
use hackbook_build::{Host, RealHost};
use hackbook_core::make::{Failure, FailureKind};
use hackbook_efi::save::{Copies, Goal};
use hackbook_efi::{find, Asleep, Spot};
use hackbook_host::mac::{self, disks, Area, Denied};
use hackbook_types::AcpiPlan;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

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
    /// The name of the partition that has the change. Empty if it has none, or an older Hackbook has made the change.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place: String,
    /// The person has said that it did not help, and the change is still in the files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// The table for the change, made from the tables of the firmware. A macOS that has the change already can't give them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<AcpiPlan>,
}

/// The name of the partition and of the stick that a page has named. Nothing if there was none, so the drive was named.
pub(super) type Offered = Option<(String, String)>;

pub(super) fn offered(stick: Option<&Area>) -> Offered {
    stick.map(|area| (area.uuid.clone(), area.drive.name.clone()))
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
    /// macOS has started with them. Nothing means that OpenCore did not tell where a start came from.
    pub started: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Stick {
    pub name: String,
    /// It has the same files as the drive, but for the wait in the start menu and the start log, which are different on purpose.
    pub same: bool,
    /// The running macOS was started from it, with the files that it has now. Nothing if OpenCore does not tell.
    pub started: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Backups {
    pub drive: String,
    pub list: Vec<Kept>,
    pub stick: Option<Stick>,
    /// The files that are in use are on the stick themselves.
    pub on_stick: bool,
    /// There are two or more sticks with startup files, and nobody knows which one is meant.
    pub several: bool,
}

/// The name of the copy that Hackbook makes when it sees the files for the first time.
const FIRST: &str = "The first files";

/// Why no repair for sleep can be made here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoRepair {
    /// macOS did not give out the tables of the firmware. Newer versions never do.
    NotGiven,
    /// macOS did give them out, but they are damaged or unusual.
    NotReadable,
    /// They were read, and nothing in them could keep this PC asleep.
    Nothing,
}

/// What the files below this folder have of the repair for sleep.
fn asleep_in(folder: &Path) -> Result<Asleep, Failure> {
    let desk = Desk::default();
    desk.open_used(folder, "", "", false)?;
    desk.asleep()
}

fn has_files(folder: &Path) -> bool {
    folder.join("EFI/OC").is_dir()
}

pub(super) fn spot(folder: &Path) -> Result<Spot, Failure> {
    find(&RealHost, folder).map_err(|error| failed(error.words().0, error.words().1))
}

fn copy_failed(error: hackbook_efi::save::SaveError) -> Failure {
    let (title, body) = error.words();
    failed(title, &body)
}

/// Whether macOS was started from this partition between two moments. Nothing if a start does not tell where it came from.
pub(super) fn started(boots: &[Boot], place: &str, from: Option<u64>, until: Option<u64>) -> Option<bool> {
    let mut then = boots.iter().filter(|boot| from.is_none_or(|from| boot.at > from) && until.is_none_or(|until| boot.at < until)).peekable();
    let unknown = then.clone().any(|boot| boot.place.is_none());
    if then.any(|boot| boot.place.as_deref() == Some(place)) { Some(true) } else { (!unknown).then_some(false) }
}

impl Home {
    fn areas(&self) -> Vec<Area> {
        disks::areas(self.programs.as_ref())
    }

    /// The stick or drive with a cable that has startup files, if it is plugged in. Of two, the one that has started this
    /// macOS. Otherwise nobody knows which one is meant, and it must not be a guess.
    fn one_stick(&self) -> Result<Option<Area>, Failure> {
        let mut sticks: Vec<Area> = self.areas().into_iter().filter(|area| area.drive.usb && area.folder.as_deref().is_some_and(has_files)).collect();
        if let Some(at) = sticks.iter().position(|area| area.started) {
            return Ok(Some(sticks.swap_remove(at)));
        }
        if sticks.len() > 1 {
            let names: Vec<_> = sticks.iter().map(|area| area.drive.name.as_str()).collect();
            return Err(failed("There are two USB sticks with startup files", &format!("Hackbook sees {}. Take out the one that you don't mean, and try again. Nothing was changed.", names.join(" and "))));
        }
        Ok(sticks.pop())
    }

    pub(super) fn stick(&self) -> Option<Area> {
        self.one_stick().ok().flatten()
    }

    /// Every start with the drive tells where its files are. That can be the drive of Windows, and not the one of macOS.
    fn last_start(&self, areas: &[Area]) -> Option<String> {
        self.known().boots.iter().rev().filter_map(|boot| boot.place.clone()).find(|place| areas.iter().any(|area| !area.drive.usb && area.uuid.eq_ignore_ascii_case(place)))
    }

    /// Nobody has to look at the drives any more: startup files are only on a stick.
    pub(super) fn only_stick(&self) -> bool {
        self.candidates().iter().find(|area| area.folder.as_deref().is_none_or(has_files)).is_some_and(|area| area.drive.usb)
    }

    /// The drive with the startup files of every day, as far as somebody can say it without a password.
    pub(super) fn drive_name(&self) -> Option<String> {
        self.candidates().into_iter().find(|area| !area.drive.usb && area.folder.as_deref().is_none_or(has_files)).map(|area| area.drive.name)
    }

    /// Whether macOS starts without the stick, whatever happens to that. Hackbook has seen the files on the drive, or a
    /// start with them.
    pub(super) fn starts_alone(&self) -> bool {
        let areas = self.areas();
        let last = self.last_start(&areas);
        areas.iter().any(|area| !area.drive.usb && match area.folder.as_deref() {
            Some(folder) => has_files(folder),
            None => last.as_deref().is_some_and(|last| area.uuid.eq_ignore_ascii_case(last)),
        })
    }

    fn folder(&self, area: &Area) -> Result<PathBuf, Failure> {
        if let Some(folder) = &area.folder {
            return Ok(folder.clone());
        }
        let _window = self.only_window()?;
        // Another program can have opened it since the last look.
        if let Some(folder) = disks::folder(self.programs.as_ref(), &area.partition) {
            return Ok(folder);
        }
        disks::open(self.programs.as_ref(), &area.partition).map_err(|denied| match denied {
            Denied::NoPassword => Failure::new(FailureKind::NoPassword, "The startup files stay closed", "macOS did not open them. Nothing was changed. You can try it again at any time."),
            Denied::Failed => failed("macOS could not open the startup files", "The password was right, but the part of the drive with these files did not open. It may be damaged, or another program is using it. Nothing was changed. A new try asks for the password again and most likely ends in the same way. Your USB stick can still start macOS."),
        })
    }

    /// Where they can be, the most likely place first.
    fn candidates(&self) -> Vec<Area> {
        let empty = self.empty.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut areas = self.areas();
        // After a start from the stick this is what the last one without it has told.
        let last = self.last_start(&areas);
        let before = |area: &Area| last.as_deref().is_some_and(|last| area.uuid.eq_ignore_ascii_case(last));
        // Nobody is asked for a password for a drive that has nothing to do with this macOS.
        areas.retain(|area| (area.folder.is_some() || area.started || area.home || before(area)) && !empty.contains(&area.partition));
        areas.sort_by_key(|area| match (area.drive.usb, area.started, area.home) {
            (false, true, _) => 0,
            (false, ..) if before(area) => 1,
            (false, _, true) => 2,
            (true, true, _) => 3,
            _ => 4,
        });
        areas
    }

    /// Whether the files can be opened without a password.
    pub fn can_open(&self) -> bool {
        self.candidates().iter().map(|area| area.folder.as_deref()).find(|folder| folder.is_none_or(has_files)).is_some_and(|folder| folder.is_some())
    }

    /// Where the files are that this macOS starts with every day. After a try from the stick these are the ones on the drive.
    pub(super) fn used(&self) -> Result<(Area, PathBuf), Failure> {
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

    /// The top of that partition, also if nobody can read the settings on it.
    pub fn folder_of_files(&self) -> Result<PathBuf, Failure> {
        self.used().map(|(_, folder)| folder)
    }

    /// Sticks with startup files that macOS has open.
    pub fn sticks(&self) -> Vec<PathBuf> {
        self.areas().into_iter().filter(|area| area.drive.usb).filter_map(|area| area.folder).filter(|folder| has_files(folder)).collect()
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
        let _ = self.change_known(|known| {
            known.copied = copied;
            known.opened = Some(Opened { drive: area.drive.name.clone(), usb: area.drive.usb, place: area.uuid.clone() });
        });
        self.see_opencore(desk);
        Ok(frame)
    }

    /// Whether the files on the desk are the ones that this macOS starts with, and not a folder from elsewhere.
    pub(super) fn has_used(&self, desk: &Desk) -> bool {
        let (Ok(efi), Some(opened)) = (desk.folder(), self.known().opened) else { return false };
        self.areas().iter().any(|area| area.uuid == opened.place && area.folder.as_deref().is_some_and(|folder| efi.starts_with(folder)))
    }

    /// Remembers the OpenCore in the files, because they can be closed before the next start. Changes that are not saved
    /// don't count.
    pub(super) fn see_opencore(&self, desk: &Desk) {
        let Ok(Some(version)) = desk.see(|editor| (!editor.is_changed()).then(|| editor.version().map(str::to_owned))) else { return };
        let _ = self.change_known(|known| known.in_files = version.map(|opencore| InFiles { opencore, at: RealHost.now() }));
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
        let started = |from, until| started(&known.boots, &opened.place, from, until);
        // Newest first.
        let copies = self.copies().list(&spot);
        // The first copy came without a change, so the files of the time before it are still the same.
        let changes: Vec<u64> = copies.iter().filter(|copy| copy.reason.as_deref() != Some(FIRST)).map(|copy| copy.made_at).collect();
        let last = changes.first().copied();
        // After a start from the stick, this macOS does not run with them.
        let elsewhere = self.last().place.is_some_and(|place| !place.eq_ignore_ascii_case(&opened.place));
        let mut list = vec![Kept { id: None, title: if elsewhere && !opened.usb { "On the drive now" } else { "In use now" }.into(), at: last, started: started(last, None) }];
        for copy in &copies {
            let before = changes.iter().copied().find(|change| *change < copy.made_at);
            let after = changes.iter().rev().copied().find(|change| *change >= copy.made_at);
            let title = match &copy.reason {
                Some(reason) => reason.clone(),
                None if copy.first => FIRST.into(),
                None => "Before a change".into(),
            };
            list.push(Kept { id: Some(copy.id.clone()), title, at: Some(copy.made_at), started: started(before, after) });
        }
        let one = self.one_stick();
        let several = one.is_err();
        let one = one.ok().flatten();
        *self.compared.lock().unwrap_or_else(PoisonError::into_inner) = Some(offered(one.as_ref()));
        let stick = one.filter(|_| !opened.usb).and_then(|area| {
            let there = find(&RealHost, area.folder.as_deref()?).ok()?;
            let started = if self.changed_since_start(&area, &there) { Some(false) } else { self.last().place.map(|_| area.started) };
            Some(Stick { same: self.copies().same(&spot, &there), started, name: area.drive.name })
        });
        Ok(Backups { drive: opened.drive, list, stick, on_stick: opened.usb, several })
    }

    /// Something was changed in the files of the stick after macOS started, so nobody knows if they work.
    fn changed_since_start(&self, stick: &Area, there: &Spot) -> bool {
        let Some(booted) = self.last().booted else { return false };
        // The first copy came without a change.
        let saved = self.copies().list(there).iter().any(|copy| copy.reason.as_deref() != Some(FIRST) && copy.made_at >= booted);
        saved || self.known().tries.values().flatten().any(|tried| tried.stick && tried.place == stick.uuid && tried.at >= booted)
    }

    /// The stick gets the files of the drive, and keeps a copy of its own ones on this PC. Its menu waits for the person, and
    /// it writes logs, because it is what helps in an emergency. A menu or full logs that the person has switched off on the
    /// drive are off on the stick too.
    pub fn update_stick(&self, desk: &Desk) -> Result<(), Failure> {
        let from = spot(&desk.folder()?)?;
        let to = self.stick_as(&self.compared)?.ok_or_else(no_stick)?;
        let to = spot(&to.folder.ok_or_else(no_stick)?)?;
        self.copies().over(&from, &to, Goal::Stick, "Before the files of the drive").map_err(copy_failed)?;
        self.forget_gone();
        Ok(())
    }

    /// A folder EFI below the folder that the person has chosen.
    pub fn export(&self, desk: &Desk, folder: &Path) -> Result<(), Failure> {
        if folder.join("EFI").exists() {
            return Err(failed("There is a folder EFI already", "Hackbook replaces nothing. Choose another folder, or make a new one."));
        }
        self.copies().export(&spot(&desk.folder()?)?, folder).map_err(copy_failed)
    }

    /// The files of the stick go on the drive, which keeps a copy of its own ones on this PC. Only files that have started
    /// this macOS. The start programs of other systems on the drive stay. Its menu does not wait for ever, and it writes no log.
    pub fn update_drive(&self) -> Result<(), Failure> {
        let stick = self.stick_as(&self.compared)?.ok_or_else(no_stick)?;
        let from = spot(stick.folder.as_deref().ok_or_else(no_stick)?)?;
        if !stick.started && self.last().place.is_some() || self.changed_since_start(&stick, &from) {
            return Err(failed("Start macOS from the stick first", "Then you know that its files work. Nothing was changed."));
        }
        let (area, folder) = self.used()?;
        if area.drive.usb {
            return Err(no_drive());
        }
        self.copies().over(&from, &spot(&folder)?, Goal::Drive, "Before the files of the stick").map_err(copy_failed)?;
        self.forget_gone();
        Ok(())
    }

    /// The files went back, or others took their place. A change that is not in them any more is no question for the person.
    /// Nobody is asked for a password for this.
    pub fn forget_gone(&self) {
        for (id, tries) in self.known().tries {
            // One that did not help stays in the list, so that nobody offers it twice.
            let gone: Vec<Try> = tries.into_iter().rev().take_while(|last| !last.failed && self.is_in_files(last) == Some(false)).collect();
            if gone.is_empty() {
                continue;
            }
            let _ = self.change_known(|known| {
                known.tries.entry(id).or_default().retain(|one| !gone.contains(one));
                known.tries.retain(|_, tries| !tries.is_empty());
            });
        }
    }

    /// Nothing if nobody can see it now.
    fn is_in_files(&self, tried: &Try) -> Option<bool> {
        let is_there = |area: &Area| if tried.place.is_empty() { area.drive.usb == tried.stick && (tried.stick || area.started || area.home) } else { area.uuid.eq_ignore_ascii_case(&tried.place) };
        let folder = self.areas().into_iter().filter(is_there).filter_map(|area| area.folder).find(|folder| has_files(folder))?;
        let desk = Desk::default();
        desk.open_used(&folder, &tried.drive, "", tried.stick).ok()?;
        if tried.change == Change::StayAsleep {
            return match desk.asleep().ok()? {
                Asleep::InUse(_) => Some(true),
                Asleep::Nothing | Asleep::Waiting(_) => Some(false),
                Asleep::Unclear => None,
            };
        }
        // Making it once more would then change nothing. Files that can't take it don't have it.
        let again = self.with_change(&folder, &tried.drive, &tried.change, None).and_then(|desk| desk.changes());
        Some(again.is_ok_and(|(changes, _)| changes.is_empty()))
    }

    /// The copy from before the last change on the stick or on the drive, and the folder of the stick.
    pub fn copy_before(&self, stick: bool) -> Option<(Option<PathBuf>, String)> {
        let folder = if stick { self.stick()?.folder? } else { self.can_open().then(|| self.folder_of_files().ok()).flatten()? };
        let copy = self.copies().list(&spot(&folder).ok()?).first()?.id.clone();
        Some((stick.then_some(folder), copy))
    }

    /// Makes one change: on the stick if it is plugged in, and else on the drive. It must be the place that the page has
    /// named, because the person has agreed only to that one.
    pub fn change(&self, id: super::repairs::Problem, change: Change) -> Result<Try, Failure> {
        let (area, folder, plan) = self.place_for(&change)?;
        if !self.put(&folder, &area.drive.name, &change, plan.as_ref())? {
            return Err(has_it(&area.drive.name));
        }
        let done = Try { change, at: RealHost.now(), stick: area.drive.usb, drive: area.drive.name, place: area.uuid, failed: false, plan };
        let _ = self.change_known(|known| known.tries.entry(id).or_default().push(done.clone()));
        Ok(done)
    }

    /// Where a change goes, and the table that it needs.
    pub(super) fn place_for(&self, change: &Change) -> Result<(Area, PathBuf, Option<AcpiPlan>), Failure> {
        // OpenCore puts the drive in front that it was started from, and that must never be a stick.
        let stick = if *change == Change::First { None } else { self.stick_as(&self.offered)? };
        let (area, folder) = match stick {
            Some(area) => (area.clone(), area.folder.ok_or_else(no_stick)?),
            None => self.used()?,
        };
        if *change == Change::First && area.drive.usb {
            return Err(no_drive());
        }
        let plan = if *change == Change::StayAsleep { Some(self.sleep_for(&folder, &area.drive.name)?) } else { None };
        Ok((area, folder, plan))
    }

    /// The stick that is plugged in, if the last page has named the same one.
    fn stick_as(&self, page: &Mutex<Option<Offered>>) -> Result<Option<Area>, Failure> {
        let stick = self.one_stick()?;
        let named = page.lock().unwrap_or_else(PoisonError::into_inner).clone();
        match named {
            Some(Some(named)) if offered(stick.as_ref()) != Some(named.clone()) => Err(failed(&format!("{} is not there any more", named.1), "Nothing was changed. The page now shows where the change would go.")),
            Some(None) if stick.is_some() => Err(failed("There is a USB stick now", "It was not there when Hackbook asked you, so nothing was changed. The page now shows where the change would go.")),
            _ => Ok(stick),
        }
    }

    /// The change that helped goes on the drive too. False if the drive has no startup files: then there is nothing more to
    /// do, because they come from the stick later, and the change with them.
    pub fn change_drive(&self, id: super::repairs::Problem) -> Result<bool, Failure> {
        if self.used()?.0.drive.usb {
            return Ok(false);
        }
        let (area, folder, change, plan) = self.last_for_drive(id)?;
        self.put(&folder, &area.drive.name, &change, plan.as_ref())?;
        Ok(true)
    }

    /// The last change that was tried, for the drive.
    pub(super) fn last_for_drive(&self, id: super::repairs::Problem) -> Result<(Area, PathBuf, Change, Option<AcpiPlan>), Failure> {
        let last = self.known().tries.get(&id).and_then(|tries| tries.last().cloned()).ok_or_else(|| failed("There is nothing to copy", "Try the repair from the stick first."))?;
        let (area, folder) = self.used()?;
        if area.drive.usb {
            return Err(no_drive());
        }
        let plan = match last.change {
            Change::StayAsleep => Some(match (asleep_in(&folder)?, last.plan.or_else(|| self.asleep_on_stick())) {
                (Asleep::Unclear, _) => return Err(by_hand(&area.drive.name)),
                (Asleep::InUse(plan), _) | (_, Some(plan)) => plan,
                _ => self.sleep_for(&folder, &area.drive.name)?,
            }),
            _ => None,
        };
        Ok((area, folder, last.change, plan))
    }

    /// Puts the files from before the last change back. False if something else was changed after it, because that must
    /// not get lost.
    pub(super) fn take_back(&self, id: super::repairs::Problem) -> Result<bool, Failure> {
        let Some(last) = self.known().tries.get(&id).and_then(|tries| tries.last().cloned()) else { return Ok(true) };
        let spot = spot(&self.place_of(&last)?)?;
        match self.copies().list(&spot).first() {
            Some(copy) if copy.reason.as_deref() == Some(last.change.reason()) => self.copies().restore(&spot, &copy.id).map_err(copy_failed).map(|()| true),
            _ => Ok(false),
        }
    }

    /// Where the files are that have this change.
    pub(super) fn place_of(&self, last: &Try) -> Result<PathBuf, Failure> {
        // An older Hackbook has not written down the partition.
        if !last.place.is_empty() {
            let area = self.areas().into_iter().find(|area| area.uuid.eq_ignore_ascii_case(&last.place));
            let area = area.ok_or_else(|| failed(&format!("{} is not there", last.drive), "The change is on it. Plug it in, and try again. Nothing was changed."))?;
            return self.folder(&area);
        }
        if last.stick { self.stick().and_then(|area| area.folder).ok_or_else(no_stick) } else { self.folder_of_files() }
    }

    fn put(&self, folder: &Path, name: &str, change: &Change, plan: Option<&AcpiPlan>) -> Result<bool, Failure> {
        self.with_change(folder, name, change, plan)?.save_plain(change.reason())
    }

    /// The files with the change, not saved yet. In a desk of their own, so that changes which wait in the editor don't get in.
    pub(super) fn with_change(&self, folder: &Path, name: &str, change: &Change, plan: Option<&AcpiPlan>) -> Result<Desk, Failure> {
        let desk = Desk::default();
        desk.open_used(folder, name, "", false)?;
        match change {
            Change::Sound { number } => desk.edit(&hackbook_efi::Edit::Sound { number: *number })?,
            // OpenCore can write itself into the list of the PC only with both.
            Change::First => [("Misc/Boot/LauncherOption", hackbook_efi::To::Text("Full".into())), ("UEFI/Quirks/RequestBootVarRouting", hackbook_efi::To::On(true))].into_iter()
                .try_for_each(|(place, to)| desk.edit(&hackbook_efi::Edit::Set { path: desk.way_to(place)?, to }))?,
            Change::StayAsleep => desk.keep_asleep(plan.ok_or_else(|| no_repair(NoRepair::NotGiven))?)?,
        }
        Ok(desk)
    }

    /// The table that keeps this PC asleep, made from its own tables.
    pub(super) fn asleep(&self) -> Result<AcpiPlan, NoRepair> {
        let tables: Vec<_> = mac::tables(self.programs.as_ref()).into_iter().map(hackbook_acpi::RawTable).collect();
        let AcpiPlan { tables, patches, .. } = hackbook_acpi::stay_asleep(&tables).map_err(|why| match why {
            NotRead::Missing => NoRepair::NotGiven,
            NotRead::Damaged => NoRepair::NotReadable,
        })?.ok_or(NoRepair::Nothing)?;
        Ok(AcpiPlan { tables, patches, ..AcpiPlan::default() })
    }

    /// The repair for these files. It waits in them since version 1.5.0, and only older ones need the tables of the PC.
    fn sleep_for(&self, folder: &Path, name: &str) -> Result<AcpiPlan, Failure> {
        match asleep_in(folder)? {
            Asleep::Waiting(plan) => Ok(plan),
            Asleep::InUse(_) => Err(has_it(name)),
            Asleep::Unclear => Err(by_hand(name)),
            Asleep::Nothing => self.asleep().map_err(no_repair),
        }
    }

    /// The same from the files on the stick, for a change that Hackbook 1.4.0 or older has made. The running macOS has the
    /// new names already, so what comes from its tables would be another change.
    fn asleep_on_stick(&self) -> Option<AcpiPlan> {
        match asleep_in(&self.stick()?.folder?).ok()? {
            Asleep::InUse(plan) => Some(plan),
            _ => None,
        }
    }

    /// Whether [`Home::change`] could keep this PC asleep now. Nobody is asked for a password for this.
    pub(super) fn can_sleep(&self, stick: Option<&Area>) -> CanSleep {
        // This macOS runs with the repair, and still something wakes the PC. Making it once more elsewhere helps nobody.
        let runs = self.areas().into_iter().filter(|area| area.started).find_map(|area| area.folder).filter(|folder| has_files(folder));
        if runs.is_some_and(|folder| matches!(asleep_in(&folder), Ok(Asleep::InUse(_)))) {
            return CanSleep::Already;
        }
        let folder = match stick {
            Some(area) => area.folder.clone(),
            None => self.can_open().then(|| self.folder_of_files().ok()).flatten(),
        };
        let without = match folder.as_deref().map(asleep_in) {
            Some(Ok(Asleep::Waiting(_))) => return CanSleep::Yes,
            Some(Ok(Asleep::InUse(_))) => return CanSleep::Already,
            Some(Ok(Asleep::Unclear)) => return CanSleep::ByHand,
            Some(_) => CanSleep::BuildAgain,
            None => CanSleep::Closed,
        };
        match self.asleep() {
            Ok(_) => CanSleep::Yes,
            Err(NoRepair::Nothing) => CanSleep::Never,
            // As long as nobody has seen the files, the repair can still be in them.
            Err(NoRepair::NotReadable) if without == CanSleep::BuildAgain => CanSleep::NotReadable,
            Err(NoRepair::NotGiven | NoRepair::NotReadable) => without,
        }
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

pub(super) fn has_it(name: &str) -> Failure {
    failed("The files have this change already", &format!("There is nothing to change on {name}. Start macOS from it and see if it helps."))
}

pub(super) fn no_drive() -> Failure {
    failed("The drive has no startup files yet", "macOS starts from the stick here. Open Start without the stick on it first.")
}

fn no_repair(why: NoRepair) -> Failure {
    match why {
        NoRepair::Nothing => failed("This PC needs another repair", "Hackbook found nothing in its hardware tables that could keep it asleep."),
        NoRepair::NotGiven => failed("This macOS does not give out what is needed", &format!("The repair is made from the hardware tables of this PC, and only Windows and Linux give them out. Build the startup files there again, on this PC and with Hackbook {WITH_REPAIR} or newer, and write them to the stick. {OWN_MENU} Then start macOS from the stick and try again. Nothing was changed.")),
        NoRepair::NotReadable => failed("Hackbook can't read the hardware tables of this PC", &format!("macOS gives them out, but they are damaged or unusual, so the repair can't be made from them. Perhaps Windows or Linux gets them whole. Then startup files that you build there with Hackbook {WITH_REPAIR} or newer have the repair in them. {OWN_MENU} Nothing was changed.")),
    }
}

/// A PC that was started through OpenCore shows changed tables, so a build refuses it.
pub(super) const OWN_MENU: &str = "To get to Windows or Linux, tap F8, F11 or F12 when the PC turns on and choose it there, not in the menu of OpenCore.";

/// The first Hackbook whose files have the repair for sleep, switched off.
pub(super) const WITH_REPAIR: &str = "1.5.0";

fn by_hand(name: &str) -> Failure {
    failed("Hackbook leaves these files as they are", &format!("On {name}, only a part of the repair for sleep is there or switched on, something else does the same, or the files can't be changed. Nothing was changed. Startup files that you build again in Windows or Linux with Hackbook {WITH_REPAIR} or newer have the whole repair. {OWN_MENU}"))
}

pub(super) fn no_stick() -> Failure {
    failed("The stick is not there", "Plug in the USB stick that starts macOS, and try again.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use hackbook_types::{AcpiPatch, GeneratedTable};

    #[test]
    fn which_files_have_started_macos() {
        let boot = |at, place: Option<&str>| Boot { at, place: place.map(str::to_owned) };
        let mut boots = vec![boot(100, Some("A")), boot(200, Some("A")), boot(300, Some("A")), boot(400, Some("B"))];
        let when = |boots: &[Boot], from, until| started(boots, "A", from, until);
        assert_eq!([(None, Some(150)), (Some(150), Some(250)), (Some(250), None)].map(|(from, until)| when(&boots, from, until)), [Some(true); 3]);
        assert_eq!([(Some(300), None), (Some(210), Some(290))].map(|(from, until)| when(&boots, from, until)), [Some(false); 2]);
        assert_eq!(when(&[], None, None), Some(false));
        // OpenCore did not tell where this one came from, so nobody says that the files were never used.
        boots.push(boot(500, None));
        assert_eq!((when(&boots, Some(300), None), when(&boots, Some(300), Some(450)), when(&boots, Some(250), None)), (None, Some(false), Some(true)));
    }

    /// An answer that is saved now is read by a later Hackbook too.
    #[test]
    fn a_try_is_kept_as_words() {
        let tried = Try { change: Change::Sound { number: 11 }, at: 5, stick: true, drive: "SanDisk Ultra".into(), place: String::new(), failed: false, plan: None };
        let text = serde_json::to_string(&tried).unwrap();
        assert_eq!(text, r#"{"is":"sound","number":11,"at":5,"stick":true,"drive":"SanDisk Ultra"}"#);
        assert_eq!(serde_json::from_str::<Try>(&text).unwrap(), tried);
        let table = GeneratedTable { file_name: "SSDT-PRW.aml".parse().unwrap(), comment: "x".into(), bytes: vec![1, 2].into() };
        let plan = AcpiPlan { tables: vec![table], patches: vec![AcpiPatch { find: vec![3].into(), count: 1, ..AcpiPatch::default() }], ..AcpiPlan::default() };
        let tried = Try { change: Change::StayAsleep, place: "69A8AF57".into(), failed: true, plan: Some(plan), ..tried };
        assert_eq!(serde_json::from_str::<Try>(&serde_json::to_string(&tried).unwrap()).unwrap(), tried);
    }
}
