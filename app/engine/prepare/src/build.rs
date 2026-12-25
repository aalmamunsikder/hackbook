//! From a plan to a finished folder: downloads, unpacking, one more comparison, and then
//! `hackbook-build`. Everything lands in the folder of the caller or in the download cache.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use hackbook_build::{
    BuildError, BuildFolder, BuildInput, BuildResult, BuildStopped, ConfigValidator, Host, KeptBuild, Kind, Part, PartSource, Unit,
    UnpackedPart, UnpackedParts,
};
use hackbook_fetch::{Catalogue, FetchEvent, Fetcher, Progress};
use hackbook_kexts::{clean_itlwm_plist, BundleMeta, KextError};
use hackbook_types::{BuildPlan, ComponentId, FileKind, FilePlacement, FileSource, Need, PlannedKext, RelPath, ResolvedPlan, Sha256Hash};
use sha2::{Digest, Sha256};

use crate::catalogue::{amd_patches, check_published, is_opencore, network_patches};
use crate::error::{MissingCause, PrepareError};
use crate::plan::Prepared;
use crate::run::{Counter, Downloads, Run, Step};

/// Below the folder of the download cache. Everything in it is temporary.
const TEMPORARY: &str = "unpacked";
/// This kext comes with the names and passwords of example networks.
const ITLWM: &str = "itlwm";

/// Makes the program that checks `config.plist` from the unpacked OpenCore download, because
/// `ocvalidate` is part of it. The app has to prove that it starts the file of the catalogue:
/// its hash is in `UnpackedPart::part`. A validator without a version stops the build.
pub type MakeValidator<'a> = dyn Fn(&UnpackedPart) -> Box<dyn ConfigValidator> + 'a;

/// What a build needs besides its plan.
#[derive(Clone, Copy)]
pub struct Workshop<'a> {
    pub fetcher: &'a Fetcher<'a>,
    pub host: &'a dyn Host,
    /// Where the finished folder goes. It must exist. See `hackbook_build::BuildFolder`.
    pub folder: &'a Path,
    pub validator: &'a MakeValidator<'a>,
    pub app_version: &'a str,
}

/// Why there is no finished folder.
pub struct Stopped {
    pub error: PrepareError,
    /// Everything is made, and it only has no final name yet. Give it to [`finish_kept`], or
    /// call [`KeptBuild::discard`] if the user gives up.
    pub kept: Option<Box<KeptBuild>>,
}

impl std::fmt::Debug for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Stopped({:?}, kept: {})", self.error, self.kept.is_some())
    }
}

impl<E: Into<PrepareError>> From<E> for Stopped {
    fn from(error: E) -> Self {
        Stopped { error: error.into(), kept: None }
    }
}

fn stopped(stopped: BuildStopped) -> Stopped {
    Stopped { error: stopped.error.into(), kept: stopped.kept }
}

/// Downloads the files that a plan has to look into: the kernel patches for an AMD processor,
/// for old Intel clocks and for some network chips. Does nothing for other PCs.
pub fn fetch_for_plan(resolved: &ResolvedPlan, fetcher: &Fetcher<'_>, run: &Run) -> Result<(), PrepareError> {
    let amd = resolved.needs.contains(&Need::AmdKernelPatches) || resolved.needs.contains(&Need::ClockPatches);
    let network = resolved.needs.contains(&Need::NetworkPatches);
    if !amd && !network {
        return Ok(());
    }
    run.step(Step::Download, |counter| {
        check_published(fetcher.catalogue)?;
        // Without an entry, the plan says what is missing.
        let amd = amd_patches(fetcher.catalogue).filter(|_| amd);
        let network = network_patches(fetcher.catalogue).filter(|_| network);
        let ids: BTreeSet<ComponentId> = amd.into_iter().chain(network).cloned().collect();
        download(&ids, fetcher, run, counter)
    })
}

fn download(
    ids: &BTreeSet<ComponentId>,
    fetcher: &Fetcher<'_>,
    run: &Run,
    counter: &Counter<'_>,
) -> Result<(), PrepareError> {
    fetcher.fetch(ids, &Downloads::new(counter, fetcher.catalogue, ids.iter()), run.cancel())?;
    Ok(())
}

/// Makes the finished folder. An earlier build is never touched, and after an error or a stop
/// nothing new looks finished. Checked downloads stay in the cache for the next try.
pub fn build(prepared: &Prepared, with: &Workshop<'_>, run: &Run) -> Result<BuildResult, Stopped> {
    let plan = &prepared.plan;
    let catalogue = with.fetcher.catalogue;
    let ids = plan.components();

    let folder = run.step(Step::Folder, |_| {
        // First of all, so that nobody downloads files for something that can't be built.
        if !plan.may_be_built() {
            return Err(PrepareError::NotOffered { release: plan.target.release, offer: plan.offer.clone() });
        }
        if *catalogue != prepared.catalogue {
            return Err(PrepareError::OtherCatalogue);
        }
        let folder = BuildFolder::open(with.host, with.folder)?;
        // Left over from a crash, with serial numbers inside. What another build still holds
        // stays, and what can't be removed now does not stop this build.
        let _ = folder.clean_up();
        Ok(folder)
    })?;
    run.step(Step::Download, |counter| download(&ids, with.fetcher, run, counter))?;

    // Gone at the end of this function, also after an error.
    let mut temporary = None;
    let parts = run.step(Step::Unpack, |counter| {
        let own = temporary.insert(Temporary::new(with.host, with.fetcher.cache.root())?);
        unpack(&ids, with.fetcher, &own.0, run, counter)
    })?;
    let (plan, validator) = run.step(Step::CheckDownloads, |_| {
        confirm(prepared, &parts)?;
        let opencore = parts.parts.iter().find(|(id, _)| is_opencore(id));
        let opencore = opencore.ok_or_else(|| missing(BuildPlan::CONFIG_PATH, MissingCause::NotUnpacked))?;
        Ok((without_example_networks(plan, &parts)?, (with.validator)(opencore.1)))
    })?;

    let input = BuildInput { plan: &plan, parts: &parts, validator: &*validator, app_version: with.app_version };
    folder.build(input, &run.job).map_err(stopped)
}

/// Finishes a build that only waited for another program, for example an antivirus scan. It
/// comes back in [`Stopped::kept`] if the program still holds it or if the folder can't be
/// used at the moment. After a stop it is removed.
pub fn finish_kept(kept: KeptBuild, host: &dyn Host, folder: &Path, run: &Run) -> Result<BuildResult, Stopped> {
    match run.step(Step::Folder, |_| Ok(BuildFolder::open(host, folder)?)) {
        Ok(folder) => folder.try_again(kept, &run.job).map_err(stopped),
        Err(PrepareError::Cancelled) => {
            kept.discard(host);
            Err(PrepareError::Cancelled.into())
        }
        Err(error) => Err(Stopped { error, kept: Some(Box::new(kept)) }),
    }
}

/// Shows which download is being unpacked. The step counts downloads and not bytes, because
/// the catalogue does not say how large they are afterwards.
struct Names<'a>(&'a Counter<'a>, u64);

impl Progress for Names<'_> {
    fn event(&self, event: FetchEvent) {
        self.0.at(self.1, event.item.map(|id| id.to_string()));
    }
}

fn unpack(
    ids: &BTreeSet<ComponentId>,
    fetcher: &Fetcher<'_>,
    folder: &Path,
    run: &Run,
    counter: &Counter<'_>,
) -> Result<UnpackedParts, PrepareError> {
    let catalogue: &Catalogue = fetcher.catalogue;
    counter.total(u64::try_from(ids.len()).unwrap_or(u64::MAX), Unit::Steps);
    let mut parts = UnpackedParts { catalogue_sequence: Some(catalogue.sequence), ..UnpackedParts::default() };
    for (done, id) in (0..).zip(ids) {
        let unpacked = fetcher.unpack(id, folder, &Names(counter, done), run.cancel())?;
        let version = catalogue.component(id).map(|item| item.version.clone()).unwrap_or_default();
        let part = Part { version, files: unpacked.files };
        parts.parts.insert(id.clone(), UnpackedPart { folder: unpacked.folder, part });
    }
    Ok(parts)
}

/// Every kext that OpenCore loads must be the one that the plan was made with (00, B07).
fn confirm(prepared: &Prepared, parts: &UnpackedParts) -> Result<(), PrepareError> {
    for kext in &prepared.plan.kexts {
        // We made this one ourselves.
        let Some(id) = &kext.component else { continue };
        let expected = prepared.kext_facts.get(id, &kext.bundle_path);
        let expected = expected
            .ok_or_else(|| PrepareError::Kexts(KextError::NotInCatalogue(kext.bundle_path.to_string())))?;
        let bytes = read(parts, id, &inside(kext, &kext.plist_path)?)?;
        let files = parts.parts.get(id).map(|unpacked| &unpacked.part.files);
        let has_file = |file: &RelPath| {
            file.under(kext.bundle_path.as_str()).is_ok_and(|file| files.is_some_and(|files| files.get(&file).is_some()))
        };
        let found = BundleMeta::read(id.clone(), kext.bundle_path.clone(), kext.plist_path.clone(), &bytes, has_file);
        let mut found = found.map_err(PrepareError::Kexts)?;
        // The catalogue has only a part of this list: devices that a kext takes by name are
        // not in it. `read` has compared the file with its hash, so the list is the right one.
        found.pci.clone_from(&expected.pci);
        expected.confirm(&found).map_err(PrepareError::Kexts)?;
    }
    Ok(())
}

/// Replaces the `Info.plist` of `itlwm`, which contains example networks (04, section 3.7).
/// All its other files stay the checked ones.
fn without_example_networks(plan: &BuildPlan, parts: &UnpackedParts) -> Result<BuildPlan, PrepareError> {
    let mut plan = plan.clone();
    let mut files = Vec::new();
    for kext in plan.kexts.iter_mut().filter(|kext| kext.id.as_str() == ITLWM) {
        let plist = inside(kext, &kext.plist_path)?;
        let Some(id) = kext.component.take() else { continue };
        let clean = clean_itlwm_plist(&read(parts, &id, &plist)?, None).map_err(|error| {
            PrepareError::Kexts(KextError::Broken { name: kext.bundle_path.to_string(), problem: error.to_string() })
        })?;
        let all = parts.parts.get(&id).map(|unpacked| unpacked.part.files.entries()).unwrap_or_default();
        for entry in all.iter().filter(|entry| entry.path.first_part() == kext.bundle_path.first_part()) {
            let source = if entry.path == plist {
                FileSource::Generated(clean.expose().clone().into())
            } else {
                FileSource::Component { id: id.clone(), output: entry.path.clone() }
            };
            files.push(FilePlacement { path: below(&entry.path, BuildPlan::KEXT_FOLDER)?, kind: FileKind::Kext, source });
        }
    }
    plan.files.extend(files);
    Ok(plan)
}

fn below(path: &RelPath, folder: &str) -> Result<RelPath, PrepareError> {
    path.under(folder).map_err(|error| PrepareError::internal(Step::CheckDownloads, error))
}

fn inside(kext: &PlannedKext, file: &RelPath) -> Result<RelPath, PrepareError> {
    below(file, kext.bundle_path.as_str())
}

/// The bytes that this gives are the ones of the catalogue, even if the file on the disk was
/// changed after it was unpacked.
fn read(parts: &UnpackedParts, id: &ComponentId, path: &RelPath) -> Result<Vec<u8>, PrepareError> {
    let bytes =
        parts.read(id, path).map_err(|error| PrepareError::MissingFile { path: path.clone(), cause: error.into() })?;
    let expected = parts.parts.get(id).and_then(|unpacked| unpacked.part.files.get(path));
    let found = Sha256Hash(Sha256::digest(&bytes).into());
    if expected.is_some_and(|entry| entry.sha256 == found) {
        Ok(bytes)
    } else {
        Err(PrepareError::Build(BuildError::DamagedPart(id.clone())))
    }
}

fn missing(path: &str, cause: MissingCause) -> PrepareError {
    match path.parse() {
        Ok(path) => PrepareError::MissingFile { path, cause },
        Err(error) => PrepareError::internal(Step::CheckDownloads, crate::error::InternalCause::Path(error)),
    }
}

/// A private folder for one build. Only this program can be at work here, because the
/// cache next to it is locked, but it may run two builds at once.
struct Temporary(PathBuf);

impl Temporary {
    fn new(host: &dyn Host, root: &Path) -> Result<Self, PrepareError> {
        static PROGRAM: OnceLock<u64> = OnceLock::new();
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let disk = |error: io::Error| PrepareError::TemporaryFolder(error.kind());
        let program = format!("{:016x}-", PROGRAM.get_or_init(|| host.random()));
        let all = root.join(TEMPORARY);
        let mut there = host.kind(&all).map_err(disk)?;
        if there.is_none() {
            match host.create_folder(&all) {
                // Another build was faster, so look again.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => there = host.kind(&all).map_err(disk)?,
                result => {
                    result.map_err(disk)?;
                    there = Some(Kind::Folder);
                }
            }
        }
        match there {
            Some(Kind::Folder) => {}
            // Never through a link: it could lead anywhere.
            _ => return Err(PrepareError::TemporaryFolder(io::ErrorKind::NotADirectory)),
        }
        // Left over from a crash. If one can't be removed, the next start tries again.
        for (name, kind) in host.list(&all).map_err(disk)? {
            let old = name.to_str().is_some_and(|name| is_ours(name) && !name.starts_with(&program));
            if kind == Kind::Folder && old {
                let _ = fs::remove_dir_all(all.join(name));
            }
        }
        let own = all.join(format!("{program}{}", NEXT.fetch_add(1, Ordering::Relaxed)));
        host.create_folder(&own).map_err(disk)?;
        Ok(Temporary(own))
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 16 hex digits, a hyphen and a number.
fn is_ours(name: &str) -> bool {
    name.split_once('-').is_some_and(|(program, number)| {
        program.len() == 16
            && program.bytes().all(|b| b.is_ascii_hexdigit())
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::world::TestFolder;
    use hackbook_build::RealHost;
    use std::sync::Barrier;

    /// Two builds that start at once, and the folder for both is not there yet.
    #[test]
    fn two_builds_share_the_folder_for_unpacked_files() {
        for _ in 0..200 {
            let folder = TestFolder::new();
            let barrier = Barrier::new(2);
            let start = || {
                barrier.wait();
                let own = Temporary::new(&RealHost, &folder.0).map(|own| own.0.clone());
                own.unwrap_or_else(|error| panic!("{error:?}"))
            };
            let (one, two) = std::thread::scope(|scope| {
                let other = scope.spawn(start);
                (start(), other.join().unwrap())
            });
            assert_ne!(one, two);
        }
    }
}
