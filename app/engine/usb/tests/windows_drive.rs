//! A whole drive on a real Windows: erase, write, read back, replace the startup files, and everything that has to be
//! refused before. The drive is a disk in a file, so this needs administrator rights, and it only runs where
//! `HACKBOOK_TEST_DISK` names a folder for that file:
//!
//! `HACKBOOK_TEST_DISK=C:\somewhere cargo test -p hackbook-usb --test windows_drive`
//!
//! It never names a disk by its number, and gives everything away again at the end.

fn main() {
    if hackbook_usb::run_writer_if_asked() {
        return;
    }
    #[cfg(any(windows, hackbook_check_windows))]
    match std::env::var_os("HACKBOOK_TEST_DISK") {
        Some(folder) => on_windows::everything(std::path::Path::new(&folder)),
        None => println!("skipped: HACKBOOK_TEST_DISK is not set"),
    }
    #[cfg(not(any(windows, hackbook_check_windows)))]
    println!("skipped: only for Windows");
}

#[cfg(any(windows, hackbook_check_windows))]
mod on_windows {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    use hackbook_build::{BuildFolder, BuildInfo, FinishedBuild, RealHost};
    use hackbook_types::{BuildProfile, MacRelease, Sha256Hash, TreeEntry, TreeManifest};
    use hackbook_usb::*;
    use sha2::{Digest, Sha256};

    fn hash(bytes: &[u8]) -> Sha256Hash {
        Sha256Hash(Sha256::digest(bytes).into())
    }

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn startup_files(tag: &str) -> Vec<(&'static str, Vec<u8>)> {
        vec![
            ("EFI/BOOT/BOOTx64.efi", format!("boot {tag}").into_bytes()),
            ("EFI/OC/Kexts/Lilu.kext/Contents/Info.plist", b"plist".to_vec()),
            ("EFI/OC/OpenCore.efi", format!("opencore {tag}").into_bytes()),
            ("EFI/OC/config.plist", format!("config {tag}").into_bytes()),
            ("START HERE.html", format!("<!doctype html> {tag}").into_bytes()),
            ("com.apple.recovery.boot/.contentDetails", b"Install macOS Sequoia".to_vec()),
        ]
    }

    /// A build as `hackbook-build` leaves it.
    fn build(builds: &Path, id: u8, files: &[(&str, Vec<u8>)]) -> FinishedBuild {
        let folder = builds.join(format!("2026-12-22-14150{id}-1a2b3c4d"));
        let entry = |(path, bytes): &(&str, Vec<u8>)| {
            write(&folder.join(path), bytes);
            TreeEntry { path: path.parse().unwrap(), size: bytes.len() as u64, sha256: hash(bytes) }
        };
        let tree = TreeManifest::new(files.iter().map(entry).collect()).unwrap();
        let info = BuildInfo {
            edited_from: None,
            format: 1,
            id: format!("00000000000000a{id}"),
            app_version: "0.1.0".into(),
            made_at: 1_797_000_000 + u64::from(id),
            profile: BuildProfile::Install,
            release: MacRelease::Sequoia,
            untested: false,
            opencore_version: "1.0.8".into(),
            components: BTreeMap::new(),
            catalogue_sequence: Some(1),
            tree_hash: hash(tree.hash_input().as_bytes()),
            tree,
        };
        write(&folder.join(".hackbook-build"), format!("Hackbook made this folder. Build {}\n", info.id).as_bytes());
        write(&folder.join("build-manifest.json"), &serde_json::to_vec(&info).unwrap());
        FinishedBuild { folder, info }
    }

    fn run(program: &str, arguments: &[&str]) -> (bool, String) {
        let said = Command::new(program).args(arguments).output().unwrap();
        (said.status.success(), String::from_utf8_lossy(&said.stdout).into_owned())
    }

    /// The disk in a file. Taken away again in any case.
    struct Image(PathBuf);

    impl Image {
        fn script(&self, lines: &str) -> (bool, String) {
            let script = self.0.with_extension("txt");
            fs::write(&script, format!("select vdisk file=\"{}\"\r\n{lines}\r\n", self.0.display())).unwrap();
            run("diskpart", &["/s", script.to_str().unwrap()])
        }

        /// 8 GB with an NTFS volume, as Windows makes it for a new drive.
        fn attach(folder: &Path) -> Self {
            let image = Image(folder.join("hackbook-test.vhdx"));
            let script = image.0.with_extension("txt");
            fs::write(&script, format!("create vdisk file=\"{}\" maximum=8192 type=expandable\r\n", image.0.display())).unwrap();
            let (done, text) = run("diskpart", &["/s", script.to_str().unwrap()]);
            assert!(done, "{text}");
            let (done, text) = image.script("attach vdisk\r\ncreate partition primary\r\nformat fs=ntfs quick label=OLD\r\nassign");
            assert!(done, "{text}");
            image
        }
    }

    impl Drop for Image {
        fn drop(&mut self) {
            let (done, text) = self.script("detach vdisk");
            if !done {
                println!("the disk is still there: {text}");
            }
            let _ = fs::remove_file(&self.0);
        }
    }

    /// The letter of the only volume with this name.
    fn letter(label: &str) -> PathBuf {
        let start = Instant::now();
        loop {
            let ask = format!("(Get-Volume -FileSystemLabel {label} -ErrorAction SilentlyContinue).DriveLetter");
            let (_, text) = run("powershell", &["-NoProfile", "-Command", &ask]);
            if let [letter] = text.trim().as_bytes() {
                return PathBuf::from(format!("{}:\\", char::from(*letter)));
            }
            assert!(start.elapsed() < Duration::from_secs(60), "no volume {label}: {text:?}");
        }
    }

    fn the_drive(sticks: &Sticks) -> Option<StickView> {
        let list = sticks.list().unwrap();
        assert!(list.sticks.len() < 2, "{list:?}");
        list.sticks.into_iter().next()
    }

    fn wait_for(sticks: &Sticks, limit: u64, is_it: impl Fn(&StickView) -> bool) -> StickView {
        let start = Instant::now();
        loop {
            match the_drive(sticks) {
                Some(stick) if is_it(&stick) => return stick,
                other => assert!(start.elapsed() < Duration::from_secs(limit), "{other:?}"),
            }
            sticks.wait_for_change(Duration::from_millis(500));
        }
    }

    pub fn everything(folder: &Path) {
        let folder = folder.join("hackbook-drive-test");
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let folder = PathBuf::from(folder.canonicalize().unwrap().to_str().unwrap().trim_start_matches(r"\\?\"));
        let (one, two) = (startup_files("one"), startup_files("two"));
        let (first, second) = (build(&folder.join("builds"), 1, &one), build(&folder.join("builds"), 2, &two));
        // Several times what may wait in the memory of the system.
        let image: Vec<u8> = (0..90_000_000_u32).map(|n| (n % 251) as u8).collect();
        let file = |name: &str, bytes: &[u8]| {
            let path = folder.join("recovery").join(name);
            write(&path, bytes);
            RecoveryFile { path, size: bytes.len() as u64, sha256: hash(bytes) }
        };
        let recovery = RecoveryFiles { image: file("BaseSystem.dmg", &image), list: file("BaseSystem.chunklist", b"list") };
        static HOST: RealHost = RealHost;
        let builds = BuildFolder::open(&HOST, &folder.join("builds")).unwrap();
        // The whole installer goes on a second partition.
        let package = folder.join("InstallAssistant.pkg");
        write(&package, &hackbook_offline::made_up::package("Install macOS Sequoia.app", &image));
        let installer = hackbook_offline::Installer::read(&package, 1_798_000_000).unwrap();
        let load = Load::new(&builds, &first, Some(&recovery)).unwrap().with_installer(&installer).unwrap();
        let new_load = Load::new(&builds, &second, Some(&recovery)).unwrap();

        let real = drives_of_this_computer(std::slice::from_ref(&folder)).unwrap();
        let now = Sticks::open(real, load.needed(), Allowed::ExternalToo).unwrap().list().unwrap();
        println!("the drives of this computer: {} offered, {} hidden: {:?}", now.sticks.len(), now.hidden_count(), now.hidden);
        assert!(now.hidden_count() > 0, "Windows runs from somewhere");

        let open = |ours: &[PathBuf]| Sticks::open(drives_with_images(ours), load.needed(), Allowed::ExternalToo).unwrap();
        let sticks = open(&[]);
        assert!(the_drive(&sticks).is_none(), "something else is offered");
        let disk = Image::attach(&folder);
        let old = letter("OLD");
        write(&old.join("Photos/a.jpg"), b"a photo");

        // Only a drive that came while the page was open, and never one with our own files.
        assert_eq!(the_drive(&open(&[])).unwrap().verdict, Verdict::NeedsReplug);
        assert!(the_drive(&open(&[old.join("builds")])).is_none(), "it holds our own files");

        let stick = wait_for(&sticks, 60, |stick| stick.verdict == Verdict::Eligible && !stick.volumes.is_empty());
        println!("found: {} with {} volumes", stick.size, stick.volumes.len());
        assert!(stick.external);
        let looked = sticks.look(&stick.id).unwrap();
        assert_eq!(looked.contents, Some(Contents::HasFiles));
        assert!(looked.volumes.iter().any(|volume| volume.label == "OLD" && volume.inside.as_ref().is_some_and(|i| i.names == ["Photos"])));
        assert!(sticks.confirm(&stick.id, Choice::Erase { saved: true, typed: "yes" }).is_err());
        let yes = || {
            sticks.look(&stick.id).unwrap();
            sticks.confirm(&stick.id, Choice::Erase { saved: true, typed: ERASE_WORD }).unwrap()
        };
        let step = |event: &StickEvent| if event.state != StepState::Running { println!("  {event:?}") };

        // Somebody has a file open: nothing is changed.
        let held = fs::File::open(old.join("Photos/a.jpg")).unwrap();
        let failed = sticks.make(yes(), &load, &Stop::default(), &step).unwrap_err();
        assert_eq!((failed.problem, failed.state), (Problem::Busy, StickState::NothingChanged));
        drop(held);
        assert_eq!(fs::read(old.join("Photos/a.jpg")).unwrap(), b"a photo", "still there, and open again");

        // The person agreed to something else.
        let agreed = yes();
        write(&old.join("Photos/b.jpg"), b"new");
        let failed = sticks.make(agreed, &load, &Stop::default(), &step).unwrap_err();
        assert_eq!((failed.problem, failed.state), (Problem::NewFiles, StickState::NothingChanged));

        let start = Instant::now();
        let made = sticks.make(yes(), &load, &Stop::default(), &step).unwrap_or_else(|error| panic!("{error:?} at {:?}", sticks.where_it_stopped()));
        println!("made in {:?}: {made:?}", start.elapsed());
        assert_eq!(made.what, MadeWhat::NewStick);
        let new = letter("MACSETUP");
        let same = |files: &[(&str, Vec<u8>)]| {
            for (path, bytes) in files {
                assert_eq!(&fs::read(new.join(path)).unwrap(), bytes, "{path}");
            }
            assert!(fs::read(new.join("com.apple.recovery.boot/BaseSystem.dmg")).unwrap() == image);
        };
        same(&one);
        let (fine, text) = run("chkdsk", &[&new.to_str().unwrap()[..2]]);
        println!("{text}");
        assert!(fine, "Windows finds a mistake in our file system");

        let stick = wait_for(&sticks, 30, |stick| stick.verdict == Verdict::Eligible && stick.volumes.len() == 2);
        let looked = sticks.look(&stick.id).unwrap();
        assert!(looked.whole);
        let ask = "Get-Partition | Where-Object GptType -eq '{48465300-0000-11aa-aa11-00306543ecac}' | ForEach-Object { \"$($_.Size) [$([int]$_.DriveLetter)]\" }";
        let (_, second) = run("powershell", &["-NoProfile", "-Command", ask]);
        assert_eq!(second.trim(), format!("{} [0]", installer.size()), "the second partition has the wrong size or a letter");
        assert_eq!((looked.contents, looked.made_for), (Some(Contents::MadeByUs), Some(MacRelease::Sequoia)));
        let agreed = sticks.confirm(&stick.id, Choice::Update).unwrap();
        let made = sticks.update(agreed, &new_load, &Stop::default(), &step).unwrap();
        assert_eq!(made.what, MadeWhat::Updated);
        letter("MACSETUP");
        same(&two);

        // A drive that was given up half way, or that Windows has prepared: a table with nothing in it but the partition that
        // Windows makes by itself. It can be chosen, and it ends as a good one.
        let (done, text) = disk.script("clean\r\nconvert gpt\r\nlist partition");
        println!("{text}");
        assert!(done, "{text}");
        let stick = wait_for(&sticks, 60, |stick| stick.verdict == Verdict::Eligible && stick.volumes.is_empty());
        sticks.look(&stick.id).unwrap();
        let agreed = sticks.confirm(&stick.id, Choice::Erase { saved: true, typed: ERASE_WORD }).unwrap();
        let made = sticks.make(agreed, &load, &Stop::default(), &step);
        assert_eq!(made.map(|made| made.what), Ok(MadeWhat::NewStick), "{:?}", sticks.where_it_stopped());
        let new = letter("MACSETUP");
        assert_eq!(fs::read(new.join("EFI/OC/OpenCore.efi")).unwrap(), b"opencore one");
        let stick = wait_for(&sticks, 30, |stick| stick.verdict == Verdict::Eligible && stick.volumes.len() == 2);

        // Taken out in the middle.
        sticks.look(&stick.id).unwrap();
        let agreed = sticks.confirm(&stick.id, Choice::Erase { saved: true, typed: ERASE_WORD }).unwrap();
        let out = std::sync::Once::new();
        let failed = sticks.make(agreed, &load, &Stop::default(), &|event| {
            step(event);
            if event.step == Step::CopyMacos {
                out.call_once(|| println!("taken out: {}", disk.script("detach vdisk").0));
            }
        });
        let failed = failed.unwrap_err();
        assert_eq!((failed.problem, failed.state), (Problem::Removed, StickState::PartlyWritten));
        assert!(the_drive(&sticks).is_none());
        drop(disk);
        fs::remove_dir_all(&folder).unwrap();
        println!("everything is fine");
    }
}
