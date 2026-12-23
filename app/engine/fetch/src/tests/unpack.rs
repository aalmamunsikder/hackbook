use std::fs;
use std::io::{Cursor, Write};

use serde_json::json;

use crate::maintainer::{measure_file, measure_zip, Wanted};
use crate::testing::*;
use crate::unpack::unpack;
use crate::*;

fn wanted(source: &str, output: &str, is_dir: bool) -> Wanted {
    Wanted { nested_zip: None, source: source.parse().unwrap(), output: output.parse().unwrap(), is_dir }
}

/// Unpacks `K.kext` with the limits. The tree hash is not known, so a clean archive
/// ends in [`UnpackProblem::WrongTree`]. Nothing may be written outside `out`.
fn problem(archive: &[u8], limits: UnpackLimits) -> UnpackProblem {
    let folder = TempDir::new();
    let out = folder.path().join("a/b/out");
    fs::create_dir_all(&out).unwrap();
    let rule = ExtractRule {
        nested_zip: None,
        source: "K.kext".parse().unwrap(),
        output: "K.kext".parse().unwrap(),
        is_dir: true,
        tree_sha256: sha(b"another tree"),
    };
    let result = unpack(&mut Cursor::new(archive), &[rule], &out, limits, &Cancel::new(), &mut |_| {});
    assert!(files_in(folder.path()).iter().all(|name| name.starts_with("a/b/out/K.kext/")));
    match result {
        Err(FetchError::Unpack(problem)) => problem,
        other => panic!("{other:?}"),
    }
}

fn hostile(entries: &[ZipEntry<'_>]) -> UnpackProblem {
    problem(&zip(entries), UnpackLimits::default())
}

const GOOD: ZipEntry<'static> =
    ZipEntry { name: b"K.kext/Contents/Info.plist", bytes: b"plist", mode: 0o100644, flags: 0, extra: &[] };

// Test 12, and the other names of rule X2.
#[test]
fn unsafe_names() {
    for name in [
        "../../evil.kext/x",
        "K.kext/../../x",
        "K.kext/./x",
        "/etc/x",
        "//server/x",
        "C:/x",
        "C:x",
        "K.kext/a:b",
        "K.kext\\x",
        "..\\x",
        "K.kext//x",
        "K.kext/x.",
        "K.kext/x ",
        "K.kext/ ../x",
        "K.kext/CON",
        "K.kext/nul.txt",
        "K.kext/com1/x",
        "K.kext/LPT\u{b9}.txt",
        "K.kext/a\nb",
        "K.kext/\u{85}",
        "__MACOSX/../../x",
        "",
        "/",
    ] {
        assert_eq!(hostile(&[GOOD, entry(name, b"x")]), UnpackProblem::UnsafeName, "{name:?}");
    }
    let raw = ZipEntry { name: b"K.kext/\xff", bytes: b"", mode: 0, flags: 0, extra: &[] };
    assert_eq!(hostile(&[GOOD, raw]), UnpackProblem::UnsafeName);
    // Fine in an archive, but not on a stick.
    assert_eq!(hostile(&[GOOD, entry("K.kext/\u{e9}", b"")]), UnpackProblem::UnsafeName);
    assert_eq!(hostile(&[GOOD, entry("K.kext/a?", b"")]), UnpackProblem::UnsafeName);
    assert_eq!(hostile(&[GOOD, entry("L\u{e9}gal/\u{e9}.txt", b"")]), UnpackProblem::WrongTree);
}

// Memory and time must not grow faster than the archive. One name with 32,700 folders
// once took a gigabyte.
#[test]
fn very_long_and_very_deep_names() {
    let deep = |parts: usize| "K.kext/".to_owned() + &"a/".repeat(parts - 2) + "x";
    assert_eq!(hostile(&[GOOD, entry(&"a/".repeat(32_000), b"")]), UnpackProblem::UnsafeName);
    assert_eq!(hostile(&[GOOD, entry(&"a".repeat(65_000), b"")]), UnpackProblem::UnsafeName);
    let inner = zip(&[GOOD, entry(&"a/".repeat(32_000), b"")]);
    let rule = ExtractRule {
        nested_zip: Some("inner.zip".parse().unwrap()),
        source: "K.kext".parse().unwrap(),
        output: "K.kext".parse().unwrap(),
        is_dir: true,
        tree_sha256: sha(b"another tree"),
    };
    let folder = TempDir::new();
    let archive = zip(&[entry("inner.zip", &inner)]);
    let result = unpack(
        &mut Cursor::new(archive),
        &[rule],
        folder.path(),
        UnpackLimits::default(),
        &Cancel::new(),
        &mut |_| {},
    );
    assert_eq!(result, Err(UnpackProblem::UnsafeName.into()));

    // The longest names that are fine in an archive.
    let outside = |name: String| "L/".to_owned() + &name;
    assert_eq!(hostile(&[GOOD, entry(&outside("a".repeat(998)), b"")]), UnpackProblem::WrongTree);
    assert_eq!(hostile(&[GOOD, entry(&outside("a".repeat(999)), b"")]), UnpackProblem::UnsafeName);
    assert_eq!(hostile(&[GOOD, entry(&deep(64), b"")]), UnpackProblem::WrongTree);
    assert_eq!(hostile(&[GOOD, entry(&(deep(64) + "/"), b"")]), UnpackProblem::WrongTree);
    assert_eq!(hostile(&[GOOD, entry(&deep(65), b"")]), UnpackProblem::UnsafeName);

    // Many names that are fine each, but have a million folders together.
    let names: Vec<_> = (0..16_000).map(|n| format!("{n}/{}", "a/".repeat(62))).collect();
    let entries: Vec<_> = names.iter().map(|name| entry(name, b"")).collect();
    assert_eq!(hostile(&entries), UnpackProblem::TooManyFiles);
}

/// An extra field that gives an entry another name, which only the `zip` package reads.
fn second_name(name: &str, other: &str) -> Vec<u8> {
    let mut field = vec![1];
    field.extend(crc(name.as_bytes()).to_le_bytes());
    field.extend(other.as_bytes());
    [&0x7075u16.to_le_bytes()[..], &(field.len() as u16).to_le_bytes(), &field].concat()
}

#[test]
fn both_readers_must_see_the_same_list() {
    let hidden = |other: &str| {
        let extra = second_name("K.kext/x", other);
        hostile(&[GOOD, ZipEntry { extra: &extra, ..entry("K.kext/x", b"x") }])
    };
    assert_eq!(hidden("K.kext/x"), UnpackProblem::WrongTree);
    // Another name, and a name that is there already, so that the package has one less.
    assert_eq!(hidden("../evil"), UnpackProblem::Unreadable);
    assert_eq!(hidden("K.kext/Contents/Info.plist"), UnpackProblem::Unreadable);

    // A second list in the comment, which starts in the same way and has one file more.
    // One byte follows its end record. The package does not mind that, and we do.
    let whole = zip(&[GOOD, entry("K.kext/x", b"x")]);
    let end = whole.len() - 22;
    let list = u32::from_le_bytes(whole[end + 16..end + 20].try_into().unwrap()) as usize;
    let second = whole[list + 1..].windows(4).position(|four| four == b"PK\x01\x02").unwrap() + list + 1;
    let mut archive = whole[..second].to_vec();
    archive.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    archive.extend(((second - list) as u32).to_le_bytes());
    archive.extend((list as u32).to_le_bytes());
    archive.extend(((whole.len() - list + 1) as u16).to_le_bytes());
    let again = archive.len() as u32;
    archive.extend(&whole[list..]);
    let end = archive.len() - 22;
    archive[end + 16..end + 20].copy_from_slice(&again.to_le_bytes());
    archive.push(b'x');
    assert_eq!(problem(&archive, UnpackLimits::default()), UnpackProblem::Unreadable);
}

#[test]
fn unpacking_can_be_cancelled_in_the_middle_of_a_file() {
    /// Every look at it is a second later, so that every step is reported.
    struct Ticking(std::sync::atomic::AtomicU64);
    impl Clock for Ticking {
        fn now(&self) -> std::time::Duration {
            std::time::Duration::from_secs(self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
        }
        fn wait(&self, _: std::time::Duration, _: &Cancel) {}
        fn jitter(&self) -> std::time::Duration {
            std::time::Duration::ZERO
        }
    }
    /// Presses "Cancel" at the first step, and remembers the last one.
    struct Impatient(Cancel, std::sync::Mutex<Vec<FetchEvent>>);
    impl Progress for Impatient {
        fn event(&self, event: FetchEvent) {
            if event.done > 0 {
                self.0.cancel();
            }
            self.1.lock().unwrap().push(event);
        }
    }
    let big = data(1_000_000);
    let archive = zip(&[entry("K.kext/big", &big)]);
    let rule = json!([{ "source": "K.kext", "output": "K.kext", "isDir": true, "treeSha256": sha(b"any") }]);
    let folder = TempDir::new();
    let catalogue = catalogue(&[zip_file("k", &archive, rule), single_file("s", &big)]);
    let cache = Cache::open(folder.path()).unwrap();
    let served = move |seen: &Seen| if seen.url.ends_with("k.efi") { archive.clone() } else { big.clone() };
    let http = Internet::new(move |_, seen| Answer::new(200, &served(seen)));
    let clock = Ticking(Default::default());
    let fetcher = Fetcher { catalogue: &catalogue, cache: &cache, http: &http, clock: &clock, space: &UnknownSpace };
    fetcher.fetch(&ids(&["k", "s"]), &NoProgress, &Cancel::new()).unwrap();
    let out = TempDir::new();
    for id in ["k", "s"] {
        let progress = Impatient(Cancel::new(), Default::default());
        let failure = fetcher.unpack(&id.parse().unwrap(), out.path(), &progress, &progress.0).unwrap_err();
        assert_eq!(failure.error, FetchError::Cancelled);
        let events = progress.1.lock().unwrap();
        let last = events.last().unwrap();
        assert_eq!(last.state, StageState::Cancelled);
        assert!((1..200_000).contains(&last.done), "{id}: {}", last.done);
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
    }
}

// Test 13, and every other way to have two things in one place.
#[test]
fn colliding_names() {
    for names in [
        ["A.txt", "a.txt"],
        ["K.kext/x", "K.kext/x"],
        ["K.kext/x", "k.kext/y"],
        ["K.kext/x", "K.kext/x/y"],
        ["K.kext/x/y", "K.kext/x"],
        ["K.kext/x/", "K.kext/X"],
        ["K.kext/\u{c9}", "K.kext/\u{e9}"],
    ] {
        assert_eq!(hostile(&[entry(names[0], b"1"), entry(names[1], b"2")]), UnpackProblem::SameName, "{names:?}");
    }
    // A folder may have its own entry, before or after its files.
    for names in [["K.kext/x/", "K.kext/x/y"], ["K.kext/x/y", "K.kext/x/"]] {
        assert_eq!(hostile(&[entry(names[0], b""), entry(names[1], b"")]), UnpackProblem::WrongTree, "{names:?}");
    }
}

#[test]
fn links_special_files_and_encryption() {
    let with = |mode, flags| hostile(&[GOOD, ZipEntry { mode, flags, ..entry("K.kext/x", b"/etc/passwd") }]);
    assert_eq!(with(0o120777, 0), UnpackProblem::Link);
    assert_eq!(with(0o020666, 0), UnpackProblem::Link);
    assert_eq!(with(0o010666, 0), UnpackProblem::Link);
    assert_eq!(with(0o040755, 0), UnpackProblem::Link);
    assert_eq!(with(0, 1), UnpackProblem::Encrypted);
}

#[test]
fn limits() {
    let big = vec![0u8; 3_000_000];
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for name in ["K.kext/a", "K.kext/b"] {
        zip.start_file(name, options).unwrap();
        zip.write_all(&big).unwrap();
    }
    let mut bomb = zip.finish().unwrap().into_inner();
    assert!(bomb.len() < 100_000);
    let limits = UnpackLimits::default();
    assert_eq!(problem(&bomb, limits), UnpackProblem::WrongTree);
    assert_eq!(problem(&bomb, UnpackLimits { file_bytes: 2_999_999, ..limits }), UnpackProblem::TooBig);
    assert_eq!(problem(&bomb, UnpackLimits { total_bytes: 5_999_999, ..limits }), UnpackProblem::TooBig);
    assert_eq!(problem(&bomb, UnpackLimits { entries: 1, ..limits }), UnpackProblem::TooManyFiles);
    // The archive lies about the size of its files: the real bytes count.
    for at in 0..bomb.len() - 30 {
        for (start, size) in [(&b"PK\x03\x04"[..], 22), (b"PK\x01\x02", 24)] {
            if bomb[at..].starts_with(start) {
                bomb[at + size..at + size + 4].copy_from_slice(&10u32.to_le_bytes());
            }
        }
    }
    assert_eq!(problem(&bomb, UnpackLimits { total_bytes: 1_000_000, ..limits }), UnpackProblem::TooBig);
}

#[test]
fn damaged_archives_never_panic() {
    let good = zip(&[GOOD, entry("K.kext/x", b"12345")]);
    let limits = UnpackLimits::default();
    assert_eq!(problem(&good, limits), UnpackProblem::WrongTree);
    for length in 0..good.len() {
        problem(&good[..length], limits);
    }
    for at in 0..good.len() {
        for bit in [1, 0x80] {
            let mut bad = good.clone();
            bad[at] ^= bit;
            problem(&bad, limits);
        }
    }
    // Something in front, and a second end record in the comment.
    assert_eq!(problem(&[b"xx", good.as_slice()].concat(), limits), UnpackProblem::Unreadable);
    assert_eq!(problem(&[good.as_slice(), &good].concat(), limits), UnpackProblem::Unreadable);
    assert_eq!(problem(b"", limits), UnpackProblem::Unreadable);
    // The checksum of the second file.
    let mut bad = good.clone();
    let at = bad.windows(5).position(|part| part == b"12345").unwrap();
    bad[at] ^= 1;
    assert_eq!(problem(&bad, limits), UnpackProblem::Unreadable);
}

/// A kext, a program in an inner zip, junk, and things that nobody asked for.
fn release() -> Vec<u8> {
    let inner = zip(&[entry("tools/t.efi", b"tool"), entry("readme", b"no")]);
    zip(&[
        entry("Release/", b""),
        entry("Release/K.kext/Contents/Info.plist", b"plist"),
        entry("Release/K.kext/Contents/MacOS/K", b"code"),
        entry("Release/K.kext/._x", b"junk"),
        entry("Release/K.kext/.DS_Store", b"junk"),
        entry("Release/K.kext.dSYM/x", b"no"),
        entry("__MACOSX/Release/x", b"junk"),
        entry("inner.zip", &inner),
    ])
}

fn wanted_from_release() -> Vec<Wanted> {
    let tool = Wanted { nested_zip: Some("inner.zip".parse().unwrap()), ..wanted("tools/t.efi", "Tools/t.efi", false) };
    vec![wanted("Release/K.kext", "K.kext", true), tool]
}

#[test]
fn only_what_the_catalogue_names_is_unpacked() {
    let folder = TempDir::new();
    let archive = release();
    fs::write(folder.path().join("r.zip"), &archive).unwrap();
    // The maintainers' tool finds the tree hashes with the same code.
    assert_eq!(measure_file(&folder.path().join("r.zip")).unwrap(), (archive.len() as u64, sha(&archive)));
    let rules = measure_zip(&folder.path().join("r.zip"), &wanted_from_release(), &folder.path().join("m")).unwrap();
    // Rule C6 by hand.
    let line = |path: &str, bytes: &[u8]| format!("{path}\0{}\0{}\n", bytes.len(), sha(bytes));
    let tree = line("Contents/Info.plist", b"plist") + &line("Contents/MacOS/K", b"code");
    assert_eq!(rules[0].tree_sha256, sha(tree.as_bytes()));
    assert_eq!(rules[1].tree_sha256, sha(line("t.efi", b"tool").as_bytes()));

    let catalogue = catalogue(&[zip_file("k", &archive, json!(rules))]);
    let cache = Cache::open(&folder.path().join("data")).unwrap();
    let (http, clock) = (Internet::new(move |_, _| Answer::new(200, &archive)), TestClock::default());
    let fetcher = Fetcher { catalogue: &catalogue, cache: &cache, http: &http, clock: &clock, space: &UnknownSpace };
    fetcher.fetch(&ids(&["k"]), &NoProgress, &Cancel::new()).unwrap();
    let out = folder.path().join("out");
    fs::create_dir(&out).unwrap();
    let id = "k".parse().unwrap();
    let unpacked = fetcher.unpack(&id, &out, &NoProgress, &Cancel::new()).unwrap();
    assert_eq!(files_in(&out), ["k/K.kext/Contents/Info.plist", "k/K.kext/Contents/MacOS/K", "k/Tools/t.efi"]);
    assert_eq!(unpacked.outputs[&"K.kext".parse().unwrap()], out.join("k/K.kext"));
    // The checked list, in the form that a build needs.
    let listed: Vec<_> = unpacked.files.entries().iter().map(|e| (e.path.as_str(), e.size, e.sha256)).collect();
    let expected =
        [("K.kext/Contents/Info.plist", "plist"), ("K.kext/Contents/MacOS/K", "code"), ("Tools/t.efi", "tool")];
    assert_eq!(listed, expected.map(|(path, text)| (path, text.len() as u64, sha(text.as_bytes()))));
    assert_eq!(unpacked.files, hash_folder(&unpacked.folder, &Cancel::new()).unwrap());

    // A second time into the same place is refused, and the first copy stays.
    let again = fetcher.unpack(&id, &out, &NoProgress, &Cancel::new()).unwrap_err();
    assert_eq!(again.error, FetchError::Storage(std::io::ErrorKind::AlreadyExists));
    assert_eq!(files_in(&out).len(), 3);
    assert_eq!(fetcher.read(&id, &Cancel::new()).unwrap_err().error, FetchError::WrongKind(id));
}

#[test]
fn a_wrong_tree_leaves_nothing_behind() {
    let folder = TempDir::new();
    let archive = release();
    let rule = json!([{ "source": "Release/K.kext", "output": "K.kext", "isDir": true, "treeSha256": sha(b"other") }]);
    let missing = json!([{ "source": "Debug/K.kext", "output": "K.kext", "isDir": true, "treeSha256": sha(b"other") }]);
    let catalogue = catalogue(&[zip_file("k", &archive, rule), {
        let mut second = zip_file("m", &archive, missing);
        second["displayName"] = json!("M");
        second
    }]);
    let cache = Cache::open(&folder.path().join("data")).unwrap();
    let (http, clock) = (Internet::new(move |_, _| Answer::new(200, &archive)), TestClock::default());
    let fetcher = Fetcher { catalogue: &catalogue, cache: &cache, http: &http, clock: &clock, space: &UnknownSpace };
    // Both have the same file, so it comes only once.
    fetcher.fetch(&ids(&["k", "m"]), &NoProgress, &Cancel::new()).unwrap();
    assert_eq!(http.count(), 1);
    let out = folder.path().join("out");
    fs::create_dir(&out).unwrap();
    for (id, why) in [("k", UnpackProblem::WrongTree), ("m", UnpackProblem::Missing)] {
        let failure = fetcher.unpack(&id.parse().unwrap(), &out, &NoProgress, &Cancel::new()).unwrap_err();
        assert_eq!(failure.error, FetchError::Unpack(why));
        assert_eq!(failure.user_error().code, "DL-UNPACK");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_a_folder_has_no_tree_hash() {
    let folder = TempDir::new();
    fs::write(folder.path().join("a"), "x").unwrap();
    assert!(hash_folder(folder.path(), &Cancel::new()).is_ok());
    std::os::unix::fs::symlink("a", folder.path().join("b")).unwrap();
    assert_eq!(hash_folder(folder.path(), &Cancel::new()), Err(FetchError::Unpack(UnpackProblem::Link)));
}
