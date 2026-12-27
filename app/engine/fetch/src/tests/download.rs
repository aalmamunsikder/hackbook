use std::fs;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde_json::json;

use crate::cache::PartNote;
use crate::testing::*;
use crate::*;

/// A PC with one download, `a`, and an internet.
struct Pc {
    folder: TempDir,
    clock: TestClock,
    cache: Cache,
    catalogue: Catalogue,
}

impl Pc {
    fn with(components: &[serde_json::Value]) -> Self {
        let folder = TempDir::new();
        let cache = Cache::open(folder.path()).unwrap();
        Pc { folder, clock: TestClock::default(), cache, catalogue: catalogue(components) }
    }

    fn new(bytes: &[u8]) -> Self {
        Self::with(&[single_file("a", bytes)])
    }

    fn fetcher<'a>(&'a self, http: &'a Internet) -> Fetcher<'a> {
        let Pc { catalogue, cache, clock, .. } = self;
        Fetcher { catalogue, cache, http, clock, space: &UnknownSpace }
    }

    fn fetch(&self, http: &Internet, names: &[&str]) -> Result<Fetched, FetchError> {
        self.fetcher(http).fetch(&ids(names), &NoProgress, &Cancel::new()).map_err(|failure| failure.error)
    }

    fn blob(&self, bytes: &[u8]) -> std::path::PathBuf {
        let name = sha(bytes).to_string();
        self.folder.path().join("cache/blobs").join(&name[..2]).join(name)
    }

    /// Leaves the first `have` bytes of an earlier try behind.
    fn leave_part(&self, bytes: &[u8], have: usize, etag: &str) {
        let part = self.cache.part(&sha(bytes).to_string());
        fs::write(&part, &bytes[..have]).unwrap();
        let url = self.catalogue.components[0].urls[0].clone();
        PartNote::write(Some(&PartNote { url, etag: etag.into(), size: bytes.len() as u64 }), &part).unwrap();
    }

    /// Nothing usable and nothing half-finished is left.
    fn is_empty(&self) -> bool {
        files_in(self.folder.path()).iter().all(|name| name.contains("/."))
    }
}

fn waits(pc: &Pc) -> Vec<u64> {
    pc.clock.0.lock().unwrap().clone()
}

// Test 1. The server breaks off after 999 of 1000 bytes.
#[test]
fn a_short_answer_is_continued_and_never_accepted() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    let sent = bytes.clone();
    let http = Internet::new(move |n, _| match n {
        0 => Answer::new(200, &sent[..999]).claims(1000).with("ETag", "\"a\""),
        _ => Answer::new(206, &sent[999..]).with("Content-Range", "bytes 999-999/1000").with("ETag", "\"a\""),
    });
    assert_eq!(pc.fetch(&http, &["a"]), Ok(Fetched { from_cache: 0, downloaded: 1 }));
    assert_eq!(http.request(1).header("range"), Some("bytes=999-"));
    assert_eq!(http.request(1).header("if-range"), Some("\"a\""));
    assert_eq!(waits(&pc), [1]);
    assert_eq!(fs::read(pc.blob(&bytes)).unwrap(), bytes);

    // The same with a server that says the short file is whole. It never gets better.
    let pc = Pc::new(&bytes);
    let sent = bytes.clone();
    let http = Internet::new(move |_, _| Answer::new(200, &sent[..999]));
    assert_eq!(pc.fetch(&http, &["a"]), Err(FetchError::Interrupted));
    assert_eq!((http.count(), waits(&pc)), (4, vec![1, 3, 9]));
    assert!(!pc.blob(&bytes).exists());
}

// Test 2.
#[test]
fn a_partial_file_is_continued() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    pc.leave_part(&bytes, 400, "\"a\"");
    let sent = bytes.clone();
    let http = Internet::new(move |_, seen| {
        assert_eq!(seen.header("range"), Some("bytes=400-"));
        Answer::new(206, &sent[400..]).with("Content-Range", "bytes 400-999/1000")
    });
    pc.fetch(&http, &["a"]).unwrap();
    assert_eq!((http.count(), fs::read(pc.blob(&bytes)).unwrap()), (1, bytes));
    assert_eq!(files_in(&pc.folder.path().join("partial")), [".hackbook-folder"]);
}

// Test 2, but the old bytes are damaged: all 1000 bytes are hashed, not only the new ones.
#[test]
fn damaged_partial_files_are_noticed() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    pc.leave_part(&bytes, 400, "\"a\"");
    fs::write(pc.cache.part(&sha(&bytes).to_string()), vec![0; 400]).unwrap();
    let sent = bytes.clone();
    let http = Internet::new(move |_, seen| match seen.header("range") {
        Some(_) => Answer::new(206, &sent[400..]).with("Content-Range", "bytes 400-999/1000"),
        None => Answer::new(200, &sent),
    });
    pc.fetch(&http, &["a"]).unwrap();
    assert_eq!((http.count(), fs::read(pc.blob(&bytes)).unwrap()), (2, bytes));
}

// Test 3.
#[test]
fn a_full_answer_to_a_range_request_starts_again() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    pc.leave_part(&bytes, 400, "\"a\"");
    let sent = bytes.clone();
    let http = Internet::new(move |_, _| Answer::new(200, &sent));
    pc.fetch(&http, &["a"]).unwrap();
    assert_eq!((http.count(), fs::read(pc.blob(&bytes)).unwrap()), (1, bytes));
}

#[test]
fn a_range_that_does_not_fit_starts_again() {
    let bytes = data(1000);
    for bad in [
        Answer::new(416, b""),
        Answer::new(206, &bytes[300..]).with("Content-Range", "bytes 300-999/1000"),
        Answer::new(206, &bytes[400..]).with("Content-Range", "bytes 400-999/2000"),
        Answer::new(206, &bytes[400..]).with("Content-Range", "bytes 400-18446744073709551615/*"),
        Answer::new(206, &bytes[400..]),
    ] {
        let pc = Pc::new(&bytes);
        pc.leave_part(&bytes, 400, "\"a\"");
        let sent = bytes.clone();
        let http = Internet::new(move |n, seen| {
            assert_eq!(seen.header("range").is_some(), n == 0);
            if n == 0 { bad.clone() } else { Answer::new(200, &sent) }
        });
        pc.fetch(&http, &["a"]).unwrap();
        assert_eq!((http.count(), fs::read(pc.blob(&bytes)).unwrap()), (2, bytes.clone()));
    }
}

/// Every connection brings `piece` bytes and breaks. Gives the end and the number of requests.
fn on_a_bad_line(size: usize, piece: usize, etag: bool) -> (Result<Fetched, FetchError>, usize) {
    let bytes = data(size);
    let pc = Pc::new(&bytes);
    let http = Internet::new(move |_, seen| {
        let have = seen.header("range").map_or(0, |range| range["bytes=".len()..range.len() - 1].parse().unwrap());
        let end = size.min(have + piece);
        let answer = Answer::new(if have > 0 { 206 } else { 200 }, &bytes[have..end]).claims(size - have);
        let answer = if etag { answer.with("ETag", "\"a\"") } else { answer };
        if have > 0 { answer.with("Content-Range", format!("bytes {have}-{}/{size}", size - 1)) } else { answer }
    });
    (pc.fetch(&http, &["a"]), http.count())
}

/// Rule D6 counts the tries without progress, as with the download of macOS.
#[test]
fn a_line_that_breaks_often_still_brings_the_file() {
    let (end, requests) = on_a_bad_line(1_500_000, 200_000, true);
    assert!(end.is_ok(), "{end:?}");
    assert_eq!(requests, 8);
    // No real progress, and without an ETag every try starts again.
    for (piece, etag) in [(0, true), (1, true), (200_000, false)] {
        let (end, requests) = on_a_bad_line(1_500_000, piece, etag);
        assert_eq!((end.unwrap_err(), requests), (FetchError::Interrupted, 4), "{piece}");
    }
}

// Without a strong ETag nobody knows whether the rest belongs to the start.
#[test]
fn a_weak_etag_is_not_used() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    let sent = bytes.clone();
    let http = Internet::new(move |n, seen| {
        assert_eq!(seen.header("range"), None);
        let answer = Answer::new(200, if n == 0 { &sent[..10] } else { &sent }).with("ETag", "W/\"a\"");
        answer.claims(1000)
    });
    pc.fetch(&http, &["a"]).unwrap();
    assert_eq!(http.count(), 2);
}

// Test 4.
#[test]
fn a_wrong_file_is_refused() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    let mut wrong = bytes.clone();
    wrong[500] ^= 1;
    let http = Internet::new(move |_, _| Answer::new(200, &wrong).with("ETag", "\"a\""));
    let failure = pc.fetcher(&http).fetch(&ids(&["a"]), &NoProgress, &Cancel::new()).unwrap_err();
    assert_eq!((failure.name.as_deref(), &failure.error), (Some("A"), &FetchError::WrongHash));
    let error = failure.user_error();
    assert_eq!((error.code.as_str(), error.message.args["name"].as_str()), ("DL-HASH", "A"));
    assert_eq!(http.count(), 2);
    assert!(pc.is_empty(), "{:?}", files_in(pc.folder.path()));
    let failure = pc.fetcher(&http).unpack(&"a".parse().unwrap(), pc.folder.path(), &NoProgress, &Cancel::new());
    assert!(failure.is_err());
}

/// Answers every request with the same body, made new each time.
struct Bodies<B>(AtomicUsize, B);

impl<R: Read + Send + 'static, B: Fn() -> R + Sync> Http for Bodies<B> {
    fn send(&self, _: &Request<'_>) -> Result<Reply, SendError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(Reply { status: 200, headers: Headers::default(), body: Box::new((self.1)()) })
    }
}

// Rule D8. Without it, an endless answer would fill the disk.
#[test]
fn too_many_bytes_are_refused_at_once() {
    /// Counts the bytes that are read. It ends only so that a failing test does too.
    struct Endless(Arc<AtomicUsize>);
    impl Read for Endless {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let before = self.0.fetch_add(buffer.len(), Ordering::Relaxed);
            buffer.fill(1);
            Ok(if before < 50_000_000 { buffer.len() } else { 0 })
        }
    }
    let size = 100_000;
    let pc = Pc::new(&data(size));
    let read = Arc::new(AtomicUsize::new(0));
    let http = Bodies(AtomicUsize::new(0), || Endless(read.clone()));
    let nobody = Internet::off();
    let fetcher = Fetcher { http: &http, ..pc.fetcher(&nobody) };
    let failure = fetcher.fetch(&ids(&["a"]), &NoProgress, &Cancel::new()).unwrap_err();
    assert_eq!(failure.error, FetchError::WrongHash);
    let (read, tries) = (read.load(Ordering::Relaxed), http.0.load(Ordering::Relaxed));
    assert_eq!(tries, 2);
    assert!(read <= tries * (size + crate::tree::BUFFER + 512), "{read}");
    assert!(pc.is_empty());
}

// Rule D5, with a shorter time.
#[test]
fn a_silent_server_does_not_hold_us_for_ever() {
    // Falls silent before the answer, and in the middle of the file.
    for (start, codes) in [("", None), ("HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nabc", Some(200))] {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://127.0.0.1:{}/", server.local_addr().unwrap().port());
        // The connection stays open until the test is over.
        let (done, wait) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let _ = stream.write_all(start.as_bytes());
            let _ = wait.recv_timeout(Duration::from_secs(20));
        });
        let http = UreqHttp::for_tests(Duration::from_millis(200));
        let request = Request::get(&WebUrl::https("https://example.org/").unwrap());
        let began = std::time::Instant::now();
        let reply = http.send_to(&address, &request);
        assert_eq!(reply.as_ref().ok().map(|reply| reply.status), codes);
        match reply {
            Ok(mut reply) => assert!(reply.body.read_to_end(&mut Vec::new()).is_err()),
            Err(error) => assert_eq!(error, SendError::Interrupted),
        }
        assert!(began.elapsed() < Duration::from_secs(10));
        drop(done);
    }
}

// Rule D2.
#[test]
fn only_a_few_downloads_at_the_same_time() {
    #[derive(Default)]
    struct Busy {
        now: std::collections::BTreeMap<String, usize>,
        most_per_host: usize,
        most: usize,
    }
    let hosts = ["github.com", "raw.githubusercontent.com"];
    let files: Vec<_> = (0..12).map(|n| (format!("f{n}"), data(1000 + n))).collect();
    let mut items: Vec<_> = files.iter().map(|(id, bytes)| single_file(id, bytes)).collect();
    for item in items.iter_mut().skip(6) {
        let (id, commit) = (item["id"].as_str().unwrap().to_owned(), "0123456789abcdef0123456789abcdef01234567");
        item["origin"] =
            json!({ "kind": "pinnedCommit", "repo": "example/x", "commit": commit, "path": format!("{id}.efi") });
        item["urls"] = json!([format!("https://{}/example/x/{commit}/{id}.efi", hosts[1])]);
    }
    let pc = Pc::with(&items);
    let busy = Arc::new(Mutex::new(Busy::default()));
    let (seen, served) = (busy.clone(), files.clone());
    let http = Internet::new(move |_, request| {
        let host = request.url.split('/').next().unwrap().to_owned();
        {
            let mut busy = seen.lock().unwrap();
            let here = busy.now.entry(host.clone()).or_default();
            *here += 1;
            let (here, all) = (*here, busy.now.values().sum::<usize>());
            busy.most_per_host = busy.most_per_host.max(here);
            busy.most = busy.most.max(all);
        }
        std::thread::sleep(Duration::from_millis(100));
        *seen.lock().unwrap().now.get_mut(&host).unwrap() -= 1;
        Answer::new(200, &served.iter().find(|(id, _)| request.url.ends_with(&format!("/{id}.efi"))).unwrap().1)
    });
    let names: Vec<_> = files.iter().map(|(id, _)| id.as_str()).collect();
    let events = Events::default();
    pc.fetcher(&http).fetch(&ids(&names), &events, &Cancel::new()).unwrap();
    let busy = busy.lock().unwrap();
    assert!(busy.most_per_host <= 2 && busy.most <= 4, "{} {}", busy.most_per_host, busy.most);
    // Waiting for a free place counts too: nobody sees more than four at work.
    let mut open = 0;
    for event in events.0.lock().unwrap().iter().filter(|event| event.stage == FetchStage::Download) {
        match event.state {
            StageState::Running if event.done == 0 => open += 1,
            StageState::Running => {}
            _ => open -= 1,
        }
        assert!(open <= 4, "{open}");
    }
}

#[test]
fn cancelling_does_not_wait_for_a_slow_server() {
    /// One byte at a time, and "Cancel" is pressed at the third one.
    struct Slow(usize, Cancel, Arc<AtomicUsize>);
    impl Read for Slow {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.0 += 1;
            self.2.fetch_add(1, Ordering::Relaxed);
            if self.0 == 3 {
                self.1.cancel();
            }
            buffer[0] = 1;
            Ok(1)
        }
    }
    let pc = Pc::new(&data(1000));
    let (cancel, reads) = (Cancel::new(), Arc::new(AtomicUsize::new(0)));
    let http = Bodies(AtomicUsize::new(0), || Slow(0, cancel.clone(), reads.clone()));
    let nobody = Internet::off();
    let fetcher = Fetcher { http: &http, ..pc.fetcher(&nobody) };
    let failure = fetcher.fetch(&ids(&["a"]), &NoProgress, &cancel).unwrap_err();
    assert_eq!((failure.error, reads.load(Ordering::Relaxed)), (FetchError::Cancelled, 3));

    // The same between two redirects.
    let cancel = Cancel::new();
    let press = cancel.clone();
    let http = Internet::new(move |_, _| {
        press.cancel();
        Answer::new(302, b"").with("Location", "/again")
    });
    let failure = pc.fetcher(&http).fetch(&ids(&["a"]), &NoProgress, &cancel).unwrap_err();
    assert_eq!((failure.error, http.count()), (FetchError::Cancelled, 1));
}

// Test 5.
#[test]
fn a_login_page_is_recognised() {
    for page in ["<!DOCTYPE html><title>Hotel</title>", "\u{feff}\r\n <html lang=en>"] {
        let pc = Pc::new(&data(1000));
        let http = Internet::new(move |_, _| Answer::new(200, page.as_bytes()));
        assert_eq!(pc.fetch(&http, &["a"]), Err(FetchError::Portal));
        assert_eq!(http.count(), 1);
        assert!(pc.is_empty());
    }
}

// Test 6.
#[test]
fn a_busy_server_is_left_alone() {
    let mut item = single_file("a", &data(1000));
    let second = "https://github.com/example/a/releases/download/1.0/b.efi";
    item["urls"].as_array_mut().unwrap().push(json!(second));
    for (wait, seconds) in [("3600", Some(3600)), ("Wed, 21 Oct 2026 07:28:00 GMT", None)] {
        let pc = Pc::with(&[item.clone()]);
        let http = Internet::new(move |_, _| Answer::new(429, b"").with("Retry-After", wait));
        let failure = pc.fetcher(&http).fetch(&ids(&["a"]), &NoProgress, &Cancel::new()).unwrap_err();
        assert_eq!(failure.error, FetchError::Busy { retry_after_seconds: seconds });
        assert_eq!(failure.user_error().code, "DL-BUSY");
        assert_eq!((http.count(), waits(&pc).len()), (1, 0));
    }
}

#[test]
fn a_short_pause_is_kept() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    let http = Internet::new(move |n, _| match n {
        0 => Answer::new(429, b"").with("Retry-After", "7"),
        1 => Answer::new(503, b""),
        _ => Answer::new(200, &bytes),
    });
    pc.fetch(&http, &["a"]).unwrap();
    assert_eq!(waits(&pc), [7, 3]);
}

// Test 7, and hosts that are not on the list.
#[test]
fn redirects_are_checked() {
    let bytes = data(1000);
    for bad in [
        "http://github.com/a",
        "http://127.0.0.1/a",
        "https://127.0.0.1/a",
        "https://example.org/a",
        "https://githubusercontent.com.example.org/a",
    ] {
        let pc = Pc::new(&bytes);
        let http = Internet::new(move |_, _| Answer::new(302, b"").with("Location", bad));
        assert_eq!(pc.fetch(&http, &["a"]), Err(FetchError::RefusedAddress), "{bad}");
        assert_eq!(http.count(), 1);
    }

    let pc = Pc::new(&bytes);
    let sent = bytes.clone();
    let http = Internet::new(move |n, seen| match n {
        0 => Answer::new(302, b"").with("Location", "https://release-assets.githubusercontent.com/x?key=1"),
        _ => {
            assert_eq!(seen.url, "release-assets.githubusercontent.com/x?key=1");
            Answer::new(200, &sent)
        }
    });
    pc.fetch(&http, &["a"]).unwrap();

    let pc = Pc::new(&bytes);
    let http = Internet::new(|_, _| Answer::new(301, b"").with("Location", "/again"));
    assert_eq!(pc.fetch(&http, &["a"]), Err(FetchError::RefusedAddress));
    assert_eq!(http.count(), 6);
}

// Test 8.
#[test]
fn a_damaged_cache_file_is_replaced() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    let sent = bytes.clone();
    let http = Internet::new(move |_, _| Answer::new(200, &sent));
    pc.fetch(&http, &["a"]).unwrap();
    let mut damaged = bytes.clone();
    damaged[10] ^= 1;
    fs::write(pc.blob(&bytes), damaged).unwrap();
    assert_eq!(pc.fetch(&http, &["a"]), Ok(Fetched { from_cache: 0, downloaded: 1 }));
    assert_eq!(fs::read(pc.blob(&bytes)).unwrap(), bytes);
}

// Test 9.
#[test]
fn everything_in_the_cache_needs_no_network() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    let sent = bytes.clone();
    pc.fetch(&Internet::new(move |_, _| Answer::new(200, &sent)), &["a"]).unwrap();

    let http = Internet::off();
    let fetcher = pc.fetcher(&http);
    assert!(fetcher.missing(&ids(&["a"])).unwrap().is_empty());
    assert_eq!(pc.fetch(&http, &["a"]), Ok(Fetched { from_cache: 1, downloaded: 0 }));
    let out = TempDir::new();
    let unpacked = fetcher.unpack(&"a".parse().unwrap(), out.path(), &NoProgress, &Cancel::new()).unwrap();
    assert_eq!(fs::read(&unpacked.outputs[&"a.efi".parse().unwrap()]).unwrap(), bytes);
    assert_eq!(fetcher.read(&"a".parse().unwrap(), &Cancel::new()).unwrap(), bytes);
}

#[test]
fn no_network_and_a_missing_file() {
    let pc = Pc::new(&data(1000));
    let http = Internet::off();
    assert_eq!(pc.fetcher(&http).missing(&ids(&["a"])).unwrap().len(), 1);
    assert_eq!(pc.fetch(&http, &["a"]), Err(FetchError::Offline));
    assert_eq!(waits(&pc), [1, 3, 9]);
}

#[test]
fn a_file_that_is_gone_is_tried_at_the_next_address() {
    let bytes = data(1000);
    let mut item = single_file("a", &bytes);
    item["urls"].as_array_mut().unwrap().push(json!("https://github.com/example/a/releases/download/1.0/b.efi"));
    let pc = Pc::with(&[item.clone()]);
    let http = Internet::new(move |_, seen| match seen.url.ends_with("b.efi") {
        true => Answer::new(200, &bytes),
        false => Answer::new(404, b""),
    });
    pc.fetch(&http, &["a"]).unwrap();
    assert_eq!((http.count(), waits(&pc).len()), (2, 0));

    let pc = Pc::with(&[item]);
    let http = Internet::new(|_, _| Answer::new(410, b""));
    assert_eq!(pc.fetch(&http, &["a"]), Err(FetchError::Gone));
    assert_eq!(http.count(), 2);
}

#[test]
fn many_files_with_progress() {
    let files: Vec<_> = (0..9).map(|n| (format!("f{n}"), data(200_000 + n))).collect();
    let items: Vec<_> = files.iter().map(|(id, bytes)| single_file(id, bytes)).collect();
    let names: Vec<_> = files.iter().map(|(id, _)| id.as_str()).collect();
    let pc = Pc::with(&items);
    let served = files.clone();
    let http = Internet::new(move |_, seen| {
        let file = served.iter().find(|(id, _)| seen.url.ends_with(&format!("{id}.efi"))).unwrap();
        Answer::new(200, &file.1)
    });
    let events = Events::default();
    let fetched = pc.fetcher(&http).fetch(&ids(&names), &events, &Cancel::new()).unwrap();
    assert_eq!(fetched, Fetched { from_cache: 0, downloaded: 9 });
    // Nothing about the PC is sent, only the name and the version of the app.
    let seen = http.request(0);
    let mut sent: Vec<_> = seen.headers.iter().map(|(name, _)| name.to_lowercase()).collect();
    sent.sort();
    assert_eq!(sent, ["accept", "accept-encoding", "host", "user-agent"]);
    assert_eq!((seen.method.as_str(), seen.header("user-agent")), ("GET", Some("Hackbook/0.0.1")));
    for (id, bytes) in &files {
        let events = events.0.lock().unwrap();
        let own = events.iter().filter(|e| e.stage == FetchStage::Download && e.item.as_ref().unwrap().as_str() == id);
        let own: Vec<_> = own.collect();
        assert!(own.windows(2).all(|pair| pair[0].done <= pair[1].done));
        let last = own.last().unwrap();
        assert_eq!((last.state, last.done), (StageState::Done, bytes.len() as u64));
    }
}

/// The program may make two builds at once, and both need the same files.
#[test]
fn two_builds_at_once_share_their_downloads() {
    for round in 0..20 {
        let files: Vec<(String, Vec<u8>)> = (0..4).map(|n| (format!("f{n}"), data(20_000 + n))).collect();
        let pc = Pc::with(&files.iter().map(|(id, bytes)| single_file(id, bytes)).collect::<Vec<_>>());
        let sent = files.clone();
        let http = Internet::new(move |_, seen| {
            let (_, bytes) = sent.iter().find(|(id, _)| seen.url.contains(&format!("/{id}/"))).unwrap();
            Answer::new(200, bytes)
        });
        let names: Vec<&str> = files.iter().map(|(id, _)| id.as_str()).collect();
        let results: Vec<_> = std::thread::scope(|scope| {
            let threads = [(); 3].map(|()| scope.spawn(|| pc.fetch(&http, &names)));
            threads.into_iter().map(|thread| thread.join().unwrap()).collect()
        });
        assert!(results.iter().all(Result::is_ok), "round {round}: {results:?}");
        assert_eq!(http.count(), files.len(), "each file comes once");
    }
}

/// The second one waits for the first one, and both can be stopped.
#[test]
fn waiting_for_another_build_can_be_stopped() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    let turn = pc.cache.turn(&sha(&bytes), &Cancel::new()).unwrap();
    let http = Internet::new(move |_, _| Answer::new(200, &data(1000)));
    let cancel = Cancel::new();
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| pc.fetcher(&http).fetch(&ids(&["a"]), &NoProgress, &cancel));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!waiting.is_finished());
        cancel.cancel();
        assert_eq!(waiting.join().unwrap().unwrap_err().error, FetchError::Cancelled);
    });
    drop(turn);
    pc.fetch(&http, &["a"]).unwrap();
}

#[test]
fn cancelling_keeps_what_is_there() {
    /// Presses "Cancel" after the first piece of the first answer.
    struct Impatient<'a>(&'a Internet, Cancel);
    struct Body(Box<dyn Read + Send>, Cancel);
    impl Read for Body {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = self.0.read(buffer)?;
            if count >= 1000 {
                self.1.cancel();
            }
            Ok(count)
        }
    }
    impl Http for Impatient<'_> {
        fn send(&self, request: &Request<'_>) -> Result<Reply, SendError> {
            let Reply { status, headers, body } = self.0.send(request)?;
            Ok(Reply { status, headers, body: Box::new(Body(body, self.1.clone())) })
        }
    }
    let bytes = data(400_000);
    let pc = Pc::new(&bytes);
    let sent = bytes.clone();
    let http = Internet::new(move |_, seen| match seen.header("range") {
        None => Answer::new(200, &sent).with("ETag", "\"a\""),
        Some(range) => {
            let from: usize = range["bytes=".len()..range.len() - 1].parse().unwrap();
            Answer::new(206, &sent[from..]).with("Content-Range", format!("bytes {from}-399999/400000"))
        }
    });
    let cancel = Cancel::new();
    let fetcher = Fetcher { http: &Impatient(&http, cancel.clone()), ..pc.fetcher(&http) };
    let failure = fetcher.fetch(&ids(&["a"]), &NoProgress, &cancel).unwrap_err();
    assert_eq!(failure.error, FetchError::Cancelled);
    assert!(!pc.blob(&bytes).exists());
    pc.fetch(&http, &["a"]).unwrap();
    assert!(http.request(1).header("range").is_some());
    assert_eq!(fs::read(pc.blob(&bytes)).unwrap(), bytes);
}

// A login page in place of the rest is no reason to throw the first part away.
#[test]
fn a_login_page_does_not_cost_the_partial_file() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    pc.leave_part(&bytes, 400, "\"a\"");
    let http = Internet::new(|_, _| Answer::new(200, b"<html>Log in"));
    assert_eq!(pc.fetch(&http, &["a"]), Err(FetchError::Portal));
    let sent = bytes.clone();
    let http = Internet::new(move |_, seen| {
        assert_eq!(seen.header("range"), Some("bytes=400-"));
        Answer::new(206, &sent[400..]).with("Content-Range", "bytes 400-999/1000")
    });
    pc.fetch(&http, &["a"]).unwrap();
}

#[test]
fn unknown_and_revoked_downloads() {
    let bytes = data(1000);
    let mut pc = Pc::new(&bytes);
    let sent = bytes.clone();
    let http = Internet::new(move |_, _| Answer::new(200, &sent));
    assert_eq!(pc.fetch(&http, &["b"]), Err(FetchError::NotInCatalogue("b".parse().unwrap())));
    pc.fetch(&http, &["a"]).unwrap();
    pc.cache.revoke([sha(&bytes)]);
    assert_eq!(pc.fetcher(&http).missing(&ids(&["a"])).unwrap().len(), 1);
    assert_eq!(pc.fetch(&http, &["a"]), Err(FetchError::Revoked));
    assert!(!pc.blob(&bytes).exists());
    assert_eq!(http.count(), 1);
}

#[test]
fn a_full_disk_is_noticed_before_the_download() {
    struct Full;
    impl DiskSpace for Full {
        fn free_bytes(&self, _: &std::path::Path) -> Option<u64> {
            Some(64 * 1024 * 1024)
        }
    }
    let pc = Pc::new(&data(1000));
    let http = Internet::off();
    let fetcher = Fetcher { space: &Full, ..pc.fetcher(&http) };
    let failure = fetcher.fetch(&ids(&["a"]), &NoProgress, &Cancel::new()).unwrap_err();
    assert_eq!(failure.error, FetchError::NoSpace { needed: Some(1000) });
    assert_eq!(http.count(), 0);
}

#[test]
fn one_window_at_a_time_and_only_in_our_folder() {
    let folder = TempDir::new();
    let first = Cache::open(folder.path()).unwrap();
    assert_eq!(Cache::open(folder.path()).unwrap_err(), FetchError::AlreadyRunning);
    drop(first);
    Cache::open(folder.path()).unwrap();

    let folder = TempDir::new();
    fs::create_dir(folder.path().join("cache")).unwrap();
    fs::write(folder.path().join("cache/holiday.jpg"), "x").unwrap();
    assert_eq!(Cache::open(folder.path()).unwrap_err(), FetchError::FolderNotOurs);
}

// A program that starts has a copy of our locks for a moment. That is no second window.
#[test]
fn a_lock_that_is_held_for_a_moment_is_no_second_window() {
    let folder = TempDir::new();
    let first = Cache::open(folder.path()).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(Duration::from_millis(8));
            drop(first);
        });
        Cache::open(folder.path()).unwrap();
    });
}

// Also when no window has ever been there, and all of them make the folders at once.
#[test]
fn windows_that_open_at_the_same_moment() {
    for round in 0..200 {
        let folder = TempDir::new();
        let start = std::sync::Barrier::new(4);
        let results: Vec<_> = std::thread::scope(|scope| {
            let open = || {
                start.wait();
                Cache::open_within(folder.path(), Duration::ZERO)
            };
            let threads: Vec<_> = (0..4).map(|_| scope.spawn(open)).collect();
            // All results are kept, so the lock is held until the last one has tried.
            threads.into_iter().map(|thread| thread.join().unwrap()).collect()
        });
        let losers: Vec<_> = results.into_iter().filter_map(Result::err).collect();
        assert_eq!(losers, vec![FetchError::AlreadyRunning; 3], "round {round}");
    }
}

#[test]
fn cleaning_removes_only_old_files_of_ours() {
    let (used, unused) = (data(1000), data(2000));
    let mut pc = Pc::with(&[single_file("a", &used), single_file("b", &unused)]);
    let (one, two) = (used.clone(), unused.clone());
    let http = Internet::new(move |_, seen| Answer::new(200, if seen.url.ends_with("a.efi") { &one } else { &two }));
    pc.fetch(&http, &["a", "b"]).unwrap();
    pc.leave_part(&used, 400, "\"a\"");
    fs::write(pc.folder.path().join("partial/notes.txt"), "mine").unwrap();
    // What a crash leaves behind while an image from Apple is put in place.
    let half_stored = pc.folder.path().join(format!("partial/recovery-{}.new", sha(b"list")));
    fs::create_dir(&half_stored).unwrap();
    let needed = [sha(&used)].into();
    let later = |days: u64| SystemTime::now() + Duration::from_secs(days * 24 * 60 * 60);
    assert_eq!(pc.cache.clean(&needed, later(10)).unwrap(), Cleaned::default());
    assert_eq!(pc.cache.clean(&needed, later(15)).unwrap().files, 2);
    assert_eq!(pc.cache.clean(&needed, later(91)).unwrap(), Cleaned { files: 1, bytes: 2000 });
    assert!(!half_stored.exists());
    assert!(pc.blob(&used).exists() && pc.folder.path().join("partial/notes.txt").exists());
    pc.cache.revoke([sha(&used)]);
    assert_eq!(pc.cache.clean(&needed, later(0)).unwrap().files, 1);
}

/// The person wants the room. What is not ours stays, also inside our folders.
#[test]
fn clearing_removes_every_download_and_nothing_else() {
    let (one, two) = (data(1000), data(2000));
    let pc = Pc::with(&[single_file("a", &one), single_file("b", &two)]);
    let (a, b) = (one.clone(), two.clone());
    let http = Internet::new(move |_, seen| Answer::new(200, if seen.url.ends_with("a.efi") { &a } else { &b }));
    pc.fetch(&http, &["a", "b"]).unwrap();
    pc.leave_part(&one, 400, "\"a\"");
    let root = pc.folder.path().to_owned();
    let put = |path: &str, bytes: usize| {
        fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        fs::write(root.join(path), vec![1; bytes]).unwrap();
    };
    for (path, bytes) in [("cache/recovery/1-2/BaseSystem.dmg", 5000), ("cache/recovery/1-2/BaseSystem.chunklist", 10), ("cache/recovery/1-2/info.json", 5)] {
        put(path, bytes);
    }
    for mine in ["cache/recovery/3-4/holiday.jpg", "cache/holiday.jpg", "partial/notes.txt", "catalogue/revoked.json"] {
        put(mine, 7);
    }
    let size = pc.cache.size().unwrap();
    assert!((8415..9500).contains(&size), "{size}");
    assert_eq!(pc.cache.clear().unwrap().bytes, size);
    assert_eq!((pc.cache.size().unwrap(), pc.cache.clear().unwrap()), (0, Cleaned::default()));
    for mine in ["cache/recovery/3-4/holiday.jpg", "cache/holiday.jpg", "partial/notes.txt", "catalogue/revoked.json", "cache/.lock"] {
        assert!(root.join(mine).exists(), "{mine}");
    }
    assert!(!root.join("cache/recovery/1-2").exists() && !pc.blob(&one).exists());
    pc.fetch(&http, &["a", "b"]).unwrap();
}

#[cfg(unix)]
#[test]
fn a_link_in_the_cache_is_not_followed() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    let other = pc.folder.path().join("other");
    fs::write(&other, &bytes).unwrap();
    fs::create_dir_all(pc.blob(&bytes).parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&other, pc.blob(&bytes)).unwrap();
    assert_eq!(pc.fetch(&Internet::off(), &["a"]), Err(FetchError::Offline));
    assert_eq!(fs::read(other).unwrap(), bytes);
}

// Nothing outside our folders is changed, whatever lies in place of our files.
#[cfg(unix)]
#[test]
fn an_unfinished_file_is_never_a_link() {
    use std::os::unix::fs::symlink;
    let bytes = data(1000);
    // A link, a link to nothing, and a second name for the same file.
    let make: [fn(&std::path::Path, &std::path::Path); 3] = [
        |other, part| symlink(other, part).unwrap(),
        |other, part| symlink(other.with_extension("new"), part).unwrap(),
        |other, part| fs::hard_link(other, part).unwrap(),
    ];
    for (number, make) in make.into_iter().enumerate() {
        for good in [false, true] {
            let pc = Pc::new(&bytes);
            let outside = TempDir::new();
            let other = outside.path().join("holiday.jpg");
            fs::write(&other, b"mine").unwrap();
            let part = pc.cache.part(&sha(&bytes).to_string());
            // The note is written through a file with the ending "new".
            let note = part.with_extension("part.new");
            make(&other, &part);
            make(&other, &note);
            let sent = bytes.clone();
            let http = Internet::new(move |_, _| {
                Answer::new(200, if good { &sent } else { &sent[..500] }).claims(1000).with("ETag", "\"a\"")
            });
            assert_eq!(pc.fetch(&http, &["a"]).is_ok(), good, "{number}");
            assert_eq!(files_in(outside.path()), ["holiday.jpg"], "{number}");
            assert_eq!(fs::read(&other).unwrap(), b"mine", "{number}");
            if good {
                assert!(fs::symlink_metadata(pc.blob(&bytes)).unwrap().is_file());
                assert_eq!(pc.fetch(&Internet::off(), &["a"]), Ok(Fetched { from_cache: 1, downloaded: 0 }));
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn our_folders_and_the_lock_are_never_links() {
    use std::os::unix::fs::symlink;
    let outside = TempDir::new();
    let bytes = data(1000);
    for name in ["cache", "partial", "catalogue"] {
        let folder = TempDir::new();
        // Even if the other folder has our marker.
        fs::write(outside.path().join(".hackbook-folder"), "").unwrap();
        symlink(outside.path(), folder.path().join(name)).unwrap();
        assert_eq!(Cache::open(folder.path()).unwrap_err(), FetchError::FolderNotOurs, "{name}");
    }
    let pc = Pc::new(&bytes);
    let root = pc.folder.path().to_owned();
    symlink(outside.path(), root.join("cache/blobs")).unwrap();
    let sent = bytes.clone();
    let http = Internet::new(move |_, _| Answer::new(200, &sent));
    assert_eq!(pc.fetch(&http, &["a"]), Err(FetchError::FolderNotOurs));
    assert_eq!(files_in(outside.path()), [".hackbook-folder"]);

    let folder = TempDir::new();
    drop(Cache::open(folder.path()).unwrap());
    let lock = folder.path().join("cache/.lock");
    fs::remove_file(&lock).unwrap();
    symlink(outside.path().join("made"), &lock).unwrap();
    assert_eq!(Cache::open(folder.path()).unwrap_err(), FetchError::FolderNotOurs);
    assert_eq!(files_in(outside.path()), [".hackbook-folder"]);
}

// Rule D10. The device /dev/null takes every byte, but can't be flushed.
#[cfg(target_os = "linux")]
#[test]
fn a_file_is_flushed_and_checked_before_it_gets_its_name() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    let part = pc.cache.part(&sha(&bytes).to_string());
    fs::write(&part, &bytes).unwrap();
    let keep = |file| pc.cache.keep(file, &part, &sha(&bytes));
    let null = fs::File::open("/dev/null").unwrap();
    assert_eq!(keep(null), Err(FetchError::Storage(std::io::ErrorKind::InvalidInput)));
    // Another file took the place of the one that was checked.
    let checked = fs::File::open(&part).unwrap();
    fs::rename(&part, pc.folder.path().join("away")).unwrap();
    fs::write(&part, b"other").unwrap();
    assert_eq!(keep(checked), Err(FetchError::Storage(std::io::ErrorKind::InvalidData)));
    assert!(!pc.blob(&bytes).exists());
    keep(fs::File::open(&part).unwrap()).unwrap();
}

// Opening a pipe would wait for ever.
#[cfg(unix)]
#[test]
fn a_pipe_in_place_of_a_file_does_not_hold_us() {
    let bytes = data(1000);
    let pc = Pc::new(&bytes);
    let part = pc.cache.part(&sha(&bytes).to_string());
    let root = pc.folder.path();
    for path in [&part, &part.with_extension("part.json"), &root.join("catalogue/revoked.json")] {
        assert!(std::process::Command::new("mkfifo").arg(path).status().unwrap().success());
    }
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let sent = bytes.clone();
        let result = pc.fetch(&Internet::new(move |_, _| Answer::new(200, &sent)), &["a"]);
        let support = AppSupport { version: "0.1.0".parse().unwrap(), config_schemas: Vec::new() };
        let store = CatalogueStore::open(&pc.cache, Signed::TEMPLATE, &NoKeys, &support).unwrap();
        // A list that can't be read is not an empty list.
        done.send((result.is_ok(), store.revoked_incomplete)).unwrap();
    });
    assert_eq!(wait.recv_timeout(Duration::from_secs(10)), Ok((true, true)));
}
