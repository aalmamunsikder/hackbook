//! One download with all its rules (07, section 3.4).

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::address::may_redirect;
use crate::cache::{drop_part, open_own, PartNote};
use crate::http::send_and_follow;
use crate::progress::Meter;
use crate::tree::{finish, read_some, BUFFER};
use crate::{Cache, Cancel, Clock, Component, FetchError, Http, HttpsUrl, Reply, Request, WebUrl};

/// Tries for each address without any progress.
const ATTEMPTS: u32 = 4;
/// Less than this in one try is no progress: a line that brings a few bytes each time would go on for ever.
const PROGRESS: u64 = 64 << 10;
/// Connections to one server at the same time.
const PER_HOST: usize = 2;
/// If the server asks for more patience than this, we tell the user.
pub(crate) const LONGEST_WAIT: u64 = 60;

/// Why one try did not work, and what to do next.
enum Step {
    /// Nothing will help now.
    Stop(FetchError),
    NextAddress(FetchError),
    /// Try this address again, after this many seconds if the server said so.
    Again(FetchError, Option<u64>),
    /// All bytes came and they are not the right ones.
    Wrong,
}

impl From<FetchError> for Step {
    fn from(error: FetchError) -> Self {
        Step::Stop(error)
    }
}

impl From<std::io::Error> for Step {
    fn from(error: std::io::Error) -> Self {
        Step::Stop(error.into())
    }
}

pub(crate) struct Downloader<'a> {
    pub cache: &'a Cache,
    pub http: &'a dyn Http,
    pub clock: &'a dyn Clock,
    pub hosts: Gate,
}

impl Downloader<'_> {
    /// Gets a file into the cache, or gives the best reason why not.
    pub fn get(&self, item: &Component, meter: &mut Meter<'_>, cancel: &Cancel) -> Result<(), FetchError> {
        if self.cache.is_revoked(&item.sha256) {
            return Err(FetchError::Revoked);
        }
        // Another build of this program may get the same file. It writes to the same place, so
        // we wait, and then its file is here.
        let _turn = self.cache.turn(&item.sha256, cancel)?;
        if self.cache.find_blob(&item.sha256, item.size, cancel)?.is_some() {
            return Ok(());
        }
        let part = self.cache.part(&item.sha256.to_string());
        let mut reason = None;
        for url in &item.urls {
            let mut wrong = 0u32;
            // The most that was ever here from this address, not what the last try found: without an ETag each try starts
            // again, and that must not look like progress.
            let mut furthest = if PartNote::read(&part).is_some_and(|note| note.url == *url) { length(&part) } else { 0 };
            let mut attempt = 1u32;
            while attempt <= ATTEMPTS {
                cancel.check()?;
                let step = {
                    let _slot = self.hosts.enter(url.host(), PER_HOST, cancel)?;
                    self.once(item, url, &part, meter, cancel)
                };
                let (error, wait) = match step {
                    Ok(file) => return self.cache.keep(file, &part, &item.sha256),
                    Err(Step::Stop(error)) => return Err(error),
                    Err(Step::NextAddress(error)) => {
                        remember(&mut reason, error);
                        break;
                    }
                    Err(Step::Again(error, wait)) => (error, wait),
                    Err(Step::Wrong) => {
                        drop_part(&part)?;
                        remember(&mut reason, FetchError::WrongHash);
                        wrong = wrong.saturating_add(1);
                        if wrong == 2 {
                            break;
                        }
                        attempt = attempt.saturating_add(1);
                        continue;
                    }
                };
                remember(&mut reason, error);
                // A slow connection may break often, as long as something new comes each time.
                let have = length(&part);
                if have >= furthest.saturating_add(PROGRESS) {
                    (furthest, attempt) = (have, 1);
                }
                if attempt < ATTEMPTS {
                    // 1, 3 and 9 seconds, or what the server asked for.
                    let pause = wait.unwrap_or_else(|| 3u64.saturating_pow(attempt.saturating_sub(1)));
                    self.clock.wait(Duration::from_secs(pause).saturating_add(self.clock.jitter()), cancel);
                }
                attempt = attempt.saturating_add(1);
            }
        }
        cancel.check()?;
        Err(reason.unwrap_or(FetchError::Gone))
    }

    /// The complete and right file, open and not flushed yet.
    fn once(
        &self,
        item: &Component,
        url: &HttpsUrl,
        part: &Path,
        meter: &mut Meter<'_>,
        cancel: &Cancel,
    ) -> Result<File, Step> {
        let mut file = open_own(part)?;
        let found = file.metadata()?.len();
        let note = PartNote::read(part).filter(|note| note.url == *url && note.size == item.size);
        let mut have = match &note {
            Some(_) if found < item.size => found,
            _ if found == item.size => found,
            _ => 0,
        };
        let mut reply = None;
        if have < item.size {
            let etag = note.map(|note| note.etag).filter(|_| have > 0);
            let mut answer = self.ask(url, etag.as_deref().map(|etag| (have, etag)), cancel)?;
            if !continues(&answer, have, item.size) {
                if answer.status != 200 {
                    // Only a partial answer that does not fit, or 416, gets here.
                    drop(file);
                    drop_part(part)?;
                    return Err(Step::Again(FetchError::Interrupted, Some(0)));
                }
                // Everything comes again. What is here goes only if this can be the file.
                let (start, broken) = read_start(&mut answer.body, cancel)?;
                if looks_like_html(&start) {
                    if found == 0 {
                        drop(file);
                        drop_part(part)?;
                    }
                    return Err(Step::Stop(FetchError::Portal));
                }
                if broken {
                    return Err(Step::Again(FetchError::Interrupted, None));
                }
                answer.body = Box::new(std::io::Cursor::new(start).chain(answer.body));
                have = 0;
            }
            reply = Some(answer);
        }

        // Hash what is on the disk. A saved hash state could be wrong (rule D7).
        let mut hasher = Sha256::new();
        let mut buffer = vec![0; BUFFER];
        file.set_len(have)?;
        file.rewind()?;
        loop {
            cancel.check()?;
            match read_some(&mut file, &mut buffer)? {
                [] => break,
                bytes => hasher.update(bytes),
            }
        }
        file.seek(SeekFrom::Start(have))?;

        if let Some(Reply { headers, mut body, .. }) = reply {
            let etag = headers.strong_etag().map(str::to_owned);
            let note = etag.map(|etag| PartNote { url: url.clone(), etag, size: item.size });
            PartNote::write(note.as_ref(), part)?;
            loop {
                cancel.check()?;
                let bytes = match read_some(&mut body, &mut buffer) {
                    Ok([]) => break,
                    Ok(bytes) => bytes,
                    Err(_) => return Err(Step::Again(FetchError::Interrupted, None)),
                };
                have = have.saturating_add(bytes.len() as u64);
                if have > item.size {
                    return Err(Step::Wrong);
                }
                file.write_all(bytes)?;
                hasher.update(bytes);
                meter.at(have);
            }
            if have < item.size {
                return Err(Step::Again(FetchError::Interrupted, None));
            }
        }
        if finish(hasher) != item.sha256 {
            return Err(Step::Wrong);
        }
        Ok(file)
    }

    /// Sends the request and sorts out every answer but 200, 206 and 416.
    fn ask(&self, url: &HttpsUrl, resume: Option<(u64, &str)>, cancel: &Cancel) -> Result<Reply, Step> {
        let mut request = Request::get(url.web());
        if let Some((have, etag)) = resume {
            request.headers.push(("Range", format!("bytes={have}-")));
            request.headers.push(("If-Range", etag.to_owned()));
        }
        let allowed = |next: &WebUrl| may_redirect(url.host(), next.host());
        let reply = send_and_follow(self.http, request, allowed, cancel).map_err(|error| match error {
            FetchError::RefusedAddress | FetchError::Tls => Step::NextAddress(error),
            FetchError::Offline | FetchError::Interrupted => Step::Again(error, None),
            _ => Step::Stop(error),
        })?;
        let wait = reply.headers.get("retry-after").map(|text| text.parse::<u64>().ok());
        let busy = |seconds| FetchError::Busy { retry_after_seconds: seconds };
        match (reply.status, wait) {
            (200, _) => Ok(reply),
            (206 | 416, _) if resume.is_some() => Ok(reply),
            // The server names a time that is far away, or one that we can't read.
            (403 | 429 | 500..=599, Some(wait)) if wait.is_none_or(|seconds| seconds > LONGEST_WAIT) => {
                Err(Step::Stop(busy(wait)))
            }
            // "Network Authentication Required": the hotel or café wants a login.
            (511, _) => Err(Step::Stop(FetchError::Portal)),
            (429, wait) => Err(Step::Again(busy(wait.flatten()), wait.flatten())),
            (408 | 500..=599, wait) => Err(Step::Again(FetchError::Interrupted, wait.flatten())),
            (403, wait) => Err(Step::NextAddress(busy(wait.flatten()))),
            (206 | 416, _) => Err(Step::Again(FetchError::Interrupted, None)),
            _ => Err(Step::NextAddress(FetchError::Gone)),
        }
    }
}

/// 0 if it is not there.
fn length(part: &Path) -> u64 {
    std::fs::symlink_metadata(part).map_or(0, |file| file.len())
}

/// Keeps the reason that helps most: "gone" counts only if nothing else happened.
fn remember(reason: &mut Option<FetchError>, error: FetchError) {
    if reason.is_none() || error != FetchError::Gone {
        *reason = Some(error);
    }
}

/// The answer is exactly the part of the file that is missing.
pub(crate) fn continues(reply: &Reply, have: u64, size: u64) -> bool {
    let range = || {
        let (range, total) = reply.headers.get("content-range")?.strip_prefix("bytes ")?.split_once('/')?;
        let (start, end) = range.split_once('-')?;
        let end = end.parse::<u64>().ok()?.checked_add(1)?;
        Some((start.parse::<u64>().ok()?, end, if total == "*" { size } else { total.parse().ok()? }))
    };
    reply.status == 206 && range() == Some((have, size, size))
}

/// Up to 512 bytes, enough to recognise a web page, and whether the connection broke
/// before that.
pub(crate) fn read_start(body: &mut dyn Read, cancel: &Cancel) -> Result<(Vec<u8>, bool), FetchError> {
    let mut body = body.take(512);
    let mut start = Vec::new();
    let mut buffer = [0; 512];
    loop {
        cancel.check()?;
        match read_some(&mut body, &mut buffer) {
            Ok([]) => return Ok((start, false)),
            Ok(bytes) => start.extend_from_slice(bytes),
            Err(_) => return Ok((start, true)),
        }
    }
}

/// Nothing in the catalogue is a web page, so this is a login page (rule in 3.7).
pub(crate) fn looks_like_html(start: &[u8]) -> bool {
    let start = start.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(start).trim_ascii_start().to_ascii_lowercase();
    start.starts_with(b"<!doctype html") || start.starts_with(b"<html")
}

/// Lets only a few threads at a time work with the same thing: a server (rule D2) or a
/// file in the cache.
#[derive(Debug, Default)]
pub(crate) struct Gate {
    busy: Mutex<BTreeMap<String, usize>>,
    freed: Condvar,
}

/// The place of one thread. It is free again when this is dropped.
pub(crate) struct Slot<'a> {
    gate: &'a Gate,
    name: String,
}

impl Gate {
    pub fn enter(&self, name: &str, most: usize, cancel: &Cancel) -> Result<Slot<'_>, FetchError> {
        let mut busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            cancel.check()?;
            let count = busy.entry(name.to_owned()).or_default();
            if *count < most {
                *count = count.saturating_add(1);
                return Ok(Slot { gate: self, name: name.to_owned() });
            }
            let waited = self.freed.wait_timeout(busy, Duration::from_millis(100));
            busy = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let mut busy = self.gate.busy.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = busy.get_mut(&self.name) {
            *count = count.saturating_sub(1);
        }
        self.gate.freed.notify_all();
    }
}
