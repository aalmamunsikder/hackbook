//! The erase: 07, 7.5, and tests 45, 47, 50 and 55.

use std::cell::RefCell;
use std::fs;
use std::time::Duration;

use hackbook_types::DataState;

use super::fake::*;
use super::rig::*;
use crate::*;

fn with_files() -> Spec {
    stick("sdb", vec![fat(&["Holiday/1.jpg"])])
}

/// The whole job, with exactly the calls that it may make.
#[test]
fn a_new_stick_from_start_to_end() {
    let rig = Rig::new(with_files());
    let files = Files::new();
    let events = RefCell::new(Vec::new());
    let made = rig.make_with(&files, &Stop::default(), &|event| events.borrow_mut().push(event.clone())).unwrap();
    assert_eq!(made, steady(MadeWhat::NewStick, &files));

    let calls = rig.fake.world().calls.clone();
    let members: Vec<&str> = calls.iter().map(|call| call.member.as_str()).collect();
    assert_eq!(
        members,
        ["Unmount", "Format", "CreatePartitionAndFormat", "Unmount", "Mount", "Unmount", "Mount",
            // The marker says "complete" only now, and is read back too.
            "Unmount", "Mount", "Unmount", "Mount", "Unmount", "PowerOff"]
    );
    rig.only_touched(&sdb_drive());
    let (disk, part) = (block("sdb").to_string(), block("sdb1").to_string());
    assert_eq!((&calls[0].object, &calls[1].object, &calls[2].object, &calls[4].object), (&part, &disk, &disk, &part));
    let sent: String = calls.iter().map(|call| call.sent.as_str()).collect();
    for never in ["force", "tear-down", "mkfs-args", "erase", "take-ownership"] {
        assert!(!sent.contains(never), "{never}: {sent}");
    }
    assert!(calls[1].sent.contains("\"gpt\""));
    for part in ["1048576", "17179869184", "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7", "vfat", "MACSETUP", "partition-uuid"] {
        assert!(calls[2].sent.contains(part), "{part}: {}", calls[2].sent);
    }
    assert!(calls[4].sent.contains("nosuid,nodev,noexec") && !calls[4].sent.contains(",ro"));
    assert!(calls[6].sent.contains("nosuid,nodev,noexec,ro"));

    // Every file is there, nothing else, and the marker.
    let mut found = contents(&rig.fake.world().folder("sdb"));
    let marker = String::from_utf8(found.remove("hackbook-usb.json").unwrap()).unwrap();
    assert_eq!(found, files.expected());
    assert!(marker.contains("\"state\": \"complete\"") && !marker.contains("MADEUPSERIAL"), "{marker}");
    assert!(rig.fake.may_sleep());

    // Every step begins and ends, and the bytes are the real ones.
    let events = events.into_inner();
    for step in Step::ALL {
        let own: Vec<_> = events.iter().filter(|event| event.step == step).collect();
        assert_eq!((own[0].state, own.last().unwrap().state), (StepState::Running, StepState::Done), "{step:?}");
        assert!(own.windows(2).all(|pair| pair[0].done <= pair[1].done));
        assert_eq!(own.last().unwrap().done, own[0].total.unwrap_or(0));
        assert_eq!(own[0].can_stop, !matches!(step, Step::Erase | Step::Finish));
    }
    let all: u64 = files.expected().values().map(|bytes| bytes.len() as u64).sum();
    assert_eq!(events.iter().find(|event| event.step == Step::CheckCopy).unwrap().total, Some(all));
    let text = serde_json::to_string(&events).unwrap() + &format!("{events:?}{made:?}");
    for secret in [SERIAL, "/dev", "sdb", "Holiday", rig.fake.folder.0.to_str().unwrap()] {
        assert!(!text.contains(secret), "{secret}");
    }
}

/// Runs a job in which `hook` can do anything before any call.
fn job(files: &Files, hook: impl FnMut(&mut World, usize, &str) + Send + 'static) -> (Rig, Result<Made, UsbError>) {
    let rig = Rig::new(with_files());
    let confirmed = rig.confirm();
    let builds = files.builds();
    let load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap();
    {
        let mut world = rig.fake.world();
        world.calls.clear();
        world.count = 0;
        world.hook = Some(Box::new(hook));
    }
    let result = rig.sticks.make(confirmed, &load, &Stop::default(), &|_| {});
    rig.fake.world().hook = None;
    (rig, result)
}

/// All calls of a job that goes well.
fn all_calls(files: &Files) -> Vec<String> {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let to = seen.clone();
    let (_, result) = job(files, move |_, _, member| to.lock().unwrap().push(member.to_owned()));
    result.unwrap();
    let calls = seen.lock().unwrap().clone();
    calls
}

/// A few files are enough here, because every place in the job gets its own run.
fn few_files() -> Files {
    let files = startup_files("one").into_iter().filter(|(path, _)| path.starts_with("EFI/OC") || path.starts_with("EFI/BOOT"));
    Files::with(files.collect(), hackbook_types::BuildProfile::Daily)
}

/// Test 55, for every single moment of the job: the stick is pulled out right before call
/// number n. After that nothing is changed any more, and the state is told as it is.
#[test]
fn a_stick_can_be_pulled_out_at_any_moment() {
    let files = few_files();
    let calls = all_calls(&files);
    let erase = calls.iter().position(|member| member == "Format").unwrap();
    let release = calls.iter().position(|member| member == "PowerOff").unwrap();
    for at in 0..=release {
        let (rig, result) = job(&files, move |world, index, _| {
            if index == at {
                world.pull("sdb");
            }
        });
        // The last unmount comes after everything was checked. The stick is not there any more, so nobody ejects it.
        if at > calls.iter().rposition(|member| member == "GetManagedObjects").unwrap() {
            let made = result.unwrap();
            assert!(made.gone && made.released, "{at}");
            continue;
        }
        let error = result.unwrap_err();
        assert_eq!(error.problem, Problem::Removed, "{at} {}", calls[at]);
        assert_eq!(error.state == StickState::NothingChanged, at <= erase, "{at} {}: {:?}", calls[at], error.state);
        rig.only_touched(&sdb_drive());
        assert!(rig.fake.may_sleep());
    }
}

/// Test 45: another stick of the same kind takes the place of the chosen one, under the same
/// device name. It gets no changing call at all. Only the call that is already on its way
/// can't be held back (07, 7.5, "Remaining risk").
#[test]
fn a_swapped_stick_is_never_changed() {
    let files = few_files();
    let calls = all_calls(&files);
    let is_changing = |member: &str| !["GetManagedObjects", "Get", "Inhibit"].contains(&member);
    for serial in ["OTHERSERIAL", SERIAL] {
        for at in 0..calls.len() - 2 {
            if is_changing(&calls[at]) {
                continue;
            }
            let before = std::sync::Arc::new(std::sync::Mutex::new(0));
            let to = before.clone();
            let (rig, result) = job(&files, move |world, index, _| {
                if index == at {
                    world.pull("sdb");
                    world.plug(Spec { serial, ..stick("sdb", vec![Vol { mounted: false, ..fat(&["Other/2.jpg"]) }]) });
                    *to.lock().unwrap() = world.calls.len();
                }
            });
            let error = result.unwrap_err();
            assert!(matches!(error.problem, Problem::Removed | Problem::Changed), "{at} {} {error:?}", calls[at]);
            let world = rig.fake.world();
            let after: Vec<_> = world.calls[*before.lock().unwrap()..].iter().map(|call| &call.member).collect();
            // At most our own volume is let go, which the other stick does not have.
            assert!(after.iter().all(|member| *member == "Unmount"), "{at} {}: {after:?}", calls[at]);
            assert_eq!(contents(&world.folder("sdb")).len(), 1);
        }
    }
}

/// Test 47, before and after: another program holds the stick.
#[test]
fn a_busy_stick_is_left_alone() {
    let rig = Rig::new(with_files());
    let files = Files::new();
    rig.fake.world().errors.insert("Unmount", "org.freedesktop.UDisks2.Error.DeviceBusy");
    let error = rig.make(&files).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-BUSY", StickState::NothingChanged));
    assert_eq!(rig.fake.members(), ["Unmount"]);
    assert_eq!(contents(&rig.fake.world().folder("sdb")).len(), 1);

    // The desktop mounts it again in the very last moment.
    let (rig, result) = job(&files, |world, _, member| {
        if member == "Inhibit" {
            let folder = world.folder("sdb").to_str().unwrap().as_bytes().to_vec();
            world.set(&block("sdb1"), FILESYSTEM, "MountPoints", vec![folder].into());
        }
    });
    let error = result.unwrap_err();
    assert_eq!((error.code(), error.state), ("US-BUSY", StickState::NothingChanged));
    assert!(!rig.fake.members().contains(&"Format".to_owned()));
}

/// Test 50. Every way in which the system can say no.
#[test]
fn a_refusal_is_final() {
    for name in ["NotAuthorized", "NotAuthorizedCanObtain", "NotAuthorizedDismissed"] {
        for (member, before) in [("Unmount", 1), ("Format", 2)] {
            let rig = Rig::new(with_files());
            let error: &'static str = format!("org.freedesktop.UDisks2.Error.{name}").leak();
            rig.fake.world().errors.insert(member, error);
            let error = rig.make(&Files::new()).unwrap_err();
            assert_eq!((error.code(), error.state), ("US-PERMISSION", StickState::NothingChanged), "{member}");
            // No second try, and no other way.
            assert_eq!(rig.fake.members().len(), before);
            let user = error.for_user();
            assert_eq!((user.data_state, user.action.as_str()), (DataState::NothingChanged, "saveCopy"));
            assert!(rig.fake.may_sleep());
        }
    }
}

/// If the erase itself failed, nobody knows if the old files are gone. After it, they are.
#[test]
fn a_failed_format_is_told_as_it_is() {
    for (member, name) in [
        ("Format", "org.freedesktop.UDisks2.Error.Failed"),
        ("Format", "org.freedesktop.UDisks2.Error.DeviceBusy"),
        ("CreatePartitionAndFormat", "org.freedesktop.UDisks2.Error.Failed"),
        ("CreatePartitionAndFormat", "org.freedesktop.UDisks2.Error.NotAuthorized"),
    ] {
        let rig = Rig::new(with_files());
        rig.fake.world().errors.insert(member, name);
        let error = rig.make(&Files::new()).unwrap_err();
        let state = if member == "Format" { StickState::MaybeErased } else { StickState::Erased };
        assert_eq!((error.code(), error.state), ("US-FORMAT", state), "{member}");
        assert_eq!(error.for_user().data_state, DataState::StickNotReady);
        assert!(!rig.fake.members().contains(&"Mount".to_owned()));
        assert!(!format!("{error:?} {error}").contains("/dev"));
    }
}

/// The system never heard the call, so everything is still on the stick.
#[test]
fn an_erase_that_never_began_changed_nothing() {
    for (name, code) in [
        ("org.freedesktop.DBus.Error.UnknownObject", "US-REMOVED"),
        ("org.freedesktop.DBus.Error.ServiceUnknown", "US-SERVICE"),
        ("org.freedesktop.UDisks2.Error.NotAuthorized", "US-PERMISSION"),
    ] {
        let rig = Rig::new(with_files());
        rig.fake.world().errors.insert("Format", name);
        let error = rig.make(&Files::new()).unwrap_err();
        assert_eq!((error.code(), error.state), (code, StickState::NothingChanged), "{name}");
    }
    // No answer at all can mean both.
    let rig = Rig::new(with_files());
    rig.fake.world().errors.insert("Format", "org.freedesktop.DBus.Error.NoReply");
    assert_eq!(rig.make(&Files::new()).unwrap_err().state, StickState::MaybeErased);
}

/// The person looks at the stick, copies files to it, and only then presses the button.
#[test]
fn files_that_came_after_the_question_are_never_erased() {
    let new: [(&[&'static str], &str); 4] = [
        (&[], "Photos/1.jpg"),
        (&[], "WindowsImageBackup/pc/backup.vhdx"),
        // Deep in a folder that was there before.
        (&["Holiday/one.jpg"], "Holiday/two.jpg"),
        (&["Holiday/one.jpg"], "Holiday/one.jpg"),
    ];
    for mounted in [true, false] {
        for (before, path) in new {
            let rig = Rig::new(stick("sdb", vec![Vol { mounted, ..fat(before) }]));
            let id = rig.id();
            let empty = rig.sticks.look(&id).unwrap().before_erase == Some(Needed::Press);
            assert_eq!(empty, before.is_empty());
            let choice = if empty { Choice::Erase { saved: false, typed: "" } } else { Choice::Erase { saved: true, typed: "ERASE" } };
            let folder = rig.fake.world().folder("sdb");
            write(&folder.join(path), "a file that nobody has seen");
            let files = Files::new();
            let builds = files.builds();
            let load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap();
            let confirmed = rig.sticks.confirm(&id, choice).unwrap();
            let error = rig.sticks.make(confirmed, &load, &Stop::default(), &|_| {}).unwrap_err();
            assert_eq!((error.code(), error.state), ("US-NEWFILES", StickState::NothingChanged), "{path}");
            assert!(folder.join(path).exists() && !rig.fake.members().iter().any(|member| member == "Format"));
        }
    }
}

/// UDisks2 does not tell of every mount, for example not of one folder of the stick.
#[test]
fn a_mount_that_only_the_kernel_knows_keeps_the_stick() {
    let rig = Rig::new(with_files());
    {
        let world = rig.fake.world();
        let line = format!("31 1 240:17 /Photos {}/other rw - vfat /dev/sdb1 rw\n", world.media.display());
        write(&world.root.join("proc/self/mountinfo"), line);
    }
    let error = rig.make(&Files::new()).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-BUSY", StickState::NothingChanged));
    assert!(!rig.fake.members().iter().any(|member| member == "Format"));
}

/// The new partition is looked at before anything is written.
#[test]
fn a_wrong_partition_is_not_written() {
    let cases: Vec<(&str, &str, zbus::zvariant::Value<'static>)> = vec![
        (BLOCK, "IdType", "exfat".into()),
        (BLOCK, "IdVersion", "FAT16".into()),
        (BLOCK, "IdUsage", "other".into()),
        (PARTITION, "Offset", 2_097_152_u64.into()),
        (PARTITION, "Size", 1_000_000_000_u64.into()),
        (PARTITION, "Type", "c12a7328-f81f-11d2-ba4b-00a0c93ec93b".into()),
        (PARTITION, "UUID", "".into()),
    ];
    let mut checks: Vec<Box<dyn Fn(&mut World)>> = Vec::new();
    for (interface, name, value) in cases {
        checks.push(Box::new(move |world| world.made = vec![(interface, name, value.try_clone().unwrap())]));
    }
    // The service names a partition of another drive.
    checks.push(Box::new(|world| world.made_elsewhere = Some(block("sdd1"))));
    for change in checks {
        let rig = Rig::new(with_files());
        change(&mut rig.fake.world());
        let error = rig.make(&Files::new()).unwrap_err();
        assert_eq!((error.code(), error.state), ("US-FORMAT", StickState::Erased));
        assert!(!rig.fake.members().contains(&"Mount".to_owned()));
        rig.only_touched(&sdb_drive());
    }
}

/// An old confirmation, a used one or one for another job does nothing.
#[test]
fn a_confirmation_is_good_for_two_minutes() {
    let rig = Rig::new(with_files());
    let files = Files::new();
    let builds = files.builds();
    let load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap();
    let go = |confirmed| rig.sticks.make(confirmed, &load, &Stop::default(), &|_| {});
    let old = rig.confirm();
    rig.clock.pass(Duration::from_secs(121));
    assert_eq!(go(old).unwrap_err().code(), "US-CONFIRM");
    let wrong = rig.sticks.update(rig.confirm(), &load, &Stop::default(), &|_| {}).unwrap_err();
    assert_eq!(wrong.code(), "US-CONFIRM");
    // The stick expires too.
    let confirmed = rig.confirm();
    rig.clock.pass(Duration::from_secs(13 * 60));
    assert_eq!(go(confirmed).unwrap_err().code(), "US-CONFIRM");
    assert!(rig.fake.world().calls.is_empty());
}

/// Every fact counts again right before the erase.
#[test]
fn the_rules_run_again_before_the_erase() {
    let changes: [(fn(&mut World), &str); 5] = [
        (|w| w.set(&block("sdb"), BLOCK, "ReadOnly", true.into()), "US-READONLY"),
        (|w| w.set(&block("sdb1"), BLOCK, "IdType", "BitLocker".into()), "US-ENCRYPTED"),
        (|w| w.set(&block("sdb1"), BLOCK, "IdLabel", "OTHER".into()), ""),
        (|w| w.set(&block("sdb1"), BLOCK, "IdUUID", "OTHER".into()), "US-CHANGED"),
        (|w| write(&w.root.join("proc/swaps"), "Filename\n/dev/sdb1 partition 1 0 -2\n"), "US-CHANGED"),
    ];
    for (change, code) in changes {
        let (rig, result) = job(&Files::new(), move |world, _, member| {
            if member == "Inhibit" {
                change(world);
            }
        });
        if code.is_empty() {
            result.unwrap();
            continue;
        }
        let error = result.unwrap_err();
        assert_eq!((error.code(), error.state), (code, StickState::NothingChanged));
        assert_eq!(rig.fake.members(), ["Unmount"]);
    }
}

/// The service was started again in the middle, so nobody knows which drive is which.
#[test]
fn a_restarted_service_ends_the_job() {
    let rig = Rig::new(with_files());
    let confirmed = rig.confirm();
    rig.fake.restart();
    let files = Files::new();
    let builds = files.builds();
    let load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap();
    let error = rig.sticks.make(confirmed, &load, &Stop::default(), &|_| {}).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-CHANGED", StickState::NothingChanged));
    assert!(rig.fake.world().calls.is_empty());
}

/// Eject is only a courtesy.
#[test]
fn a_stick_that_can_not_be_released_is_still_ready() {
    let rig = Rig::new(with_files());
    rig.fake.world().errors.insert("PowerOff", "org.freedesktop.UDisks2.Error.Failed");
    assert!(rig.make(&Files::new()).unwrap().released);
    assert_eq!(rig.fake.members().last().unwrap(), "Eject");

    let rig = Rig::new(with_files());
    for member in ["PowerOff", "Eject"] {
        rig.fake.world().errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
    }
    let made = rig.make(&Files::new()).unwrap();
    assert!(!made.released && !made.gone);
    assert_eq!(made.messages()[1].as_str(), "usb.done.ejectFirst");
}

/// Everything was read back, and then the stick was gone. Nobody can eject it now.
#[test]
fn a_stick_that_leaves_at_the_end_is_not_ejected() {
    for moment in ["Unmount", "PowerOff"] {
        let (rig, result) = job(&Files::new(), move |world, _, member| {
            let last = world.calls.iter().filter(|call| call.member == "Unmount").count() >= 5;
            if last && member == moment {
                world.pull("sdb");
            }
        });
        let made = result.unwrap_or_else(|error| panic!("{moment}: {error:?}"));
        let messages: Vec<_> = made.messages().iter().map(ToString::to_string).collect();
        assert_eq!((made.gone, messages), (true, vec!["usb.done.newStick".into(), "usb.done.gone".into()]), "{moment}");
        drop(rig);
    }
}

/// A connection that breaks now and then: the ending says so, although this time everything went well.
#[test]
fn a_connection_that_was_lost_is_told_at_the_end() {
    let rig = Rig::new(with_files());
    let again = |rig: &Rig| rig.fake.plug(with_files());
    let pull = |event: &StickEvent| {
        if event.step == Step::CopyMacos && event.done > 0 {
            rig.fake.world().pull("sdb");
        }
    };
    let error = rig.make_with(&Files::new(), &Stop::default(), &pull).unwrap_err();
    assert_eq!(error.code(), "US-REMOVED");
    again(&rig);
    // Once can be a hand, so the list says nothing yet.
    assert_eq!(rig.sticks.list().unwrap().sticks.iter().find_map(|stick| stick.message.clone().filter(|_| stick.verdict == Verdict::Eligible)), None);
    rig.clock.pass(Duration::from_secs(10 * 60));
    let made = rig.make(&Files::new()).unwrap();
    assert!(made.unsteady && made.messages().iter().any(|key| key.as_str() == "usb.done.unsteady"));
    // The next job begins without a bad name.
    again(&rig);
    assert!(!rig.make(&Files::new()).unwrap().unsteady);
    // Twice is no hand any more.
    for _ in 0..2 {
        again(&rig);
        rig.make_with(&Files::new(), &Stop::default(), &pull).unwrap_err();
        rig.clock.pass(Duration::from_secs(10 * 60));
    }
    again(&rig);
    let id = rig.id();
    assert_eq!(rig.sticks.look(&id).unwrap().message.unwrap().key.as_str(), "usb.stick.unsteady");
}

/// The kernel counts what was not answered in time. A question that the stick refuses says nothing about its contact.
#[test]
fn only_a_stick_that_does_not_answer_is_called_unsteady() {
    for (file, removable, told) in [("iotmo_cnt", "1", true), ("iotmo_cnt", "0", true), ("ioerr_cnt", "1", false), ("ioerr_cnt", "0", false)] {
        let mut mounts = 0;
        let (_, result) = job(&Files::new(), move |world, _, member| {
            let disk = world.root.join("sys/block/sdb");
            if member == "Format" {
                write(&disk.join("device").join(file), "0x1\n");
            }
            mounts += u32::from(member == "Mount");
            if mounts == 2 {
                write(&disk.join("removable"), removable);
                write(&disk.join("device").join(file), "0x2\n");
            }
        });
        assert_eq!(result.unwrap().unsteady, told, "{file} {removable}");
    }
}

/// 07, 7.8. The window can ask at any time, and gets an honest answer.
#[test]
fn stopping() {
    let files = Files::new();
    for step in Step::ALL {
        let rig = Rig::new(with_files());
        let stop = Stop::default();
        let answers = RefCell::new(Vec::new());
        let result = rig.make_with(&files, &stop, &|event| {
            if event.step == step && event.state == StepState::Running && answers.borrow().is_empty() {
                answers.borrow_mut().push(stop.request());
            }
        });
        let accepted = !matches!(step, Step::Erase | Step::Finish);
        assert_eq!(answers.into_inner(), [accepted], "{step:?}");
        assert!(rig.fake.may_sleep());
        if !accepted {
            result.unwrap();
            continue;
        }
        let error = result.unwrap_err();
        assert_eq!(error.problem, Problem::Stopped, "{step:?}");
        let formatted = rig.fake.members().contains(&"Format".to_owned());
        assert_eq!(formatted, step > Step::Erase, "{step:?}");
        assert_eq!(error.state, if formatted { StickState::PartlyWritten } else { StickState::NothingChanged });
        if formatted {
            // It can't start a PC, and it does not say that it is complete.
            let found = contents(&rig.fake.world().folder("sdb"));
            assert!(!found.contains_key("EFI/BOOT/BOOTx64.efi"));
            assert!(String::from_utf8_lossy(&found["hackbook-usb.json"]).contains("\"incomplete\""));
        }
    }
}

/// Two windows, or two clicks.
#[test]
fn only_one_job_at_a_time() {
    let rig = Rig::new(with_files());
    let id = rig.id();
    let codes = RefCell::new(Vec::new());
    rig.make_with(&Files::new(), &Stop::default(), &|event| {
        if event.step == Step::CheckStick {
            codes.borrow_mut().push(rig.sticks.look(&id).unwrap_err().code());
        }
    })
    .unwrap();
    assert_eq!(codes.into_inner(), ["US-WORKING", "US-WORKING"]);
}

/// The files are checked before the stick is touched.
#[test]
fn damaged_files_stop_the_job_early() {
    let damage: [fn(&Files); 4] = [
        |files| fs::write(files.build.folder.join("EFI/OC/config.plist"), "x").unwrap(),
        |files| fs::write(files.build.folder.join("extra"), "x").unwrap(),
        |files| fs::remove_file(files.build.folder.join(".hackbook-build")).unwrap(),
        |files| {
            let path = &files.recovery.as_ref().unwrap().image.path;
            let mut bytes = fs::read(path).unwrap();
            bytes[2_500_000] ^= 1;
            fs::write(path, bytes).unwrap();
        },
    ];
    for damage in damage {
        let (rig, files) = (Rig::new(with_files()), Files::new());
        damage(&files);
        let error = rig.make(&files).unwrap_err();
        assert_eq!((error.code(), error.state), ("US-FILES", StickState::NothingChanged));
        assert!(rig.fake.world().calls.is_empty());
    }
}

/// The stick is still there. Only nobody can say so.
#[test]
fn a_lost_connection_is_not_a_stick_that_was_removed() {
    let rig = Rig::new(with_files());
    let error = rig
        .make_with(&Files::new(), &Stop::default(), &|event| {
            if event.step == Step::CopyMacos && event.state == StepState::Running && event.done == 0 {
                rig.fake.hang_up();
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
        })
        .unwrap_err();
    assert_eq!((error.code(), error.state), ("US-SERVICE", StickState::PartlyWritten));
}
