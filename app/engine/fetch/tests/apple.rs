//! With Apple's real servers, so these tests run only when somebody asks for them:
//!
//! ```text
//! cargo test -p hackbook-fetch --test apple -- --ignored --nocapture what_apple_has
//! cargo test -p hackbook-fetch --test apple -- --ignored --nocapture sequoia
//! ```
//!
//! The second one downloads almost 1 GB into `target/hackbook-data`, or into the folder that
//! `HACKBOOK_DATA` names, and keeps it there.
#![cfg(feature = "recovery")]

use std::path::PathBuf;
use std::sync::Mutex;

use hackbook_fetch::recovery::{AppleEfiKey, LicenceNoticeAccepted, OsRandom, RecoveryFetcher, VerifiedRecovery};
use hackbook_fetch::{
    Cache, Cancel, Catalogue, FetchError, FetchEvent, FetchStage, Http, Method, Progress, Reply, Request, SendError,
    SystemClock, UnknownSpace, UreqHttp,
};
use hackbook_types::MacRelease;

/// The real network, with notes about it. Tokens are not noted.
struct Noted(UreqHttp, Mutex<Vec<String>>);

impl Http for Noted {
    fn send(&self, request: &Request<'_>) -> Result<Reply, SendError> {
        assert!(request.url.host().ends_with(".apple.com"));
        let reply = self.0.send(request)?;
        let range = request.headers.iter().find(|(name, _)| *name == "Range").map_or("", |(_, value)| value);
        let method = if request.method == Method::Post { "POST" } else { "GET" };
        let scheme = if request.url.is_secure() { "https" } else { "http" };
        let file = request.url.path().rsplit('/').next().unwrap_or_default();
        let note = format!("{method} {scheme}://{}/.../{file} {range} -> {}", request.url.host(), reply.status);
        println!("{note}");
        self.1.lock().unwrap().push(note);
        Ok(reply)
    }
}

/// Says how far it is, and presses "Stop" at some point.
struct Watch(Option<u64>, Cancel, Mutex<u64>);

impl Progress for Watch {
    fn event(&self, event: FetchEvent) {
        let tenth = event.total.map_or(0, |total| event.done * 10 / total);
        let mut last = self.2.lock().unwrap();
        if tenth != *last {
            println!("{:?} {:?}: {} of {:?}", event.stage, event.state, event.done, event.total);
            *last = tenth;
        }
        if event.stage == FetchStage::Recovery && self.0.is_some_and(|stop| event.done >= stop) {
            self.1.cancel();
        }
    }
}

struct Apple {
    catalogue: Catalogue,
    cache: Cache,
    http: Noted,
    clock: SystemClock,
}

impl Apple {
    fn new() -> Self {
        let folder = std::env::var_os("HACKBOOK_DATA").map(PathBuf::from);
        let folder = folder.unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/hackbook-data").into());
        Apple {
            catalogue: Catalogue::bundled().unwrap(),
            cache: Cache::open(&folder).unwrap(),
            http: Noted(UreqHttp::new("0.1.0".parse().unwrap()), Mutex::default()),
            clock: SystemClock::default(),
        }
    }

    fn fetcher(&self) -> RecoveryFetcher<'_> {
        let Apple { catalogue, cache, http, clock } = self;
        RecoveryFetcher { catalogue, cache, http, clock, space: &UnknownSpace, random: &OsRandom, key: &AppleEfiKey }
    }

    fn fetch(&self, stop: Option<u64>) -> Result<VerifiedRecovery, FetchError> {
        let watch = Watch(stop, Cancel::new(), Mutex::default());
        let accepted = LicenceNoticeAccepted::by_the_user();
        self.fetcher().fetch(MacRelease::Sequoia, accepted, &watch, &watch.1).map_err(|failure| failure.error)
    }
}

/// Also the weekly check of rule R9: an image that we don't know fails here.
#[test]
#[ignore = "asks Apple's servers"]
fn what_apple_has_for_every_release() {
    let apple = Apple::new();
    let mut other = Vec::new();
    for macos in MacRelease::ALL {
        let offer = apple.fetcher().offer(macos, LicenceNoticeAccepted::by_the_user(), &Cancel::new()).unwrap();
        println!("{macos}: product {}, {} bytes, known: {}", offer.apple_product, offer.size, offer.is_known);
        if !offer.is_known {
            other.push(macos);
        }
    }
    assert_eq!(other, []);
}

#[test]
#[ignore = "downloads almost 1 GB from Apple's servers"]
fn sequoia_is_downloaded_stopped_and_continued() {
    let apple = Apple::new();
    if apple.fetcher().here(MacRelease::Sequoia).is_none() {
        assert_eq!(apple.fetch(Some(400_000_000)), Err(FetchError::Cancelled));
        let before = apple.http.1.lock().unwrap().len();
        apple.fetch(None).unwrap();
        let notes = apple.http.1.lock().unwrap().split_off(before);
        assert!(notes.iter().any(|note| note.contains("bytes=3") && note.ends_with("206")), "{notes:?}");
    }
    // The second time it comes from the disk, checked from start to end.
    let asked = apple.http.1.lock().unwrap().len();
    let found = apple.fetch(None).unwrap();
    assert_eq!(apple.http.1.lock().unwrap().len(), asked);
    println!("{found:?}, image {}, list {}", found.dmg_sha256, found.chunklist_sha256);
}
