//! `Start without the stick.command` with made-up tools of macOS. Nobody has a Mac here, so this only tells that the
//! program decides and copies as it should, and not that macOS answers like this.
#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

const PROGRAM: &str = include_str!("../src/without_stick.sh");

/// Every answer is a file with lines like `Key=value`.
const DISKUTIL: &str = r#"echo "$*" >> "$ROOT/calls"
case "$1 $2" in
  "info -plist") name=$3; [ "$3" = / ] && name=root; [ "$3" = "$ROOT/stick" ] && name=stick; cat "$ROOT/say/$name" ;;
  "apfs list") cat "$ROOT/say/apfs" ;;
  "list -plist") cat "$ROOT/say/list-$3" ;;
  "mount disk0s1") [ -d "$ROOT/esp" ] || exit 1; echo "MountPoint=$ROOT/esp" >> "$ROOT/say/$2" ;;
  "mount "*) [ -d "$ROOT/$2" ] || exit 1; echo "MountPoint=$ROOT/$2" >> "$ROOT/say/$2" ;;
  "unmount "*) ;;
esac"#;

struct Mac {
    root: PathBuf,
}

impl Drop for Mac {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn write(path: &Path, text: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Text as programs for a PC have it.
fn wide(text: &str) -> Vec<u8> {
    [b"MZ\x90\x00\xff".to_vec(), text.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat()
}

/// Every file with its content.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(top: &Path, at: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(top, &path, found);
            } else {
                found.insert(path.strip_prefix(top).unwrap().to_str().unwrap().into(), fs::read(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(folder, folder, &mut found);
    found
}

impl Mac {
    /// macOS is on `disk0s2` with APFS, and the stick is `disk4`.
    fn new() -> Mac {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!("hackbook-mac-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
        let mac = Mac { root };
        let program = PROGRAM.replace("PATH=/usr/bin:/bin:/usr/sbin:/sbin\n", "").replace("PLIST=/usr/libexec/PlistBuddy", "PLIST=PlistBuddy");
        assert!(program.len() < PROGRAM.len());
        write(&mac.root.join("stick/Start without the stick.command"), program);
        for (tool, does) in [
            ("uname", "echo Darwin"),
            ("id", "[ -f \"$ROOT/is-root\" ] && echo 0 || echo 501"),
            ("sudo", "[ -f \"$ROOT/no-password\" ] && exit 1; touch \"$ROOT/is-root\"; exec \"$@\""),
            ("PlistBuddy", "case $2 in Set*) key=${2#Set :}; sed -i \"s|^${key% *}=.*|${key% *}=${key##* }|\" \"$3\"; exit;; esac; key=${2#Print :}; line=$(grep -F \"$key=\" \"$3\" | grep \"^$key=\" | tail -n 1); [ -n \"$line\" ] || exit 1; echo \"${line#*=}\""),
            ("plutil", "[ ! -f \"$ROOT/bad-settings\" ]"),
            ("cp", "shift; exec /usr/bin/cp -R \"$@\""),
            ("diskutil", DISKUTIL),
        ] {
            let at = mac.root.join("bin").join(tool);
            write(&at, format!("#!/bin/sh\n{does}\n"));
            fs::set_permissions(&at, fs::Permissions::from_mode(0o755)).unwrap();
        }
        mac.says("root", "FilesystemType=apfs\nParentWholeDisk=disk2\nDeviceIdentifier=disk2s1s1\n");
        mac.says("apfs", "Containers:0:ContainerReference=disk1\nContainers:0:PhysicalStores:0:DeviceIdentifier=disk9s2\nContainers:1:ContainerReference=disk2\nContainers:1:PhysicalStores:0:DeviceIdentifier=disk0s2\n");
        mac.says("disk0s2", "ParentWholeDisk=disk0\n");
        mac.says("stick", "ParentWholeDisk=disk4\n");
        mac.says("disk0", "MediaName=EXAMPLE SSD 500\n");
        mac.says("disk0s1", "FilesystemType=msdos\n");
        mac.says("list-disk0", "AllDisksAndPartitions:0:Partitions:0:DeviceIdentifier=disk0s1\nAllDisksAndPartitions:0:Partitions:0:Content=EFI\nAllDisksAndPartitions:0:Partitions:1:DeviceIdentifier=disk0s2\nAllDisksAndPartitions:0:Partitions:1:Content=Apple_APFS\n");
        fs::create_dir_all(mac.root.join("esp")).unwrap();
        mac.stick("one");
        mac
    }

    fn says(&self, name: &str, text: &str) {
        write(&self.root.join("say").join(name), text);
    }

    fn stick(&self, tag: &str) {
        let _ = fs::remove_dir_all(self.root.join("stick/EFI"));
        for file in ["OC/OpenCore.efi", "OC/config.plist", "OC/Kexts/Lilu.kext/Contents/Info.plist", "BOOT/BOOTx64.efi"] {
            write(&self.root.join("stick/EFI").join(file), format!("{file} {tag}"));
        }
        write(&self.root.join("stick/EFI/BOOT/BOOTx64.efi"), [wide("\\EFI\\OC\\OpenCore.efi"), tag.into()].concat());
        write(&self.root.join("stick/EFI/OC").join(format!("only {tag}.efi")), tag);
    }

    /// Opens the file with a double click. Gives whether it ended well, and its words.
    fn open(&self, answer: &str) -> (bool, String) {
        let _ = fs::remove_file(self.root.join("is-root"));
        let path = format!("{}:/usr/bin:/bin", self.root.join("bin").display());
        // The shell of macOS is an old bash, and the one here can be another. `HACKBOOK_TEST_SHELL=/bin/bash` tries that one.
        let shell = std::env::var("HACKBOOK_TEST_SHELL").unwrap_or("/bin/sh".into());
        let mut child = Command::new(shell)
            .arg(self.root.join("stick/Start without the stick.command"))
            .env_clear()
            .envs([("PATH", path.as_str()), ("ROOT", self.root.to_str().unwrap())])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(answer.as_bytes());
        let end = child.wait_with_output().unwrap();
        (end.status.success(), String::from_utf8(end.stdout).unwrap() + &String::from_utf8(end.stderr).unwrap())
    }

    fn stick_start(&self) -> Vec<u8> {
        fs::read(self.root.join("stick/EFI/BOOT/BOOTx64.efi")).unwrap()
    }

    fn drive(&self) -> BTreeMap<String, Vec<u8>> {
        files(&self.root.join("esp"))
    }

    /// Exactly the files of the stick, and the mark.
    fn is_copied(&self) -> bool {
        let mut drive = files(&self.root.join("esp/EFI"));
        drive.remove("hackbook.txt").is_some() && drive == files(&self.root.join("stick/EFI"))
    }
}

#[test]
fn the_startup_files_are_copied_and_replaced_later() {
    let mac = Mac::new();
    write(&mac.root.join("esp/EFI/APPLE/EXTENSIONS/Firmware.scap"), "Apple");
    let (good, words) = mac.open("yes\n");
    assert!(good && words.contains("\n\nDone.") && !words.contains("\n ") && words.contains("EXAMPLE SSD 500") && words.contains("asks for your password"), "{words}");
    assert_eq!(mac.drive()["EFI/APPLE/EXTENSIONS/Firmware.scap"], b"Apple");
    fs::remove_dir_all(mac.root.join("esp/EFI/APPLE")).unwrap();
    assert!(mac.is_copied(), "{:?}", mac.drive().keys());
    assert!(fs::read_to_string(mac.root.join("calls")).unwrap().ends_with("unmount disk0s1\n"));

    // After a change in Hackbook. Nothing of the old files is left.
    mac.stick("two");
    let (good, words) = mac.open("yes\n");
    assert!(good && mac.is_copied(), "{words}");
    // The start area was open already, so it stays open.
    assert_eq!(fs::read_to_string(mac.root.join("calls")).unwrap().matches("unmount").count(), 1);
}

/// The PC went off while the files were copied, or while the new ones took their place.
#[test]
fn what_a_broken_copy_has_left_is_no_problem() {
    let mac = Mac::new();
    assert!(mac.open("yes\n").0);
    let old = files(&mac.root.join("esp/EFI/OC"));
    fs::rename(mac.root.join("esp/EFI/OC"), mac.root.join("esp/EFI/OC.old")).unwrap();
    write(&mac.root.join("esp/EFI/OC.new/half"), "half");
    // Too small this time. The only good files are back in their place all the same, and what is left over is gone.
    let df = mac.root.join("bin/df");
    write(&df, "#!/bin/sh\necho Filesystem; echo /dev/disk0s1 204800 203800 1000 99%\n");
    fs::set_permissions(&df, fs::Permissions::from_mode(0o755)).unwrap();
    let (good, words) = mac.open("yes\n");
    assert!(!good && words.contains("too small") && files(&mac.root.join("esp/EFI/OC")) == old, "{words}");
    assert!(!mac.root.join("esp/EFI/OC.new").exists() && !mac.root.join("esp/EFI/OC.old").exists());
    fs::remove_file(&df).unwrap();
    assert!(mac.open("yes\n").0 && mac.is_copied());

    let mac = Mac::new();
    write(&mac.root.join("esp/EFI/BOOT.old/bootx64.efi"), "of somebody else");
    let before = mac.drive();
    let (good, words) = mac.open("yes\n");
    assert!(!good && words.contains("Nothing was changed") && mac.drive() == before, "{words}");
}

/// On a stick, the menu waits for ever and OpenCore writes a log file at every start. On the drive of the PC, neither is right.
#[test]
fn the_drive_starts_by_itself_and_gets_no_log_files() {
    let mac = Mac::new();
    let (stick, drive) = (mac.root.join("stick/EFI/OC/config.plist"), mac.root.join("esp/EFI/OC/config.plist"));
    let settings = |wait: u32, target: u32| format!("Misc:Boot:Timeout={wait}\nMisc:Debug:Target={target}\nother=0\n");
    write(&stick, settings(0, 67));
    let (good, words) = mac.open("yes\n");
    assert!(good && words.contains("waits 20 seconds"), "{words}");
    assert_eq!(fs::read_to_string(&drive).unwrap(), settings(20, 3));
    assert_eq!(fs::read_to_string(&stick).unwrap(), settings(0, 67));
    assert_eq!(files(&mac.root.join("esp/EFI/OC")).len(), files(&mac.root.join("stick/EFI/OC")).len());

    // What somebody chose stays.
    write(&stick, settings(5, 0));
    assert!(mac.open("yes\n").1.contains("waits 5 seconds"));
    assert_eq!(fs::read_to_string(&drive).unwrap(), settings(5, 0));

    // Nobody sees a menu that is switched off.
    write(&stick, settings(0, 67) + "Misc:Boot:ShowPicker=false\n");
    let (good, words) = mac.open("yes\n");
    assert!(good && !words.contains("The menu waits") && fs::read_to_string(&drive).unwrap().starts_with(&settings(20, 3)), "{words}");

    // OpenCore checks a seal, so nothing under it may change.
    write(&stick, settings(0, 67));
    write(&mac.root.join("stick/EFI/OC/vault.plist"), "seal");
    assert!(mac.open("yes\n").0 && mac.is_copied());
    fs::remove_file(mac.root.join("stick/EFI/OC/vault.plist")).unwrap();

    // If macOS can't read the changed file, the one of the stick is used.
    write(&stick, settings(0, 67));
    write(&mac.root.join("bad-settings"), "");
    let (good, words) = mac.open("yes\n");
    assert!(good && mac.is_copied() && !words.contains("The menu waits"), "{words}");
}

/// The stick was pulled out while the file was written.
#[test]
fn a_program_that_was_cut_short_does_nothing() {
    let mac = Mac::new();
    let at = mac.root.join("stick/Start without the stick.command");
    let program = fs::read_to_string(&at).unwrap();
    for (end, _) in program.trim_end().match_indices('\n').step_by(7) {
        fs::write(&at, &program[..end]).unwrap();
        mac.open("yes\n");
        assert!(mac.drive().is_empty() && !mac.root.join("calls").exists(), "{end}");
    }
}

#[test]
fn nothing_changes_without_a_yes_or_a_password() {
    let mac = Mac::new();
    for answer in ["no\n", "\n", ""] {
        let (good, words) = mac.open(answer);
        assert!(!good && words.contains("Nothing was changed.") && mac.drive().is_empty(), "{words}");
    }
    write(&mac.root.join("no-password"), "");
    assert!(!mac.open("yes\n").0 && mac.drive().is_empty());
}

/// Windows, Linux or both are on the drive.
#[test]
fn other_systems_get_a_neighbour_and_keep_their_files() {
    let windows = ["EFI/Microsoft/Boot/bootmgfw.efi", "EFI/BOOT/BOOTx64.efi"];
    let ubuntu = ["EFI/ubuntu/grubx64.efi", "EFI/BOOT/BOOTx64.efi", "EFI/BOOT/fbx64.efi"];
    let both = ["EFI/Microsoft/Boot/BCD", "EFI/ubuntu/shimx64.efi", "EFI/BOOT/BOOTx64.efi", "EFI/Dell/x"];
    for (others, names) in [(&windows[..], "Windows"), (&ubuntu, "Ubuntu"), (&both, "Windows, Ubuntu"), (&["EFI/BOOT/BOOTx64.efi"], "another system")] {
        let mac = Mac::new();
        others.iter().for_each(|other| write(&mac.root.join("esp").join(other), wide("bootmgfw.efi")));
        let before = mac.drive();
        let (good, words) = mac.open("no\n");
        assert!(!good && mac.drive() == before && words.contains(&format!("also starts {names}. Those files stay")), "{words}");
        // The second time is after a change in Hackbook.
        for tag in ["one", "two"] {
            mac.stick(tag);
            let (good, words) = mac.open("yes\n");
            assert!(good && words.contains(&format!("Start {} and open Hackbook there", if names.contains(',') { "one of them" } else { names })) && !words.contains("Now shut down"), "{words}");
            let now = mac.drive();
            assert!(before.iter().all(|(name, bytes)| now.get(name) == Some(bytes)), "{names}");
            assert_eq!(now["EFI/hackbook.txt"], b"Hackbook copied the startup files in these folders: OC\n");
            assert!(files(&mac.root.join("esp/EFI/OC")) == files(&mac.root.join("stick/EFI/OC")));
            assert_eq!(now.len(), before.len() + 1 + files(&mac.root.join("stick/EFI/OC")).len());
        }
    }
    // Linux without a program for a PC that knows nothing.
    let mac = Mac::new();
    write(&mac.root.join("esp/EFI/fedora/grubx64.efi"), "other");
    let (good, words) = mac.open("yes\n");
    let now = mac.drive();
    assert!(good && now["EFI/fedora/grubx64.efi"] == b"other" && now["EFI/BOOT/BOOTx64.efi"] == mac.stick_start(), "{words}");
    // Fedora puts its own program there later.
    write(&mac.root.join("esp/EFI/BOOT/BOOTx64.efi"), "shim");
    assert!(mac.open("yes\n").0 && mac.drive()["EFI/BOOT/BOOTx64.efi"] == b"shim");
}

/// Somebody has set up a hackintosh there without Hackbook.
#[test]
fn another_start_program_for_macos_stays() {
    for other in ["EFI/OC/OpenCore.efi", "EFI/CLOVER/CLOVERX64.efi"] {
        let mac = Mac::new();
        write(&mac.root.join("esp").join(other), "other");
        let before = mac.drive();
        let (good, words) = mac.open("yes\n");
        assert!(!good && words.contains("Another start program for macOS") && words.contains("Nothing was changed."), "{words}");
        assert!(mac.drive() == before, "{other}");
    }
}

#[test]
fn what_nobody_can_tell_is_never_guessed() {
    let cases: [(&str, &str, &str); 6] = [
        ("root", "FilesystemType=apfs\nParentWholeDisk=disk7\n", "did not say which drive"),
        ("disk0s2", "Nothing=1\n", "did not say which drive"),
        ("stick", "ParentWholeDisk=disk0\n", "on the same drive already"),
        ("list-disk0", "AllDisksAndPartitions:0:Partitions:0:DeviceIdentifier=disk0s1\nAllDisksAndPartitions:0:Partitions:0:Content=Apple_APFS\n", "has no start area"),
        ("disk0s1", "MountPoint=/\n", "can't open the start area"),
        ("apfs", "Containers:0:ContainerReference=disk2\nContainers:0:PhysicalStores:0:DeviceIdentifier=disk0s2\nContainers:0:PhysicalStores:1:DeviceIdentifier=disk1s2\n", "two drives at once"),
    ];
    for (name, text, says) in cases {
        let mac = Mac::new();
        mac.says(name, text);
        let (good, words) = mac.open("yes\n");
        assert!(!good && words.contains(says) && words.contains("Nothing was changed.") && mac.drive().is_empty(), "{name}: {words}");
    }
    // An old macOS without APFS.
    let mac = Mac::new();
    mac.says("root", "FilesystemType=hfs\nParentWholeDisk=disk0\nDeviceIdentifier=disk0s2\n");
    assert!(mac.open("yes\n").0 && mac.is_copied());
}

#[test]
fn a_full_drive_and_a_bad_copy_are_noticed() {
    let mac = Mac::new();
    let tool = |name: &str, does: &str| {
        write(&mac.root.join("bin").join(name), format!("#!/bin/sh\n{does}\n"));
        fs::set_permissions(mac.root.join("bin").join(name), fs::Permissions::from_mode(0o755)).unwrap();
    };
    tool("df", "echo Filesystem; echo /dev/disk0s1 204800 203800 1000 99%");
    let (good, words) = mac.open("yes\n");
    assert!(!good && words.contains("too small") && mac.drive().is_empty(), "{words}");
    fs::remove_file(mac.root.join("bin/df")).unwrap();

    assert!(mac.open("yes\n").0);
    let old = mac.drive();
    mac.stick("two");
    tool("cp", "shift; /usr/bin/cp -R \"$@\"; echo wrong > \"$2/config.plist\"");
    let (good, words) = mac.open("yes\n");
    assert!(!good && words.contains("not like the files on the stick") && words.contains("still starts with the stick"), "{words}");
    // The old ones still start.
    let now = mac.drive();
    assert!(old.iter().all(|(name, bytes)| now.get(name) == Some(bytes)));
}

impl Mac {
    /// Every partition of this PC, as `diskutil list` tells it: the drive, its name, and its kind.
    fn has_drives(&self, drives: &[(&str, &[(&str, &str, u64)])]) {
        let mut text = String::new();
        for (at, (disk, parts)) in drives.iter().enumerate() {
            text += &format!("AllDisksAndPartitions:{at}:DeviceIdentifier={disk}\nAllDisksAndPartitions:{at}:Content=GUID_partition_scheme\n");
            for (n, (part, kind, gb)) in parts.iter().enumerate() {
                let start = format!("AllDisksAndPartitions:{at}:Partitions:{n}");
                text += &format!("{start}:DeviceIdentifier={part}\n{start}:Content={kind}\n{start}:Size={}\n", gb * 1_000_000_000);
            }
        }
        self.says("list-", &text);
        if let Some((_, parts)) = drives.iter().find(|(disk, _)| *disk == "disk0") {
            let lines = parts.iter().enumerate().map(|(n, (part, kind, _))| format!("AllDisksAndPartitions:0:Partitions:{n}:DeviceIdentifier={part}\nAllDisksAndPartitions:0:Partitions:{n}:Content={kind}\n"));
            self.says("list-disk0", &lines.collect::<String>());
        }
    }

    /// A second start area on the drive of macOS.
    fn second_area(&self) -> PathBuf {
        let at = self.root.join("disk0s3");
        fs::create_dir_all(&at).unwrap();
        self.says("disk0s3", "FilesystemType=msdos\n");
        self.has_drives(&[("disk0", &[("disk0s1", "EFI", 0), ("disk0s4", "Microsoft Basic Data", 200), ("disk0s3", "EFI", 0), ("disk0s2", "Apple_APFS", 200)])]);
        at
    }

    fn room(&self, first: u32, second: u32) {
        let df = self.root.join("bin/df");
        write(&df, format!("#!/bin/sh\necho Filesystem\ncase $2 in *disk0s3*) echo d 1 1 {second} 1% ;; *) echo d 1 1 {first} 1% ;; esac\n"));
        fs::set_permissions(&df, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

const WINDOWS: [&str; 2] = ["EFI/Microsoft/Boot/bootmgfw.efi", "EFI/BOOT/bootx64.efi"];

/// Windows makes a start area of 100 MB, and macOS wants a larger one on the same drive.
#[test]
fn with_two_start_areas_the_better_one_is_taken_and_kept() {
    for (first, second) in [(60_000, 400_000), (400_000, 200_000)] {
        let mac = Mac::new();
        let second_area = mac.second_area();
        mac.room(first, second);
        WINDOWS.iter().for_each(|file| write(&mac.root.join("esp").join(file), "Windows"));
        let before = mac.drive();
        for tag in ["one", "two"] {
            mac.stick(tag);
            let (good, words) = mac.open("yes\n");
            assert!(good && words.contains("also starts Windows") && words.contains("Start Windows and open Hackbook there"), "{words}");
            assert!(mac.drive() == before, "nothing of Windows changes");
            let mut copy = files(&second_area.join("EFI"));
            assert!(copy.remove("hackbook.txt").is_some() && copy == files(&mac.root.join("stick/EFI")));
        }
        // Everything that was opened is closed again.
        let calls = fs::read_to_string(mac.root.join("calls")).unwrap();
        assert!(calls.contains("unmount disk0s1") && calls.contains("unmount disk0s3"), "{calls}");
    }
    // The files are on the start area of Windows since the time before there was another one.
    let mac = Mac::new();
    WINDOWS.iter().for_each(|file| write(&mac.root.join("esp").join(file), "Windows"));
    assert!(mac.open("yes\n").0);
    let second_area = mac.second_area();
    mac.stick("two");
    assert!(mac.open("yes\n").0 && files(&mac.root.join("esp/EFI/OC")) == files(&mac.root.join("stick/EFI/OC")) && files(&second_area).is_empty());

    // One can't be opened.
    let mac = Mac::new();
    fs::remove_dir_all(mac.second_area()).unwrap();
    assert!(mac.open("yes\n").0 && mac.is_copied());

    // Somebody else's OpenCore, on any of them.
    let mac = Mac::new();
    write(&mac.second_area().join("EFI/OC/OpenCore.efi"), "other");
    let (good, words) = mac.open("yes\n");
    assert!(!good && words.contains("Another start program for macOS") && mac.drive().is_empty(), "{words}");
}

/// Disk Utility erases a drive and leaves the files on its start area. The PC then starts a Windows that is gone (0xc0000225).
#[test]
fn old_files_of_a_windows_that_is_gone_are_put_aside() {
    let mac = Mac::new();
    let erased: &[(&str, &str, u64)] = &[("disk0s1", "EFI", 0), ("disk0s2", "Apple_APFS", 500)];
    let stick: &[(&str, &str, u64)] = &[("disk4s1", "Microsoft Basic Data", 32), ("disk4s2", "Apple_HFS", 32)];
    mac.has_drives(&[("disk0", erased), ("disk4", stick)]);
    WINDOWS.iter().for_each(|file| write(&mac.root.join("esp").join(file), wide("bootmgfw.efi")));
    let before = mac.drive();
    let (good, words) = mac.open("no\nno\n");
    assert!(!good && words.contains("no Windows on this PC") && words.contains("also starts Windows") && mac.drive() == before, "{words}");
    let (good, words) = mac.open("yes\nno\n");
    assert!(!good && words.contains("Nothing was changed.") && mac.drive() == before, "{words}");
    let (good, words) = mac.open("yes\nyes\n");
    assert!(good && words.contains("Now shut down") && !words.contains("also starts"), "{words}");
    let now = mac.drive();
    assert_eq!(now["EFI/BOOT/BOOTx64.efi"], mac.stick_start());
    assert!(now.keys().all(|name| !name.starts_with("EFI/Microsoft")) && now["EFI/hackbook-old/Microsoft/Boot/bootmgfw.efi"] == wide("bootmgfw.efi") && now["EFI/hackbook-old/BOOT/bootx64.efi"] == wide("bootmgfw.efi"));
    // The next time there is nothing to ask.
    mac.stick("two");
    let (good, words) = mac.open("yes\n");
    assert!(good && words.contains("are in the folder EFI/hackbook-old") && mac.drive()["EFI/BOOT/BOOTx64.efi"] == mac.stick_start(), "{words}");

    // Linux is still there, so the PC's own folder stays.
    let mac = Mac::new();
    mac.has_drives(&[("disk0", erased), ("disk4", stick)]);
    WINDOWS.iter().chain(&["EFI/ubuntu/shimx64.efi"]).for_each(|file| write(&mac.root.join("esp").join(file), wide("bootmgfw.efi")));
    let (good, words) = mac.open("yes\nyes\n");
    let now = mac.drive();
    assert!(good && words.contains("also starts Ubuntu.") && now["EFI/BOOT/bootx64.efi"] == wide("bootmgfw.efi") && now.contains_key("EFI/hackbook-old/Microsoft/Boot/bootmgfw.efi"), "{words}");
}

#[test]
fn a_windows_that_is_there_keeps_its_files() {
    let part = |kind: &'static str, gb| [("disk1s1", kind, gb)];
    let cases = [
        // Encrypted, or not opened for another reason.
        (part("Microsoft Basic Data", 200), "", false),
        (part("Microsoft Basic Data", 200), "FilesystemType=ntfs\nMountPoint=WIN\n", false),
        (part("Windows_NTFS", 200), "FilesystemType=ntfs\n", false),
        (part("", 200), "", false),
        (part("Microsoft LDM Data", 200), "", false),
        // Only files, and nothing where Windows fits.
        (part("Microsoft Basic Data", 200), "FilesystemType=exfat\n", true),
        (part("Microsoft Basic Data", 200), "FilesystemType=ntfs\nMountPoint=DATA\n", true),
        (part("Microsoft Basic Data", 8), "", true),
        (part("Linux Filesystem", 200), "", true),
    ];
    for (parts, says, asks) in cases {
        let mac = Mac::new();
        mac.has_drives(&[("disk0", &[("disk0s1", "EFI", 0), ("disk0s2", "Apple_APFS", 500)]), ("disk1", &parts)]);
        fs::create_dir_all(mac.root.join("win/Windows/System32")).unwrap();
        fs::create_dir_all(mac.root.join("data/Photos")).unwrap();
        mac.says("disk1s1", &says.replace("WIN", mac.root.join("win").to_str().unwrap()).replace("DATA", mac.root.join("data").to_str().unwrap()));
        write(&mac.root.join("esp/EFI/Microsoft/Boot/BCD"), "Windows");
        let (_, words) = mac.open("no\nno\n");
        assert_eq!(words.contains("no Windows on this PC"), asks, "{parts:?} {says}: {words}");
    }
}

/// The program and the app call each system by the same name.
#[test]
fn every_linux_is_known() {
    let mac = Mac::new();
    for (folder, name) in hackbook_usb::start_list::SYSTEMS {
        let at = mac.root.join("esp/EFI").join(folder.to_uppercase());
        fs::create_dir_all(&at).unwrap();
        let (_, words) = mac.open("no\n");
        assert!(words.contains(&format!("This drive also starts {name}. Those")), "{folder}: {words}");
        fs::remove_dir(&at).unwrap();
    }
}
