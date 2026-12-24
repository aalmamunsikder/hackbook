use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;

use hackbook_build::{BuildFolder, RealHost};

use super::{mode, TestFolder};
use crate::folders::plain;
use crate::{Folders, FoldersError};

fn with(variables: &[(&str, PathBuf)]) -> Result<Folders, FoldersError> {
    Folders::from_variables(|name| {
        variables.iter().find(|(known, _)| *known == name).map(|(_, path)| OsString::from(path))
    })
}

#[test]
fn the_usual_places() {
    let test = TestFolder::new();
    let home = test.0.canonicalize().unwrap();
    let folders = with(&[("HOME", home.clone()), ("XDG_DATA_HOME", "relative".into())]).unwrap();
    let expected = Folders {
        builds: home.join(".local/share/hackbook/builds"),
        identities: home.join(".local/share/hackbook/identities"),
        backups: home.join(".local/share/hackbook/backups"),
        downloads: home.join(".cache/hackbook/downloads"),
        temporary: home.join(".cache/hackbook/temporary"),
    };
    assert!(folders == expected);
    for folder in [&folders.builds, &folders.identities, &folders.backups, &folders.downloads, &folders.temporary] {
        assert_eq!(mode(folder), 0o700);
    }
    assert_eq!(format!("{folders:?}"), "Folders");

    let moved = with(&[("XDG_DATA_HOME", home.join("a")), ("XDG_CACHE_HOME", home.join("b"))]).unwrap();
    assert_eq!(moved.builds, home.join("a/hackbook/builds"));
    assert_eq!(moved.temporary, home.join("b/hackbook/temporary"));
    assert_eq!(with(&[("HOME", "relative".into())]), Err(FoldersError::NoHome));
    assert_eq!(with(&[]), Err(FoldersError::NoHome));
}

#[test]
fn open_folders_are_closed_and_files_stay() {
    let test = TestFolder::new();
    let folders = Folders::below(&test.0).unwrap();
    fs::write(folders.identities.join("mine"), "x").unwrap();
    fs::set_permissions(&folders.identities, Permissions::from_mode(0o755)).unwrap();
    assert!(Folders::below(&test.0).unwrap() == folders);
    assert_eq!(mode(&folders.identities), 0o700);
    assert!(folders.identities.join("mine").exists());

    fs::remove_dir(&folders.temporary).unwrap();
    fs::write(&folders.temporary, "a file in the way").unwrap();
    assert!(matches!(Folders::below(&test.0), Err(FoldersError::Disk(_))));
}

#[test]
fn the_places_on_windows() {
    let test = TestFolder::new();
    let home = test.0.canonicalize().unwrap();
    let with = |name: &'static str, path: PathBuf| {
        Folders::from_windows_variables(move |known| (known == name).then(|| OsString::from(&path)))
    };
    let folders = with("LOCALAPPDATA", home.join("local")).unwrap();
    assert!(folders.identities == home.join("local/Hackbook/identities") && folders.identities.is_dir());
    assert!(folders.downloads == home.join("local/Hackbook/downloads"));
    let usual = with("USERPROFILE", home.clone()).unwrap();
    assert!(usual.builds == home.join("AppData/Local/Hackbook/builds"));
    // Never the folder that travels to other computers.
    assert_eq!(with("APPDATA", home.clone()), Err(FoldersError::NoHome));
    assert_eq!(with("LOCALAPPDATA", "relative".into()), Err(FoldersError::NoHome));

    let short = |path: &str| plain(path.into()).to_str().unwrap().to_owned();
    assert_eq!(short(r"\\?\C:\Users\Example"), r"C:\Users\Example");
    assert_eq!(short(r"\\?\UNC\server\share"), r"\\?\UNC\server\share");
    assert_eq!(short("/home/example"), "/home/example");
}

#[test]
fn the_places_in_macos() {
    let test = TestFolder::new();
    let home = test.0.canonicalize().unwrap();
    let with = |path: PathBuf| Folders::from_mac_variables(move |known| (known == "HOME").then(|| OsString::from(&path)));
    let folders = with(home.clone()).unwrap();
    assert!(folders.identities == home.join("Library/Application Support/Hackbook/identities") && folders.identities.is_dir());
    assert!(folders.backups == home.join("Library/Application Support/Hackbook/backups"));
    assert!(folders.downloads == home.join("Library/Caches/Hackbook/downloads"));
    assert_eq!(with("relative".into()), Err(FoldersError::NoHome));
}

/// As on systems where `/home` leads to `/var/home`.
#[test]
fn a_home_behind_a_link_works() {
    let test = TestFolder::new();
    fs::create_dir(test.0.join("real")).unwrap();
    symlink(test.0.join("real"), test.0.join("home")).unwrap();
    let folders = with(&[("HOME", test.0.join("home"))]).unwrap();
    assert!(folders.builds.starts_with(test.0.canonicalize().unwrap().join("real")));
    BuildFolder::open(&RealHost, &folders.builds).unwrap();
}
