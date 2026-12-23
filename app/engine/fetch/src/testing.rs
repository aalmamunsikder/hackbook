//! Helpers for the tests: a small web server on 127.0.0.1, a clock that never waits,
//! folders that remove themselves, and hand-made zip files. All data is made up.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hackbook_types::{ComponentId, Sha256Hash};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::*;

pub fn sha(bytes: &[u8]) -> Sha256Hash {
    Sha256Hash(Sha256::digest(bytes).into())
}

pub fn ids(names: &[&str]) -> BTreeSet<ComponentId> {
    names.iter().map(|name| name.parse().unwrap()).collect()
}

/// Bytes that are not a web page and not all the same.
pub fn data(size: usize) -> Vec<u8> {
    (0..size).map(|n| (n * 7 + n / 251) as u8).collect()
}

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("hackbook-fetch-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).unwrap();
        TempDir(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every file below a folder, for "nothing else was written".
pub fn files_in(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for item in std::fs::read_dir(folder).unwrap() {
        let path = item.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        if path.is_dir() {
            found.extend(files_in(&path).into_iter().map(|inner| format!("{name}/{inner}")));
        } else {
            found.push(name);
        }
    }
    found.sort();
    found
}

/// Remembers how long the work wanted to wait.
#[derive(Default)]
pub struct TestClock(pub Mutex<Vec<u64>>);

impl Clock for TestClock {
    fn now(&self) -> Duration {
        Duration::ZERO
    }

    fn wait(&self, time: Duration, _: &Cancel) {
        self.0.lock().unwrap().push(time.as_secs());
    }

    fn jitter(&self) -> Duration {
        Duration::ZERO
    }
}

#[derive(Default)]
pub struct Events(pub Mutex<Vec<FetchEvent>>);

impl Progress for Events {
    fn event(&self, event: FetchEvent) {
        self.0.lock().unwrap().push(event);
    }
}

/// A request as the server saw it.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub method: String,
    /// `github.com/owner/...`
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

#[derive(Clone, Debug)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    /// `Content-Length`, if it is not the real length.
    pub claims: Option<usize>,
}

impl Answer {
    pub fn new(status: u16, body: &[u8]) -> Self {
        Answer { status, headers: Vec::new(), body: body.to_vec(), claims: None }
    }

    pub fn with(mut self, name: &'static str, value: impl ToString) -> Self {
        self.headers.push((name, value.to_string()));
        self
    }

    pub fn claims(mut self, length: usize) -> Self {
        self.claims = Some(length);
        self
    }
}

type Handler = dyn Fn(usize, &Seen) -> Answer + Send + Sync;

/// Stands in for the whole internet. It is also an [`Http`]: every address is asked
/// for at `http://127.0.0.1:<port>/<host>/<path>`, through the real client.
pub struct Internet {
    port: u16,
    pub seen: Arc<Mutex<Vec<Seen>>>,
    client: UreqHttp,
}

impl Internet {
    /// The handler gets the number of the request, from 0, and the request.
    pub fn new(handler: impl Fn(usize, &Seen) -> Answer + Send + Sync + 'static) -> Self {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (log, handler): (_, Arc<Handler>) = (seen.clone(), Arc::new(handler));
        std::thread::spawn(move || {
            for stream in server.incoming().flatten() {
                let (log, handler) = (log.clone(), handler.clone());
                std::thread::spawn(move || serve(stream, &log, &*handler));
            }
        });
        Internet { port, seen, client: UreqHttp::for_tests(Duration::from_secs(30)) }
    }

    /// Every connection is refused. Nobody listens on port 1, and no other test can
    /// get it by chance.
    pub fn off() -> Self {
        Internet { port: 1, seen: Arc::default(), client: UreqHttp::for_tests(Duration::from_secs(30)) }
    }

    pub fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    pub fn request(&self, at: usize) -> Seen {
        self.seen.lock().unwrap()[at].clone()
    }
}

impl Http for Internet {
    fn send(&self, request: &Request<'_>) -> Result<Reply, SendError> {
        let (_, rest) = request.url.as_str().split_once("://").unwrap();
        self.client.send_to(&format!("http://127.0.0.1:{}/{rest}", self.port), request)
    }
}

fn serve(stream: TcpStream, log: &Mutex<Vec<Seen>>, handler: &Handler) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut words = line.split(' ');
    let mut seen = Seen { method: words.next().unwrap().into(), ..Seen::default() };
    seen.url = words.next().unwrap().trim_start_matches('/').to_owned();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let Some((name, value)) = line.trim().split_once(':') else { break };
        seen.headers.push((name.to_owned(), value.trim().to_owned()));
    }
    let length = seen.header("content-length").map_or(0, |n| n.parse().unwrap());
    reader.take(length).read_to_end(&mut seen.body).unwrap();
    let number = {
        let mut log = log.lock().unwrap();
        log.push(seen.clone());
        log.len() - 1
    };
    let answer = handler(number, &seen);
    let mut head = format!("HTTP/1.1 {} Test\r\nConnection: close\r\n", answer.status);
    head += &format!("Content-Length: {}\r\n", answer.claims.unwrap_or(answer.body.len()));
    for (name, value) in &answer.headers {
        head += &format!("{name}: {value}\r\n");
    }
    let mut stream = stream;
    let _ = stream.write_all((head + "\r\n").as_bytes());
    let _ = stream.write_all(&answer.body);
}

// --- catalogues --------------------------------------------------------------

/// A component with one file at `github.com/example/<id>/releases/download/1.0/<id>.efi`.
pub fn single_file(id: &str, bytes: &[u8]) -> Value {
    json!({
        "id": id,
        "displayName": id.to_uppercase(),
        "version": "1.0",
        "origin": { "kind": "officialRelease", "repo": format!("example/{id}"), "tag": "1.0" },
        "urls": [format!("https://github.com/example/{id}/releases/download/1.0/{id}.efi")],
        "size": bytes.len(),
        "sha256": sha(bytes),
        "payload": { "kind": "singleFile", "output": format!("{id}.efi") },
        "licence": { "spdx": null, "textUrl": null, "notice": null },
    })
}

pub fn zip_file(id: &str, archive: &[u8], extract: Value) -> Value {
    let mut component = single_file(id, archive);
    component["payload"] = json!({ "kind": "zipArchive", "extract": extract });
    component
}

pub fn catalogue_json(sequence: u64, components: &[Value]) -> Value {
    json!({
        "format": 1,
        "status": "published",
        "sequence": sequence,
        "publishedUtc": "2026-12-22T00:00:00Z",
        "minAppVersion": "0.1.0",
        "opencoreVersion": "9.9.9",
        "configSchema": "test",
        "components": components,
        "recovery": [],
        "revokedSha256": [],
    })
}

/// The real questions to Apple, each with a made-up answer.
pub fn recovery_rows() -> Value {
    let sources: Value = serde_json::from_slice(include_bytes!("../catalogue/sources.json")).unwrap();
    let mut rows = sources["recovery"].clone();
    for row in rows.as_array_mut().unwrap() {
        row["seen"] = json!({ "product": "000-00000", "size": 1, "chunklistSha256": sha(b"another list") });
    }
    rows
}

pub fn catalogue(components: &[Value]) -> Catalogue {
    Catalogue::parse(catalogue_json(1, components).to_string().as_bytes()).unwrap()
}

// --- zip files ----------------------------------------------------------------

/// One entry, stored without compression. `mode` is the Unix file mode.
pub struct ZipEntry<'a> {
    pub name: &'a [u8],
    pub bytes: &'a [u8],
    pub mode: u32,
    pub flags: u16,
    /// Extra fields, only in the list at the end of the archive.
    pub extra: &'a [u8],
}

pub fn entry<'a>(name: &'a str, bytes: &'a [u8]) -> ZipEntry<'a> {
    ZipEntry { name: name.as_bytes(), bytes, mode: 0, flags: 0, extra: &[] }
}

pub fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg()))
    })
}

/// Writes exactly what it is told, dangerous names and doubles included.
pub fn zip(entries: &[ZipEntry<'_>]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for e in entries {
        let mut common = Vec::new();
        for half in [20, e.flags, 0, 0, 0x21] {
            common.extend(half.to_le_bytes());
        }
        for word in [crc(e.bytes), e.bytes.len() as u32, e.bytes.len() as u32] {
            common.extend(word.to_le_bytes());
        }
        common.extend((e.name.len() as u16).to_le_bytes());
        let start = out.len() as u32;
        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend([0, 0]);
        out.extend(e.name);
        out.extend(e.bytes);
        // Made by Unix, version 3.0.
        list.extend(b"PK\x01\x02\x1e\x03");
        list.extend(&common);
        list.extend((e.extra.len() as u16).to_le_bytes());
        list.extend([0; 6]);
        list.extend((e.mode << 16).to_le_bytes());
        list.extend(start.to_le_bytes());
        list.extend(e.name);
        list.extend(e.extra);
    }
    let start = out.len() as u32;
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0, 0]);
    out
}
