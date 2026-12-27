//! The folder with the builds: staging, finishing and cleaning up (07, 6.1 and 6.2).

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hackbook_types::{
    BuildPlan, BuildProfile, ComponentId, Evidence, FileKind, MacRelease, Message, RelPath, RuleId, Sha256Hash,
    TreeEntry, TreeManifest, Tri,
};
use serde::{Deserialize, Serialize};

use crate::check::{check_tree, CheckResult, ConfigValidator, Problem, ProblemKind, Report, Tree, Verdict};
use crate::error::{BuildError, FolderProblem};
use crate::host::{DriveKind, Host, Kind};
use crate::job::{Job, JobOutcome, Stage, Unit};
use crate::layout::{config_path, length, plan_layout, sha256, Item, ItemSource, Layout};
use crate::parts::{PartError, PartSource};
use crate::place::check_folder;

/// The files are still the ones that they should be.
const READ_BACK: &str = "07.6.3.9";
const STAGING: &str = ".staging-";
const LOCK_ENDING: &str = ".lock";
/// In every folder that we made.
pub(crate) const MARKER: &str = ".hackbook-build";
const MANIFEST: &str = "build-manifest.json";
const MANIFEST_FORMAT: u32 = 1;
const MANIFEST_MAX: u64 = 16 << 20;
/// Kept free beside the files, for the manifest and for everybody else.
const SPACE_RESERVE: u64 = 64 << 20;
const DISK_BLOCK: u64 = 4096;
/// Antivirus software can hold new files on Windows. Together ten seconds.
const LOCKED_TRIES: u32 = 40;
const LOCKED_PAUSE: Duration = Duration::from_millis(250);
const NAME_TRIES: u32 = 16;
const LEFT_OVER_TRIES: u32 = 50;
const LEFT_OVER_PAUSE: Duration = Duration::from_millis(5);
/// No path of ours is deeper (`RelPath` has at most 240 characters).
const DEPTH_MAX: u8 = 121;

/// What one build needs from the other crates and from the app.
#[derive(Clone, Copy)]
pub struct BuildInput<'a> {
    pub plan: &'a BuildPlan,
    pub parts: &'a dyn PartSource,
    pub validator: &'a dyn ConfigValidator,
    /// For the manifest.
    pub app_version: &'a str,
}

/// The content of `build-manifest.json`. No serial numbers, no names of this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfo {
    pub format: u32,
    /// The same as in the marker file.
    pub id: String,
    pub app_version: String,
    /// Seconds since 1970, UTC.
    pub made_at: u64,
    pub profile: BuildProfile,
    pub release: MacRelease,
    /// Nobody has recorded a complete installation on a PC like this one. The person knew
    /// that and wanted the files all the same.
    pub untested: bool,
    pub opencore_version: String,
    /// Every download that was used, with its version.
    pub components: BTreeMap<ComponentId, String>,
    pub catalogue_sequence: Option<u64>,
    /// SHA-256 of [`TreeManifest::hash_input`].
    pub tree_hash: Sha256Hash,
    /// Every file for the stick. The manifest itself and the marker are not in it.
    pub tree: TreeManifest,
    /// A person has changed the files of this other build by hand. That one is still there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_from: Option<String>,
}

/// What a person has changed in a finished build. Paths begin with `EFI/`.
#[derive(Clone, Default)]
pub struct EditedFiles {
    pub puts: Vec<(RelPath, Vec<u8>)>,
    pub gone: Vec<RelPath>,
    /// The version of OpenCore in the changed files, if it is known.
    pub opencore: Option<String>,
}

/// A folder with a valid manifest. Only such a folder may go to a stick.
#[derive(Clone, PartialEq, Eq)]
pub struct FinishedBuild {
    /// Contains `EFI/`. The path is for this computer only: keep it out of logs.
    pub folder: PathBuf,
    pub info: BuildInfo,
}

/// Without the path, which often contains the user's name.
impl std::fmt::Debug for FinishedBuild {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.folder.file_name().unwrap_or_default();
        f.debug_struct("FinishedBuild").field("name", &name).field("id", &self.info.id).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildResult {
    pub build: FinishedBuild,
    /// Every check that passed.
    pub checks: Vec<CheckResult>,
    /// Things that could not be found out. The build is complete all the same.
    pub notices: Vec<Message>,
}

/// Everything is made and checked, but another program held the files when the
/// folder should get its final name. Finish it with [`BuildFolder::try_again`], or remove
/// it with [`KeptBuild::discard`]: it holds serial numbers. Dropping this leaves the work to
/// `clean_up`.
pub struct KeptBuild {
    staging: Staging,
    result: BuildResult,
}

impl KeptBuild {
    /// Removes the files, for example because the user does not want to wait any longer.
    /// What can't be removed now goes with the next `clean_up`.
    pub fn discard(self, host: &dyn Host) {
        // Everything is below the staging folder, so the folder of the caller is not used.
        BuildFolder { host, folder: PathBuf::new() }.discard(self.staging, BuildError::Cancelled);
    }
}

pub struct BuildStopped {
    pub error: BuildError,
    /// Only with [`BuildError::Locked`]: see [`BuildFolder::try_again`].
    pub kept: Option<Box<KeptBuild>>,
}

impl From<BuildError> for BuildStopped {
    fn from(error: BuildError) -> Self {
        BuildStopped { error, kept: None }
    }
}

impl std::fmt::Debug for BuildStopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BuildStopped({:?}, kept: {})", self.error, self.kept.is_some())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CleanUp {
    /// Left-overs that are gone now.
    pub removed: u32,
    /// Belong to a job that is still running, maybe in a second window.
    pub running: u32,
    /// Not clearly ours, or could not be removed. Nothing was touched that is not ours.
    pub left: u32,
}

/// A folder of the caller in which builds are made. It must exist.
pub struct BuildFolder<'h> {
    host: &'h dyn Host,
    folder: PathBuf,
}

/// Work in progress. The lock tells other windows that somebody is at it.
struct Staging {
    id: String,
    folder: PathBuf,
    lock_file: PathBuf,
    lock: Box<dyn Any + Send>,
}

impl<'h> BuildFolder<'h> {
    /// Refuses roots, system folders, links, sticks and network drives. The path has
    /// to be complete and free of links, so resolve the app's own folder first.
    pub fn open(host: &'h dyn Host, folder: &Path) -> Result<Self, BuildError> {
        check_folder(host, folder)?;
        Ok(BuildFolder { host, folder: folder.to_owned() })
    }

    /// Makes one build in a new folder. Nothing that was there before is changed, and
    /// after an error or a crash nothing new looks finished.
    pub fn build(&self, input: BuildInput<'_>, job: &Job) -> Result<BuildResult, BuildStopped> {
        self.report_end(self.run(input, job), job)
    }

    /// Finishes a build that was only held up by another program. Use a new job.
    pub fn try_again(&self, kept: KeptBuild, job: &Job) -> Result<BuildResult, BuildStopped> {
        job.start(Stage::Check, Unit::Bytes, Some(tree_bytes(&kept.result.build.info.tree)));
        // Time has passed, so look at the files once more.
        let checked = self.read_back(&kept.staging.folder, &kept.result.build.info.tree, Some(job));
        let result = match checked {
            Ok((_, problems)) if problems.is_empty() => {
                job.finish_stage();
                self.finish(kept.staging, kept.result, job)
            }
            Ok((_, problems)) => Err(self.discard(kept.staging, BuildError::Check(problems))),
            Err(BuildError::Locked) => Err(still_held(kept)),
            Err(error) => Err(self.discard(kept.staging, error)),
        };
        self.report_end(result, job)
    }

    /// "Save a copy" (07, 6.2): puts the files of a finished build into a new folder in
    /// this one, with the same care. The copy is a finished build of its own.
    pub fn save_copy(&self, build: &FinishedBuild, job: &Job) -> Result<BuildResult, BuildStopped> {
        self.report_end(self.run_copy(build, &EditedFiles::default(), job), job)
    }

    /// The same with the changes of a person in it. `build` stays as it is, so there is a way back.
    pub fn save_edit(&self, build: &FinishedBuild, edited: &EditedFiles, job: &Job) -> Result<BuildResult, BuildStopped> {
        self.report_end(self.run_copy(build, edited, job), job)
    }

    fn run_copy(&self, build: &FinishedBuild, edited: &EditedFiles, job: &Job) -> Result<BuildResult, BuildStopped> {
        job.start(Stage::Preflight, Unit::Steps, None);
        check_folder(self.host, &self.folder)?;
        let tree = edited_tree(&build.info.tree, edited)?;
        let is_edited = tree != build.info.tree;
        let mut notices = self.look_at_drive(&tree)?;
        notices.extend(untested_notice(&build.info));
        stop_if_cancelled(job)?;
        job.finish_stage();

        let staging = self.start_staging()?;
        match self.fill_copy(&staging, build, &tree, edited, job) {
            Ok(checks) => {
                let info = BuildInfo {
                    id: staging.id.clone(),
                    made_at: if is_edited { self.host.now() } else { build.info.made_at },
                    edited_from: if is_edited { Some(build.info.id.clone()) } else { build.info.edited_from.clone() },
                    tree_hash: sha256(tree.hash_input().as_bytes()),
                    tree,
                    opencore_version: edited.opencore.clone().unwrap_or_else(|| build.info.opencore_version.clone()),
                    ..build.info.clone()
                };
                let build = FinishedBuild { folder: PathBuf::new(), info };
                self.finish(staging, BuildResult { build, checks, notices }, job)
            }
            Err(error) => Err(self.discard(staging, error)),
        }
    }

    fn fill_copy(&self, staging: &Staging, build: &FinishedBuild, tree: &TreeManifest, edited: &EditedFiles, job: &Job) -> Result<Vec<CheckResult>, BuildError> {
        let mut folders = BTreeSet::new();
        job.start(Stage::Assemble, Unit::Bytes, Some(tree_bytes(tree)));
        for entry in tree.entries() {
            stop_if_cancelled(job)?;
            let bytes = match edited.puts.iter().find(|(path, _)| *path == entry.path) {
                Some((_, bytes)) => bytes.clone(),
                None => self
                    .host
                    .read(&build.folder.join(entry.path.as_str()), entry.size.saturating_add(1))
                    .map_err(|error| BuildError::disk(Some(&entry.path), &error))?,
            };
            if !is_entry(entry, &bytes) {
                let problem = Problem::at(READ_BACK, ProblemKind::ChangedFile, &entry.path);
                return Err(BuildError::Check(vec![problem]));
            }
            self.write_file(staging, &entry.path, &bytes, &mut folders)?;
            job.advance(entry.size, entry.path.as_str().rsplit('/').next().unwrap_or_default());
        }
        job.finish_stage();

        job.start(Stage::Check, Unit::Bytes, Some(tree_bytes(tree)));
        let (_, problems) = self.read_back(&staging.folder, tree, Some(job))?;
        if !problems.is_empty() {
            return Err(BuildError::Check(problems));
        }
        stop_if_cancelled(job)?;
        job.finish_stage();
        Ok(vec![CheckResult { rule: RuleId::from_static(READ_BACK), evidence: Evidence::Verified, needed: true }])
    }

    /// The finished builds, oldest name first. Folders without our marker and a valid
    /// manifest are left out. This does not read the files: see [`Self::verify`].
    pub fn finished(&self) -> Result<Vec<FinishedBuild>, BuildError> {
        let mut found = Vec::new();
        for (name, kind) in self.host.list(&self.folder).map_err(|error| BuildError::disk(None, &error))? {
            if kind == Kind::Folder && !name.to_string_lossy().starts_with('.') {
                found.extend(self.finished_at(self.folder.join(name)));
            }
        }
        found.sort_by(|a: &FinishedBuild, b| a.folder.cmp(&b.folder));
        Ok(found)
    }

    fn finished_at(&self, folder: PathBuf) -> Option<FinishedBuild> {
        let bytes = self.host.read(&folder.join(MANIFEST), MANIFEST_MAX).ok()?;
        let info: BuildInfo = serde_json::from_slice(&bytes).ok()?;
        let good = info.format == MANIFEST_FORMAT
            && info.tree_hash == sha256(info.tree.hash_input().as_bytes())
            && info.tree.get(&config_path().ok()?).is_some()
            && self.has_marker(&folder, &info.id);
        good.then_some(FinishedBuild { folder, info })
    }

    /// Reads every file again and compares it with the manifest. Do this before the
    /// files go anywhere else.
    pub fn verify(&self, build: &FinishedBuild) -> Result<(), BuildError> {
        let (_, problems) = self.read_back(&build.folder, &build.info.tree, None)?;
        if problems.is_empty() { Ok(()) } else { Err(BuildError::Check(problems)) }
    }

    /// Removes staging folders of jobs that are not running any more. Finished builds
    /// and everything without our marker stay. Call it when the app starts.
    pub fn clean_up(&self) -> Result<CleanUp, BuildError> {
        let mut done = CleanUp::default();
        let ids: BTreeSet<String> = self
            .host
            .list(&self.folder)
            .map_err(|error| BuildError::disk(None, &error))?
            .iter()
            .filter_map(|(name, _)| staging_id(name))
            .collect();
        for id in ids {
            let count = match self.clean_one(&id) {
                Ok(true) => &mut done.removed,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => &mut done.running,
                Ok(false) | Err(_) => &mut done.left,
            };
            *count = count.saturating_add(1);
        }
        Ok(done)
    }

    /// True if nothing with this id is left.
    fn clean_one(&self, id: &str) -> io::Result<bool> {
        let (folder, lock_file) = self.staging_paths(id);
        // Hold the lock while removing, so that nobody else does the same.
        let lock = match self.host.kind(&lock_file)? {
            Some(Kind::File) => Some(self.lock_left_over(&lock_file)?),
            Some(_) => return Ok(false),
            None => None,
        };
        match self.host.kind(&folder)? {
            None => {}
            Some(Kind::Folder) if self.is_our_staging(&folder, id)? => self.remove_ours(&folder)?,
            Some(_) => return Ok(false),
        }
        if let Some((content, _lock)) = lock {
            if !content?.is_empty() {
                return Ok(false);
            }
            self.host.remove_file(&lock_file)?;
        }
        Ok(true)
    }

    /// The lock and what is in its file. A program that starts at this moment has a copy of every lock of ours
    /// until it really runs. So a lock that somebody holds is tried again before we say that a job still runs.
    fn lock_left_over(&self, lock_file: &Path) -> io::Result<(io::Result<Vec<u8>>, Box<dyn Any + Send>)> {
        let mut tries = 0_u32;
        loop {
            // Our lock files are empty. Look before locking: Windows lets nobody read a locked file.
            let content = self.host.read(lock_file, 1);
            match self.host.lock(lock_file, false) {
                Ok(lock) => return Ok((content, lock)),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock && tries < LEFT_OVER_TRIES => {
                    tries = tries.saturating_add(1);
                    self.host.pause(LEFT_OVER_PAUSE);
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn run(&self, input: BuildInput<'_>, job: &Job) -> Result<BuildResult, BuildStopped> {
        job.start(Stage::Preflight, Unit::Steps, None);
        check_folder(self.host, &self.folder)?;
        let layout = plan_layout(input.plan, input.parts)?;
        match input.validator.opencore_version() {
            None => return Err(BuildError::NoValidator.into()),
            Some(version) if version != input.plan.opencore_version => {
                let problem = Problem::new("07.6.3.7", ProblemKind::WrongVersion);
                return Err(BuildError::Check(vec![problem]).into());
            }
            Some(_) => {}
        }
        let notices = self.look_at_drive(&layout.expected)?;
        stop_if_cancelled(job)?;
        job.finish_stage();

        let staging = self.start_staging()?;
        match self.fill(&staging, input, layout, notices, job) {
            Ok(result) => self.finish(staging, result, job),
            Err(error) => Err(self.discard(staging, error)),
        }
    }

    fn report_end(&self, result: Result<BuildResult, BuildStopped>, job: &Job) -> Result<BuildResult, BuildStopped> {
        job.end(match &result {
            Ok(_) => JobOutcome::Done,
            Err(BuildStopped { error: BuildError::Cancelled, .. }) => JobOutcome::Cancelled,
            Err(_) => JobOutcome::Failed,
        });
        result
    }

    /// Is there enough room? The result names what could not be found out.
    fn look_at_drive(&self, tree: &TreeManifest) -> Result<Vec<Message>, BuildError> {
        // Every file takes whole blocks.
        let blocks = tree.entries().iter().fold(0_u64, |sum, entry| {
            sum.saturating_add(entry.size.div_ceil(DISK_BLOCK).saturating_add(1).saturating_mul(DISK_BLOCK))
        });
        let needed = blocks.saturating_add(SPACE_RESERVE);
        let mut notices = Vec::new();
        match self.host.free_bytes(&self.folder) {
            Some(free) if free < needed => return Err(BuildError::NoSpace { needed, free: Some(free) }),
            Some(_) => {}
            // Writing notices a full drive too, only later.
            None => notices.push(Message::info("build.spaceUnknown")),
        }
        if self.host.drive_kind(&self.folder) == DriveKind::Unknown {
            notices.push(Message::info("build.driveUnknown"));
        }
        Ok(notices)
    }

    // --- staging -----------------------------------------------------------

    fn staging_paths(&self, id: &str) -> (PathBuf, PathBuf) {
        let name = format!("{STAGING}{id}");
        (self.folder.join(&name), self.folder.join(name + LOCK_ENDING))
    }

    fn start_staging(&self) -> Result<Staging, BuildError> {
        for _ in 0..NAME_TRIES {
            let id = format!("{:016x}", self.host.random());
            let (folder, lock_file) = self.staging_paths(&id);
            let lock = match self.host.lock(&lock_file, true) {
                Ok(lock) => lock,
                // The name is taken, or a clean-up of another window was faster.
                Err(error) if matches!(error.kind(), io::ErrorKind::AlreadyExists | io::ErrorKind::WouldBlock) => {
                    continue;
                }
                Err(error) => return Err(BuildError::disk(None, &error)),
            };
            // Whoever removes a lock file holds its lock. So if it is still there now, it stays.
            if !matches!(self.host.kind(&lock_file), Ok(Some(Kind::File))) {
                continue;
            }
            let staging = Staging { id, folder, lock_file, lock };
            match self.host.create_folder(&staging.folder) {
                Ok(()) => {}
                // Somebody else's folder: it must not be cleaned up as ours.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    let _ = self.host.remove_file(&staging.lock_file);
                    continue;
                }
                Err(error) => return Err(self.discard(staging, BuildError::disk(None, &error)).error),
            }
            let marker = marker_text(&staging.id);
            if let Err(error) = self.host.write_new(&staging.folder.join(MARKER), marker.as_bytes()) {
                return Err(self.discard(staging, BuildError::disk(None, &error)).error);
            }
            if self.host.is_private(&staging.folder) == Tri::No {
                return Err(self.discard(staging, BuildError::Folder(FolderProblem::NotPrivate)).error);
            }
            return Ok(staging);
        }
        Err(BuildError::Disk { path: None, kind: io::ErrorKind::AlreadyExists })
    }

    fn has_marker(&self, folder: &Path, id: &str) -> bool {
        let expected = marker_text(id);
        let limit = length(expected.as_bytes()).saturating_add(1);
        self.host.read(&folder.join(MARKER), limit).is_ok_and(|text| text == expected.as_bytes())
    }

    /// Has the marker, or was left in the short moment before the marker was complete.
    fn is_our_staging(&self, folder: &Path, id: &str) -> io::Result<bool> {
        if self.has_marker(folder, id) {
            return Ok(true);
        }
        let entries = self.host.list(folder)?;
        let only_marker = entries.iter().all(|(name, kind)| name == MARKER && *kind == Kind::File);
        if !only_marker || entries.is_empty() {
            return Ok(only_marker);
        }
        // A marker that was cut off is the start of the right one.
        let text = self.host.read(&folder.join(MARKER), 4096)?;
        Ok(marker_text(id).as_bytes().starts_with(&text))
    }

    /// Only for a folder that [`Self::is_our_staging`] knows. The marker goes last, so
    /// that the next clean-up can go on if this one is interrupted.
    fn remove_ours(&self, folder: &Path) -> io::Result<()> {
        self.remove_inside(folder, 0)?;
        let marker = folder.join(MARKER);
        if self.host.kind(&marker)?.is_some() {
            self.host.remove_file(&marker)?;
        }
        self.host.remove_folder(folder)
    }

    fn remove_inside(&self, folder: &Path, depth: u8) -> io::Result<()> {
        if depth > DEPTH_MAX {
            return Err(io::ErrorKind::InvalidData.into());
        }
        for (name, kind) in self.host.list(folder)? {
            let path = folder.join(&name);
            if depth == 0 && name == MARKER {
                continue;
            }
            if kind == Kind::Folder {
                self.remove_inside(&path, depth.saturating_add(1))?;
                self.host.remove_folder(&path)?;
            } else {
                // Removes a link itself, never what it points to.
                self.host.remove_file(&path)?;
            }
        }
        Ok(())
    }

    /// Gives up. If the files can't be removed now, the next clean-up does it.
    fn discard(&self, staging: Staging, error: BuildError) -> BuildStopped {
        let gone = match self.host.kind(&staging.folder) {
            Ok(None) => true,
            Ok(Some(Kind::Folder)) => self.remove_ours(&staging.folder).is_ok(),
            _ => false,
        };
        if gone {
            let _ = self.host.remove_file(&staging.lock_file);
        }
        drop(staging.lock);
        error.into()
    }

    // --- making the files --------------------------------------------------

    fn fill(
        &self,
        staging: &Staging,
        input: BuildInput<'_>,
        layout: Layout,
        mut notices: Vec<Message>,
        job: &Job,
    ) -> Result<BuildResult, BuildError> {
        let is_late = |item: &Item| matches!(item.kind, None | Some(FileKind::Acpi));
        let mut folders = BTreeSet::new();
        job.start(Stage::Assemble, Unit::Bytes, Some(sum(layout.items.iter().filter(|item| !is_late(item)))));
        for item in layout.items.iter().filter(|item| !is_late(item)) {
            self.write_item(staging, item, input, &mut folders, job)?;
        }
        job.finish_stage();

        // The tables first, `config.plist` at the very end. `items` has that order.
        job.start(Stage::Config, Unit::Bytes, Some(sum(layout.items.iter().filter(|item| is_late(item)))));
        for item in layout.items.iter().filter(|item| is_late(item)) {
            self.write_item(staging, item, input, &mut folders, job)?;
        }
        job.finish_stage();

        job.start(Stage::Check, Unit::Bytes, Some(layout.bytes()));
        let checks = self.check(staging, input, &layout.expected, job)?;
        stop_if_cancelled(job)?;
        job.finish_stage();

        if !input.plan.files.iter().any(|file| file.path.first_part() == "Licences") {
            notices.push(Message::warning("build.noLicences"));
        }
        if self.host.is_private(&staging.folder) == Tri::Unknown {
            notices.push(Message::info("build.privacyUnknown"));
        }
        let info = BuildInfo {
            format: MANIFEST_FORMAT,
            id: staging.id.clone(),
            app_version: input.app_version.to_owned(),
            made_at: self.host.now(),
            profile: input.plan.profile,
            release: input.plan.target.release,
            untested: !input.plan.offer.is_offered(),
            opencore_version: input.plan.opencore_version.clone(),
            components: layout.versions,
            catalogue_sequence: input.parts.catalogue_sequence(),
            tree_hash: sha256(layout.expected.hash_input().as_bytes()),
            tree: layout.expected,
            edited_from: None,
        };
        notices.extend(untested_notice(&info));
        // The final folder is known only after the rename.
        Ok(BuildResult { build: FinishedBuild { folder: PathBuf::new(), info }, checks, notices })
    }

    fn write_item(
        &self,
        staging: &Staging,
        item: &Item,
        input: BuildInput<'_>,
        folders: &mut BTreeSet<String>,
        job: &Job,
    ) -> Result<(), BuildError> {
        stop_if_cancelled(job)?;
        let from_part;
        let bytes: &[u8] = match &item.source {
            ItemSource::Generated(bytes) => bytes,
            ItemSource::Config => input.plan.config.expose(),
            ItemSource::Part { id, path } => {
                from_part = input.parts.read(id, path).map_err(|error| match error {
                    PartError::Missing => BuildError::MissingPart(id.clone()),
                    PartError::Damaged => BuildError::DamagedPart(id.clone()),
                    PartError::Disk(kind) => BuildError::Disk { path: Some(item.path.clone()), kind },
                })?;
                if length(&from_part) != item.size || sha256(&from_part) != item.sha256 {
                    return Err(BuildError::DamagedPart(id.clone()));
                }
                &from_part
            }
        };
        self.write_file(staging, &item.path, bytes, folders)?;
        job.advance(item.size, &item.shown);
        Ok(())
    }

    /// Writes one new file, and the folders above it that are not there yet.
    fn write_file(
        &self,
        staging: &Staging,
        path: &RelPath,
        bytes: &[u8],
        folders: &mut BTreeSet<String>,
    ) -> Result<(), BuildError> {
        let disk = |error: io::Error| BuildError::disk(Some(path), &error);
        let text = path.as_str();
        for folder in text.match_indices('/').filter_map(|(end, _)| text.get(..end)) {
            if folders.insert(folder.to_owned()) {
                self.host.create_folder(&staging.folder.join(folder)).map_err(disk)?;
            }
        }
        self.host.write_new(&staging.folder.join(text), bytes).map_err(disk)
    }

    // --- checking ----------------------------------------------------------

    fn check(
        &self,
        staging: &Staging,
        input: BuildInput<'_>,
        expected: &TreeManifest,
        job: &Job,
    ) -> Result<Vec<CheckResult>, BuildError> {
        let mut report = Report::default();
        let (tree, changed) = self.read_back(&staging.folder, expected, Some(job))?;
        report.rule(READ_BACK, Evidence::Verified, Vec::new());
        report.problems.extend(changed);
        // Names were checked before anything was written, see `layout`.
        report.rule("07.6.3.6", Evidence::Verified, Vec::new());
        check_tree(input.plan, &tree, &mut report);
        stop_if_cancelled(job)?;
        // Only if the rest is fine: the program is not made for broken files.
        if report.problems.is_empty() {
            match input.validator.check(&staging.folder.join(BuildPlan::CONFIG_PATH)) {
                Verdict::NoErrors => report.rule("07.6.3.7", Evidence::Verified, Vec::new()),
                Verdict::Errors(_) => {
                    report.rule("07.6.3.7", Evidence::Verified, vec![(ProblemKind::ConfigRejected, None)]);
                }
                Verdict::CouldNotRun => return Err(BuildError::CheckerDidNotRun),
            }
        }
        if report.problems.is_empty() { Ok(report.results) } else { Err(BuildError::Check(report.problems)) }
    }

    /// Reads all files below `folder` and compares them with `expected`: nothing may be
    /// missing, extra, changed or a link.
    fn read_back(
        &self,
        folder: &Path,
        expected: &TreeManifest,
        job: Option<&Job>,
    ) -> Result<(Tree, Vec<Problem>), BuildError> {
        let mut problems = Vec::new();
        let mut tree = Tree::default();
        self.walk(folder, "", 0, &mut tree.files, &mut problems)?;
        tree.files.sort();
        for path in &tree.files {
            if let Some(job) = job {
                stop_if_cancelled(job)?;
            }
            let Some(entry) = expected.get(path) else {
                problems.push(Problem::at(READ_BACK, ProblemKind::ExtraFile, path));
                continue;
            };
            let bytes = self
                .host
                .read(&folder.join(path.as_str()), entry.size.saturating_add(1))
                .map_err(|error| held_or_disk(Some(path), &error))?;
            if !is_entry(entry, &bytes) {
                problems.push(Problem::at(READ_BACK, ProblemKind::ChangedFile, path));
            }
            if let Some(job) = job {
                job.advance(entry.size, path.as_str().rsplit('/').next().unwrap_or_default());
            }
            if Tree::wants(path) {
                tree.content.insert(path.to_string(), bytes);
            }
        }
        let missing = expected.entries().iter().filter(|entry| tree.files.binary_search(&entry.path).is_err());
        problems.extend(missing.map(|entry| Problem::at(READ_BACK, ProblemKind::MissingFile, &entry.path)));
        Ok((tree, problems))
    }

    fn walk(
        &self,
        folder: &Path,
        above: &str,
        depth: u8,
        files: &mut Vec<RelPath>,
        problems: &mut Vec<Problem>,
    ) -> Result<(), BuildError> {
        let strange = |path: Option<RelPath>| Problem { path, ..Problem::new(READ_BACK, ProblemKind::StrangeFile) };
        let entries = self.host.list(folder).map_err(|error| held_or_disk(None, &error))?;
        for (name, kind) in entries {
            if depth == 0 && kind == Kind::File && (name == MARKER || name == MANIFEST) {
                continue;
            }
            let path: Option<RelPath> = name.to_str().and_then(|name| format!("{above}{name}").parse().ok());
            match (path, kind) {
                (Some(path), Kind::File) => files.push(path),
                (Some(path), Kind::Folder) if depth < DEPTH_MAX => {
                    self.walk(&folder.join(name), &format!("{path}/"), depth.saturating_add(1), files, problems)?;
                }
                (path, _) => problems.push(strange(path)),
            }
        }
        Ok(())
    }

    // --- finishing ---------------------------------------------------------

    /// From here on there is no cancelling. Up to the rename nothing looks finished;
    /// after it the build is complete, and nothing can fail any more.
    fn finish(&self, staging: Staging, mut result: BuildResult, job: &Job) -> Result<BuildResult, BuildStopped> {
        job.start(Stage::Finish, Unit::Steps, None);
        let info = &result.build.info;
        let renamed = self.write_manifest(&staging, info).and_then(|()| self.rename(&staging, info.made_at));
        let folder = match renamed {
            Ok(folder) => folder,
            Err(BuildError::Locked) => return Err(still_held(KeptBuild { staging, result })),
            Err(error) => return Err(self.discard(staging, error)),
        };
        if self.host.sync_folder(&self.folder).is_err() {
            result.notices.push(Message::info("build.flushUnknown"));
        }
        let _ = self.host.remove_file(&staging.lock_file);
        drop(staging.lock);
        result.build.folder = folder;
        Ok(result)
    }

    fn write_manifest(&self, staging: &Staging, info: &BuildInfo) -> Result<(), BuildError> {
        let disk = |error: io::Error| held_or_disk(None, &error);
        let path = staging.folder.join(MANIFEST);
        // A second try finds the manifest of the first one.
        if self.host.kind(&path).map_err(disk)?.is_some() {
            self.host.remove_file(&path).map_err(disk)?;
        }
        let text = serde_json::to_vec_pretty(info)
            .map_err(|_| BuildError::Disk { path: None, kind: io::ErrorKind::InvalidData })?;
        self.host.write_new(&path, &text).map_err(disk)?;

        // The files are on the drive already. Now their names, from the inside out.
        let mut folders: BTreeSet<&str> = BTreeSet::from([""]);
        for entry in info.tree.entries() {
            let text = entry.path.as_str();
            folders.extend(text.match_indices('/').filter_map(|(end, _)| text.get(..end)));
        }
        for folder in folders.into_iter().rev() {
            self.host.sync_folder(&staging.folder.join(folder)).map_err(disk)?;
        }
        Ok(())
    }

    fn rename(&self, staging: &Staging, made_at: u64) -> Result<PathBuf, BuildError> {
        let mut held = 0_u32;
        let mut taken = 0_u32;
        loop {
            // Eight random digits, so that two builds in one second get two names.
            let short = self.host.random() & 0xffff_ffff;
            let target = self.folder.join(format!("{}-{short:08x}", date_and_time(made_at)));
            match self.host.rename_new(&staging.folder, &target) {
                Ok(()) => return Ok(target),
                Err(error) if is_taken(&error) && taken < NAME_TRIES => taken = taken.saturating_add(1),
                Err(error) if is_held(&error) => {
                    if held >= LOCKED_TRIES {
                        return Err(BuildError::Locked);
                    }
                    held = held.saturating_add(1);
                    self.host.pause(LOCKED_PAUSE);
                }
                Err(error) => return Err(BuildError::disk(None, &error)),
            }
        }
    }
}

/// The files after the changes.
fn edited_tree(old: &TreeManifest, edited: &EditedFiles) -> Result<TreeManifest, BuildError> {
    let taken_out = |path: &RelPath| {
        let name = path.without_case();
        edited.gone.iter().chain(edited.puts.iter().map(|(put, _)| put)).any(|other| other.without_case() == name)
    };
    let mut entries: Vec<TreeEntry> = old.entries().iter().filter(|entry| !taken_out(&entry.path)).cloned().collect();
    entries.extend(edited.puts.iter().map(|(path, bytes)| TreeEntry { path: path.clone(), size: length(bytes), sha256: sha256(bytes) }));
    TreeManifest::new(entries).map_err(|twice| BuildError::Disk { path: Some(twice.0), kind: io::ErrorKind::AlreadyExists })
}

fn untested_notice(info: &BuildInfo) -> Option<Message> {
    info.untested.then(|| Message::warning("build.untested").with("release", info.release))
}

fn is_taken(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty)
}

/// Another program has the files open. Windows: access denied, sharing violation,
/// lock violation.
fn is_held(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::ResourceBusy
        || (cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33)))
}

fn held_or_disk(path: Option<&RelPath>, error: &io::Error) -> BuildError {
    if is_held(error) { BuildError::Locked } else { BuildError::disk(path, error) }
}

/// Nothing is wrong with the files, so they stay for the next try.
fn still_held(kept: KeptBuild) -> BuildStopped {
    BuildStopped { error: BuildError::Locked, kept: Some(Box::new(kept)) }
}

fn is_entry(entry: &TreeEntry, bytes: &[u8]) -> bool {
    length(bytes) == entry.size && sha256(bytes) == entry.sha256
}

fn sum<'a>(items: impl Iterator<Item = &'a Item>) -> u64 {
    items.fold(0, |sum, item| sum.saturating_add(item.size))
}

fn tree_bytes(tree: &TreeManifest) -> u64 {
    tree.entries().iter().fold(0, |sum, entry| sum.saturating_add(entry.size))
}

fn stop_if_cancelled(job: &Job) -> Result<(), BuildError> {
    if job.cancel_token().is_cancelled() { Err(BuildError::Cancelled) } else { Ok(()) }
}

fn marker_text(id: &str) -> String {
    format!("Hackbook made this folder. Build {id}\n")
}

/// The id in `.staging-<16 hex digits>` or `.staging-<16 hex digits>.lock`.
fn staging_id(name: &OsString) -> Option<String> {
    let id = name.to_str()?.strip_prefix(STAGING)?;
    let id = id.strip_suffix(LOCK_ENDING).unwrap_or(id);
    let ok = id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    ok.then(|| id.to_owned())
}

/// `2026-12-22-141500`, in UTC. The days are counted in 400-year blocks that start on
/// 1 March, so that the leap day is always the last day of a year.
pub(crate) fn date_and_time(seconds: u64) -> String {
    // Year 9999. Also keeps the numbers below small.
    let seconds = seconds.min(253_402_300_799);
    let (days, time) = (seconds / 86_400 + 719_468, seconds % 86_400);
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (month, next_year) = if month < 10 { (month + 3, 0) } else { (month - 9, 1) };
    let year = year + era * 400 + next_year;
    format!("{year:04}-{month:02}-{day:02}-{:02}{:02}{:02}", time / 3_600, time / 60 % 60, time % 60)
}
