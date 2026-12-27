//! Brings a large file of Apple to the disk, in parts that are checked one by one.

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Duration;

use hackbook_types::Sha256Hash;
use sha2::{Digest, Sha256};

use super::protocol::{self, broken_off};
use super::{at_apple, hash, Chunk, Chunklist, DAMAGED};
use crate::cache::{flush, is_plain_file, open_own, remove};
use crate::download::{continues, looks_like_html, read_start, LONGEST_WAIT};
use crate::fetcher::HEADROOM;
use crate::http::send_and_follow;
use crate::progress::Meter;
use crate::tree::{finish, read_counted};
use crate::{Cache, Cancel, Clock, DiskSpace, FetchError, Http, Request};

/// Tries without any progress.
const ATTEMPTS: u32 = 4;
/// The same for a download that waits until the internet is back. With the pauses below it is more than six hours.
const PATIENT: u32 = 200;
/// The internet is there, because Apple has answered, but the connection breaks before anything new comes.
const BROKEN: u32 = 12;
/// Seconds between two tries, at most.
const LONGEST_PAUSE: u64 = 120;

/// What the tries of one download know from each other.
pub(super) struct Tries {
    /// False if the server gave a wrong answer to the question for the rest.
    pub resume: bool,
    /// Bytes of the image that are here and checked.
    pub checked: u64,
    /// A part was wrong once already.
    pub damaged: bool,
    /// Apple has answered in this try, so the internet is there.
    pub answered: bool,
}

pub(super) struct Loader<'a> {
    pub cache: &'a Cache,
    pub http: &'a dyn Http,
    pub clock: &'a dyn Clock,
    pub space: &'a dyn DiskSpace,
}

impl Loader<'_> {
    /// Each try asks Apple for a new session. What was checked stays (rule R8).
    pub fn with_retries<T>(
        &self,
        cancel: &Cancel,
        mut work: impl FnMut(&mut Tries) -> Result<T, FetchError>,
    ) -> Result<T, FetchError> {
        self.tries(cancel, None, |tries, _| work(tries))
    }

    /// For many gigabytes, which nobody sits next to: if the internet goes away in the middle, it waits until it is
    /// back, and `meter` says so. Before the first answer it gives up as soon as [`Loader::with_retries`] does.
    pub fn with_patience<T>(
        &self,
        cancel: &Cancel,
        meter: &mut Meter<'_>,
        mut work: impl FnMut(&mut Tries, &mut Meter<'_>) -> Result<T, FetchError>,
    ) -> Result<T, FetchError> {
        self.tries(cancel, Some(meter), |tries, meter| match meter {
            Some(meter) => work(tries, meter),
            None => Err(FetchError::Interrupted),
        })
    }

    fn tries<'m, 'p, T>(
        &self,
        cancel: &Cancel,
        mut meter: Option<&'m mut Meter<'p>>,
        mut work: impl FnMut(&mut Tries, Option<&mut Meter<'p>>) -> Result<T, FetchError>,
    ) -> Result<T, FetchError> {
        let mut tries = Tries { resume: true, checked: 0, damaged: false, answered: false };
        let mut attempt = 1u32;
        // Apple has answered at least once, and whether the internet was away at the last try.
        let (mut reached, mut away) = (false, false);
        loop {
            cancel.check()?;
            let before = tries.checked;
            tries.answered = false;
            let error = match work(&mut tries, meter.as_deref_mut()) {
                Ok(done) => return Ok(done),
                Err(error) => error,
            };
            // A slow connection may break often, as long as something new comes each time.
            if tries.checked > before {
                attempt = 1;
            }
            reached |= tries.answered;
            let broke = matches!(error, FetchError::Offline | FetchError::Interrupted);
            let was_away = std::mem::replace(&mut away, broke && !tries.answered);
            // The time without internet does not count for what comes after it.
            if was_away && !away {
                attempt = 1;
            }
            let patient = meter.as_deref_mut().filter(|_| broke && reached);
            let most = match &patient {
                Some(_) if away => PATIENT,
                Some(_) => BROKEN,
                None => ATTEMPTS,
            };
            let usual = 3u64.saturating_pow(attempt.saturating_sub(1)).min(LONGEST_PAUSE);
            let pause = match error {
                FetchError::Offline | FetchError::Interrupted | protocol::TROUBLE => usual,
                FetchError::Busy { retry_after_seconds: Some(seconds) } if seconds <= LONGEST_WAIT => seconds,
                DAMAGED if !tries.damaged => {
                    tries.damaged = true;
                    usual
                }
                _ => return Err(error),
            };
            if attempt >= most {
                return Err(error);
            }
            if let Some(meter) = patient {
                meter.wait();
            }
            self.clock.wait(Duration::from_secs(pause).saturating_add(self.clock.jitter()), cancel);
            attempt = attempt.saturating_add(1);
        }
    }

    /// Fills `part` from what is there already. A file without a single part does not stay.
    pub fn fill(
        &self,
        list: &Chunklist,
        request: Request<'_>,
        part: &Path,
        tries: &mut Tries,
        meter: &mut Meter<'_>,
        cancel: &Cancel,
    ) -> Result<Sha256Hash, FetchError> {
        let sha256 = self.fill_part(list, request, part, tries, meter, cancel);
        if sha256.is_err() && is_plain_file(part) && fs::metadata(part)?.len() == 0 {
            remove(part)?;
        }
        sha256
    }

    /// Fills `part`. Only checked chunks are ever written to it, so whatever the server
    /// sends, everything in it stays and is continued later (rule R8).
    fn fill_part(
        &self,
        list: &Chunklist,
        mut request: Request<'_>,
        part: &Path,
        tries: &mut Tries,
        meter: &mut Meter<'_>,
        cancel: &Cancel,
    ) -> Result<Sha256Hash, FetchError> {
        let mut file = open_own(part)?;
        let mut whole = Sha256::new();
        let mut have = 0u64;
        // The chunks that are here already.
        for chunk in list.chunks() {
            let Some(bytes) = read_chunk(&mut file, chunk, &mut |_| {}, cancel)? else { break };
            whole.update(&bytes);
            have = have.saturating_add(u64::from(chunk.size));
        }
        tries.checked = have;
        // Removes the start of a chunk that was not finished, for example by a full disk.
        file.set_len(have)?;
        if have == list.total() {
            flush(&file, part)?;
            return Ok(finish(whole));
        }
        self.check_space(list.total().saturating_sub(have))?;
        meter.at(have);

        let ranged = have > 0 && tries.resume;
        if ranged {
            request.headers.push(("Range", format!("bytes={have}-")));
        }
        let mut reply = send_and_follow(self.http, request, at_apple, cancel)?;
        let fits = ranged && continues(&reply, have, list.total());
        if (reply.status == 206 && !fits) || (ranged && reply.status == 416) {
            // The next try asks for everything.
            tries.resume = false;
            return Err(FetchError::Interrupted);
        }
        reply = protocol::check_status(reply)?;
        // If the server can't continue, the chunks that are here come once more.
        let from = if fits { have } else { 0 };
        if from == 0 {
            let (start, broken) = read_start(&mut reply.body, cancel)?;
            if looks_like_html(&start) {
                return Err(FetchError::Portal);
            }
            // Whole chunks before the break still count.
            let rest = if broken { Box::new(std::io::empty()) } else { reply.body };
            reply.body = Box::new(std::io::Cursor::new(start).chain(rest));
        }
        let length = reply.headers.get("content-length").and_then(|text| text.parse::<u64>().ok());
        if length.is_some_and(|length| length != list.total().saturating_sub(from)) {
            return Err(FetchError::AppleSignature("the length of the image"));
        }
        file.seek(SeekFrom::Start(have))?;
        let mut end = 0u64;
        for chunk in list.chunks() {
            let start = end;
            end = end.saturating_add(u64::from(chunk.size));
            if start < from {
                continue;
            }
            let mut count = |bytes| meter.at(start.saturating_add(bytes));
            let bytes = read_counted(&mut reply.body, chunk.size.into(), &mut count, cancel).map_err(broken_off)?;
            if bytes.len() as u64 != u64::from(chunk.size) {
                return Err(FetchError::Interrupted);
            }
            if hash(&bytes) != chunk.sha256 {
                return Err(DAMAGED);
            }
            if start < have {
                continue;
            }
            file.write_all(&bytes)?;
            whole.update(&bytes);
            have = end;
            tries.checked = have;
        }
        // There must be nothing after the last chunk.
        if matches!(reply.body.read(&mut [0]), Ok(1..)) {
            return Err(FetchError::AppleSignature("the length of the image"));
        }
        flush(&file, part)?;
        Ok(finish(whole))
    }

    fn check_space(&self, bytes: u64) -> Result<(), FetchError> {
        let needed = bytes.saturating_add(HEADROOM);
        match self.space.free_bytes(self.cache.root()) {
            Some(free) if free < needed => Err(FetchError::NoSpace { needed: Some(needed.saturating_sub(free)) }),
            _ => Ok(()),
        }
    }
}

/// The next chunk of a copy. `None` if it is short or wrong.
pub(super) fn read_chunk(
    file: &mut dyn Read,
    chunk: &Chunk,
    count: &mut dyn FnMut(u64),
    cancel: &Cancel,
) -> Result<Option<Vec<u8>>, FetchError> {
    let bytes = read_counted(file, chunk.size.into(), count, cancel)?;
    let good = bytes.len() as u64 == u64::from(chunk.size) && hash(&bytes) == chunk.sha256;
    Ok(good.then_some(bytes))
}
