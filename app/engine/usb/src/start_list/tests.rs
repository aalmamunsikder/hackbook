use std::collections::BTreeMap;

use super::*;

const MINE: [u8; 16] = [0x33, 0x22, 0x11, 0x00, 0x55, 0x44, 0x77, 0x66, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0x9d];

/// A list in the memory. `stubborn` is a variable that the PC says it has changed, but has not. `full` refuses new ones.
#[derive(Clone, Default)]
struct Made {
    all: BTreeMap<String, Vec<u8>>,
    stubborn: Option<&'static str>,
    full: bool,
    below: bool,
}

impl Firmware for Made {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, ()> {
        Ok(self.all.get(name).cloned())
    }
    fn set(&mut self, name: &str, value: &[u8]) -> Result<(), ()> {
        if self.full && !self.all.contains_key(name) {
            return Err(());
        }
        if self.stubborn != Some(name) {
            self.all.insert(name.into(), value.to_vec());
        }
        Ok(())
    }
    fn remove(&mut self, name: &str) -> Result<(), ()> {
        self.all.remove(name).map(drop).ok_or(())
    }
    fn is_below_opencore(&self) -> bool {
        self.below
    }
}

/// Windows at 0, Ubuntu at 3 and a network start in a form of its own at 5.
fn pc() -> Made {
    let mut made = Made::default();
    let other = |name: &str| [&1_u32.to_le_bytes()[..], &4_u16.to_le_bytes(), &name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>(), &[0x7f, 0xff, 4, 0]].concat();
    for (name, value) in [("Boot0000", other("Windows Boot Manager")), ("Boot0003", other("ubuntu")), ("Boot0005", vec![1, 2, 3]), ("BootOrder", bytes(&[3, 0, 5]))] {
        made.all.insert(name.into(), value);
    }
    made
}

fn area(guid: u8, names: &[&str]) -> Area {
    let mut id = MINE;
    id[15] = guid;
    Area { part: Part { number: 1, start: 2048, size: 409_600, guid: id }, drive: "WD Blue SN570".into(), names: names.iter().map(|name| (*name).to_owned()).collect() }
}

const SHARED: [&str; 6] = ["BOOT", "Microsoft", "OC", "ubuntu", "hackbook.txt", "OC/OpenCore.efi"];

fn order(made: &Made) -> Vec<u16> {
    numbers(&made.all["BootOrder"]).unwrap()
}

#[test]
fn an_entry_has_the_form_that_a_pc_expects() {
    let part = area(0x9d, &[]).part;
    let bytes = option::write(&part);
    // As `efibootmgr` writes it.
    assert_eq!(bytes[..6], [1, 0, 0, 0, 92, 0]);
    let path = 6 + ("macOS (OpenCore)".len() + 1) * 2;
    assert_eq!(bytes[path..path + 24], [4, 1, 42, 0, 1, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0x40, 6, 0, 0, 0, 0, 0]);
    assert_eq!(bytes[path + 40..path + 46], [2, 2, 4, 4, 46, 0]);
    assert!(bytes.ends_with(&[b'i', 0, 0, 0, 0x7f, 0xff, 4, 0]));
    let entry = option::read(&bytes).unwrap();
    assert!(entry.starts(&part) && entry.is_ours());
    assert!(!entry.starts(&area(1, &[]).part));
    assert_eq!(guid_text(&part.guid), "00112233-4455-6677-8899-aabbccddee9d");
    // Nothing that was cut short is an entry, and nothing stops the program.
    for length in 0..bytes.len() {
        assert_eq!(option::read(&bytes[..length]), None, "{length}");
    }
    let mut odd = bytes.clone();
    odd[path + 2] = 1;
    assert_eq!(option::read(&odd), None);
}

#[test]
fn once_then_always_then_as_before() {
    let (before, areas) = (pc(), [area(0x9d, &SHARED), area(1, &["BOOT", "Microsoft"])]);
    let mut made = before.clone();
    let done = Answer::Done { place: Place { id: "00112233-4455-6677-8899-aabbccddee9d".into(), drive: "WD Blue SN570".into(), systems: vec!["Windows".into(), "Ubuntu".into()] } };
    assert_eq!(change(Step::Once, None, &mut made, &areas), done);
    // The usual start is the same, and only the next one is ours.
    assert_eq!((order(&made), &made.all["BootNext"]), (vec![3, 0, 5, 1], &vec![1, 0]));
    // A second time makes no second entry.
    made.all.remove("BootNext");
    assert_eq!(change(Step::Once, None, &mut made, &areas), done);
    assert_eq!((made.all.len(), order(&made)), (6, vec![3, 0, 5, 1]));
    assert_eq!(change(Step::Always, None, &mut made, &areas), done);
    assert_eq!(order(&made), [1, 3, 0, 5]);
    assert_eq!(change(Step::Out, None, &mut made, &areas), Answer::Gone);
    assert_eq!(made.all, before.all);
    assert_eq!(change(Step::Out, None, &mut made, &[]), Answer::Gone);
    assert_eq!(made.all, before.all);
}

/// What it would change then is a list that only OpenCore reads.
#[test]
fn a_system_from_the_menu_changes_nothing() {
    for step in [Step::Once, Step::Always, Step::Out] {
        let mut made = Made { below: true, ..pc() };
        assert_eq!(change(step, None, &mut made, &[area(1, &SHARED)]), Answer::Failed { why: Fault::Menu });
        assert_eq!(made.all, pc().all);
    }
}

#[test]
fn only_a_drive_that_is_certain() {
    for names in [&["BOOT", "Microsoft"][..], &["OC", "OC/OpenCore.efi"], &["hackbook.txt", "OC"], &[]] {
        let mut made = pc();
        assert_eq!(change(Step::Once, None, &mut made, &[area(1, names)]), Answer::Nowhere);
        assert_eq!(made.all, pc().all);
    }
    let (mut made, two) = (pc(), [area(1, &SHARED), area(2, &SHARED)]);
    let Answer::Several { places } = change(Step::Once, None, &mut made, &two) else { panic!("two drives") };
    assert_eq!((places.len(), &made.all), (2, &pc().all));
    let Answer::Done { place } = change(Step::Once, Some(&places[1].id), &mut made, &two) else { panic!("one drive") };
    assert_eq!(place, places[1]);
    assert_eq!(change(Step::Once, Some("another"), &mut pc(), &two), Answer::Nowhere);
}

/// Another program has made an entry for the same startup files. We may use it, but never remove it.
#[test]
fn an_entry_of_the_person_goes_back_to_the_end() {
    let foreign = |guid| {
        let mut entry = option::write(&area(guid, &[]).part);
        // "macOS" becomes "nacOS".
        entry[6] = b'n';
        entry
    };
    let mut before = pc();
    before.all.extend([("Boot0007".to_owned(), foreign(1)), ("Boot0008".to_owned(), foreign(2)), ("BootOrder".to_owned(), bytes(&[3, 0, 5, 8, 7]))]);
    let areas = [area(1, &SHARED)];
    let mut made = before.clone();
    assert!(matches!(change(Step::Once, None, &mut made, &areas), Answer::Done { .. }));
    assert_eq!((order(&made), &made.all["BootNext"]), (vec![3, 0, 5, 8, 7], &vec![7, 0]));
    // The next start would still be OpenCore.
    assert_eq!(change(Step::Out, None, &mut made, &areas), Answer::Gone);
    assert_eq!(made.all, before.all);
    assert!(matches!(change(Step::Always, None, &mut made, &areas), Answer::Done { .. }));
    assert_eq!(order(&made), [7, 3, 0, 5, 8]);
    let id = guid_text(&areas[0].part.guid);
    // The id is enough if the drive can't be read, and without both nobody knows which one is meant.
    let mut other = made.clone();
    assert_eq!(change(Step::Out, None, &mut other, &[]), Answer::Gone);
    assert_eq!(order(&other), [7, 3, 0, 5, 8]);
    assert_eq!(change(Step::Out, Some(&id), &mut other, &[]), Answer::Gone);
    assert_eq!(other.all, before.all);
    assert_eq!(change(Step::Out, None, &mut made, &areas), Answer::Gone);
    assert_eq!(made.all, before.all);
}

/// Copies of a whole drive have the same names for their partitions. The PC would choose one of them, and we can't say which.
#[test]
fn two_drives_that_are_copies_are_left_alone() {
    let (twin, twins) = (guid_text(&area(1, &[]).part.guid), [area(1, &SHARED), area(1, &SHARED), area(2, &SHARED)]);
    for (wanted, areas) in [(None, &twins[..2]), (Some(twin.as_str()), &twins[..2]), (Some(twin.as_str()), &twins[..])] {
        for step in [Step::Once, Step::Always] {
            let mut made = pc();
            assert_eq!(change(step, wanted, &mut made, areas), TWINS);
            assert_eq!(made.all, pc().all);
        }
    }
    let Answer::Several { places } = change(Step::Once, None, &mut pc(), &twins) else { panic!("there is a third") };
    let id = &places.last().unwrap().id;
    assert_ne!(*id, twin);
    assert!(matches!(change(Step::Once, Some(id), &mut pc(), &twins), Answer::Done { .. }));
}

#[test]
fn what_a_pc_does_not_keep_is_taken_back() {
    for step in [Step::Once, Step::Always] {
        for (stubborn, full) in [(Some("BootOrder"), false), (Some("Boot0001"), false), (None, true)] {
            let mut made = Made { stubborn, full, ..pc() };
            assert_eq!(change(step, None, &mut made, &[area(1, &SHARED)]), Answer::Failed { why: Fault::Refused });
            assert_eq!(made.all, pc().all, "{step:?} {stubborn:?}");
        }
    }
    let mut made = Made { stubborn: Some("BootNext"), ..pc() };
    assert_eq!(change(Step::Once, None, &mut made, &[area(1, &SHARED)]), Answer::Failed { why: Fault::Refused });
    assert_eq!(made.all, pc().all);
}

/// A PC without a list, or with one that we misread, keeps what it has.
#[test]
fn a_strange_list_stays_as_it_is() {
    for list in [None, Some(vec![]), Some(vec![1]), Some(vec![0; 1000])] {
        let mut made = pc();
        made.all.remove("BootOrder");
        made.all.extend(list.map(|list| ("BootOrder".to_owned(), list)));
        let before = made.all.clone();
        for step in [Step::Once, Step::Always, Step::Out] {
            assert_eq!(change(step, None, &mut made, &[area(1, &SHARED)]), Answer::Failed { why: Fault::Strange });
            assert_eq!(made.all, before);
        }
    }
    // An empty list helps nobody.
    let mut made = pc();
    made.all.insert("Boot0001".into(), option::write(&area(1, &[]).part));
    made.all.insert("BootOrder".into(), bytes(&[1]));
    let before = made.all.clone();
    assert_eq!(change(Step::Out, None, &mut made, &[]), Answer::Failed { why: Fault::Strange });
    assert_eq!(made.all, before);
}

#[test]
fn only_these_words_reach_the_administrator() {
    let id = "00112233-4455-6677-8899-aabbccddee9d";
    assert_eq!(asked(&["once"]), Some((Step::Once, None)));
    assert_eq!(asked(&["always", id]), Some((Step::Always, Some(id.into()))));
    for words in [&[][..], &["twice"], &["once", "../../etc"], &["once", id, id], &["once", "00112233-4455-6677-8899-AABBCCDDEE9D"]] {
        assert_eq!(asked(words), None, "{words:?}");
    }
    assert_eq!(system("Pop_OS-1234"), Some("Pop!_OS".into()));
    assert_eq!((system("Dell"), system("archive"), system("MICROSOFT")), (None, None, Some("Windows".into())));
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn the_table_of_a_drive_on_windows() {
    let mut layout = vec![0; 48];
    layout[0] = 1;
    layout[4] = 2;
    let kinds = [[0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b], [9; 16]];
    for (number, kind) in (1_u8..).zip(kinds) {
        let mut entry = vec![0; 144];
        entry[0] = 1;
        entry[10] = 16;
        entry[19] = 12;
        entry[24] = number;
        entry[32..48].copy_from_slice(&kind);
        entry[48..64].copy_from_slice(&MINE);
        layout.extend(entry);
    }
    assert_eq!(crate::windows::facts::start_parts(&layout, 512), [Part { number: 1, start: 2048, size: 393_216, guid: MINE }]);
    assert_eq!(crate::windows::facts::start_parts(&layout, 4096), [Part { number: 1, start: 256, size: 49_152, guid: MINE }]);
    layout[0] = 0;
    assert!(crate::windows::facts::start_parts(&layout, 512).is_empty());
    assert!(crate::windows::facts::start_parts(&[1, 0, 0, 0, 9, 9, 9], 512).is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn the_drives_and_the_list_of_linux() {
    use std::fs::{create_dir_all, write};
    let root = std::env::temp_dir().join(format!("hackbook-start-{}", std::process::id()));
    let put = |path: &str, text: &str| {
        create_dir_all(root.join(path).parent().unwrap()).unwrap();
        write(root.join(path), text).unwrap();
    };
    let disk = "sys/devices/pci0/nvme0n1";
    put(&format!("{disk}/device/model"), "WD Blue SN570   \n");
    put(&format!("{disk}/queue/logical_block_size"), "4096\n");
    create_dir_all(root.join("sys/class/block")).unwrap();
    for (name, dev, kind) in [("nvme0n1p1", "259:1", "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"), ("nvme0n1p2", "259:2", "0fc63daf-8483-4772-8e79-3d69d8477de4")] {
        put(&format!("{disk}/{name}/partition"), "1");
        put(&format!("{disk}/{name}/dev"), &format!("{dev}\n"));
        std::os::unix::fs::symlink(root.join(disk).join(name), root.join("sys/class/block").join(name)).unwrap();
        put(&format!("run/udev/data/b{dev}"), &format!("S:disk\nE:ID_PART_ENTRY_SCHEME=gpt\nE:ID_PART_ENTRY_UUID=00112233-4455-6677-8899-aabbccddee9d\nE:ID_PART_ENTRY_TYPE={kind}\nE:ID_PART_ENTRY_NUMBER=1\nE:ID_PART_ENTRY_OFFSET=2048\nE:ID_PART_ENTRY_SIZE=204800\n"));
    }
    for file in ["area/EFI/Microsoft/Boot/bootmgfw.efi", "area/EFI/OC/OpenCore.efi", "area/EFI/hackbook.txt"] {
        put(file, "x");
    }
    let area = root.join("area");
    let (found, all) = linux::areas(&root, &|device, node| (device == "259:1" && node.ends_with("dev/nvme0n1p1")).then(|| linux::in_folder(&area)).flatten());
    assert!(all && found.len() == 1);
    assert_eq!(found[0].part, Part { number: 1, start: 256, size: 25_600, guid: MINE });
    assert_eq!((found[0].drive.as_str(), found[0].place().systems), ("WD Blue SN570", vec!["Windows".to_owned()]));
    // One that could not be read is never taken for an empty one.
    assert_eq!(linux::areas(&root, &|_, _| None), (Vec::new(), false));

    // The list itself, as files.
    let list = root.join("vars");
    create_dir_all(&list).unwrap();
    for (name, value) in pc().all {
        write(list.join(format!("{name}-8be4df61-93ca-11d2-aa0d-00e098032b8c")), [&[7, 0, 0, 0][..], &value].concat()).unwrap();
    }
    let mut files = linux::Variables(list.clone());
    assert!(matches!(change(Step::Once, None, &mut files, &found), Answer::Done { .. }));
    assert_eq!(files.get("BootNext"), Ok(Some(vec![1, 0])));
    assert_eq!(change(Step::Out, None, &mut files, &[]), Answer::Gone);
    assert_eq!((files.get("BootNext"), files.get("Boot0001"), files.get("BootOrder")), (Ok(None), Ok(None), Ok(Some(bytes(&[3, 0, 5])))));

    write(list.join("opencore-version-4d1fda02-38c7-4a6a-9cc6-4bcca8b30102"), b"\x06\0\0\0REL-108-2026-09-27").unwrap();
    assert_eq!(change(Step::Once, None, &mut files, &found), Answer::Failed { why: Fault::Menu });

    // The entries that the systems on this computer have made. They are only read.
    let real = linux::Variables("/sys/firmware/efi/efivars".into());
    for number in real.get("BootOrder").ok().flatten().and_then(|list| numbers(&list).ok()).unwrap_or_default() {
        if let Ok(Some(value)) = real.get(&entry_name(number)) {
            let entry = option::read(&value);
            assert!(entry.is_none_or(|entry| !entry.name.is_empty() && !entry.is_ours()));
        }
    }

    let mounts = "24 1 8:2 / / rw - ext4 /dev/sda2 rw\n40 24 259:1 /sub /mnt rw - vfat /dev/x rw\n41 24 259:1 / /boot/my\\040efi rw - vfat /dev/x rw\n";
    assert_eq!(linux::open_at(mounts, "259:1").as_deref(), Some("/boot/my efi"));
    assert_eq!(linux::open_at(mounts, "259:3"), None);
    std::fs::remove_dir_all(root).unwrap();
}
