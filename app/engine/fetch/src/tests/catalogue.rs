use std::sync::Mutex;

use serde_json::{json, Value};

use crate::testing::*;
use crate::*;

fn parse(json: &Value) -> Result<Catalogue, CatalogueProblem> {
    Catalogue::parse(json.to_string().as_bytes())
}

fn full() -> Value {
    let mut patches = single_file("patches", &data(300));
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let path = "a/patches.plist";
    patches["origin"] = json!({ "kind": "pinnedCommit", "repo": "example/p", "commit": commit, "path": path });
    patches["urls"] = json!([
        format!("https://raw.githubusercontent.com/example/p/{commit}/a/patches.plist"),
        format!("https://github.com/example/p/raw/{commit}/a/patches.plist"),
    ]);
    patches["payload"] = json!({ "kind": "patchPlist", "output": "patches.plist" });
    let mut kext = zip_file("kext", &data(400), json!([
        { "source": "Kexts/K.kext", "output": "K.kext", "isDir": true, "treeSha256": sha(b"tree") },
        { "nestedZip": "in.zip", "source": "x.efi", "output": "x.efi", "isDir": false, "treeSha256": sha(b"x") },
    ]));
    kext["origin"] = json!({ "kind": "dortaniaBuild", "product": "K", "commit": commit });
    kext["urls"] = json!(["https://github.com/dortania/build-repo/releases/download/K-0123456/K-9.zip"]);
    kext["notes"] = json!(["Made-up reason"]);
    kext["payload"]["kexts"] = json!([{ "path": "K.kext/Contents/PlugIns/P.kext", "identifier": "org.example.p",
        "bundleVersion": "1.0", "executable": "Contents/MacOS/P", "libraries": { "org.example.lib": "1.2" } }]);
    let mut all = catalogue_json(7, &[single_file("a", &data(1000)), patches, kext]);
    all["recovery"] = recovery_rows();
    all
}

#[test]
fn a_full_catalogue_survives_a_round_trip() {
    let catalogue = parse(&full()).unwrap();
    assert_eq!(catalogue.components.len(), 3);
    let again = Catalogue::parse(&serde_json::to_vec(&*catalogue).unwrap()).unwrap();
    assert_eq!(again, catalogue);
    let recovery: Vec<_> = catalogue.recovery.iter().map(|row| row.macos).collect();
    assert_eq!(recovery, hackbook_types::MacRelease::ALL);
}

#[test]
fn the_built_in_catalogue_is_a_template_and_gives_nothing() {
    let catalogue = Catalogue::built_in().unwrap();
    assert_eq!((catalogue.status, catalogue.components.len()), (CatalogueStatus::Template, 0));
    let folder = TempDir::new();
    let cache = Cache::open(folder.path()).unwrap();
    let (http, clock) = (Internet::off(), TestClock::default());
    let fetcher = Fetcher { catalogue: &catalogue, cache: &cache, http: &http, clock: &clock, space: &UnknownSpace };
    let failure = fetcher.fetch(&ids(&["a"]), &NoProgress, &Cancel::new()).unwrap_err();
    assert_eq!(failure.error, FetchError::Catalogue(CatalogueProblem::Template));
}

/// Sets the value at a JSON pointer. `null` removes it.
fn change(at: &str, value: Value) -> Value {
    let mut all = full();
    let (parent, name) = at.rsplit_once('/').unwrap();
    let parent = all.pointer_mut(parent).unwrap_or_else(|| panic!("{at}"));
    match (parent, value) {
        (Value::Object(map), Value::Null) => drop(map.remove(name)),
        (Value::Object(map), value) => drop(map.insert(name.into(), value)),
        (Value::Array(list), value) => list[name.parse::<usize>().unwrap()] = value,
        _ => panic!("{at}"),
    }
    all
}

#[test]
fn everything_that_must_not_be_in_a_catalogue() {
    let url = |url: &str| change("/components/0/urls/0", json!(url));
    let cases = [
        // No hash, no component.
        change("/components/0/sha256", Value::Null),
        change("/components/0/sha256", json!("")),
        change("/components/0/sha256", json!("00".repeat(32))),
        change("/components/0/sha256", json!(sha(b""))),
        change("/components/0/size", json!(0)),
        change("/components/0/size", json!(MAX_COMPONENT_BYTES + 1)),
        change("/components/2/payload/extract/0/treeSha256", Value::Null),
        change("/components/2/payload/extract/0/treeSha256", json!("00".repeat(32))),
        // Addresses.
        change("/components/0/urls", json!([])),
        url("http://github.com/example/a/releases/download/1.0/a.efi"),
        url("https://127.0.0.1/example/a/releases/download/1.0/a.efi"),
        url("https://localhost/example/a/releases/download/1.0/a.efi"),
        url("https://example.org/example/a/releases/download/1.0/a.efi"),
        url("https://api.github.com/example/a/releases/download/1.0/a.efi"),
        url("https://github.com/other/a/releases/download/1.0/a.efi"),
        url("https://github.com/example/a/releases/download/2.0/a.efi"),
        url("https://github.com/example/a/releases/latest/download/a.efi"),
        url("https://github.com/example/a/archive/master.zip"),
        url("https://github.com/example/a/releases/download/1.0/nightly.efi"),
        change("/components/1/urls/0", json!("https://raw.githubusercontent.com/example/p/master/a/patches.plist")),
        change("/components/1/origin/commit", json!("master")),
        change("/components/2/notes", json!([])),
        // Doubles and names.
        change("/components/1/id", json!("A")),
        change("/components/1/id", json!("nul")),
        change("/components/1/id", json!("..")),
        change("/components/2/payload/extract/1/output", json!("k.KEXT/x.efi")),
        change("/components/2/payload/extract/1/output", json!("../x.efi")),
        change("/components/2/payload/extract/0/source", json!("/etc")),
        change("/components/2/payload/extract", json!([])),
        change("/components/2/payload/kexts/0/path", json!("Other.kext")),
        // Versions, revoked files, licence, and fields that nobody knows.
        change("/components/0/id", json!("opencore")),
        change("/revokedSha256", json!([sha(&data(1000))])),
        change("/components/0/licence/mayMirror", json!(true)),
        change("/surprise", json!(1)),
        change("/components/0/surprise", json!(1)),
        change("/components/0/payload/surprise", json!(1)),
        change("/components/0/payload/kind", json!("script")),
        change("/status", json!("template")),
        change("/sequence", json!(0)),
        change("/components", json!([])),
        change("/publishedUtc", json!("yesterday")),
        // A board, and a serial part that could belong to a real Mac.
        change("/recovery/0/boardId", json!("Mac-7ba5b2d9e42ddd94")),
        change("/recovery/0/mlb", json!("C0212345678J80300")),
        change("/recovery/0/macos", json!("mojave")),
        change("/recovery/0/macos", json!("macOS99")),
        // Nobody has asked Apple, or the answer makes no sense.
        change("/recovery/0/seen", json!(null)),
        change("/recovery/0/seen/size", json!(0)),
        change("/recovery/0/seen/size", json!(1u64 << 32)),
        change("/recovery/0/seen/product", json!("")),
        change("/recovery/0/seen/chunklistSha256", json!("0".repeat(64))),
    ];
    for (number, case) in cases.iter().enumerate() {
        let refused = matches!(parse(case), Err(CatalogueProblem::Unreadable(_) | CatalogueProblem::Rule { .. }));
        assert!(refused, "case {number}");
    }
    assert_eq!(parse(&change("/format", json!(2))), Err(CatalogueProblem::NeedsNewerApp));
    assert!(Catalogue::parse(b"").is_err() && Catalogue::parse(&vec![b' '; MAX_CATALOGUE_BYTES + 1]).is_err());
}

#[test]
fn old_catalogues() {
    let catalogue = catalogue(&[single_file("a", b"x")]);
    let day = 24 * 60 * 60;
    let made = catalogue.published_utc.unix_seconds();
    assert!(!catalogue.is_old(0) && !catalogue.is_old(made + 90 * day) && catalogue.is_old(made + 91 * day));
}

// --- signatures ----------------------------------------------------------------

/// Stands in for Ed25519: the signature is the hash of the text and a made-up word.
struct TestKey;

fn sign(json: &[u8]) -> Vec<u8> {
    sha(&[json, b"test key"].concat()).0.to_vec()
}

impl SignatureCheck for TestKey {
    fn is_valid(&self, message: &[u8], signature: &[u8]) -> bool {
        sign(message) == signature
    }
}

struct Setup {
    cache: Cache,
    support: AppSupport,
    built_in: Vec<u8>,
    signature: Vec<u8>,
    _folder: TempDir,
}

impl Setup {
    fn new(sequence: u64) -> Self {
        let folder = TempDir::new();
        let built_in = text(sequence);
        Setup {
            cache: Cache::open(folder.path()).unwrap(),
            support: AppSupport { version: "0.1.0".parse().unwrap(), config_schemas: vec!["test".into()] },
            signature: sign(&built_in),
            built_in,
            _folder: folder,
        }
    }

    fn open(&self) -> CatalogueStore {
        let built_in = Signed { json: &self.built_in, signature: &self.signature };
        CatalogueStore::open(&self.cache, built_in, &TestKey, &self.support).unwrap()
    }

    fn refresh(&self, store: &mut CatalogueStore, http: &Internet) -> Refresh {
        let source = RefreshSource {
            catalogue: "https://example.org/catalogue.json".parse().unwrap(),
            signature: "https://example.org/catalogue.sig".parse().unwrap(),
        };
        store.refresh(&self.cache, http, &TestClock::default(), &source, &TestKey, &self.support)
    }
}

fn text(sequence: u64) -> Vec<u8> {
    catalogue_json(sequence, &[single_file("a", b"x")]).to_string().into_bytes()
}

/// Publishes a catalogue with a signature that may belong to another text.
fn publish(json: Vec<u8>, signature: Vec<u8>) -> Internet {
    Internet::new(move |_, seen| match seen.header("if-none-match") {
        Some("\"v\"") => Answer::new(304, b""),
        _ if seen.url.ends_with(".sig") => Answer::new(200, &signature),
        _ => Answer::new(200, &json).with("ETag", "\"v\""),
    })
}

// Test 10.
#[test]
fn an_older_catalogue_is_refused() {
    let setup = Setup::new(1);
    let mut store = setup.open();
    assert_eq!(setup.refresh(&mut store, &publish(text(42), sign(&text(42)))), Refresh::Updated);
    assert_eq!(store.current().sequence, 42);
    // Another server, so that the ETag of the first one means nothing.
    let old = |seen: &Seen| if seen.url.ends_with(".sig") { sign(&text(41)) } else { text(41) };
    let old = Internet::new(move |_, seen| Answer::new(200, &old(seen)));
    assert_eq!(setup.refresh(&mut store, &old), Refresh::Refused(CatalogueProblem::NotNewer));
    assert_eq!(store.current().sequence, 42);
    // It is still there after a restart, and an app that ships a newer one uses that.
    let store = setup.open();
    assert_eq!((store.current().sequence, &store.saved_problem), (42, &None));
    let newer = Setup { built_in: text(50), signature: sign(&text(50)), ..setup };
    assert_eq!(newer.open().current().sequence, 50);
}

// Test 11.
#[test]
fn a_changed_catalogue_is_refused() {
    let setup = Setup::new(1);
    let mut store = setup.open();
    let mut changed = text(42);
    let at = changed.iter().position(|b| *b == b'9').unwrap();
    changed[at] = b'8';
    let answer = setup.refresh(&mut store, &publish(changed, sign(&text(42))));
    assert_eq!(answer, Refresh::Refused(CatalogueProblem::Signature));
    assert_eq!(store.current().sequence, 1);

    // The same with the saved copy.
    assert_eq!(setup.refresh(&mut store, &publish(text(42), sign(&text(42)))), Refresh::Updated);
    let path = setup.cache.catalogue_file();
    let saved = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, saved.replacen("9.9.9", "9.9.8", 1)).unwrap();
    let store = setup.open();
    assert_eq!((store.current().sequence, store.saved_problem), (1, Some(CatalogueProblem::Signature)));
    std::fs::write(&path, "{").unwrap();
    assert!(matches!(setup.open().saved_problem, Some(CatalogueProblem::Unreadable(_))));
}

#[test]
fn refreshing_is_never_in_the_way() {
    let setup = Setup::new(1);
    let mut store = setup.open();
    assert_eq!(setup.refresh(&mut store, &Internet::off()), Refresh::NotReached);
    assert_eq!(setup.refresh(&mut store, &Internet::new(|_, _| Answer::new(500, b""))), Refresh::NotReached);
    let huge = Internet::new(|_, _| Answer::new(200, &vec![b' '; MAX_CATALOGUE_BYTES + 1]));
    assert_eq!(setup.refresh(&mut store, &huge), Refresh::NotReached);
    let http = publish(text(2), sign(&text(2)));
    assert_eq!(setup.refresh(&mut store, &http), Refresh::Updated);
    assert_eq!(setup.refresh(&mut store, &http), Refresh::AlreadyNewest);
    assert_eq!(http.request(2).header("if-none-match"), Some("\"v\""));
    assert_eq!(http.count(), 3);
}

#[test]
fn a_catalogue_for_a_newer_app_is_not_used() {
    let setup = Setup::new(1);
    for (field, value) in [("minAppVersion", "0.2.0"), ("configSchema", "other")] {
        let mut json = catalogue_json(42, &[single_file("a", b"x")]);
        json[field] = json!(value);
        let json = json.to_string().into_bytes();
        let mut store = setup.open();
        let http = publish(json.clone(), sign(&json));
        assert_eq!(setup.refresh(&mut store, &http), Refresh::Refused(CatalogueProblem::NeedsNewerApp));
    }
}

#[test]
fn revoked_files_are_remembered() {
    let with = |sequence: u64, revoked: &[&[u8]]| {
        let mut json = catalogue_json(sequence, &[single_file("a", b"x")]);
        json["revokedSha256"] = json!(revoked.iter().map(|bytes| sha(bytes)).collect::<Vec<_>>());
        json.to_string().into_bytes()
    };
    let built_in = with(1, &[b"oldest"]);
    let setup = Setup { signature: sign(&built_in), built_in, ..Setup::new(1) };
    let mut store = setup.open();
    // Version 2 withdraws a file, and version 3 does not repeat it.
    for json in [with(2, &[b"bad"]), with(3, &[])] {
        let answer = move |seen: &Seen| if seen.url.ends_with(".sig") { sign(&json) } else { json.clone() };
        let http = Internet::new(move |_, seen| Answer::new(200, &answer(seen)));
        assert_eq!(setup.refresh(&mut store, &http), Refresh::Updated);
        assert!(store.revoked().contains(&sha(b"bad")));
    }
    // Also after a restart, with a new version of the app, and without the saved catalogue.
    let all = [sha(b"oldest"), sha(b"bad")].into();
    assert_eq!((setup.open().current().sequence, setup.open().revoked()), (3, &all));
    let newer = Setup { built_in: text(50), signature: sign(&text(50)), ..setup };
    assert_eq!((newer.open().current().sequence, newer.open().revoked()), (50, &all));
    std::fs::remove_file(newer.cache.catalogue_file()).unwrap();
    assert_eq!(newer.open().revoked(), &all);

    // The list of the first version counts too, if there never was a newer catalogue.
    let built_in = with(1, &[b"first"]);
    let first = Setup { signature: sign(&built_in), built_in, ..Setup::new(1) };
    first.open();
    let second = Setup { built_in: text(2), signature: sign(&text(2)), ..first };
    assert_eq!(second.open().revoked(), &[sha(b"first")].into());

    let list = [sha(b"bad")].into();
    std::fs::write(newer.cache.revoked_file(), json!([sha(b"bad")]).to_string()).unwrap();
    assert_eq!((newer.open().revoked(), newer.open().revoked_incomplete), (&list, false));
}

#[test]
fn a_damaged_list_of_withdrawn_files_is_never_forgotten() {
    let withdraws = |sequence, name: &[u8]| {
        let mut json = catalogue_json(sequence, &[single_file("a", b"x")]);
        json["revokedSha256"] = json!([sha(name)]);
        json.to_string().into_bytes()
    };
    let start = |setup: Setup, sequence, name: &[u8]| {
        let built_in = withdraws(sequence, name);
        let setup = Setup { signature: sign(&built_in), built_in, ..setup };
        let store = setup.open();
        (setup, store)
    };
    let (setup, _) = start(Setup::new(1), 1, b"first");
    let (setup, store) = start(setup, 2, b"second");
    let both = [sha(b"first"), sha(b"second")].into();
    assert_eq!((store.revoked(), store.revoked_incomplete), (&both, false));

    // The end is cut off, in the middle of one of the two.
    let file = setup.cache.revoked_file();
    let text = std::fs::read(&file).unwrap();
    std::fs::write(&file, &text[..text.len() - 3]).unwrap();
    let kept = *both.iter().next().unwrap();
    let (mut setup, store) = start(setup, 3, b"third");
    assert_eq!((store.revoked(), store.revoked_incomplete), (&[kept, sha(b"third")].into(), true));
    // Every later start says it, and the old file is still there for somebody who can repair it.
    for _ in 0..2 {
        let (same, store) = start(setup, 4, b"fourth");
        assert_eq!(store.revoked(), &[kept, sha(b"third"), sha(b"fourth")].into());
        assert!(store.revoked_incomplete && store.saved_problem.is_none());
        setup = same;
    }
    let aside: Vec<_> = setup.cache.damaged_revoked_files().filter(|path| path.exists()).collect();
    assert_eq!(aside.len(), 1);
    assert_eq!(std::fs::read(&aside[0]).unwrap(), &text[..text.len() - 3]);

    // If there is no place for one more, the damaged list stays where it is.
    for path in setup.cache.damaged_revoked_files().skip(1) {
        std::fs::write(path, "[").unwrap();
    }
    std::fs::write(&file, "broken").unwrap();
    let (_setup, store) = start(setup, 5, b"fifth");
    assert!(store.revoked_incomplete && store.revoked().contains(&kept));
    assert_eq!(std::fs::read(&file).unwrap(), b"broken");
}

#[test]
fn without_keys_only_the_template_opens() {
    let setup = Setup::new(1);
    let built_in = Signed { json: &setup.built_in, signature: &setup.signature };
    let refused = CatalogueStore::open(&setup.cache, built_in, &NoKeys, &setup.support).unwrap_err();
    assert_eq!(refused, CatalogueProblem::Signature);
    let store = CatalogueStore::open(&setup.cache, Signed::TEMPLATE, &NoKeys, &setup.support).unwrap();
    assert_eq!(store.current().status, CatalogueStatus::Template);
}

// The text is not read before its signature is right.
#[test]
fn the_signature_comes_first() {
    struct Spy(Mutex<Vec<Vec<u8>>>);
    impl SignatureCheck for Spy {
        fn is_valid(&self, message: &[u8], _: &[u8]) -> bool {
            self.0.lock().unwrap().push(message.to_vec());
            false
        }
    }
    let setup = Setup::new(1);
    let spy = Spy(Mutex::default());
    let broken = Signed { json: b"not json", signature: &[] };
    let refused = CatalogueStore::open(&setup.cache, broken, &spy, &setup.support).unwrap_err();
    assert_eq!(refused, CatalogueProblem::Signature);
    assert_eq!(*spy.0.lock().unwrap(), [b"not json"]);
}
