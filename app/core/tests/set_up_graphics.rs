//! `Set up the graphics.command` with made-up tools of macOS. Nobody has a Mac here, so this only tells that the
//! program decides and changes files as it should, and not that macOS or a driver answers like this.
#![cfg(target_os = "linux")]

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use sha2::{Digest, Sha256};

const PROGRAM: &str = include_str!("../src/set_up_graphics.sh");
const PACKAGE: &[u8] = b"a made-up installer";
const WAITING: &str = "switch me on";

/// A `config.plist` is a file with lines like `:Key=value` here.
const PLISTBUDDY: &str = r#"case "$2" in
  Print*) key=${2#Print }; line=$(grep "^$key=" "$3") || exit 1; printf '%s\n' "${line#*=}" ;;
  Set*) rest=${2#Set }; key=${rest%% *}; grep -q "^$key=" "$3" || exit 1
    grep -v "^$key=" "$3" > "$3.x"; printf '%s=%s\n' "$key" "${rest#* }" >> "$3.x"; mv "$3.x" "$3" ;;
esac"#;
const CURL: &str = r#"[ -f "$ROOT/offline" ] && exit 6
while [ "$1" != -o ]; do shift; done
echo "$3" >> "$ROOT/addresses"; cp "$ROOT/package" "$2""#;
const ARGS: &str = ":NVRAM:Add:7C436110-AB2A-4BBB-A880-FE41995C9F82:boot-args";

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

impl Mac {
    fn new(kind: &str) -> Mac {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!("hackbook-graphics-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
        let mac = Mac { root };
        let sum: String = Sha256::digest(PACKAGE).iter().map(|byte| format!("{byte:02x}")).collect();
        let size = PACKAGE.len().to_string();
        let mut program = PROGRAM.replace("PATH=/usr/bin:/bin:/usr/sbin:/sbin\n", "").replace("PLIST=/usr/libexec/PlistBuddy", "PLIST=PlistBuddy");
        for (name, value) in [
            ("@KIND@", kind), ("@NAME@", "Example driver"), ("@URL@", "https://example.invalid/driver.pkg"), ("@SIZE@", size.as_str()),
            ("@SUM@", sum.as_str()), ("@FILE@", "driver.pkg"), ("@WAITING@", WAITING),
        ] {
            assert!(program.contains(name), "{name}");
            program = program.replace(name, value);
        }
        write(&mac.root.join("stick/Set up the graphics.command"), program);
        write(&mac.root.join("package"), PACKAGE);
        for (tool, does) in [
            ("uname", "echo Darwin"),
            ("id", "[ -f \"$ROOT/is-root\" ] && echo 0 || echo 501"),
            ("sw_vers", "cat \"$ROOT/version\""),
            ("shasum", "shift 2; sha256sum \"$1\""),
            ("stat", "shift 2; wc -c < \"$1\" | tr -d ' '"),
            ("pkgutil", "[ ! -f \"$ROOT/stranger\" ] && echo '   1. Developer ID Installer: NVIDIA Corporation (EXAMPLE)'"),
            ("tar", "mkdir -p \"$4/pkgroot\"; echo x > \"$4/pkgroot/Install.command\""),
            ("open", "echo \"${1##*/}\" >> \"$ROOT/opened\""),
            ("plutil", "[ ! -f \"$ROOT/broken\" ]"),
            ("sync", ":"),
            ("PlistBuddy", PLISTBUDDY),
            ("curl", CURL),
        ] {
            let at = mac.root.join("bin").join(tool);
            write(&at, format!("#!/bin/sh\n{does}\n"));
            fs::set_permissions(&at, fs::Permissions::from_mode(0o755)).unwrap();
        }
        write(&mac.root.join("version"), "17G14042\n");
        mac.config(&format!(":Kernel:Block:0:Comment=other\n:Kernel:Block:0:Enabled=false\n:Kernel:Block:1:Comment={WAITING}\n:Kernel:Block:1:Enabled=false\n{ARGS}=-v -radvesa keepsyms=1 -amd_no_dgpu_accel alcid=1\n"));
        mac
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn config(&self, text: &str) {
        write(&self.at("stick/EFI/OC/config.plist"), text);
    }

    fn setting(&self, key: &str) -> String {
        let text = fs::read_to_string(self.at("stick/EFI/OC/config.plist")).unwrap();
        text.lines().find_map(|line| line.strip_prefix(&format!("{key}="))).unwrap().to_owned()
    }

    fn opened(&self) -> String {
        fs::read_to_string(self.at("opened")).unwrap_or_default()
    }

    /// Opens the file with a double click. Gives whether it ended well, and its words.
    fn open(&self, answer: &str) -> (bool, String) {
        let path = format!("{}:/usr/bin:/bin", self.at("bin").display());
        let mut child = Command::new("/bin/sh")
            .arg(self.at("stick/Set up the graphics.command"))
            .env_clear()
            .envs([("PATH", path.as_str()), ("ROOT", self.root.to_str().unwrap()), ("HOME", self.at("home").to_str().unwrap())])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(answer.as_bytes());
        let end = child.wait_with_output().unwrap();
        (end.status.success(), String::from_utf8(end.stdout).unwrap() + &String::from_utf8(end.stderr).unwrap())
    }

    fn is_untouched(&self) -> bool {
        self.setting(":Kernel:Block:1:Enabled") == "false" && self.setting(ARGS).contains("-radvesa") && !self.at("stick/EFI/OC/config.new").exists()
    }
}

#[test]
fn the_startup_files_change_only_after_the_driver_is_there() {
    for (kind, opens) in [("xe", "driver.pkg"), ("patches", "driver.pkg"), ("nvidia", "Install.command"), ("web", "driver.pkg")] {
        let mac = Mac::new(kind);
        let (good, words) = mac.open("no\n");
        assert!(!good && words.contains("Nothing on the stick was changed") && mac.is_untouched(), "{kind}: {words}");
        assert_eq!(mac.opened().trim(), opens, "{kind}");
        // The download is there already.
        fs::write(mac.at("offline"), "").unwrap();
        let (good, words) = mac.open("yes\n");
        assert!(good && words.contains("\n\nDone. Restart now") && !words.contains("\n "), "{kind}: {words}");
        assert_eq!(mac.setting(":Kernel:Block:0:Enabled"), "false");
        assert_eq!(mac.setting(":Kernel:Block:1:Enabled"), "true");
        assert_eq!(mac.setting(ARGS), "-v keepsyms=1 alcid=1");
        assert!(!mac.at("stick/EFI/OC/config.new").exists());
        // Once more changes nothing.
        let before = fs::read(mac.at("stick/EFI/OC/config.plist")).unwrap();
        assert!(mac.open("yes\n").0);
        assert_eq!(fs::read(mac.at("stick/EFI/OC/config.plist")).unwrap(), before);
        assert_eq!(fs::read_to_string(mac.at("addresses")).unwrap(), "https://example.invalid/driver.pkg\n");
    }
}

/// The options that keep the driver off can be the only ones.
#[test]
fn the_last_start_option_goes_too() {
    for (before, after) in [("-radvesa", "keepsyms=1"), ("-radvesa -amd_no_dgpu_accel", "keepsyms=1"), ("-radvesa alcid=1", "alcid=1"), ("-v", "-v"), ("", "")] {
        let mac = Mac::new("xe");
        mac.config(&format!("{ARGS}={before}\n"));
        let old = fs::read(mac.at("stick/EFI/OC/config.plist")).unwrap();
        let (good, words) = mac.open("yes\n");
        assert!(good, "{words}");
        assert_eq!(mac.setting(ARGS), after);
        assert_eq!(fs::read(mac.at("stick/EFI/OC/config.plist")).unwrap() == old, before == after, "{before}");
    }
}

#[test]
fn a_wrong_download_is_never_opened() {
    let mac = Mac::new("xe");
    write(&mac.at("package"), "something else that is longer than it should be");
    let (good, words) = mac.open("yes\n");
    assert!(!good && words.contains("damaged") && mac.opened().is_empty() && mac.is_untouched(), "{words}");
    assert!(!mac.at("home/Downloads/driver.pkg").exists());
    // A file of the person with this name stays.
    write(&mac.at("home/Downloads/driver.pkg"), "holiday pictures, a large file with this name");
    let (good, words) = mac.open("yes\n");
    assert!(!good && words.contains("another file") && mac.at("home/Downloads/driver.pkg").exists(), "{words}");
    // Not signed by NVIDIA.
    let mac = Mac::new("web");
    write(&mac.at("stranger"), "");
    assert!(!mac.open("yes\n").0 && mac.opened().is_empty() && mac.is_untouched());
}

#[test]
fn it_stops_with_a_reason() {
    let mac = Mac::new("xe");
    write(&mac.at("offline"), "");
    let (good, words) = mac.open("yes\n");
    assert!(!good && words.contains("The download stopped") && mac.is_untouched(), "{words}");
    let mac = Mac::new("web");
    write(&mac.at("version"), "17G66\n");
    let (good, words) = mac.open("yes\n");
    assert!(!good && words.contains("install every update") && !mac.at("addresses").exists(), "{words}");
    // A config that would be damaged is not used.
    let mac = Mac::new("nvidia");
    write(&mac.at("broken"), "");
    let (good, words) = mac.open("yes\n");
    assert!(!good && words.contains("the old ones stay") && mac.is_untouched(), "{words}");
    let mac = Mac::new("xe");
    write(&mac.at("is-root"), "");
    assert!(!mac.open("yes\n").0);
}

/// Cut off anywhere, it does nothing.
#[test]
fn a_file_that_was_cut_short_does_nothing() {
    let whole = Mac::new("xe");
    let at = whole.at("stick/Set up the graphics.command");
    let text = fs::read_to_string(&at).unwrap();
    for part in [text.len() / 3, text.len() / 2, text.len() - 4] {
        fs::write(&at, &text[..part]).unwrap();
        assert!(!whole.open("yes\n").0);
        assert!(whole.is_untouched() && !whole.at("addresses").exists() && whole.opened().is_empty());
    }
}
