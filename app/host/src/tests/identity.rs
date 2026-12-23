use std::fs::{self, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;

use hackbook_smbios::identity::{MacIdentity, NetworkAddress, NetworkPort, RomSource};
use hackbook_types::{Bus, HardwareProfile, MacModelId, NetKind};

use super::{mode, TestFolder};
use crate::{fresh_random, is_administrator, IdentityStore, PcKey, StoreError};

fn profile(board: &str) -> HardwareProfile {
    let mut profile = HardwareProfile::default();
    profile.board.board_manufacturer = Some("Made Up".into());
    profile.board.board_model = Some(board.into());
    profile
}

fn pc(board: &str) -> PcKey {
    PcKey::of(&profile(board)).unwrap()
}

fn model(name: &str) -> MacModelId {
    name.parse().unwrap()
}

fn store(folder: &TestFolder) -> IdentityStore {
    IdentityStore::open(&folder.0.join("identities")).unwrap()
}

/// The one identity file in the folder.
fn file(folder: &TestFolder) -> PathBuf {
    let folder = folder.0.join("identities");
    let mut files = super::names(&folder).into_iter().filter(|name| name.ends_with(".json"));
    let file = folder.join(files.next().unwrap());
    assert_eq!(files.next(), None);
    file
}

fn values(identity: &MacIdentity) -> [&str; 3] {
    [identity.serial(), identity.board_serial(), identity.uuid()]
}

#[test]
fn the_next_build_gets_the_same_identity() {
    let folder = TestFolder::new();
    let first = store(&folder).load_or_create(&pc("One"), &model("iMac19,1"), &[]).unwrap();
    assert_eq!(first.rom_source(), RomSource::Random);
    // After a restart, with other capitals and spaces, and with another BIOS.
    let mut again = profile(" one ");
    again.firmware.version = Some("newer".into());
    let again = store(&folder).load_or_create(&PcKey::of(&again).unwrap(), &model("iMac19,1"), &[]).unwrap();
    assert!(again == first);

    // Another model and another PC have their own, and the first one stays.
    let other_model = store(&folder).load_or_create(&pc("One"), &model("iMacPro1,1"), &[]).unwrap();
    let other_pc = store(&folder).load_or_create(&pc("Two"), &model("iMac19,1"), &[]).unwrap();
    assert!(!first.shares_a_value_with(&other_model) && !first.shares_a_value_with(&other_pc));
    assert!(store(&folder).load_or_create(&pc("One"), &model("iMac19,1"), &[]).unwrap() == first);
}

#[test]
fn only_this_user_can_read_it() {
    let folder = TestFolder::new();
    store(&folder).load_or_create(&pc("One"), &model("iMac19,1"), &[]).unwrap();
    let file = file(&folder);
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(file.parent().unwrap()), 0o700);
    assert!(!file.file_name().unwrap().to_str().unwrap().contains("One"));
}

#[test]
fn a_damaged_file_is_an_error_and_stays() {
    let folder = TestFolder::new();
    let store = store(&folder);
    let load = || store.load_or_create(&pc("One"), &model("iMac19,1"), &[]);
    let first = load().unwrap();
    let file = file(&folder);
    let good = fs::read(&file).unwrap();

    for at in 0..good.len() {
        let mut bad = good.clone();
        bad[at] ^= 1;
        fs::write(&file, &bad).unwrap();
        let error = load().unwrap_err();
        assert_eq!(error, StoreError::Damaged, "byte {at}");
        assert!(values(&first).iter().all(|value| !format!("{error:?} {error}").contains(value)));
        assert!(fs::read(&file).unwrap() == bad);
    }
    for end in [0, 1, good.len() / 2, good.len() - 1] {
        fs::write(&file, &good[..end]).unwrap();
        assert_eq!(load().unwrap_err(), StoreError::Damaged);
    }
    let newer = String::from_utf8(good.clone()).unwrap().replace("\"format\": 1", "\"format\": 2, \"new\": 0");
    fs::write(&file, newer).unwrap();
    assert_eq!(load().unwrap_err(), StoreError::FromNewerApp);

    // The file of another PC under this name.
    fs::write(&file, &good).unwrap();
    let other = store.file(&pc("Two"), &model("iMac19,1"));
    fs::rename(&file, &other).unwrap();
    assert_eq!(store.load_or_create(&pc("Two"), &model("iMac19,1"), &[]).unwrap_err(), StoreError::Damaged);
    fs::remove_file(&other).unwrap();
    symlink("/dev/null", &file).unwrap();
    assert_eq!(load().unwrap_err(), StoreError::Damaged);
}

#[test]
fn a_new_one_only_when_the_user_asks() {
    let folder = TestFolder::new();
    let store = store(&folder);
    let first = store.load_or_create(&pc("One"), &model("iMac19,1"), &[]).unwrap();
    let old = fs::read(file(&folder)).unwrap();
    let second = store.make_new(&pc("One"), &model("iMac19,1"), &[]).unwrap();
    assert!(first != second);
    assert!(store.load_or_create(&pc("One"), &model("iMac19,1"), &[]).unwrap() == second);
    let kept = super::names(&folder.0.join("identities")).into_iter().find(|name| name.contains(".old-")).unwrap();
    assert!(fs::read(folder.0.join("identities").join(kept)).unwrap() == old);
}

/// For every Mac model, but not for another PC, and the other results of this PC stay.
#[test]
fn the_next_files_get_a_new_number_after_renewing() {
    let folder = TestFolder::new();
    let store = store(&folder);
    let load = |name: &str, mac: &str| store.load_or_create(&pc(name), &model(mac), &[]).unwrap();
    assert_eq!(store.renew(&pc("One")), Ok(false));
    let before = [load("One", "iMac19,1"), load("One", "MacPro7,1"), load("Two", "iMac19,1")];
    store.remember_ports(&pc("One"), &5).unwrap();
    assert_eq!(store.renew(&pc("One")), Ok(true));
    let after = [load("One", "iMac19,1"), load("One", "MacPro7,1"), load("Two", "iMac19,1")];
    assert!(before[0] != after[0] && before[1] != after[1] && before[2] == after[2]);
    assert_eq!(store.ports::<u8>(&pc("One")), Some(5));
    let old = super::names(&folder.0.join("identities")).into_iter().filter(|name| name.contains(".old-")).count();
    assert_eq!(old, 2, "the old ones are kept");
}

#[test]
fn nothing_prints_the_values() {
    let folder = TestFolder::new();
    let store = store(&folder);
    let identity = store.load_or_create(&pc("One"), &model("iMac19,1"), &[]).unwrap();
    let text = format!("{identity:?} {store:?} {:?}", pc("One"));
    assert_eq!(text, "MacIdentity(iMac19,1, [hidden]) IdentityStore PcKey([hidden])");
}

/// A documentation address (RFC 7042), so no real network card has it.
#[test]
fn two_pcs_never_share_a_network_address() {
    let folder = TestFolder::new();
    let address = NetworkAddress::new([0x00, 0x00, 0x5e, 0x00, 0x53, 0x01]);
    let port = [NetworkPort { kind: NetKind::Ethernet, bus: Bus::Pci, address }];
    let one = store(&folder).load_or_create(&pc("One"), &model("iMac19,1"), &port).unwrap();
    let two = store(&folder).load_or_create(&pc("Two"), &model("iMac19,1"), &port).unwrap();
    assert_eq!((one.rom_source(), two.rom_source()), (RomSource::ThisPc, RomSource::Random));
    // The same PC may use it for each model.
    let other = store(&folder).load_or_create(&pc("One"), &model("iMacPro1,1"), &port).unwrap();
    assert_eq!(other.rom_source(), RomSource::ThisPc);
}

#[test]
fn many_windows_at_once_get_one_identity() {
    let folder = TestFolder::new();
    let make = || store(&folder).load_or_create(&pc("One"), &model("iMac19,1"), &[]).unwrap();
    let all: Vec<MacIdentity> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8).map(|_| scope.spawn(make)).collect();
        threads.into_iter().map(|thread| thread.join().unwrap()).collect()
    });
    assert!(all.iter().all(|one| *one == all[0]));
}

#[test]
fn a_crash_while_saving_leaves_nothing_private() {
    let folder = TestFolder::new();
    let store = store(&folder);
    fs::write(folder.0.join("identities/.new-0123456789abcdef"), "half a file").unwrap();
    store.load_or_create(&pc("One"), &model("iMac19,1"), &[]).unwrap();
    let names = super::names(&folder.0.join("identities"));
    assert_eq!(names.len(), 2, "{names:?}");
}

#[test]
fn an_identity_that_can_not_be_saved_is_not_used() {
    if is_administrator() {
        return;
    }
    let folder = TestFolder::new();
    let store = store(&folder);
    let place = folder.0.join("identities");
    fs::set_permissions(&place, Permissions::from_mode(0o500)).unwrap();
    let error = store.load_or_create(&pc("One"), &model("iMac19,1"), &[]).unwrap_err();
    fs::set_permissions(&place, Permissions::from_mode(0o700)).unwrap();
    assert_eq!(error, StoreError::Disk(ErrorKind::PermissionDenied));
}

#[test]
fn a_pc_without_names() {
    let mut nameless = HardwareProfile::default();
    assert_eq!(PcKey::of(&nameless).unwrap_err(), StoreError::UnknownPc);
    // A maker alone says nothing.
    nameless.board.board_manufacturer = Some("Made Up".into());
    assert_eq!(PcKey::of(&nameless).unwrap_err(), StoreError::UnknownPc);
    nameless.cpu.display_name = "Made Up Processor".into();
    let first = PcKey::of(&nameless).unwrap();
    nameless.cpu.display_name = "Another Processor".into();
    assert!(PcKey::of(&nameless).unwrap() != first);
    // With a name, another processor is still the same PC.
    let mut named = profile("One");
    named.cpu.display_name = "Another Processor".into();
    assert!(PcKey::of(&named).unwrap() == pc("One"));
}

#[test]
fn the_random_source_works() {
    assert!(fresh_random().unwrap() != fresh_random().unwrap());
    let unknown = model("MadeUp1,1");
    let folder = TestFolder::new();
    let error = store(&folder).load_or_create(&pc("One"), &unknown, &[]).unwrap_err();
    assert!(matches!(error, StoreError::NotMade(_)));
}
