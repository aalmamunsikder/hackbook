//! The made-up stick for the screen tests of the app.

use std::fs;
use std::time::Duration;

use super::fake::{write, TestFolder};
use super::rig::*;
use crate::folder_stick::FolderSticks;
use crate::*;

fn describe(folder: &TestFolder, plugged_in: u64, more: &str) {
    let text = format!(
        "{{ \"sticks\": [ {{ \"folder\": \"stick\", \"name\": \"SanDisk Ultra\", \"sizeBytes\": 32000000000, \"pluggedIn\": {plugged_in}{more} }} ] }}"
    );
    write(&folder.0.join("sticks.json"), text);
}

fn run(more: &str) -> (TestFolder, Files, Result<Made, UsbError>) {
    let folder = TestFolder::new();
    write(&folder.0.join("stick/Holiday.jpg"), "x");
    describe(&folder, 1, more);
    let sticks = Sticks::open(Box::new(FolderSticks::new(&folder.0.join("sticks.json"))), 0, Allowed::Sticks).unwrap();
    assert_eq!(sticks.list().unwrap().sticks[0].verdict, Verdict::NeedsReplug);
    describe(&folder, 2, more);
    sticks.wait_for_change(Duration::from_millis(1));
    let id = sticks.list().unwrap().sticks[0].id.clone();
    let files = Files::new();
    let result = (|| {
        assert_eq!(sticks.look(&id)?.contents, Some(Contents::HasFiles));
        let confirmed = sticks.confirm(&id, Choice::Erase { saved: true, typed: "ERASE" })?;
        let builds = files.builds();
        let installer = super::whole::installer(&files);
        let mut load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap();
        if more.contains("pauseMillis") || more.contains("noPassword") {
            load = load.with_installer(&installer).unwrap();
        }
        sticks.make(confirmed, &load, &Stop::default(), &|_| {})
    })();
    (folder, files, result)
}

#[test]
fn a_folder_can_play_the_stick() {
    let (folder, files, result) = run("");
    assert!(result.unwrap().released);
    let mut found = contents(&folder.0.join("stick"));
    found.remove("hackbook-usb.json").unwrap();
    assert_eq!(found, files.expected());
    // Nothing was deleted.
    assert!(folder.0.join("stick.erased-1/Holiday.jpg").exists());
    // After a restart of the app it is still ours.
    let sticks = Sticks::open(Box::new(FolderSticks::new(&folder.0.join("sticks.json"))), 0, Allowed::Sticks).unwrap();
    describe(&folder, 3, "");
    let id = sticks.list().unwrap().sticks[0].id.clone();
    assert_eq!(sticks.look(&id).unwrap().contents, Some(Contents::MadeByUs));
}

#[test]
fn a_file_can_play_the_second_partition() {
    let (folder, files, result) = run(", \"pauseMillis\": 1");
    assert!(result.unwrap().released);
    super::whole::is_whole(&folder.0.join("stick.area"), &super::whole::installer(&files));
    let sticks = Sticks::open(Box::new(FolderSticks::new(&folder.0.join("sticks.json"))), 0, Allowed::Sticks).unwrap();
    describe(&folder, 3, "");
    let id = sticks.list().unwrap().sticks[0].id.clone();
    let look = sticks.look(&id).unwrap();
    assert_eq!((look.contents, look.whole, look.volumes.len()), (Some(Contents::MadeByUs), true, 2));
}

#[test]
fn it_can_fail_in_every_way() {
    for (fault, code) in [
        ("busy", "US-BUSY"),
        ("refused", "US-PERMISSION"),
        ("format", "US-FORMAT"),
        ("write", "US-WRITE"),
        ("damaged", "US-VERIFY"),
        ("noPassword", "US-PASSWORD"),
    ] {
        let (_, _, result) = run(&format!(", \"fault\": \"{fault}\""));
        assert_eq!(result.unwrap_err().code(), code, "{fault}");
    }
}

/// It can only mean folders beside its own description.
#[test]
fn it_never_leaves_its_folder() {
    let folder = TestFolder::new();
    for name in ["../x", "/home", "a/b", "", "."] {
        let text = format!("{{ \"sticks\": [ {{ \"folder\": \"{name}\", \"name\": \"\", \"sizeBytes\": 1, \"pluggedIn\": 1 }} ] }}");
        write(&folder.0.join("sticks.json"), text);
        assert!(Sticks::open(Box::new(FolderSticks::new(&folder.0.join("sticks.json"))), 0, Allowed::Sticks).is_err(), "{name}");
    }
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
}
