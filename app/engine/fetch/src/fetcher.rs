//! What the build uses: get files, look into them, unpack them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use hackbook_types::{ComponentId, RelPath, TreeEntry, TreeManifest};
use sha2::{Digest, Sha256};

use crate::download::Downloader;
use crate::progress::Meter;
use crate::tree::{finish, read_some, BUFFER};
use crate::unpack::unpack;
use crate::{
    Cache, Cancel, Catalogue, CatalogueProblem, CatalogueStatus, Clock, Component, DiskSpace, FetchError, FetchFailure,
    FetchStage, Http, Payload, Progress, UnpackLimits, UnpackProblem,
};

/// Downloads at the same time (07, rule D2).
const PARALLEL: usize = 4;
/// Left free on the disk after the downloads.
pub(crate) const HEADROOM: u64 = 64 * 1024 * 1024;
/// Kernel patches and other small files that are read into memory.
const MAX_READ: u64 = 16 * 1024 * 1024;

/// Works with one fixed catalogue from start to end (07, rule T5).
pub struct Fetcher<'a> {
    pub catalogue: &'a Catalogue,
    pub cache: &'a Cache,
    pub http: &'a dyn Http,
    pub clock: &'a dyn Clock,
    pub space: &'a dyn DiskSpace,
}

/// How many files were here already, and how many came from the internet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fetched {
    pub from_cache: usize,
    pub downloaded: usize,
}

/// The unpacked files of one download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unpacked {
    /// `<folder>/<component id>`.
    pub folder: PathBuf,
    /// The names that a build plan uses, and where they are.
    pub outputs: BTreeMap<RelPath, PathBuf>,
    /// Every file below `folder`, with paths that start with the name of an output. It
    /// was compared with the hashes of the catalogue, so hand it on as it is and don't
    /// make a second one from the folder: a later change of a file must show.
    pub files: TreeManifest,
}

impl<'a> Fetcher<'a> {
    fn component(&self, id: &ComponentId) -> Result<&'a Component, FetchError> {
        if self.catalogue.status == CatalogueStatus::Template {
            return Err(CatalogueProblem::Template.into());
        }
        self.catalogue.component(id).ok_or_else(|| FetchError::NotInCatalogue(id.clone()))
    }

    fn components(&self, ids: &BTreeSet<ComponentId>) -> Result<Vec<&'a Component>, FetchFailure> {
        ids.iter().map(|id| self.component(id).map_err(|error| named(id.as_str(), error))).collect()
    }

    /// The downloads that are not here yet, without touching the network. If this is
    /// empty, a build works offline.
    pub fn missing(&self, ids: &BTreeSet<ComponentId>) -> Result<Vec<&'a Component>, FetchFailure> {
        let mut missing = self.components(ids)?;
        missing.retain(|item| !self.cache.has_blob(&item.sha256, item.size));
        Ok(missing)
    }

    /// Makes sure that every named download is in the cache and right. Files that are
    /// here already are only hashed, so this needs no network if nothing is missing.
    /// Finished and half-finished files stay when it fails or is cancelled.
    pub fn fetch(
        &self,
        ids: &BTreeSet<ComponentId>,
        progress: &dyn Progress,
        cancel: &Cancel,
    ) -> Result<Fetched, FetchFailure> {
        let items = self.components(ids)?;
        let mut missing = Vec::new();
        for item in &items {
            let check = || self.cache.use_blob(&item.sha256, item.size, cancel);
            let here = if self.cache.has_blob(&item.sha256, item.size) {
                let id = Some(item.id.clone());
                Meter::start(progress, self.clock, FetchStage::Check, id, Some(item.size)).finish(check())
            } else {
                check()
            };
            // Two names for the same file need one download.
            let twice = missing.iter().any(|other: &&Component| other.sha256 == item.sha256);
            if here.map_err(|error| named(&item.display_name, error))?.is_none() && !twice {
                missing.push(*item);
            }
        }
        let fetched = Fetched { from_cache: items.len().saturating_sub(missing.len()), downloaded: missing.len() };
        if missing.is_empty() {
            return Ok(fetched);
        }
        self.check_space(&missing)?;
        self.download(missing, progress, cancel)?;
        Ok(fetched)
    }

    /// Unfinished files are not subtracted, so this asks for a little too much.
    fn check_space(&self, missing: &[&Component]) -> Result<(), FetchError> {
        let bytes = missing.iter().fold(HEADROOM, |sum, item| sum.saturating_add(item.size));
        match self.space.free_bytes(self.cache.root()) {
            Some(free) if free < bytes => Err(FetchError::NoSpace { needed: Some(bytes.saturating_sub(free)) }),
            _ => Ok(()),
        }
    }

    /// The first failure stops the others. They continue later from where they were.
    fn download(&self, missing: Vec<&Component>, progress: &dyn Progress, cancel: &Cancel) -> Result<(), FetchFailure> {
        let downloader =
            Downloader { cache: self.cache, http: self.http, clock: self.clock, hosts: Default::default() };
        let workers = missing.len().min(PARALLEL);
        let queue = Mutex::new(missing.into_iter());
        let failure = Mutex::new(None::<FetchFailure>);
        let stop = cancel.child();
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| loop {
                    let Some(item) = queue.lock().unwrap_or_else(PoisonError::into_inner).next() else { return };
                    if stop.is_cancelled() {
                        return;
                    }
                    let id = Some(item.id.clone());
                    let mut meter = Meter::start(progress, self.clock, FetchStage::Download, id, Some(item.size));
                    let result = downloader.get(item, &mut meter, &stop);
                    if let Err(error) = meter.finish(result) {
                        let mut first = failure.lock().unwrap_or_else(PoisonError::into_inner);
                        if first.is_none() {
                            *first = Some(named(&item.display_name, error));
                        }
                        stop.cancel();
                        return;
                    }
                });
            }
        });
        match failure.into_inner().unwrap_or_else(PoisonError::into_inner) {
            Some(failure) => Err(failure),
            None => cancel.check().map_err(FetchFailure::from),
        }
    }

    /// Hashes the download once more and unpacks it into `folder/<component id>`,
    /// which must not exist. If anything is wrong, that folder is removed again.
    /// `folder` must exist and be private to this build. The files are not flushed.
    pub fn unpack(
        &self,
        id: &ComponentId,
        folder: &Path,
        progress: &dyn Progress,
        cancel: &Cancel,
    ) -> Result<Unpacked, FetchFailure> {
        let item = self.component(id).map_err(|error| named(id.as_str(), error))?;
        let own = folder.join(id.as_str());
        let mut meter = Meter::start(progress, self.clock, FetchStage::Unpack, Some(id.clone()), None);
        let result = self.unpack_into(item, &own, &mut meter, cancel);
        let files = meter.finish(result).map_err(|error| named(&item.display_name, error))?;
        let outputs = item.payload.outputs().into_iter().map(|output| (output.clone(), own.join(output.as_str())));
        Ok(Unpacked { outputs: outputs.collect(), folder: own, files })
    }

    fn unpack_into(
        &self,
        item: &Component,
        own: &Path,
        meter: &mut Meter<'_>,
        cancel: &Cancel,
    ) -> Result<TreeManifest, FetchError> {
        let mut file = self.open(item, cancel)?;
        // Fails if the folder exists, so what is removed below is always ours.
        fs::create_dir(own)?;
        let mut done = 0u64;
        let mut count = |bytes: u64| {
            done = done.saturating_add(bytes);
            meter.at(done);
        };
        let result = match &item.payload {
            Payload::ZipArchive { extract, .. } => {
                unpack(&mut file, extract, own, UnpackLimits::default(), cancel, &mut count)
            }
            Payload::SingleFile { output, .. } | Payload::PatchPlist { output } => {
                copy(&mut file, &own.join(output.as_str()), item, cancel, &mut count).and_then(|()| {
                    let entry = TreeEntry { path: output.clone(), size: item.size, sha256: item.sha256 };
                    TreeManifest::new(vec![entry]).map_err(|_| UnpackProblem::SameName.into())
                })
            }
        };
        if result.is_err() {
            let _ = fs::remove_dir_all(own);
        }
        result
    }

    /// The checked content of a single file, for example the AMD kernel patches that
    /// the config crate needs. Not for zip files.
    pub fn read(&self, id: &ComponentId, cancel: &Cancel) -> Result<Vec<u8>, FetchFailure> {
        let item = self.component(id).map_err(|error| named(id.as_str(), error))?;
        let read = || {
            if matches!(item.payload, Payload::ZipArchive { .. }) || item.size > MAX_READ {
                return Err(FetchError::WrongKind(id.clone()));
            }
            let mut bytes = Vec::new();
            self.open(item, cancel)?.take(item.size).read_to_end(&mut bytes)?;
            // The file could have changed since it was hashed.
            if finish(Sha256::new().chain_update(&bytes)) != item.sha256 {
                return Err(FetchError::WrongHash);
            }
            Ok(bytes)
        };
        read().map_err(|error| named(&item.display_name, error))
    }

    /// The caller fetches first, so a missing file here was deleted or damaged since.
    fn open(&self, item: &Component, cancel: &Cancel) -> Result<File, FetchError> {
        let file = self.cache.use_blob(&item.sha256, item.size, cancel)?;
        file.ok_or(FetchError::Storage(io::ErrorKind::NotFound))
    }
}

fn named(name: &str, error: FetchError) -> FetchFailure {
    FetchFailure { name: Some(name.to_owned()), error }
}

/// Copies a whole download and compares the bytes that it writes with the catalogue.
fn copy(
    from: &mut File,
    to: &Path,
    item: &Component,
    cancel: &Cancel,
    count: &mut dyn FnMut(u64),
) -> Result<(), FetchError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut to = OpenOptions::new().write(true).create_new(true).open(to)?;
    let mut buffer = vec![0; BUFFER];
    let mut hasher = Sha256::new();
    loop {
        cancel.check()?;
        let bytes = read_some(from, &mut buffer)?;
        if bytes.is_empty() {
            break;
        }
        io::Write::write_all(&mut to, bytes)?;
        hasher.update(bytes);
        count(bytes.len() as u64);
    }
    if finish(hasher) == item.sha256 { Ok(()) } else { Err(UnpackProblem::WrongTree.into()) }
}
