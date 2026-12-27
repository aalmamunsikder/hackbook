//! Which drives are offered: 07, U1 to U6 and tests 30 to 44, 51 to 53.

use std::fs;
use std::time::Duration;

use hackbook_types::Tri;
use zbus::zvariant::Value;

use super::fake::*;
use super::rig::*;
use crate::rules::is_ssd;
use crate::*;

fn good() -> Facts {
    Facts {
        whole_disk: Tri::Yes,
        in_use: Tri::No,
        usb: Tri::Yes,
        removable: Tri::Yes,
        has_medium: Tri::Yes,
        size: Some(32_000_000_000),
        read_only: Tri::No,
        sector: Some(512),
        encrypted: Tri::No,
        important: Tri::No,
        spins: Tri::Unknown,
        shared: Tri::No,
    }
}

/// Every fact: how it fails, and with which result. In the order of the rules.
type Change = fn(&mut Facts);
const FAILS: [(Change, Verdict); 13] = [
    (|f| f.whole_disk = Tri::No, Verdict::Hidden(Hide::NotADisk)),
    (|f| f.in_use = Tri::Yes, Verdict::Hidden(Hide::InUse)),
    (|f| f.usb = Tri::No, Verdict::Hidden(Hide::NotUsb)),
    (|f| f.removable = Tri::No, Verdict::Hidden(Hide::NotAStick)),
    (|f| f.has_medium = Tri::No, Verdict::Hidden(Hide::NoMedium)),
    (|f| f.size = Some(0), Verdict::Hidden(Hide::NoMedium)),
    (|f| f.size = Some(2_000_000_000), Verdict::Blocked(Block::TooSmall)),
    (|f| f.size = Some(512_000_000_000), Verdict::Blocked(Block::TooLarge)),
    (|f| f.read_only = Tri::Yes, Verdict::Blocked(Block::ReadOnly)),
    (|f| f.sector = Some(4096), Verdict::Blocked(Block::Unsupported)),
    (|f| f.encrypted = Tri::Yes, Verdict::Blocked(Block::Encrypted)),
    (|f| f.important = Tri::Yes, Verdict::Blocked(Block::Important)),
    (|f| f.shared = Tri::Yes, Verdict::Blocked(Block::Important)),
];

#[test]
fn the_first_test_that_fails_decides() {
    assert_eq!(verdict(&good(), 0, true, Allowed::Sticks), Verdict::Eligible);
    assert_eq!(verdict(&good(), 0, false, Allowed::Sticks), Verdict::NeedsReplug);
    for (at, (change, expected)) in FAILS.iter().enumerate() {
        let mut facts = good();
        change(&mut facts);
        assert_eq!(verdict(&facts, 0, true, Allowed::Sticks), *expected);
        // Everything that comes later makes no difference. The three size rules share a fact.
        for (later, _) in FAILS.iter().skip(at + 1).filter(|(_, v)| !(5..7).contains(&at) || *v != Verdict::Blocked(Block::TooLarge)) {
            let before = facts.size;
            later(&mut facts);
            if matches!(at, 5..=7) {
                facts.size = before;
            }
        }
        assert_eq!(verdict(&facts, 0, false, Allowed::Sticks), *expected);
    }
}

/// Test 43. Unknown is never a yes and never a no.
#[test]
fn nothing_unknown_is_offered() {
    let unknown: [Change; 11] = [
        |f| f.whole_disk = Tri::Unknown,
        |f| f.in_use = Tri::Unknown,
        |f| f.usb = Tri::Unknown,
        |f| f.removable = Tri::Unknown,
        |f| f.has_medium = Tri::Unknown,
        |f| f.size = None,
        |f| f.read_only = Tri::Unknown,
        |f| f.sector = None,
        |f| f.encrypted = Tri::Unknown,
        |f| f.important = Tri::Unknown,
        |f| f.shared = Tri::Unknown,
    ];
    for change in unknown {
        let mut facts = good();
        change(&mut facts);
        assert_eq!(verdict(&facts, 0, true, Allowed::Sticks), Verdict::Hidden(Hide::NotSure));
    }
}

/// Tests 51 to 53, and the limits.
#[test]
fn sizes() {
    let sized = |size, needed: u64| verdict(&Facts { size: Some(size), ..good() }, needed, true, Allowed::Sticks);
    let small = Verdict::Blocked(Block::TooSmall);
    for (disk, part) in [
        (16_008_609_792, 16_006_512_640),
        (61_524_148_224, 17_179_869_184),
        (3_999_268_864, 3_997_171_712),
        (0, 0),
        (u64::MAX, PART_MAX),
    ] {
        assert_eq!(partition_size(disk, 0), part, "{disk}");
    }
    assert_eq!((sized(USB_MIN_BYTES, 0), sized(USB_MIN_BYTES - 1, 0)), (Verdict::Eligible, small));
    assert_eq!((sized(USB_MAX_BYTES, 0), sized(USB_MAX_BYTES + 1, 0)), (Verdict::Eligible, Verdict::Blocked(Block::TooLarge)));
    // What the job writes has to fit into the partition, with room for later.
    let room = partition_size(3_999_268_864, 0) - WRITE_HEADROOM;
    assert_eq!((sized(3_999_268_864, room), sized(3_999_268_864, room + 1)), (Verdict::Eligible, small));
    assert_eq!(sized(USB_MAX_BYTES, u64::MAX), small);

    // The second partition takes its space first.
    let area = 16_500 << 20;
    assert_eq!(partition_size(32_000_000_000, area), ((32_000_000_000 >> 20) - 2 - 16_500) << 20);
    assert_eq!((partition_size(128_000_000_000, area), partition_size(16_000_000_000, area)), (PART_MAX, 0));
    let whole = |size, files| verdict(&Facts { size: Some(size), ..good() }, Room { files, area }, true, Allowed::Sticks);
    let room = partition_size(32_000_000_000, area) - WRITE_HEADROOM;
    assert_eq!((whole(32_000_000_000, room), whole(32_000_000_000, room + 1), whole(16_000_000_000, 0)), (Verdict::Eligible, small, small));
    assert_eq!(smallest_stick(Room { files: 900_000_000, area }), "32 GB");
    assert_eq!(smallest_stick(Room { files: 900_000_000, area: 12_000 << 20 }), "16 GB");

    let texts = [31_000_000_000, 32_000_000_000, 16_008_609_792, 61_524_148_224, 3_999_268_864, 500_000_000_000, 300_000_000];
    assert_eq!(texts.map(size_text), ["32 GB", "32 GB", "16 GB", "64 GB", "4 GB", "500 GB", "300 MB"]);
    let large = [960_197_124_096, 1_000_204_886_016, 1_500_301_910_016, 2_000_398_934_016, 5_000_981_078_016];
    assert_eq!(large.map(size_text), ["960 GB", "1 TB", "1.5 TB", "2 TB", "5 TB"]);
    assert_eq!((smallest_stick(800_000_000), smallest_stick(3_800_000_000)), ("4 GB".into(), "8 GB".into()));
}

/// The setting for external drives changes two rules, and no other one.
#[test]
fn external_drives_only_when_the_person_allows_them() {
    let both = |facts: &Facts| [Allowed::Sticks, Allowed::ExternalToo].map(|allowed| verdict(facts, 0, true, allowed));
    for (removable, size) in [(Tri::No, 32_000_000_000), (Tri::No, 2_000_000_000_000), (Tri::Yes, 512_000_000_000)] {
        let [usual, allowed] = both(&Facts { removable, size: Some(size), ..good() });
        assert!(usual != Verdict::Eligible && allowed == Verdict::Eligible, "{size}");
        for (spoil, expected) in FAILS {
            let mut facts = Facts { removable, size: Some(size), ..good() };
            spoil(&mut facts);
            let fine = matches!(expected, Verdict::Hidden(Hide::NotAStick) | Verdict::Blocked(Block::TooLarge));
            assert_eq!(both(&facts)[1], if fine { Verdict::Eligible } else { expected });
        }
        assert_eq!(verdict(&Facts { removable, size: Some(size), ..good() }, 0, false, Allowed::ExternalToo), Verdict::NeedsReplug);
    }
    assert_eq!(both(&Facts { removable: Tri::Unknown, ..good() }), [Verdict::Hidden(Hide::NotSure); 2]);
    assert_eq!(both(&Facts { size: None, ..good() }), [Verdict::Hidden(Hide::NotSure); 2]);
}

/// Without plugging it in again. Even an empty one takes the tick and the word.
#[test]
fn an_external_drive_can_be_allowed_while_the_list_is_open() {
    let rig = Rig::open(Fake::new());
    rig.fake.plug(Spec { removable: false, size: 1_000_000_000_000, ..stick("sdb", vec![fat(&[])]) });
    let list = rig.sticks.list().unwrap();
    assert_eq!((list.sticks.len(), list.hidden_count(), list.message.as_str()), (0, 1, "usb.list.none"));
    rig.sticks.allow(Allowed::ExternalToo);
    let list = rig.sticks.list().unwrap();
    assert_eq!((list.sticks.len(), list.hidden_count(), list.message.as_str()), (1, 0, "usb.list.chooseExternal"));
    let id = &list.sticks[0].id;
    assert!(list.sticks[0].external && list.sticks[0].verdict == Verdict::Eligible);
    let look = rig.sticks.look(id).unwrap();
    assert_eq!((look.contents, look.before_erase), (Some(Contents::Empty), Some(Needed::TickAndType)));
    for (saved, typed) in [(false, ""), (true, ""), (false, "ERASE"), (true, "yes")] {
        assert!(rig.sticks.confirm(id, Choice::Erase { saved, typed }).is_err());
    }
    let sure = Choice::Erase { saved: true, typed: ERASE_WORD };
    let confirmed = rig.sticks.confirm(id, sure).unwrap();
    // Taken back before the job begins.
    rig.sticks.allow(Allowed::Sticks);
    assert!(rig.sticks.confirm(id, sure).is_err() && rig.sticks.look(id).is_err());
    assert!(rig.sticks.recheck(&confirmed, 0).is_err());
    rig.sticks.allow(Allowed::ExternalToo);
    assert!(rig.sticks.recheck(&confirmed, 0).is_ok());
}

/// The one drive that is there, judged from what UDisks2 and the kernel say.
fn judge(spec: Spec, change: impl FnOnce(&mut World)) -> Verdict {
    let rig = Rig::open(Fake::new());
    rig.fake.plug(spec);
    change(&mut rig.fake.world());
    let list = rig.sticks.list().unwrap();
    assert!(rig.fake.world().calls.is_empty(), "a list changes nothing");
    match (list.sticks.as_slice(), list.hidden.as_slice()) {
        ([stick], []) => stick.verdict,
        ([], [hidden]) => Verdict::Hidden(hidden.why),
        other => panic!("{other:?}"),
    }
}

const SURE: Verdict = Verdict::Hidden(Hide::NotSure);
const IN_USE: Verdict = Verdict::Hidden(Hide::InUse);

/// Tests 30, 32 to 38, 40, 42 to 44, from the real sources of the facts.
#[test]
fn drives_of_every_kind() {
    let empty = || stick("sdb", vec![fat(&[])]);
    let vol = |change: fn(&mut Vol)| {
        let mut vol = Vol { mounted: false, ..fat(&[]) };
        change(&mut vol);
        stick("sdb", vec![vol])
    };
    assert_eq!(judge(empty(), |_| {}), Verdict::Eligible);
    let internal = Spec { bus: "", removable: false, ..empty() };
    assert_eq!(judge(internal, |_| {}), Verdict::Hidden(Hide::NotUsb));
    let ssd = Spec { removable: false, size: 128_000_000_000, ..empty() };
    assert_eq!(judge(ssd, |_| {}), Verdict::Hidden(Hide::NotAStick));
    // An internal disk that calls itself removable, and a card reader inside the computer.
    for bus in ["", "sdio", "ata", "ieee1394"] {
        assert_eq!(judge(Spec { bus, ..empty() }, |_| {}), Verdict::Hidden(Hide::NotUsb), "{bus}");
    }
    let sized = |size| judge(Spec { size, ..empty() }, |_| {});
    assert_eq!((sized(512_000_000_000), sized(2_000_000_000)), (Verdict::Blocked(Block::TooLarge), Verdict::Blocked(Block::TooSmall)));

    let encrypted = Verdict::Blocked(Block::Encrypted);
    assert_eq!(judge(vol(|v| (v.usage, v.kind) = ("crypto", "crypto_LUKS")), |_| {}), encrypted);
    assert_eq!(judge(vol(|v| (v.usage, v.kind) = ("crypto", "BitLocker")), |_| {}), encrypted);
    assert_eq!(judge(vol(|v| v.part_kind = "53746F72-6167-11AA-AA11-00306543ECAC"), |_| {}), encrypted);
    let important = Verdict::Blocked(Block::Important);
    assert_eq!(judge(vol(|v| v.kind = "apfs"), |_| {}), important);
    assert_eq!(judge(vol(|v| (v.usage, v.kind) = ("other", "swap")), |_| {}), important);
    assert_eq!(judge(vol(|v| (v.usage, v.kind) = ("raid", "LVM2_member")), |_| {}), important);
    assert_eq!(judge(vol(|v| v.kind = "btrfs"), |_| {}), important);
    assert_eq!(judge(vol(|v| v.part_kind = "0x42"), |_| {}), important);
}

/// Facts that only the kernel knows, and facts on which the kernel and UDisks2 disagree.
#[test]
fn the_kernel_has_a_say() {
    let cases: Vec<(&str, fn(&mut World), Verdict)> = vec![
        ("removable, says only UDisks2", |w| write(&w.root.join("sys/block/sdb/removable"), "0"), SURE),
        ("another size", |w| write(&w.root.join("sys/block/sdb/size"), "7"), SURE),
        ("locked, says only the kernel", |w| write(&w.root.join("sys/block/sdb/ro"), "1"), Verdict::Blocked(Block::ReadOnly)),
        ("sectors", |w| write(&w.root.join("sys/block/sdb/queue/logical_block_size"), "4096"), Verdict::Blocked(Block::Unsupported)),
        ("a partition that UDisks2 does not know", |w| {
            write(&w.root.join("sys/block/sdb/sdb2/partition"), "2");
            write(&w.root.join("sys/block/sdb/sdb2/dev"), "240:18");
            fs::create_dir(w.root.join("sys/block/sdb/sdb2/holders")).unwrap();
        }, SURE),
        ("USB, says only UDisks2", |w| {
            let link = w.root.join("sys/block/sdb");
            let real = fs::canonicalize(&link).unwrap();
            let place = w.root.join("sys/devices/pci0000:00/ata1/sdb");
            fs::create_dir_all(place.parent().unwrap()).unwrap();
            fs::rename(real, &place).unwrap();
            fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(place, link).unwrap();
        }, Verdict::Hidden(Hide::NotUsb)),
        ("something is built on it", |w| write(&w.root.join("sys/block/sdb/sdb1/holders/dm-0"), ""), IN_USE),
        ("swap", |w| write(&w.root.join("proc/swaps"), "Filename\n/dev/sdb1 partition 1 0 -2\n"), IN_USE),
        ("swap in a file", |w| {
            let file = w.folder("sdb").join("swap\\040file");
            write(&w.root.join("proc/swaps"), format!("Filename\n{} file 1 0 -2\n", file.display()));
        }, IN_USE),
        ("sleep", |w| write(&w.root.join("sys/power/resume"), "240:17\n"), IN_USE),
        ("a mount that UDisks2 does not know", |w| {
            write(&w.root.join("proc/self/mountinfo"), "31 1 240:17 / /boot/efi rw - vfat /dev/sdb1 rw\n");
        }, IN_USE),
        ("a running system inside a file", |w| {
            let file = w.folder("sdb").join("casper/filesystem.squashfs");
            write(&w.root.join("sys/block/loop0/loop/backing_file"), format!("{}\n", file.display()));
        }, IN_USE),
        ("a drive inside the stick", |w| write(&w.root.join("sys/block/loop0/loop/backing_file"), "/dev/sdb\n"), IN_USE),
        ("a drive inside a partition", |w| write(&w.root.join("sys/block/loop0/loop/backing_file"), "/dev/sdb1\n"), IN_USE),
        ("another number of the disk", |w| write(&w.root.join("sys/block/sdb/dev"), "8:16"), SURE),
        ("a password, says only one interface", |w| {
            w.objects.get_mut(&block("sdb1")).unwrap().insert(ENCRYPTED.into(), Default::default());
        }, Verdict::Blocked(Block::Encrypted)),
        ("no list of mounts", |w| fs::remove_file(w.root.join("proc/self/mountinfo")).unwrap(), SURE),
        ("no list of swap", |w| fs::remove_file(w.root.join("proc/swaps")).unwrap(), SURE),
        ("no holders", |w| fs::remove_dir(w.root.join("sys/block/sdb/holders")).unwrap(), SURE),
        ("no folder of the kernel", |w| fs::remove_file(w.root.join("sys/block/sdb")).unwrap(), SURE),
    ];
    for (name, change, expected) in cases {
        assert_eq!(judge(stick("sdb", vec![fat(&[])]), change), expected, "{name}");
    }
}

/// Test 39: Linux runs from this stick. The desktop never shows sticks in such places.
#[test]
fn a_running_system_is_hidden() {
    for place in ["/", "/boot/efi", "/usr", "/home", "/cdrom", "/run/live/medium", "/nix"] {
        let verdict = judge(stick("sdb", vec![fat(&[])]), |world| {
            let mounts = vec![[place.as_bytes(), &[0]].concat()];
            world.set(&block("sdb1"), FILESYSTEM, "MountPoints", mounts.into());
        });
        assert_eq!(verdict, IN_USE, "{place}");
    }
}

/// Test 44, and everything else that UDisks2 says about a disk.
#[test]
fn what_udisks_says_counts() {
    let (disk, part) = (block("sdb"), block("sdb1"));
    let elsewhere = || Value::from(block("sda"));
    let fstab = || Value::from(vec![("fstab".to_owned(), std::collections::HashMap::from([("dir".to_owned(), Value::from("x"))]))]);
    let cases: Vec<(_, &str, &str, Value<'static>, Verdict)> = vec![
        (&disk, BLOCK, "Configuration", fstab(), IN_USE),
        (&part, BLOCK, "Configuration", fstab(), IN_USE),
        (&disk, BLOCK, "HintSystem", true.into(), IN_USE),
        (&part, BLOCK, "HintSystem", true.into(), IN_USE),
        (&disk, BLOCK, "HintIgnore", true.into(), IN_USE),
        (&disk, BLOCK, "ReadOnly", true.into(), Verdict::Blocked(Block::ReadOnly)),
        (&disk, BLOCK, "MDRaid", elsewhere(), Verdict::Hidden(Hide::NotADisk)),
        (&disk, BLOCK, "CryptoBackingDevice", elsewhere(), Verdict::Hidden(Hide::NotADisk)),
        (&part, BLOCK, "MDRaidMember", elsewhere(), Verdict::Blocked(Block::Important)),
    ];
    for (object, interface, name, value, expected) in cases {
        let verdict = judge(stick("sdb", vec![fat(&[])]), |world| world.set(object, interface, name, value));
        assert_eq!(verdict, expected, "{name}");
    }
    let drive = drive_path(&stick("sdb", vec![]));
    let on_drive = |name: &'static str, value: Value<'static>| {
        judge(stick("sdb", vec![fat(&[])]), |world| world.set(&drive, DRIVE, name, value))
    };
    assert_eq!(on_drive("Optical", true.into()), Verdict::Hidden(Hide::NotADisk));
    assert_eq!(on_drive("MediaAvailable", false.into()), Verdict::Hidden(Hide::NoMedium));
    assert_eq!(on_drive("MediaRemovable", false.into()), SURE);
    // A wrong type is as bad as nothing.
    assert_eq!(on_drive("MediaRemovable", "yes".into()), SURE);
}

/// Test 43 with the real reader: every single property that is missing.
#[test]
fn every_missing_property_hides_the_drive() {
    // Not needed for a decision: the partitions name their table themselves, and only the
    // name of the whole disk leads to the kernel.
    let is_unused = |object: &str, name: &str| name == "Partitions" || (object.ends_with("sdb1") && name == "Device");
    let rig = Rig::open(Fake::new());
    rig.fake.plug(stick("sdb", vec![fat(&[])]));
    let objects = rig.fake.world().objects_of("sdb");
    let mut checked = 0;
    for object in objects {
        let interfaces: Vec<(String, Vec<String>)> = rig.fake.world().objects[&object]
            .iter()
            .map(|(name, properties)| (name.clone(), properties.keys().cloned().collect()))
            .collect();
        for (interface, names) in interfaces {
            for name in names.into_iter().filter(|name| !is_unused(object.as_str(), name)) {
                let take = |world: &mut World| world.objects.get_mut(&object).unwrap().get_mut(&interface).unwrap().remove(&name);
                let value = take(&mut rig.fake.world()).unwrap();
                let list = rig.sticks.list().unwrap();
                assert!(list.sticks.is_empty(), "{interface} {name}: {list:?}");
                rig.fake.world().set(&object, &interface, &name, value);
                checked += 1;
            }
        }
    }
    assert!(checked > 50, "{checked}");
}

/// This app, its downloads and the build may be on a stick. That one is not for erasing.
#[test]
fn a_stick_with_our_own_files_is_hidden() {
    let fake = Fake::new();
    fake.plug(stick("sdb", vec![fat(&["hackbook/build/x"])]));
    let ours = fake.world().folder("sdb").join("hackbook/build");
    let verdict = |ours| {
        let drives = fake.drives_with(ours);
        verdict(&drives.read().unwrap().drives[0].facts, 0, true, Allowed::Sticks)
    };
    assert_eq!((verdict(vec![]), verdict(vec![ours])), (Verdict::Eligible, IN_USE));
}

/// Two disks behind one drive can't be told apart.
#[test]
fn a_drive_with_two_disks_is_hidden() {
    let rig = Rig::open(Fake::new());
    rig.fake.plug(stick("sdb", vec![]));
    rig.fake.plug(Spec { serial: "S9", ..stick("sdc", vec![]) });
    let drive = rig.fake.world().drive_of("sdb");
    rig.fake.world().set(&block("sdc"), BLOCK, "Drive", drive.into());
    let list = rig.sticks.list().unwrap();
    assert!(list.sticks.is_empty(), "{list:?}");
}

/// Test 31, rule U1 and rule P6.
#[test]
fn only_a_stick_that_arrives_can_be_used() {
    let fake = Fake::new();
    let spec = || stick("sdb", vec![fat(&[])]);
    fake.plug(spec());
    let rig = Rig::open(fake);
    let verdicts = || -> Vec<Verdict> { rig.sticks.list().unwrap().sticks.iter().map(|stick| stick.verdict).collect() };
    assert_eq!(verdicts(), [Verdict::NeedsReplug]);
    let id = rig.sticks.list().unwrap().sticks[0].id.clone();
    assert_eq!(rig.sticks.look(&id).unwrap_err().code(), "US-REPLUG");

    let replug = || {
        rig.fake.world().pull("sdb");
        rig.fake.plug(spec());
    };
    // Even if nobody asked for a list in between.
    replug();
    assert_eq!(verdicts(), [Verdict::Eligible]);
    // The old name is gone, and so is an invented one (test 49).
    for id in [id.as_str(), "", "0123456789abcdef0123456789abcdef", "/dev/sdb"] {
        assert_eq!(rig.sticks.look(id).unwrap_err().problem, Problem::UnknownStick);
    }
    let id = rig.id();
    assert_eq!(id, rig.id(), "the name stays while the stick stays");

    // It expires after 15 minutes.
    rig.clock.pass(Duration::from_secs(15 * 60 + 1));
    assert_eq!(verdicts(), [Verdict::NeedsReplug]);
    replug();
    assert_eq!(verdicts(), [Verdict::Eligible]);

    // After sleep the system may report old drives as new.
    rig.clock.sleep(Duration::from_secs(60));
    replug();
    assert_eq!(verdicts(), [Verdict::NeedsReplug]);
    rig.clock.pass(Duration::from_secs(31));
    assert_eq!(verdicts(), [Verdict::NeedsReplug]);
    replug();
    assert_eq!(verdicts(), [Verdict::Eligible]);

    // So does the service after a restart: every drive gets a new time.
    rig.fake.restart();
    replug();
    assert_eq!(verdicts(), [Verdict::NeedsReplug]);
}

/// It never keeps the stick from being used, but the person has to know.
#[test]
fn a_stick_that_comes_and_goes_is_told() {
    let rig = Rig::open(Fake::new());
    let spec = || stick("sdb", vec![fat(&[])]);
    let told = || {
        let sticks = rig.sticks.list().unwrap().sticks;
        assert_eq!(sticks[0].verdict, Verdict::Eligible);
        sticks[0].message.as_ref().map(|message| message.key.to_string())
    };
    let replug = || {
        rig.fake.world().pull("sdb");
        rig.fake.plug(spec());
    };
    rig.fake.plug(spec());
    assert_eq!(told(), None);
    // Once is what we ask for ourselves.
    replug();
    assert_eq!(told(), None);
    replug();
    assert_eq!(told().as_deref(), Some("usb.stick.unsteady"));
    rig.clock.pass(Duration::from_secs(4 * 60));
    assert_eq!(told(), None);
}

/// A drive that was there from the start, but not clear then, did not arrive.
#[test]
fn an_unclear_drive_does_not_arrive_later() {
    let fake = Fake::new();
    fake.plug(stick("sdb", vec![fat(&[])]));
    let size = fake.world().objects.get_mut(&block("sdb")).unwrap().get_mut(BLOCK).unwrap().remove("Size").unwrap();
    let rig = Rig::open(fake);
    let list = rig.sticks.list().unwrap();
    assert_eq!((list.sticks.len(), list.hidden_count()), (0, 1));
    rig.fake.world().set(&block("sdb"), BLOCK, "Size", size);
    assert_eq!(rig.sticks.list().unwrap().sticks[0].verdict, Verdict::NeedsReplug);
}

/// One reading in between fails. The drive was there all the time, so it does not count as just plugged in.
#[test]
fn a_drive_that_is_unclear_for_a_moment_does_not_arrive() {
    let fake = Fake::new();
    fake.plug(stick("sdb", vec![fat(&[])]));
    let rig = Rig::open(fake);
    let verdict = || rig.sticks.list().unwrap().sticks.first().map(|stick| stick.verdict);
    assert_eq!(verdict(), Some(Verdict::NeedsReplug));
    rig.clock.pass(Duration::from_secs(31));
    let size = rig.fake.world().objects.get_mut(&block("sdb")).unwrap().get_mut(BLOCK).unwrap().remove("Size").unwrap();
    assert_eq!(verdict(), None);
    rig.fake.world().set(&block("sdb"), BLOCK, "Size", size);
    assert_eq!(verdict(), Some(Verdict::NeedsReplug));
}

/// Hidden drives have a count and a reason, but no name. The app chooses nothing.
#[test]
fn hidden_drives_are_only_counted() {
    let rig = Rig::new(stick("sdb", vec![fat(&["a"])]));
    let list = rig.sticks.list().unwrap();
    assert_eq!(list.hidden.iter().map(|h| (h.why, h.count)).collect::<Vec<_>>(), [(Hide::InUse, 1), (Hide::NotAStick, 1)]);
    assert_eq!(list.sticks.iter().map(|s| s.verdict).collect::<Vec<_>>(), [Verdict::Eligible, Verdict::NeedsReplug]);
    let text = serde_json::to_string(&list).unwrap();
    for secret in [SERIAL, "/dev", "sdb", "UDisks2", "by-id", rig.fake.folder.0.to_str().unwrap()] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
}

/// Rules U5 and U6.
#[test]
fn what_is_on_the_stick_decides_what_is_asked() {
    let look = |vols: Vec<Vol>| {
        let rig = Rig::new(stick("sdb", vols));
        let id = rig.id();
        (rig.sticks.look(&id).unwrap(), rig, id)
    };
    let unmounted = |vol: Vol| Vol { mounted: false, ..vol };

    let (view, rig, id) = look(vec![unmounted(fat(&["System Volume Information/x", ".Trashes/y"]))]);
    assert_eq!((view.contents, view.before_erase), (Some(Contents::Empty), Some(Needed::Press)));
    rig.sticks.confirm(&id, Choice::Erase { saved: false, typed: "" }).unwrap();
    // It was mounted only for reading, and only for a moment.
    let calls = rig.fake.world().calls.clone();
    assert_eq!(calls.iter().map(|call| call.member.as_str()).collect::<Vec<_>>(), ["Mount", "Unmount"]);
    assert!(calls[0].sent.contains("nosuid,nodev,noexec,ro"), "{calls:?}");
    rig.only_touched(&sdb_drive());

    let many = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "a/b"];
    let (view, rig, id) = look(vec![fat(&many)]);
    assert_eq!((view.name.as_str(), view.size.as_str(), view.contents), ("SanDisk Ultra", "32 GB", Some(Contents::HasFiles)));
    let inside = view.volumes[0].inside.clone().unwrap();
    assert_eq!((inside.names.len(), inside.more, view.volumes[0].label.as_str()), (8, 2, "HOLIDAY"));
    assert!(inside.used_bytes.is_some());
    // It was mounted before, so nobody touches it.
    assert!(rig.fake.world().calls.is_empty());
    let answers = [(false, "ERASE", false), (true, "", false), (true, "ERAS", false), (true, "ERASE", true), (true, " erase ", true)];
    for (saved, typed, enough) in answers {
        assert_eq!(rig.sticks.confirm(&id, Choice::Erase { saved, typed }).is_ok(), enough, "{typed}");
    }
    assert_eq!(rig.sticks.confirm(&id, Choice::Update).unwrap_err().code(), "US-UPDATE");

    // Everything that can't be read may hold files: no file system, one that Linux would
    // change by mounting it, and space without a partition.
    let ext4 = Vol { kind: "ext4", ..unmounted(fat(&["a"])) };
    let raw = Vol { usage: "", kind: "", ..unmounted(fat(&[])) };
    let half = Vol { size: 8_000_000_000, ..fat(&[]) };
    for vols in [vec![ext4], vec![raw], vec![half], vec![]] {
        let (view, rig, id) = look(vols);
        assert_eq!((view.contents, view.before_erase), (Some(Contents::CannotRead), Some(Needed::TickAndType)));
        assert!(rig.sticks.confirm(&id, Choice::Erase { saved: false, typed: "" }).is_err());
        assert!(rig.fake.world().calls.is_empty());
    }

    // Ventoy: two partitions, one with files.
    let first = Vol { kind: "exfat", label: "Ventoy", size: 31_000_000_000, ..fat(&["linux.iso"]) };
    let second = Vol { label: "VTOYEFI", offset: 31_001_048_576, ..unmounted(fat(&["EFI/BOOT/x"])) };
    let (view, ..) = look(vec![first, second]);
    assert_eq!((view.contents, view.volumes.len()), (Some(Contents::HasFiles), 2));
}

/// Test 41, and other systems and backups.
#[test]
fn a_backup_or_a_system_is_never_erased() {
    for files in [
        &["WindowsImageBackup/x"][..],
        &["Windows/System32/x"],
        &["windows/system32/x"],
        &["FileHistory/x"],
        &["Backups.backupdb/x"],
        &["System/Library/CoreServices/x"],
        &["etc/a", "usr/b", "var/c"],
    ] {
        let rig = Rig::new(stick("sdb", vec![fat(files)]));
        let id = rig.id();
        let view = rig.sticks.look(&id).unwrap();
        assert_eq!(view.verdict, Verdict::Blocked(Block::Important), "{files:?}");
        let error = rig.sticks.confirm(&id, Choice::Erase { saved: true, typed: "ERASE" }).unwrap_err();
        assert_eq!((error.code(), error.state), ("US-IMPORTANT", StickState::NothingChanged));
        // It stays blocked in the list.
        assert!(rig.sticks.list().unwrap().sticks.iter().any(|stick| stick.id == id && stick.verdict == view.verdict));
    }
    // Apple's own installer sticks have the folder of a system too, but beside the installer.
    let rig = Rig::new(stick("sdb", vec![fat(&["System/Library/CoreServices/x", "Install macOS Sequoia.app/Contents/x"])]));
    assert_eq!(rig.sticks.look(&rig.id()).unwrap().verdict, Verdict::Eligible);
    // The installer of Windows is not an installed Windows.
    let rig = Rig::new(stick("sdb", vec![fat(&["sources/install.wim", "bootmgr"])]));
    assert_eq!(rig.sticks.look(&rig.id()).unwrap().verdict, Verdict::Eligible);
}

/// Nobody can confirm a stick that was not shown first, or one that has changed since.
#[test]
fn a_confirmation_needs_a_look() {
    let rig = Rig::new(stick("sdb", vec![fat(&["a"])]));
    let id = rig.id();
    let yes = Choice::Erase { saved: true, typed: "ERASE" };
    assert_eq!(rig.sticks.confirm(&id, yes).unwrap_err().code(), "US-CONFIRM");
    rig.sticks.look(&id).unwrap();
    rig.fake.world().set(&block("sdb1"), BLOCK, "IdUUID", "ABCD-1234".into());
    assert_eq!(rig.sticks.confirm(&id, yes).unwrap_err().code(), "US-CHANGED");
}

/// A stick that comes while nobody is waiting is not missed.
#[test]
fn waiting_ends_when_a_stick_comes() {
    let rig = Rig::open(Fake::new());
    let wait = |limit| {
        let start = std::time::Instant::now();
        rig.sticks.wait_for_change(limit);
        start.elapsed()
    };
    let (short, long) = (Duration::from_millis(500), Duration::from_secs(20));
    rig.fake.plug(stick("sdb", vec![fat(&[])]));
    // The message is certainly here now, and nobody has waited for it.
    std::thread::sleep(short);
    assert!(wait(long) < long);
    assert!(wait(short) >= short, "nothing new");
}

/// The job hears at once that its stick is gone, and does not mix it up with another one.
#[test]
fn a_removal_is_heard() {
    let rig = Rig::open(Fake::new());
    rig.fake.plug(stick("sdb", vec![fat(&[])]));
    rig.fake.plug(Spec { serial: "S9", ..stick("sdc", vec![fat(&[])]) });
    let drives = rig.fake.drives();
    let watches: Vec<_> = drives.read().unwrap().drives.iter().map(|drive| drives.watch(drive)).collect();
    let gone = || {
        // The service tells it with its next answer.
        drives.read().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        watches.iter().map(|watch| watch.is_gone()).collect::<Vec<_>>()
    };
    assert_eq!(gone(), [false, false]);
    rig.fake.world().pull("sdc");
    assert_eq!(gone(), [false, true]);
    // Even if it is back.
    rig.fake.plug(Spec { serial: "S9", ..stick("sdc", vec![fat(&[])]) });
    rig.fake.world().pull("sdb");
    assert_eq!(gone(), [true, true]);
}

#[test]
fn an_ssd_is_told_from_a_hard_drive_by_its_name_or_by_a_clear_no() {
    let drive = Facts { removable: Tri::No, ..good() };
    assert!(!is_ssd(&drive, "Seagate Expansion"));
    assert!(is_ssd(&drive, "Samsung PSSD T7"));
    assert!(is_ssd(&drive, "SanDisk Extreme SSD"));
    assert!(!is_ssd(&drive, "Passdrive"), "a part of a word says nothing");
    assert!(is_ssd(&Facts { spins: Tri::No, ..drive }, ""));
}
