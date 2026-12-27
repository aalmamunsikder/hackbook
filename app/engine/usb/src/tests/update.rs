//! Updating a stick that we made: 07, 7.7, and tests 56 and 57.

use std::fs;
use std::path::PathBuf;

use hackbook_types::{BuildProfile, MacRelease};

use super::fake::*;
use super::rig::*;
use crate::*;

const PROGRAM: &str = "Start without the stick.command";
const GRAPHICS: &str = "Set up the graphics.command";

/// A stick that was made a moment ago and is plugged in again.
fn made() -> (Rig, Files) {
    let (rig, files) = (Rig::new(stick("sdb", vec![fat(&[])])), Files::new());
    for member in ["PowerOff", "Eject"] {
        rig.fake.world().errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
    }
    rig.make(&files).unwrap();
    let mut world = rig.fake.world();
    world.errors.clear();
    world.calls.clear();
    drop(world);
    (rig, files)
}

fn folder(rig: &Rig) -> PathBuf {
    rig.fake.world().folder("sdb")
}

fn newer() -> Files {
    let mut files = startup_files("two");
    files.push(("EFI/OC/Kexts/New.kext/Contents/Info.plist", b"new".to_vec()));
    files.push((PROGRAM, b"#!/bin/sh two".to_vec()));
    Files::with(files, BuildProfile::Install)
}

fn look(rig: &Rig) -> (String, StickView) {
    let id = rig.id();
    let view = rig.sticks.look(&id).unwrap();
    (id, view)
}

fn update(rig: &Rig, files: &Files, stop: &Stop, listener: &dyn Fn(&StickEvent)) -> Result<Made, UsbError> {
    let (id, _) = look(rig);
    let confirmed = rig.sticks.confirm(&id, Choice::Update)?;
    let builds = files.builds();
    let load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap();
    rig.sticks.update(confirmed, &load, stop, listener)
}

fn efi(files: &Files) -> Vec<(String, Vec<u8>)> {
    files.expected().into_iter().filter(|(path, _)| path.starts_with("EFI/")).collect()
}

fn guide(folder: &std::path::Path) -> String {
    fs::read_to_string(folder.join("START HERE.html")).unwrap()
}

/// Nothing of the update is left beside the files.
fn tidy(folder: &std::path::Path) -> bool {
    let programs = [PROGRAM, GRAPHICS].map(|name| format!("{name}.new"));
    ["EFI.new", "EFI.old", "START HERE.new"].iter().all(|name| !folder.join(name).exists()) && programs.iter().all(|name| !folder.join(name).exists())
}

/// The same startup files for another drive: only the guide is different.
fn other_drive() -> Files {
    let mut files = startup_files("one");
    files.retain(|(path, _)| *path != "START HERE.html");
    files.push(("START HERE.html", b"<!doctype html> erase drive three".to_vec()));
    Files::with(files, BuildProfile::Install)
}

fn on_stick(folder: &std::path::Path, below: &str) -> Vec<(String, Vec<u8>)> {
    contents(folder).into_iter().filter(|(path, _)| path.starts_with(below)).collect()
}

#[test]
fn only_the_startup_files_are_replaced() {
    let (rig, _) = made();
    write(&folder(&rig).join("My notes.txt"), "keep");
    let (_, view) = look(&rig);
    // Erasing it asks for as much as for any other stick with files.
    assert_eq!((view.contents, view.before_erase), (Some(Contents::MadeByUs), Some(Needed::TickAndType)));

    let at = folder(&rig);
    let files = newer();
    let result = update(&rig, &files, &Stop::default(), &|_| {}).unwrap();
    assert_eq!(result, steady(MadeWhat::Updated, &files));
    assert_eq!(on_stick(&at, "EFI"), efi(&files));
    // The guide says which drive to erase, so an old one would be dangerous.
    assert!(guide(&at).contains("drive two") && tidy(&at));
    assert_eq!(fs::read(at.join("My notes.txt")).unwrap(), b"keep");
    assert!(at.join("com.apple.recovery.boot/BaseSystem.dmg").exists());
    let marker = fs::read_to_string(at.join("hackbook-usb.json")).unwrap();
    assert!(marker.contains("\"complete\"") && !marker.contains("update"), "{marker}");
    let members = rig.fake.members();
    assert!(!members.iter().any(|member| member == "Format" || member == "CreatePartitionAndFormat"), "{members:?}");
    rig.only_touched(&sdb_drive());
}

#[test]
fn changes_of_the_person_are_kept() {
    let (rig, _) = made();
    let at = folder(&rig);
    fs::write(at.join("EFI/OC/config.plist"), "my own").unwrap();
    let files = newer();
    let result = update(&rig, &files, &Stop::default(), &|_| {}).unwrap();
    let kept = result.kept_old.clone().unwrap();
    assert_eq!(fs::read(at.join(&kept).join("OC/config.plist")).unwrap(), b"my own");
    assert_eq!(on_stick(&at, "EFI/"), efi(&files));
    assert_eq!(result.messages()[1].as_str(), "usb.done.keptOld");
}

/// Sticks of older versions don't have it, and a newer one takes the place of the old one.
#[test]
fn the_program_for_macos_comes_along() {
    let (rig, _) = made();
    let at = folder(&rig);
    assert!(!at.join(PROGRAM).exists());
    // The stick stays plugged in after each update.
    for member in ["PowerOff", "Eject"] {
        rig.fake.world().errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
    }
    for tag in ["two, and longer than the next one", "three"] {
        let mut files = startup_files(tag);
        files.push((PROGRAM, tag.into()));
        update(&rig, &Files::with(files, BuildProfile::Install), &Stop::default(), &|_| {}).unwrap();
        assert_eq!(fs::read_to_string(at.join(PROGRAM)).unwrap(), tag);
    }
    // Files that were changed in the editor of an older version bring none. The one on the stick still works.
    update(&rig, &Files::new(), &Stop::default(), &|_| {}).unwrap();
    assert_eq!(fs::read_to_string(at.join(PROGRAM)).unwrap(), "three");
    // The one for the graphics is on the stick only as long as the files need it.
    let mut files = startup_files("four");
    files.push((GRAPHICS, "four".into()));
    update(&rig, &Files::with(files, BuildProfile::Install), &Stop::default(), &|_| {}).unwrap();
    assert_eq!(fs::read_to_string(at.join(GRAPHICS)).unwrap(), "four");
    update(&rig, &Files::new(), &Stop::default(), &|_| {}).unwrap();
    assert!(!at.join(GRAPHICS).exists() && at.join(PROGRAM).exists());
    // Somebody else's folder is not ours to remove.
    fs::remove_file(at.join(PROGRAM)).unwrap();
    write(&at.join(PROGRAM).join("x"), "keep");
    let error = update(&rig, &newer(), &Stop::default(), &|_| {}).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-UPDATE", StickState::NothingChanged));
}

/// Test 57, and a marker that is not complete.
#[test]
fn a_copied_marker_does_not_count() {
    let (rig, files) = made();
    let marker = fs::read(folder(&rig).join("hackbook-usb.json")).unwrap();
    let other = Rig::new(stick("sdb", vec![fat(&["EFI/OC/config.plist"])]));
    write(&folder(&other).join("hackbook-usb.json"), &marker);
    let (id, view) = look(&other);
    assert_eq!(view.contents, Some(Contents::HasFiles));
    assert_eq!(other.sticks.confirm(&id, Choice::Update).unwrap_err().code(), "US-UPDATE");

    let text = String::from_utf8(marker).unwrap().replace("complete", "incomplete");
    write(&folder(&rig).join("hackbook-usb.json"), text);
    assert_eq!(look(&rig).1.contents, Some(Contents::HasFiles));
    assert_eq!(update(&rig, &files, &Stop::default(), &|_| {}).unwrap_err().code(), "US-UPDATE");
}

/// Apple's files stay on the stick, so they have to be the right ones.
#[test]
fn another_macos_needs_a_new_stick() {
    let (rig, mut files) = made();
    files.build.info.release = MacRelease::Sonoma;
    let error = update(&rig, &files, &Stop::default(), &|_| {}).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-UPDATE", StickState::NothingChanged));
    assert_eq!(rig.fake.members(), ["Mount", "Unmount"], "only the look");
}

/// Somebody else's folder with one of our names is not touched.
#[test]
fn left_overs_are_not_removed() {
    let (rig, files) = made();
    write(&folder(&rig).join("EFI.new/x"), "x");
    let error = update(&rig, &files, &Stop::default(), &|_| {}).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-UPDATE", StickState::NothingChanged));
    assert!(folder(&rig).join("EFI.new/x").exists());
}

/// Stopping brings the old files back at once.
#[test]
fn a_stopped_update_changes_nothing() {
    // With only another guide, the guide alone tells the new state from the old one.
    let jobs = [Step::CopyStartup, Step::CheckCopy].map(|step| [(step, newer()), (step, other_drive())]);
    for (step, files) in jobs.into_iter().flatten() {
        let (rig, old) = made();
        let stop = Stop::default();
        let error = update(&rig, &files, &stop, &|event| {
            if event.step == step {
                stop.request();
            }
        })
        .unwrap_err();
        assert_eq!((error.problem, error.state), (Problem::Stopped, StickState::NothingChanged), "{step:?}");
        assert_eq!(on_stick(&folder(&rig), "EFI"), efi(&old));
        assert!(guide(&folder(&rig)).contains("drive one") && tidy(&folder(&rig)));
        assert_eq!(look(&rig).1.contents, Some(Contents::MadeByUs));
    }
}

/// The programs belong to the files: a guide that names one must find it.
#[test]
fn a_stopped_update_leaves_the_programs_alone() {
    let with = |tag: &str, programs: &[&'static str]| {
        let mut files = startup_files(tag);
        files.extend(programs.iter().map(|name| (*name, format!("{name} {tag}").into_bytes())));
        Files::with(files, BuildProfile::Install)
    };
    // Everything new was written already, and nothing has changed places yet.
    for (step, state) in [(Step::CopyStartup, StepState::Done), (Step::CheckCopy, StepState::Running)] {
        let (rig, _) = made();
        let at = folder(&rig);
        for member in ["PowerOff", "Eject"] {
            rig.fake.world().errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
        }
        update(&rig, &with("two", &[PROGRAM, GRAPHICS]), &Stop::default(), &|_| {}).unwrap();
        let before = contents(&at);
        assert!(at.join(GRAPHICS).exists());
        let stop = Stop::default();
        let error = update(&rig, &with("three", &[PROGRAM]), &stop, &|event| {
            if event.step == step && event.state == state {
                stop.request();
            }
        })
        .unwrap_err();
        assert_eq!((error.problem, error.state), (Problem::Stopped, StickState::NothingChanged), "{step:?}");
        assert_eq!(contents(&at), before, "{step:?}");
        update(&rig, &with("three", &[PROGRAM]), &Stop::default(), &|_| {}).unwrap();
        assert!(tidy(&at) && !at.join(GRAPHICS).exists());
        assert_eq!(fs::read_to_string(at.join(PROGRAM)).unwrap(), format!("{PROGRAM} three"));
    }
}

/// Test 56, for every moment: the stick is pulled out before call number n and put back in.
/// Afterwards it is as before, or it can be repaired, and then it is complete.
#[test]
fn an_interrupted_update_can_be_repaired() {
    interrupted(newer(), "drive two");
}

#[test]
fn an_interrupted_update_of_only_the_guide_can_be_repaired() {
    interrupted(other_drive(), "drive three");
}

fn interrupted(new: Files, new_guide: &str) {
    let same_startup = efi(&new) == efi(&Files::new());
    let mut repaired = Vec::new();
    for at in 0.. {
        let (rig, old) = made();
        let (id, _) = look(&rig);
        let confirmed = rig.sticks.confirm(&id, Choice::Update).unwrap();
        let builds = new.builds();
        let load = Load::new(&builds, &new.build, new.recovery.as_ref()).unwrap();
        let place = folder(&rig);
        {
            let mut world = rig.fake.world();
            world.count = 0;
            world.hook = Some(Box::new(move |world, index, _| {
                if index == at {
                    world.pull("sdb");
                }
            }));
        }
        let result = rig.sticks.update(confirmed, &load, &Stop::default(), &|_| {});
        rig.fake.world().hook = None;
        let pulled = place.with_extension("pulled");
        if !pulled.exists() {
            result.unwrap();
            break;
        }
        // Put it back in: the same files on the same partition.
        let marker = fs::read_to_string(pulled.join("hackbook-usb.json")).unwrap();
        let uuid = marker.split("\"partition\": \"").nth(1).unwrap().split('"').next().unwrap().to_owned();
        rig.fake.plug(stick("sdb", vec![Vol { label: "MACSETUP", size: 17_179_869_184, ..fat(&[]) }]));
        let device = std::os::unix::fs::MetadataExt::dev(&fs::metadata(&pulled).unwrap());
        {
            let mut world = rig.fake.world();
            let part = block("sdb1");
            world.set(&part, PARTITION, "UUID", uuid.into());
            world.set(&part, BLOCK, "DeviceNumber", device.into());
            let text = format!("{}:{}", rustix::fs::major(device), rustix::fs::minor(device));
            write(&world.root.join("sys/block/sdb/sdb1/dev"), text);
            let place = world.folder("sdb");
            fs::remove_dir(&place).unwrap();
            fs::rename(&pulled, &place).unwrap();
        }
        let (id, view) = look(&rig);
        let place = folder(&rig);
        if view.contents == Some(Contents::HalfUpdated) {
            let error = result.unwrap_err();
            assert_eq!(error.state, StickState::HalfUpdated, "{at}");
            assert_eq!(rig.sticks.confirm(&id, Choice::Update).unwrap_err().code(), "US-UPDATE");
            let confirmed = rig.sticks.confirm(&id, Choice::Repair).unwrap();
            let made = rig.sticks.repair(confirmed, &Stop::default(), &|_| {}).unwrap();
            // Nobody has changed anything, so nothing may be said about that.
            assert_eq!((&made.kept_old, &made.aside, made.incomplete), (&None, &None, false), "{at}");
            // The job before was cut short by a stick that was gone.
            assert!(made.unsteady, "{at}");
            let what = made.what;
            assert_eq!(what == MadeWhat::RepairedNew, guide(&folder(&rig)).contains(new_guide), "{at}");
            repaired.push(what);
        }
        let now = on_stick(&place, "EFI");
        assert!(now == efi(&old) || now == efi(&new), "{at}: {:?}", now.iter().map(|(path, _)| path).collect::<Vec<_>>());
        let told = guide(&place);
        assert!(told.contains("drive one") || told.contains(new_guide), "{at}: {told}");
        assert!(same_startup || told.contains(new_guide) == (now == efi(&new)), "{at}: the guide does not belong to the startup files");
        assert!(tidy(&place), "{at}");
        let marker = fs::read_to_string(place.join("hackbook-usb.json")).unwrap();
        assert!(marker.contains("\"complete\""), "{at}");
    }
    assert!(repaired.contains(&MadeWhat::RepairedOld) && repaired.contains(&MadeWhat::RepairedNew), "{repaired:?}");
}

/// The worst moment: the old folder has moved away and the new one is not there yet.
#[test]
fn the_old_folder_is_brought_back() {
    let (rig, old) = made();
    let at = folder(&rig);
    let mut marker: serde_json::Value = serde_json::from_slice(&fs::read(at.join("hackbook-usb.json")).unwrap()).unwrap();
    marker["state"] = "updating".into();
    let before = marker["efiHash"].clone();
    marker["update"] = serde_json::json!({ "before": before, "after": "00".repeat(32), "buildId": "x", "appVersion": "1" });
    fs::write(at.join("hackbook-usb.json"), marker.to_string()).unwrap();
    fs::rename(at.join("EFI"), at.join("EFI.old")).unwrap();
    write(&at.join("EFI.new/OC/half"), "x");
    let (id, view) = look(&rig);
    assert_eq!(view.contents, Some(Contents::HalfUpdated));
    let confirmed = rig.sticks.confirm(&id, Choice::Repair).unwrap();
    assert_eq!(rig.sticks.repair(confirmed, &Stop::default(), &|_| {}).unwrap().what, MadeWhat::RepairedOld);
    assert_eq!(on_stick(&at, "EFI"), efi(&old));
}

/// The files for another drive are the same but for the guide.
#[test]
fn the_guide_for_another_drive_replaces_the_old_one() {
    let (rig, _) = made();
    let (at, files) = (folder(&rig), other_drive());
    update(&rig, &files, &Stop::default(), &|_| {}).unwrap();
    assert!(guide(&at).contains("drive three") && tidy(&at));
    assert_eq!(on_stick(&at, "EFI"), efi(&files));
}

/// If the new guide is lost, the old one goes all the same.
#[test]
fn no_guide_is_better_than_a_wrong_one() {
    let (rig, _) = made();
    let (at, files) = (folder(&rig), newer());
    let mut marker: serde_json::Value = serde_json::from_slice(&fs::read(at.join("hackbook-usb.json")).unwrap()).unwrap();
    let before = marker["efiHash"].clone();
    // The stick stays plugged in.
    for member in ["PowerOff", "Eject"] {
        rig.fake.world().errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
    }
    update(&rig, &files, &Stop::default(), &|_| {}).unwrap();
    let after = serde_json::from_slice::<serde_json::Value>(&fs::read(at.join("hackbook-usb.json")).unwrap()).unwrap()["efiHash"].clone();
    marker["state"] = "updating".into();
    marker["update"] = serde_json::json!({ "before": before, "after": after, "guide": "11".repeat(32), "buildId": "x", "appVersion": "1" });
    fs::write(at.join("hackbook-usb.json"), marker.to_string()).unwrap();
    fs::write(at.join("START HERE.html"), "erase drive one").unwrap();
    let (id, _) = look(&rig);
    let confirmed = rig.sticks.confirm(&id, Choice::Repair).unwrap();
    assert_eq!(rig.sticks.repair(confirmed, &Stop::default(), &|_| {}).unwrap().what, MadeWhat::RepairedNew);
    assert!(!at.join("START HERE.html").exists());
}

/// One call fails, at every place of the job. What is told about the stick is what is true.
#[test]
fn a_call_that_fails_late_is_told_as_it_is() {
    late(false);
}

/// The same after a change of the person. The second try must not forget where the first has kept it.
#[test]
fn what_was_kept_is_named_after_a_second_try_too() {
    late(true);
}

fn late(mine: bool) {
    let new = newer();
    for at in 0.. {
        let (rig, _) = made();
        if mine {
            fs::write(folder(&rig).join("EFI/OC/config.plist"), "my own").unwrap();
        }
        let old = on_stick(&folder(&rig), "EFI/");
        let (id, _) = look(&rig);
        let confirmed = rig.sticks.confirm(&id, Choice::Update).unwrap();
        let builds = new.builds();
        let load = Load::new(&builds, &new.build, new.recovery.as_ref()).unwrap();
        let reached = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        {
            let to = reached.clone();
            let mut world = rig.fake.world();
            world.count = 0;
            world.hook = Some(Box::new(move |world, index, _| {
                world.errors.clear();
                if index == at {
                    to.store(true, std::sync::atomic::Ordering::SeqCst);
                    for member in ["Mount", "Unmount", "GetManagedObjects", "Get"] {
                        world.errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
                    }
                }
            }));
        }
        let result = rig.sticks.update(confirmed, &load, &Stop::default(), &|_| {});
        let mut world = rig.fake.world();
        world.hook = None;
        world.errors.clear();
        let place = world.folder("sdb");
        drop(world);
        if !reached.load(std::sync::atomic::Ordering::SeqCst) {
            result.unwrap();
            break;
        }
        // The stick was let go in between, or it is still there.
        let marker = fs::read_to_string(place.join("hackbook-usb.json")).unwrap();
        let now = on_stick(&place, "EFI/");
        match result {
            Ok(made) => {
                assert!(marker.contains("\"complete\"") && now == efi(&new) && guide(&place).contains("drive two"), "{at}");
                assert_eq!((made.kept_old.is_some(), made.aside), (mine, None), "{at}");
                assert!(made.kept_old.is_none_or(|kept| fs::read(place.join(kept).join("OC/config.plist")).unwrap() == b"my own"), "{at}");
            }
            Err(error) if error.state == StickState::NothingChanged => {
                assert!(marker.contains("\"complete\"") && now == old && guide(&place).contains("drive one"), "{at} {error:?}");
            }
            Err(error) => assert!(error.state == StickState::HalfUpdated && marker.contains("\"updating\""), "{at} {error:?}"),
        }
    }
}

// --- repairs of what is half done ---------------------------------------------

/// An update that was cut short right after the folders have changed places: `EFI` is new and `EFI.old` is the old one.
/// Gives the folder of the stick.
fn half(new: &Files) -> (Rig, PathBuf) {
    let (rig, old) = made();
    let at = folder(&rig);
    stay(&rig);
    let read = || serde_json::from_slice::<serde_json::Value>(&fs::read(at.join("hackbook-usb.json")).unwrap()).unwrap();
    let mut marker = read();
    marker["buildId"] = "the old build".into();
    update(&rig, new, &Stop::default(), &|_| {}).unwrap();
    let after = read();
    let files = new.expected();
    let hash_of = |name: &str| files.get(name).map(|bytes| serde_json::to_value(hash(bytes)).unwrap());
    let programs: serde_json::Map<_, _> = hackbook_build::FOR_MACOS.iter().filter_map(|name| Some(((*name).to_owned(), hash_of(name)?))).collect();
    marker["state"] = "updating".into();
    marker["update"] = serde_json::json!({
        "before": marker["efiHash"], "after": after["efiHash"], "guide": hash_of("START HERE.html"), "programs": programs,
        "buildId": "the new build", "appVersion": "1",
    });
    fs::write(at.join("hackbook-usb.json"), marker.to_string()).unwrap();
    for (path, bytes) in efi(&old) {
        write(&at.join(path.replacen("EFI/", "EFI.old/", 1)), bytes);
    }
    (rig, at)
}

/// The stick stays plugged in after a job.
fn stay(rig: &Rig) {
    for member in ["PowerOff", "Eject"] {
        rig.fake.world().errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
    }
}

fn repair(rig: &Rig) -> Result<Made, UsbError> {
    let (id, view) = look(rig);
    assert_eq!(view.contents, Some(Contents::HalfUpdated));
    let confirmed = rig.sticks.confirm(&id, Choice::Repair).unwrap();
    rig.sticks.repair(confirmed, &Stop::default(), &|_| {})
}

/// Which files are on it now decides what the window remembers.
#[test]
fn a_repair_names_the_files_that_are_there() {
    let (rig, _) = half(&newer());
    let made = repair(&rig).unwrap();
    assert_eq!((made.what, made.build_id.as_str(), made.release, made.whole), (MadeWhat::RepairedNew, "the new build", MacRelease::Sequoia, false));

    let (rig, at) = half(&newer());
    fs::write(at.join("EFI/OC/OpenCore.efi"), "damaged").unwrap();
    let made = repair(&rig).unwrap();
    assert_eq!((made.what, made.build_id.as_str()), (MadeWhat::RepairedOld, "the old build"));
}

/// The old folder goes step by step. If that is cut short, the rest is no change of a person.
#[test]
fn an_old_folder_that_is_half_removed_is_no_change_of_the_person() {
    for lost in [None, Some("OC/OpenCore.efi")] {
        let (rig, at) = half(&newer());
        fs::rename(at.join("EFI.old"), at.join("EFI.new")).unwrap();
        if let Some(lost) = lost {
            fs::remove_file(at.join("EFI.new").join(lost)).unwrap();
        }
        let made = repair(&rig).unwrap();
        assert_eq!((made.what, &made.kept_old, &made.aside), (MadeWhat::RepairedNew, &None, &None), "{lost:?}");
        assert!(tidy(&at) && !at.join("EFI.backup-1").exists());
    }
}

/// The new folder is damaged, or a system has put a file into it. The old one is whole, so it comes back.
#[test]
fn a_damaged_new_folder_gives_way_to_the_old_one() {
    let changes: [fn(&std::path::Path); 3] = [
        |efi| fs::write(efi.join("OC/OpenCore.efi"), "damaged").unwrap(),
        |efi| fs::remove_file(efi.join("BOOT/BOOTx64.efi")).unwrap(),
        |efi| fs::write(efi.join("OC/.DS_Store"), "x").unwrap(),
    ];
    for change in changes {
        let (rig, at) = half(&newer());
        change(&at.join("EFI"));
        let made = repair(&rig).unwrap();
        assert_eq!((made.what, made.aside.as_deref(), &made.kept_old), (MadeWhat::RepairedOld, Some("EFI.backup-1"), &None));
        assert!(made.messages().iter().any(|key| key.as_str() == "usb.done.setAside"));
        assert_eq!(on_stick(&at, "EFI/"), efi(&Files::new()));
        assert!(at.join("EFI.backup-1/OC").is_dir() && tidy(&at));
        assert_eq!(look(&rig).1.contents, Some(Contents::MadeByUs));
    }
    // If the old one is damaged too, nothing is moved.
    let (rig, at) = half(&newer());
    fs::write(at.join("EFI/OC/OpenCore.efi"), "damaged").unwrap();
    fs::write(at.join("EFI.old/OC/OpenCore.efi"), "damaged").unwrap();
    let before = contents(&at);
    let error = repair(&rig).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-UPDATE", StickState::HalfUpdated));
    assert_eq!(contents(&at), before);
}

/// The new folder is whole, so only the old one makes way.
#[test]
fn an_old_folder_that_is_damaged_is_set_aside() {
    let (rig, at) = half(&newer());
    fs::write(at.join("EFI.old/OC/OpenCore.efi"), "damaged").unwrap();
    let made = repair(&rig).unwrap();
    assert_eq!((made.what, made.aside.as_deref(), &made.kept_old), (MadeWhat::RepairedNew, Some("EFI.backup-1"), &None));
    assert!(at.join("EFI.backup-1/OC/OpenCore.efi").exists() && tidy(&at));
}

/// A program that is neither the new one nor whole must not stay, and the person hears of it.
#[test]
fn what_is_lost_is_told_after_a_repair() {
    const LIST: &str = "CHECK IN MACOS.html";
    let new = || {
        let mut files = startup_files("two");
        files.extend([PROGRAM, GRAPHICS, LIST].map(|name| (name, format!("{name} two").into_bytes())));
        Files::with(files, BuildProfile::Install)
    };
    for (damaged, gone, stays) in [(GRAPHICS, &[GRAPHICS, LIST][..], PROGRAM), (LIST, &[GRAPHICS, LIST], PROGRAM), ("START HERE.html", &["START HERE.html"], LIST)] {
        let (rig, at) = half(&new());
        fs::write(at.join(damaged), "of other files").unwrap();
        let made = repair(&rig).unwrap();
        assert!(made.incomplete && made.messages().iter().any(|key| key.as_str() == "usb.done.incomplete"), "{damaged}");
        assert!(gone.iter().all(|name| !at.join(name).exists()) && at.join(stays).exists(), "{damaged}");
    }
    // The one that copies works with any startup files.
    let (rig, at) = half(&new());
    fs::write(at.join(PROGRAM), "an older one").unwrap();
    assert!(!repair(&rig).unwrap().incomplete && at.join(PROGRAM).exists());
    // The new one is still under its second name.
    let (rig, at) = half(&new());
    fs::rename(at.join(GRAPHICS), at.join(format!("{GRAPHICS}.new"))).unwrap();
    fs::write(at.join(GRAPHICS), "an older one").unwrap();
    assert!(!repair(&rig).unwrap().incomplete);
    assert_eq!(fs::read_to_string(at.join(GRAPHICS)).unwrap(), format!("{GRAPHICS} two"));
}

/// Sticks of 1.3 don't have the file from which the start menu knows the picture of the installer.
#[test]
fn the_picture_of_the_installer_comes_along() {
    const PICTURE: &str = "com.apple.recovery.boot/.contentFlavour";
    let mut files = startup_files("two");
    files.push((PICTURE, b"Sequoia:Apple".to_vec()));
    let files = Files::with(files, BuildProfile::Install);
    let (rig, _) = made();
    let at = folder(&rig);
    stay(&rig);
    assert!(!at.join(PICTURE).exists());
    update(&rig, &files, &Stop::default(), &|_| {}).unwrap();
    assert_eq!(fs::read(at.join(PICTURE)).unwrap(), b"Sequoia:Apple");
    // One that is there stays.
    fs::write(at.join(PICTURE), "my own").unwrap();
    update(&rig, &files, &Stop::default(), &|_| {}).unwrap();
    assert_eq!(fs::read(at.join(PICTURE)).unwrap(), b"my own");
    // Without the folder there is nothing to show, and an update is not less good for that.
    fs::remove_dir_all(at.join("com.apple.recovery.boot")).unwrap();
    assert_eq!(update(&rig, &files, &Stop::default(), &|_| {}).unwrap().what, MadeWhat::Updated);
    assert!(!at.join("com.apple.recovery.boot").exists());
}
