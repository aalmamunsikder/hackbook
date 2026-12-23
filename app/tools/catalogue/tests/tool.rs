//! The tool with a made-up internet. All files and hashes here are made up.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use hackbook_catalogue_tool::{make, Digest, Job, Limits, Made, Sources, Stop};
use hackbook_fetch::{
    Cache, Cancel, Catalogue, Fetcher, Headers, Http, NoProgress, Origin, Payload, Reply, Request, SendError, SystemClock,
    UnknownSpace,
};
use serde_json::{json, Value};
use sha2::Digest as _;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const LILU: &str = "https://github.com/example/Lilu/releases/download/1.0/Lilu.zip";
const PATCHES: &str = "https://raw.githubusercontent.com/example/p/0123456789abcdef0123456789abcdef01234567/patches.plist";

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("catalogue-tool-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Net {
    files: BTreeMap<String, Vec<u8>>,
    asked: Mutex<Vec<String>>,
}

impl Http for Net {
    fn send(&self, request: &Request<'_>) -> Result<Reply, SendError> {
        let agent = request.headers.iter().find(|(name, _)| *name == "User-Agent").map(|(_, value)| value.as_str());
        let url = request.url.as_str();
        let apple = request.url.host().ends_with(".apple.com");
        assert_eq!(agent, Some(if apple { "InternetRecovery/1.0" } else { "catalogue-tool/1.0" }));
        self.asked.lock().unwrap().push(url.to_owned());
        let reply = |status, headers: Vec<(String, String)>, body: &[u8]| {
            Ok(Reply { status, headers: Headers::new(headers), body: Box::new(Cursor::new(body.to_vec())) })
        };
        // GitHub sends every release download to a storage server.
        if let Some(rest) = url.strip_prefix("https://github.com/") {
            let to = format!("https://release-assets.githubusercontent.com/{rest}");
            return reply(302, vec![("Location".into(), to)], b"");
        }
        let url = url.replace("https://release-assets.githubusercontent.com/", "https://github.com/");
        match self.files.get(&url) {
            Some(body) if apple => reply(200, vec![("Set-Cookie".into(), "session=made-up".into())], body),
            Some(body) => reply(200, vec![], body),
            None => reply(404, vec![], b""),
        }
    }
}

fn sha(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn plist(identifier: &str, library: &str) -> Vec<u8> {
    format!(
        "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{identifier}</string>
        <key>CFBundleVersion</key><string>1.0</string><key>CFBundleExecutable</key><string>P</string>
        <key>OSBundleLibraries</key><dict>{library}</dict>
        <key>IOKitPersonalities</key><dict><key>A</key><dict><key>IOPCIMatch</key>
        <string>0x15b88086 0x15b78086</string></dict></dict></dict></plist>"
    )
    .into_bytes()
}

const PROGRAM: &[u8] = &[0xcf, 0xfa, 0xed, 0xfe, 7, 0, 0, 1, 3, 0, 0, 0];

fn lilu(library: &str, program: &[u8]) -> Vec<u8> {
    zip(&[
        ("Lilu.kext/Contents/Info.plist", &plist("org.example.lilu", library)),
        ("Lilu.kext/Contents/MacOS/P", program),
        ("Lilu.kext/Contents/PlugIns/In.kext/Contents/Info.plist", &plist("org.example.in", "")),
        ("Lilu.kext/Contents/PlugIns/In.kext/Contents/MacOS/P", PROGRAM),
        ("README.md", b"not taken"),
    ])
}

fn release(name: &str, tag: &str, file: &[u8], digest: Option<String>) -> Vec<u8> {
    let digest = digest.map(|hash| format!("sha256:{hash}"));
    json!({ "tag_name": tag, "draft": false, "other": 1,
        "assets": [{ "name": name, "size": file.len(), "digest": digest, "id": 7 }] })
    .to_string()
    .into_bytes()
}

/// A table of the planner, with the first kernel of Lilu and of its only build.
fn limits(kext: &str, build: &str) -> Limits {
    let builds = json!([{ "component": "lilu", "kernel": { "min": build, "max": "" }, "bundles": [{ "path": "Lilu.kext" }] },
        { "bundles": [{ "path": "Ours.kext" }] }]);
    Limits::read(&json!({ "kexts": [{ "id": "Lilu", "kernel": { "min": kext, "max": "" }, "builds": builds }] }).to_string()).unwrap()
}

struct World {
    folder: Folder,
    net: Net,
    sources: Value,
    limits: Limits,
}

impl World {
    fn new(lilu: Vec<u8>, digest: Option<String>) -> World {
        let opencore = zip(&[("X64/OpenCore.efi", b"made-up program")]);
        let own = "https://api.github.com/repos/example/";
        let files = [
            (format!("{own}Lilu/releases/tags/1.0"), release("Lilu.zip", "1.0", &lilu, digest)),
            (format!("{own}oc/releases/tags/9.9"), release("oc.zip", "9.9", &opencore, None)),
            (LILU.to_owned(), lilu),
            ("https://github.com/example/oc/releases/download/9.9/oc.zip".to_owned(), opencore),
            (PATCHES.to_owned(), b"made-up patches".to_vec()),
        ];
        let licence = json!({ "spdx": null, "textUrl": null, "notice": null });
        let sources = json!({
            "about": "made up", "minAppVersion": "0.1.0", "configSchema": "9.9",
            "downloads": [
                { "id": "opencore", "displayName": "OpenCore", "version": "9.9", "licence": licence,
                  "from": { "kind": "release", "repo": "example/oc", "tag": "9.9", "asset": "oc.zip" },
                  "take": { "kind": "zip", "files": [{ "source": "X64/OpenCore.efi", "output": "OpenCore.efi" }] } },
                { "id": "lilu", "displayName": "Lilu", "version": "1.0", "licence": licence,
                  "from": { "kind": "release", "repo": "example/Lilu", "tag": "1.0", "asset": "Lilu.zip" },
                  "take": { "kind": "zip", "files": [
                      { "source": "Lilu.kext", "output": "Lilu.kext", "identifier": "org.example.lilu" }] } },
                { "id": "patches", "displayName": "Patches", "version": "0123456", "licence": licence,
                  "from": { "kind": "commit", "repo": "example/p", "commit": COMMIT, "path": "patches.plist" },
                  "take": { "kind": "patches", "output": "patches.plist" } },
                { "id": "later", "displayName": "Later", "version": "3", "state": "notMeasured", "licence": licence,
                  "from": { "kind": "release", "repo": "example/later", "tag": "3", "asset": "later.zip" },
                  "take": { "kind": "zip", "files": [{ "source": "L.kext", "output": "L.kext" }] } },
            ],
        });
        World { folder: Folder::new(), net: Net { files: files.into(), asked: Mutex::default() }, sources, limits: limits("", "") }
    }

    fn good() -> World {
        let lilu = lilu("", PROGRAM);
        let digest = sha(&lilu);
        World::new(lilu, Some(digest))
    }

    fn make(&self, last: Option<&Catalogue>, time: &str) -> Result<Made, Stop> {
        let sources = Sources::read(self.sources.to_string().as_bytes())?;
        make(&Job { sources: &sources, data: &self.folder.0, last, published: time.parse().unwrap(), http: &self.net, limits: &self.limits })
    }

    fn error(&self) -> String {
        self.make(None, "2026-12-22T10:00:00Z").unwrap_err().to_string()
    }
}

#[test]
fn a_catalogue_that_the_app_can_use_without_the_internet() {
    let world = World::good();
    let made = world.make(None, "2026-12-22T10:00:00Z").unwrap();
    assert_eq!(made.catalogue, Catalogue::parse(made.json.as_bytes()).unwrap());
    let digests: Vec<_> = made.measured.iter().map(|item| (item.id.as_str(), item.digest, item.downloaded)).collect();
    let none = Digest::NonePublished;
    assert_eq!(digests, [("opencore", none, true), ("lilu", Digest::Same, true), ("patches", none, true)]);
    let ids: Vec<_> = made.catalogue.components.iter().map(|item| item.id.clone()).collect();
    let Payload::ZipArchive { kexts, .. } = &made.catalogue.component(&ids[1]).unwrap().payload else { panic!() };
    assert_eq!(kexts[0].pci_matches, ["0x15b78086", "0x15b88086"]);
    assert_eq!(kexts[1].path.as_str(), "Lilu.kext/Contents/PlugIns/In.kext");
    // Only the three files that shall be measured, and what GitHub says about two of them.
    assert!(!world.net.asked.lock().unwrap().iter().any(|url| url.contains("later")));

    // The app finds everything, and unpacking gives the same tree hashes.
    world.net.asked.lock().unwrap().clear();
    {
        let cache = Cache::open(&world.folder.0).unwrap();
        let clock = SystemClock::default();
        let fetcher =
            Fetcher { catalogue: &made.catalogue, cache: &cache, http: &world.net, clock: &clock, space: &UnknownSpace };
        assert_eq!(fetcher.fetch(&ids.iter().cloned().collect(), &NoProgress, &Cancel::new()).unwrap().downloaded, 0);
        let build = Folder::new();
        for id in &ids {
            fetcher.unpack(id, &build.0, &NoProgress, &Cancel::new()).unwrap();
        }
    }

    // A second run asks nobody and changes nothing.
    let again = world.make(Some(&made.catalogue), "2027-01-01T00:00:00Z").unwrap();
    assert_eq!((again.changed, &again.json), (false, &made.json));
    assert_eq!(*world.net.asked.lock().unwrap(), [""; 0]);
    let left: Vec<_> = std::fs::read_dir(&world.folder.0).unwrap().map(|item| item.unwrap().file_name()).collect();
    assert!(!left.iter().any(|name| name.to_string_lossy().starts_with("unpacked")), "{left:?}");
}

/// Apple's real list for macOS Mojave, because only Apple can sign one.
const LIST: &[u8] = include_bytes!("../../../engine/fetch/src/recovery/mojave.chunklist");
const BOARD: &str = "Mac-7BA5B2DFE22DDD8C";

fn ask_apple(world: &mut World, product: &str, list: &[u8]) {
    let answer = format!(
        "AP: {product}\nAU: http://oscdn.apple.com/x.dmg\nAH: 1\nAT: a\nCU: http://oscdn.apple.com/x.chunklist\nCH: 2\nCT: b"
    );
    world.net.files.insert("https://osrecovery.apple.com/".into(), vec![]);
    world.net.files.insert("https://osrecovery.apple.com/InstallationPayload/RecoveryImage".into(), answer.into_bytes());
    world.net.files.insert("http://oscdn.apple.com/x.chunklist".into(), list.to_vec());
    world.sources["recovery"] =
        json!([{ "macos": "mojave", "boardId": BOARD, "mlb": "00000000000KXPG00", "osType": "default" }]);
}

#[test]
fn what_apple_answers_goes_into_the_catalogue() {
    let mut world = World::good();
    ask_apple(&mut world, "000-11111", LIST);
    let made = world.make(None, "2026-12-22T10:00:00Z").unwrap();
    let seen = made.catalogue.recovery[0].seen.clone().unwrap();
    assert_eq!((seen.product.as_str(), seen.size), ("000-11111", 480_292_242));
    assert_eq!(seen.chunklist_sha256.to_string(), sha(LIST));
    let asked = |world: &World| world.net.asked.lock().unwrap().iter().filter(|url| url.contains("apple.com")).count();
    // Session, question and list. Never the image.
    assert_eq!(asked(&world), 3);
    assert!(!world.net.asked.lock().unwrap().iter().any(|url| url.ends_with(".dmg")));

    // The answer is kept for the same question only.
    ask_apple(&mut world, "000-22222", LIST);
    let again = world.make(Some(&made.catalogue), "2027-01-01T00:00:00Z").unwrap();
    assert_eq!((again.changed, asked(&world), again.remarks.len()), (false, 3, 0));
    world.sources["recovery"][0]["osType"] = json!("latest");
    let new = world.make(Some(&made.catalogue), "2027-01-01T00:00:00Z").unwrap();
    assert_eq!((new.changed, asked(&world), new.catalogue.sequence), (true, 6, 2));
    assert!(new.remarks[0].contains("Apple has another image"), "{:?}", new.remarks);
}

#[test]
fn an_answer_that_apple_has_not_signed_stops_everything() {
    let mut world = World::good();
    let mut list = LIST.to_vec();
    list[40] ^= 1;
    ask_apple(&mut world, "000-11111", &list);
    assert!(world.error().contains("not genuine"));
    // What only the tool may write, and the number of a real Mac.
    for (field, value) in [
        ("seen", json!({ "product": "1", "size": 1, "chunklistSha256": sha(b"x") })),
        ("mlb", json!("C0212345678KXPG00")),
    ] {
        let mut world = World::good();
        ask_apple(&mut world, "000-11111", LIST);
        world.sources["recovery"][0][field] = value;
        world.error();
        assert_eq!(*world.net.asked.lock().unwrap(), [""; 0]);
    }
}

#[test]
fn another_file_than_the_published_one_stops_everything() {
    let world = World::new(lilu("", PROGRAM), Some(sha(b"another file")));
    assert!(world.error().contains("not the published one"));
    // A smaller file, with the right name.
    let mut world = World::good();
    world.net.files.insert(LILU.into(), b"short".to_vec());
    assert!(world.error().contains("not the published one"));
}

#[test]
fn a_fixed_address_must_always_give_the_same_file() {
    let mut world = World::good();
    let first = world.make(None, "2026-12-22T10:00:00Z").unwrap();
    // On another computer, so nothing is in the cache.
    world.folder = Folder::new();
    world.net.files.insert(PATCHES.into(), b"changed patches".to_vec());
    let error = world.make(Some(&first.catalogue), "2027-01-01T00:00:00Z").unwrap_err();
    assert!(error.to_string().starts_with("patches: "), "{error}");
}

#[test]
fn kexts_that_cannot_work_are_refused() {
    let error = |library: &str, program: &[u8]| World::new(lilu(library, program), None).error();
    assert!(error("", b"no program").contains("no code for these PCs"));
    let needs = |name: &str, version: &str| format!("<key>{name}</key><string>{version}</string>");
    assert!(error(&needs("org.example.none", "1"), PROGRAM).contains("is not in the catalogue"));
    assert!(error(&needs("org.example.in", "1.1"), PROGRAM).contains("needs org.example.in 1.1"));
    let good = needs("com.apple.kpi.iokit", "8.0") + &needs("org.example.in", "0.9.12");
    World::new(lilu(&good, PROGRAM), None).make(None, "2026-12-22T10:00:00Z").unwrap();
    let mut world = World::good();
    world.sources["downloads"][1]["take"]["files"][0]["identifier"] = json!("org.example.other");
    assert!(world.error().contains("the identifier is org.example.lilu"));
}

/// The planner would name the kext on a macOS where it stays off.
#[test]
fn a_kext_for_a_newer_macos_than_our_table_says_is_refused() {
    let needs = "<key>com.apple.kpi.iokit</key><string>18.5</string>";
    let mut world = World::new(lilu(needs, PROGRAM), None);
    let from = |world: &World, id: usize| {
        let made = world.make(None, "2026-12-22T10:00:00Z").unwrap();
        let Payload::ZipArchive { kexts, .. } = made.catalogue.components[1].payload.clone() else { panic!() };
        kexts[id].lowest_kernel.map(|kernel| kernel.to_string())
    };
    // Without a limit in the table, it is for every macOS from 10.13 on.
    for (kext, build) in [("", ""), ("18.0.0", ""), ("18.4.99", "17.0.0")] {
        world.limits = limits(kext, build);
        assert!(world.error().contains("Lilu.kext: needs kernel 18.5.0, and kexts.json has it from "));
    }
    for (kext, build) in [("18.5.0", ""), ("", "19.0.0"), ("17.0.0", "18.5.0")] {
        world.limits = limits(kext, build);
        assert_eq!(from(&world, 0).as_deref(), Some("18.5.0"));
    }
    assert_eq!(from(&world, 1), None);
}

/// The build server names a release after the first 7 digits of the commit.
#[test]
fn a_build_of_dortania() {
    let mut world = World::good();
    let (tag, file) = (format!("Lilu-{}", &COMMIT[..7]), lilu("", PROGRAM));
    let own = "dortania/build-repo/releases";
    let url = format!("https://github.com/{own}/download/{tag}/Lilu-1.1.zip");
    let answer = release("Lilu-1.1.zip", &tag, &file, Some(sha(&file)));
    world.net.files.insert(format!("https://api.github.com/repos/{own}/tags/{tag}"), answer);
    world.net.files.insert(url.clone(), file);
    let lilu = &mut world.sources["downloads"][1];
    lilu["from"] = json!({ "kind": "dortania", "product": "Lilu", "commit": COMMIT, "asset": "Lilu-1.1.zip" });
    assert!(world.error().contains("say in the notes"));
    world.sources["downloads"][1]["notes"] = json!(["Made up."]);
    let made = world.make(None, "2026-12-22T10:00:00Z").unwrap();
    let item = &made.catalogue.components[1];
    assert_eq!(item.origin, Origin::DortaniaBuild { product: "Lilu".into(), commit: COMMIT.into() });
    assert_eq!((item.urls[0].as_str(), made.measured[1].digest), (url.as_str(), Digest::Same));
    world.sources["downloads"][1]["from"]["commit"] = json!(COMMIT[..7]);
    assert!(world.error().contains("a whole commit is needed"));
}

#[test]
fn what_people_may_not_write_into_the_sources() {
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut world = World::good();
        change(&mut world.sources["downloads"]);
        let error = world.error();
        assert_eq!(*world.net.asked.lock().unwrap(), [""; 0], "{error}");
    };
    refused(&|all| all[1]["from"]["tag"] = json!("latest"));
    for tag in ["Releases/latest", "Releases/", "../1.0"] {
        refused(&|all| all[1]["from"]["tag"] = json!(tag));
    }
    refused(&|all| all[2]["from"]["commit"] = json!("main"));
    refused(&|all| all[1]["sha256"] = json!(sha(b"x")));
    refused(&|all| all[1]["from"]["repo"] = json!("example/../x"));
    refused(&|all| all[1]["id"] = json!("opencore"));
}
