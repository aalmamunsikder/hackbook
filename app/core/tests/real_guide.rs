//! The install guide of a real PC says only what is true for this PC. The PC is the made-up
//! desktop of `real_check.rs`: an MSI board, one SSD with the running system and one with Windows.

use hackbook_core::advice::{next, Advice, Bios};
use hackbook_core::guide::{Guide, Line};
use hackbook_core::pc::{from_detection, Pc};
use hackbook_core::Release;
use hackbook_detect::Detection;
use hackbook_types::{DeviceKey, Fact, Gpu, GpuKind, HwId, NetKind, NetworkDevice, PciId, Tri};

fn pc(change: impl FnOnce(&mut Detection)) -> Pc {
    let mut found = serde_json::from_str(include_str!("desktop.json")).unwrap();
    change(&mut found);
    let mut pc = from_detection(found).unwrap();
    pc.not_yet.clear();
    pc
}

fn one(title: &str) -> Line {
    Line { title: title.into(), detail: "detail".into(), value: Some("Set to Off".into()) }
}

fn advice(must: &[&str], check: &[&str]) -> Advice {
    let lines = |titles: &[&str]| titles.iter().map(|title| one(title)).collect();
    Advice { notes: vec![], bios: Bios { must: lines(must), check: lines(check), save: one("Save and exit"), open: "open".into() }, next: vec![], tries: vec![], sounds: vec![] }
}

fn guide_with(pc: &Pc, release: Release, at: usize, advice: &Advice) -> Guide {
    pc.guide(release, pc.detection.profile.drives[at].key.as_str(), advice, false).unwrap()
}

fn guide(pc: &Pc, release: Release, at: usize) -> Guide {
    guide_with(pc, release, at, &advice(&["Secure Boot"], &["CSM or Legacy mode"]))
}

fn windows(pc: &Pc) -> usize {
    pc.detection.profile.drives.iter().position(|d| d.holds_windows == Tri::Yes).unwrap()
}

/// Every text in it.
fn all(guide: &Guide) -> String {
    let lines = guide.must.iter().chain(&guide.good).chain([&guide.save]).chain(&guide.install).chain(&guide.after).chain(&guide.keep).chain(&guide.key);
    lines.map(|l| format!("{}: {}\n", l.title, l.detail)).chain([guide.target.clone(), guide.undo.clone(), guide.bios.clone()]).collect()
}

fn network(kind: NetKind, id: (u16, u16)) -> NetworkDevice {
    let id = HwId::Pci(PciId::new(id.0, id.1));
    NetworkDevice { name: "Example adapter".into(), ..NetworkDevice::new(DeviceKey::imported(92), kind, id) }
}

/// With all of macOS on the stick, the guide never sends the person to the button that asks for the internet.
#[test]
fn the_guide_without_internet() {
    let pc = pc(|_| ());
    let drive = pc.detection.profile.drives[0].key.as_str();
    let steps = |release, whole| pc.guide(release, drive, &advice(&[], &[]), whole).unwrap().install;
    for release in [Release::Sonoma, Release::Sequoia, Release::Tahoe] {
        let (with, without) = (steps(release, false), steps(release, true));
        assert_eq!(without.len(), with.len() + 1);
        let titles: Vec<_> = without.iter().map(|l| l.title.as_str()).collect();
        let at = |start: &str| titles.iter().position(|title| title.starts_with(start)).unwrap_or_else(|| panic!("{start}: {titles:?}"));
        assert!(at("Leave the USB stick") < at("Erase") && at("Erase") < at("Close Disk Utility and open Terminal") && at("Type /Volumes/Hackbook/go") < at("Let the PC restart"));
        assert!(!titles.iter().any(|title| title.starts_with("Choose Reinstall") || title.starts_with("Connect")), "{titles:?}");
        assert!(without.iter().all(|l| !l.detail.contains("downloads macOS")));
    }
}

#[test]
fn it_has_the_settings_of_the_files_and_the_names_of_the_drives() {
    let pc = pc(|_| ());
    let (win, own) = (windows(&pc), 1 - windows(&pc));
    let guide = guide(&pc, Release::Sequoia, own);
    assert_eq!((guide.must[0].title.as_str(), guide.good[0].title.as_str()), ("Secure Boot", "CSM or Legacy mode"));
    let name = |at: usize| &pc.detection.profile.drives[at].model;
    assert!(guide.target.starts_with(name(own)) && guide.target.contains("GB") | guide.target.contains("TB"));
    assert_eq!(guide.keep.len(), 1);
    assert!(guide.keep[0].title.starts_with(name(win)) && guide.keep[0].detail.contains("Windows"));
    let erase: Vec<_> = guide.install.iter().filter(|l| l.title.starts_with("Erase")).collect();
    assert_eq!((erase.len(), &erase[0].title), (1, &format!("Erase {}", guide.target)));
    assert!(erase[0].detail.contains("stop") && !erase[0].detail.contains("looks almost"));
    let text = all(&guide);
    // The entry has this name on the stick.
    assert!(text.contains("Choose Install macOS Sequoia") && !text.contains('\u{2014}') && !text.contains('{') && !text.contains("no text for this"), "{text}");
    // A demo-only fact: this PC has no Wi-Fi for that app.
    assert!(!text.contains("HeliPort"));
    assert!(guide.install.len() <= 9 && guide.after.len() <= 6, "the pages have no room for more");
    assert!(pc.guide(Release::Sequoia, "no such drive", &advice(&[], &[]), false).is_err());
}

/// The installer has no list with the drive then, and nobody can go back to the page with the warning.
#[test]
fn a_drive_that_may_not_show_is_told_where_it_is_missed() {
    // The graphics of the processor, so that Catalina is possible too.
    let old = pc(|d| {
        let mut gpu = Gpu::new(DeviceKey::imported(90), PciId::new(0x8086, 0x3e92));
        gpu.kind = Fact::measured(GpuKind::Integrated, "test");
        gpu.family = Fact::measured(hackbook_data::HardwareData::bundled().unwrap().gpus.lookup(gpu.id).unwrap().family, "test");
        d.profile.gpus = vec![gpu];
    });
    let erase = |release| guide(&old, release, 0).install.into_iter().find(|l| l.title.starts_with("Erase")).unwrap().detail;
    assert!(erase(Release::Sequoia).contains("macOS may have no driver for the port"), "{}", erase(Release::Sequoia));
    assert!(!erase(Release::Catalina).contains("no driver"), "{}", erase(Release::Catalina));
}

#[test]
fn the_start_key_follows_the_maker_and_is_never_invented() {
    let with = |maker: &str| guide(&pc(|d| (d.profile.board.board_manufacturer, d.profile.board.system_manufacturer) = (Some(maker.into()), None)), Release::Sequoia, 0);
    assert!(all(&with("Micro-Star International Co., Ltd.")).contains("tap F11"));
    assert!(all(&with("Hewlett-Packard")).contains("tap F9"));
    let text = all(&with("Nobody"));
    assert!(text.contains("tap the key for the start-up list") && text.contains("Tap Delete or F2") && !text.contains("tap F11"), "{text}");
}

#[test]
fn the_recovery_key_is_there_only_if_windows_may_be_there() {
    let with = |state| {
        let pc = pc(|d| d.profile.drives.iter_mut().for_each(|drive| drive.holds_windows = state));
        let guide = guide(&pc, Release::Sequoia, 0);
        let next = next(&pc, Release::Sequoia).iter().any(|l| l.title.contains("recovery key"));
        assert_eq!(guide.key.is_some(), next);
        (guide.key, guide.undo)
    };
    let (key, undo) = with(Tri::No);
    assert!(key.is_none() && !undo.contains("Windows"), "{undo}");
    let (key, undo) = with(Tri::Unknown);
    assert!(key.unwrap().detail.starts_with("If Windows is on this PC: ") && undo.contains("If Windows is on this PC"));
    let (key, undo) = with(Tri::Yes);
    assert!(key.unwrap().detail.starts_with("Windows may ask") && undo.contains("Windows and everything else on that drive is gone"));
}

#[test]
fn a_drive_that_nobody_could_read_is_never_called_harmless() {
    let pc = pc(|d| d.profile.drives.iter_mut().for_each(|drive| (drive.holds_windows, drive.holds_running_os) = (Tri::Unknown, Tri::Unknown)));
    assert_eq!(guide(&pc, Release::Sequoia, 0).keep[0].detail, "We could not see what is on it.");
}

#[test]
fn drives_that_look_alike_get_a_warning() {
    let says = |change: &dyn Fn(&mut Detection)| all(&guide(&pc(change), Release::Sequoia, 0)).contains("may look almost the same");
    assert!(!says(&|_| ()));
    assert!(says(&|d| d.profile.drives[1].model = d.profile.drives[0].model.clone()));
    assert!(says(&|d| d.profile.drives[1].bytes = d.profile.drives[0].bytes.map(|bytes| bytes / 100 * 97)));
    assert!(says(&|d| d.profile.drives[1].bytes = None));
}

#[test]
fn the_way_to_the_internet_is_the_one_of_this_pc() {
    let first = |change: &dyn Fn(&mut Detection), release| guide(&pc(change), release, 0).install.into_iter().find(|l| l.detail.contains("Leave the USB stick plugged in")).unwrap();
    let cable = first(&|_| (), Release::Sequoia);
    assert_eq!(cable.title, "Connect the network cable");
    // Nothing was found for the network. That is not a proof, so it is not called a no.
    let none = first(&|d| d.profile.network.clear(), Release::Sequoia);
    assert!(none.title == "Connect this PC to the internet" && none.detail.contains("made for Mac"), "{none:?}");
    // Wi-Fi that works only afterwards.
    let later = first(&|d| d.profile.network = vec![network(NetKind::WiFi, (0x8086, 0x2723))], Release::Sequoia);
    assert_eq!(later.title, "Connect a USB network adapter");
    // Wi-Fi that nobody is sure about in the installer.
    let open = first(&|d| d.profile.network = vec![network(NetKind::WiFi, (0x8086, 0x2723))], Release::Sonoma);
    assert_eq!(open.title, "Connect this PC to the internet");
}

#[test]
fn what_comes_afterwards_fits_the_parts_and_the_version() {
    let wifi = |release| {
        let pc = pc(|d| d.profile.network.push(network(NetKind::WiFi, (0x8086, 0x2723))));
        all(&guide(&pc, release, 0))
    };
    assert!(wifi(Release::Sequoia).contains("HeliPort"));
    let titles = |release| guide(&pc(|_| ()), release, 0).after.into_iter().map(|l| l.title).collect::<Vec<_>>().join("\n");
    assert!(titles(Release::Tahoe).contains("may stay silent") && !titles(Release::Sequoia).contains("silent"));
    assert!(titles(Release::Sequoia).contains("Stay on Sequoia") && titles(Release::Ventura).contains("Don't upgrade"));
}

#[test]
fn the_way_back_names_what_is_there_and_the_setting_that_was_changed() {
    let pc = pc(|_| ());
    let (win, own) = (windows(&pc), 1 - windows(&pc));
    let back = |at, advice: &Advice| guide_with(&pc, Release::Sequoia, at, advice).after.pop().unwrap();
    let plain = advice(&["Secure Boot"], &[]);
    assert_eq!(back(own, &plain).title, "Going back to Windows");
    assert!(back(own, &plain).detail.starts_with("Restart"));
    assert!(back(own, &advice(&["Intel VMD"], &[])).detail.starts_with("First change Intel VMD back"));
    assert!(back(own, &advice(&[], &["SATA mode, RAID or Intel VMD"])).detail.starts_with("If you changed"));
    // Windows goes away with its drive, so nobody promises a way back to it.
    let gone = guide_with(&pc, Release::Sequoia, win, &plain);
    assert!(gone.after.iter().all(|l| !l.title.contains("Windows")) && gone.undo.contains("Windows and everything else on that drive is gone"));
    assert_eq!(gone.after.last().unwrap().title, "Going back to the system you use now");
}

#[test]
fn a_samsung_nvme_drive_gets_a_word_about_the_slow_start() {
    let stick = |id| {
        let pc = pc(|d| {
            let drive = &mut d.profile.drives[0];
            drive.pci = Some(id);
            let controller = drive.controller.clone().unwrap();
            d.profile.storage.iter_mut().filter(|s| s.key == controller).for_each(|s| s.mode = hackbook_types::StorageMode::Nvme);
        });
        guide(&pc, Release::Sequoia, 0).after.remove(0).detail
    };
    assert!(stick(hackbook_types::PciId::new(0x144d, 0xa80a)).contains("some minutes longer"));
    assert!(!stick(hackbook_types::PciId::new(0x15b7, 0x5041)).contains("minutes"));
}
