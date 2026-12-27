//! The whole way from finished startup files to a finished USB stick. The PC, the downloads, Apple
//! and the sticks are made up: the sticks are folders, and no drive of this computer is asked.

use hackbook_build::{BuildFolder, FinishedBuild, RealHost};
use hackbook_core::macos::{self, made_up::FolderApple, Macos};
use hackbook_core::make::{make, Agreed, Failure, FailureKind, Now, Order as BuildOrder, Tools};
use hackbook_core::pc::{catalogue, from_detection, mac, Pc};
use hackbook_core::stick::{self, Desk, Done, Files, Holds, How, Order, RowState};
use hackbook_core::Release;
use hackbook_detect::Detection;
use hackbook_fetch::recovery::{LicenceNoticeAccepted, OsRandom, RecoveryFetcher};
use hackbook_fetch::{Cancel, DiskSpace, UnknownSpace};
use hackbook_prepare::*;
use hackbook_usb::folder_stick::FolderSticks;
use hackbook_usb::{StickState, Stop};
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

mod tables {
    pub use hackbook_prepare::PcTables;
}
#[allow(dead_code)]
#[path = "../../engine/prepare/src/tests/firmware.rs"]
mod firmware;
#[allow(dead_code)]
#[path = "../../engine/prepare/src/tests/world.rs"]
mod world;

use world::{identity, validator, Net, TestFolder, TestPc};

const RELEASE: Release = Release::Sonoma;
static HOST: RealHost = RealHost;

struct Whole {
    net: Net,
    pc: Pc,
    drive: String,
    /// Holds what plays Apple and what plays the sticks.
    folder: TestFolder,
}

fn write(path: &Path, text: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

impl Whole {
    /// The startup files are finished.
    fn new() -> Whole {
        let made_up = TestPc::intel_desktop();
        let detection = Detection { profile: made_up.profile.clone(), questions: vec![], issues: vec![] };
        let mut pc = from_detection(detection).unwrap();
        // These tests have a catalogue of their own.
        pc.not_yet.clear();
        let whole = Whole { net: Net::new(), pc, drive: made_up.profile.drives[0].key.as_str().into(), folder: TestFolder::new() };
        let fetcher = whole.net.fetcher();
        let tools = Tools {
            tables: &|_| Ok(made_up.tables.clone()),
            fetcher: &fetcher,
            host: &HOST,
            validator: &validator,
            identity: &|_, model| Ok(identity(model)),
            folder: &whole.net.target.0,
        };
        let order = BuildOrder { release: RELEASE, drive: &whole.drive, agreed: Agreed { untested: true, direct_start: true }, tries: &[], ports: None, pictures: false, logs: true };
        make(&whole.pc, order, &tools, |_| (), |_| ()).unwrap();
        write(&whole.folder.0.join("apple/BaseSystem.dmg"), (0..3_500_000_u32).map(|n| (n % 251) as u8).collect::<Vec<_>>());
        write(&whole.folder.0.join("stick/Holiday.jpg"), "x");
        whole
    }

    fn builds(&self) -> BuildFolder<'static> {
        BuildFolder::open(&HOST, &self.net.target.0).unwrap()
    }

    fn build(&self) -> FinishedBuild {
        let mut all = self.builds().finished().unwrap();
        assert_eq!(all.len(), 1);
        all.remove(0)
    }

    fn macos_with(&self, whole: bool, agreed: bool, space: &dyn DiskSpace, cancel: &Cancel, show: impl Fn(Now) + Sync) -> Result<Macos, Failure> {
        // Slow enough for some events in the middle.
        let apple = FolderApple::new(self.folder.0.join("apple"), Duration::from_millis(8));
        let fetcher = RecoveryFetcher { catalogue: catalogue().unwrap(), cache: &self.net.cache, http: &apple, clock: &self.net.clock, space, random: &OsRandom, key: &apple };
        macos::get(RELEASE, whole, &fetcher, agreed.then(LicenceNoticeAccepted::by_the_user), show, cancel)
    }

    fn macos(&self) -> Macos {
        self.macos_with(false, true, &UnknownSpace, &Cancel::new(), |_| ()).unwrap()
    }

    fn sticks_file(&self) -> PathBuf {
        self.folder.0.join("sticks.json")
    }

    /// Another number means that the stick was plugged in again.
    fn plug(&self, number: u32, more: &str) {
        let text = format!("{{\"sticks\": [{{\"folder\": \"stick\", \"name\": \"SanDisk Ultra\", \"sizeBytes\": 32000000000, \"pluggedIn\": {number}{more}}}]}}");
        write(&self.sticks_file(), text);
    }

    fn desk(&self, macos: &Macos) -> Desk {
        let (builds, build) = (self.builds(), self.build());
        let needed = Files { builds: &builds, build: &build, macos }.needed().unwrap();
        Desk::open(Box::new(FolderSticks::new(&self.sticks_file())), needed, RELEASE, false).unwrap()
    }

    /// The page is open, and then the stick is plugged in. Gives its number too.
    fn desk_with_stick(&self, macos: &Macos, more: &str) -> (Desk, String) {
        self.plug(1, more);
        let desk = self.desk(macos);
        self.plug(2, more);
        let id = desk.page().unwrap().list[0].id.clone();
        (desk, id)
    }

    fn write(&self, desk: &Desk, macos: &Macos, order: Order<'_>, stop: &Stop, show: &dyn Fn(Now)) -> (Result<Done, Failure>, u32) {
        let (builds, build) = (self.builds(), self.build());
        let began = RefCell::new(0);
        let result = stick::write(desk, order, &Files { builds: &builds, build: &build, macos }, show, stop, &|| *began.borrow_mut() += 1);
        (result, began.into_inner())
    }

    /// The person's files are still there and nothing was moved away.
    fn untouched(&self) -> bool {
        self.folder.0.join("stick/Holiday.jpg").exists() && !self.folder.0.join("stick.erased-1").exists()
    }
}

fn yes(id: &str) -> Order<'_> {
    Order { id, how: How::Erase, saved: true, typed: "erase" }
}

/// The page may only ever move forward.
fn forward(all: &[Now], tasks: usize) {
    assert!(!all.is_empty());
    let mut last = (0, 0.0);
    for now in all {
        assert!(now.task >= last.0 && now.part >= last.1 && now.part <= 1.0 && now.task < tasks, "{now:?}");
        assert!(!now.title.is_empty() && !now.detail.is_empty() && !now.detail.contains("no text for this"), "{now:?}");
        assert!(!now.detail.contains('/') && !now.title.contains('/'), "{now:?}");
        last = (now.task, now.part);
    }
}

#[test]
fn from_the_finished_files_to_a_finished_stick() {
    let whole = Whole::new();

    // Without a yes to the notice, Apple is not even asked.
    let refused = whole.macos_with(false, false, &UnknownSpace, &Cancel::new(), |_| ()).unwrap_err();
    assert_eq!(refused.kind, FailureKind::NotAgreed);
    let seen = Mutex::new(Vec::new());
    let macos = whole.macos_with(false, true, &UnknownSpace, &Cancel::new(), |now| seen.lock().unwrap().push(now)).unwrap();
    let seen = seen.into_inner().unwrap();
    forward(&seen, macos::TASKS.len());
    // The amount is empty until Apple has told the size.
    assert_eq!((seen[0].title.as_str(), seen[0].amount.as_str()), ("Asking Apple for macOS", ""));
    assert!(seen.last().unwrap().amount.ends_with("of 3.5 MB"), "{seen:?}");
    // It is not the image that we know, and that is said.
    assert_eq!(macos.note.as_ref().unwrap().title, "Apple has changed this download");
    // Now it is on this PC, so nobody has to agree again and nothing is asked.
    fs::rename(whole.folder.0.join("apple"), whole.folder.0.join("no apple")).unwrap();
    let macos = whole.macos_with(false, false, &UnknownSpace, &Cancel::new(), |_| ()).unwrap();

    // A stick that was there before has to be plugged in again.
    whole.plug(1, "");
    let desk = whole.desk(&macos);
    let page = desk.page().unwrap();
    assert_eq!((page.list.len(), page.list[0].state, page.problem), (1, RowState::Replug, None));
    assert_eq!(page.list[0].note.as_ref().unwrap().title, "Take it out and put it back in");
    let old = page.list[0].id.clone();
    whole.plug(2, "");
    let page = desk.page().unwrap();
    let row = &page.list[0];
    assert_eq!((row.name.as_str(), row.size.as_str(), row.state, &row.note), ("SanDisk Ultra", "32 GB", RowState::Ready, &None));
    // The number says nothing about the drive, and no number is used twice.
    assert!(row.id.parse::<u32>().is_ok() && row.id != old);
    assert!(desk.look(&old).is_err());

    // Looking comes first, and the word and the tick are checked here and not in the window.
    let id = row.id.clone();
    assert!(!desk.may_erase(&id, true, "ERASE").unwrap());
    assert_eq!(whole.write(&desk, &macos, yes(&id), &Stop::default(), &|_| ()).0.unwrap_err().kind, FailureKind::Stick);
    let look = desk.look(&id).unwrap();
    assert_eq!((look.holds, look.ask, look.names.as_slice(), look.offers.as_slice()), (Holds::Files, true, &["Holiday.jpg".to_owned()][..], &[How::Erase][..]));
    assert_eq!(look.body, "Holiday.jpg.");
    assert!(!format!("{look:?}").contains("Holiday"), "the names of the person's files stay out of every log");
    for (saved, typed) in [(false, "ERASE"), (true, ""), (true, "ERAS"), (true, "yes"), (false, "")] {
        assert!(!desk.may_erase(&id, saved, typed).unwrap());
        let order = Order { id: &id, how: How::Erase, saved, typed };
        let (result, began) = whole.write(&desk, &macos, order, &Stop::default(), &|_| ());
        let failure = result.unwrap_err();
        assert_eq!((failure.kind, failure.stick, began), (FailureKind::Stick, Some(StickState::NothingChanged), 0));
        assert!(failure.body.contains("Nothing on your computer or USB stick was changed.") && whole.untouched());
    }
    assert!(desk.may_erase(&id, true, " erase ").unwrap());

    let seen = RefCell::new(Vec::new());
    let (result, began) = whole.write(&desk, &macos, yes(&id), &Stop::default(), &|now| seen.borrow_mut().push(now));
    let done = result.unwrap();
    assert_eq!((done.title.as_str(), done.released, began), ("Your USB stick is ready", true, 1));
    assert!(done.body.contains("right BIOS settings"), "nothing is claimed about the start");
    assert!(done.notes.iter().any(|note| note.title == "Apple has changed this download"));
    let seen = seen.into_inner();
    forward(&seen, stick::tasks(How::Erase).len());
    let last = seen.last().unwrap();
    assert!((last.part - 1.0).abs() < 1e-9 && last.task == 4, "{last:?}");
    assert!(seen.iter().any(|now| !now.can_stop && now.title == "Erasing the stick"));

    // What is on it. The page in it is the whole guide.
    let stick = whole.folder.0.join("stick");
    for file in ["EFI/BOOT/BOOTx64.efi", "EFI/OC/OpenCore.efi", "EFI/OC/config.plist", "com.apple.recovery.boot/BaseSystem.dmg", "com.apple.recovery.boot/BaseSystem.chunklist", "com.apple.recovery.boot/.contentDetails", "Start without the stick.command"] {
        assert!(stick.join(file).is_file(), "{file}");
    }
    assert_eq!(fs::read_to_string(stick.join("com.apple.recovery.boot/.contentDetails")).unwrap(), "Install macOS Sonoma");
    let page = fs::read_to_string(stick.join("START HERE.html")).unwrap();
    for part in ["Install macOS Sonoma", "Erase only this drive", "Choose Install macOS Sonoma", "Reinstall macOS Sonoma"] {
        assert!(page.contains(part), "{part}");
    }

    // The yes counted for that one job.
    assert_eq!(whole.write(&desk, &macos, yes(&id), &Stop::default(), &|_| ()).0.unwrap_err().kind, FailureKind::Stick);
}

/// All of macOS goes on the stick too, so that the installation needs no internet.
#[test]
fn from_the_finished_files_to_a_stick_without_internet() {
    let whole = Whole::new();
    // With only the small part here, there is nothing to go on with.
    let small = whole.macos();
    assert!(small.whole.is_none());
    assert_eq!(whole.macos_with(true, false, &UnknownSpace, &Cancel::new(), |_| ()).unwrap_err().kind, FailureKind::NotAgreed);

    let seen = Mutex::new(Vec::new());
    let macos = whole.macos_with(true, true, &UnknownSpace, &Cancel::new(), |now| seen.lock().unwrap().push(now)).unwrap();
    let seen = seen.into_inner().unwrap();
    forward(&seen, macos::tasks(true).len());
    assert_eq!(seen.last().unwrap().task, 2);
    fs::rename(whole.folder.0.join("apple"), whole.folder.0.join("no apple")).unwrap();
    assert!(whole.macos_with(true, false, &UnknownSpace, &Cancel::new(), |_| ()).unwrap().whole.is_some());

    // A stick for the other way comes first. It can't get the second part without the erase.
    let (desk, id) = whole.desk_with_stick(&small, "");
    assert_eq!(desk.look(&id).unwrap().password, None);
    whole.write(&desk, &small, yes(&id), &Stop::default(), &|_| ()).0.unwrap();
    let desk = whole.desk(&macos);
    whole.plug(3, "");
    let id = desk.page().unwrap().list[0].id.clone();
    let look = desk.look(&id).unwrap();
    assert_eq!((look.title.as_str(), look.offers.as_slice(), look.password.is_some()), ("This stick needs internet", &[How::Erase][..], cfg!(target_os = "linux")));

    // An update of it was cut short. After the repair it has the right startup files, and nobody may be told otherwise.
    let marker = whole.folder.0.join("stick/hackbook-usb.json");
    let text = fs::read_to_string(&marker).unwrap();
    let mut half: serde_json::Value = serde_json::from_str(&text).unwrap();
    half["state"] = "updating".into();
    half["update"] = serde_json::json!({ "before": half["efiHash"], "after": "00".repeat(32), "buildId": "x", "appVersion": "1" });
    fs::write(&marker, half.to_string()).unwrap();
    whole.plug(4, "");
    let id = desk.page().unwrap().list[0].id.clone();
    desk.look(&id).unwrap();
    let repair = Order { id: &id, how: How::Repair, saved: false, typed: "" };
    let told = whole.write(&desk, &macos, repair, &Stop::default(), &|_| ()).0.unwrap().older.unwrap();
    assert!(told.title.contains("as before") && told.body.contains("without internet") && told.body.contains("erased") && !told.body.contains("not the startup files"), "{told:?}");
    whole.plug(5, "");
    let id = desk.page().unwrap().list[0].id.clone();
    desk.look(&id).unwrap();

    let seen = RefCell::new(Vec::new());
    let (result, began) = whole.write(&desk, &macos, yes(&id), &Stop::default(), &|now| seen.borrow_mut().push(now));
    assert!(result.unwrap().released && began == 1);
    forward(&seen.into_inner(), stick::tasks(How::Erase).len());
    let area = fs::read(whole.folder.0.join("stick.area")).unwrap();
    let installer = macos.whole.as_ref().unwrap();
    assert_eq!(area.len() as u64, installer.size());
    installer.write(&mut |at: u64, bytes: &[u8]| { assert!(area[at as usize..].starts_with(bytes)); Ok(()) }).unwrap();
    let page = fs::read_to_string(whole.folder.0.join("stick/START HERE.html")).unwrap();
    assert!(page.contains("If you chose \u{201c}Without internet\u{201d}") && page.contains("Type /Volumes/Hackbook/go"));

    // Now it is the right one, and new startup files need no erase.
    whole.plug(6, "");
    let id = desk.page().unwrap().list[0].id.clone();
    assert_eq!(desk.look(&id).unwrap().offers, [How::Update, How::Erase]);
    let order = Order { id: &id, how: How::Update, saved: false, typed: "" };
    whole.write(&desk, &macos, order, &Stop::default(), &|_| ()).0.unwrap();
    assert!(fs::read(whole.folder.0.join("stick.area")).unwrap() == area);

    // One that Hackbook 1.3.0 made: its installer is refused by macOS, so new startup files alone don't help.
    let marker = whole.folder.0.join("stick/hackbook-usb.json");
    let text = fs::read_to_string(&marker).unwrap();
    assert!(text.contains("\"signed\": true"));
    fs::write(&marker, text.replace("\"signed\": true", "\"signed\": false")).unwrap();
    whole.plug(7, "");
    let refused = desk.page().unwrap().list[0].id.clone();
    let look = desk.look(&refused).unwrap();
    assert_eq!((look.title.as_str(), look.offers.as_slice()), ("The installer on this stick doesn't work", &[How::Erase][..]));
    fs::write(&marker, text).unwrap();

    // The download was deleted.
    fs::remove_dir_all(whole.net.cache.root().join("cache/full")).unwrap();
    assert_eq!(whole.write(&desk, &macos, order, &Stop::default(), &|_| ()).0.unwrap_err().kind, FailureKind::NoMacos);
}

#[test]
fn a_number_that_nobody_gave_out_chooses_nothing() {
    let whole = Whole::new();
    let macos = whole.macos();
    let (desk, id) = whole.desk_with_stick(&macos, "");
    desk.look(&id).unwrap();
    for wrong in ["", "0", "-1", "99999", "18446744073709551616", "stick", "/dev/sda", "sda"] {
        assert_eq!(desk.look(wrong).unwrap_err().kind, FailureKind::Stick, "{wrong}");
        assert!(desk.may_erase(wrong, true, "ERASE").is_err());
        let failure = whole.write(&desk, &macos, yes(wrong), &Stop::default(), &|_| ()).0.unwrap_err();
        assert_eq!((failure.kind, failure.stick), (FailureKind::Stick, Some(StickState::NothingChanged)));
    }
    // Another page gives other numbers, so an old one can never mean another stick.
    let (other, new) = whole.desk_with_stick(&macos, "");
    assert!(new != id && other.look(&id).is_err());
    assert!(whole.untouched());
}

/// Everything that can be missing is found before the stick is touched.
#[test]
fn nothing_is_erased_for_files_that_are_not_there() {
    let whole = Whole::new();
    let macos = whole.macos();
    let (desk, id) = whole.desk_with_stick(&macos, "");
    desk.look(&id).unwrap();
    let kind = || {
        let (result, began) = whole.write(&desk, &macos, yes(&id), &Stop::default(), &|_| ());
        assert!(began == 0 && whole.untouched());
        result.unwrap_err().kind
    };
    // macOS was deleted, or is not the same any more.
    let away = whole.folder.0.join("away");
    fs::rename(&macos.files.dmg, &away).unwrap();
    assert_eq!(kind(), FailureKind::NoMacos);
    fs::write(&macos.files.dmg, "something else").unwrap();
    assert_eq!(kind(), FailureKind::NoFiles);
    fs::rename(&away, &macos.files.dmg).unwrap();

    // The files of an older Hackbook have no guide in them.
    let page = whole.build().folder.join("START HERE.html");
    let whole_page = fs::read(&page).unwrap();
    fs::write(&page, "<!doctype html>The USB stick is still missing").unwrap();
    assert_eq!(kind(), FailureKind::NoFiles);
    fs::write(&page, whole_page).unwrap();

    let settings = whole.build().folder.join("EFI/OC/config.plist");
    let old = fs::read(&settings).unwrap();
    fs::write(&settings, "changed").unwrap();
    assert_eq!(kind(), FailureKind::NoFiles);
    fs::write(&settings, old).unwrap();
    assert!(whole.write(&desk, &macos, yes(&id), &Stop::default(), &|_| ()).0.is_ok());
}

#[test]
fn every_failure_says_what_the_stick_is_good_for_now() {
    use StickState::{Erased, NothingChanged, PartlyWritten};
    for (fault, kind, state, code) in [
        ("busy", FailureKind::Stick, NothingChanged, "US-BUSY"),
        ("refused", FailureKind::ByHand, NothingChanged, "US-PERMISSION"),
        ("format", FailureKind::Stick, Erased, "US-FORMAT"),
        ("write", FailureKind::Stick, PartlyWritten, "US-WRITE"),
        ("damaged", FailureKind::Stick, PartlyWritten, "US-VERIFY"),
    ] {
        let whole = Whole::new();
        let macos = whole.macos();
        let (desk, id) = whole.desk_with_stick(&macos, &format!(", \"fault\": \"{fault}\""));
        desk.look(&id).unwrap();
        let (result, _) = whole.write(&desk, &macos, yes(&id), &Stop::default(), &|_| ());
        let failure = result.unwrap_err();
        assert_eq!((failure.kind, failure.stick), (kind, Some(state)), "{fault}: {failure:?}");
        assert!(failure.body.contains(code) && !failure.stopped, "{failure:?}");
        let says = if state == NothingChanged { "Nothing on your computer or USB stick was changed." } else { "What was on the stick is gone" };
        assert!(failure.body.contains(says) && !failure.body.contains('/'), "{failure:?}");
        assert_eq!(whole.untouched(), state == NothingChanged, "{fault}");
        // The way without us, only where we can't do it.
        assert_eq!(failure.by_hand.is_empty(), kind != FailureKind::ByHand);
    }
}

#[test]
fn a_stop_is_heard_at_every_step_but_not_while_erasing() {
    let whole = Whole::new();
    let macos = whole.macos();
    let mut number = 10;
    for (title, state) in [
        ("Checking your files", StickState::NothingChanged),
        ("Copying macOS", StickState::PartlyWritten),
        ("Copying your startup files", StickState::PartlyWritten),
        ("Checking the stick", StickState::PartlyWritten),
    ] {
        whole.plug(number, "");
        let desk = whole.desk(&macos);
        whole.plug(number + 1, "");
        number += 2;
        let id = desk.page().unwrap().list[0].id.clone();
        desk.look(&id).unwrap();
        let stop = Stop::default();
        // "Checking the stick" is also the name of the step before the erase.
        let (result, _) = whole.write(&desk, &macos, yes(&id), &stop, &|now| {
            if now.title == title && (title != "Checking the stick" || now.task == 4) {
                assert!(stop.request());
            }
        });
        let failure = result.unwrap_err();
        assert!(failure.stopped && failure.kind == FailureKind::Stopped, "{title}: {failure:?}");
        assert_eq!(failure.stick, Some(state), "{title}");
    }
    // While it erases, the answer is no, and the job goes on to the end.
    whole.plug(number, "");
    let desk = whole.desk(&macos);
    whole.plug(number + 1, "");
    let id = desk.page().unwrap().list[0].id.clone();
    desk.look(&id).unwrap();
    let (stop, refused) = (Stop::default(), RefCell::new(0));
    let (result, _) = whole.write(&desk, &macos, yes(&id), &stop, &|now| {
        if now.title == "Erasing the stick" && !now.can_stop {
            assert!(!stop.request());
            *refused.borrow_mut() += 1;
        }
    });
    assert!(result.is_ok() && refused.into_inner() > 0);
}

#[test]
fn our_own_stick_gets_new_startup_files_without_erasing() {
    let whole = Whole::new();
    let macos = whole.macos();
    let (desk, id) = whole.desk_with_stick(&macos, "");
    desk.look(&id).unwrap();
    whole.write(&desk, &macos, yes(&id), &Stop::default(), &|_| ()).0.unwrap();
    fs::write(whole.folder.0.join("stick/My notes.txt"), "keep").unwrap();

    whole.plug(3, "");
    let id = desk.page().unwrap().list[0].id.clone();
    let look = desk.look(&id).unwrap();
    assert_eq!((look.holds, look.offers.as_slice(), look.ask), (Holds::OurStick, &[How::Update, How::Erase][..], true));
    let order = |how| Order { id: &id, how, saved: false, typed: "" };
    assert!(whole.write(&desk, &macos, order(How::Erase), &Stop::default(), &|_| ()).0.is_err());
    // There is nothing to repair.
    assert!(whole.write(&desk, &macos, order(How::Repair), &Stop::default(), &|_| ()).0.is_err());
    let seen = RefCell::new(Vec::new());
    let (result, began) = whole.write(&desk, &macos, order(How::Update), &Stop::default(), &|now| seen.borrow_mut().push(now));
    assert_eq!((result.unwrap().title.as_str(), began), ("Your USB stick is up to date", 1));
    forward(&seen.into_inner(), stick::tasks(How::Update).len());
    assert!(whole.folder.0.join("stick/My notes.txt").exists());
}

/// A stick that comes and goes can be used, but the list and the ending say so.
#[test]
fn a_connection_that_is_not_steady_is_told() {
    let whole = Whole::new();
    let macos = whole.macos();
    let (desk, id) = whole.desk_with_stick(&macos, "");
    assert!(desk.page().unwrap().list[0].note.is_none());
    desk.look(&id).unwrap();
    let done = whole.write(&desk, &macos, yes(&id), &Stop::default(), &|_| ()).0.unwrap();
    assert!(!done.body.contains("not steady") && done.notes.iter().all(|note| !note.title.contains("steady")));
    for number in 3..6 {
        whole.plug(number, "");
        desk.page().unwrap();
    }
    let row = desk.page().unwrap().list.remove(0);
    let note = row.note.unwrap();
    assert!(row.state == RowState::Ready && note.title.contains("losing its connection") && note.body.contains("cable"), "{note:?}");
    desk.look(&row.id).unwrap();
    let details = RefCell::new(Vec::new());
    let update = Order { id: &row.id, how: How::Update, saved: false, typed: "" };
    let done = whole.write(&desk, &macos, update, &Stop::default(), &|now| details.borrow_mut().push(now.detail)).0.unwrap();
    assert!(done.body.contains("not check it again") && done.body.contains("connection was not steady") && done.body.contains("another cable"), "{}", done.body);
    assert!(done.notes.iter().any(|note| note.title == "The connection was not steady") && done.older.is_none());
    // Only the startup files are read back, so nothing else is claimed.
    assert!(details.into_inner().iter().all(|detail| !detail.contains("read everything back")));
    assert!(stick::tasks(How::Update).iter().all(|task| !task.contains("everything")));
}

/// Apple's files stay on the stick when it is updated, so a stick for another macOS can only be erased.
#[test]
fn a_stick_for_another_macos_is_only_erased() {
    let whole = Whole::new();
    let macos = whole.macos();
    let (desk, id) = whole.desk_with_stick(&macos, "");
    desk.look(&id).unwrap();
    whole.write(&desk, &macos, yes(&id), &Stop::default(), &|_| ()).0.unwrap();

    let other = Desk::open(Box::new(FolderSticks::new(&whole.sticks_file())), 1.into(), Release::Sequoia, false).unwrap();
    whole.plug(3, "");
    let id = other.page().unwrap().list[0].id.clone();
    let look = other.look(&id).unwrap();
    assert_eq!((look.holds, look.offers.as_slice(), look.ask), (Holds::OurStick, &[How::Erase][..], true));
    assert!(look.title == "This stick is for another macOS" && look.body.contains("Sonoma") && look.body.contains("Sequoia"), "{}", look.body);
}

#[test]
fn a_drive_service_that_is_missing_leads_to_the_way_by_hand() {
    let whole = Whole::new();
    // There is no description, so nobody answers.
    let Err(failure) = Desk::open(Box::new(FolderSticks::new(&whole.sticks_file())), 1.into(), RELEASE, false) else { panic!("it opened") };
    let page = stick::no_page(failure);
    let problem = page.problem.unwrap();
    assert!(page.list.is_empty() && problem.kind == FailureKind::ByHand && page.title == "We cannot see your USB sticks");
    let steps: Vec<_> = problem.by_hand.iter().map(|step| step.detail.as_str()).collect();
    assert!(steps.iter().any(|s| s.contains("Show Files")) && steps.iter().any(|s| s.contains("BaseSystem.dmg")));
    assert!(problem.body.contains("by hand") && !problem.body.contains("Save the files to a folder"));
    // The file that the steps speak of has a place in the folder with the startup files.
    assert!(whole.build().folder.join("com.apple.recovery.boot").is_dir());

    // It can also go away while the page is open.
    whole.plug(1, "");
    let desk = whole.desk(&whole.macos());
    fs::remove_file(whole.sticks_file()).unwrap();
    assert_eq!(desk.page().unwrap_err().kind, FailureKind::ByHand);
}

#[test]
fn a_download_that_fails_or_stops_can_go_on_later() {
    struct Full;
    impl DiskSpace for Full {
        fn free_bytes(&self, _: &Path) -> Option<u64> {
            Some(1_000)
        }
    }
    let whole = Whole::new();
    let full = whole.macos_with(false, true, &Full, &Cancel::new(), |_| ()).unwrap_err();
    assert_eq!(full.kind, FailureKind::NoSpace);
    let cancel = Cancel::new();
    let stopped = whole.macos_with(false, true, &UnknownSpace, &cancel, |now| if !now.amount.starts_with("0.0") && !now.amount.is_empty() { cancel.cancel() }).unwrap_err();
    assert!(stopped.stopped && stopped.body.contains("Nothing on this PC was changed."), "{stopped:?}");
    let macos = whole.macos();
    assert_eq!((macos.files.requested, macos.files.dmg_size), (mac(RELEASE), 3_500_000));
    // Without Apple and without a file there is a clear no.
    let other = Whole::new();
    fs::remove_file(other.folder.0.join("apple/BaseSystem.dmg")).unwrap();
    assert_eq!(other.macos_with(false, true, &UnknownSpace, &Cancel::new(), |_| ()).unwrap_err().kind, FailureKind::NoInternet);
}
