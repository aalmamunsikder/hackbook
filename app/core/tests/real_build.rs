//! Whole builds of made-up PCs, from the check to the finished folder with its page. The PCs and
//! the downloads come from the tests of `hackbook-prepare`.

use hackbook_core::make::{make, Agreed, Failure, FailureKind, Made, Now, Order, Tools};
use hackbook_core::pc::{from_detection, Pc};
use hackbook_core::advice::{advice, Advice};
use hackbook_core::Release;
use hackbook_detect::Detection;
use hackbook_prepare::*;
use std::any::Any;
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// The place that the made-up PCs expect.
mod tables {
    pub use hackbook_prepare::PcTables;
}
#[allow(dead_code)]
#[path = "../../engine/prepare/src/tests/firmware.rs"]
mod firmware;
#[allow(dead_code)]
#[path = "../../engine/prepare/src/tests/world.rs"]
mod world;

use hackbook_build::{DriveKind, Host, Kind, RealHost};
use hackbook_types::{BootMode, DeepSleep, Fact, GpuKind, MacRelease, SecureBoot, StorageMode, Tri};
use world::{identity, validator, Net, TestPc};

/// The real one, but another program holds the finished folder for the first `held` times, and
/// the drive can have little space.
struct Busy {
    held: usize,
    free: Option<u64>,
    tried: AtomicUsize,
}

impl Host for Busy {
    fn kind(&self, path: &Path) -> io::Result<Option<Kind>> {
        RealHost.kind(path)
    }
    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Kind)>> {
        RealHost.list(folder)
    }
    fn read(&self, path: &Path, limit: u64) -> io::Result<Vec<u8>> {
        RealHost.read(path, limit)
    }
    fn create_folder(&self, path: &Path) -> io::Result<()> {
        RealHost.create_folder(path)
    }
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        RealHost.write_new(path, bytes)
    }
    fn sync_folder(&self, path: &Path) -> io::Result<()> {
        RealHost.sync_folder(path)
    }
    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        if self.tried.fetch_add(1, Ordering::SeqCst) < self.held {
            return Err(ErrorKind::ResourceBusy.into());
        }
        RealHost.rename_new(from, to)
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        RealHost.replace(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        RealHost.remove_file(path)
    }
    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        RealHost.remove_folder(path)
    }
    fn lock(&self, path: &Path, new: bool) -> io::Result<Box<dyn Any + Send>> {
        RealHost.lock(path, new)
    }
    fn free_bytes(&self, folder: &Path) -> Option<u64> {
        self.free.or_else(|| RealHost.free_bytes(folder))
    }
    fn drive_kind(&self, _: &Path) -> DriveKind {
        DriveKind::Internal
    }
    fn is_drive_root(&self, folder: &Path) -> Tri {
        RealHost.is_drive_root(folder)
    }
    fn is_private(&self, folder: &Path) -> Tri {
        RealHost.is_private(folder)
    }
    fn now(&self) -> u64 {
        RealHost.now()
    }
    fn random(&self) -> u64 {
        RealHost.random()
    }
    fn pause(&self, _: Duration) {}
}

struct Job {
    net: Net,
    made_up: TestPc,
    pc: Pc,
    held: usize,
    free: Option<u64>,
    agreed: Agreed,
    ports: Option<hackbook_ports::UsbMap>,
    pictures: bool,
    release: Release,
    /// How often somebody had to give a password.
    asked: AtomicUsize,
}

impl Job {
    fn new(made_up: TestPc) -> Job {
        let detection = Detection { profile: made_up.profile.clone(), questions: vec![], issues: vec![] };
        let mut pc = from_detection(detection).unwrap();
        // These tests have a catalogue of their own.
        pc.not_yet.clear();
        Job { net: Net::new(), made_up, pc, held: 0, free: None, agreed: Agreed { untested: true, direct_start: true }, ports: None, pictures: false, release: Release::Sonoma, asked: AtomicUsize::new(0) }
    }

    fn run(&self, tries: &[&str]) -> Result<Made, Failure> {
        self.run_and_watch(tries, |_| ())
    }

    fn run_and_watch(&self, tries: &[&str], show: impl Fn(Now) + Send + Sync + 'static) -> Result<Made, Failure> {
        let fetcher = self.net.fetcher();
        let tools = Tools {
            tables: &|_| {
                self.asked.fetch_add(1, Ordering::SeqCst);
                Ok(self.made_up.tables.clone())
            },
            fetcher: &fetcher,
            host: &Busy { held: self.held, free: self.free, tried: AtomicUsize::new(0) },
            validator: &validator,
            identity: &|_, model| Ok(identity(model)),
            folder: &self.net.target.0,
        };
        let drive = self.made_up.profile.drives[0].key.as_str();
        let tries: Vec<String> = tries.iter().map(|id| (*id).to_owned()).collect();
        let order = Order { release: self.release, drive, agreed: self.agreed, tries: &tries, ports: self.ports.as_ref(), pictures: self.pictures, logs: true };
        make(&self.pc, order, &tools, show, |_| ())
    }

    fn page(made: &Made) -> String {
        std::fs::read_to_string(made.folder.join("START HERE.html")).unwrap()
    }
}

fn used(advice: &Advice) -> Vec<&str> {
    advice.tries.iter().filter(|t| t.used).map(|t| t.id.as_str()).collect()
}

fn titles(lines: &[hackbook_core::guide::Line]) -> Vec<&str> {
    lines.iter().map(|l| l.title.as_str()).collect()
}

#[test]
fn the_page_in_the_folder_says_what_the_last_page_says() {
    for (name, made_up) in TestPc::all() {
        // The list of patches for AMD processors belongs to the real file, not to a made-up one.
        if name == "amd" {
            continue;
        }
        let job = Job::new(made_up);
        let made = job.run(&[]).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let (page, advice) = (Job::page(&made), &made.advice);
        assert_eq!(advice.notes.iter().filter(|n| n.title == "Nobody has tested these files").count(), 1, "{name}");
        assert!(!advice.next.is_empty() && !advice.bios.open.is_empty() && !advice.tries.is_empty(), "{name}");
        let plain = page.replace("&#39;", "'").replace("&quot;", "\"").replace("&amp;", "&");
        // The page is also on the stick, so it has the whole guide and nothing about the folder.
        let guide = job.pc.guide(Release::Sonoma, job.made_up.profile.drives[0].key.as_str(), advice, false).unwrap();
        // Nobody makes a stick in macOS.
        assert!(cfg!(target_os = "macos") || advice.next[0].title.contains("Make the USB stick"));
        assert!(!plain.contains(&advice.next[0].title) && !plain.contains("Keep the folder"));
        assert!(plain.contains(&guide.target) && plain.contains(&guide.undo));
        let lines = guide.install.iter().chain(&guide.after).chain(&guide.keep).chain(&guide.key).chain(&advice.bios.must).chain(&advice.bios.check).chain([&advice.bios.save]);
        let texts = lines.flat_map(|l| [&l.title, &l.detail]).chain(advice.notes.iter().flat_map(|n| [&n.title, &n.body]));
        for text in texts.chain(advice.tries.iter().flat_map(|t| [&t.title, &t.body, &t.symptom, &t.symptom_text])).chain([&advice.bios.open]) {
            assert!(plain.contains(text.as_str()), "{name}: {text}");
            assert!(!text.contains("no text for this") && !text.contains('\u{2014}') && !text.contains('{'), "{name}: {text}");
        }
        assert!(used(advice).is_empty());
        // What the list of settings says is not in the notes too.
        assert!(advice.notes.iter().all(|n| !n.title.contains("BIOS setting")), "{name}: {:?}", advice.notes);
    }
}

/// Drivers that have to be installed in macOS: the settings for them, a program on the stick and the steps in the guide.
#[test]
fn graphics_that_need_a_driver_in_macos_bring_the_program_for_it() {
    const PROGRAM: &str = "Set up the graphics.command";
    let card = |id: &str| {
        let mut pc = TestPc::intel_desktop();
        pc.profile.gpus.clear();
        pc.profile.monitors.clear();
        pc.profile.pci.retain(|function| !function.key.as_str().contains("0000:01:"));
        pc.graphics((1, 0, 0), GpuKind::Discrete, id);
        pc
    };
    let mut xe = TestPc::ice_lake_laptop();
    xe.profile.cpu.codename = Fact::measured(hackbook_types::CpuCodename::TigerLakeUp3, "test");
    xe.profile.gpus.clear();
    xe.profile.monitors.clear();
    xe.profile.pci.retain(|function| !function.key.as_str().ends_with("00:02.0"));
    xe.graphics((0, 2, 0), GpuKind::Integrated, "8086-9A49");
    #[rustfmt::skip]
    let cases = [
        (xe, Release::Sequoia, Some(("KIND='xe'", "whateverxe-graphics.pkg")), "-allow3d", "AwgAAA=="),
        (card("10DE-2504"), Release::Sequoia, Some(("KIND='nvidia'", "nullmoth-nvk.pkg")), "nvaccel=1", "QwoAAA=="),
        (card("1002-6798"), Release::Sonoma, Some(("KIND='patches'", "FILE='oclp.pkg'")), "-amd_no_dgpu_accel", "AwoAAA=="),
        (card("1002-6798"), Release::Tahoe, Some(("KIND='patches'", "oclp-tahoe.pkg")), "-amfipassbeta", "AwoAAA=="),
        (card("10DE-1C03"), Release::HighSierra, Some(("KIND='web'", "WebDriver-387")), "nvda_drv=1", "AAAAAA=="),
        (card("1002-67DF"), Release::Sonoma, None, "-v", "AAAAAA=="),
    ];
    for (made_up, release, expected, argument, protection) in cases {
        let what = format!("{} {release:?}", made_up.profile.gpus[0].id);
        let job = Job { release, ..Job::new(made_up) };
        let made = job.run(&[]).unwrap_or_else(|error| panic!("{what}: {error:?}"));
        let config = std::fs::read_to_string(made.folder.join("EFI/OC/config.plist")).unwrap();
        let after = |key: &str| config.split_once(&format!("<key>{key}</key>")).unwrap().1.split_once("</").unwrap().0.trim().to_owned();
        assert!(after("boot-args").split([' ', '>']).any(|own| own == argument), "{what}: {}", after("boot-args"));
        assert!(after("csr-active-config").ends_with(protection), "{what}: {}", after("csr-active-config"));
        let page = Job::page(&made);
        let Some((kind, file)) = expected else {
            assert!(!made.folder.join(PROGRAM).exists() && !page.contains("Set up the graphics"), "{what}");
            continue;
        };
        let program = std::fs::read_to_string(made.folder.join(PROGRAM)).unwrap();
        assert!(program.contains(kind) && program.contains(file) && !program.contains("='@"), "{what}: {}", &program[..1200]);
        let step = |title: &str| page.find(title).unwrap_or_else(|| panic!("{what}: {title}"));
        assert!(step("Set up the graphics") < step("Start macOS without the stick"), "{what}");
    }
}

/// A Radeon that Apple left out: our own driver in place of WhateverGreen, its log, and a way back to a plain picture.
#[test]
fn a_radeon_that_apple_left_out_gets_our_driver() {
    let mut made_up = TestPc::intel_desktop();
    made_up.profile.gpus.clear();
    made_up.profile.monitors.clear();
    made_up.profile.pci.retain(|function| !function.key.as_str().contains("0000:01:"));
    made_up.graphics((1, 0, 0), GpuKind::Discrete, "1002-73DF");
    let job = Job { release: Release::Sequoia, ..Job::new(made_up) };
    for tries in [&[][..], &["plainRadeon"]] {
        let made = job.run(tries).unwrap_or_else(|error| panic!("{tries:?}: {error:?}"));
        let config = std::fs::read_to_string(made.folder.join("EFI/OC/config.plist")).unwrap();
        let args = config.split_once("<key>boot-args</key>").unwrap().1.split_once("</").unwrap().0;
        let has = |word: &str| args.split([' ', '>']).any(|own| own.trim() == word);
        assert!(has("-radeondbg") && has("-radeonoff") == !tries.is_empty() && !args.contains("agdpmod") && !has("-radvesa"), "{args}");
        let kext = |name: &str| made.folder.join("EFI/OC/Kexts").join(name).exists();
        assert!(kext("HackbookRadeon.kext") && kext("Lilu.kext") && !kext("WhateverGreen.kext"));
        let place = |name: &str| config.find(&format!("<string>{name}</string>")).unwrap_or_else(|| panic!("{name}"));
        assert!(place("Lilu.kext") < place("HackbookRadeon.kext"));
        // The driver reads the number of the real card.
        assert!(!config.contains("<key>device-id</key>"));
    }
}

#[test]
fn the_page_holds_no_serial_number() {
    let job = Job::new(TestPc::intel_desktop());
    let page = Job::page(&job.run(&[]).unwrap());
    let own = job.made_up.identity();
    for value in [own.serial(), own.board_serial(), own.uuid()] {
        assert!(!page.contains(value));
    }
}

#[test]
fn an_alternative_goes_into_the_files_and_is_shown_first() {
    let job = Job::new(TestPc::intel_desktop());
    let first = job.run(&[]).unwrap();
    let ids: Vec<_> = first.advice.tries.iter().map(|t| t.id.clone()).collect();
    let sounds: Vec<_> = ids.iter().filter(|id| id.starts_with("soundLayout:")).cloned().collect();
    assert!(sounds.len() >= 2 && ids.contains(&"pciAddresses".into()), "{ids:?}");
    assert!(titles(&first.advice.bios.check).contains(&"Above 4G Decoding"));

    let second = job.run(&["pciAddresses", &sounds[0]]).unwrap();
    assert_eq!(used(&second.advice), ["pciAddresses", sounds[0].as_str()]);
    assert!(second.advice.tries[0].used && second.advice.tries[1].used);
    let config = |made: &Made| std::fs::read_to_string(made.folder.join("EFI/OC/config.plist")).unwrap();
    assert!(!config(&first).contains("npci=") && config(&second).contains("npci="));
    assert!(Job::page(&second).contains("(used in these files)"));
    // Never both.
    let list = &second.advice.bios.check;
    assert_eq!(list.iter().find(|l| l.title == "Above 4G Decoding").unwrap().value.as_deref(), Some("Set to Off"));

    // Two for the same thing: the later one counts, and the one before is not offered again.
    let third = job.run(&[&sounds[0], &sounds[1]]).unwrap();
    assert_eq!(used(&third.advice), [sounds[1].as_str()]);
    assert!(third.advice.tries.iter().all(|t| t.id != sounds[0]));
}

#[test]
fn an_alternative_that_does_not_fit_is_a_clear_no() {
    let job = Job::new(TestPc::intel_desktop());
    for id in ["soundLayout:9999", "nextPlatformId", "from another program"] {
        let failure = job.run(&[id]).unwrap_err();
        assert_eq!((failure.kind, failure.title.as_str()), (FailureKind::DoesNotFit, "This alternative does not fit your PC"));
        assert!(!failure.stopped && failure.body.contains("Nothing on this PC was changed."));
    }
}

#[test]
fn a_folder_that_is_held_gets_one_more_try_and_is_then_removed() {
    let mut job = Job::new(TestPc::intel_desktop());
    job.held = 1;
    assert!(job.run(&[]).unwrap().folder.join("EFI").exists());

    let mut job = Job::new(TestPc::intel_desktop());
    job.held = usize::MAX;
    let failure = job.run(&[]).unwrap_err();
    assert!(!failure.stopped && !failure.title.is_empty());
    let left: Vec<_> = std::fs::read_dir(&job.net.target.0).unwrap().map(|f| f.unwrap().file_name()).collect();
    assert!(left.iter().all(|name| !name.to_string_lossy().contains("staging")), "{left:?}");
}

#[test]
fn what_is_measured_as_right_is_not_in_the_list() {
    let with = |change: &dyn Fn(&mut TestPc)| {
        let mut made_up = TestPc::intel_desktop();
        change(&mut made_up);
        Job::new(made_up).run(&[]).unwrap().advice.bios
    };
    let boot = |state| Fact::measured(state, "test");
    let right = with(&|pc| pc.profile.firmware.secure_boot = boot(SecureBoot::Disabled));
    assert!(!titles(&right.must).contains(&"Secure Boot") && !titles(&right.check).contains(&"Secure Boot"));
    let wrong = with(&|pc| pc.profile.firmware.secure_boot = boot(SecureBoot::Enabled));
    assert!(wrong.must[0].detail.contains("on now"));
    let unseen = with(&|pc| pc.profile.firmware.secure_boot = Fact::default());
    assert!(unseen.must[0].title == "Secure Boot" && !unseen.must[0].detail.contains("on now"));
    // The PC started in the new way, so the old way is only a thing to look at.
    assert!(titles(&right.check).contains(&"CSM or Legacy mode") && !titles(&right.must).contains(&"CSM or Legacy mode"));
    let unknown = with(&|pc| pc.profile.firmware.boot_mode = Fact::<BootMode>::default());
    assert!(titles(&unknown.must).contains(&"CSM or Legacy mode"));
}

#[test]
fn raid_and_vmd_are_a_change_only_when_they_were_seen() {
    let bios = |mode: Option<StorageMode>| {
        let mut made_up = TestPc::intel_desktop();
        if let Some(mode) = mode {
            made_up.profile.storage[0].mode = mode;
            made_up.profile.drives[0].behind_vmd_or_raid = Tri::Yes;
        }
        Job::new(made_up).run(&[]).unwrap().advice.bios
    };
    let none = bios(None);
    assert!(titles(&none.must).iter().chain(&titles(&none.check)).all(|t| !t.contains("SATA") && !t.contains("VMD")));
    assert_eq!(titles(&bios(Some(StorageMode::RaidRst)).must)[0], "SATA mode");
    let vmd = bios(Some(StorageMode::Vmd));
    assert_eq!((titles(&vmd.must)[0], vmd.must[0].value.as_deref()), ("Intel VMD", Some("Set to Off")));
    assert!(vmd.must[0].detail.contains("Windows may stop starting"));
}

/// "Open Hackbook on this PC" helps nobody whose system is erased with it.
#[test]
fn the_page_says_where_hackbook_is_when_macos_does_not_start() {
    for (running, there) in [(Tri::Yes, "put Hackbook on another computer before you begin"), (Tri::No, "open Hackbook on this PC")] {
        let mut made_up = TestPc::intel_desktop();
        made_up.profile.drives[0].holds_running_os = running;
        let page = Job::page(&Job::new(made_up).run(&[]).unwrap());
        assert!(page.contains(there), "{running:?}");
        assert_eq!(page.contains("open Hackbook on this PC and choose Check"), running == Tri::No);
    }
}

/// The report has no row for a camera, so it stands with the finished files.
#[test]
fn a_camera_without_a_driver_is_told_once() {
    let told = |id: Option<&str>| {
        let mut made_up = TestPc::intel_desktop();
        let mut part = made_up.profile.pci[0].clone();
        if let Some(id) = id {
            (part.id, part.key) = (id.parse().unwrap(), hackbook_types::DeviceKey::imported(77));
            made_up.profile.pci.push(part);
        }
        let job = Job::new(made_up);
        let plan = job.made_up.plan(&job.net).unwrap();
        let notes = advice(&job.pc, Release::Sonoma, &[], plan.summary(), &plan.summary().variants, &[]).notes;
        notes.iter().filter(|n| n.title == "The built-in camera will not work" && n.body.contains("A USB camera does work")).count()
    };
    assert_eq!((told(None), told(Some("8086-9A19"))), (0, 1));
}

#[test]
fn only_amd_desktops_must_change_the_room_for_cards() {
    let bios = |made_up| {
        let job = Job::new(made_up);
        let plan = job.made_up.plan(&job.net).unwrap();
        advice(&job.pc, Release::Sonoma, &[], plan.summary(), &plan.summary().variants, &[]).bios
    };
    let (amd, laptop) = (bios(TestPc::amd_desktop()), bios(TestPc::ice_lake_laptop()));
    assert!(titles(&amd.must).contains(&"Above 4G Decoding"));
    // On some boards it can do harm, so these get the way back.
    let detail = |bios: &hackbook_core::advice::Bios| bios.must.iter().find(|l| l.title == "Above 4G Decoding").map(|l| l.detail.clone()).unwrap_or_default();
    let board = |maker: &str| {
        let mut made_up = TestPc::amd_desktop();
        made_up.profile.board.board_manufacturer = Some(maker.into());
        detail(&bios(made_up))
    };
    for maker in ["Gigabyte Technology Co., Ltd.", "ASRock"] {
        assert!(board(maker).contains("turn it off again") && board(maker).contains("Another place for the parts in memory"), "{maker}");
    }
    assert!(!board("ASUSTeK COMPUTER INC.").contains("turn it off"));
    assert!(!titles(&laptop.must).contains(&"Above 4G Decoding") && !titles(&laptop.check).contains(&"Above 4G Decoding"));
}

/// The check page promises that the guide shows it.
#[test]
fn a_laptop_without_deep_sleep_gets_the_setting_for_it() {
    let row = |mut made_up: TestPc, sleep| {
        made_up.profile.firmware.deep_sleep = Fact::measured(sleep, "test");
        let job = Job::new(made_up);
        let plan = job.made_up.plan(&job.net).unwrap();
        let bios = advice(&job.pc, Release::Sonoma, &[], plan.summary(), &plan.summary().variants, &[]).bios;
        assert!(!titles(&bios.must).contains(&"Sleep State"));
        bios.check.iter().find(|line| line.title == "Sleep State").and_then(|line| line.value.clone())
    };
    for sleep in [DeepSleep::NotFound, DeepSleep::LightPreferred] {
        assert_eq!(row(TestPc::ice_lake_laptop(), sleep).as_deref(), Some("Set to S3"));
        assert_eq!(row(TestPc::intel_desktop(), sleep), None);
    }
    assert_eq!(row(TestPc::ice_lake_laptop(), DeepSleep::Found), None);
}

#[test]
fn a_version_that_hackbook_cannot_make_is_refused_with_the_reason() {
    let mut job = Job::new(TestPc::intel_desktop());
    let reason = hackbook_types::Message::blocker("prepare.oldBiosMode");
    job.pc.not_yet.insert(MacRelease::Sonoma, reason);
    let failure = job.run(&[]).unwrap_err();
    assert!(!failure.stopped && !failure.body.is_empty());
    assert!(std::fs::read_dir(&job.net.target.0).unwrap().next().is_none());
}

#[test]
fn nobody_gives_a_password_for_a_no_that_was_known_before() {
    let refused = |job: &Job, tries: &[&str], kind| {
        let failure = job.run(tries).unwrap_err();
        assert_eq!((failure.kind, job.asked.load(Ordering::SeqCst)), (kind, 0), "{failure:?}");
        assert!(!failure.title.is_empty() && !failure.stopped, "{failure:?}");
    };
    // Whatever the check knows about a version.
    let mut job = Job::new(TestPc::intel_desktop());
    job.pc.not_yet.insert(MacRelease::Sonoma, hackbook_types::Message::blocker("prepare.graphicsNotReady"));
    refused(&job, &[], FailureKind::Other);
    // A processor for servers on an unknown board. The check finds this without the tables too.
    let mut made_up = TestPc::intel_desktop();
    made_up.profile.cpu.codename = Fact::measured(hackbook_types::CpuCodename::IceLakeSp, "test");
    made_up.profile.board.chipset = Fact::default();
    let detection = Detection { profile: made_up.profile.clone(), questions: vec![], issues: vec![] };
    job = Job { pc: from_detection(detection).unwrap(), ..Job::new(made_up) };
    refused(&job, &[], FailureKind::Other);
    // What the person has not said yes to.
    job = Job::new(TestPc::intel_desktop());
    job.agreed.untested = false;
    refused(&job, &[], FailureKind::Other);
    let mut made_up = TestPc::intel_desktop();
    made_up.profile.started_through_opencore = Tri::Unknown;
    job = Job::new(made_up);
    job.agreed.direct_start = false;
    refused(&job, &[], FailureKind::StartNotKnown);
    // A change that no version of Hackbook knows.
    job = Job::new(TestPc::intel_desktop());
    refused(&job, &["from another program"], FailureKind::DoesNotFit);
    // The first download of an AMD PC does not work without the internet.
    job = Job::new(TestPc::amd_desktop());
    job.net.server.on_request = Box::new(|_| Err(hackbook_fetch::SendError::Offline));
    refused(&job, &[], FailureKind::NoInternet);

    job = Job::new(TestPc::intel_desktop());
    job.run(&[]).unwrap();
    assert_eq!(job.asked.load(Ordering::SeqCst), 1);
}

/// The number is in the files, so the person sees it with them and can correct it.
#[test]
fn the_number_of_cores_that_was_told_stands_with_the_files() {
    let mut made_up = TestPc::intel_desktop();
    let note = |made: &Made| made.advice.notes.iter().find(|n| n.title == "Check the number of cores").cloned();
    assert_eq!(note(&Job::new(TestPc::intel_desktop()).run(&[]).unwrap()), None);
    let topology = &mut made_up.profile.cpu.topology;
    (topology.physical_cores, topology.logical_processors) = (Fact::from_user(6), Some(12));
    let job = Job::new(made_up);
    let made = job.run(&[]).unwrap();
    assert!(note(&made).unwrap().body.starts_with("These files are made for 6 cores, the number that you told us."));
    assert!(Job::page(&made).contains("Check the number of cores"));
}

#[test]
fn a_full_drive_is_noticed_before_the_download() {
    let mut job = Job::new(TestPc::intel_desktop());
    job.free = Some(1_000);
    let failure = job.run(&[]).unwrap_err();
    assert_eq!((failure.kind, failure.title.as_str()), (FailureKind::NoSpace, "There is not enough free space"));
    assert!(failure.body.contains(" MB more") && !failure.body.contains("bytes"), "{failure:?}");
    assert_eq!(job.net.requests(), 0);
}

#[test]
fn the_size_is_told_before_the_download() {
    let job = Job::new(TestPc::intel_desktop());
    let first = |job: &Job| {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
        let (into, requests) = (seen.clone(), job.net.requests());
        job.run_and_watch(&[], move |now| {
            if now.task == 2 {
                into.lock().unwrap().get_or_insert(now);
            }
        })
        .unwrap();
        let now = seen.lock().unwrap().take().unwrap();
        (now, job.net.requests() - requests)
    };
    let (now, requests) = first(&job);
    assert!(requests > 0 && now.detail.ends_with(" MB to download.") && now.amount.starts_with("0.0 of "), "{now:?}");
    let (now, requests) = first(&job);
    assert_eq!((requests, now.detail.as_str(), now.amount.as_str()), (0, "Everything is here from the last time.", ""));
}

#[test]
fn a_change_has_its_own_name_apart_from_what_the_person_sees() {
    let job = Job::new(TestPc::intel_desktop());
    let first = job.run(&[]).unwrap();
    let sound = first.advice.tries.iter().find(|t| t.id.starts_with("soundLayout:")).unwrap();
    assert_eq!((sound.symptom.as_str(), sound.purpose.as_str()), ("macOS runs, but there is no sound", "Against missing sound."));
    assert!(sound.title.starts_with("Sound settings") && !sound.body.contains(&sound.symptom_text), "{sound:?}");
    let page = Job::page(&job.run(&[&sound.id]).unwrap());
    let used = page.lines().find(|line| line.contains("(used in these files)")).unwrap();
    assert!(used.contains("<b>Sound settings") && used.contains("Against missing sound.") && !used.contains("there is no sound"), "{used}");
}

#[test]
fn the_last_files_are_found_again_until_somebody_changes_them() {
    use hackbook_build::BuildFolder;
    use hackbook_host::{drive_mark, IdentityStore, LastFiles, PcKey};
    let job = Job::new(TestPc::intel_desktop());
    let folder = world::TestFolder::new();
    let key = PcKey::of(&job.made_up.profile).unwrap();
    let drive = &job.made_up.profile.drives[0];
    let store = || IdentityStore::open(&folder.0).unwrap();
    let find = |key: &PcKey| store().last_files::<Advice>(key, &BuildFolder::open(&RealHost, &job.net.target.0).unwrap());
    let keep = |made: &Made, release| {
        let last = LastFiles { build: made.build.clone(), drive: drive_mark(drive), advice: made.advice.clone(), own_ports: false };
        store().remember_files(&key, release, &last).unwrap();
    };
    assert!(find(&key).is_none());
    let made = job.run(&[]).unwrap();
    keep(&made, MacRelease::Sonoma);
    let (build, last) = find(&key).unwrap();
    assert_eq!((&build.folder, &last.advice, last.drive), (&made.folder, &made.advice, drive_mark(drive)));

    // Another try that fails or is stopped does not take them away.
    let mut held = Job::new(TestPc::intel_desktop());
    (held.held, held.net) = (usize::MAX, job.net);
    held.run(&[]).unwrap_err();
    let job = held;
    let find = |key: &PcKey| store().last_files::<Advice>(key, &BuildFolder::open(&RealHost, &job.net.target.0).unwrap());
    assert_eq!(find(&key).unwrap().0.folder, made.folder);

    // Nothing in it is about the person or the PC.
    let own = job.made_up.identity();
    for file in std::fs::read_dir(&folder.0).unwrap() {
        let file = file.unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap() + &file.file_name().to_string_lossy();
        for private in [own.serial(), own.board_serial(), own.uuid(), drive.key.as_str(), &made.folder.to_string_lossy(), "/home"] {
            assert!(!text.contains(private), "{private}");
        }
    }
    // Another PC, other files under this version, or a file that is not the one that we made.
    let mut other = job.made_up.profile.clone();
    other.board.board_model = Some("Another board".into());
    other.board.system_model = None;
    assert!(find(&PcKey::of(&other).unwrap()).is_none());
    // One version, before its files are shown again.
    let of = |release| store().last_files_of::<Advice>(&key, release, &BuildFolder::open(&RealHost, &job.net.target.0).unwrap());
    assert_eq!(of(MacRelease::Sonoma).unwrap().0.folder, made.folder);
    assert!(of(MacRelease::Sequoia).is_none());
    let away = folder.0.join("away");
    std::fs::rename(&made.folder, &away).unwrap();
    assert!(of(MacRelease::Sonoma).is_none(), "the person has deleted it");
    std::fs::rename(&away, &made.folder).unwrap();
    keep(&made, MacRelease::Ventura);
    std::fs::write(made.folder.join("EFI/OC/config.plist"), "changed").unwrap();
    assert!(find(&key).is_none());
}

#[test]
fn the_checked_usb_ports_go_into_the_files() {
    use hackbook_ports::UsbMap;
    let port = |index| serde_json::json!({ "index": index, "speed": "high", "plug": "typeAUsb2", "usedInCheck": true });
    let map: UsbMap = serde_json::from_value(serde_json::json!({ "controllers": [{ "matcher": { "place": [0, 20, 0] }, "xhci": true, "ports": [port(3), port(7)] }] })).unwrap();
    let told = |made: &Made| made.advice.notes.iter().any(|note| note.title == "Some USB ports may not work yet");
    let kexts = |made: &Made| made.folder.join("EFI/OC/Kexts");
    let mut job = Job::new(TestPc::all().into_iter().next().unwrap().1);
    let usual = job.run(&[]).unwrap();
    assert!(!kexts(&usual).join("HackbookUSB.kext").exists());
    assert!(told(&usual));
    job.ports = Some(map);
    let made = job.run(&[]).unwrap();
    let plist = std::fs::read_to_string(kexts(&made).join("HackbookUSB.kext/Contents/Info.plist")).unwrap();
    assert!(plist.contains("port-count") && plist.contains("AppleUSBHostMergeProperties"));
    assert!(!kexts(&made).join("USBToolBox.kext").exists());
    assert!(!kexts(&made).join("UTBDefault.kext").exists());
    assert!(!told(&made));
}
