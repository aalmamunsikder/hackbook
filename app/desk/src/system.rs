//! The parts of this computer that a stick needs: the finished files, macOS from Apple and the
//! drives. Test builds can swap Apple and the drives for folders.

use crate::real::{host, open_cache, Space, TURN};
use hackbook_build::{BuildFolder, FinishedBuild, RealHost};
use hackbook_core::advice::Advice;
#[cfg(debug_assertions)]
use hackbook_core::macos::made_up::FolderApple;
use hackbook_core::make::{Failure, FailureKind};
use hackbook_core::{advice, pc, pc::Pc, stick, versions::Release};
use hackbook_fetch::recovery::{AppleEfiKey, FullFetcher, OsRandom, RecoveryFetcher};
use hackbook_fetch::{SystemClock, UreqHttp};
use hackbook_host::{drive_mark, Folders, IdentityStore, PcKey};
use hackbook_usb::{drives_of_this_computer, Drives};
#[cfg(debug_assertions)]
use std::path::PathBuf;
use std::sync::PoisonError;

pub struct System {
    pub folders: Folders,
    /// A folder that plays Apple.
    #[cfg(debug_assertions)]
    pub apple: Option<(PathBuf, std::time::Duration)>,
    /// The description of sticks that are folders: see `hackbook_usb::folder_stick`.
    #[cfg(debug_assertions)]
    pub sticks: Option<PathBuf>,
    /// The PC is made up, so the real drives of this computer are none of its business.
    #[cfg(debug_assertions)]
    pub made_up_pc: bool,
}

/// The finished files for one PC, macOS and drive.
pub struct Ready {
    pub build: FinishedBuild,
    pub advice: Advice,
}

impl System {
    pub fn of_this_computer() -> Result<System, Failure> {
        #[cfg(debug_assertions)]
        let folder = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        #[cfg(debug_assertions)]
        let pause = std::env::var("HACKBOOK_APPLE_PAUSE").ok().and_then(|millis| millis.parse().ok()).unwrap_or(0);
        Ok(System {
            folders: Folders::of_this_user().map_err(|e| host(e.user_error()))?,
            #[cfg(debug_assertions)]
            apple: folder("HACKBOOK_APPLE").map(|folder| (folder, std::time::Duration::from_millis(pause))),
            #[cfg(debug_assertions)]
            sticks: folder("HACKBOOK_STICKS"),
            #[cfg(debug_assertions)]
            made_up_pc: crate::root() != std::path::Path::new("/"),
        })
    }

    /// Works with Apple's servers and the downloads. Only one job at a time can have them.
    pub fn with_apple<T>(&self, work: impl FnOnce(&RecoveryFetcher<'_>) -> Result<T, Failure>) -> Result<T, Failure> {
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let (catalogue, cache) = open_cache(&self.folders)?;
        let clock = SystemClock::default();
        #[cfg(debug_assertions)]
        if let Some((folder, pause)) = &self.apple {
            let apple = FolderApple::new(folder, *pause);
            return work(&RecoveryFetcher { catalogue, cache: &cache, http: &apple, clock: &clock, space: &Space, random: &OsRandom, key: &apple });
        }
        let http: UreqHttp = crate::real::http()?;
        work(&RecoveryFetcher { catalogue, cache: &cache, http: &http, clock: &clock, space: &Space, random: &OsRandom, key: &AppleEfiKey })
    }

    /// The sizes of macOS on this PC: the part that starts the installation, and all of it. `None` also while a job has
    /// the downloads.
    pub fn macos_here(&self, release: Release) -> (Option<u64>, Option<u64>) {
        self.look_for_macos(release).unwrap_or_default()
    }

    fn look_for_macos(&self, release: Release) -> Option<(Option<u64>, Option<u64>)> {
        let _turn = TURN.try_lock().ok()?;
        let (catalogue, cache) = open_cache(&self.folders).ok()?;
        let clock = SystemClock::default();
        let http = crate::real::http().ok()?;
        // Asks nobody. It only looks into the folder.
        let small = RecoveryFetcher { catalogue, cache: &cache, http: &http, clock: &clock, space: &Space, random: &OsRandom, key: &AppleEfiKey }.here(pc::mac(release));
        let whole = FullFetcher { cache: &cache, http: &http, clock: &clock, space: &Space }.here(pc::mac(release));
        Some((small, whole.map(|(_, size)| size)))
    }

    /// A drive that holds one of our own folders is never offered.
    pub fn drives(&self) -> Result<Box<dyn Drives>, Failure> {
        #[cfg(debug_assertions)]
        if let Some(description) = &self.sticks {
            return Ok(Box::new(hackbook_usb::folder_stick::FolderSticks::new(description)));
        }
        #[cfg(debug_assertions)]
        if self.made_up_pc {
            return Err(stick::failure(hackbook_usb::Problem::NoService.into()));
        }
        let Folders { builds, downloads, identities, backups, temporary } = self.folders.clone();
        drives_of_this_computer(&[builds, downloads, identities, backups, temporary]).map_err(stick::failure)
    }

    /// The last finished files for this PC, macOS and drive, also from before a restart. Every
    /// file is read and compared.
    pub fn ready(&self, pc: &Pc, release: Release, drive: &str) -> Result<Ready, Failure> {
        let again = |title: &str, body: &str| Err(Failure::new(FailureKind::NoFiles, title, format!("{body} Nothing on this PC was changed.")));
        // A report can come from another PC of the same kind.
        if pc.opened {
            return again("Go on with that PC", "This report comes from another PC. Open Hackbook there to make the files and the stick.");
        }
        let find = || {
            let store = IdentityStore::open(&self.folders.identities).ok()?;
            let builds = BuildFolder::open(&RealHost, &self.folders.builds).ok()?;
            store.last_files_of::<Advice>(&PcKey::of(&pc.detection.profile).ok()?, pc::mac(release), &builds)
        };
        let Some((build, last)) = find() else {
            return again("The startup files are not there any more", "They were moved, deleted or changed. Make them again.");
        };
        let mine = pc.detection.profile.drives.iter().find(|d| d.key.as_str() == drive);
        if mine.map(drive_mark) != Some(last.drive) {
            return again("The startup files are for another drive", "They were made for a different drive in this PC. Make them again for the drive that you have chosen.");
        }
        Ok(Ready { build, advice: Advice { next: advice::next(pc, release), ..last.advice } })
    }
}
