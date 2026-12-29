//! A newer OpenCore for the files that are open: downloaded, put in, checked by OpenCore's own program and saved.

use super::*;
use crate::{logs, why};
use hackbook_efi::START_FILE;

/// Where the files are, because an update is not the same everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Where {
    /// Hackbook made them and keeps them on this computer.
    Own,
    Stick,
    /// macOS may start from them every day.
    Drive,
    /// Somewhere on this computer. Nobody knows if a PC starts from it.
    Folder,
}

pub(super) fn place_of(open: &Open) -> Where {
    match &open.own {
        _ if open.used.as_ref().is_some_and(|(_, stick)| *stick) => Where::Stick,
        _ if open.used.is_some() => Where::Drive,
        Some(_) => Where::Own,
        None if why::is_outside(&open.editor.spot.efi) => Where::Stick,
        None if logs::places().iter().any(|drive| open.editor.spot.efi.starts_with(hackbook_host::real_place(drive))) => Where::Drive,
        None => Where::Folder,
    }
}

/// After the update.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Updated {
    pub from: String,
    pub to: String,
    pub place: Where,
    /// SanDisk Ultra
    pub drive: String,
    /// Nothing if OpenCore's check found something. Then the changes wait in the editor, and the person decides.
    pub saved: Option<Saved>,
    /// The version from before, for going back.
    pub before: Option<String>,
    pub steps: Vec<why::Step>,
    /// How to start from the drive.
    pub restart: String,
    /// Drivers from the old OpenCore that Hackbook could not update.
    pub left: Vec<String>,
}

/// The programs of OpenCore from its download.
pub(super) fn programs(part: &Unpacked) -> Result<Vec<NewFile>, Failure> {
    let wanted = |name: &str| [OPENCORE_FILE, START_FILE].contains(&name) || OWN_DRIVERS.contains(&name);
    part.files.entries().iter().filter(|entry| wanted(entry.path.as_str())).map(|entry| {
        let bytes = RealHost.read(&part.folder.join(entry.path.as_str()), entry.size + 1).map_err(|_| failure("OpenCore can't be used", "Hackbook could not read the download. Nothing was changed."))?;
        Ok(NewFile { path: entry.path.to_string(), bytes })
    }).collect()
}

impl Desk {
    /// Puts the newest OpenCore into the files that are open, and newer drivers with it. Nothing is saved yet.
    pub fn update_opencore(&self) -> Result<(), Failure> {
        let (number, steps, newer) = self.with(|open| {
            let newer = open.editor.newer().ok_or_else(|| failure("There is no newer OpenCore for these files", "They have the newest one that Hackbook knows, or a special one."))?;
            Ok((open.number, open.editor.steps(), newer))
        })?;
        let id: ComponentId = variant(newer.logs).parse().map_err(|_| not_open())?;
        let done = self.getting(|cancel| {
            let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
            unpacked(&folders()?, std::slice::from_ref(&id), cancel, |_, parts| {
                let files = programs(parts.first().ok_or_else(not_open)?)?;
                self.with(|open| {
                    if cancel.is_cancelled() || open.number != number {
                        return Err(Failure::new(FailureKind::Stopped, "Stopped", "Nothing was changed."));
                    }
                    open.editor.update_opencore(files).map_err(refused)
                })
            })
        }).and_then(|()| if self.with(|open| Ok(open.editor.updates().is_empty()))? { Ok(()) } else { self.update_drivers(None) });
        if done.is_err() {
            // OpenCore without its newer drivers, or the other way round, is not what the person wanted.
            let _ = self.with(|open| {
                if open.number == number {
                    open.editor.back_to(steps);
                }
                Ok(())
            });
        }
        done
    }

    /// The same, and then saved, if OpenCore's own check has nothing against it.
    pub fn renew(&self) -> Result<(Updated, Option<PathBuf>), Failure> {
        let (newer, place, efi, used) = self.with(|open| {
            if open.editor.is_changed() {
                return Err(failure("Save your changes first", "There are changes in these files that are not saved yet. Save them or undo them, and then update OpenCore."));
            }
            Ok((open.editor.newer(), place_of(open), open.editor.spot.efi.clone(), open.used.clone()))
        })?;
        let old = self.id();
        self.update_opencore()?;
        let newer = newer.ok_or_else(not_open)?;
        let review = self.review()?;
        let folder = efi.parent().unwrap_or(&efi);
        let drive = used.as_ref().map(|(name, _)| name.clone()).unwrap_or_else(|| why::name_of(folder));
        let (mut steps, restart) = if place == Where::Folder { why::copy_update() } else { why::try_update(folder, &drive, place == Where::Stick) };
        if let (Some(_), Where::Drive) = (&used, place) {
            if let Some(last) = steps.last_mut() {
                last.detail = "Then open Hackbook and choose Backups. It goes back to the version from before.".into();
            }
            // Otherwise the stick stays behind for ever, and one day it is too old for the macOS on the drive.
            steps.insert(2, why::Step { title: "If all is well, update the stick too".into(), detail: "After a day or two, open Backups with the stick plugged in and choose Update the Stick.".into() });
        }
        let mut updated = Updated { from: newer.from, to: newer.to, place, drive, saved: None, before: None, steps, restart, left: newer.left };
        if !review.stops.is_empty() || matches!(review.check, Check::Problems { .. }) {
            return Ok((updated, None));
        }
        let (saved, folder) = self.save(&review.mark)?;
        updated.saved = Some(saved);
        updated.before = old.or_else(|| self.versions().ok()?.first().map(|version| version.id.clone()));
        Ok((updated, folder))
    }
}
