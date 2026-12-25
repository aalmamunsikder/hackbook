//! macOS from Apple, for the installer stick (07, section 4).
//!
//! The image goes from Apple straight to the user's PC. Nothing of it is kept or
//! passed on by us. Apple's signature proves that Apple made the image. It does not
//! prove which macOS is inside, so call it "requested" (rule R9).
//!
//! The way of an app:
//! 1. [`RecoveryFetcher::here`]: is an image on this PC already? If not, the catalogue has
//!    the size that Apple's image had for us, for "about 884 MB".
//! 2. The user reads the notice and presses the button: [`LicenceNoticeAccepted`].
//! 3. [`RecoveryFetcher::offer`] asks Apple for the exact size.
//! 4. [`RecoveryFetcher::fetch`] gives a [`VerifiedRecovery`] with the two checked files.
//! 5. Whoever copies them to a stick reads them there again with [`check_copy`].

mod chunklist;
mod full;
mod key;
mod loader;
mod protocol;
pub mod texts;

#[cfg(test)]
mod full_tests;
#[cfg(test)]
mod tests;

use std::fmt;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use hackbook_types::{ComponentId, MacRelease, Message, Sha256Hash};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use chunklist::{Chunk, Chunklist, UncheckedList, MAX_IMAGE};
pub use full::{full_exists, FullFetcher, FullOffer, VerifiedFull};
pub use key::{AppleEfiKey, OsRandom};

use crate::cache::{
    flush_folder, folders, is_plain_file, make_folder, read_plain, remove, write_whole,
};
use crate::download::looks_like_html;
use crate::http::send_and_follow;
use crate::progress::Meter;
use crate::tree::{finish, read_bytes};
use crate::{
    Cache, Cancel, Catalogue, Clock, DiskSpace, FetchError, FetchFailure, FetchStage, Http, Progress, RecoveryRow,
    SeenRecovery,
};
use loader::{read_chunk, Loader, Tries};
use protocol::{read_answer_bytes, Location};

const IMAGE: &str = "BaseSystem.dmg";
/// So often, with this pause, before a file counts as held by somebody else for good.
const PATIENCE: u32 = 10;
const PAUSE: std::time::Duration = std::time::Duration::from_millis(200);

const MAX_LIST: u64 = 1024 * 1024;
/// Worth one more try: plain `http` has no protection against a damaged part.
const DAMAGED: FetchError = FetchError::AppleSignature("a part of the image");
/// Images that stay on the PC (rule C5).
const KEEP: usize = 2;

/// Checks Apple's signature: RSA with 2048 bits, PKCS#1 v1.5 and SHA-256, exponent
/// 65537, and `Apple_EFI_ROM_public_key_1` from OpenCorePkg's `macrecovery.py`.
/// The key is part of the app and is never downloaded.
pub trait AppleKey: Sync {
    /// `signature` has the most significant byte first, as every RSA package expects
    /// it. Any doubt is `false`.
    fn is_valid(&self, message: &[u8], signature: &[u8; 256]) -> bool;
}

/// Random numbers of the operating system.
pub trait RandomSource: Sync {
    /// `false` if there are none. Then nothing is sent.
    fn fill(&self, bytes: &mut [u8]) -> bool;
}

/// The user has read the notice about Apple's licence and pressed the button that
/// says "download from Apple" (07, rules R1 and L4). Make one only in that place.
#[derive(Clone, Copy, Debug)]
pub struct LicenceNoticeAccepted(());

impl LicenceNoticeAccepted {
    pub fn by_the_user() -> Self {
        LicenceNoticeAccepted(())
    }
}

/// What Apple has for a release at the moment. Nothing of the image was downloaded yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryOffer {
    /// What we asked for. The answer does not say which macOS it is.
    pub requested: MacRelease,
    pub apple_product: String,
    /// The exact size of the image, from the signed list.
    pub size: u64,
    /// How much of it still has to come, by the length of the unfinished file.
    pub left: u64,
    /// The image is the one that the maintainers saw. If not, show [`other_image`].
    pub is_known: bool,
}

/// A complete image with a valid signature.
#[derive(Clone, PartialEq, Eq)]
pub struct VerifiedRecovery {
    /// What we asked for. The signature does not say which macOS it is.
    pub requested: MacRelease,
    pub apple_product: String,
    /// The image is the one that the maintainers saw. If not, show [`other_image`].
    pub is_known: bool,
    /// `BaseSystem.dmg`
    pub dmg: PathBuf,
    pub dmg_size: u64,
    pub dmg_sha256: Sha256Hash,
    /// `BaseSystem.chunklist`
    pub chunklist: PathBuf,
    pub chunklist_size: u64,
    pub chunklist_sha256: Sha256Hash,
}

/// Without the paths, because they hold the name of the user.
impl fmt::Debug for VerifiedRecovery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VerifiedRecovery({}, {}, {} bytes)", self.requested, self.apple_product, self.dmg_size)
    }
}

/// Apple has another image for this release than the one in our catalogue. It is genuine,
/// and it may hold another version of macOS (rule R9).
pub fn other_image(requested: MacRelease) -> Message {
    Message::warning("fetch.appleOtherImage").with("macos", requested).for_release(requested)
}

/// What Apple answers to one row, for the maintainers' tool. Checks the signature, and does
/// not ask for the image.
pub fn look(
    http: &dyn Http,
    random: &dyn RandomSource,
    key: &dyn AppleKey,
    row: &RecoveryRow,
    cancel: &Cancel,
) -> Result<SeenRecovery, FetchError> {
    let found = Found::ask(http, random, key, row, cancel)?;
    Ok(SeenRecovery {
        product: found.place.product.clone(),
        size: found.list.total(),
        chunklist_sha256: found.list_sha256(),
    })
}

/// Reads a copy of the image, for example from the stick: Apple's signature, every chunk,
/// and nothing after the last one. Gives size and hash of the image.
pub fn check_copy(
    chunklist: &[u8],
    image: &mut dyn Read,
    key: &dyn AppleKey,
    progress: &mut dyn FnMut(u64),
    cancel: &Cancel,
) -> Result<(u64, Sha256Hash), FetchError> {
    let list = UncheckedList::read(chunklist)?.verify(key)?;
    let mut whole = Sha256::new();
    let mut done = 0u64;
    for chunk in list.chunks() {
        whole.update(read_chunk(image, chunk, &mut |bytes| progress(done.saturating_add(bytes)), cancel)?.ok_or(DAMAGED)?);
        done = done.saturating_add(u64::from(chunk.size));
    }
    if !read_bytes(image, 1, cancel)?.is_empty() {
        return Err(FetchError::AppleSignature("the length of the image"));
    }
    Ok((list.total(), finish(whole)))
}

/// Where an image is, and its signed list.
struct Found {
    place: Location,
    list: Chunklist,
    list_bytes: Vec<u8>,
}

impl Found {
    /// The signature comes before everything else. Without it, there is no [`Found`], and
    /// the image is not even asked for.
    fn ask(
        http: &dyn Http,
        random: &dyn RandomSource,
        key: &dyn AppleKey,
        row: &RecoveryRow,
        cancel: &Cancel,
    ) -> Result<Found, FetchError> {
        let place = protocol::ask(http, random, row, cancel)?;
        let request = protocol::asset(&place.list, &place.list_token);
        let mut reply = protocol::check_status(send_and_follow(http, request, at_apple, cancel)?)?;
        let list_bytes = read_answer_bytes(&mut reply, MAX_LIST, cancel)?.ok_or(FetchError::Interrupted)?;
        if looks_like_html(&list_bytes) {
            return Err(FetchError::Portal);
        }
        let list = UncheckedList::read(&list_bytes)?.verify(key)?;
        Ok(Found { place, list, list_bytes })
    }

    fn list_sha256(&self) -> Sha256Hash {
        hash(&self.list_bytes)
    }
}

/// `info.json` next to an image. It only says what to look for: signature and hashes
/// are checked again on every use.
#[derive(Serialize, Deserialize)]
struct Info {
    requested: MacRelease,
}

pub struct RecoveryFetcher<'a> {
    pub catalogue: &'a Catalogue,
    pub cache: &'a Cache,
    pub http: &'a dyn Http,
    pub clock: &'a dyn Clock,
    pub space: &'a dyn DiskSpace,
    pub random: &'a dyn RandomSource,
    pub key: &'a dyn AppleKey,
}

impl RecoveryFetcher<'_> {
    /// The size of an image that is on this PC already. Quick, and not a proof:
    /// [`RecoveryFetcher::fetch`] checks it.
    pub fn here(&self, macos: MacRelease) -> Option<u64> {
        let folders = folders(&self.cache.recovery_folder()).ok()?;
        let folder = folders.into_iter().find(|folder| is_for(folder, macos))?;
        let dmg = folder.join("BaseSystem.dmg");
        is_plain_file(&dmg).then(|| fs::metadata(dmg).ok())?.map(|meta| meta.len())
    }

    /// The image from an earlier download, checked from start to end. A damaged one is
    /// deleted. Needs no network.
    pub fn cached(
        &self,
        macos: MacRelease,
        progress: &dyn Progress,
        cancel: &Cancel,
    ) -> Result<Option<VerifiedRecovery>, FetchFailure> {
        let _turn = self.cache.recovery_turn(cancel)?;
        self.find(macos, progress, cancel)
    }

    /// [`RecoveryFetcher::cached`] for a thread that has its turn.
    fn find(
        &self,
        macos: MacRelease,
        progress: &dyn Progress,
        cancel: &Cancel,
    ) -> Result<Option<VerifiedRecovery>, FetchFailure> {
        let row = self.row(macos)?;
        for folder in folders(&self.cache.recovery_folder())? {
            if !is_for(&folder, macos) {
                continue;
            }
            let size = fs::metadata(folder.join("BaseSystem.dmg")).ok().map(|meta| meta.len());
            let mut meter = Meter::start(progress, self.clock, FetchStage::Check, None, size);
            let result = self.check(&folder, row, &mut meter, cancel);
            match meter.finish(result) {
                Ok(found) => return Ok(Some(found)),
                Err(FetchError::Cancelled) => return Err(FetchError::Cancelled.into()),
                // Only a damaged one is deleted. If it could not be read right now, it is worth another try: it can be
                // many gigabytes.
                Err(error @ FetchError::Storage(kind)) if kind != ErrorKind::NotFound => return Err(error.into()),
                Err(_) => fs::remove_dir_all(&folder).map_err(FetchError::from)?,
            }
        }
        Ok(None)
    }

    /// Asks Apple what it has for this release, without downloading the image.
    pub fn offer(
        &self,
        macos: MacRelease,
        _: LicenceNoticeAccepted,
        cancel: &Cancel,
    ) -> Result<RecoveryOffer, FetchFailure> {
        let row = self.row(macos)?;
        let found = self.loader().with_retries(cancel, |_| Found::ask(self.http, self.random, self.key, row, cancel));
        let found = found.map_err(|error| named(macos, error))?;
        let size = found.list.total();
        let have = fs::symlink_metadata(self.part(&found)).map_or(0, |meta| meta.len());
        Ok(RecoveryOffer {
            requested: macos,
            apple_product: found.place.product.clone(),
            size,
            left: size.saturating_sub(have),
            is_known: is_known(row, &found.list_sha256()),
        })
    }

    /// Gives the cached image, or downloads one from Apple. A second call at the same time
    /// waits for the first one, and then finds its image.
    pub fn fetch(
        &self,
        macos: MacRelease,
        _: LicenceNoticeAccepted,
        progress: &dyn Progress,
        cancel: &Cancel,
    ) -> Result<VerifiedRecovery, FetchFailure> {
        let _turn = self.cache.recovery_turn(cancel)?;
        if let Some(found) = self.find(macos, progress, cancel)? {
            return Ok(found);
        }
        let row = self.row(macos)?;
        let mut meter = Meter::start(progress, self.clock, FetchStage::Recovery, None, None);
        let result = self.loader().with_retries(cancel, |tries| self.once(row, tries, &mut meter, cancel));
        meter.finish(result).map_err(|error| named(macos, error))
    }

    fn loader(&self) -> Loader<'_> {
        Loader { cache: self.cache, http: self.http, clock: self.clock, space: self.space }
    }

    fn row(&self, macos: MacRelease) -> Result<&RecoveryRow, FetchError> {
        let no_row = || FetchError::NotInCatalogue(ComponentId::from_static("macos-recovery"));
        self.catalogue.recovery_row(macos).ok_or_else(no_row)
    }

    /// An image is withdrawn by the hash of its list (rule T6).
    fn not_revoked(&self, list: &Sha256Hash) -> Result<(), FetchError> {
        if self.cache.is_revoked(list) { Err(FetchError::Revoked) } else { Ok(()) }
    }

    /// The unfinished image. Its name holds the hash of the list, so it can only be
    /// continued with exactly the same list.
    fn part(&self, found: &Found) -> PathBuf {
        self.cache.part(&format!("recovery-{}", found.list_sha256()))
    }

    fn once(
        &self,
        row: &RecoveryRow,
        tries: &mut Tries,
        meter: &mut Meter<'_>,
        cancel: &Cancel,
    ) -> Result<VerifiedRecovery, FetchError> {
        let found = Found::ask(self.http, self.random, self.key, row, cancel)?;
        self.not_revoked(&found.list_sha256())?;
        meter.set_total(found.list.total());
        let part = self.part(&found);
        take_back(&part, IMAGE);
        let request = protocol::asset(&found.place.image, &found.place.image_token);
        let sha256 = self.loader().fill(&found.list, request, &part, tries, meter, cancel);
        self.store(row, &found, &part, sha256?)
    }

    /// Puts the three files into a new folder and gives it its name at the end, so a
    /// half-finished one is never found.
    fn store(
        &self,
        row: &RecoveryRow,
        found: &Found,
        part: &Path,
        dmg_sha256: Sha256Hash,
    ) -> Result<VerifiedRecovery, FetchError> {
        let info = Info { requested: row.macos };
        let new = part.with_extension("new");
        remove_all(&new)?;
        fs::create_dir(&new)?;
        write_whole(&new.join("BaseSystem.chunklist"), &found.list_bytes)?;
        write_whole(&new.join("info.json"), &serde_json::to_vec(&info).unwrap_or_default())?;
        with_patience(|| fs::rename(part, new.join(IMAGE)))?;
        flush_folder(&new);
        let parent = self.cache.recovery_folder();
        make_folder(&parent)?;
        let folder = parent.join(&found.place.product);
        give_name(part, IMAGE, &folder)?;
        flush_folder(&parent);
        // The new one is there. An old one that can't be deleted now goes the next time.
        let _ = self.keep_newest(&folder);
        Ok(verified(&folder, row, &found.list_bytes, found.list.total(), dmg_sha256))
    }

    /// Deletes the oldest images. `newest` always stays.
    fn keep_newest(&self, newest: &Path) -> Result<(), FetchError> {
        let mut others = folders(&self.cache.recovery_folder())?;
        others.retain(|folder| folder != newest && is_plain_file(&folder.join("info.json")));
        let time = |folder: &PathBuf| fs::metadata(folder.join("info.json")).and_then(|meta| meta.modified()).ok();
        others.sort_by_key(|folder| std::cmp::Reverse(time(folder).unwrap_or(SystemTime::UNIX_EPOCH)));
        for old in others.iter().skip(KEEP.saturating_sub(1)) {
            fs::remove_dir_all(old)?;
        }
        Ok(())
    }

    fn check(
        &self,
        folder: &Path,
        row: &RecoveryRow,
        meter: &mut Meter<'_>,
        cancel: &Cancel,
    ) -> Result<VerifiedRecovery, FetchError> {
        let (list, dmg) = (folder.join("BaseSystem.chunklist"), folder.join("BaseSystem.dmg"));
        if !is_plain_file(&list) || !is_plain_file(&dmg) {
            return Err(FetchError::AppleSignature("a file is missing"));
        }
        let list_bytes = read_bytes(&mut File::open(list)?, MAX_LIST, cancel)?;
        self.not_revoked(&hash(&list_bytes))?;
        let count = &mut |bytes| meter.at(bytes);
        let (size, sha256) = check_copy(&list_bytes, &mut File::open(dmg)?, self.key, count, cancel)?;
        Ok(verified(folder, row, &list_bytes, size, sha256))
    }
}

fn verified(folder: &Path, row: &RecoveryRow, list: &[u8], dmg_size: u64, dmg_sha256: Sha256Hash) -> VerifiedRecovery {
    let chunklist_sha256 = hash(list);
    VerifiedRecovery {
        requested: row.macos,
        apple_product: folder.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        is_known: is_known(row, &chunklist_sha256),
        dmg: folder.join("BaseSystem.dmg"),
        dmg_size,
        dmg_sha256,
        chunklist: folder.join("BaseSystem.chunklist"),
        chunklist_size: list.len() as u64,
        chunklist_sha256,
    }
}

/// The same signed list means the same image, byte for byte.
fn is_known(row: &RecoveryRow, list: &Sha256Hash) -> bool {
    row.seen.as_ref().is_some_and(|seen| seen.chunklist_sha256 == *list)
}

/// The folder holds the image that we asked for with this release.
fn is_for(folder: &Path, macos: MacRelease) -> bool {
    let info = read_plain(&folder.join("info.json"), 4096);
    info.and_then(|text| serde_json::from_slice::<Info>(&text).ok()).is_some_and(|info| info.requested == macos)
}

fn named(macos: MacRelease, error: FetchError) -> FetchFailure {
    FetchFailure { name: Some(macos.to_string()), error }
}

fn hash(bytes: &[u8]) -> Sha256Hash {
    Sha256Hash(Sha256::digest(bytes).into())
}

/// Removes a folder and everything in it. A link goes away itself, and nothing else.
/// A virus scanner reads new files, and on Windows nobody can rename them in that moment.
fn with_patience(mut work: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    for _ in 0..PATIENCE {
        if work().is_ok() {
            return Ok(());
        }
        std::thread::sleep(PAUSE);
    }
    work()
}

/// The last step of a download: the folder with everything gets its real name. If that fails, the image goes back
/// to its place among the unfinished ones, so that nobody has to download many gigabytes again.
fn give_name(part: &Path, image: &str, folder: &Path) -> Result<(), FetchError> {
    let new = part.with_extension("new");
    let done = remove_all(folder).and_then(|()| Ok(with_patience(|| fs::rename(&new, folder))?));
    if done.is_err() {
        take_back(part, image);
    }
    done
}

/// Also for a PC that was switched off between the two steps. The image is checked again before it is used.
fn take_back(part: &Path, image: &str) {
    let moved = part.with_extension("new").join(image);
    if fs::symlink_metadata(part).is_err() && is_plain_file(&moved) {
        let _ = with_patience(|| fs::rename(&moved, part));
    }
}

fn remove_all(path: &Path) -> Result<(), FetchError> {
    if !fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
        return remove(path);
    }
    Ok(fs::remove_dir_all(path)?)
}

fn at_apple(url: &crate::WebUrl) -> bool {
    url.host().ends_with(".apple.com")
}
