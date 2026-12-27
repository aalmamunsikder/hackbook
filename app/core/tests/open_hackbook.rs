//! `Open Hackbook.command` with made-up tools of macOS. That the real ones answer like this is tried on GitHub's Mac.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use sha2::{Digest, Sha256};

const PROGRAM: &str = include_str!("../src/open_hackbook.sh");
const PACKAGE: &[u8] = b"Hackbook in a package";

/// The version of an app is all that its file holds here.
const PLISTBUDDY: &str = r#"case "$2" in *Identifier) echo "${STRANGER:-dev.hackbook.desktop}" ;; *) cat "$3" ;; esac"#;
const CURL: &str = r#"[ -f "$ROOT/offline" ] && exit 6
while [ "$1" != -o ]; do shift; done
echo "$3" >> "$ROOT/addresses"; cp "$ROOT/web/${3##*/}" "$2""#;
const DITTO: &str = r#"if [ "$1" = -x ]; then mkdir -p "$4/Hackbook.app/Contents"; printf 1.3.0 > "$4/Hackbook.app/Contents/Info.plist"; else cp -r "$1" "$2"; fi"#;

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
    fn new(system: &str) -> Mac {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!("hackbook-open-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
        let mac = Mac { root };
        let into = mac.at("Applications");
        fs::create_dir_all(&into).unwrap();
        let program = PROGRAM.replace("PATH=/usr/bin:/bin:/usr/sbin:/sbin\n", "").replace("PLIST=/usr/libexec/PlistBuddy", "PLIST=PlistBuddy").replace("into=/Applications", &format!("into='{}'", into.display()));
        assert_ne!(program, PROGRAM);
        write(&mac.at("Open Hackbook.command"), program);
        let sum: String = Sha256::digest(PACKAGE).iter().map(|byte| format!("{byte:02x}")).collect();
        write(&mac.at("web/SHA256SUMS.txt"), format!("{}  Hackbook-1.3.0-windows-x64.zip\n{sum}  Hackbook-1.3.0-macos-x64.zip\n", "0".repeat(64)));
        write(&mac.at("web/Hackbook-1.3.0-macos-x64.zip"), PACKAGE);
        for (tool, does) in [
            ("uname", "echo Darwin"),
            ("id", "echo 501"),
            ("sw_vers", &format!("echo {system}")[..]),
            ("shasum", "shift 2; sha256sum \"$1\""),
            ("codesign", "[ ! -f \"$ROOT/unsigned\" ]"),
            ("pgrep", "[ -f \"$ROOT/running\" ]"),
            ("open", "echo \"$1\" >> \"$ROOT/opened\""),
            ("ditto", DITTO),
            ("PlistBuddy", PLISTBUDDY),
            ("curl", CURL),
        ] {
            let at = mac.at("bin").join(tool);
            write(&at, format!("#!/bin/sh\n{does}\n"));
            fs::set_permissions(&at, fs::Permissions::from_mode(0o755)).unwrap();
        }
        mac
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn open(&self, more: &[(&str, &str)]) -> (bool, String) {
        fs::create_dir_all(self.at("tmp")).unwrap();
        let path = format!("{}:/usr/bin:/bin", self.at("bin").display());
        let end = Command::new("/bin/sh").arg(self.at("Open Hackbook.command")).env_clear()
            .envs([("PATH", path.as_str()), ("ROOT", self.root.to_str().unwrap()), ("HOME", self.at("home").to_str().unwrap()), ("TMPDIR", self.at("tmp").to_str().unwrap())])
            .envs(more.iter().copied()).output().unwrap();
        assert_eq!(fs::read_dir(self.at("tmp")).unwrap().count(), 0, "nothing stays behind");
        (end.status.success(), String::from_utf8(end.stdout).unwrap() + &String::from_utf8(end.stderr).unwrap())
    }

    fn installed(&self) -> Option<String> {
        fs::read_to_string(self.at("Applications/Hackbook.app/Contents/Info.plist")).ok()
    }

    fn opened(&self) -> usize {
        fs::read_to_string(self.at("opened")).unwrap_or_default().lines().filter(|line| line.ends_with("Applications/Hackbook.app")).count()
    }

    fn has(&self, version: &str) {
        write(&self.at("Applications/Hackbook.app/Contents/Info.plist"), version);
    }
}

#[test]
fn it_gets_the_newest_one_and_opens_it() {
    let mac = Mac::new("15.8.4");
    let (good, words) = mac.open(&[]);
    assert!(good && words.starts_with("\nHackbook for macOS\n\n") && words.contains("\n\nHackbook 1.3.0 is in Applications now") && !words.contains("\n "), "{words}");
    assert_eq!((mac.installed().as_deref(), mac.opened()), (Some("1.3.0"), 1));
    // The next time it only opens.
    let before = fs::read_to_string(mac.at("addresses")).unwrap().lines().count();
    let (good, words) = mac.open(&[]);
    assert!(good && words.contains("newest Hackbook already") && mac.opened() == 2, "{words}");
    assert_eq!(fs::read_to_string(mac.at("addresses")).unwrap().lines().count(), before + 1);
    // An older one makes room.
    mac.has("1.2.9");
    assert!(mac.open(&[]).0);
    assert_eq!(mac.installed().as_deref(), Some("1.3.0"));
    assert_eq!(fs::read_dir(mac.at("Applications")).unwrap().count(), 1);
}

#[test]
fn it_opens_the_one_that_is_there_without_internet() {
    let mac = Mac::new("10.15.7");
    fs::write(mac.at("offline"), "").unwrap();
    let (good, words) = mac.open(&[]);
    assert!(!good && words.contains("Check the internet") && mac.opened() == 0, "{words}");
    mac.has("1.2.9");
    assert!(mac.open(&[]).0);
    assert_eq!((mac.installed().as_deref(), mac.opened()), (Some("1.2.9"), 1));
}

#[test]
fn nothing_wrong_gets_into_applications() {
    let refused = |mac: &Mac, more: &[(&str, &str)], why: &str| {
        mac.has("1.2.9");
        let (good, words) = mac.open(more);
        assert!(!good && words.contains(why) && mac.opened() == 0 && mac.installed().as_deref() == Some("1.2.9"), "{why}: {words}");
        assert_eq!(fs::read_dir(mac.at("Applications")).unwrap().count(), 1);
    };
    refused(&Mac::new("10.14.6"), &[], "needs macOS Catalina 10.15 or newer");
    refused(&Mac::new("15.8.4"), &[("STRANGER", "com.example.other")], "is not Hackbook");
    let mac = Mac::new("26.7.5");
    write(&mac.at("web/Hackbook-1.3.0-macos-x64.zip"), "something else");
    refused(&mac, &[], "is damaged");
    let mac = Mac::new("26.7.5");
    fs::write(mac.at("unsigned"), "").unwrap();
    refused(&mac, &[], "is damaged");
    let mac = Mac::new("26.7.5");
    write(&mac.at("web/SHA256SUMS.txt"), "0000  Hackbook-1.2.0-windows-x64.zip\n");
    refused(&mac, &[], "no version for macOS");
    let mac = Mac::new("26.7.5");
    fs::write(mac.at("running"), "").unwrap();
    refused(&mac, &[], "Hackbook is open");
}
