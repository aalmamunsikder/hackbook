//! Writing files to the volume that we made, and reading them back (07, 7.6).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use hackbook_types::{RelPath, Sha256Hash};
use sha2::{Digest, Sha256};

use crate::contents::SYSTEM_ITEMS;
use crate::drive::{is_there, Drive, DriveError, Drives, Hardware, Mounted, Volume, Watch};
use crate::error::Problem;
use crate::load::{is_right, length, name_of, open_plain, pieces, PieceError, StickFile};
use crate::marker::{Marker, MARKER, MARKER_NEW};
use crate::progress::Counter;

/// So much may wait in the memory of the system. Keeps the progress honest, and stopping
/// does not wait for hundreds of megabytes.
const UNFLUSHED_MAX: u64 = 16 << 20;
/// No path of ours is deeper.
const DEPTH_MAX: u8 = 121;
/// The desktop may look at a stick for a moment. Together two seconds.
const BUSY_TRIES: u32 = 10;
const BUSY_PAUSE: Duration = Duration::from_millis(200);

/// Unmounts a volume that we have mounted ourselves. Waits a little, but never forces it.
pub(crate) fn unmount_ours(drives: &dyn Drives, volume: &str) -> Result<(), DriveError> {
    let mut tries = 0_u32;
    loop {
        match drives.unmount(volume) {
            Err(DriveError::Busy) if tries < BUSY_TRIES => tries = tries.saturating_add(1),
            Err(DriveError::NotMounted) => return Ok(()),
            result => return result,
        }
        std::thread::sleep(BUSY_PAUSE);
    }
}

/// The volume on the stick, as long as nobody takes it away.
pub(crate) struct Stick<'a> {
    pub drives: &'a dyn Drives,
    pub watch: &'a dyn Watch,
    pub hardware: Hardware,
    pub service: String,
    /// Its name in the service, and its id in the partition table.
    pub volume: String,
    pub uuid: String,
    pub mounted: Option<Mounted>,
}

impl Stick<'_> {
    /// Reads the drives and looks for exactly this volume on exactly this stick.
    fn find(&self) -> Result<Volume, Problem> {
        self.watch.still_there()?;
        let reading = self.drives.read()?;
        if reading.service != self.service {
            return Err(Problem::Changed);
        }
        let drive = find_drive(&reading.drives, &self.hardware)?;
        let same = |v: &&Volume| v.object == self.volume && v.part.as_ref().is_some_and(|part| part.uuid == self.uuid);
        drive.volumes.iter().find(same).cloned().ok_or(Problem::Changed)
    }

    /// Before every file (rule V2).
    pub fn check(&self) -> Result<(), Problem> {
        self.find()?;
        match &self.mounted {
            Some(mounted) if is_there(mounted) => Ok(()),
            _ => Err(Problem::Changed),
        }
    }

    /// Why did something on the stick fail? If it is gone, nothing else matters.
    pub fn reason(&self, problem: Problem) -> Problem {
        match self.find() {
            Err(lost @ (Problem::Removed | Problem::NoService)) => lost,
            _ => problem,
        }
    }

    pub fn mount(&mut self, read_only: bool) -> Result<(), Problem> {
        self.unmount()?;
        let mut tries = 0_u32;
        loop {
            // The desktop may have been faster. Then it is mounted in another way than ours.
            if !self.find()?.mounts.is_empty() {
                self.unmount()?;
            }
            match self.drives.mount(&self.volume, read_only) {
                Ok(mounted) => {
                    self.mounted = Some(mounted);
                    return self.check();
                }
                Err(DriveError::Mounted) if tries < BUSY_TRIES => tries = tries.saturating_add(1),
                Err(_) => return Err(self.reason(Problem::Write)),
            }
        }
    }

    pub fn unmount(&mut self) -> Result<(), Problem> {
        self.mounted = None;
        unmount_ours(self.drives, &self.volume).map_err(|error| self.reason(error.into()))
    }

    pub fn root(&self) -> Result<&Path, Problem> {
        self.mounted.as_ref().map(|mounted| mounted.folder.as_path()).ok_or(Problem::Changed)
    }

    fn failed(&self) -> impl Fn(io::Error) -> Problem + '_ {
        |_| self.reason(Problem::Write)
    }

    /// Copies a file to a new one on the stick. If the source is not what it was, that is
    /// noticed here too.
    pub fn write(&self, file: &StickFile, to: &RelPath, counter: &mut Counter<'_>) -> Result<(), Problem> {
        self.check()?;
        let mounted = self.mounted.as_ref().ok_or(Problem::Changed)?;
        for (end, _) in to.as_str().match_indices('/') {
            let folder = mounted.folder.join(to.as_str().get(..end).unwrap_or_default());
            if let Err(error) = fs::create_dir(folder) {
                if error.kind() != io::ErrorKind::AlreadyExists {
                    return Err(self.reason(Problem::Write));
                }
            }
        }
        let source = open_plain(&file.from).map_err(|_| Problem::Files)?;
        let mut out = self.drives.create(mounted, to).map_err(self.failed())?;
        let mut hasher = Sha256::new();
        let (mut size, mut unflushed) = (0_u64, 0_u64);
        let copied = pieces(source, |piece| {
            self.watch.still_there()?;
            hasher.update(piece);
            size = size.saturating_add(length(piece));
            unflushed = unflushed.saturating_add(length(piece));
            out.write_all(piece).map_err(self.failed())?;
            if unflushed >= UNFLUSHED_MAX {
                out.flush_to_stick().map_err(self.failed())?;
                unflushed = 0;
            }
            counter.add(length(piece), name_of(&file.path))
        });
        match copied {
            Ok(()) => {}
            Err(PieceError::Read) => return Err(Problem::Files),
            Err(PieceError::Other(problem)) => return Err(problem),
        }
        out.flush_to_stick().map_err(self.failed())?;
        if size == file.size && Sha256Hash(hasher.finalize().into()) == file.sha256 {
            Ok(())
        } else {
            Err(Problem::Files)
        }
    }

    pub fn write_marker(&self, marker: &Marker) -> Result<(), Problem> {
        self.check()?;
        let path: RelPath = MARKER_NEW.parse().map_err(|_| Problem::Write)?;
        let (old, new) = (self.root()?.join(MARKER), self.root()?.join(MARKER_NEW));
        // Cut short the last time: then the new one is the only one.
        if fs::symlink_metadata(&old).is_err() && fs::symlink_metadata(&new).is_ok() {
            fs::rename(&new, &old).map_err(self.failed())?;
        }
        self.remove_file(&path)?;
        let mounted = self.mounted.as_ref().ok_or(Problem::Changed)?;
        let mut out = self.drives.create(mounted, &path).map_err(self.failed())?;
        out.write_all(&marker.text()).and_then(|()| out.flush_to_stick()).map_err(self.failed())?;
        drop(out);
        fs::rename(new, old).map_err(self.failed())
    }

    /// Exactly this marker is on the stick.
    pub fn has_marker(&self, marker: &Marker) -> Result<(), Problem> {
        let found = fs::read(self.root()?.join(MARKER)).ok();
        if found == Some(marker.text()) { Ok(()) } else { Err(self.reason(Problem::Verify)) }
    }

    /// Only for files that we wrote ourselves. Fine if it is not there.
    pub fn remove_file(&self, path: &RelPath) -> Result<(), Problem> {
        match fs::remove_file(self.root()?.join(path.as_str())) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(self.reason(Problem::Write)),
            _ => Ok(()),
        }
    }

    pub fn flush(&self) -> Result<(), Problem> {
        self.drives.flush(&self.volume, self.mounted.as_ref().ok_or(Problem::Changed)?).map_err(self.failed())
    }

    /// Compares every file below `folder` with the list. The memory of the system must not
    /// answer for the stick, so call [`Self::mount`] right before. Gives the places in
    /// `files` that are missing or wrong. A file too many can't be explained, so it ends the job.
    pub fn read_back(
        &self,
        folder: &str,
        files: &[(RelPath, &StickFile)],
        counter: &mut Counter<'_>,
    ) -> Result<Vec<usize>, Problem> {
        let root = self.root()?;
        let found = files_below(root, folder).map_err(|_| self.reason(Problem::Verify))?;
        // FAT32 does not know the difference between `A` and `a`.
        let expected: BTreeSet<String> = files.iter().map(|(path, _)| path.without_case()).collect();
        if found.keys().any(|path| !expected.contains(&path.to_ascii_lowercase()) && path != MARKER) {
            return Err(Problem::Verify);
        }
        let mut wrong = Vec::new();
        for (at, (path, file)) in files.iter().enumerate() {
            self.watch.still_there()?;
            if !is_right(&root.join(path.as_str()), file, counter)? {
                wrong.push(at);
            }
        }
        // An unreadable file and a stick that is gone look the same from here.
        if !wrong.is_empty() { self.check()? }
        Ok(wrong)
    }

    /// Reads back, writes what is wrong once more, and reads back again (rule V5). The stick
    /// is mounted for reading afterwards.
    pub fn verify(
        &mut self,
        folder: &str,
        files: &[(RelPath, &StickFile)],
        counter: &mut Counter<'_>,
    ) -> Result<(), Problem> {
        self.mount(true)?;
        let wrong = self.read_back(folder, files, counter)?;
        if wrong.is_empty() {
            return Ok(());
        }
        self.mount(false)?;
        for (path, file) in wrong.iter().filter_map(|at| files.get(*at)) {
            self.remove_file(path)?;
            self.write(file, path, counter)?;
        }
        self.flush()?;
        self.mount(true)?;
        if self.read_back(folder, files, counter)?.is_empty() { Ok(()) } else { Err(Problem::Verify) }
    }
}

/// The same drive as before. Never "one that looks the same".
pub(crate) fn find_drive<'d>(drives: &'d [Drive], wanted: &Hardware) -> Result<&'d Drive, Problem> {
    let hardware = |drive: &'d Drive| &drive.identity.hardware;
    if let Some(drive) = drives.iter().find(|drive| hardware(drive) == wanted) {
        return Ok(drive);
    }
    let took_its_place = |drive: &Drive| {
        let now = &drive.identity.hardware;
        now.drive == wanted.drive || now.block == wanted.block
    };
    Err(if drives.iter().any(took_its_place) { Problem::Changed } else { Problem::Removed })
}

/// All files below `root/folder`, with their paths below `root`. An empty `folder` means
/// everything. A link or a device is an error, because we never make one.
pub(crate) fn files_below(root: &Path, folder: &str) -> io::Result<BTreeMap<String, PathBuf>> {
    let mut found = BTreeMap::new();
    walk(&root.join(folder), folder, 0, &mut found)?;
    Ok(found)
}

fn walk(at: &Path, above: &str, depth: u8, found: &mut BTreeMap<String, PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(at)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if above.is_empty() && SYSTEM_ITEMS.iter().any(|item| item.eq_ignore_ascii_case(&name)) {
            continue;
        }
        let path = if above.is_empty() { name } else { format!("{above}/{name}") };
        let kind = entry.file_type()?;
        if kind.is_dir() && depth < DEPTH_MAX {
            walk(&entry.path(), &path, depth.saturating_add(1), found)?;
        } else if kind.is_file() {
            found.insert(path, entry.path());
        } else {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(())
}
