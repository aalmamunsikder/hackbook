//! Keeps the downloads in the cache of the app, so that the app finds them there.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use hackbook_fetch::maintainer::measure_file;
use hackbook_fetch::{Cache, Cancel, HttpsUrl};
use hackbook_types::Sha256Hash;
use serde::{Deserialize, Serialize};

use crate::github::{Asset, GitHub};
use crate::{Naming, Stop};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bytes {
    pub size: u64,
    pub sha256: Sha256Hash,
}

pub struct Store {
    cache: Cache,
    /// Which address gave which file.
    seen: BTreeMap<String, Bytes>,
    seen_file: PathBuf,
}

impl Store {
    pub fn open(data: &Path, answers: &Path) -> Result<Store, Stop> {
        let cache = Cache::open(data).named("the data folder")?;
        fs::create_dir_all(answers).named("the answers")?;
        let seen_file = answers.join("seen.json");
        let seen = match fs::read(&seen_file) {
            Ok(json) => serde_json::from_slice(&json).named("seen.json")?,
            Err(_) => BTreeMap::new(),
        };
        Ok(Store { cache, seen, seen_file })
    }

    fn blob(&self, sha256: &Sha256Hash) -> PathBuf {
        let name = sha256.to_string();
        self.cache.root().join("cache/blobs").join(name.get(..2).unwrap_or_default()).join(name)
    }

    /// The file behind a fixed address, and whether it had to be downloaded. `known` is what
    /// the last catalogue says about this address. A fixed address must always give the same
    /// bytes, so any difference is an error.
    pub fn file(
        &mut self,
        url: &HttpsUrl,
        published: Option<Asset>,
        known: Option<Bytes>,
        github: &GitHub<'_>,
    ) -> Result<(Bytes, PathBuf, bool), Stop> {
        let known = known.or_else(|| self.seen.get(url.as_str()).copied());
        let agrees = |bytes: Bytes| {
            published.is_none_or(|p| p.size == bytes.size && p.sha256.is_none_or(|hash| hash == bytes.sha256))
                && known.is_none_or(|known| known == bytes)
        };
        let expected = known.or_else(|| {
            let published = published?;
            Some(Bytes { size: published.size, sha256: published.sha256? })
        });
        if let Some(bytes) = expected {
            if !agrees(bytes) {
                return Err(Stop(format!("{}: GitHub publishes another hash than before", url.as_str())));
            }
            // Hashes the whole file.
            if self.cache.use_blob(&bytes.sha256, bytes.size, &Cancel::new()).named(url.as_str())?.is_some() {
                self.remember(url, bytes)?;
                return Ok((bytes, self.blob(&bytes.sha256), false));
            }
        }
        let part = self.cache.root().join("partial/catalogue-tool.part");
        let mut to = File::create(&part).named("the download")?;
        io::copy(&mut github.download(url)?, &mut to).named(url.as_str())?;
        drop(to);
        let (size, sha256) = measure_file(&part).named("the download")?;
        let bytes = Bytes { size, sha256 };
        if !agrees(bytes) {
            fs::remove_file(&part).named("the download")?;
            return Err(Stop(format!("{}: the file is not the published one", url.as_str())));
        }
        let blob = self.blob(&sha256);
        fs::create_dir_all(blob.parent().unwrap_or(&blob)).named("the cache")?;
        fs::rename(&part, &blob).named("the cache")?;
        // The app must accept what lies there.
        let found = self.cache.use_blob(&sha256, size, &Cancel::new()).named("the cache")?;
        found.named("the cache does not find the file again")?;
        self.remember(url, bytes)?;
        Ok((bytes, blob, true))
    }

    fn remember(&mut self, url: &HttpsUrl, bytes: Bytes) -> Result<(), Stop> {
        if self.seen.insert(url.as_str().to_owned(), bytes) != Some(bytes) {
            let json = serde_json::to_vec_pretty(&self.seen).named("seen.json")?;
            fs::write(&self.seen_file, json).named("seen.json")?;
        }
        Ok(())
    }
}
