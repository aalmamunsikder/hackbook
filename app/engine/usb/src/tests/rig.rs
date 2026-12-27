//! A finished build, the two files from Apple, a clock that can be turned, and a computer
//! with some drives that must never be touched.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hackbook_build::{BuildFolder, BuildInfo, FinishedBuild, RealHost};
use hackbook_types::{BuildProfile, MacRelease, Sha256Hash, TreeEntry, TreeManifest};
use sha2::{Digest, Sha256};

use super::fake::*;
use crate::*;

pub fn hash(bytes: &[u8]) -> Sha256Hash {
    Sha256Hash(Sha256::digest(bytes).into())
}

/// The files of a small build.
pub fn startup_files(tag: &str) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("EFI/BOOT/BOOTx64.efi", format!("boot {tag}").into_bytes()),
        ("EFI/OC/Kexts/Lilu.kext/Contents/Info.plist", b"plist".to_vec()),
        ("EFI/OC/OpenCore.efi", format!("opencore {tag}").into_bytes()),
        ("EFI/OC/config.plist", format!("config {tag} MADEUPSERIAL").into_bytes()),
        ("Licences/OpenCore.txt", b"BSD".to_vec()),
        ("START HERE.html", format!("<!doctype html> erase drive {tag}").into_bytes()),
        ("com.apple.recovery.boot/.contentDetails", b"Install macOS Sequoia".to_vec()),
    ]
}

/// A build in a folder of its own, as `hackbook-build` leaves it.
pub struct Files {
    pub folder: TestFolder,
    pub build: FinishedBuild,
    pub recovery: Option<RecoveryFiles>,
}

pub static HOST: RealHost = RealHost;

impl Files {
    pub fn new() -> Self {
        Self::with(startup_files("one"), BuildProfile::Install)
    }

    pub fn with(files: Vec<(&str, Vec<u8>)>, profile: BuildProfile) -> Self {
        let folder = TestFolder::new();
        let at = folder.0.join("builds/2026-12-22-141500-1a2b3c4d");
        let mut entries = Vec::new();
        for (path, bytes) in &files {
            write(&at.join(path), bytes);
            entries.push(TreeEntry { path: path.parse().unwrap(), size: bytes.len() as u64, sha256: hash(bytes) });
        }
        let tree = TreeManifest::new(entries).unwrap();
        let info = BuildInfo {
            edited_from: None,
            format: 1,
            id: "00000000000000ab".into(),
            app_version: "0.1.0".into(),
            made_at: 1_797_000_000,
            profile,
            release: MacRelease::Sequoia,
            untested: false,
            opencore_version: "1.0.8".into(),
            components: BTreeMap::new(),
            catalogue_sequence: Some(1),
            tree_hash: hash(tree.hash_input().as_bytes()),
            tree,
        };
        write(&at.join(".hackbook-build"), format!("Hackbook made this folder. Build {}\n", info.id));
        write(&at.join("build-manifest.json"), serde_json::to_vec(&info).unwrap());
        // Larger than one piece.
        let image: Vec<u8> = (0..3_000_000_u32).map(|n| (n % 251) as u8).collect();
        let file = |name: &str, bytes: &[u8]| {
            let path = folder.0.join("recovery").join(name);
            write(&path, bytes);
            RecoveryFile { path, size: bytes.len() as u64, sha256: hash(bytes) }
        };
        let recovery = RecoveryFiles { image: file("BaseSystem.dmg", &image), list: file("BaseSystem.chunklist", b"list") };
        let recovery = (profile == BuildProfile::Install).then_some(recovery);
        Files { folder, build: FinishedBuild { folder: at, info }, recovery }
    }

    pub fn builds(&self) -> BuildFolder<'static> {
        BuildFolder::open(&HOST, &self.folder.0.join("builds")).unwrap()
    }

    /// What has to be on the stick, without the marker.
    pub fn expected(&self) -> BTreeMap<String, Vec<u8>> {
        let mut all: BTreeMap<String, Vec<u8>> = self
            .build
            .info
            .tree
            .entries()
            .iter()
            .map(|entry| (entry.path.to_string(), fs::read(self.build.folder.join(entry.path.as_str())).unwrap()))
            .collect();
        for file in self.recovery.iter().flat_map(|r| [&r.image, &r.list]) {
            let name = file.path.file_name().unwrap().to_str().unwrap();
            all.insert(format!("com.apple.recovery.boot/{name}"), fs::read(&file.path).unwrap());
        }
        all
    }
}

/// Every file below a folder with its content.
pub fn contents(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(at: &Path, root: &Path, all: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, root, all);
            } else {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap().to_owned();
                all.insert(name, fs::read(&path).unwrap());
            }
        }
    }
    let mut all = BTreeMap::new();
    walk(folder, folder, &mut all);
    all
}

#[derive(Clone, Default)]
pub struct Hands(pub Arc<Mutex<Moment>>);

impl Hands {
    pub fn pass(&self, time: Duration) {
        let mut now = self.0.lock().unwrap();
        now.awake += time;
        now.all += time;
    }

    pub fn sleep(&self, time: Duration) {
        self.0.lock().unwrap().all += time;
    }
}

impl Clock for Hands {
    fn now(&self) -> Moment {
        *self.0.lock().unwrap()
    }
}

/// The computer, and the screen that asks for a stick.
pub struct Rig {
    pub sticks: Sticks,
    pub clock: Hands,
    pub fake: Fake,
}

/// Drives that every test computer has and that must never be named in a changing call.
pub fn other_drives() -> Vec<Spec> {
    let system = Vol { kind: "ext4", ..fat(&["etc/os-release"]) };
    vec![
        // The system disk: UDisks2 knows it, and so does the kernel.
        Spec { bus: "", removable: false, size: 512_110_190_592, serial: "S1", vols: vec![system], ..stick("sda", vec![]) },
        // A USB SSD with a backup, connected all the time.
        Spec { removable: false, size: 1_000_204_886_016, serial: "S3", ..stick("sdc", vec![fat(&["Backup/a"])]) },
        // Another stick with files. The person did not choose it.
        Spec { serial: "S4", ..stick("sdd", vec![fat(&["Photos/b.jpg"])]) },
    ]
}

impl Rig {
    /// The screen is open, and then the stick is plugged in as `sdb`.
    pub fn new(spec: Spec) -> Self {
        let fake = Fake::new();
        for drive in other_drives() {
            fake.plug(drive);
        }
        fake.world().set(&block("sda"), BLOCK, "HintSystem", true.into());
        let rig = Self::open(fake);
        rig.fake.plug(spec);
        rig
    }

    pub fn open(fake: Fake) -> Self {
        let clock = Hands::default();
        clock.pass(Duration::from_secs(1000));
        let sticks = Sticks::with_clock(Box::new(fake.drives()), 4_000_000, Allowed::Sticks, Box::new(clock.clone())).unwrap();
        Rig { sticks, clock, fake }
    }

    /// The only stick that may be used.
    pub fn id(&self) -> String {
        let list = self.sticks.list().unwrap();
        let mut good = list.sticks.iter().filter(|stick| stick.verdict == Verdict::Eligible);
        let id = good.next().expect("no stick").id.clone();
        assert!(good.next().is_none());
        id
    }

    pub fn confirm(&self) -> Confirmed {
        let id = self.id();
        self.sticks.look(&id).unwrap();
        self.sticks.confirm(&id, Choice::Erase { saved: true, typed: "ERASE" }).unwrap()
    }

    pub fn make(&self, files: &Files) -> Result<Made, UsbError> {
        self.make_with(files, &Stop::default(), &|_| {})
    }

    pub fn make_with(&self, files: &Files, stop: &Stop, listener: &dyn Fn(&StickEvent)) -> Result<Made, UsbError> {
        let builds = files.builds();
        let load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap();
        self.sticks.make(self.confirm(), &load, stop, listener)
    }

    /// Every changing call named the stick, its volumes or its drive, and never allowed a
    /// question for a password, except for the second partition.
    pub fn only_touched(&self, drive: &str) {
        let world = self.fake.world();
        for call in &world.calls {
            let ours = call.object.starts_with(block("sdb").as_str()) || call.object == drive;
            assert!(ours, "{call:?}");
            assert!(!call.may_ask && (call.member == "OpenDevice" || call.sent.contains("auth.no_user_interaction")), "{call:?}");
        }
    }
}

pub fn sdb_drive() -> String {
    drive_path(&stick("sdb", vec![])).to_string()
}

pub fn path(text: &str) -> PathBuf {
    text.into()
}

/// An end without anything to tell, with these files on the stick.
pub fn steady(what: MadeWhat, files: &Files) -> Made {
    Made {
        what,
        build_id: files.build.info.id.clone(),
        release: files.build.info.release,
        whole: false,
        released: true,
        gone: false,
        unsteady: false,
        kept_old: None,
        aside: None,
        incomplete: false,
    }
}
