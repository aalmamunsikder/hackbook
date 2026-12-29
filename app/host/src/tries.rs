//! What belongs to the last finished files for a PC and a macOS, for the next time. It is beside
//! the identities, because it belongs to the same PCs. No file here has a serial number, a path
//! or the name of a person in it.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use hackbook_build::{BuildFolder, FinishedBuild, Host, RealHost};
use hackbook_types::{Drive, MacRelease};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::identity::UNFINISHED;
use crate::{IdentityStore, PcKey, StoreError};

const FORMAT: u32 = 1;
const FILE_MAX: u64 = 4 << 10;
const FILES_MAX: u64 = 1 << 20;

/// Only the names of the alternatives.
#[derive(Serialize, Deserialize)]
struct Saved {
    format: u32,
    tries: Vec<String>,
}

/// What to know about finished files after a restart. `A` is the advice of the app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastFiles<A> {
    /// `BuildInfo::id`. Where the folder is, is not saved.
    pub build: String,
    /// The drive that they were made for: see [`drive_mark`].
    pub drive: String,
    pub advice: A,
    /// The USB ports in them are what the person had tried or chosen. Files from before 1.5.0 don't tell it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_ports: bool,
}

#[derive(Serialize, Deserialize)]
struct SavedFiles<F> {
    format: u32,
    files: F,
}

#[derive(Deserialize)]
struct Format {
    format: u32,
}

fn saved_in<F: DeserializeOwned>(file: &Path) -> Option<F> {
    let bytes = RealHost.read(file, FILES_MAX).ok()?;
    // The number comes first, because another version may have other fields.
    let Format { format } = serde_json::from_slice(&bytes).ok()?;
    let saved: SavedFiles<F> = (format == FORMAT).then(|| serde_json::from_slice(&bytes).ok())??;
    Some(saved.files)
}

fn short_hash(parts: &[String]) -> String {
    Sha256::digest(parts.join("\n")).iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

/// Recognises a drive of this PC without its name, place or serial number: a mark with its place in the PC, a dot, and one
/// without. Hackbook up to 1.5.0 has written only the first one.
pub fn drive_mark(drive: &Drive) -> String {
    let [key, model, bytes] = [drive.key.as_str().to_owned(), drive.model.clone(), format!("{:?}", drive.bytes)];
    format!("{}.{}", short_hash(&[key, model.clone(), bytes.clone()]), short_hash(&[model, bytes]))
}

/// The drive that has this mark. After RAID or Intel VMD was turned off in the BIOS, as Hackbook itself asks for, every drive
/// has another place. Then it is the only one of this kind and size, or nobody knows.
pub fn drive_with<'a>(drives: &'a [Drive], mark: &str) -> Option<&'a Drive> {
    let (exact, alike) = mark.split_once('.').map_or((mark, None), |(exact, alike)| (exact, Some(alike)));
    let of = |drive: &Drive| drive_mark(drive).split_once('.').map(|(exact, alike)| (exact.to_owned(), alike.to_owned())).unwrap_or_default();
    drives.iter().find(|drive| of(drive).0 == exact).or_else(|| {
        // Without a size, two different drives can look the same.
        let mut same = drives.iter().filter(|drive| drive.bytes.is_some() && Some(of(drive).1.as_str()) == alike);
        same.next().filter(|_| same.next().is_none())
    })
}

impl IdentityStore {
    fn tries_file(&self, pc: &PcKey, release: MacRelease) -> PathBuf {
        self.folder.join(format!("{}-{release:?}.tries", pc.0))
    }

    fn last_file(&self, pc: &PcKey, release: MacRelease) -> PathBuf {
        self.folder.join(format!("{}-{release:?}.last", pc.0))
    }

    /// Whole or not at all. An older file is replaced.
    fn write_whole(&self, file: &Path, saved: &impl Serialize) -> Result<(), StoreError> {
        let _lock = self.lock()?;
        let new = self.folder.join(format!("{UNFINISHED}last"));
        let bytes = serde_json::to_vec(saved).map_err(|_| StoreError::Disk(ErrorKind::Other))?;
        let saved = RealHost
            .write_new(&new, &bytes)
            .and_then(|()| fs::rename(&new, file))
            .and_then(|()| RealHost.sync_folder(&self.folder));
        if saved.is_err() {
            let _ = fs::remove_file(&new);
        }
        Ok(saved?)
    }

    fn ports_file(&self, pc: &PcKey) -> PathBuf {
        self.folder.join(format!("{}.ports", pc.0))
    }

    /// The result of the check of the USB ports. It is the same for every macOS.
    pub fn remember_ports<P: Serialize>(&self, pc: &PcKey, ports: &P) -> Result<(), StoreError> {
        self.write_whole(&self.ports_file(pc), &SavedFiles { format: FORMAT, files: ports })
    }

    /// What nobody can read counts as not there: the person checks the ports again.
    pub fn ports<P: DeserializeOwned>(&self, pc: &PcKey) -> Option<P> {
        saved_in(&self.ports_file(pc))
    }

    fn sockets_file(&self, pc: &PcKey) -> PathBuf {
        self.folder.join(format!("{}.sockets", pc.0))
    }

    /// The USB sockets that were ever in use on this PC. Hackbook sees them while its window is open.
    pub fn remember_sockets<P: Serialize>(&self, pc: &PcKey, sockets: &P) -> Result<(), StoreError> {
        self.write_whole(&self.sockets_file(pc), &SavedFiles { format: FORMAT, files: sockets })
    }

    pub fn sockets<P: DeserializeOwned>(&self, pc: &PcKey) -> Option<P> {
        saved_in(&self.sockets_file(pc))
    }

    /// True if there was a result.
    pub fn forget_ports(&self, pc: &PcKey) -> Result<bool, StoreError> {
        match fs::remove_file(self.ports_file(pc)) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(StoreError::Disk(error.kind())),
        }
    }

    fn after_file(&self, pc: &PcKey, release: MacRelease) -> PathBuf {
        self.folder.join(format!("{}-{release:?}.after", pc.0))
    }

    /// What the person has said about each part of the finished macOS.
    pub fn remember_after<A: Serialize>(&self, pc: &PcKey, release: MacRelease, answers: &A) -> Result<(), StoreError> {
        self.write_whole(&self.after_file(pc, release), &SavedFiles { format: FORMAT, files: answers })
    }

    /// What nobody can read counts as not there: the person tries the parts again.
    pub fn after<A: DeserializeOwned>(&self, pc: &PcKey, release: MacRelease) -> Option<A> {
        saved_in(&self.after_file(pc, release))
    }

    /// What is known about the last files, without a look at the files themselves.
    pub fn about_last_files<A: DeserializeOwned>(&self, pc: &PcKey, release: MacRelease) -> Option<LastFiles<A>> {
        saved_in(&self.last_file(pc, release))
    }

    fn starts_file(&self) -> PathBuf {
        self.folder.join("starts.json")
    }

    /// The last installer drive and what was changed on it. One for this computer, because the
    /// app asks about it before it has checked the PC.
    pub fn remember_starts<S: Serialize>(&self, starts: &S) -> Result<(), StoreError> {
        self.write_whole(&self.starts_file(), &SavedFiles { format: FORMAT, files: starts })
    }

    /// What nobody can read counts as not there: then the app does not ask how it went.
    pub fn starts<S: DeserializeOwned>(&self) -> Option<S> {
        saved_in(&self.starts_file())
    }

    /// Call it only after a build that finished.
    pub fn remember_tries(&self, pc: &PcKey, release: MacRelease, tries: &[String]) -> Result<(), StoreError> {
        self.write_whole(&self.tries_file(pc, release), &Saved { format: FORMAT, tries: tries.to_vec() })
    }

    /// Call it only after a build that finished. The files of before are not named any more, but
    /// their folder stays.
    pub fn remember_files<A: Serialize>(&self, pc: &PcKey, release: MacRelease, files: &LastFiles<A>) -> Result<(), StoreError> {
        self.write_whole(&self.last_file(pc, release), &SavedFiles { format: FORMAT, files })
    }

    /// A person has changed finished files, so there is a new folder. Every PC that had the old
    /// one gets the new one. True if there was one.
    pub fn follow_edit(&self, old: &str, new: &str) -> Result<bool, StoreError> {
        let mut found = false;
        for (name, _) in RealHost.list(&self.folder)? {
            if !name.to_str().is_some_and(|name| name.ends_with(".last") && !name.starts_with('.')) {
                continue;
            }
            let file = self.folder.join(name);
            // What nobody can read, or what another version has written, stays.
            let Ok(bytes) = RealHost.read(&file, FILES_MAX) else { continue };
            let Ok(mut saved) = serde_json::from_slice::<serde_json::Value>(&bytes) else { continue };
            let Some(build) = saved.pointer_mut("/files/build").filter(|build| build.as_str() == Some(old)) else { continue };
            *build = new.into();
            self.write_whole(&file, &saved)?;
            found = true;
        }
        Ok(found)
    }

    /// The finished files that belong to a PC and a macOS now: their `BuildInfo::id`.
    pub fn in_use(&self) -> Vec<String> {
        let names = RealHost.list(&self.folder).unwrap_or_default();
        let last = names.into_iter().filter(|(name, _)| name.to_str().is_some_and(|name| name.ends_with(".last") && !name.starts_with('.')));
        last.filter_map(|(name, _)| {
            let bytes = RealHost.read(&self.folder.join(name), FILES_MAX).ok()?;
            let saved: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
            Some(saved.pointer("/files/build")?.as_str()?.to_owned())
        }).collect()
    }

    /// The newest finished files for this PC whose folder is still there and unchanged. It reads
    /// every file of them. What nobody can read counts as not there: the person makes new files.
    pub fn last_files<A: DeserializeOwned>(&self, pc: &PcKey, builds: &BuildFolder<'_>) -> Option<(FinishedBuild, LastFiles<A>)> {
        self.newest(pc, builds, &MacRelease::ALL)
    }

    /// The same for one macOS, before its files are shown again. `None` also means that the person
    /// has deleted the folder or changed something in it.
    pub fn last_files_of<A: DeserializeOwned>(&self, pc: &PcKey, release: MacRelease, builds: &BuildFolder<'_>) -> Option<(FinishedBuild, LastFiles<A>)> {
        self.newest(pc, builds, &[release])
    }

    fn newest<A: DeserializeOwned>(&self, pc: &PcKey, builds: &BuildFolder<'_>, releases: &[MacRelease]) -> Option<(FinishedBuild, LastFiles<A>)> {
        let finished = builds.finished().ok()?;
        let read = |release: MacRelease| {
            let last: LastFiles<A> = self.about_last_files(pc, release)?;
            let build = finished.iter().find(|build| build.info.id == last.build && build.info.release == release)?;
            Some((build.clone(), last))
        };
        let mut found: Vec<_> = releases.iter().copied().filter_map(read).collect();
        found.sort_by_key(|(build, _)| std::cmp::Reverse(build.info.made_at));
        found.into_iter().find(|(build, _)| builds.verify(build).is_ok())
    }

    /// Empty if there were no files for this PC and macOS yet, or none that used an alternative.
    pub fn tries(&self, pc: &PcKey, release: MacRelease) -> Result<Vec<String>, StoreError> {
        let bytes = match RealHost.read(&self.tries_file(pc, release), FILE_MAX) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            other => other?,
        };
        let saved: Saved = serde_json::from_slice(&bytes).map_err(|_| StoreError::Damaged)?;
        match saved.format {
            FORMAT => Ok(saved.tries),
            newer if newer > FORMAT => Err(StoreError::FromNewerApp),
            _ => Err(StoreError::Damaged),
        }
    }
}
