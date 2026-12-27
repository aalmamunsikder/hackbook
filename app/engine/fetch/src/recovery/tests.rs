//! 07, section 10.2, and the way of an image from Apple's server to the disk. The
//! server is a small one on 127.0.0.1, and the image has 15 bytes.

use std::fs;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use hackbook_types::Bytes;
use serde_json::json;

use super::*;
use crate::fetcher::HEADROOM;
use crate::testing::*;
use crate::*;

/// A test key made with OpenSSL for these tests only. Its private half was deleted.
const TEST_MODULUS: &str = "\
     d1d3e4e5a1e453010b9c802d2d92c07c39a55125a01e1b43dd689ee77f65814756dad09e476bc74a708b383ca3168061\
     15baeaed150ac3849749547cecbeaec91bf34a46aef1b72b91df0e919000faaa03abbc88a5d01fec3c3a1d662d6fd59f\
     8d4c984a0851d133370bff3cfb9c853582119a5f6f8ffa791c5b06cf17509abb8695095d6a5d58d761f098cc41ab6a47\
     783b48627943e9f211ec1cf3e1c958f59de86e3121f805ab8659d532c9d3b4350ce560f07d35ee3a72006bb703b84d9f\
     a611428c7c5f89cb91beb72d5bfa435c8ffb8c89b355da70430aeedc23a1bbaa84744b5f426c93cd39eafb9f1acc4e7b\
     5739f1490d3be712254fea07d25951a5";
/// The signature of the list below by that key, least significant byte first.
const TEST_SIGNATURE: &str = "\
     6bb5f5413215b39a7b41cbac78f360b41106f5ef295b8909559171f3958c9e1809f41d3089bde6499514b34af648b596\
     7dca1789b16a259174f95b741e8cbafd2473a7fef0fa1e2eb41206788cfaddcbe0d8279ba2c5bbe559e9efe1b98ec36c\
     ed4f82cded81a99e32bc3b5940974f3a9745d0e15688adc65a5d48a2c105d503efe32db2aa41e4894580e4b6a0bdd119\
     cd7b25fc152b53cc26e8972986cbc76523c7902a9d4967e55d274c0b68061e47155c89b8b42c273659866585f672f7ed\
     55e43b03b04fe49076a7ac4b90ac6be9ff90a2aa1154ad7e67567a30437f021c1022dfc0a2bfb27b64182dbda0265755\
     82050288a3f9aef139e6e8c64d3aa746";

const HEADER: &str = "434e4b4c2400000001010100020000000000000024000000000000006c00000000000000";
const FIRST: &str = "1f825aa2f0020ef7cf91dfa30da4668d791c5d4824fc8e41354b89ec05795ab3";
const SECOND: &str = "cbd6e04d9a303d64640a8415f5dfd6a8d90fa7e6c6be2c06ed20901f4cea4601";
const SIGNED: &str = "ddf25a81dd4db597849051f6d9bc3a4ed17dad53e9167b4886364aa343bf210b";

fn hex(text: &str) -> Vec<u8> {
    text.parse::<Bytes>().unwrap().0
}

fn image() -> Vec<u8> {
    (0..15).collect()
}

/// Header, records and signature: 364 bytes.
fn list() -> Vec<u8> {
    [HEADER, "0a000000", FIRST, "05000000", SECOND, TEST_SIGNATURE].iter().flat_map(|part| hex(part)).collect()
}

/// The same check as with Apple's key, with the public half of a test key.
struct TestKey;

impl AppleKey for TestKey {
    fn is_valid(&self, message: &[u8], signature: &[u8; 256]) -> bool {
        key::is_signed(&hex(TEST_MODULUS).try_into().unwrap(), message, signature)
    }
}

const TEST_KEY: TestKey = TestKey;

/// Another key, in the role of "only Apple's key is trusted".
struct OtherKey;

impl AppleKey for OtherKey {
    fn is_valid(&self, _: &[u8], _: &[u8; 256]) -> bool {
        false
    }
}

/// For lists that the test key has not signed.
struct AnyKey;

impl AppleKey for AnyKey {
    fn is_valid(&self, _: &[u8], _: &[u8; 256]) -> bool {
        true
    }
}

fn read(bytes: &[u8], key: &dyn AppleKey) -> Result<Chunklist, FetchError> {
    UncheckedList::read(bytes)?.verify(key)
}

fn refused(bytes: &[u8]) -> bool {
    matches!(read(bytes, &AnyKey), Err(FetchError::AppleSignature(_)))
}

// Test 15.
#[test]
fn a_signed_list_is_accepted() {
    let list = list();
    assert_eq!((list.len(), sha(&list[..108]).to_string().as_str()), (364, SIGNED));
    let list = read(&list, &TEST_KEY).unwrap();
    assert_eq!((list.chunks().len(), list.total(), list.chunks()[1].size), (2, 15, 5));
}

// Test 16, first half, and any change to what was signed.
#[test]
fn other_keys_and_changed_lists_are_refused() {
    let list = list();
    let signature = Err(FetchError::AppleSignature("the signature"));
    assert_eq!(read(&list, &OtherKey), signature);
    for at in [11, 36, 50, 107, 108, 363] {
        let mut changed = list.clone();
        changed[at] ^= 1;
        assert_eq!(read(&changed, &TEST_KEY), signature, "{at}");
    }
}

/// Apple's list for the image of macOS Mojave, from Apple's server on 22 December 2026. It
/// has sizes and hashes only.
const REAL_LIST: &[u8] = include_bytes!("mojave.chunklist");

#[test]
fn a_real_list_of_apple_is_accepted() {
    let list = read(REAL_LIST, &AppleEfiKey).unwrap();
    assert_eq!((REAL_LIST.len(), list.chunks().len(), list.total()), (1948, 46, 480_292_242));
    // Apple's key accepts nothing else, and no other key accepts this list.
    assert!(read(REAL_LIST, &TEST_KEY).is_err() && read(&self::list(), &AppleEfiKey).is_err());
}

#[test]
fn a_real_list_with_one_changed_byte_is_refused() {
    for at in 0..REAL_LIST.len() {
        for change in [1, 0x80, 0xFF] {
            let mut changed = REAL_LIST.to_vec();
            changed[at] ^= change;
            assert!(matches!(read(&changed, &AppleEfiKey), Err(FetchError::AppleSignature(_))), "{at}");
        }
    }
}

/// OpenCore's own download, if the catalogue tool has put it on this computer.
fn opencore_file(name: &str) -> Option<String> {
    let folder = std::env::var_os("HACKBOOK_DATA").map(PathBuf::from);
    let folder = folder.unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/hackbook-data").into());
    let catalogue = Catalogue::bundled().unwrap();
    let hash = catalogue.component(&ComponentId::from_static("opencore")).unwrap().sha256.to_string();
    let Ok(bytes) = fs::read(folder.join("cache/blobs").join(&hash[..2]).join(&hash)) else {
        eprintln!("SKIPPED: the download opencore is not here. Run the catalogue tool first.");
        return None;
    };
    assert_eq!(sha(&bytes).to_string(), hash);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    zip.by_name(&format!("Utilities/macrecovery/{name}")).unwrap().read_to_string(&mut text).unwrap();
    Some(text)
}

#[test]
fn the_key_is_the_one_in_opencore() {
    let own = key::APPLE_EFI_ROM_PUBLIC_KEY_1;
    // A key with 2048 bits, and an odd number like every key.
    assert_eq!((own.len(), own[0] >> 7, own[255] & 1), (256, 1, 1));
    let Some(program) = opencore_file("macrecovery.py") else { return };
    let text = program.lines().find_map(|line| line.strip_prefix("Apple_EFI_ROM_public_key_1 = 0x")).unwrap();
    assert_eq!(text.len(), 512);
    assert_eq!(hex(&text.to_lowercase()), own);
}

#[test]
fn random_numbers_are_there_and_different() {
    let (mut a, mut b) = ([0; 32], [0; 32]);
    assert!(OsRandom.fill(&mut a) && OsRandom.fill(&mut b));
    assert!(a != b && a != [0; 32]);
}

// Tests 17 and 20, and every other field of the header.
#[test]
fn odd_lists_are_refused() {
    let list = list();
    let with = |at: usize, bytes: &[u8]| {
        let mut changed = list.clone();
        changed[at..at + bytes.len()].copy_from_slice(bytes);
        changed
    };
    let mut unsigned = with(10, &[2]);
    unsigned.truncate(108 + 32);
    assert_eq!(read(&unsigned, &AnyKey), Err(FetchError::AppleSignature("the chunklist is not signed")));
    for bad in [
        with(0, b"X"),
        with(4, &[37]),
        with(8, &[2]),
        with(9, &[2]),
        with(10, &[0]),
        with(12, &[0xFF; 8]),
        with(12, &[0; 8]),
        with(12, &[3]),
        with(12, &10_001u64.to_le_bytes()),
        with(20, &[0xFF; 8]),
        with(28, &[0xFF; 8]),
        with(36, &[0; 4]),
        with(36, &(64 * 1024 * 1024 + 1u32).to_le_bytes()),
        [list.as_slice(), b"x"].concat(),
    ] {
        assert!(refused(&bad));
    }
    assert!((0..list.len()).all(|length| refused(&list[..length])));
}

#[test]
fn an_image_that_fat32_cannot_hold() {
    let count = 65u64;
    let end = 36 + 36 * count;
    let mut list = hex(&HEADER[..24]);
    list.extend(count.to_le_bytes());
    list.extend(36u64.to_le_bytes());
    list.extend(end.to_le_bytes());
    for _ in 0..count {
        list.extend((64 * 1024 * 1024u32).to_le_bytes());
        list.extend([0; 32]);
    }
    list.extend([0; 256]);
    assert_eq!(read(&list, &AnyKey), Err(FetchError::AppleTooBig));
}

// --- the whole way ---------------------------------------------------------------

/// Different numbers every time, and the same in every test.
#[derive(Default)]
struct Counter(AtomicU8);

impl RandomSource for Counter {
    fn fill(&self, bytes: &mut [u8]) -> bool {
        bytes.fill(self.0.fetch_add(1, Ordering::Relaxed) + 0xA0);
        true
    }
}

const ANSWER: &str = "AP: 000-11111\nAU: http://oscdn.apple.com/x/RecoveryImage.dmg\nAH: 1\nAT: tok=1\n\
     CU: http://oscdn.apple.com/x/RecoveryImage.chunklist\nCH: 2\nCT: tok=2\n";

/// Apple's server with this answer, list and image.
fn apple(answer: &'static str, list: Vec<u8>, image: impl Fn(&Seen) -> Answer + Send + Sync + 'static) -> Internet {
    Internet::new(apple_answers(answer, list, image))
}

fn apple_answers(
    answer: &'static str,
    list: Vec<u8>,
    image: impl Fn(&Seen) -> Answer + Send + Sync + 'static,
) -> impl Fn(usize, &Seen) -> Answer + Send + Sync + 'static {
    move |_, seen| match seen.url.as_str() {
        "osrecovery.apple.com/" => {
            Answer::new(200, b"").with("Set-Cookie", "a=b").with("Set-Cookie", "session=s1; Path=/")
        }
        "osrecovery.apple.com/InstallationPayload/RecoveryImage" => Answer::new(200, answer.as_bytes()),
        "oscdn.apple.com/x/RecoveryImage.chunklist" => Answer::new(200, &list),
        "oscdn.apple.com/x/RecoveryImage.dmg" => image(seen),
        other => panic!("{other}"),
    }
}

struct Pc {
    folder: TempDir,
    cache: Cache,
    catalogue: Catalogue,
    clock: TestClock,
    space: Option<u64>,
}

impl DiskSpace for Option<u64> {
    fn free_bytes(&self, _: &Path) -> Option<u64> {
        *self
    }
}

impl Pc {
    fn new() -> Self {
        let folder = TempDir::new();
        let cache = Cache::open(folder.path()).unwrap();
        let mut catalogue = catalogue_json(1, &[single_file("a", b"x")]);
        catalogue["recovery"] = recovery_rows();
        let catalogue = Catalogue::parse(json!(catalogue).to_string().as_bytes()).unwrap();
        Pc { folder, cache, catalogue, clock: TestClock::default(), space: None }
    }

    fn with<T>(&self, http: &Internet, key: &dyn AppleKey, work: impl FnOnce(&RecoveryFetcher<'_>) -> T) -> T {
        let Pc { cache, catalogue, clock, space, .. } = self;
        let random = &Counter::default();
        work(&RecoveryFetcher { catalogue, cache, http, clock, space, random, key })
    }

    fn fetch(&self, http: &Internet, key: &dyn AppleKey, macos: MacRelease) -> Result<VerifiedRecovery, FetchError> {
        let accepted = LicenceNoticeAccepted::by_the_user();
        self.with(http, key, |f| f.fetch(macos, accepted, &NoProgress, &Cancel::new())).map_err(|f| f.error)
    }

    fn cached(&self, macos: MacRelease) -> Option<VerifiedRecovery> {
        self.with(&Internet::off(), &TEST_KEY, |f| f.cached(macos, &NoProgress, &Cancel::new())).unwrap()
    }

    fn files(&self) -> Vec<String> {
        files_in(self.folder.path()).into_iter().filter(|name| !name.contains("/.")).collect()
    }
}

#[test]
fn an_image_from_apple() {
    let pc = Pc::new();
    let http = apple(ANSWER, list(), |_| Answer::new(200, &image()));
    let found = pc.fetch(&http, &TEST_KEY, MacRelease::HighSierra).unwrap();
    assert_eq!((found.requested, found.apple_product.as_str()), (MacRelease::HighSierra, "000-11111"));
    assert_eq!((found.dmg_size, found.dmg_sha256), (15, sha(&image())));
    assert_eq!((fs::read(&found.dmg).unwrap(), fs::read(&found.chunklist).unwrap()), (image(), list()));

    let [session, question, chunks, dmg] = [0, 1, 2, 3].map(|n| http.request(n));
    for request in [&session, &question, &chunks, &dmg] {
        let agents = request.headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case("user-agent"));
        assert_eq!(agents.map(|(_, value)| value.as_str()).collect::<Vec<_>>(), ["InternetRecovery/1.0"]);
    }
    assert_eq!((session.method.as_str(), session.header("user-agent")), ("GET", Some("InternetRecovery/1.0")));
    assert_eq!((question.method.as_str(), question.header("cookie")), ("POST", Some("session=s1")));
    assert_eq!(question.header("content-type"), Some("text/plain"));
    let (cid, k, fg) = ("A0".repeat(8), "A1".repeat(32), "A2".repeat(32));
    let body = format!("cid={cid}\nsn=00000000000J80300\nbid=Mac-7BA5B2D9E42DDD94\nk={k}\nfg={fg}\nos=default");
    assert_eq!(String::from_utf8(question.body).unwrap(), body);
    assert_eq!((chunks.header("cookie"), dmg.header("cookie")), (Some("AssetToken=tok=2"), Some("AssetToken=tok=1")));

    // Again without a network. Another release was never asked for.
    assert_eq!(pc.fetch(&Internet::off(), &TEST_KEY, MacRelease::HighSierra).unwrap(), found);
    assert_eq!(pc.cached(MacRelease::Mojave), None);
    // A damaged copy is deleted, and also one with something after its end.
    let mut damaged = image();
    damaged[3] = 0;
    for bad in [damaged, [image(), vec![15]].concat()] {
        pc.fetch(&http, &TEST_KEY, MacRelease::HighSierra).unwrap();
        fs::write(&found.dmg, bad).unwrap();
        assert_eq!(pc.cached(MacRelease::HighSierra), None);
        assert_eq!(pc.files(), [""; 0]);
    }
}

// Test 16, second half.
#[test]
fn without_a_good_signature_the_image_is_never_requested() {
    let pc = Pc::new();
    let http = apple(ANSWER, list(), |_| panic!("the image was requested"));
    let error = pc.fetch(&http, &OtherKey, MacRelease::Sonoma).unwrap_err();
    assert_eq!((error.code(), http.count()), ("RC-SIGNATURE", 3));
}

/// The first chunk is here from an earlier try, and nothing else.
fn has_first_chunk(pc: &Pc) -> bool {
    let part = format!("recovery-{}.part", sha(&list()));
    pc.files() == [format!("partial/{part}")]
        && fs::read(pc.folder.path().join("partial").join(part)).unwrap() == image()[..10]
}

/// Asks for the second chunk only, and gets it.
fn continues_after_the_first_chunk(pc: &Pc) {
    let http = apple(ANSWER, list(), |seen| {
        assert_eq!(seen.header("range"), Some("bytes=10-"));
        Answer::new(206, &image()[10..]).with("Content-Range", "bytes 10-14/15")
    });
    let found = pc.fetch(&http, &AnyKey, MacRelease::Sonoma).unwrap();
    assert_eq!(fs::read(found.dmg).unwrap(), image());
}

// Tests 18 and 19. What was checked stays, and what is wrong is never written (R8).
#[test]
fn a_changed_image_is_refused() {
    let mut changed = image();
    changed[14] ^= 1;
    let mut from_the_start = image();
    from_the_start[0] ^= 1;
    let longer = [image(), vec![15]].concat();
    // A wrong part gets one more try, a wrong length does not.
    for (bad, first_is_good, requests) in [(changed, true, 8), (from_the_start, false, 8), (longer, false, 4)] {
        let pc = Pc::new();
        let http = apple(ANSWER, list(), move |_| Answer::new(200, &bad));
        let failure = pc.fetch(&http, &AnyKey, MacRelease::Sonoma).unwrap_err();
        assert_eq!((failure.code(), http.count()), ("RC-SIGNATURE", requests));
        if first_is_good {
            assert!(has_first_chunk(&pc));
            continues_after_the_first_chunk(&pc);
        } else {
            assert_eq!(pc.files(), [""; 0]);
        }
    }
}

// Rule R8. Nothing that a server sends may cost the chunks that were already checked.
#[test]
fn a_bad_answer_while_continuing_keeps_what_was_checked() {
    let mut changed = image();
    changed[14] ^= 1;
    let rest = |bytes: &[u8]| Answer::new(206, &bytes[10..]).with("Content-Range", "bytes 10-14/15");
    let portal = b"<html>Please log in</html>";
    for (bad, code, requests) in [
        (rest(&changed), "RC-SIGNATURE", 8),
        (Answer::new(200, &changed), "RC-SIGNATURE", 8),
        (Answer::new(200, b"something else"), "RC-SIGNATURE", 4),
        (Answer::new(200, portal), "DL-PORTAL", 4),
        (Answer::new(511, portal), "DL-PORTAL", 4),
        (Answer::new(429, b""), "DL-BUSY", 4),
        (Answer::new(429, b"").with("Retry-After", 61), "DL-BUSY", 4),
        // Breaks off before anything new came, every time.
        (Answer::new(200, &image()[..3]).claims(15), "DL-INTERRUPTED", 16),
        (Answer::new(503, b""), "RC-APPLE", 16),
    ] {
        let pc = Pc::new();
        fs::write(pc.cache.part(&format!("recovery-{}", sha(&list()))), &image()[..10]).unwrap();
        let note = format!("{bad:?}");
        let http = apple(ANSWER, list(), move |_| bad.clone());
        let error = pc.fetch(&http, &AnyKey, MacRelease::Sonoma).unwrap_err();
        assert_eq!((error.code(), http.count()), (code, requests), "{note}");
        assert!(has_first_chunk(&pc), "{note}");
        continues_after_the_first_chunk(&pc);
    }
}

#[test]
fn a_wrong_range_leads_to_a_question_for_everything() {
    for bad in [
        Answer::new(416, b""),
        Answer::new(206, &image()[9..]).with("Content-Range", "bytes 9-14/15"),
        Answer::new(206, &image()[10..]),
    ] {
        let pc = Pc::new();
        fs::write(pc.cache.part(&format!("recovery-{}", sha(&list()))), &image()[..10]).unwrap();
        let http = apple(ANSWER, list(), move |seen| match seen.header("range") {
            Some(_) => bad.clone(),
            None => Answer::new(200, &image()),
        });
        let found = pc.fetch(&http, &AnyKey, MacRelease::Sonoma).unwrap();
        assert_eq!((fs::read(found.dmg).unwrap(), http.count()), (image(), 8));
    }
}

#[test]
fn a_login_page_is_not_a_wrong_signature() {
    let page = b"<!DOCTYPE html><title>Hotel</title>";
    let pc = Pc::new();
    let http = apple(ANSWER, list(), |_| Answer::new(200, page));
    assert_eq!(pc.fetch(&http, &AnyKey, MacRelease::Sonoma), Err(FetchError::Portal));
    let http = apple(ANSWER, page.to_vec(), |_| panic!("the image was requested"));
    assert_eq!(pc.fetch(&http, &AnyKey, MacRelease::Sonoma), Err(FetchError::Portal));
    assert_eq!(pc.files(), [""; 0]);
}

#[test]
fn cancelling_stops_before_the_next_request() {
    for last in 1..=4 {
        let pc = Pc::new();
        let cancel = Cancel::new();
        let (press, answer) = (cancel.clone(), apple_answers(ANSWER, list(), |_| Answer::new(200, &image())));
        let http = Internet::new(move |number, seen| {
            if number + 1 == last {
                press.cancel();
            }
            answer(number, seen)
        });
        let accepted = LicenceNoticeAccepted::by_the_user();
        let result = pc.with(&http, &AnyKey, |f| f.fetch(MacRelease::Sonoma, accepted, &NoProgress, &cancel));
        assert_eq!((result.unwrap_err().error, http.count()), (FetchError::Cancelled, last));
    }
}

#[cfg(unix)]
#[test]
fn an_unfinished_image_is_never_a_link() {
    let pc = Pc::new();
    let outside = TempDir::new();
    let other = outside.path().join("holiday.jpg");
    fs::write(&other, b"mine").unwrap();
    std::os::unix::fs::symlink(&other, pc.cache.part(&format!("recovery-{}", sha(&list())))).unwrap();
    let http = apple(ANSWER, list(), |_| Answer::new(200, &image()));
    let found = pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap();
    assert!(fs::symlink_metadata(found.dmg).unwrap().is_file());
    assert_eq!(fs::read(other).unwrap(), b"mine");
}

// Test 21, and other answers that make no sense.
#[test]
fn odd_answers_are_refused() {
    let without = |key: &str| ANSWER.lines().filter(|line| !line.starts_with(key)).collect::<Vec<_>>().join("\n");
    for key in ["AP", "AU", "AH", "AT", "CU", "CH", "CT"] {
        let error = protocol::read_answer(without(key).as_bytes()).err().unwrap();
        assert_eq!(error.code(), "RC-APPLE", "{key}");
    }
    let code = |text: &[u8]| protocol::read_answer(text).err().map(|error| error.code());
    let other = |from: &str, to: &str| code(ANSWER.replace(from, to).as_bytes());
    // Test 22.
    assert_eq!(other("AU: http://oscdn.apple.com/", "AU: http://apple.com.example.net/"), Some("RC-APPLE"));
    assert_eq!(other("AU: http://oscdn.apple.com/", "AU: http://127.0.0.1/"), Some("RC-APPLE"));
    assert_eq!(other("AU: http://oscdn.apple.com/", "AU: http://evilapple.com/"), Some("RC-APPLE"));
    assert_eq!(other("000-11111", "../x"), Some("RC-APPLE"));
    assert_eq!(other("000-11111", "NUL"), Some("RC-APPLE"));
    assert_eq!(code(b"\xff"), Some("RC-APPLE"));
    assert_eq!(other("\n", "\r\n"), None);

    let pc = Pc::new();
    let http = apple("<html>", list(), |_| panic!("the image was requested"));
    assert_eq!(pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap_err().code(), "RC-APPLE");
    assert_eq!(http.count(), 2);
    let http = Internet::new(|_, _| Answer::new(200, b""));
    assert_eq!(pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma), Err(FetchError::Apple("no session")));
    let http = Internet::new(|_, _| Answer::new(503, b""));
    assert_eq!(pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap_err().code(), "RC-APPLE");
    assert_eq!(http.count(), 4);
}

// Rule R8.
#[test]
fn a_broken_download_continues_with_a_new_session() {
    for can_continue in [true, false] {
        let pc = Pc::new();
        let http = apple(ANSWER, list(), move |seen| match seen.header("range") {
            None => Answer::new(200, &image()[..12]).claims(15),
            Some("bytes=10-") if can_continue => {
                Answer::new(206, &image()[10..]).with("Content-Range", "bytes 10-14/15")
            }
            Some("bytes=10-") => Answer::new(200, &image()),
            other => panic!("{other:?}"),
        });
        let found = pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap();
        assert_eq!((fs::read(found.dmg).unwrap(), http.count()), (image(), 8));
        // New random numbers for each request.
        assert_ne!(http.request(1).body, http.request(5).body);
    }
}

#[test]
fn a_partial_file_is_not_trusted() {
    let pc = Pc::new();
    let part = pc.cache.part(&format!("recovery-{}", sha(&list())));
    fs::write(&part, [9; 12]).unwrap();
    let http = apple(ANSWER, list(), |seen| {
        assert_eq!(seen.header("range"), None);
        Answer::new(200, &image())
    });
    pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap();
}

#[test]
fn redirects_stay_at_apple() {
    let cases = [("http://a.apple.com/y", true), ("http://example.org/y", false), ("http://127.0.0.1/y", false)];
    for (location, good) in cases {
        let pc = Pc::new();
        let http = Internet::new(move |_, seen| match seen.url.as_str() {
            "osrecovery.apple.com/" => Answer::new(200, b"").with("Set-Cookie", "session=s1"),
            "osrecovery.apple.com/InstallationPayload/RecoveryImage" => Answer::new(200, ANSWER.as_bytes()),
            "a.apple.com/y" => Answer::new(200, &image()),
            url if url.ends_with(".chunklist") => Answer::new(200, &list()),
            _ => Answer::new(302, b"").with("Location", location),
        });
        let result = pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma);
        assert_eq!(result.is_ok(), good, "{location}");
    }
}

#[test]
fn only_two_images_are_kept() {
    let pc = Pc::new();
    let releases = [MacRelease::Ventura, MacRelease::Sonoma, MacRelease::Sequoia];
    for (n, macos) in releases.into_iter().enumerate() {
        let answer: &'static str = ["AP: 1", "AP: 2", "AP: 3"][n];
        let answer: &'static str = Box::leak(ANSWER.replace("AP: 000-11111", answer).into_boxed_str());
        let http = apple(answer, list(), |_| Answer::new(200, &image()));
        pc.fetch(&http, &TEST_KEY, macos).unwrap();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(releases.map(|macos| pc.cached(macos).is_some()), [false, true, true]);
}

#[test]
fn a_release_without_a_row() {
    let mut pc = Pc::new();
    pc.catalogue = catalogue(&[single_file("a", b"x")]);
    let error = pc.fetch(&Internet::off(), &TEST_KEY, MacRelease::Sonoma).unwrap_err();
    assert_eq!(error.code(), "BD-MISSING");
}

// --- what the app and the stick use -----------------------------------------------

/// A list without a real signature, for parts of any size.
fn list_of(parts: &[&[u8]]) -> Vec<u8> {
    let count = parts.len() as u64;
    let mut list = hex(&HEADER[..24]);
    list.extend([count, 36, 36 + 36 * count].iter().flat_map(|number| number.to_le_bytes()));
    for part in parts {
        list.extend((part.len() as u32).to_le_bytes());
        list.extend(sha(part).0);
    }
    list.extend([0; 256]);
    list
}

#[test]
fn a_part_that_was_damaged_on_the_way_comes_again() {
    let pc = Pc::new();
    let http = apple(ANSWER, list(), |seen| match seen.header("range") {
        None => Answer::new(200, &[&image()[..10], b"wrong"].concat()),
        Some(range) => {
            assert_eq!(range, "bytes=10-");
            Answer::new(206, &image()[10..]).with("Content-Range", "bytes 10-14/15")
        }
    });
    let found = pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap();
    assert_eq!((fs::read(found.dmg).unwrap(), http.count()), (image(), 8));
}

/// Four tries in a row without anything new are the end. A new part starts the count again.
#[test]
fn a_slow_connection_may_break_often() {
    let pc = Pc::new();
    let answer = apple_answers(ANSWER, list(), |_| Answer::new(200, b""));
    let http = Internet::new(move |number, seen| match (seen.url.ends_with(".dmg"), number / 4) {
        (false, _) => answer(number, seen),
        (true, 3) => Answer::new(200, &image()[..12]).claims(15),
        (true, 6) => Answer::new(206, &image()[10..]).with("Content-Range", "bytes 10-14/15"),
        (true, _) => Answer::new(200, b"").claims(15),
    });
    let found = pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap();
    assert_eq!((fs::read(found.dmg).unwrap(), http.count()), (image(), 28));
    assert_eq!(*pc.clock.0.lock().unwrap(), [1, 3, 9, 1, 3, 9]);
}

#[test]
fn a_busy_server_names_the_time_to_wait() {
    let pc = Pc::new();
    let answer = apple_answers(ANSWER, list(), |_| Answer::new(200, &image()));
    let http = Internet::new(move |number, seen| match number {
        0 => Answer::new(429, b"").with("Retry-After", 7),
        _ => answer(number, seen),
    });
    pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap();
    assert_eq!(*pc.clock.0.lock().unwrap(), [7]);
}

#[test]
fn the_size_is_known_before_the_download() {
    let mut pc = Pc::new();
    let http = apple(ANSWER, list(), |_| panic!("the image was requested"));
    let accepted = LicenceNoticeAccepted::by_the_user();
    let offer = |pc: &Pc| pc.with(&http, &TEST_KEY, |f| f.offer(MacRelease::Sonoma, accepted, &Cancel::new())).unwrap();
    let first = offer(&pc);
    let expected = RecoveryOffer {
        requested: MacRelease::Sonoma,
        apple_product: "000-11111".into(),
        size: 15,
        left: 15,
        is_known: false,
    };
    assert_eq!((&first, http.count(), pc.files()), (&expected, 3, vec![]));
    // Ten bytes are here, and the maintainers saw exactly this list.
    fs::write(pc.cache.part(&format!("recovery-{}", sha(&list()))), &image()[..10]).unwrap();
    pc.saw(&list());
    assert_eq!(offer(&pc), RecoveryOffer { left: 5, is_known: true, ..expected });
}

impl Pc {
    /// The maintainers' tool got this list for every release.
    fn saw(&mut self, list: &[u8]) {
        let mut json = serde_json::to_value(&*self.catalogue).unwrap();
        for row in json["recovery"].as_array_mut().unwrap() {
            row["seen"]["chunklistSha256"] = json!(sha(list));
        }
        self.catalogue = Catalogue::parse(json.to_string().as_bytes()).unwrap();
    }
}

// Rule R9. The answer does not say which macOS it is, so another image is worth a word.
#[test]
fn another_image_than_the_one_we_know_is_noticed() {
    let mut pc = Pc::new();
    let http = apple(ANSWER, list(), |_| Answer::new(200, &image()));
    assert!(!pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap().is_known);
    assert!(!pc.cached(MacRelease::Sonoma).unwrap().is_known);
    pc.saw(&list());
    assert!(pc.cached(MacRelease::Sonoma).unwrap().is_known);
    let words = texts::fill(&other_image(MacRelease::Sonoma)).unwrap();
    assert!(words.body.contains("macOS Sonoma") && !words.body.contains('{'), "{words:?}");
}

#[test]
fn the_files_for_the_stick() {
    let pc = Pc::new();
    let http = apple(ANSWER, list(), |_| Answer::new(200, &image()));
    let size = |macos| pc.with(&http, &TEST_KEY, |f| f.here(macos));
    assert_eq!(size(MacRelease::Sonoma), None);
    let found = pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap();
    assert_eq!((size(MacRelease::Sonoma), size(MacRelease::Sequoia)), (Some(15), None));
    assert_eq!((found.dmg_size, found.dmg_sha256), (15, sha(&image())));
    assert_eq!((found.chunklist_size, found.chunklist_sha256), (364, sha(&list())));
    // The folder is in the user's home, so nothing may print it.
    let shown = format!("{found:?}");
    assert!(shown.contains("000-11111") && !shown.contains("BaseSystem") && !shown.contains('/'), "{shown}");
}

#[test]
fn a_copy_on_the_stick_is_checked_like_the_original() {
    let copy = |list: &[u8], image: &[u8]| {
        let mut seen = Vec::new();
        let count = &mut |bytes| seen.push(bytes);
        check_copy(list, &mut &*image, &TEST_KEY, count, &Cancel::new()).map(|found| (found, seen))
    };
    assert_eq!(copy(&list(), &image()), Ok(((15, sha(&image())), vec![10, 15])));
    let mut changed = image();
    changed[14] ^= 1;
    for bad in [changed, image()[..14].to_vec(), [image(), vec![15]].concat(), vec![]] {
        assert_eq!(copy(&list(), &bad).unwrap_err().code(), "RC-SIGNATURE");
    }
    let mut unsigned = list();
    unsigned[200] ^= 1;
    assert_eq!(copy(&unsigned, &image()), Err(FetchError::AppleSignature("the signature")));
}

#[test]
fn without_free_space_the_image_is_never_requested() {
    let mut pc = Pc::new();
    pc.space = Some(HEADROOM + 14);
    let http = apple(ANSWER, list(), |_| panic!("the image was requested"));
    let error = pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma);
    assert_eq!((error, http.count()), (Err(FetchError::NoSpace { needed: Some(1) }), 3));
    pc.space = Some(HEADROOM + 15);
    let http = apple(ANSWER, list(), |_| Answer::new(200, &image()));
    pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap();
}

#[test]
fn two_downloads_at_the_same_time_are_one() {
    let pc = Pc::new();
    let http = apple(ANSWER, list(), |_| {
        std::thread::sleep(Duration::from_millis(100));
        Answer::new(200, &image())
    });
    std::thread::scope(|scope| {
        let both = [0, 1].map(|_| scope.spawn(|| pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap()));
        let [first, second] = both.map(|one| one.join().unwrap());
        assert_eq!(first, second);
    });
    assert_eq!(http.count(), 4);
}

#[test]
fn a_withdrawn_image_is_never_used() {
    let mut pc = Pc::new();
    let http = apple(ANSWER, list(), |_| Answer::new(200, &image()));
    pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma).unwrap();
    pc.cache.revoke([sha(&list())]);
    assert_eq!(pc.cached(MacRelease::Sonoma), None);
    assert_eq!(pc.fetch(&http, &TEST_KEY, MacRelease::Sonoma), Err(FetchError::Revoked));
    assert_eq!((http.count(), pc.files()), (7, vec![]));
}

/// Every look at the clock is a second later, so every step is reported.
#[derive(Default)]
struct Ticking(AtomicU8);

impl Clock for Ticking {
    fn now(&self) -> Duration {
        Duration::from_secs(self.0.fetch_add(1, Ordering::Relaxed).into())
    }
    fn wait(&self, _: Duration, _: &Cancel) {}
    fn jitter(&self) -> Duration {
        Duration::ZERO
    }
}

/// Presses "Stop" as soon as this many bytes are here.
struct StopAt(u64, Cancel, Events);

impl Progress for StopAt {
    fn event(&self, event: FetchEvent) {
        if event.done >= self.0 {
            self.1.cancel();
        }
        self.2.event(event);
    }
}

#[test]
fn the_progress_has_exact_bytes_and_stop_works_inside_a_part() {
    let (first, second) = (data(300_000), data(200_000));
    let (whole, list) = ([first.clone(), second.clone()].concat(), list_of(&[&first, &second]));
    let pc = Pc::new();
    let sent = whole.clone();
    let http = apple(ANSWER, list, move |seen| match seen.header("range") {
        None => Answer::new(200, &sent),
        Some(range) => {
            assert_eq!(range, "bytes=300000-");
            Answer::new(206, &sent[300_000..]).with("Content-Range", "bytes 300000-499999/500000")
        }
    });
    let fetch = |stop_at| {
        let progress = StopAt(stop_at, Cancel::new(), Events::default());
        let Pc { catalogue, cache, .. } = &pc;
        let (clock, random) = (&Ticking::default(), &Counter::default());
        let http = &http;
        let fetcher = RecoveryFetcher { catalogue, cache, http, clock, space: &UnknownSpace, random, key: &AnyKey };
        let accepted = LicenceNoticeAccepted::by_the_user();
        let result = fetcher.fetch(MacRelease::Sonoma, accepted, &progress, &progress.1);
        (result.map_err(|failure| failure.error), progress.2 .0.into_inner().unwrap())
    };
    let (result, events) = fetch(350_000);
    assert_eq!(result, Err(FetchError::Cancelled));
    let last = events.last().unwrap();
    assert_eq!((last.state, last.total), (StageState::Cancelled, Some(500_000)));
    assert!((350_000..500_000).contains(&last.done), "{last:?}");
    // The first part is kept, and it counts from the start.
    let (result, events) = fetch(u64::MAX);
    assert_eq!(fs::read(result.unwrap().dmg).unwrap(), whole);
    assert_eq!((events[0].done, events[0].total), (0, None));
    assert_eq!((events[1].done, events[1].total), (300_000, Some(500_000)));
    assert!(events.len() > 4 && events.windows(2).all(|two| two[0].done <= two[1].done), "{events:?}");
    assert_eq!(events.last().map(|event| (event.state, event.done)), Some((StageState::Done, 500_000)));
    // Checking the image that is here has exact numbers too.
    let (_, events) = fetch(u64::MAX);
    assert!(events.len() > 4 && events.iter().all(|e| (e.stage, e.total) == (FetchStage::Check, Some(500_000))));
}

#[test]
fn every_word_that_only_this_part_needs_is_here() {
    let keys = |source: &'static str| {
        source.split('"').filter(|word| word.starts_with("fetch.apple")).collect::<std::collections::BTreeSet<_>>()
    };
    let steps = [texts::STEP_ASK, texts::STEP_DOWNLOAD, texts::STEP_WAIT, texts::STEP_CHECK];
    let used = keys(include_str!("../error.rs")).into_iter().chain(keys(include_str!("mod.rs"))).chain(steps);
    let used: std::collections::BTreeSet<_> = used.collect();
    assert_eq!(used, texts::TEXTS.iter().map(|text| text.key).collect());
    assert_eq!((used.len(), texts::TEXTS.len()), (8, 8));
    for text in texts::TEXTS {
        assert!(texts::text(&text.key.parse().unwrap()).is_some());
        let all = format!("{} {} {}", text.title, text.body, text.next);
        assert!(text.title.len() <= 70 && !all.contains(['\u{2014}', '\u{2013}']), "{all}");
        for word in ["signature", "hash", "chunk", "FAT32", "server error", "session"] {
            assert!(!all.contains(word), "{all}");
        }
    }
}
