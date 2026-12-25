//! Where we work, and what a clean-up may touch.

use std::fs;
use std::path::Path;

use super::world::*;
use super::*;

fn refused(host: &dyn Host, folder: &Path) -> Option<FolderProblem> {
    match BuildFolder::open(host, folder) {
        Ok(_) => None,
        Err(BuildError::Folder(problem)) => Some(problem),
        Err(other) => panic!("{other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn system_folders_are_refused() {
    use FolderProblem::*;
    for (folder, problem) in [
        ("/", Root),
        ("//", Root),
        ("/usr", System),
        ("/usr/share/hackbook", System),
        ("/boot/efi", System),
        ("/efi/EFI", System),
        ("/media/somebody/STICK", System),
        ("/run/media/somebody/STICK", System),
        ("/home", System),
        ("/home/", System),
        ("/tmp", System),
        ("/dev/shm", System),
        ("/etc/", System),
        ("", NotPlain),
        ("builds", NotPlain),
        ("./builds", NotPlain),
        ("/tmp/../etc", NotPlain),
        ("/tmp/./x", NotPlain),
    ] {
        assert_eq!(refused(&RealHost, Path::new(folder)), Some(problem), "{folder:?}");
    }
}

#[test]
fn system_folders_of_windows_are_refused() {
    use crate::place::refused_on_windows;
    use FolderProblem::*;
    for (folder, problem) in [
        (r"C:\Users\Somebody\AppData\Local\Hackbook\builds", None),
        (r"d:/My files/Hackbook", None),
        (r"C:\", Some(Root)),
        (r"C:\\", Some(Root)),
        (r"C:", Some(NotPlain)),
        (r"C:builds", Some(NotPlain)),
        (r"\builds", Some(NotPlain)),
        (r"\\server\share\builds", Some(NotPlain)),
        (r"\\?\C:\builds", Some(NotPlain)),
        (r"\\.\PhysicalDrive1", Some(NotPlain)),
        (r"C:\builds:stream", Some(NotPlain)),
        (r"C:\builds\..\Windows", Some(NotPlain)),
        (r"C:\Windows ", Some(NotPlain)),
        (r"C:\WINDOWS\Temp", Some(System)),
        (r"C:\Program Files\Hackbook", Some(System)),
        (r"E:\EFI\OC", Some(System)),
        (r"C:\Users", Some(System)),
    ] {
        assert_eq!(refused_on_windows(folder), problem, "{folder}");
    }
}

#[cfg(unix)]
#[test]
fn links_files_and_missing_folders_are_refused() {
    let test = TestFolder::new();
    let real = test.0.join("real");
    fs::create_dir_all(real.join("builds")).unwrap();
    fs::write(test.0.join("file"), b"x").unwrap();
    std::os::unix::fs::symlink(&real, test.0.join("link")).unwrap();
    for (folder, problem) in [
        ("real", None),
        ("real/builds", None),
        ("link", Some(FolderProblem::Link)),
        ("link/builds", Some(FolderProblem::Link)),
        ("file", Some(FolderProblem::NotAFolder)),
        ("missing", Some(FolderProblem::NotAFolder)),
    ] {
        assert_eq!(refused(&RealHost, &test.0.join(folder)), problem, "{folder}");
    }
}

#[test]
fn sticks_and_network_drives_are_refused() {
    let test = TestFolder::new();
    for (drive, problem) in [
        (DriveKind::Internal, None),
        (DriveKind::Unknown, None),
        (DriveKind::Removable, Some(FolderProblem::Removable)),
        (DriveKind::Network, Some(FolderProblem::Network)),
    ] {
        let host = TestHost { drive: Some(drive), ..TestHost::default() };
        assert_eq!(refused(&host, &test.0), problem);
        // The home folder itself can be there: then there is no better place.
        let host = TestHost { drive: Some(drive), beside_home: true, ..TestHost::default() };
        assert_eq!(refused(&host, &test.0), None);
    }
}

#[cfg(unix)]
#[test]
fn the_drive_of_the_home_folder_is_known() {
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    assert!(RealHost.is_beside_home(&home));
    assert!(!RealHost.is_beside_home(std::path::Path::new("/proc")) && !RealHost.is_beside_home(&home.join("not/there")));
}

#[test]
fn nothing_is_added_to_a_finished_build() {
    let world = World::new();
    let built = world.build().unwrap().build;
    for folder in [built.folder.clone(), built.folder.join("EFI/OC")] {
        assert_eq!(refused(&RealHost, &folder), Some(FolderProblem::InsideBuild));
    }
}

/// A made-up Linux with one drive of each kind.
#[cfg(unix)]
#[test]
fn linux_drives_are_recognised() {
    use crate::place::linux::{drive_kind, drive_name, is_drive_root, on_volume, volume};
    use std::os::unix::fs::symlink;

    // The word "usb3" in the path of the test itself must not matter.
    let test = TestFolder::new();
    let root = test.0.join("usb3");
    let write = |path: &str, text: &str| {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    let link = |from: &str, to: &str| {
        let from = root.join(from);
        fs::create_dir_all(from.parent().unwrap()).unwrap();
        symlink(root.join(to), from).unwrap();
    };
    let nvme = "sys/devices/pci0000:00/0000:01:00.0/nvme/nvme0/nvme0n1";
    let usb = "sys/devices/pci0000:00/0000:00:14.0/usb1/1-2/1-2:1.0/host6/target6:0:0/6:0:0:0/block/sdb";
    let card = "sys/devices/pci0000:00/0000:02:00.0/mmc_host/mmc0/mmc0:0001/block/mmcblk0";
    let locked = "sys/devices/virtual/block/dm-0";
    let locked_usb = "sys/devices/virtual/block/dm-1";
    let looped = "sys/devices/virtual/block/loop0";
    write(&format!("{nvme}/removable"), "0\n");
    write(&format!("{nvme}/nvme0n1p3/partition"), "3\n");
    // A USB hard drive: it does not call itself removable.
    write(&format!("{usb}/removable"), "0\n");
    write(&format!("{usb}/sdb1/partition"), "1\n");
    write(&format!("{card}/removable"), "0\n");
    write(&format!("{card}/device/type"), "SD\n");
    for (disk, below) in [(locked, format!("{nvme}/nvme0n1p3")), (locked_usb, format!("{usb}/sdb1"))] {
        write(&format!("{disk}/removable"), "0\n");
        link(&format!("{disk}/slaves/one"), &below);
    }
    write(&format!("{looped}/removable"), "0\n");
    write("dev/dm-0", "");
    link("dev/mapper/home", "dev/dm-0");
    link("sys/class/block/dm-0", locked);
    link("sys/dev/block/259:3", &format!("{nvme}/nvme0n1p3"));
    link("sys/dev/block/8:17", &format!("{usb}/sdb1"));
    link("sys/dev/block/179:0", card);
    link("sys/dev/block/252:1", locked_usb);
    link("sys/dev/block/7:0", looped);
    write("dev/sdb1", "");
    link("dev/disk/by-uuid/34D3-D86D", "dev/sdb1");
    link("dev/disk/by-uuid/0a1b", "dev/dm-0");
    write(
        "proc/self/mountinfo",
        "30 1 259:3 / / rw,noatime shared:1 - ext4 /dev/nvme0n1p3 rw\n\
         31 30 0:40 /@home /home rw - btrfs /dev/mapper/home rw\n\
         32 30 8:17 / /data/USB\\040disk rw master:3 - ext4 /dev/sdb1 rw\n\
         33 30 179:0 / /data/card rw - ext4 /dev/mmcblk0 rw\n\
         34 30 252:1 / /data/secret rw - ext4 /dev/mapper/secret rw\n\
         35 30 0:50 / /data/share rw - nfs4 server:/share rw\n\
         36 30 7:0 / /data/image rw - ext4 /dev/loop0 rw\n\
         37 30 0:60 / /data/other rw - zfs pool/other rw\n\
         38 30 0:61 / /tmp rw - tmpfs tmpfs rw\n\
         broken line\n",
    );
    for (folder, kind) in [
        ("/data/builds", DriveKind::Internal),
        ("/home/somebody/builds", DriveKind::Internal),
        ("/data/USB disk/builds", DriveKind::Removable),
        ("/data/USB disk 2", DriveKind::Internal),
        ("/data/card/x", DriveKind::Removable),
        ("/data/secret/x", DriveKind::Removable),
        ("/data/share/x", DriveKind::Network),
        ("/data/image/x", DriveKind::Unknown),
        ("/data/other/x", DriveKind::Unknown),
        ("/tmp/x", DriveKind::Internal),
    ] {
        assert_eq!(drive_kind(&root, Path::new(folder)), kind, "{folder}");
    }
    assert_eq!(is_drive_root(&root, Path::new("/data/USB disk")), Tri::Yes);
    assert_eq!(is_drive_root(&root, Path::new("/data/USB disk/x")), Tri::No);
    // Each stick has its own number, also if two of them get the same path.
    assert_eq!(volume(&root, Path::new("/data/USB disk/EFI")).as_deref(), Some("34D3-D86D"));
    assert_eq!(volume(&root, Path::new("/home/x")).as_deref(), Some("0a1b"), "Btrfs is found by its name");
    assert_eq!(volume(&root, Path::new("/data/card/x")), None);
    assert_eq!(volume(&root, Path::new("/tmp/x")), None);
    assert_eq!(on_volume(&root, Path::new("/data/USB disk/EFI")).as_deref(), Some("/EFI"));
    assert_eq!(on_volume(&root, Path::new("/data/USB disk")).as_deref(), Some("/"));
    assert_eq!(drive_name(&root, Path::new("/data/USB disk/EFI")), None);
    let disk = fs::canonicalize(root.join("sys/dev/block/8:17")).unwrap().parent().unwrap().to_owned();
    fs::create_dir_all(disk.join("device")).unwrap();
    for (maker, model, name) in [("SanDisk \n", "Ultra           \n", Some("SanDisk Ultra")), ("ATA\n", "Samsung  SSD 870\n", Some("Samsung SSD 870")), ("Kingston", "Kingston XS1000", Some("Kingston XS1000")), ("SanDisk", "", None), ("x", "a\u{1b}b", None)] {
        fs::write(disk.join("device/vendor"), maker).unwrap();
        fs::write(disk.join("device/model"), model).unwrap();
        assert_eq!(drive_name(&root, Path::new("/data/USB disk/EFI")).as_deref(), name);
    }
    // A system that says nothing.
    assert_eq!(volume(&root.join("empty"), Path::new("/x")), None);
    assert_eq!(on_volume(&root.join("empty"), Path::new("/x")), None);
    assert_eq!(drive_kind(&root.join("empty"), Path::new("/x")), DriveKind::Unknown);
    assert_eq!(is_drive_root(&root.join("empty"), Path::new("/x")), Tri::Unknown);
}

#[cfg(unix)]
#[test]
fn a_clean_up_touches_only_our_folders() {
    let world = World::new();
    let built = world.build().unwrap().build;
    let outside = TestFolder::new();
    fs::write(outside.0.join("photo.jpg"), b"mine").unwrap();
    let at = |name: &str| world.folder.0.join(name);
    // Looks like ours, but has no marker, or a marker for something else.
    for (name, marker) in [("0123456789abcdef", None), ("0123456789abcde0", Some("0123456789abcdef"))] {
        let folder = at(&format!(".staging-{name}"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("letter.txt"), b"mine").unwrap();
        if let Some(id) = marker {
            fs::write(folder.join(".hackbook-build"), format!("Hackbook made this folder. Build {id}\n")).unwrap();
        }
    }
    // Other names, a link instead of a folder, and a lock file with content.
    fs::create_dir(at(".staging-mine")).unwrap();
    fs::create_dir(at("ocs_folder")).unwrap();
    std::os::unix::fs::symlink(&outside.0, at(".staging-0123456789abcde1")).unwrap();
    fs::write(at(".staging-0123456789abcde2.lock"), b"mine").unwrap();
    let before = (world.folder.names(), contents(&world.folder.0));

    // Two that are ours: one with a link that leads out of it, one without any file yet.
    let ours = at(".staging-0123456789abcde3");
    fs::create_dir_all(ours.join("EFI")).unwrap();
    fs::write(ours.join(".hackbook-build"), "Hackbook made this folder. Build 0123456789abcde3\n").unwrap();
    std::os::unix::fs::symlink(&outside.0, ours.join("EFI/link")).unwrap();
    fs::create_dir(at(".staging-0123456789abcde4")).unwrap();

    let done = world.store().clean_up().unwrap();
    assert_eq!(done, CleanUp { removed: 2, running: 0, left: 4 });
    assert_eq!((world.folder.names(), contents(&world.folder.0)), before);
    assert_eq!(fs::read(outside.0.join("photo.jpg")).unwrap(), b"mine");
    assert_eq!(world.store().finished().unwrap(), [built]);
}

/// A second window starts while the first one builds.
#[test]
fn a_running_job_is_left_alone() {
    let mut world = World::new();
    let folder = world.folder.0.clone();
    world.validator.on_check = Box::new(move |config| {
        let store = BuildFolder::open(&RealHost, &folder).unwrap();
        assert_eq!(store.clean_up().unwrap(), CleanUp { running: 1, ..CleanUp::default() });
        assert_eq!(store.finished().unwrap(), []);
        assert!(config.is_file());
    });
    world.build().unwrap();
    assert_eq!(world.folder.names().len(), 1);
}

/// Leaves the folder of a build that died, and gives the path of its lock.
fn left_over(world: &World) -> std::path::PathBuf {
    let steps = TestHost::default();
    let good = world.build_on(&steps).unwrap().build;
    fs::remove_dir_all(good.folder).unwrap();
    let last = steps.steps.load(Ordering::Relaxed) - 3;
    world.build_on(&TestHost::failing(last, std::io::ErrorKind::Other, true)).unwrap_err();
    let lock = world.folder.names().into_iter().find(|name| name.ends_with(".lock")).unwrap();
    world.folder.0.join(lock)
}

/// A program that starts has a copy of our locks for a moment. That is no running job.
#[test]
fn a_lock_that_is_held_for_a_moment_is_no_running_job() {
    let world = World::new();
    let lock = fs::File::options().write(true).open(left_over(&world)).unwrap();
    lock.try_lock().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(12));
            drop(lock);
        });
        assert_eq!(world.store().clean_up().unwrap(), CleanUp { removed: 1, ..CleanUp::default() });
    });
    assert_eq!(world.folder.names().len(), 0);
}

/// The answers are from a real macOS 15, except for the stick.
#[test]
fn what_macos_says_about_its_drives() {
    use crate::place::mac::{disk, Info};
    let xml = |inside: &str| format!(r#"<plist version="1.0"><dict>{inside}</dict></plist>"#).into_bytes();
    let word = |key: &str, value: &str| format!("<key>{key}</key><string>{value}</string>");
    // APFS: the drive below it counts.
    let root = xml(&format!("<key>APFSPhysicalStores</key><array><dict>{}</dict></array>{}{}{}", word("APFSPhysicalStore", "disk0s2"), word("BusProtocol", "SATA"), word("MediaName", ""), word("ParentWholeDisk", "disk1")));
    assert_eq!(disk(&root).as_deref(), Some("disk0"));
    let whole = xml(&format!("{}{}<key>Internal</key><true/>", word("BusProtocol", "SATA"), word("MediaName", "WD Blue  SN570 Media")));
    let efi = xml(&format!("{}{}{}", word("ParentWholeDisk", "disk0"), word("DiskUUID", "69A8AF57"), word("VolumeUUID", "0E239BC6")));
    assert_eq!(Info::read(&efi, Some(&whole)), Some(Info { kind: DriveKind::Internal, name: Some("WD Blue SN570".into()), volume: Some("69A8AF57".into()) }));
    let stick = xml(&format!("{}{}<key>Internal</key><false/>", word("BusProtocol", "USB"), word("MediaName", "Ultra")));
    // A stick with the old scheme has no name for its partition, only for the volume.
    let part = xml(&format!("{}{}", word("ParentWholeDisk", "disk2"), word("VolumeUUID", "0E239BC6")));
    assert_eq!(Info::read(&part, Some(&stick)), Some(Info { kind: DriveKind::Removable, name: Some("Ultra".into()), volume: Some("0E239BC6".into()) }));
    assert_eq!(Info::read(&xml(""), None).map(|info| info.kind), Some(DriveKind::Unknown));
    assert_eq!((disk(b"?"), disk(&xml(&word("ParentWholeDisk", "disk; rm"))), Info::read(b"?", None)), (None, None, None));
}
