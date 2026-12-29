//! macOS from Apple: what the person reads before the download, and the download itself, in the
//! same way as OpenCore's own tool `macrecovery`. Everything about it is in this file, so that it
//! can be taken out without touching the rest (07, rule L4).

use crate::make::{amount, Failure, FailureKind, Now};
use crate::pc::{mac, Question};
use crate::progress::Bar;
use crate::versions::Release;
use crate::words::says;
use hackbook_fetch::recovery::{full_exists, other_image, texts, FullFetcher, LicenceNoticeAccepted, RecoveryFetcher, VerifiedRecovery};
use hackbook_fetch::{Cancel, Catalogue, FetchEvent, FetchStage, Progress, StageState};
use hackbook_offline::Installer;
use hackbook_usb::{smallest_stick, Room};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// What to say before the download.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Notice {
    /// It is on this PC already. The job only checks it, and nobody has to agree to anything.
    pub here: bool,
    pub title: String,
    pub body: String,
    /// "884 MB". `None` if we have never seen the image. Apple can change it at any time.
    pub size: Option<String>,
    /// Show it before the first download, with exactly two buttons: `agree` and Cancel.
    pub licence: Question,
    pub agree: &'static str,
    /// Installing without internet, if Apple has a whole installer that we can use.
    pub whole: Option<Whole>,
    /// The two ways, in the words for the person.
    pub online: Question,
}

/// All of macOS goes on the stick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Whole {
    #[serde(flatten)]
    pub way: Question,
    /// Both parts are on this PC already.
    pub here: bool,
    /// "15.7 GB"
    pub size: String,
    /// What to say with the licence.
    pub about: String,
    /// The better way, because the installer finds no network cable in this PC.
    pub best: bool,
}

/// Bytes of Apple's whole installers at the end of 2026. They grow a little with every update, and the real size comes
/// from Apple with the download.
fn usual_size(release: Release) -> u64 {
    match release {
        Release::Tahoe => 18_400_000_000,
        Release::Sequoia => 15_700_000_000,
        Release::Sonoma => 13_700_000_000,
        Release::Ventura => 12_300_000_000,
        _ => 12_500_000_000,
    }
}

/// `small`: the size of the part that starts the PC, which is needed too.
fn whole(release: Release, small: u64, both_here: bool, here: Option<u64>, best: bool) -> Whole {
    let bytes = here.unwrap_or(usual_size(release));
    let stick = smallest_stick(Room { files: 1_000_000_000, area: bytes + bytes / 100 });
    let size = format!("{:.1} GB", (bytes + small) as f64 / 1e9);
    let detail = match here {
        Some(_) => format!("All of macOS is on this PC already. The stick has to have {stick}."),
        None => format!("All of macOS now, about {size}. It takes longer to download and to write, and the stick has to have {stick}."),
    };
    Whole {
        way: Question::new("Without internet", detail),
        here: both_here,
        about: format!("Hackbook downloads all of macOS {} from Apple. That is about {size}, and this PC needs so much free space. You can stop, and the download goes on from there next time.", release.name()),
        size,
        best,
    }
}

/// `here` is the size of an image on this PC: see [`RecoveryFetcher::here`]. `whole_here` is the same for the whole
/// installer. `no_network`: the installer can't get into the internet with what is in this PC. `offline`: it can't with a cable.
pub fn notice(release: Release, catalogue: &Catalogue, here: Option<u64>, whole_here: Option<u64>, no_network: bool, offline: bool) -> Notice {
    let seen = catalogue.recovery_row(mac(release)).and_then(|row| row.seen.as_ref()).map(|seen| seen.size);
    let size = here.or(seen).map(|bytes| format!("{} MB", bytes.div_ceil(1_000_000)));
    let name = release.name();
    let words = match (here, &size) {
        (Some(_), _) => Question::new("macOS is on this PC already", format!("The installer for macOS {name} was downloaded from Apple before. Hackbook checks it once more.")),
        (None, size) => {
            let about = size.as_ref().map_or_else(|| "We learn its size when Apple answers.".into(), |size| format!("That is about {size}."));
            Question::new("macOS comes straight from Apple", format!("Hackbook asks Apple for macOS {name} and downloads the part that starts the installation. {about} The installer gets the rest from Apple later."))
        }
    };
    let now = size.as_ref().map_or_else(|| "A small part now".into(), |size| format!("About {size} now"));
    let needs = if no_network { "This PC needs a USB network adapter for that." } else { "This PC needs a network cable, or Wi-Fi that works in the installer." };
    Notice {
        whole: full_exists(mac(release)).then(|| whole(release, here.or(seen).unwrap_or(0), here.is_some() && whole_here.is_some(), whole_here, no_network || offline)),
        online: Question::new("With internet on this PC", format!("{now}, and the rest while it installs. {needs}")),
        here: here.is_some(),
        title: words.title,
        body: words.body,
        size,
        licence: Question::new(
            "Please read this first",
            "Apple's licence allows macOS only on Apple-branded computers. Hackbook does not give you a licence. Installing macOS on this PC may break Apple's terms.",
        ),
        agree: "I understand, download from Apple",
    }
}

/// The list on the page of this job.
pub const TASKS: [&str; 2] = ["Look for macOS on this PC", "Download macOS from Apple"];
const SHARE: [f64; 2] = [0.1, 0.9];
const TASKS_WHOLE: [&str; 3] = ["Look for macOS on this PC", "Download the small part that starts the PC", "Download all of macOS"];
const SHARE_WHOLE: [f64; 3] = [0.01, 0.05, 0.94];

pub fn tasks(whole: bool) -> &'static [&'static str] {
    if whole { &TASKS_WHOLE } else { &TASKS }
}

/// Turns the events of the download into the picture on the page.
struct Shown<F> {
    bar: Bar,
    show: F,
    /// For all of macOS, which comes in two parts: how large the second one usually is.
    usual: Option<u64>,
    /// The size of the first part.
    first: AtomicU64,
    /// The second part is on its way now, or it is checked.
    second: AtomicBool,
}

impl<F> Shown<F> {
    /// Both parts are one download for the person: what is here of it, its size, and if Apple has told that size.
    fn together(&self, done: u64, total: Option<u64>) -> Option<(u64, u64, bool)> {
        let Some(usual) = self.usual else { return total.map(|total| (done, total, true)) };
        if self.second.load(Ordering::SeqCst) {
            let first = self.first.load(Ordering::SeqCst);
            return Some((first + done, first + total.unwrap_or(usual), total.is_some()));
        }
        self.first.store(total?, Ordering::SeqCst);
        Some((done, total? + usual, false))
    }
}

impl<F: Fn(Now) + Sync> Progress for Shown<F> {
    fn event(&self, event: FetchEvent) {
        let waits = event.state == StageState::Waiting;
        if event.state != StageState::Running && !waits {
            return;
        }
        if waits {
            self.bar.pause();
        }
        let (task, key) = match (event.stage, event.total) {
            (FetchStage::Recovery, None) => (1, texts::STEP_ASK),
            (FetchStage::Recovery, Some(_)) => (1, texts::STEP_DOWNLOAD),
            _ => (0, texts::STEP_CHECK),
        };
        let second = self.second.load(Ordering::SeqCst);
        let task = if second { 2 } else { task };
        let words = says(&hackbook_types::Message::info(if waits { texts::STEP_WAIT } else { key }));
        let known = event.total.filter(|total| *total > 0);
        let inside = known.map_or(0.0, |total| event.done as f64 / total as f64);
        let (task, part) = self.bar.at(task, inside);
        let all = self.together(event.done, known);
        // Reading the first part from the disk says nothing about the time for the second one.
        let measured = if second { "all of macOS" } else { key };
        let timed = known.is_some() && (second || self.usual.is_none() || event.stage == FetchStage::Recovery);
        (self.show)(Now {
            task,
            part,
            title: words.title,
            detail: words.body,
            amount: all.map_or_else(String::new, |(done, total, sure)| {
                let text = amount(done, total);
                if sure { text } else { text.replacen("of ", "of about ", 1) }
            }),
            left: all.filter(|_| timed && !waits).map_or_else(String::new, |(done, total, _)| self.bar.left(measured, done, total)),
            can_stop: true,
            about: None,
        });
    }
}

/// macOS on this PC, checked from start to end.
#[derive(Debug)]
pub struct Macos {
    pub files: VerifiedRecovery,
    /// For an installation without internet.
    pub whole: Option<Installer>,
    /// Apple has another image than the one that we know.
    pub note: Option<Question>,
}

/// Takes macOS from this PC, or downloads it from Apple if the person has `agreed`. Without that,
/// Apple is not even asked. `whole`: all of it, and not only the part that starts the installation.
pub fn get(release: Release, whole: bool, fetcher: &RecoveryFetcher<'_>, agreed: Option<LicenceNoticeAccepted>, show: impl Fn(Now) + Sync, cancel: &Cancel) -> Result<Macos, Failure> {
    let shown = Shown { bar: Bar::new(if whole { &SHARE_WHOLE } else { &SHARE }), show, usual: whole.then(|| usual_size(release)), first: AtomicU64::new(0), second: AtomicBool::new(false) };
    let found = match agreed {
        Some(yes) => fetcher.fetch(mac(release), yes, &shown, cancel).map(Some),
        None => fetcher.cached(mac(release), &shown, cancel),
    };
    let not_agreed = || Failure::new(FailureKind::NotAgreed, "macOS is not on this PC yet", "Hackbook downloads it from Apple once you have read the notice about Apple's licence. Nothing was downloaded.");
    let files = found.map_err(|error| Failure::known(&error.user_error()))?.ok_or_else(not_agreed)?;
    let whole = if whole {
        shown.second.store(true, Ordering::SeqCst);
        let fetcher = FullFetcher { cache: fetcher.cache, http: fetcher.http, clock: fetcher.clock, space: fetcher.space };
        let found = match agreed {
            Some(yes) => fetcher.fetch(mac(release), yes, &shown, cancel).map(Some),
            None => fetcher.cached(mac(release), &shown, cancel),
        };
        let found = found.map_err(|error| Failure::known(&error.user_error()))?.ok_or_else(not_agreed)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_secs());
        Some(Installer::read(&found.package, now).map_err(|_| {
            Failure::new(FailureKind::Other, "Hackbook can't use this installer", "Apple has changed the form of its installer. Go back and choose With internet on this PC. That way does not need it.")
        })?)
    } else {
        None
    };
    let note = (!files.is_known).then(|| says(&other_image(mac(release))));
    Ok(Macos { files, whole, note })
}

/// An Apple that is only a folder, for tests and for people who work on the app without a
/// network. It is not in release builds.
#[cfg(debug_assertions)]
pub mod made_up {
    use hackbook_fetch::recovery::{full_exists, AppleKey};
    use hackbook_fetch::{Headers, Http, Method, Reply, Request, SendError};
    use hackbook_offline::made_up::package;
    use hackbook_types::MacRelease;
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::io::{self, Cursor, Read};
    use std::path::PathBuf;
    use std::time::Duration;

    /// Answers with `BaseSystem.dmg` in this folder. Its list has no real signature, so the
    /// check of the signature has to come from here too. Every other address is offline.
    pub struct FolderApple {
        folder: PathBuf,
        /// Waits before every piece, so that a screen can show the progress.
        pause: Duration,
    }

    const PIECE: usize = 1 << 20;

    /// `macOSSequoia`
    fn short(macos: MacRelease) -> String {
        format!("macOS{}", macos.name().replace(' ', ""))
    }

    impl FolderApple {
        pub fn new(folder: impl Into<PathBuf>, pause: Duration) -> Self {
            FolderApple { folder: folder.into(), pause }
        }

        fn image(&self) -> Result<Vec<u8>, SendError> {
            fs::read(self.folder.join("BaseSystem.dmg")).map_err(|_| SendError::Offline)
        }

        /// `method` 1 stands for a signature and 2 for a hash.
        fn list(image: &[u8], method: u8) -> Vec<u8> {
            let chunks: Vec<&[u8]> = image.chunks(PIECE).collect();
            let mut list = b"CNKL".to_vec();
            list.extend(36_u32.to_le_bytes());
            list.extend([1, 1, method, 0]);
            list.extend([chunks.len() as u64, 36, 36 + 36 * chunks.len() as u64].iter().flat_map(|n| n.to_le_bytes()));
            for chunk in chunks {
                list.extend((chunk.len() as u32).to_le_bytes());
                list.extend(Sha256::digest(chunk));
            }
            match method {
                1 => list.extend([0; 256]),
                _ => list.extend(Sha256::digest(&list)),
            }
            list
        }

        /// The whole installers, which have the same image in them.
        fn whole(&self, macos: MacRelease) -> Result<Vec<u8>, SendError> {
            Ok(package(&format!("Install macOS {}.app", macos.name()), &self.image()?))
        }

        fn whole_list(&self) -> Result<Vec<u8>, SendError> {
            let mut list = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>Products</key><dict>");
            for macos in MacRelease::ALL.into_iter().filter(|macos| full_exists(*macos)) {
                let (name, size) = (short(macos), self.whole(macos)?.len());
                let at = format!("https://swcdn.apple.com/{name}/InstallAssistant");
                list += &format!(
                    "<key>000-{name}</key><dict><key>PostDate</key><date>2026-12-01T00:00:00Z</date>\
                     <key>ExtendedMetaInfo</key><dict><key>InstallAssistantPackageIdentifiers</key><dict><key>SharedSupport</key><string>com.apple.pkg.InstallAssistant.{name}</string></dict></dict>\
                     <key>Packages</key><array><dict><key>URL</key><string>{at}.pkg</string><key>Size</key><integer>{size}</integer><key>IntegrityDataURL</key><string>{at}.parts</string></dict></array>\
                     <key>Distributions</key><dict><key>English</key><string>{at}.dist</string></dict></dict>"
                );
            }
            Ok((list + "</dict></dict></plist>").into_bytes())
        }

        fn whole_answer(&self, url: &str) -> Result<Vec<u8>, SendError> {
            if url.contains("//swscan.apple.com/") {
                return self.whole_list();
            }
            let macos = MacRelease::ALL.into_iter().find(|macos| url.contains(&format!("/{}/", short(*macos)))).ok_or(SendError::Offline)?;
            Ok(match url.rsplit('.').next() {
                Some("pkg") => self.whole(macos)?,
                Some("parts") => Self::list(&self.whole(macos)?, 2),
                _ => format!("<key>BUILD</key><string>25A1</string><key>VERSION</key><string>{}.1</string>", macos.version().major).into_bytes(),
            })
        }
    }

    impl AppleKey for FolderApple {
        fn is_valid(&self, _: &[u8], signature: &[u8; 256]) -> bool {
            // Only our own lists. A real one keeps its real check.
            *signature == [0; 256]
        }
    }

    impl Http for FolderApple {
        fn send(&self, request: &Request<'_>) -> Result<Reply, SendError> {
            let mut headers = Vec::new();
            let mut status = 200;
            let mut pause = Duration::ZERO;
            let body = match (request.method, request.url.as_str()) {
                (Method::Get, "https://osrecovery.apple.com/") => {
                    headers.push(("set-cookie".to_owned(), "session=made-up".to_owned()));
                    Vec::new()
                }
                (Method::Post, _) => {
                    let place = "http://oscdn.apple.com/made-up/BaseSystem";
                    format!("AP: 000-00000\nAU: {place}.dmg\nAH: 0\nAT: a\nCU: {place}.chunklist\nCH: 0\nCT: b\n").into_bytes()
                }
                (Method::Get, url) if url.ends_with("BaseSystem.chunklist") => Self::list(&self.image()?, 1),
                (Method::Get, url) if url.ends_with(".dmg") || url.ends_with(".pkg") => {
                    pause = self.pause;
                    let image = if url.ends_with(".pkg") { self.whole_answer(url)? } else { self.image()? };
                    let from = request.headers.iter().find(|(name, _)| *name == "Range");
                    let from = from.and_then(|(_, range)| range.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok()).filter(|from| *from < image.len());
                    if let Some(from) = from {
                        status = 206;
                        headers.push(("content-range".into(), format!("bytes {from}-{}/{}", image.len() - 1, image.len())));
                    }
                    image[from.unwrap_or(0)..].to_vec()
                }
                (Method::Get, url) => self.whole_answer(url)?,
            };
            headers.push(("content-length".into(), body.len().to_string()));
            Ok(Reply { status, headers: Headers::new(headers), body: Box::new(Slow { body: Cursor::new(body), pause }) })
        }
    }

    struct Slow {
        body: Cursor<Vec<u8>>,
        pause: Duration,
    }

    impl Read for Slow {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(self.pause);
            self.body.read(into)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_are_told_with_size_and_stick() {
        let catalogue = crate::pc::catalogue().unwrap();
        for release in Release::PREFERRED {
            let new = notice(release, catalogue, None, None, false, false);
            assert!(new.online.body.contains("network cable") && !new.online.body.contains("adapter"));
            let Some(whole) = new.whole else {
                assert!(release < Release::BigSur, "{release:?}");
                continue;
            };
            assert!(whole.way.body.contains(&whole.size) && whole.about.contains(&whole.size) && !whole.here && !whole.best, "{whole:?}");
            let stick = if release >= Release::Sonoma { "32 GB." } else { "16 GB." };
            assert!(whole.way.body.ends_with(stick), "{whole:?}");
        }
        // Without a network in the installer, the way without internet is the better one.
        let alone = notice(Release::Sequoia, catalogue, Some(1), Some(15_650_000_000), true, false);
        assert!(alone.online.body.contains("USB network adapter"));
        let whole = alone.whole.unwrap();
        assert!(whole.best && whole.here && whole.way.body.contains("on this PC already"));
        assert!(!notice(Release::Sequoia, catalogue, None, Some(1), true, false).whole.unwrap().here);
    }

    /// The first part is small. Its size alone looked as if all of macOS was only that.
    #[test]
    fn both_parts_count_as_one_download() {
        let seen = std::sync::Mutex::new(Vec::new());
        let shown = Shown { bar: Bar::new(&SHARE_WHOLE), show: |now: Now| seen.lock().unwrap().push(now), usual: Some(15_700_000_000), first: AtomicU64::new(0), second: AtomicBool::new(false) };
        let tell = |done, total| {
            shown.event(FetchEvent { stage: FetchStage::Recovery, state: StageState::Running, item: None, done, total });
            seen.lock().unwrap().last().unwrap().amount.clone()
        };
        assert_eq!(tell(0, None), "");
        assert_eq!(tell(300_000_000, Some(850_000_000)), "0.3 of about 16.6 GB");
        shown.second.store(true, Ordering::SeqCst);
        assert_eq!(tell(0, None), "0.8 of about 16.6 GB");
        assert_eq!(tell(1_000_000_000, Some(16_000_000_000)), "1.9 of 16.9 GB");
        assert_eq!(tell(16_000_000_000, Some(16_000_000_000)), "16.9 of 16.9 GB");
    }

    #[test]
    fn a_missing_internet_is_said_and_the_bar_stays() {
        let seen = std::sync::Mutex::new(Vec::new());
        let shown = Shown { bar: Bar::new(&SHARE_WHOLE), show: |now: Now| seen.lock().unwrap().push(now), usual: Some(15_700_000_000), first: AtomicU64::new(0), second: AtomicBool::new(true) };
        for state in [StageState::Running, StageState::Waiting, StageState::Running, StageState::Failed] {
            shown.event(FetchEvent { stage: FetchStage::Recovery, state, item: None, done: 8_000_000_000, total: Some(16_000_000_000) });
        }
        let seen = seen.into_inner().unwrap();
        assert_eq!(seen.iter().map(|now| now.title.as_str()).collect::<Vec<_>>(), ["Downloading macOS from Apple", "Waiting for the internet", "Downloading macOS from Apple"]);
        assert!(seen[1].left.is_empty() && seen[1].can_stop && seen[1].amount == seen[0].amount && seen[1].part == seen[0].part && seen[1].detail.contains("by itself"), "{seen:?}");
    }

    #[test]
    fn the_notice_names_apple_the_size_and_the_licence() {
        let catalogue = crate::pc::catalogue().unwrap();
        for release in Release::PREFERRED {
            let new = notice(release, catalogue, None, None, false, false);
            let size = new.size.clone().unwrap();
            assert!(!new.here && new.body.contains(&size) && new.body.contains("Apple") && new.body.contains(release.name()), "{new:?}");
            assert!(new.licence.body.contains("only on Apple-branded computers") && new.agree.contains("download from Apple"));
            // An image that is here has its own size.
            let old = notice(release, catalogue, Some(500_000_001), None, false, false);
            assert!(old.here && old.size.as_deref() == Some("501 MB") && !old.body.contains("downloads the part"), "{old:?}");
        }
    }
}
