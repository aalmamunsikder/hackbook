//! macOS from Apple: what the person reads before the download, and the download itself, in the
//! same way as OpenCore's own tool `macrecovery`. Everything about it is in this file, so that it
//! can be taken out without touching the rest (07, rule L4).

use crate::make::{megabytes, Failure, FailureKind, Now};
use crate::pc::{mac, Question};
use crate::progress::Bar;
use crate::versions::Release;
use crate::words::says;
use hackbook_fetch::recovery::{other_image, texts, LicenceNoticeAccepted, RecoveryFetcher, VerifiedRecovery};
use hackbook_fetch::{Cancel, Catalogue, FetchEvent, FetchStage, Progress, StageState};
use serde::Serialize;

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
}

/// `here` is the size of an image on this PC: see [`RecoveryFetcher::here`].
pub fn notice(release: Release, catalogue: &Catalogue, here: Option<u64>) -> Notice {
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
    Notice {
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

/// Turns the events of the download into the picture on the page.
struct Shown<F> {
    bar: Bar,
    show: F,
}

impl<F: Fn(Now) + Sync> Progress for Shown<F> {
    fn event(&self, event: FetchEvent) {
        if event.state != StageState::Running {
            return;
        }
        let (task, key) = match (event.stage, event.total) {
            (FetchStage::Recovery, None) => (1, texts::STEP_ASK),
            (FetchStage::Recovery, Some(_)) => (1, texts::STEP_DOWNLOAD),
            _ => (0, texts::STEP_CHECK),
        };
        let words = says(&hackbook_types::Message::info(key));
        let known = event.total.filter(|total| *total > 0);
        let inside = known.map_or(0.0, |total| event.done as f64 / total as f64);
        let (task, part) = self.bar.at(task, inside);
        (self.show)(Now {
            task,
            part,
            title: words.title,
            detail: words.body,
            amount: known.map_or_else(String::new, |total| format!("{} of {} MB", megabytes(event.done), megabytes(total))),
            left: known.map_or_else(String::new, |total| self.bar.left(key, event.done, total)),
            can_stop: true,
            about: None,
        });
    }
}

/// macOS on this PC, checked from start to end.
#[derive(Debug)]
pub struct Macos {
    pub files: VerifiedRecovery,
    /// Apple has another image than the one that we know.
    pub note: Option<Question>,
}

/// Takes macOS from this PC, or downloads it from Apple if the person has `agreed`. Without that,
/// Apple is not even asked.
pub fn get(release: Release, fetcher: &RecoveryFetcher<'_>, agreed: Option<LicenceNoticeAccepted>, show: impl Fn(Now) + Sync, cancel: &Cancel) -> Result<Macos, Failure> {
    let shown = Shown { bar: Bar::new(&SHARE), show };
    let found = match agreed {
        Some(yes) => fetcher.fetch(mac(release), yes, &shown, cancel).map(Some),
        None => fetcher.cached(mac(release), &shown, cancel),
    };
    let files = found.map_err(|error| Failure::known(&error.user_error()))?.ok_or_else(|| {
        Failure::new(FailureKind::NotAgreed, "macOS is not on this PC yet", "Hackbook downloads it from Apple once you have read the notice about Apple's licence. Nothing was downloaded.")
    })?;
    let note = (!files.is_known).then(|| says(&other_image(mac(release))));
    Ok(Macos { files, note })
}

/// An Apple that is only a folder, for tests and for people who work on the app without a
/// network. It is not in release builds.
#[cfg(debug_assertions)]
pub mod made_up {
    use hackbook_fetch::recovery::AppleKey;
    use hackbook_fetch::{Headers, Http, Method, Reply, Request, SendError};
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

    impl FolderApple {
        pub fn new(folder: impl Into<PathBuf>, pause: Duration) -> Self {
            FolderApple { folder: folder.into(), pause }
        }

        fn image(&self) -> Result<Vec<u8>, SendError> {
            fs::read(self.folder.join("BaseSystem.dmg")).map_err(|_| SendError::Offline)
        }

        fn list(image: &[u8]) -> Vec<u8> {
            let chunks: Vec<&[u8]> = image.chunks(PIECE).collect();
            let mut list = b"CNKL".to_vec();
            list.extend(36_u32.to_le_bytes());
            list.extend([1, 1, 1, 0]);
            list.extend([chunks.len() as u64, 36, 36 + 36 * chunks.len() as u64].iter().flat_map(|n| n.to_le_bytes()));
            for chunk in chunks {
                list.extend((chunk.len() as u32).to_le_bytes());
                list.extend(Sha256::digest(chunk));
            }
            list.extend([0; 256]);
            list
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
                (Method::Get, url) if url.ends_with("BaseSystem.chunklist") => Self::list(&self.image()?),
                (Method::Get, url) if url.ends_with("BaseSystem.dmg") => {
                    pause = self.pause;
                    let image = self.image()?;
                    let from = request.headers.iter().find(|(name, _)| *name == "Range");
                    let from = from.and_then(|(_, range)| range.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok()).filter(|from| *from < image.len());
                    if let Some(from) = from {
                        status = 206;
                        headers.push(("content-range".into(), format!("bytes {from}-{}/{}", image.len() - 1, image.len())));
                    }
                    image[from.unwrap_or(0)..].to_vec()
                }
                _ => return Err(SendError::Offline),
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
    fn the_notice_names_apple_the_size_and_the_licence() {
        let catalogue = crate::pc::catalogue().unwrap();
        for release in Release::PREFERRED {
            let new = notice(release, catalogue, None);
            let size = new.size.clone().unwrap();
            assert!(!new.here && new.body.contains(&size) && new.body.contains("Apple") && new.body.contains(release.name()), "{new:?}");
            assert!(new.licence.body.contains("only on Apple-branded computers") && new.agree.contains("download from Apple"));
            // An image that is here has its own size.
            let old = notice(release, catalogue, Some(500_000_001));
            assert!(old.here && old.size.as_deref() == Some("501 MB") && !old.body.contains("downloads the part"), "{old:?}");
        }
    }
}
