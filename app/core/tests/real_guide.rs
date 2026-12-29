//! The install guide of a real PC says only what is true for this PC. The PC is the made-up
//! desktop of `real_check.rs`: an ASUS board, one SSD with the running system and one with Windows.

use hackbook_core::advice::{next, Advice, Bios};
use hackbook_core::guide::{Guide, Line};
use hackbook_core::pc::{from_detection, Pc};
use hackbook_core::Release;
use hackbook_detect::Detection;
use hackbook_types::{CpuCodename, DeviceKey, Drive, Fact, FormFactor, Gpu, GpuKind, HwId, NetKind, NetworkDevice, Origin, PciId, SecureBoot, Tri};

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

fn secure_boot(now: SecureBoot) -> Pc {
    pc(|d| d.profile.firmware.secure_boot = Fact::measured(now, "test"))
}

/// The files are from before the visit in the BIOS, and the guide says how it is now.
#[test]
fn secure_boot_is_told_as_it_is_now() {
    let with = |now, must: &[&str]| guide_with(&secure_boot(now), Release::Sequoia, 0, &advice(must, &[]));
    let seen = |guide: &Guide| guide.way.as_ref().unwrap().secure_boot;
    let list = |guide: &Guide| guide.must.iter().map(|l| l.title.clone()).collect::<Vec<_>>();
    let on = with(SecureBoot::Enabled, &["VT-d", "Secure Boot"]);
    assert_eq!((seen(&on), list(&on)), (Some(true), vec!["VT-d".to_owned(), "Secure Boot".into()]));
    assert!(on.must[1].detail.starts_with("It is on now") && on.must[1].detail.contains("Look under Boot or Security."), "{}", on.must[1].detail);
    let off = with(SecureBoot::Disabled, &["VT-d", "Secure Boot"]);
    assert_eq!((seen(&off), list(&off)), (Some(false), vec!["VT-d".to_owned()]));
    // Somebody has turned it on after the build.
    assert_eq!(list(&with(SecureBoot::Enabled, &["VT-d"])), ["Secure Boot", "VT-d"]);
    let unknown = with(SecureBoot::Unknown, &["Secure Boot"]);
    assert!(seen(&unknown).is_none() && unknown.must[0].detail.starts_with("We could not see it."));
    assert_eq!(seen(&with(SecureBoot::NotSupported, &["Secure Boot"])), None);
}

/// The words of files from an older Hackbook are not those of the page.
#[test]
fn the_last_line_of_the_settings_is_the_one_of_today() {
    let guide = guide(&pc(|_| ()), Release::Sequoia, 0);
    assert!(guide.save.detail.contains("Changed something by mistake? Choose to exit without saving."), "{}", guide.save.detail);
}

/// Other OS turns Secure Boot off on the boards of ASUS (asus.com/support/faq/1049829).
#[test]
fn an_asus_board_is_never_sent_back_to_windows_uefi() {
    let of = |maker: &str| guide(&pc(|d| {
        d.profile.board.board_manufacturer = Some(maker.into());
        d.profile.firmware.secure_boot = Fact::measured(SecureBoot::Enabled, "test");
    }), Release::Sequoia, 0);
    let os_type = |guide: &Guide| guide.trouble.iter().find(|l| l.title == "OS Type").unwrap().value.clone().unwrap();
    let asus = of("ASUSTeK COMPUTER INC.");
    assert_eq!((os_type(&asus).as_str(), os_type(&of("Gigabyte Technology Co., Ltd.")).as_str()), ("Set to Other OS", "Set to Windows UEFI"));
    assert!(asus.must[0].detail.contains("OS Type there, choose Other OS") && asus.way.unwrap().switch[1].detail.contains("choose Other OS"));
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
    let pc = secure_boot(SecureBoot::Enabled);
    let (win, own) = (windows(&pc), 1 - windows(&pc));
    let guide = guide(&pc, Release::Sequoia, own);
    assert_eq!((guide.must[0].title.as_str(), guide.good[0].title.as_str()), ("Secure Boot", "CSM or Legacy mode"));
    let name = |at: usize| &pc.detection.profile.drives[at].model;
    assert!(guide.target.starts_with(name(own)) && guide.target.contains("GB") | guide.target.contains("TB"));
    assert_eq!(guide.keep.len(), 1);
    assert!(guide.keep[0].title.starts_with(name(win)) && guide.keep[0].detail.contains("Windows"));
    let erase: Vec<_> = guide.install.iter().filter(|l| l.title.starts_with("Erase")).collect();
    assert_eq!((erase.len(), &erase[0].title), (1, &format!("Erase {}", guide.target)));
    // First the right drive, and only then the button that erases it.
    let find = guide.install.iter().position(|l| l.title == format!("Find {}", guide.target)).unwrap();
    assert!(guide.install[find].detail.contains("If you can't see it, stop") && guide.install[find + 1].title == erase[0].title);
    assert!(!guide.install[find].detail.contains("look almost the same") && !guide.install[find].detail.contains("Choose Erase"));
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
    let find = |release| guide(&old, release, 0).install.into_iter().find(|l| l.title.starts_with("Find ")).unwrap().detail;
    assert!(find(Release::Sequoia).contains("macOS may have no driver for the port"), "{}", find(Release::Sequoia));
    assert!(!find(Release::Catalina).contains("no driver"), "{}", find(Release::Catalina));
}

#[test]
fn the_start_key_follows_the_maker_and_is_never_invented() {
    let with = |maker: &str| guide(&pc(|d| (d.profile.board.board_manufacturer, d.profile.board.system_manufacturer) = (Some(maker.into()), None)), Release::Sequoia, 0);
    assert!(all(&with("Micro-Star International Co., Ltd.")).contains("tap F11"));
    assert!(all(&with("Hewlett-Packard")).contains("tap F9"));
    let text = all(&with("Nobody"));
    assert!(text.contains("tap the key for the start-up list") && text.contains("Tap Delete or F2") && !text.contains("tap F11"), "{text}");
    // A laptop has other keys, and its board often has the name of another maker.
    let laptop = |board: &str| {
        all(&guide(&pc(|d| {
            d.profile.form_factor = Fact::measured(FormFactor::Laptop, "test");
            (d.profile.board.board_manufacturer, d.profile.board.system_manufacturer) = (Some(board.into()), Some("Acer".into()));
        }), Release::Sequoia, 0))
    };
    for text in [laptop("Acer"), laptop("Example Boards")] {
        assert!(text.contains("Tap F2 as soon as the screen goes dark. This is the usual key for Acer laptops.") && text.contains("tap F12") && text.contains("F12 Boot Menu"), "{text}");
    }
}

/// An older macOS on the drive is lost too, and most people don't think of it.
#[test]
fn the_erase_step_says_that_everything_goes() {
    for whole in [false, true] {
        let pc = pc(|_| ());
        let steps = pc.guide(Release::Sequoia, pc.detection.profile.drives[0].key.as_str(), &advice(&[], &[]), whole).unwrap().install;
        let erase = steps.into_iter().find(|l| l.title.starts_with("Erase")).unwrap().detail;
        assert!(erase.contains("Everything on this drive is erased, also an older macOS.") && erase.contains("stop and copy it first"), "{erase}");
    }
}

#[test]
fn more_bios_settings_fit_the_parts_of_the_pc() {
    let titles = |change: &dyn Fn(&mut Detection), check: &[&str]| -> Vec<String> {
        guide_with(&pc(change), Release::Sequoia, 0, &advice(&[], check)).trouble.into_iter().map(|l| l.title).collect()
    };
    let usual = ["Fast Boot", "XHCI Hand-off", "OS Type", "Serial Port"];
    // The card shows the picture there.
    assert_eq!(titles(&|_| (), &[]), usual);
    let built_in = |d: &mut Detection| {
        let mut gpu = Gpu::new(DeviceKey::imported(90), PciId::new(0x8086, 0x3e92));
        gpu.kind = Fact::measured(GpuKind::Integrated, "test");
        d.profile.gpus = vec![gpu];
    };
    assert_eq!(titles(&built_in, &[]), [&usual[..], &["DVMT Pre-Allocated"]].concat());
    // The files for this PC need more, and two numbers for one setting would be no help.
    assert_eq!(titles(&built_in, &["DVMT Pre-Allocated"]), usual);
    let thunderbolt = |id: PciId, name: &str| {
        let name = name.to_owned();
        move |d: &mut Detection| {
            let mut part = d.profile.pci[0].clone();
            (part.id, part.name) = (id, name.clone());
            d.profile.pci.push(part);
        }
    };
    for part in [thunderbolt(PciId::new(0x8086, 0x15ea), ""), thunderbolt(PciId::new(0x8086, 0xfff1), "Example Thunderbolt 5 Bridge")] {
        assert_eq!(titles(&part, &[]), [&usual[..], &["Thunderbolt"]].concat());
    }
}

/// An offer that ends with an error in the build would be a promise that nobody keeps.
#[test]
fn every_processor_that_is_offered_gets_files() {
    use CpuCodename as C;
    // The settings of these depend on the board. Without its name the report says so, and nobody can start a build.
    const ASKS_FOR_THE_BOARD: [CpuCodename; 6] = [C::IceLakeSp, C::StormPeak, C::Genoa, C::Bergamo, C::ShimadaPeak, C::Turin];
    let mut without = Vec::new();
    for codename in CpuCodename::ALL.iter().copied().filter(|codename| codename.is_known()) {
        let found = serde_json::from_str::<Detection>(include_str!("desktop.json")).map(|mut d| {
            d.profile.cpu.codename = Fact::measured(codename, "test");
            d.profile.cpu.vendor = Fact::measured(codename.vendor(), "test");
            d.profile.cpu.segment = Fact::default();
            d.profile.cpu.signature = None;
            d.profile.board.chipset = Fact::default();
            d
        });
        let pc = from_detection(found.unwrap()).unwrap();
        let told = |why: &str| ASKS_FOR_THE_BOARD.contains(&codename) && why == "prepare.chipsetNotKnown";
        without.extend(pc.not_yet.iter().filter(|(_, why)| !told(why.key.as_str())).map(|(release, why)| format!("{codename:?} {release}: {}", why.key)));
    }
    assert!(without.is_empty(), "{without:#?}");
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
    assert!(key.unwrap().detail.starts_with("Windows may ask"));
    // Linux runs from the same drive, and it goes too.
    assert!(undo.contains("Windows, the system you use now and everything else on that drive is gone"), "{undo}");
}

#[test]
fn a_drive_that_nobody_could_read_is_never_called_harmless() {
    let pc = pc(|d| d.profile.drives.iter_mut().for_each(|drive| (drive.holds_windows, drive.holds_running_os) = (Tri::Unknown, Tri::Unknown)));
    assert_eq!(guide(&pc, Release::Sequoia, 0).keep[0].detail, "We could not see what is on it.");
}

/// One, two and three systems, on one drive and on several.
#[test]
fn every_system_on_every_drive_is_named() {
    // The drive for macOS comes first. What each one has: Windows, Linux, a start area, and the system that runs now.
    let set = |origin, facts: &[(bool, bool, bool, bool)]| pc(|d| {
        let example = d.profile.drives[0].clone();
        d.profile.collection.origin = origin;
        d.profile.drives = facts.iter().enumerate().map(|(at, (windows, linux, start, runs))| Drive {
            key: DeviceKey::imported(u16::try_from(at).unwrap() + 50), model: format!("Example {at}"), bytes: Some(500_000_000_000 + 200_000_000_000 * at as u64),
            holds_windows: (*windows).into(), holds_linux: (*linux).into(), has_start_area: (*start).into(), holds_running_os: (*runs).into(), ..example.clone()
        }).collect();
    });
    let shown = |pc: &Pc| pc.view().report.drives.iter().map(|d| (d.systems.join("+"), d.running, d.starts.join("+"))).collect::<Vec<_>>();
    let (windows, linux) = (Origin::LiveWindows, Origin::LiveLinux);
    let row = |systems: &str, runs: bool, starts: &str| (systems.to_owned(), runs, starts.to_owned());

    // Both on the drive for macOS.
    let both = set(linux, &[(true, true, true, true)]);
    assert_eq!(shown(&both), [row("Windows", true, "")]);
    assert!(guide(&both, Release::Sequoia, 0).undo.contains("Windows, the system you use now and everything else"));
    assert_eq!(shown(&set(windows, &[(true, true, true, true)])), [row("Linux", true, "")]);
    // Windows itself runs, so it is named only once.
    let undo = guide(&set(windows, &[(true, true, true, true)]), Release::Sequoia, 0).undo;
    assert!(undo.contains("it, Windows, Linux and everything else") && !undo.contains("the system you use now"), "{undo}");
    // One each, and macOS on a third one.
    let three = set(linux, &[(false, false, true, false), (true, false, true, false), (false, true, true, true)]);
    assert_eq!(shown(&three), [row("", false, ""), row("Windows", false, ""), row("", true, "")]);
    let told = guide(&three, Release::Sequoia, 0);
    assert_eq!(told.keep.iter().map(|l| l.detail.as_str()).collect::<Vec<_>>(), ["It holds Windows and your files.", "It holds the system you use now."]);
    let back = told.after.iter().find(|l| l.title.starts_with("Going back")).unwrap();
    assert_eq!(back.title, "Going back to Windows or the system you use now");
    // Both beside each other, and macOS on another drive.
    let beside = guide(&set(linux, &[(false, false, true, false), (true, true, true, true)]), Release::Sequoia, 0);
    assert_eq!(beside.keep[0].detail, "It holds the system you use now, Windows and your files.");
    // The start files of Windows are on the drive for macOS.
    let split = set(windows, &[(false, false, true, false), (true, false, false, true)]);
    assert_eq!(shown(&split), [row("", false, "Windows"), row("", true, "")]);
    assert!(guide(&split, Release::Sequoia, 0).keep[0].detail.contains("starts from the drive that you erase"));
    // Only files of Linux, and a drive that is erased without harm to others.
    let files = set(windows, &[(false, false, true, false), (true, false, true, true), (false, true, false, false)]);
    assert_eq!(shown(&files), [row("", false, ""), row("", true, ""), row("", false, "")]);
    assert_eq!(guide(&files, Release::Sequoia, 0).keep[1].detail, "Its files stay as they are.");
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

/// With RAID off, the Windows of today may not start. Nobody can open Hackbook there once more, so the way goes to the stick.
#[test]
fn after_a_change_of_the_drives_the_next_start_is_the_one_from_the_stick() {
    let with = |hidden, must: &[&str]| guide_with(&pc(|d| d.profile.drives.iter_mut().for_each(|drive| drive.behind_vmd_or_raid = hidden)), Release::Sequoia, 0, &advice(must, &[]));
    let raid = with(Tri::Yes, &["SATA mode"]);
    let way = raid.way.as_ref().unwrap();
    assert!(way.direct && raid.save == way.save && raid.save.title == "Save and start from the stick");
    let key = pc(|_| ()).list_key().unwrap();
    assert!(way.start.contains(&format!("Tap {key} ")) && raid.save.detail.contains(&way.start), "{}", raid.save.detail);
    // It was changed already, or it never had to be.
    for guide in [with(Tri::No, &["SATA mode"]), with(Tri::No, &["Secure Boot"])] {
        assert!(!guide.way.as_ref().unwrap().direct && guide.save.title == "Save and exit");
    }
}

/// Hackbook goes away with the system that it runs in.
#[test]
fn the_guide_knows_if_hackbook_itself_is_erased() {
    let pc = pc(|_| ());
    let running = pc.detection.profile.drives.iter().position(|d| d.holds_running_os == Tri::Yes).unwrap();
    let gone = |at| guide(&pc, Release::Sequoia, at).gone;
    assert!(gone(running) && !gone(1 - running));
}

/// Wi-Fi in the installer goes wrong often. A cable does not.
#[test]
fn a_stick_with_all_of_macos_is_the_better_way_without_a_cable() {
    let cable = |id| pc(|d| d.profile.network = vec![network(NetKind::Ethernet, id)]);
    assert!(!cable((0x10ec, 0x8168)).better_offline(Release::Sequoia));
    assert!(pc(|d| d.profile.network = vec![network(NetKind::WiFi, (0x8086, 0x2723))]).better_offline(Release::Sequoia));
    assert!(pc(|d| d.profile.network.clear()).better_offline(Release::Sequoia));
}
