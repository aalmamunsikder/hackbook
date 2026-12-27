//! The whole installer, from a made-up list on a small server. The installer has 15 bytes.

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use std::time::SystemTime;

use super::*;
use crate::testing::*;
use crate::*;

fn package() -> Vec<u8> {
    (0..15).collect()
}

/// As Apple makes it: chunks of 10 bytes, and at the end the hash of everything before.
fn parts(package: &[u8]) -> Vec<u8> {
    let chunks: Vec<&[u8]> = package.chunks(10).collect();
    let mut list = b"CNKL\x24\0\0\0\x01\x01\x02\0".to_vec();
    list.extend((chunks.len() as u64).to_le_bytes());
    list.extend(36u64.to_le_bytes());
    list.extend((36 + 36 * chunks.len() as u64).to_le_bytes());
    for chunk in chunks {
        list.extend((chunk.len() as u32).to_le_bytes());
        list.extend(sha(chunk).0);
    }
    let end = sha(&list).0;
    [list, end.to_vec()].concat()
}

fn product(name: &str, date: &str, release: &str, size: usize) -> String {
    let at = format!("https://swcdn.apple.com/{name}");
    format!(
        "<key>{name}</key><dict><key>PostDate</key><date>{date}</date>
        <key>Distributions</key><dict><key>German</key><string>{at}/de.dist</string><key>English</key><string>{at}/en.dist</string></dict>
        <key>Packages</key><array>
        <dict><key>Size</key><integer>3</integer><key>URL</key><string>{at}/Info.plist</string></dict>
        <dict><key>Size</key><integer>{size}</integer><key>URL</key><string>{at}/InstallAssistant.pkg</string>
        <key>IntegrityDataURL</key><string>{at}/parts</string></dict></array>
        <key>ExtendedMetaInfo</key><dict><key>InstallAssistantPackageIdentifiers</key><dict>
        <key>SharedSupport</key><string>com.apple.pkg.InstallAssistant.macOS{release}</string></dict></dict></dict>"
    )
}

fn list() -> String {
    let products = [
        product("001-1", "2025-01-01T00:00:00Z", "BigSur", 15),
        product("001-3", "2026-12-01T10:00:00Z", "Sequoia", 15),
        product("001-2", "2026-11-30T10:00:00Z", "Sequoia", 15),
        product("001-4", "2026-12-02T10:00:00Z", "Tahoe", 15),
        "<key>001-5</key><dict><key>PostDate</key><date>2026-12-31T00:00:00Z</date></dict>".into(),
    ];
    format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>Products</key><dict>{}</dict></dict></plist>", products.concat())
}

const WORDS: &str = "<installer-gui-script><auxinfo><dict><key>BUILD</key>\n<string>24G325</string><key>VERSION</key>\n\t<string>15.7.2</string></dict></auxinfo></installer-gui-script>";

/// `special` answers first.
fn apple(special: impl Fn(&Seen) -> Option<Answer> + Send + Sync + 'static) -> Internet {
    Internet::new(move |_, seen| {
        special(seen).unwrap_or_else(|| match seen.url.as_str() {
            url if url.starts_with("swscan.apple.com/") => Answer::new(200, list().as_bytes()),
            "swcdn.apple.com/001-3/en.dist" => Answer::new(200, WORDS.as_bytes()),
            "swcdn.apple.com/001-3/parts" => Answer::new(200, &parts(&package())),
            "swcdn.apple.com/001-3/InstallAssistant.pkg" => match seen.header("range") {
                Some("bytes=10-") => Answer::new(206, &package()[10..]).with("Content-Range", "bytes 10-14/15"),
                _ => Answer::new(200, &package()),
            },
            other => panic!("{other}"),
        })
    })
}

struct Pc {
    folder: TempDir,
    cache: Cache,
    clock: TestClock,
}

impl Pc {
    fn new() -> Self {
        let folder = TempDir::new();
        Pc { cache: Cache::open(folder.path()).unwrap(), folder, clock: TestClock::default() }
    }

    fn with<T>(&self, http: &dyn Http, work: impl FnOnce(&FullFetcher<'_>) -> T) -> T {
        work(&FullFetcher { cache: &self.cache, http, clock: &self.clock, space: &UnknownSpace })
    }

    fn fetch(&self, http: &Internet, macos: MacRelease) -> Result<VerifiedFull, FetchError> {
        let accepted = LicenceNoticeAccepted::by_the_user();
        self.with(http, |f| f.fetch(macos, accepted, &NoProgress, &Cancel::new())).map_err(|failure| failure.error)
    }

    fn files(&self) -> Vec<String> {
        files_in(self.folder.path()).into_iter().filter(|name| !name.contains("/.")).collect()
    }
}

/// The internet of a person whose router restarts: after `then` requests nothing is reached for `away` of them.
struct Router<'a> {
    apple: &'a Internet,
    then: usize,
    away: usize,
    sent: AtomicUsize,
}

impl Http for Router<'_> {
    fn send(&self, request: &Request<'_>) -> Result<Reply, SendError> {
        let number = self.sent.fetch_add(1, Ordering::SeqCst);
        if (self.then..self.then.saturating_add(self.away)).contains(&number) { Err(SendError::Offline) } else { self.apple.send(request) }
    }
}

/// The first download breaks after 12 of 15 bytes, so one part of 10 is here.
fn breaks_once() -> Internet {
    let broken = AtomicUsize::new(0);
    apple(move |seen| (seen.url.ends_with("InstallAssistant.pkg") && broken.fetch_add(1, Ordering::SeqCst) == 0).then(|| Answer::new(200, &package()[..12]).claims(15)))
}

fn at(url: &'static str, answer: Answer) -> impl Fn(&Seen) -> Option<Answer> {
    move |seen| seen.url.contains(url).then(|| answer.clone())
}

#[test]
fn the_newest_installer_of_a_release_is_brought() {
    let pc = Pc::new();
    let http = apple(|_| None);
    let accepted = LicenceNoticeAccepted::by_the_user();
    let offer = pc.with(&http, |f| f.offer(MacRelease::Sequoia, accepted, &Cancel::new())).unwrap();
    assert_eq!((offer.version.as_str(), offer.build.as_str(), offer.size, offer.left), ("15.7.2", "24G325", 15, 15));
    assert_eq!((http.count(), pc.files()), (3, vec![]));

    let found = pc.fetch(&http, MacRelease::Sequoia).unwrap();
    assert_eq!((found.version.as_str(), found.build.as_str(), found.size), ("15.7.2", "24G325", 15));
    assert_eq!(fs::read(&found.package).unwrap(), package());
    assert_eq!(pc.with(&Internet::off(), |f| f.here(MacRelease::Sequoia)), Some(("15.7.2".into(), 15)));
    assert_eq!(pc.with(&Internet::off(), |f| f.here(MacRelease::Tahoe)), None);
    assert!(!format!("{found:?}").contains("full"));

    // Again without a network, and a damaged one is not used.
    assert_eq!(pc.fetch(&Internet::off(), MacRelease::Sequoia), Ok(found.clone()));
    for bad in [vec![0; 15], package()[..14].to_vec()] {
        fs::write(&found.package, bad).unwrap();
        assert_eq!(pc.fetch(&Internet::off(), MacRelease::Sequoia), Err(FetchError::Offline));
        assert_eq!(pc.files(), [""; 0]);
        pc.fetch(&http, MacRelease::Sequoia).unwrap();
    }
    // It counts as a download that the person can delete.
    assert_eq!((pc.cache.size().unwrap() > 15, pc.cache.clear().unwrap().files), (true, 3));
    assert_eq!(pc.files(), [""; 0]);
}

#[test]
fn a_break_is_continued() {
    let pc = Pc::new();
    let http = apple(at("InstallAssistant.pkg", Answer::new(200, &package()[..12]).claims(15)));
    assert_eq!(pc.fetch(&http, MacRelease::Sequoia), Err(FetchError::Interrupted));
    let accepted = LicenceNoticeAccepted::by_the_user();
    let offer = pc.with(&apple(|_| None), |f| f.offer(MacRelease::Sequoia, accepted, &Cancel::new())).unwrap();
    assert_eq!(offer.left, 5);
    let http = apple(|_| None);
    assert_eq!(fs::read(pc.fetch(&http, MacRelease::Sequoia).unwrap().package).unwrap(), package());
    assert_eq!(http.request(3).header("range"), Some("bytes=10-"));
}

/// Nobody sits next to 16 GB. The internet goes away for a while, and the download goes on where it was.
#[test]
fn it_waits_until_the_internet_is_back() {
    let (pc, apple) = (Pc::new(), breaks_once());
    // The list, the words, the parts and the start of the installer. Then nothing for seven tries.
    let http = Router { apple: &apple, then: 4, away: 7, sent: AtomicUsize::new(0) };
    let events = Events::default();
    let accepted = LicenceNoticeAccepted::by_the_user();
    let found = pc.with(&http, |f| f.fetch(MacRelease::Sequoia, accepted, &events, &Cancel::new())).unwrap();
    assert_eq!(fs::read(found.package).unwrap(), package());
    assert_eq!(apple.request(apple.count() - 1).header("range"), Some("bytes=10-"));
    assert_eq!(*pc.clock.0.lock().unwrap(), [1, 3, 9, 27, 81, 120, 120, 120]);

    let events = events.0.into_inner().unwrap();
    let states: Vec<_> = events.iter().map(|event| event.state).collect();
    assert_eq!(states.iter().filter(|state| **state == StageState::Waiting).count(), 8);
    // Right after that it says that it goes on, and nothing has gone back.
    let back = states.iter().rposition(|state| *state == StageState::Waiting).unwrap() + 1;
    assert_eq!((events[back].state, events[back].done, events[back].total), (StageState::Running, events[back - 1].done, Some(15)));
    assert!(events.windows(2).all(|two| two[0].done <= two[1].done) && states.last() == Some(&StageState::Done));
}

#[test]
fn it_does_not_wait_for_ever() {
    let fetch = |pc: &Pc, http: &dyn Http| pc.with(http, |f| f.fetch(MacRelease::Sequoia, LicenceNoticeAccepted::by_the_user(), &NoProgress, &Cancel::new())).map_err(|failure| failure.error);
    // Without internet from the start, the person hears it at once.
    let pc = Pc::new();
    assert_eq!(fetch(&pc, &Internet::off()), Err(FetchError::Offline));
    assert_eq!(*pc.clock.0.lock().unwrap(), [1, 3, 9]);
    // It never comes back.
    let (pc, apple) = (Pc::new(), breaks_once());
    assert_eq!(fetch(&pc, &Router { apple: &apple, then: 4, away: usize::MAX, sent: AtomicUsize::new(0) }), Err(FetchError::Offline));
    let waited: u64 = pc.clock.0.lock().unwrap().iter().sum();
    assert!((6 * 3600..8 * 3600).contains(&waited), "{waited}");
    // Apple answers each time, but the same part never comes. That is no missing internet.
    let pc = Pc::new();
    let http = apple_that_breaks();
    assert_eq!(fetch(&pc, &http), Err(FetchError::Interrupted));
    let waited: u64 = pc.clock.0.lock().unwrap().iter().sum();
    assert!((600..1800).contains(&waited), "{waited}");
}

fn apple_that_breaks() -> Internet {
    apple(at("InstallAssistant.pkg", Answer::new(200, &package()[..12]).claims(15)))
}

/// With the clock of the PC: nobody waits two minutes for Cancel.
#[test]
fn cancel_works_while_it_waits() {
    struct Impatient(Cancel, AtomicUsize, std::sync::Mutex<Option<Instant>>);
    impl Progress for Impatient {
        fn event(&self, event: FetchEvent) {
            // The third pause has nine seconds.
            if event.state == StageState::Waiting && self.1.fetch_add(1, Ordering::SeqCst) == 2 {
                *self.2.lock().unwrap() = Some(Instant::now());
                let cancel = self.0.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    cancel.cancel();
                });
            }
        }
    }
    let (pc, apple) = (Pc::new(), breaks_once());
    let http = Router { apple: &apple, then: 4, away: usize::MAX, sent: AtomicUsize::new(0) };
    let watch = Impatient(Cancel::new(), AtomicUsize::new(0), std::sync::Mutex::default());
    let fetcher = FullFetcher { cache: &pc.cache, http: &http, clock: &SystemClock::default(), space: &UnknownSpace };
    let failure = fetcher.fetch(MacRelease::Sequoia, LicenceNoticeAccepted::by_the_user(), &watch, &watch.0).unwrap_err();
    assert_eq!(failure.error, FetchError::Cancelled);
    assert!(watch.2.lock().unwrap().unwrap().elapsed() < std::time::Duration::from_secs(3));
    // What was here stays for the next time.
    assert_eq!(pc.with(&apple, |f| f.offer(MacRelease::Sequoia, LicenceNoticeAccepted::by_the_user(), &Cancel::new())).unwrap().left, 5);
}

#[test]
fn a_wrong_answer_is_never_an_installer() {
    let page = Answer::new(200, b"<!DOCTYPE html><title>Hotel</title>");
    let other = WORDS.replace("15.7.2", "26.1");
    let short = parts(&package()[..14]);
    let mut changed = parts(&package());
    changed[40] ^= 1;
    let mut wrong = package();
    wrong[0] = 9;
    let cases: Vec<(&'static str, Answer, &str)> = vec![
        ("swscan", page.clone(), "DL-PORTAL"),
        ("swscan", Answer::new(200, b"nothing"), "RC-APPLE"),
        ("swscan", Answer::new(301, b"").with("Location", "https://example.com/list"), "DL-ADDRESS"),
        ("swscan", Answer::new(301, b"").with("Location", "http://swcdn.apple.com/list"), "DL-ADDRESS"),
        ("en.dist", Answer::new(200, other.as_bytes()), "RC-APPLE"),
        ("en.dist", Answer::new(200, b"no version"), "RC-APPLE"),
        ("parts", Answer::new(200, &short), "RC-SIGNATURE"),
        ("parts", Answer::new(200, &changed), "RC-SIGNATURE"),
        ("InstallAssistant.pkg", Answer::new(200, &wrong), "RC-SIGNATURE"),
        ("InstallAssistant.pkg", page, "DL-PORTAL"),
        ("InstallAssistant.pkg", Answer::new(404, b""), "RC-APPLE"),
    ];
    for (url, answer, code) in cases {
        let pc = Pc::new();
        let note = format!("{url} {answer:?}");
        assert_eq!(pc.fetch(&apple(at(url, answer)), MacRelease::Sequoia).unwrap_err().code(), code, "{note}");
        assert_eq!(pc.files(), [""; 0], "{note}");
    }
    // Apple's list doesn't have it.
    assert_eq!(Pc::new().fetch(&apple(|_| None), MacRelease::Sonoma).unwrap_err().code(), "RC-APPLE");
}

#[test]
fn only_one_installer_stays() {
    let pc = Pc::new();
    pc.fetch(&apple(|_| None), MacRelease::Sequoia).unwrap();
    let words = WORDS.replace("15.7.2", "26.2");
    let http = Internet::new(move |_, seen| match seen.url.rsplit('/').next().unwrap() {
        "en.dist" => Answer::new(200, words.as_bytes()),
        "parts" => Answer::new(200, &parts(&package())),
        "InstallAssistant.pkg" => Answer::new(200, &package()),
        _ => Answer::new(200, list().as_bytes()),
    });
    pc.fetch(&http, MacRelease::Tahoe).unwrap();
    let names = ["InstallAssistant.pkg", "info.json", "parts.chunklist"].map(|name| format!("cache/full/001-4/{name}"));
    assert_eq!(pc.files(), names);
    // Cleaning up is only for unfinished ones.
    pc.cache.clean(&Default::default(), SystemTime::now()).unwrap();
    assert_eq!(pc.files(), names);
}

#[test]
fn a_list_without_a_signature_is_not_a_signed_one() {
    let list = parts(&package());
    assert_eq!(Chunklist::without_signature(&list).unwrap().total(), 15);
    assert!(UncheckedList::read(&list).is_err());
    for length in 0..list.len() {
        assert!(Chunklist::without_signature(&list[..length]).is_err(), "{length}");
    }
}

#[test]
fn the_oldest_releases_have_no_such_installer() {
    let without: Vec<_> = MacRelease::ALL.into_iter().filter(|macos| !full_exists(*macos)).collect();
    assert_eq!(without, [MacRelease::HighSierra, MacRelease::Mojave, MacRelease::Catalina]);
}

/// Another program holds the folder right when the installer is complete.
#[cfg(unix)]
#[test]
fn a_finished_installer_is_never_downloaded_twice() {
    use std::os::unix::fs::PermissionsExt;
    let refuse = || apple(|seen| seen.url.ends_with("InstallAssistant.pkg").then(|| Answer::new(404, b"")));
    let pc = Pc::new();
    pc.fetch(&apple(|_| None), MacRelease::Sequoia).unwrap();
    let full = pc.cache.full_folder();
    // An older one, of another macOS.
    fs::rename(full.join("001-3"), full.join("001-4")).unwrap();
    let info = fs::read_to_string(full.join("001-4/info.json")).unwrap().replace("sequoia", "tahoe");
    assert!(info.contains("tahoe"));
    fs::write(full.join("001-4/info.json"), info).unwrap();
    let rights = |mode| fs::set_permissions(&full, fs::Permissions::from_mode(mode)).unwrap();
    rights(0o555);
    let error = pc.fetch(&apple(|_| None), MacRelease::Sequoia).unwrap_err();
    rights(0o755);
    assert!(error.code().starts_with("DL-"), "{}", error.code());
    // The old one is still there, and the new one waits.
    assert!(full.join("001-4").join("InstallAssistant.pkg").is_file());
    pc.fetch(&refuse(), MacRelease::Sequoia).unwrap();
    assert!(full.join("001-3").join("InstallAssistant.pkg").is_file() && !full.join("001-4").exists());

    // The PC was switched off between the two last steps.
    let names = ["InstallAssistant.pkg", "info.json", "parts.chunklist"].map(|name| format!("cache/full/001-3/{name}"));
    assert_eq!(pc.files(), names);
    let pc = Pc::new();
    pc.fetch(&apple(|_| None), MacRelease::Sequoia).unwrap();
    let (done, name) = (pc.cache.full_folder().join("001-3"), pc.cache.part(&format!("recovery-{}", sha(&parts(&package())))));
    fs::rename(&done, name.with_extension("new")).unwrap();
    pc.fetch(&refuse(), MacRelease::Sequoia).unwrap();
    assert_eq!(pc.files(), names);
}
