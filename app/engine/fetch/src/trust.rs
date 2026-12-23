//! Which catalogue is used, and how a newer one is accepted (07, section 3.2).

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use hackbook_types::{Bytes, Sha256Hash};
use serde::{Deserialize, Serialize};

use crate::address::may_redirect;
use crate::cache::{is_plain_file, is_there, read_plain, write_whole};
use crate::http::send_and_follow;
use crate::{
    AppVersion, Cache, Cancel, Catalogue, CatalogueProblem, CatalogueStatus, Clock, Http, HttpsUrl, Request, BUILT_IN,
    MAX_CATALOGUE_BYTES,
};

/// Checks the Ed25519 signature of a catalogue against the public keys in the app,
/// a current one and a spare one (07, rule T1). The app has to supply it: this crate
/// chooses no cryptography package beyond SHA-256.
pub trait SignatureCheck: Sync {
    /// `message` is the exact text of the file. Any doubt is `false`.
    fn is_valid(&self, message: &[u8], signature: &[u8]) -> bool;
}

/// Accepts nothing. For an app without keys: it uses its built-in template and can't
/// be updated.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoKeys;

impl SignatureCheck for NoKeys {
    fn is_valid(&self, _: &[u8], _: &[u8]) -> bool {
        false
    }
}

/// What this app can work with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSupport {
    pub version: AppVersion,
    pub config_schemas: Vec<String>,
}

/// The text of a catalogue and its signature.
#[derive(Clone, Copy, Debug)]
pub struct Signed<'a> {
    pub json: &'a [u8],
    pub signature: &'a [u8],
}

impl Signed<'static> {
    /// The template in this crate. It has no signature, and it needs none: it holds
    /// nothing that could be used.
    pub const TEMPLATE: Signed<'static> = Signed { json: BUILT_IN, signature: &[] };
}

/// Where a newer catalogue is published. Not decided yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefreshSource {
    pub catalogue: HttpsUrl,
    /// The raw signature, 64 bytes.
    pub signature: HttpsUrl,
}

/// How a refresh ended. None of these stops the user (07, rule T3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refresh {
    /// Accepted and saved. Running jobs keep the one they started with (rule T5).
    Updated,
    AlreadyNewest,
    /// No connection, or no usable answer. Try again another day.
    NotReached,
    /// For the advanced view and the log.
    Refused(CatalogueProblem),
}

/// Holds the best catalogue that we have.
#[derive(Clone, Debug)]
pub struct CatalogueStore {
    current: Catalogue,
    revoked: BTreeSet<Sha256Hash>,
    etag: Option<String>,
    /// Why the saved copy was not used, if there is a reason.
    pub saved_problem: Option<CatalogueProblem>,
    /// A list of withdrawn files was damaged once, so [`CatalogueStore::revoked`] may miss
    /// some. Every start reports it, because nothing can bring them back.
    pub revoked_incomplete: bool,
}

/// The saved copy. One file, so that text and signature always belong together.
#[derive(Serialize, Deserialize)]
struct Saved {
    etag: Option<String>,
    signature: Bytes,
    /// Kept as text, because the signature is for these exact characters.
    catalogue: String,
}

/// The most that is read of the list of withdrawn files: space for about 250,000.
const MAX_REVOKED_BYTES: usize = 16 * 1024 * 1024;

/// Rule T4, without the sequence number.
fn accept(signed: Signed<'_>, keys: &dyn SignatureCheck, support: &AppSupport) -> Result<Catalogue, CatalogueProblem> {
    if signed.json.len() > MAX_CATALOGUE_BYTES {
        return Err(CatalogueProblem::TooBig);
    }
    if !keys.is_valid(signed.json, signed.signature) {
        return Err(CatalogueProblem::Signature);
    }
    // Only now is the text worth reading.
    let catalogue = Catalogue::parse(signed.json)?;
    if catalogue.status != CatalogueStatus::Published {
        return Err(CatalogueProblem::Template);
    }
    if catalogue.min_app_version > support.version || !support.config_schemas.contains(&catalogue.config_schema) {
        return Err(CatalogueProblem::NeedsNewerApp);
    }
    Ok(catalogue)
}

impl CatalogueStore {
    /// Loads the built-in and the saved copy, checks both signatures, and uses the one
    /// with the higher sequence (rule T2). Only a bad built-in copy is an error.
    pub fn open(
        cache: &Cache,
        built_in: Signed<'_>,
        keys: &dyn SignatureCheck,
        support: &AppSupport,
    ) -> Result<CatalogueStore, CatalogueProblem> {
        let current = match Catalogue::parse(built_in.json) {
            Ok(catalogue) if catalogue.status == CatalogueStatus::Template => catalogue,
            _ => accept(built_in, keys, support)?,
        };
        let mut revoked = current.revoked_sha256.clone();
        let path = cache.revoked_file();
        let list = read_revoked(&path);
        revoked.extend(list.hashes);
        if list.damaged {
            // Out of the way, so that a new list can be saved. If this fails, there is no new one.
            if let Some(free) = cache.damaged_revoked_files().find(|path| !is_there(path)) {
                let _ = fs::rename(&path, free);
            }
        }
        let mut revoked_incomplete = list.damaged;
        for old in cache.damaged_revoked_files().filter(|path| is_there(path)) {
            revoked_incomplete = true;
            revoked.extend(read_revoked(&old).hashes);
        }
        let mut store = CatalogueStore { current, revoked, etag: None, saved_problem: None, revoked_incomplete };
        let path = cache.catalogue_file();
        if is_plain_file(&path) {
            let saved = fs::File::open(&path)
                .map_err(|error| error.to_string())
                // The text grows a little when it is written as JSON.
                .and_then(|file| read_up_to(file, MAX_CATALOGUE_BYTES * 2).ok_or_else(|| "too large".into()))
                .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).map_err(|error| error.to_string()));
            let loaded = saved.map_err(CatalogueProblem::Unreadable).and_then(|saved| {
                let signed = Signed { json: saved.catalogue.as_bytes(), signature: &saved.signature };
                Ok((accept(signed, keys, support)?, saved.etag))
            });
            match loaded {
                Ok((catalogue, etag)) => store.take(catalogue, etag),
                Err(problem) => store.saved_problem = Some(problem),
            }
        }
        // The next version of the app may have a built-in catalogue without them.
        store.save_revoked(cache);
        Ok(store)
    }

    /// Give a job its own clone, so that a refresh can't change it halfway.
    pub fn current(&self) -> &Catalogue {
        &self.current
    }

    /// Every hash that any accepted catalogue has withdrawn, also before the last start
    /// and even if later catalogues don't repeat it. Pass it to [`Cache::revoke`].
    pub fn revoked(&self) -> &BTreeSet<Sha256Hash> {
        &self.revoked
    }

    fn take(&mut self, catalogue: Catalogue, etag: Option<String>) {
        self.revoked.extend(&catalogue.revoked_sha256);
        if catalogue.sequence > self.current.sequence {
            self.current = catalogue;
            self.etag = etag;
        }
    }

    /// Not signed, but it can only refuse files, never allow one. If this fails, the
    /// list stays complete until the app ends, and the next call tries again. A list that
    /// can't be read is never replaced: it may have more than we know.
    fn save_revoked(&self, cache: &Cache) {
        let path = cache.revoked_file();
        let saved = read_revoked(&path);
        if saved.damaged || saved.hashes == self.revoked {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec(&self.revoked) {
            let _ = write_whole(&path, &bytes);
        }
    }

    /// Asks for a newer catalogue, for at most ten seconds. The app calls this at
    /// most once a day, and when the user asks for it.
    pub fn refresh(
        &mut self,
        cache: &Cache,
        http: &dyn Http,
        clock: &dyn Clock,
        source: &RefreshSource,
        keys: &dyn SignatureCheck,
        support: &AppSupport,
    ) -> Refresh {
        let end = clock.now().saturating_add(Duration::from_secs(10));
        let get = |url: &HttpsUrl, etag: Option<&String>, most: usize| -> Option<(Option<String>, Option<Vec<u8>>)> {
            let mut request = Request::get(url.web());
            request.time_limit = Some(end.saturating_sub(clock.now())).filter(|left| !left.is_zero());
            request.time_limit?;
            request.headers.extend(etag.map(|etag| ("If-None-Match", etag.clone())));
            let reply = send_and_follow(http, request, |next| may_redirect(url.host(), next.host()), &Cancel::new());
            let reply = reply.ok()?;
            let etag = reply.headers.get("etag").filter(|etag| etag.len() <= 256).map(str::to_owned);
            match reply.status {
                200 => Some((etag, Some(read_up_to(reply.body, most)?))),
                304 => Some((etag, None)),
                _ => None,
            }
        };
        let (etag, json) = match get(&source.catalogue, self.etag.as_ref(), MAX_CATALOGUE_BYTES) {
            Some((etag, Some(json))) => (etag, json),
            Some((_, None)) => return Refresh::AlreadyNewest,
            None => return Refresh::NotReached,
        };
        let Some((_, Some(signature))) = get(&source.signature, None, 1024) else { return Refresh::NotReached };
        let catalogue = match accept(Signed { json: &json, signature: &signature }, keys, support) {
            Ok(catalogue) if catalogue.sequence > self.current.sequence => catalogue,
            Ok(catalogue) if catalogue == self.current => return Refresh::AlreadyNewest,
            Ok(_) => return Refresh::Refused(CatalogueProblem::NotNewer),
            Err(problem) => return Refresh::Refused(problem),
        };
        let text = String::from_utf8_lossy(&json).into_owned();
        let saved = Saved { etag: etag.clone(), signature: signature.into(), catalogue: text };
        if let Ok(bytes) = serde_json::to_vec(&saved) {
            // Without the saved copy, the next start uses the older one. No harm.
            let _ = write_whole(&cache.catalogue_file(), &bytes);
        }
        self.saved_problem = None;
        self.take(catalogue, etag);
        self.save_revoked(cache);
        Refresh::Updated
    }
}

struct RevokedList {
    hashes: BTreeSet<Sha256Hash>,
    /// It is there, and at least a part of it can't be read.
    damaged: bool,
}

/// No file is an empty list. From a damaged one we take every hash that is still whole.
fn read_revoked(path: &Path) -> RevokedList {
    if !is_there(path) {
        return RevokedList { hashes: BTreeSet::new(), damaged: false };
    }
    let bytes = read_plain(path, MAX_REVOKED_BYTES).unwrap_or_default();
    match serde_json::from_slice(&bytes) {
        Ok(hashes) => RevokedList { hashes, damaged: false },
        Err(_) => {
            let words = bytes.split(|byte| !byte.is_ascii_hexdigit());
            let hashes = words.filter_map(|word| std::str::from_utf8(word).ok()?.parse().ok()).collect();
            RevokedList { hashes, damaged: true }
        }
    }
}

/// `None` if there is more than `most`, or if reading fails.
pub(crate) fn read_up_to(from: impl Read, most: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let limit = u64::try_from(most).ok()?.checked_add(1)?;
    from.take(limit).read_to_end(&mut bytes).ok()?;
    if bytes.len() > most { None } else { Some(bytes) }
}
