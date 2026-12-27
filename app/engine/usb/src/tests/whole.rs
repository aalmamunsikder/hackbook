//! A stick with the whole installer of macOS on a second partition.

use std::cell::Cell;
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use hackbook_offline::{made_up, Installer};

use super::fake::*;
use super::rig::*;
use crate::*;

/// Beside the files of a build. Larger than what may wait in the memory of the system.
pub fn installer(files: &Files) -> Installer {
    let image: Vec<u8> = (0..70_000_000_u32).map(|n| (n % 241) as u8).collect();
    let at = files.folder.0.join("InstallAssistant.pkg");
    write(&at, made_up::package("Install macOS Sequoia.app", &image));
    Installer::read(&at, 1_798_000_000).unwrap()
}

/// Everything that the installer writes is there, and in its place.
pub fn is_whole(area: &Path, installer: &Installer) {
    let found = fs::read(area).unwrap();
    assert_eq!(found.len() as u64, installer.size());
    installer
        .write(&mut |at: u64, bytes: &[u8]| {
            assert!(found[at as usize..].starts_with(bytes), "{at}");
            Ok(())
        })
        .unwrap();
}

fn make(rig: &Rig, files: &Files, installer: &Installer, stop: &Stop, listener: &dyn Fn(&StickEvent)) -> Result<Made, UsbError> {
    let builds = files.builds();
    let load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap().with_installer(installer).unwrap();
    rig.sticks.make(rig.confirm(), &load, stop, listener)
}

fn new() -> (Rig, Files, Installer) {
    let files = Files::new();
    let installer = installer(&files);
    (Rig::new(stick("sdb", vec![fat(&["Holiday.jpg"])])), files, installer)
}

const NO: &str = "org.freedesktop.UDisks2.Error.NotAuthorizedDismissed";

#[test]
fn both_partitions_are_written_and_read_back() {
    let (rig, files, installer) = new();
    let drive = sdb_drive();
    let bytes = Cell::new((0, 0));
    let made = make(&rig, &files, &installer, &Stop::default(), &|event| {
        if event.state == StepState::Done {
            match event.step {
                Step::CopyMacos => bytes.set((event.total.unwrap(), bytes.get().1)),
                Step::CheckCopy => bytes.set((bytes.get().0, event.total.unwrap())),
                _ => {}
            }
        }
    });
    assert!(made.unwrap().released);
    assert!(bytes.get().0 > installer.bytes() && bytes.get().1 > bytes.get().0);
    rig.only_touched(&drive);
    let world = rig.fake.world();
    is_whole(&world.area("sdb"), &installer);
    let mut found = contents(&world.folder("sdb"));
    let marker = String::from_utf8(found.remove("hackbook-usb.json").unwrap()).unwrap();
    assert!(marker.contains("\"complete\"") && marker.contains("\"area\""), "{marker}");
    assert_eq!(found, files.expected());
    // The password first, then the erase, and the second partition right behind the first.
    let calls: Vec<&str> = world.calls.iter().map(|call| call.member.as_str()).filter(|member| !member.ends_with("ount")).collect();
    assert_eq!(calls, ["OpenDevice", "Format", "CreatePartitionAndFormat", "CreatePartition", "OpenDevice", "PowerOff"]);
    let first = partition_size(32_000_000_000, installer.size());
    let second = world.calls.iter().find(|call| call.member == "CreatePartition").unwrap();
    for value in [PART_START + first, installer.size()] {
        assert!(second.sent.contains(&value.to_string()), "{second:?}");
    }
}

#[test]
fn without_the_password_nothing_is_erased() {
    let (rig, files, installer) = new();
    rig.fake.world().errors.insert("OpenDevice", NO);
    let error = make(&rig, &files, &installer, &Stop::default(), &|_| {}).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-PASSWORD", StickState::NothingChanged));
    assert!(!rig.fake.members().contains(&"Format".into()));
    assert!(rig.fake.world().folder("sdb").join("Holiday.jpg").exists());
    // Without the whole installer nobody asks.
    rig.make(&files).unwrap();
}

/// The question for the password can be open for as long as the person likes, and files can come meanwhile.
#[test]
fn files_that_come_while_the_password_is_asked_are_not_erased() {
    let (rig, files, installer) = new();
    rig.fake.world().hook = Some(Box::new(|world, _, member| {
        if member == "OpenDevice" {
            write(&world.folder("sdb").join("New.jpg"), "new");
        }
    }));
    let error = make(&rig, &files, &installer, &Stop::default(), &|_| {}).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-NEWFILES", StickState::NothingChanged));
    let folder = rig.fake.world().folder("sdb");
    assert!(folder.join("New.jpg").exists() && folder.join("Holiday.jpg").exists());
}

/// The system remembers the answer only for some minutes.
#[test]
fn a_password_that_is_refused_later_leaves_a_stick_that_does_not_start() {
    let (rig, files, installer) = new();
    let mut asked = 0;
    rig.fake.world().hook = Some(Box::new(move |world, _, member| {
        asked += u32::from(member == "OpenDevice");
        if asked == 2 {
            world.errors.insert("OpenDevice", NO);
        }
    }));
    let error = make(&rig, &files, &installer, &Stop::default(), &|_| {}).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-PASSWORD", StickState::PartlyWritten));
    assert!(!rig.fake.world().folder("sdb").join("EFI/BOOT/BOOTx64.efi").exists());
}

/// Changes one byte of the second partition when the check of the copy begins.
fn flip(area: &Path) {
    let mut file = fs::File::options().write(true).open(area).unwrap();
    // In the image, and never the same byte twice.
    file.seek(SeekFrom::Start(40_000_000)).unwrap();
    file.write_all(&[0xFF; 3]).unwrap();
}

#[test]
fn a_wrong_byte_is_found_and_written_again() {
    let (rig, files, installer) = new();
    let area = rig.fake.world().area("sdb");
    let once = Mutex::new(false);
    let made = make(&rig, &files, &installer, &Stop::default(), &|event| {
        if event.step == Step::CheckCopy && !std::mem::replace(&mut *once.lock().unwrap(), true) {
            flip(&area);
        }
    });
    let made = made.unwrap();
    assert!(made.unsteady && made.whole);
    is_whole(&area, &installer);
}

#[test]
fn stopping_and_pulling_out_while_the_installer_is_written() {
    let (rig, files, installer) = new();
    let stop = Stop::default();
    let stopped = make(&rig, &files, &installer, &stop, &|event| {
        if event.item.as_deref() == Some("Install macOS Sequoia.app") {
            assert!(stop.request());
        }
    });
    // A very fast computer may be done before the first event with this name.
    if let Err(error) = stopped {
        assert_eq!((error.code(), error.state), ("US-STOPPED", StickState::PartlyWritten));
        assert!(!rig.fake.world().folder("sdb").join("EFI/BOOT/BOOTx64.efi").exists());
    }

    let (rig, files, installer) = new();
    let fake = Arc::new(rig.fake);
    let sticks = rig.sticks;
    let rig = Rig { sticks, clock: rig.clock, fake: Arc::try_unwrap(fake).ok().unwrap() };
    let count = Cell::new(0);
    let error = make(&rig, &files, &installer, &Stop::default(), &|event| {
        if event.step == Step::CopyMacos {
            count.set(count.get() + 1);
            if count.get() == 1 {
                rig.fake.world().pull("sdb");
            }
        }
    });
    assert_eq!(error.unwrap_err().problem, Problem::Removed);
}

/// The volume is finished, so the desktop opens it, and then the stick can't be let go at once.
#[test]
fn a_volume_that_the_desktop_opened_is_closed_again() {
    let (rig, files, installer) = new();
    rig.fake.world().hook = Some(Box::new(|world, _, member| {
        let second = block("sdb2");
        if member == "PowerOff" && world.objects[&second][BLOCK]["IdType"] == "".into() {
            world.add_files(second, &Vol { kind: "hfsplus", ..fat(&["go"]) });
            world.errors.extend([("PowerOff", "org.freedesktop.UDisks2.Error.DeviceBusy"), ("Eject", "org.freedesktop.UDisks2.Error.DeviceBusy")]);
        } else if member == "Unmount" && !world.errors.is_empty() {
            world.errors.clear();
        }
    }));
    assert!(make(&rig, &files, &installer, &Stop::default(), &|_| {}).unwrap().released);
    let unmounted = rig.fake.world().calls.iter().any(|call| call.member == "Unmount" && call.object.ends_with("sdb2"));
    assert!(unmounted);
}

/// The startup files can be replaced, and the installer stays.
#[test]
fn a_whole_stick_is_ours_and_can_be_updated() {
    let (rig, files, installer) = new();
    for member in ["PowerOff", "Eject"] {
        rig.fake.world().errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
    }
    assert!(!make(&rig, &files, &installer, &Stop::default(), &|_| {}).unwrap().released);
    rig.fake.world().errors.clear();
    let id = rig.id();
    let look = rig.sticks.look(&id).unwrap();
    assert_eq!((look.contents, look.whole), (Some(Contents::MadeByUs), true));

    let newer = Files::with(startup_files("two"), hackbook_types::BuildProfile::Install);
    let builds = newer.builds();
    let load = Load::new(&builds, &newer.build, newer.recovery.as_ref()).unwrap();
    let confirmed = rig.sticks.confirm(&id, Choice::Update).unwrap();
    assert_eq!(rig.sticks.update(confirmed, &load, &Stop::default(), &|_| {}).unwrap().what, MadeWhat::Updated);
    let world = rig.fake.world();
    assert_eq!(fs::read(world.folder("sdb").join("EFI/OC/OpenCore.efi")).unwrap(), b"opencore two");
    assert!(fs::read_to_string(world.folder("sdb").join("hackbook-usb.json")).unwrap().contains("\"signed\": true"));
    is_whole(&world.area("sdb"), &installer);
}

/// Up to 1.3.0 the installer had no signature from Apple, and macOS refused it. The marker said nothing about that.
#[test]
fn a_stick_of_an_older_hackbook_does_not_count_as_whole() {
    let (rig, files, installer) = new();
    for member in ["PowerOff", "Eject"] {
        rig.fake.world().errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
    }
    make(&rig, &files, &installer, &Stop::default(), &|_| {}).unwrap();
    let look = rig.sticks.look(&rig.id()).unwrap();
    assert_eq!((look.whole, look.refused), (true, false));
    let marker = rig.fake.world().folder("sdb").join("hackbook-usb.json");
    let text = fs::read_to_string(&marker).unwrap();
    let old = text.replace("  \"signed\": true,\n", "");
    assert_ne!(old, text);
    fs::write(&marker, old).unwrap();
    let look = rig.sticks.look(&rig.id()).unwrap();
    assert_eq!((look.contents, look.whole, look.refused), (Some(Contents::MadeByUs), false, true));
}

/// Somebody has put another partition in the place of ours.
#[test]
fn another_second_partition_is_not_ours() {
    let (rig, files, installer) = new();
    for member in ["PowerOff", "Eject"] {
        rig.fake.world().errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
    }
    make(&rig, &files, &installer, &Stop::default(), &|_| {}).unwrap();
    rig.fake.world().set(&block("sdb2"), PARTITION, "UUID", "11111111-2222-4333-8444-555555555555".into());
    let look = rig.sticks.look(&rig.id()).unwrap();
    assert_eq!((look.contents, look.whole), (Some(Contents::CannotRead), false));
}
