use std::fs;

use hackbook_types::{Drive, HardwareProfile, MacRelease};

use super::{mode, names, TestFolder};
use crate::{drive_mark, drive_with, IdentityStore, LastFiles, PcKey, StoreError};

fn pc(board: &str) -> PcKey {
    let mut profile = HardwareProfile::default();
    profile.board.board_model = Some(board.into());
    PcKey::of(&profile).unwrap()
}

fn list(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn they_are_remembered_for_each_pc_and_macos() {
    let folder = TestFolder::new();
    let open = || IdentityStore::open(&folder.0).unwrap();
    let (one, two) = (pc("Board One"), pc("Board Two"));
    assert_eq!(open().tries(&one, MacRelease::Sequoia).unwrap(), list(&[]));
    open().remember_tries(&one, MacRelease::Sequoia, &list(&["memory", "sound-5"])).unwrap();
    open().remember_tries(&one, MacRelease::Sonoma, &list(&["addresses"])).unwrap();
    assert_eq!(open().tries(&one, MacRelease::Sequoia).unwrap(), list(&["memory", "sound-5"]));
    assert_eq!(open().tries(&one, MacRelease::Sonoma).unwrap(), list(&["addresses"]));
    assert_eq!(open().tries(&two, MacRelease::Sequoia).unwrap(), list(&[]));
    // The next files without any of them count too.
    open().remember_tries(&one, MacRelease::Sequoia, &[]).unwrap();
    assert_eq!(open().tries(&one, MacRelease::Sequoia).unwrap(), list(&[]));
}

#[test]
fn the_file_says_nothing_about_the_pc() {
    let folder = TestFolder::new();
    let store = IdentityStore::open(&folder.0).unwrap();
    store.remember_tries(&pc("Board One"), MacRelease::Sequoia, &list(&["memory"])).unwrap();
    let files: Vec<_> = names(&folder.0).into_iter().filter(|name| name != ".lock").collect();
    let [file] = files.as_slice() else { panic!("{files:?}") };
    assert!(!file.to_lowercase().contains("board"));
    let path = folder.0.join(file);
    assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"format":1,"tries":["memory"]}"#);
    assert_eq!(mode(&path), 0o600);

    for (text, error) in [("{", StoreError::Damaged), (r#"{"format":2,"tries":[]}"#, StoreError::FromNewerApp)] {
        fs::write(&path, text).unwrap();
        assert_eq!(store.tries(&pc("Board One"), MacRelease::Sequoia), Err(error));
    }
    // A damaged one is replaced by the next files.
    store.remember_tries(&pc("Board One"), MacRelease::Sequoia, &[]).unwrap();
    assert_eq!(store.tries(&pc("Board One"), MacRelease::Sequoia), Ok(vec![]));
}

/// Hackbook itself asks the person to turn RAID off, and the drive then has another place in the PC.
#[test]
fn a_drive_is_known_again_at_another_place() {
    let drive = |key: &str, model: &str, bytes| Drive { bytes, ..Drive::new(key.parse().unwrap(), model) };
    let old = drive("pci:0000:00:17.0/drive.0", "Example SSD", Some(500));
    let mark = drive_mark(&old);
    let new = drive("pci:0000:01:00.0/drive.0", "Example SSD", Some(500));
    let other = drive("pci:0000:02:00.0/drive.0", "Other SSD", Some(500));
    let key = |drives: &[Drive], mark: &str| drive_with(drives, mark).map(|drive| drive.key.as_str().to_owned());
    assert_eq!(key(&[other.clone(), new.clone()], &mark).as_deref(), Some("pci:0000:01:00.0/drive.0"));
    // The place comes first, also with a twin beside it.
    assert_eq!(key(&[new.clone(), old.clone()], &mark).as_deref(), Some("pci:0000:00:17.0/drive.0"));
    // Of two that look the same, nobody knows which one it was. It would be erased.
    let twin = drive("pci:0000:03:00.0/drive.0", "Example SSD", Some(500));
    assert_eq!(key(&[new.clone(), twin], &mark), None);
    assert_eq!(key(&[other], &mark), None);
    // An older Hackbook has written only the first part.
    let short = mark.split('.').next().unwrap();
    assert_eq!((key(&[old], short).is_some(), key(&[new], short)), (true, None));
    let unknown = |place: &str| drive(place, "Example SSD", None);
    assert_eq!(key(&[unknown("pci:0000:01:00.0/drive.0")], &drive_mark(&unknown("pci:0000:00:17.0/drive.0"))), None);
}

#[test]
fn the_last_files_are_saved_beside_the_tries_and_say_nothing_about_the_drive() {
    let folder = TestFolder::new();
    let store = IdentityStore::open(&folder.0).unwrap();
    let mut drive = Drive::new("pci:0000:01:00.0/drive.0".parse().unwrap(), "Example SSD");
    let mark = drive_mark(&drive);
    drive.bytes = Some(500);
    assert!(mark.len() == 33 && mark != drive_mark(&drive));
    let last = LastFiles { build: "0123".into(), drive: mark.clone(), advice: list(&["what to do"]), own_ports: false };
    store.remember_tries(&pc("Board One"), MacRelease::Sequoia, &[]).unwrap();
    store.remember_files(&pc("Board One"), MacRelease::Sequoia, &last).unwrap();
    let files: Vec<_> = names(&folder.0).into_iter().filter(|name| name != ".lock").collect();
    let [one, two] = files.as_slice() else { panic!("{files:?}") };
    assert!(one.ends_with(".last") && two.ends_with(".tries"), "{files:?}");
    let path = folder.0.join(one);
    let text = format!(r#"{{"format":1,"files":{{"build":"0123","drive":"{mark}","advice":["what to do"]}}}}"#);
    assert_eq!((fs::read_to_string(&path).unwrap(), mode(&path)), (text, 0o600));
}

#[test]
fn the_usb_ports_are_kept_for_one_pc_until_they_are_forgotten() {
    let folder = TestFolder::new();
    let open = || IdentityStore::open(&folder.0.join("identities")).unwrap();
    let (one, two) = (pc("one"), pc("two"));
    let ports = |key| open().ports::<Vec<u8>>(key);
    assert_eq!(ports(&one), None);
    assert!(!open().forget_ports(&one).unwrap(), "there was nothing to forget");
    open().remember_ports(&one, &vec![1_u8, 2]).unwrap();
    open().remember_ports(&one, &vec![3_u8]).unwrap();
    assert_eq!((ports(&one), ports(&two)), (Some(vec![3]), None));

    let file = folder.0.join("identities").join(names(&folder.0.join("identities")).into_iter().find(|n| n.ends_with(".ports")).unwrap());
    assert_eq!(mode(&file), 0o600);
    let good = fs::read_to_string(&file).unwrap();
    for damaged in ["", "{", &good.replace("\"format\":1", "\"format\":2"), &good.replace("[3]", "\"x\"")] {
        fs::write(&file, damaged).unwrap();
        assert_eq!(ports(&one), None, "{damaged}");
    }
    fs::write(&file, &good).unwrap();
    assert_eq!(ports(&one), Some(vec![3]));
    assert!(open().forget_ports(&one).unwrap());
    assert_eq!(ports(&one), None);
}

#[test]
fn every_pc_with_the_old_files_gets_the_changed_ones() {
    let folder = TestFolder::new();
    let store = IdentityStore::open(&folder.0).unwrap();
    let last = |build: &str| LastFiles { build: build.into(), drive: "d".into(), advice: list(&["a"]), own_ports: false };
    store.remember_files(&pc("One"), MacRelease::Sequoia, &last("old")).unwrap();
    store.remember_files(&pc("Two"), MacRelease::Sonoma, &last("old")).unwrap();
    store.remember_files(&pc("Two"), MacRelease::Sequoia, &last("other")).unwrap();
    fs::write(folder.0.join("damaged.last"), "{").unwrap();
    assert!(store.in_use().contains(&"old".to_owned()));
    assert!(store.follow_edit("old", "new").unwrap());
    assert!(store.in_use().contains(&"new".to_owned()) && !store.in_use().contains(&"old".to_owned()));
    assert!(!store.follow_edit("old", "newer").unwrap(), "nobody has the old files any more");
    let texts: Vec<_> = names(&folder.0).into_iter().filter(|name| name.ends_with(".last")).map(|name| fs::read_to_string(folder.0.join(name)).unwrap()).collect();
    let count = |word: &str| texts.iter().filter(|text| text.contains(&format!(r#""build":"{word}""#))).count();
    assert_eq!((texts.len(), count("old"), count("new"), count("other")), (4, 0, 2, 1));
    assert!(texts.contains(&"{".to_owned()));
}

#[test]
fn what_works_in_macos_is_kept_for_one_pc_and_one_macos() {
    let folder = TestFolder::new();
    let open = || IdentityStore::open(&folder.0).unwrap();
    let after = |release| open().after::<Vec<String>>(&pc("One"), release);
    assert_eq!(after(MacRelease::Sequoia), None);
    open().remember_after(&pc("One"), MacRelease::Sequoia, &list(&["sound"])).unwrap();
    assert_eq!((after(MacRelease::Sequoia), after(MacRelease::Sonoma)), (Some(list(&["sound"])), None));
    assert_eq!(open().after::<Vec<String>>(&pc("Two"), MacRelease::Sequoia), None);
    // It is no list of finished files.
    assert!(open().in_use().is_empty());
}
