//! Replacing the startup files on a stick that we made, without erasing it (07, 7.7).
//!
//! Only the folder `EFI`, the guide and our programs for macOS change. The old folder is moved aside and removed only
//! after the new one was read back from the stick, and the marker always says how far it came.
//! The guide names the drive to erase, so a stick is never complete with the guide of before.

use std::collections::BTreeMap;
use std::fs;
use std::io;

use hackbook_build::{COPY_FILE, FOR_MACOS};
use hackbook_types::{RelPath, Sha256Hash};
use sha2::{Digest, Sha256};

use crate::contents::has_only_ours;
use crate::drive::{free_bytes, Volume};
use crate::error::{Problem, StickState, UsbError};
use crate::load::{bytes, open_plain, pieces, space, Load, StickFile, GUIDE};
use crate::make::{Made, MadeWhat};
use crate::marker::{efi_hash, tree_hash, Marker, MarkerState, Update};
use crate::progress::{Run, Step, StickEvent, Stop};
use crate::sticks::{Confirmed, Sticks, Task};
use crate::write::{files_below, Stick};

const EFI: &str = "EFI";
const NEW: &str = "EFI.new";
const OLD: &str = "EFI.old";
const GUIDE_NEW: &str = "START HERE.new";
/// The same for the programs, after their full name.
const PROGRAM_NEW: &str = ".new";
const BACKUP: &str = "EFI.backup-";
/// Must stay free beside the new files.
const FREE_RESERVE: u64 = 64 << 20;
const BACKUP_TRIES: u32 = 100;

impl Sticks {
    /// Replaces the startup files. `load` has to be for the same macOS as the stick, because
    /// Apple's files on it stay.
    pub fn update(
        &self,
        confirmed: Confirmed,
        load: &Load<'_>,
        stop: &Stop,
        listener: &dyn Fn(&StickEvent),
    ) -> Result<Made, UsbError> {
        let _working = self.start_work()?;
        self.accept(&confirmed, Task::Update)?;
        let marker = confirmed.marker.clone().filter(|marker| marker.release == load.info().release);
        let marker = marker.ok_or(Problem::CannotUpdate)?;
        let run = Run { stop, listener };
        let mut state = StickState::NothingChanged;
        self.replace(&confirmed, &marker, load, &run, &mut state).map_err(|problem| UsbError { problem, state })
    }

    /// After an interrupted update: keeps the new startup files if they are complete, and
    /// otherwise brings the old ones back.
    pub fn repair(&self, confirmed: Confirmed, stop: &Stop, listener: &dyn Fn(&StickEvent)) -> Result<Made, UsbError> {
        let _working = self.start_work()?;
        self.accept(&confirmed, Task::Repair)?;
        let marker = confirmed.marker.clone().ok_or(Problem::CannotUpdate)?;
        let run = Run { stop, listener };
        let repair = || {
            let watch = run.step(Step::CheckStick, None, |_| self.free_stick(&confirmed, 0))?;
            let _awake = self.drives.keep_awake();
            let mut stick = self.stick(&confirmed, &*watch, only_volume(&confirmed, &marker, self)?);
            let (what, kept_old) = run.step(Step::CheckCopy, None, |_| repair(&mut stick, &marker, false))?;
            let released = run.step(Step::Finish, None, |_| Ok(self.finish(&mut stick, &confirmed, marker.area.is_some())))?;
            Ok(Made { what, released, kept_old })
        };
        repair().map_err(|problem| UsbError { problem, state: StickState::HalfUpdated })
    }

    fn replace(
        &self,
        confirmed: &Confirmed,
        marker: &Marker,
        load: &Load<'_>,
        run: &Run<'_>,
        state: &mut StickState,
    ) -> Result<Made, Problem> {
        run.step(Step::CheckFiles, Some(load.bytes()), |counter| load.check(counter))?;
        let watch = run.step(Step::CheckStick, None, |_| self.free_stick(confirmed, 0))?;
        let _awake = self.drives.keep_awake();
        let mut stick = self.stick(confirmed, &*watch, only_volume(confirmed, marker, self)?);
        let files: Vec<&StickFile> = load.files.iter().filter(|file| file.is_efi()).collect();
        let guide = load.files.iter().find(|file| file.is_guide()).ok_or(Problem::FilesDoNotFit)?;
        let programs: Vec<&StickFile> = load.files.iter().filter(|file| FOR_MACOS.contains(&file.path.as_str())).collect();

        let begun = begin(&mut stick, marker, load, &files, guide, &programs, state);
        let result = begun.and_then(|updating| {
            let done = exchange(&mut stick, &updating, &files, guide, &programs, run);
            if done.is_err() {
                // Bring the old files back at once. If that works, nothing has changed.
                match repair(&mut stick, &updating, true) {
                    Ok((MadeWhat::RepairedOld, _)) => *state = StickState::NothingChanged,
                    // Everything new was there already.
                    Ok((_, kept)) => return Ok(kept),
                    Err(_) => {}
                }
            }
            done
        });
        if result.is_err() {
            let _ = stick.unmount();
        }
        let kept_old = result?;
        let released = run.step(Step::Finish, None, |_| Ok(self.finish(&mut stick, confirmed, marker.area.is_some())))?;
        Ok(Made { what: MadeWhat::Updated, released, kept_old })
    }
}

/// The name and the id of the volume with the startup files. The marker belongs to it.
fn only_volume(confirmed: &Confirmed, marker: &Marker, sticks: &Sticks) -> Result<(String, String), Problem> {
    let drive = sticks.recheck(confirmed, 0)?;
    let is_it = |volume: &&Volume| volume.kind == "vfat" && volume.part.as_ref().is_some_and(|part| part.uuid == marker.partition);
    let volume = drive.volumes.iter().find(is_it).filter(|volume| has_only_ours(&drive.volumes, volume, marker));
    volume.map(|volume| (volume.object.clone(), marker.partition.clone())).ok_or(Problem::CannotUpdate)
}

/// Looks at the stick, and writes down in the marker what is going to happen.
fn begin(
    stick: &mut Stick<'_>,
    marker: &Marker,
    load: &Load<'_>,
    files: &[&StickFile],
    guide: &StickFile,
    programs: &[&StickFile],
    state: &mut StickState,
) -> Result<Marker, Problem> {
    stick.mount(false)?;
    // Somebody else's folders with these names are not ours to remove.
    if !has(stick, EFI)? || has(stick, NEW)? || has(stick, OLD)? || has(stick, GUIDE)? || is_there(stick, GUIDE_NEW) {
        return Err(Problem::CannotUpdate);
    }
    for program in FOR_MACOS {
        if has(stick, program)? || is_there(stick, &format!("{program}{PROGRAM_NEW}")) {
            return Err(Problem::CannotUpdate);
        }
    }
    let needed = space(files.iter().chain(programs).copied().chain([guide])).saturating_add(FREE_RESERVE);
    if free_bytes(stick.root()?).is_none_or(|free| free < needed) {
        return Err(Problem::NoRoom);
    }
    let update = Update {
        before: hash_of(stick, EFI)?,
        after: efi_hash(&load.files),
        guide: Some(guide.sha256),
        programs: Some(programs.iter().map(|program| (program.path.as_str().to_owned(), program.sha256)).collect()),
        build_id: load.info().id.clone(),
        app_version: load.info().app_version.clone(),
    };
    let updating = Marker { state: MarkerState::Updating, update: Some(update), ..marker.clone() };
    *state = StickState::HalfUpdated;
    if let Err(problem) = stick.write_marker(&updating) {
        if stick.has_marker(marker).is_ok() {
            *state = StickState::NothingChanged;
        }
        return Err(problem);
    }
    stick.flush()?;
    Ok(updating)
}

/// Writes and checks the new folder, and changes places. Gives the name of the backup.
fn exchange(
    stick: &mut Stick<'_>,
    updating: &Marker,
    files: &[&StickFile],
    guide: &StickFile,
    programs: &[&StickFile],
    run: &Run<'_>,
) -> Result<Option<String>, Problem> {
    let new: Vec<(RelPath, &StickFile)> = files
        .iter()
        .map(|file| {
            let path = file.path.as_str().strip_prefix(EFI).unwrap_or_default();
            Ok((format!("{NEW}{path}").parse().map_err(|_| Problem::FilesDoNotFit)?, *file))
        })
        .collect::<Result<_, Problem>>()?;
    let guide_new: RelPath = GUIDE_NEW.parse().map_err(|_| Problem::FilesDoNotFit)?;
    let programs_new: Vec<(RelPath, &StickFile)> = programs
        .iter()
        .map(|program| Ok((format!("{}{PROGRAM_NEW}", program.path.as_str()).parse().map_err(|_| Problem::FilesDoNotFit)?, *program)))
        .collect::<Result<_, Problem>>()?;
    let total = Some(bytes(files.iter().copied().chain([guide]).chain(programs.iter().copied())));
    run.step(Step::CopyStartup, total, |counter| {
        new.iter().try_for_each(|(path, file)| stick.write(file, path, counter))?;
        stick.write(guide, &guide_new, counter)?;
        programs_new.iter().try_for_each(|(path, program)| stick.write(program, path, counter))?;
        stick.flush()
    })?;
    run.step(Step::CheckCopy, total, |counter| {
        stick.verify(NEW, &new, counter)?;
        if file_hash(stick, GUIDE_NEW)? != Some(guide.sha256) {
            return Err(Problem::Verify);
        }
        counter.add(guide.size, GUIDE)?;
        for (path, program) in &programs_new {
            if file_hash(stick, path.as_str())? != Some(program.sha256) {
                return Err(Problem::Verify);
            }
            counter.add(program.size, program.path.as_str())?;
        }
        counter.check()?;
        stick.mount(false)?;
        rename(stick, EFI, OLD)?;
        if let Err(problem) = rename(stick, NEW, EFI) {
            let _ = rename(stick, OLD, EFI);
            return Err(problem);
        }
        stick.flush()?;
        let update = updating.update.as_ref().ok_or(Problem::CannotUpdate)?;
        complete_new(stick, updating, update)
    })
}

/// The new folder has its name. Looks at it on the stick once more, and only then says in
/// the marker that everything is fine and lets go of the old one.
fn complete_new(stick: &mut Stick<'_>, updating: &Marker, update: &Update) -> Result<Option<String>, Problem> {
    stick.mount(true)?;
    if hash_of(stick, EFI)? != update.after {
        return Err(Problem::Verify);
    }
    stick.mount(false)?;
    // Before the marker: once it says "complete", nobody remembers the old folder.
    let kept = if has(stick, OLD)? {
        // Only if it is exactly what we wrote. A person may have changed something in it.
        if update.before == updating.efi_hash && hash_of(stick, OLD)? == updating.efi_hash {
            remove_folder(stick, OLD)?;
            None
        } else {
            Some(keep(stick)?)
        }
    } else {
        None
    };
    // Only here with the same startup files as before, if the exchange of the folders was cut short.
    if has(stick, NEW)? {
        remove_folder(stick, NEW)?;
    }
    if let Some(wanted) = update.guide {
        settle_guide(stick, wanted)?;
    }
    if let Some(wanted) = &update.programs {
        settle_programs(stick, wanted)?;
    }
    let complete = Marker {
        state: MarkerState::Complete,
        build_id: update.build_id.clone(),
        app_version: update.app_version.clone(),
        efi_hash: update.after,
        update: None,
        ..updating.clone()
    };
    stick.write_marker(&complete)?;
    stick.flush()?;
    Ok(kept)
}

/// The new guide takes the place of the old one. If it is lost, the old one goes all the same:
/// no guide is better than one that names the wrong drive.
fn settle_guide(stick: &Stick<'_>, wanted: Sha256Hash) -> Result<(), Problem> {
    if file_hash(stick, GUIDE)? != Some(wanted) {
        remove_file(stick, GUIDE)?;
        if file_hash(stick, GUIDE_NEW)? == Some(wanted) {
            rename(stick, GUIDE_NEW, GUIDE)?;
        }
    }
    remove_file(stick, GUIDE_NEW)
}

/// The new programs and the new list take the places of the old ones. Without a new one, an old one goes away, because it
/// is about other files. Only the program that copies works with any startup files, so it stays.
fn settle_programs(stick: &Stick<'_>, wanted: &BTreeMap<String, Sha256Hash>) -> Result<(), Problem> {
    for name in FOR_MACOS {
        let new = format!("{name}{PROGRAM_NEW}");
        match wanted.get(name) {
            Some(hash) if file_hash(stick, name)? != Some(*hash) && file_hash(stick, &new)? == Some(*hash) => {
                remove_file(stick, name)?;
                rename(stick, &new, name)?;
            }
            None if name != COPY_FILE => remove_file(stick, name)?,
            _ => {}
        }
        remove_file(stick, &new)?;
    }
    Ok(())
}

/// `back`: the update was stopped a moment ago, so the old files are wanted if they are still there.
fn repair(stick: &mut Stick<'_>, updating: &Marker, back: bool) -> Result<(MadeWhat, Option<String>), Problem> {
    let update = updating.update.clone().ok_or(Problem::CannotUpdate)?;
    stick.mount(true)?;
    // With the same startup files as before, only the guide tells the new state from the old one.
    let guide_is_new = |name| Ok::<_, Problem>(update.guide.is_some() && file_hash(stick, name)? == update.guide);
    let new = is(stick, EFI, update.after)?
        && (update.after != update.before || guide_is_new(GUIDE)? || (!back && guide_is_new(GUIDE_NEW)?));
    if new {
        return Ok((MadeWhat::RepairedNew, complete_new(stick, updating, &update)?));
    }
    let moved = !has(stick, EFI)? && is(stick, OLD, update.before)?;
    if !moved && !is(stick, EFI, update.before)? {
        return Err(Problem::CannotUpdate);
    }
    stick.mount(false)?;
    if moved {
        rename(stick, OLD, EFI)?;
    }
    if has(stick, NEW)? {
        remove_folder(stick, NEW)?;
    }
    if is(stick, OLD, update.before)? {
        remove_folder(stick, OLD)?;
    }
    if update.guide.is_some() {
        remove_file(stick, GUIDE_NEW)?;
    }
    if update.programs.is_some() {
        FOR_MACOS.into_iter().try_for_each(|name| remove_file(stick, &format!("{name}{PROGRAM_NEW}")))?;
    }
    stick.write_marker(&Marker { state: MarkerState::Complete, update: None, ..updating.clone() })?;
    stick.flush()?;
    Ok((MadeWhat::RepairedOld, None))
}

/// The folder is there and holds exactly these files.
fn is(stick: &Stick<'_>, folder: &str, hash: Sha256Hash) -> Result<bool, Problem> {
    Ok(has(stick, folder)? && hash_of(stick, folder)? == hash)
}

fn has(stick: &Stick<'_>, folder: &str) -> Result<bool, Problem> {
    match fs::symlink_metadata(stick.root()?.join(folder)) {
        Ok(data) => Ok(data.is_dir()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(stick.reason(Problem::Write)),
    }
}

fn rename(stick: &Stick<'_>, from: &str, to: &str) -> Result<(), Problem> {
    stick.check()?;
    let root = stick.root()?;
    // An empty folder with the new name would be lost otherwise.
    if has(stick, to)? {
        return Err(Problem::CannotUpdate);
    }
    fs::rename(root.join(from), root.join(to)).map_err(|_| stick.reason(Problem::Write))
}

/// Only for [`NEW`] and [`OLD`], which hold nothing but files that we wrote.
fn remove_folder(stick: &Stick<'_>, folder: &'static str) -> Result<(), Problem> {
    stick.check()?;
    fs::remove_dir_all(stick.root()?.join(folder)).map_err(|_| stick.reason(Problem::Write))
}

/// Only for the guide and the program, which we wrote, and only while the marker says that it is replaced.
fn remove_file(stick: &Stick<'_>, name: &str) -> Result<(), Problem> {
    stick.check()?;
    stick.remove_file(&name.parse().map_err(|_| Problem::Write)?)
}

fn is_there(stick: &Stick<'_>, name: &str) -> bool {
    stick.root().is_ok_and(|root| !matches!(fs::symlink_metadata(root.join(name)), Err(error) if error.kind() == io::ErrorKind::NotFound))
}

/// `None` if there is no such file.
fn file_hash(stick: &Stick<'_>, name: &str) -> Result<Option<Sha256Hash>, Problem> {
    if !is_there(stick, name) {
        return Ok(None);
    }
    let mut hasher = Sha256::new();
    let source = open_plain(&stick.root()?.join(name)).map_err(|_| stick.reason(Problem::Verify))?;
    pieces(source, |piece| {
        hasher.update(piece);
        Ok(())
    })
    .map_err(|_| stick.reason(Problem::Verify))?;
    Ok(Some(Sha256Hash(hasher.finalize().into())))
}

/// Gives the old folder a name that is free.
fn keep(stick: &Stick<'_>) -> Result<String, Problem> {
    for number in 1..=BACKUP_TRIES {
        let name = format!("{BACKUP}{number}");
        if fs::symlink_metadata(stick.root()?.join(&name)).is_err() {
            rename(stick, OLD, &name)?;
            return Ok(name);
        }
    }
    Err(Problem::NoRoom)
}

/// The hash of a folder on the stick, as if its name were `EFI`.
fn hash_of(stick: &Stick<'_>, folder: &str) -> Result<Sha256Hash, Problem> {
    let failed = || stick.reason(Problem::Verify);
    let mut files = Vec::new();
    for (path, at) in files_below(stick.root()?, folder).map_err(|_| failed())? {
        let mut hasher = Sha256::new();
        let mut size = 0_u64;
        let source = open_plain(&at).map_err(|_| failed())?;
        pieces(source, |piece| {
            hasher.update(piece);
            size = size.saturating_add(crate::load::length(piece));
            Ok(())
        })
        .map_err(|_| failed())?;
        let path = format!("{EFI}{}", path.strip_prefix(folder).unwrap_or_default());
        files.push((path, size, Sha256Hash(hasher.finalize().into())));
    }
    Ok(tree_hash(files.into_iter()))
}
