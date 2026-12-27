//! The whole installer of macOS from Apple, so that the installation needs no internet.
//!
//! Apple's list of software updates names it for every Mac. Its address is the one that macOS itself uses. The list has
//! the size of the file and the address of the hashes of its parts, both over `https`. The oldest three releases have
//! another form of installer, which we don't make yet.

use std::fmt;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use hackbook_plist::{path, Document, Entry, Value};
use hackbook_types::MacRelease;
use serde::{Deserialize, Serialize};

use super::loader::{read_chunk, Loader, Tries};
use super::{at_apple, hash, named, protocol, remove_all, Chunklist, LicenceNoticeAccepted, DAMAGED, give_name, take_back, with_patience};
use crate::cache::{flush_folder, folders, is_plain_file, make_folder, read_plain, write_whole};
use crate::download::looks_like_html;
use crate::http::send_and_follow;
use crate::progress::Meter;
use crate::tree::read_bytes;
use crate::{Cache, Cancel, Clock, DiskSpace, FetchError, FetchFailure, FetchStage, Http, Progress, Request, WebUrl};

/// Every release up to macOS 26 is in it.
const LIST: &str = "https://swscan.apple.com/content/catalogs/others/index-26-15-14-13-12-10.16-10.15-10.14-10.13-10.12-10.11-10.10-10.9-mountainlion-lion-snowleopard-leopard.merged-1.sucatalog";
const MAX_LIST: u64 = 16 * 1024 * 1024;
const MAX_TEXT: u64 = 1024 * 1024;
const PACKAGE: &str = "InstallAssistant.pkg";
/// Real ones have 12 to 19 GB.
const MAX_SIZE: u64 = 40_000_000_000;

/// Whether there is a whole installer that we can use for this release.
pub fn full_exists(macos: MacRelease) -> bool {
    macos >= MacRelease::BigSur
}

/// The newest installer that Apple has for a release. Nothing of it was downloaded yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullOffer {
    pub requested: MacRelease,
    /// `15.7.2` and `24G325`
    pub version: String,
    pub build: String,
    pub size: u64,
    /// How much of it still has to come.
    pub left: u64,
    product: String,
    file: WebUrl,
    parts: Vec<u8>,
}

/// A complete installer. All its parts are as Apple's server says.
#[derive(Clone, PartialEq, Eq)]
pub struct VerifiedFull {
    pub requested: MacRelease,
    pub version: String,
    pub build: String,
    /// `InstallAssistant.pkg`
    pub package: PathBuf,
    pub size: u64,
}

/// Without the path, because it holds the name of the user.
impl fmt::Debug for VerifiedFull {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VerifiedFull({}, {}, {} bytes)", self.version, self.build, self.size)
    }
}

#[derive(Serialize, Deserialize)]
struct Info {
    requested: MacRelease,
    version: String,
    build: String,
}

pub struct FullFetcher<'a> {
    pub cache: &'a Cache,
    pub http: &'a dyn Http,
    pub clock: &'a dyn Clock,
    pub space: &'a dyn DiskSpace,
}

impl FullFetcher<'_> {
    /// Version and size of an installer that is on this PC already. Quick, and not a proof.
    pub fn here(&self, macos: MacRelease) -> Option<(String, u64)> {
        self.kept(macos).into_iter().find_map(|(folder, info)| Some((info.version, fs::metadata(folder.join(PACKAGE)).ok()?.len())))
    }

    /// The one on this PC, checked from start to end. Asks nobody.
    pub fn cached(&self, macos: MacRelease, progress: &dyn Progress, cancel: &Cancel) -> Result<Option<VerifiedFull>, FetchFailure> {
        let _turn = self.cache.recovery_turn(cancel)?;
        self.checked(macos, progress, cancel)
    }

    /// Asks Apple what it has, without downloading the installer.
    pub fn offer(&self, macos: MacRelease, _: LicenceNoticeAccepted, cancel: &Cancel) -> Result<FullOffer, FetchFailure> {
        let offer = self.loader().with_retries(cancel, |_| self.ask(macos, cancel));
        offer.map_err(|error| named(macos, error))
    }

    /// Gives the one on this PC, or brings it from Apple. What was there after a break is continued.
    pub fn fetch(
        &self,
        macos: MacRelease,
        _: LicenceNoticeAccepted,
        progress: &dyn Progress,
        cancel: &Cancel,
    ) -> Result<VerifiedFull, FetchFailure> {
        let _turn = self.cache.recovery_turn(cancel)?;
        if let Some(found) = self.checked(macos, progress, cancel)? {
            return Ok(found);
        }
        let mut meter = Meter::start(progress, self.clock, FetchStage::Recovery, None, None);
        let result = self.loader().with_patience(cancel, &mut meter, |tries, meter| self.once(macos, tries, meter, cancel));
        meter.finish(result).map_err(|error| named(macos, error))
    }

    fn loader(&self) -> Loader<'_> {
        Loader { cache: self.cache, http: self.http, clock: self.clock, space: self.space }
    }

    fn folder(&self) -> PathBuf {
        self.cache.full_folder()
    }

    fn kept(&self, macos: MacRelease) -> Vec<(PathBuf, Info)> {
        let info = |folder: PathBuf| {
            let info: Info = serde_json::from_slice(&read_plain(&folder.join("info.json"), 4096)?).ok()?;
            (info.requested == macos && is_plain_file(&folder.join(PACKAGE))).then_some((folder, info))
        };
        folders(&self.folder()).unwrap_or_default().into_iter().filter_map(info).collect()
    }

    /// Reads all of it. A damaged one is deleted.
    fn checked(&self, macos: MacRelease, progress: &dyn Progress, cancel: &Cancel) -> Result<Option<VerifiedFull>, FetchFailure> {
        for (folder, info) in self.kept(macos) {
            let package = folder.join(PACKAGE);
            let size = fs::metadata(&package).ok().map(|meta| meta.len());
            let mut meter = Meter::start(progress, self.clock, FetchStage::Check, None, size);
            let result = check(&folder, &mut meter, cancel);
            match meter.finish(result) {
                Ok(size) => {
                    let Info { requested, version, build } = info;
                    return Ok(Some(VerifiedFull { requested, version, build, package, size }));
                }
                Err(FetchError::Cancelled) => return Err(FetchError::Cancelled.into()),
                // Only a damaged one is deleted. If it could not be read right now, it is worth another try: it can be
                // many gigabytes.
                Err(error @ FetchError::Storage(kind)) if kind != ErrorKind::NotFound => return Err(error.into()),
                Err(_) => fs::remove_dir_all(&folder).map_err(FetchError::from)?,
            }
        }
        Ok(None)
    }

    fn get(&self, url: &WebUrl, most: u64, cancel: &Cancel) -> Result<Vec<u8>, FetchError> {
        let reply = send_and_follow(self.http, Request::get(url), |next| next.is_secure() && at_apple(next), cancel)?;
        let bytes = protocol::read_answer_bytes(&mut protocol::check_status(reply)?, most, cancel)?;
        let bytes = bytes.ok_or(FetchError::Apple("the length of the answer"))?;
        if looks_like_html(&bytes) { Err(FetchError::Portal) } else { Ok(bytes) }
    }

    fn ask(&self, macos: MacRelease, cancel: &Cancel) -> Result<FullOffer, FetchError> {
        let list = WebUrl::https(LIST).ok_or(FetchError::RefusedAddress)?;
        let list = Document::read(self.get(&list, MAX_LIST, cancel)?).map_err(|_| FetchError::Apple("the list of installers"))?;
        let found = newest(&list, macos).ok_or(FetchError::Apple("no installer for this release"))?;
        let words = self.get(&found.words, MAX_TEXT, cancel)?;
        let words = std::str::from_utf8(&words).map_err(|_| FetchError::Apple("the description of the installer"))?;
        let word = |key| value_after(words, key).ok_or(FetchError::Apple("the description of the installer"));
        let (version, build) = (word("VERSION")?, word("BUILD")?);
        let of_this = |version: &str| version.split('.').next().and_then(|major| major.parse::<u8>().ok()) == Some(macos.version().major);
        if !of_this(&version) {
            return Err(FetchError::Apple("another release than the one we asked for"));
        }
        let parts = self.get(&found.parts, MAX_TEXT, cancel)?;
        if Chunklist::without_signature(&parts)?.total() != found.size {
            return Err(FetchError::AppleSignature("the length of the installer"));
        }
        let have = fs::symlink_metadata(self.part(&parts)).map_or(0, |meta| meta.len());
        let left = found.size.saturating_sub(have);
        Ok(FullOffer { requested: macos, version, build, size: found.size, left, product: found.product, file: found.file, parts })
    }

    fn part(&self, parts: &[u8]) -> PathBuf {
        self.cache.part(&format!("recovery-{}", hash(parts)))
    }

    fn once(&self, macos: MacRelease, tries: &mut Tries, meter: &mut Meter<'_>, cancel: &Cancel) -> Result<VerifiedFull, FetchError> {
        let offer = self.ask(macos, cancel)?;
        let list = Chunklist::without_signature(&offer.parts)?;
        tries.answered = true;
        meter.set_total(offer.size);
        // What is here is read once more now, and that can take a while.
        meter.go_on();
        let part = self.part(&offer.parts);
        take_back(&part, PACKAGE);
        self.loader().fill(&list, Request::get(&offer.file), &part, tries, meter, cancel)?;

        // The folder gets its name at the end, so a half-finished one is never found.
        let info = Info { requested: macos, version: offer.version.clone(), build: offer.build.clone() };
        let new = part.with_extension("new");
        remove_all(&new)?;
        fs::create_dir(&new)?;
        write_whole(&new.join("parts.chunklist"), &offer.parts)?;
        write_whole(&new.join("info.json"), &serde_json::to_vec(&info).unwrap_or_default())?;
        with_patience(|| fs::rename(&part, new.join(PACKAGE)))?;
        flush_folder(&new);
        make_folder(&self.folder())?;
        let folder = self.folder().join(&offer.product);
        give_name(&part, PACKAGE, &folder)?;
        flush_folder(&self.folder());
        // Only one stays: they are very large. One that can't be deleted now goes the next time.
        for old in folders(&self.folder())?.iter().filter(|old| **old != folder && is_plain_file(&old.join("info.json"))) {
            let _ = fs::remove_dir_all(old);
        }
        let FullOffer { version, build, size, .. } = offer;
        Ok(VerifiedFull { requested: macos, version, build, package: folder.join(PACKAGE), size })
    }
}

fn check(folder: &Path, meter: &mut Meter<'_>, cancel: &Cancel) -> Result<u64, FetchError> {
    let parts = folder.join("parts.chunklist");
    if !is_plain_file(&parts) {
        return Err(DAMAGED);
    }
    let parts = read_bytes(&mut File::open(parts)?, MAX_TEXT, cancel)?;
    let list = Chunklist::without_signature(&parts)?;
    let mut file = File::open(folder.join(PACKAGE))?;
    if file.metadata()?.len() != list.total() {
        return Err(DAMAGED);
    }
    let mut done = 0u64;
    for chunk in list.chunks() {
        read_chunk(&mut file, chunk, &mut |bytes| meter.at(done.saturating_add(bytes)), cancel)?.ok_or(DAMAGED)?;
        done = done.saturating_add(u64::from(chunk.size));
    }
    Ok(list.total())
}

/// What the list says about one installer.
struct Listed {
    product: String,
    /// `2026-12-21T19:05:42Z`, so the text can be compared.
    date: String,
    size: u64,
    file: WebUrl,
    parts: WebUrl,
    /// Its description in English, with the version.
    words: WebUrl,
}

fn newest(list: &Document, macos: MacRelease) -> Option<Listed> {
    let products = list.get(&path!["Products"]).ok()??;
    let id = format!("com.apple.pkg.InstallAssistant.macOS{}", macos.name().replace(' ', ""));
    products.keys().zip(products.items()).filter_map(|(product, entry)| listed(product, entry, &id)).max_by(|a, b| a.date.cmp(&b.date))
}

fn text(entry: Entry<'_>, path: &[&str]) -> Option<String> {
    let mut entry = entry;
    for name in path {
        entry = entry.keys().zip(entry.items()).find(|(key, _)| key == name)?.1;
    }
    match entry.value() {
        Value::Text(text) | Value::Date(text) => Some(text),
        Value::Integer(number) => Some(number.to_string()),
        _ => None,
    }
}

fn listed(product: &str, entry: Entry<'_>, id: &str) -> Option<Listed> {
    if text(entry, &["ExtendedMetaInfo", "InstallAssistantPackageIdentifiers", "SharedSupport"])? != id {
        return None;
    }
    // It becomes the name of a folder.
    if product.is_empty() || product.len() > 64 || !product.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    let url = |text: String| WebUrl::https(&text).filter(at_apple);
    let packages = entry.keys().zip(entry.items()).find(|(key, _)| *key == "Packages")?.1;
    let package = packages.items().find(|item| text(*item, &["URL"]).is_some_and(|url| url.ends_with("/InstallAssistant.pkg")))?;
    Some(Listed {
        product: product.to_owned(),
        date: text(entry, &["PostDate"])?,
        size: text(package, &["Size"])?.parse().ok().filter(|size| (1..=MAX_SIZE).contains(size))?,
        file: url(text(package, &["URL"])?)?,
        parts: url(text(package, &["IntegrityDataURL"])?)?,
        words: url(text(entry, &["Distributions", "English"])?)?,
    })
}

/// `<key>BUILD</key> <string>24G325</string>`
fn value_after(words: &str, key: &str) -> Option<String> {
    let rest = words.split_once(&format!("<key>{key}</key>"))?.1.trim_start().strip_prefix("<string>")?;
    let value = rest.split_once("</string>")?.0;
    let plain = (1..=20).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.');
    plain.then(|| value.to_owned())
}
