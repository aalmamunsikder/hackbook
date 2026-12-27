//! Writing and reading back: 07, 7.6, and test 54.

use std::fs;
use std::io::{self, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use hackbook_types::{BuildProfile, RelPath};

use super::fake::*;
use super::rig::*;
use crate::*;

/// Changes a file each time the stick is mounted for reading, `times` times.
fn damage(rig: &Rig, times: u32, change: fn(&std::path::Path)) -> Arc<AtomicU32> {
    let seen = Arc::new(AtomicU32::new(0));
    let count = seen.clone();
    let mut mounts = 0;
    rig.fake.world().hook = Some(Box::new(move |world, _, member| {
        if member != "Mount" {
            return;
        }
        mounts += 1;
        // Writing, reading, writing again, reading again.
        if mounts % 2 == 0 && count.load(Ordering::SeqCst) < times {
            count.fetch_add(1, Ordering::SeqCst);
            change(&world.folder("sdb"));
        }
    }));
    seen
}

#[test]
fn a_changed_byte_is_written_once_more() {
    let flip = |folder: &std::path::Path| {
        let path = folder.join("com.apple.recovery.boot/BaseSystem.dmg");
        let mut bytes = fs::read(&path).unwrap();
        bytes[1_500_000] ^= 1;
        fs::write(path, bytes).unwrap();
    };
    let gone = |folder: &std::path::Path| fs::remove_file(folder.join("EFI/OC/OpenCore.efi")).unwrap();
    for change in [flip as fn(&std::path::Path), gone] {
        let (rig, files) = (Rig::new(stick("sdb", vec![fat(&[])])), Files::new());
        let seen = damage(&rig, 1, change);
        let made = rig.make(&files).unwrap();
        // It is right now, but it was not at first.
        assert!(made.unsteady && made.messages().iter().any(|key| key.as_str() == "usb.done.unsteady"));
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        let mut found = contents(&rig.fake.world().folder("sdb"));
        found.remove("hackbook-usb.json");
        assert_eq!(found, files.expected());

        // Not endlessly.
        let rig = Rig::new(stick("sdb", vec![fat(&[])]));
        let seen = damage(&rig, 9, change);
        let error = rig.make(&files).unwrap_err();
        assert_eq!((error.code(), error.state), ("US-VERIFY", StickState::PartlyWritten));
        assert_eq!(seen.load(Ordering::SeqCst), 2);
        let found = contents(&rig.fake.world().folder("sdb"));
        assert!(!found.contains_key("EFI/BOOT/BOOTx64.efi"), "it must not start a PC");
    }
}

#[test]
fn nothing_too_much_and_no_wrong_marker() {
    let extra = |folder: &std::path::Path| write(&folder.join("EFI/OC/Kexts/Other.kext/x"), "x");
    let marker = |folder: &std::path::Path| write(&folder.join("hackbook-usb.json"), "{}");
    for change in [extra as fn(&std::path::Path), marker] {
        let rig = Rig::new(stick("sdb", vec![fat(&[])]));
        damage(&rig, 1, change);
        assert_eq!(rig.make(&Files::new()).unwrap_err().code(), "US-VERIFY");
    }
    // Systems put their own folders on every stick.
    let rig = Rig::new(stick("sdb", vec![fat(&[])]));
    damage(&rig, 1, |folder| write(&folder.join("System Volume Information/x"), "x"));
    rig.make(&Files::new()).unwrap();
}

/// Pulled out while the files are read back: the stick must never count as finished.
#[test]
fn a_stick_is_complete_only_after_it_was_read_back() {
    let (rig, files) = (Rig::new(stick("sdb", vec![fat(&[])])), Files::new());
    let seen = std::cell::RefCell::new(None);
    rig.make_with(&files, &Stop::default(), &|event| {
        if event.step == Step::CheckCopy && seen.borrow().is_none() {
            *seen.borrow_mut() = contents(&rig.fake.world().folder("sdb")).get("hackbook-usb.json").cloned();
        }
    })
    .unwrap();
    let marker = String::from_utf8(seen.into_inner().unwrap()).unwrap();
    assert!(marker.contains("\"incomplete\""), "{marker}");
    let place = rig.fake.world().folder("sdb");
    assert!(fs::read_to_string(place.join("hackbook-usb.json")).unwrap().contains("\"complete\""));
}

/// Writing the marker was cut short, so only its second name is there.
#[test]
fn a_marker_under_its_second_name_still_counts() {
    let (rig, files) = (Rig::new(stick("sdb", vec![fat(&[])])), Files::new());
    for member in ["PowerOff", "Eject"] {
        rig.fake.world().errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
    }
    rig.make(&files).unwrap();
    let at = rig.fake.world().folder("sdb");
    fs::rename(at.join("hackbook-usb.json"), at.join("hackbook-usb.new")).unwrap();
    let id = rig.id();
    assert_eq!(rig.sticks.look(&id).unwrap().contents, Some(Contents::MadeByUs));
    let confirmed = rig.sticks.confirm(&id, Choice::Update).unwrap();
    let builds = files.builds();
    let load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap();
    rig.sticks.update(confirmed, &load, &Stop::default(), &|_| {}).unwrap();
    assert!(at.join("hackbook-usb.json").exists() && !at.join("hackbook-usb.new").exists());
}

/// The first change of an update fails. The old marker is still there, so nothing has changed.
#[test]
fn a_marker_that_can_not_be_written_leaves_the_old_one() {
    let (rig, files) = (Rig::new(stick("sdb", vec![fat(&[])])), Files::new());
    for member in ["PowerOff", "Eject"] {
        rig.fake.world().errors.insert(member, "org.freedesktop.UDisks2.Error.Failed");
    }
    rig.make(&files).unwrap();
    let at = rig.fake.world().folder("sdb");
    // Nothing can be written under this name.
    fs::create_dir(at.join("hackbook-usb.new")).unwrap();
    let id = rig.id();
    rig.sticks.look(&id).unwrap();
    let confirmed = rig.sticks.confirm(&id, Choice::Update).unwrap();
    let builds = files.builds();
    let load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap();
    let error = rig.sticks.update(confirmed, &load, &Stop::default(), &|_| {}).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-WRITE", StickState::NothingChanged));
    assert_eq!(rig.sticks.look(&id).unwrap().contents, Some(Contents::MadeByUs));
}

/// The desktop is faster and mounts the new volume in its own way.
#[test]
fn a_volume_that_is_mounted_already_is_mounted_again() {
    let rig = Rig::new(stick("sdb", vec![fat(&[])]));
    let mut made = false;
    rig.fake.world().hook = Some(Box::new(move |world, _, member| {
        if member == "Mount" && !made {
            made = true;
            let folder = world.folder("sdb").to_str().unwrap().as_bytes().to_vec();
            world.set(&block("sdb1"), FILESYSTEM, "MountPoints", vec![folder].into());
        }
    }));
    rig.make(&Files::new()).unwrap();
}

/// The folder does not belong to the stick, so nothing may be written there.
#[test]
fn files_go_to_the_right_device_or_nowhere() {
    let rig = Rig::new(stick("sdb", vec![fat(&[])]));
    rig.fake.world().made = vec![(BLOCK, "DeviceNumber", 12345_u64.into())];
    // The kernel says the same, so this is about the folder only.
    rig.fake.world().hook = Some(Box::new(|world, _, member| {
        if member == "GetManagedObjects" && world.objects.contains_key(&block("sdb1")) {
            let number = &world.objects[&block("sdb1")][BLOCK]["DeviceNumber"];
            if *number == 12345_u64.into() {
                let text = format!("{}:{}", rustix::fs::major(12345), rustix::fs::minor(12345));
                write(&world.root.join("sys/block/sdb/sdb1/dev"), text);
            }
        }
    }));
    let error = rig.make(&Files::new()).unwrap_err();
    assert_eq!((error.code(), error.state), ("US-CHANGED", StickState::Erased));
    assert!(contents(&rig.fake.world().folder("sdb")).is_empty());
}

// --- a stick that can't be written -----------------------------------------

/// The real thing, except for new files.
struct Faulty<D> {
    drives: D,
    /// So many bytes fit.
    room: Arc<std::sync::Mutex<usize>>,
    kind: io::ErrorKind,
}

struct FaultyFile {
    out: Box<dyn Output>,
    room: Arc<std::sync::Mutex<usize>>,
    kind: io::ErrorKind,
}

impl Write for FaultyFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut room = self.room.lock().unwrap();
        let left = room.checked_sub(bytes.len());
        // After the first error nothing fits any more.
        *room = left.unwrap_or(0);
        left.ok_or(self.kind)?;
        self.out.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

impl Output for FaultyFile {
    fn flush_to_stick(&mut self) -> io::Result<()> {
        self.out.flush_to_stick()
    }
}

impl<D: Drives> Drives for Faulty<D> {
    fn read(&self) -> Result<Reading, DriveError> {
        self.drives.read()
    }
    fn wait_for_change(&self, limit: std::time::Duration) {
        self.drives.wait_for_change(limit)
    }
    fn watch(&self, drive: &Drive) -> Box<dyn Watch> {
        self.drives.watch(drive)
    }
    fn ask_first(&self) -> Result<(), DriveError> {
        self.drives.ask_first()
    }
    fn mount(&self, volume: &str, read_only: bool) -> Result<Mounted, DriveError> {
        self.drives.mount(volume, read_only)
    }
    fn unmount(&self, volume: &str) -> Result<(), DriveError> {
        self.drives.unmount(volume)
    }
    fn erase(&self, drive: &Identity) -> Result<(), DriveError> {
        self.drives.erase(drive)
    }
    fn make_volume(&self, drive: &Identity, new: &NewVolume, area: Option<&NewArea>) -> Result<String, DriveError> {
        self.drives.make_volume(drive, new, area)
    }
    fn open_area(&self, drive: &Identity, area: &NewArea, volume: &str) -> Result<Box<dyn Area + '_>, DriveError> {
        self.drives.open_area(drive, area, volume)
    }
    fn release(&self, drive: &Identity) -> Result<(), DriveError> {
        self.drives.release(drive)
    }
    fn keep_awake(&self) -> Option<Box<dyn std::any::Any + Send>> {
        self.drives.keep_awake()
    }
    fn create(&self, on: &Mounted, path: &RelPath) -> io::Result<Box<dyn Output>> {
        let out = self.drives.create(on, path)?;
        Ok(Box::new(FaultyFile { out, room: self.room.clone(), kind: self.kind }))
    }
}

/// A stick that holds less than it says, and one that locks itself.
#[test]
fn a_stick_that_can_not_be_written() {
    for (room, kind) in [(0, io::ErrorKind::ReadOnlyFilesystem), (1_000, io::ErrorKind::StorageFull), (2_500_000, io::ErrorKind::StorageFull)] {
        let mut rig = Rig::open(Fake::new());
        let faulty = Faulty { drives: rig.fake.drives(), room: Arc::new(std::sync::Mutex::new(room)), kind };
        rig.sticks = Sticks::with_clock(Box::new(faulty), 0, Allowed::Sticks, Box::new(rig.clock.clone())).unwrap();
        rig.fake.plug(stick("sdb", vec![fat(&[])]));
        let error = rig.make(&Files::new()).unwrap_err();
        assert_eq!((error.code(), error.state), ("US-WRITE", StickState::PartlyWritten), "{room}");
        assert!(!contents(&rig.fake.world().folder("sdb")).contains_key("EFI/BOOT/BOOTx64.efi"));
        assert!(rig.fake.may_sleep());
    }
}

/// A cable with a bad contact: the write fails first, and the system notices only a moment later that the stick is gone.
/// The kernel turns such a stick read-only, or says that there is no such device.
#[test]
fn a_connection_that_breaks_is_not_a_bad_stick() {
    for kind in [io::ErrorKind::Other, io::ErrorKind::ReadOnlyFilesystem] {
        let mut rig = Rig::open(Fake::new());
        let room = Arc::new(std::sync::Mutex::new(2_000_000));
        let faulty = Faulty { drives: rig.fake.drives(), room: room.clone(), kind };
        rig.sticks = Sticks::with_clock(Box::new(faulty), 0, Allowed::Sticks, Box::new(rig.clock.clone())).unwrap();
        rig.fake.plug(stick("sdb", vec![fat(&[])]));
        let mut looks = 0;
        rig.fake.world().hook = Some(Box::new(move |world, _, member| {
            looks += u32::from(member == "GetManagedObjects" && *room.lock().unwrap() == 0);
            if looks == 3 {
                world.pull("sdb");
            }
        }));
        let error = rig.make(&Files::new()).unwrap_err();
        assert_eq!((error.code(), error.state), ("US-REMOVED", StickState::PartlyWritten), "{kind:?}");
    }
}

/// Rule V1, as far as it can be seen from outside.
#[test]
fn the_start_file_is_written_last() {
    let files = Files::new();
    let builds = files.builds();
    let load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap();
    let order: Vec<&str> = load.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(
        order,
        [
            "com.apple.recovery.boot/.contentDetails",
            "com.apple.recovery.boot/BaseSystem.chunklist",
            "com.apple.recovery.boot/BaseSystem.dmg",
            "Licences/OpenCore.txt",
            "START HERE.html",
            "EFI/OC/Kexts/Lilu.kext/Contents/Info.plist",
            "EFI/OC/OpenCore.efi",
            "EFI/OC/config.plist",
            "EFI/BOOT/BOOTx64.efi",
        ]
    );
    assert!(load.needed().files > load.bytes());
}

/// Names and sizes are checked before anybody is asked for a stick.
#[test]
fn files_that_do_not_fit_are_refused() {
    let refused = |files: &Files| Load::new(&files.builds(), &files.build, files.recovery.as_ref()).map(drop);
    let mut files = Files::new();
    refused(&files).unwrap();
    files.recovery.as_mut().unwrap().image.size = u64::from(u32::MAX);
    refused(&files).unwrap();
    files.recovery.as_mut().unwrap().image.size += 1;
    assert_eq!(refused(&files), Err(Problem::FilesDoNotFit));
    // An installer without macOS, and macOS for a build that needs none.
    files.recovery = None;
    assert_eq!(refused(&files), Err(Problem::Files));
    let mut daily = Files::with(startup_files("one"), BuildProfile::Daily);
    refused(&daily).unwrap();
    daily.recovery = Files::new().recovery;
    assert_eq!(refused(&daily), Err(Problem::Files));

    for extra in ["EFI/oc/x", "hackbook-usb.json", "com.apple.recovery.boot/BASESYSTEM.dmg", "START HERE.html/x"] {
        let mut all = startup_files("one");
        all.retain(|(path, _)| !extra.starts_with(path));
        all.push((extra, b"x".to_vec()));
        if extra == "START HERE.html/x" {
            // A folder with this name is fine. It is only odd.
            refused(&Files::with(all, BuildProfile::Install)).unwrap();
        } else {
            assert_eq!(refused(&Files::with(all, BuildProfile::Install)), Err(Problem::FilesDoNotFit), "{extra}");
        }
    }
    let mut all = startup_files("one");
    all.remove(0);
    assert_eq!(refused(&Files::with(all, BuildProfile::Install)), Err(Problem::FilesDoNotFit));
}

/// As on Windows, where the question for administrator rights is open for as long as the person likes.
struct Asking<D> {
    drives: D,
    meanwhile: Box<dyn Fn() -> Result<(), DriveError> + Send + Sync>,
}

impl<D: Drives> Drives for Asking<D> {
    fn read(&self) -> Result<Reading, DriveError> {
        self.drives.read()
    }
    fn wait_for_change(&self, limit: std::time::Duration) {
        self.drives.wait_for_change(limit)
    }
    fn watch(&self, drive: &Drive) -> Box<dyn Watch> {
        self.drives.watch(drive)
    }
    fn ask_first(&self) -> Result<(), DriveError> {
        (self.meanwhile)()
    }
    fn mount(&self, volume: &str, read_only: bool) -> Result<Mounted, DriveError> {
        self.drives.mount(volume, read_only)
    }
    fn unmount(&self, volume: &str) -> Result<(), DriveError> {
        self.drives.unmount(volume)
    }
    fn erase(&self, drive: &Identity) -> Result<(), DriveError> {
        self.drives.erase(drive)
    }
    fn make_volume(&self, drive: &Identity, new: &NewVolume, area: Option<&NewArea>) -> Result<String, DriveError> {
        self.drives.make_volume(drive, new, area)
    }
    fn open_area(&self, drive: &Identity, area: &NewArea, volume: &str) -> Result<Box<dyn Area + '_>, DriveError> {
        self.drives.open_area(drive, area, volume)
    }
    fn release(&self, drive: &Identity) -> Result<(), DriveError> {
        self.drives.release(drive)
    }
    fn keep_awake(&self) -> Option<Box<dyn std::any::Any + Send>> {
        self.drives.keep_awake()
    }
}

#[test]
fn files_that_come_while_the_system_asks_are_not_erased() {
    let with = |meanwhile: fn(&std::path::Path) -> Result<(), DriveError>| {
        let mut rig = Rig::open(Fake::new());
        let folder = Arc::new(std::sync::Mutex::new(std::path::PathBuf::new()));
        let there = folder.clone();
        let asking = Asking { drives: rig.fake.drives(), meanwhile: Box::new(move || meanwhile(&there.lock().unwrap())) };
        rig.sticks = Sticks::with_clock(Box::new(asking), 0, Allowed::Sticks, Box::new(rig.clock.clone())).unwrap();
        rig.fake.plug(stick("sdb", vec![fat(&["Old/a.txt"])]));
        *folder.lock().unwrap() = rig.fake.world().folder("sdb");
        let result = rig.make(&Files::new());
        let left = contents(&rig.fake.world().folder("sdb"));
        (result, left)
    };
    let (error, files) = with(|folder| {
        write(&folder.join("Holiday/new.jpg"), "new");
        Ok(())
    });
    let error = error.unwrap_err();
    assert_eq!((&error.problem, error.state), (&Problem::NewFiles, StickState::NothingChanged));
    assert!(files.contains_key("Holiday/new.jpg") && files.contains_key("Old/a.txt"));
    // The person says no.
    let (error, files) = with(|_| Err(DriveError::Refused));
    assert_eq!(error.unwrap_err().state, StickState::NothingChanged);
    assert!(files.contains_key("Old/a.txt"));
    with(|_| Ok(())).0.unwrap();
}
