//! The commands without a window. The PC, the startup files, Apple and the sticks are made up, and
//! everything is in one folder. No drive of this computer is asked.

use super::*;
use hackbook_build::BuildInfo;
use hackbook_core::advice::Advice;
use hackbook_core::stick::RowState;
use hackbook_host::{drive_mark, Folders, IdentityStore, LastFiles, PcKey};
use hackbook_types::{BuildProfile, MacRelease, Sha256Hash, TreeEntry, TreeManifest};
use hackbook_usb::StickState;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicU32;
use std::time::Instant;

const RELEASE: Release = Release::Sequoia;
const GUIDE: &str = "<!doctype html><meta name=\"hackbook\" content=\"guide 1\">";

struct Whole {
    root: PathBuf,
    system: System,
    pc: Pc,
    bench: Arc<Bench>,
    whole: std::cell::Cell<bool>,
}

impl Drop for Whole {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn write_file(path: &std::path::Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn hash(bytes: &[u8]) -> Sha256Hash {
    Sha256Hash(Sha256::digest(bytes).into())
}

impl Whole {
    /// The startup files are finished and remembered. Apple and the stick are folders.
    fn new() -> Whole {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!("hackbook-stick-test-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&root).unwrap();
        let folders = Folders::below(&root.join("own")).unwrap();
        let mut pc = pc::from_detection(serde_json::from_str(include_str!("../../../core/tests/desktop.json")).unwrap()).unwrap();
        pc.not_yet.clear();
        let whole = Whole {
            system: System { folders, apple: Some((root.join("apple"), Duration::ZERO)), sticks: Some(root.join("sticks.json")), made_up_pc: true },
            root,
            pc,
            bench: Arc::default(),
            whole: Default::default(),
        };
        whole.lay_down_a_build(GUIDE);
        write_file(&whole.root.join("apple/BaseSystem.dmg"), vec![7; 3_000_000]);
        write_file(&whole.root.join("stick/Holiday.jpg"), "x");
        whole.plug(1);
        whole
    }

    fn lay_down_a_build(&self, page: &str) {
        let at = self.system.folders.builds.join("2026-12-22-141500-1a2b3c4d");
        let mut entries = Vec::new();
        for (path, bytes) in [
            ("EFI/BOOT/BOOTx64.efi", &b"boot"[..]),
            ("EFI/OC/OpenCore.efi", b"opencore"),
            ("EFI/OC/config.plist", b"config"),
            ("START HERE.html", page.as_bytes()),
            ("com.apple.recovery.boot/.contentDetails", b"Install macOS Sequoia"),
        ] {
            write_file(&at.join(path), bytes);
            entries.push(TreeEntry { path: path.parse().unwrap(), size: bytes.len() as u64, sha256: hash(bytes) });
        }
        let tree = TreeManifest::new(entries).unwrap();
        let info = BuildInfo {
            edited_from: None,
            format: 1,
            id: "00000000000000ab".into(),
            app_version: "0.1.0".into(),
            made_at: 1_797_000_000,
            profile: BuildProfile::Install,
            release: MacRelease::Sequoia,
            untested: false,
            opencore_version: "1.0.8".into(),
            components: Default::default(),
            catalogue_sequence: Some(1),
            tree_hash: hash(tree.hash_input().as_bytes()),
            tree,
        };
        write_file(&at.join(".hackbook-build"), format!("Hackbook made this folder. Build {}\n", info.id));
        write_file(&at.join("build-manifest.json"), serde_json::to_vec(&info).unwrap());
        let advice: Advice = serde_json::from_value(json!({
            "notes": [], "bios": { "must": [{ "title": "VT-d", "detail": "b", "value": "Set to On" }], "check": [], "save": { "title": "a", "detail": "b", "value": null }, "open": "c" }, "next": [], "tries": [],
        }))
        .unwrap();
        let store = IdentityStore::open(&self.system.folders.identities).unwrap();
        let last = LastFiles { build: info.id.clone(), drive: drive_mark(&self.pc.detection.profile.drives[0]), advice, own_ports: false };
        store.remember_files(&PcKey::of(&self.pc.detection.profile).unwrap(), MacRelease::Sequoia, &last).unwrap();
    }

    fn plug(&self, number: u32) {
        self.plug_with(number, "");
    }

    fn plug_with(&self, number: u32, more: &str) {
        let text = format!("{{\"sticks\": [{{\"folder\": \"stick\", \"name\": \"SanDisk Ultra\", \"sizeBytes\": 32000000000, \"pluggedIn\": {number}{more}}}]}}");
        write_file(&self.root.join("sticks.json"), text);
    }

    fn of(&self) -> (usize, Release, String) {
        (0, RELEASE, self.pc.detection.profile.drives[0].key.as_str().into())
    }

    fn page(&self) -> Page {
        self.bench.page(&self.system, &self.pc, self.of(), false)
    }

    fn get_macos(&self) -> Result<GotMacos, Failure> {
        self.bench.get_macos(&self.system, RELEASE, self.whole.get(), |_| (), &Cancel::new())
    }

    /// macOS is here, and the stick was plugged in while the page was open.
    fn with_stick(&self, more: &str) -> String {
        self.bench.agreed.store(true, Ordering::SeqCst);
        self.get_macos().unwrap();
        self.page();
        self.plug_with(2, more);
        self.page().list[0].id.clone()
    }

    fn write(&self, id: &str, typed: &str) -> Result<stick::Done, Failure> {
        let order = Order { id, how: How::Erase, saved: true, typed };
        work(&self.bench.place().unwrap(), &self.system, order, &|_| (), &hackbook_usb::Stop::default(), &|| true)
    }
}

/// A page that keeps what it hears.
fn page() -> (Channel<JobEvent>, Arc<Mutex<Vec<Value>>>) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let mine = heard.clone();
    let channel = Channel::new(move |body| {
        if let tauri::ipc::InvokeResponseBody::Json(text) = body {
            open(&mine).push(serde_json::from_str(&text).unwrap());
        }
        Ok(())
    });
    (channel, heard)
}

fn kinds(heard: &Mutex<Vec<Value>>) -> Vec<String> {
    open(heard).iter().map(|event| event["kind"].as_str().unwrap().to_owned()).collect()
}

fn failed() -> JobEvent {
    JobEvent::Failed(Failure::new(FailureKind::Stick, "a", "b"))
}

#[test]
fn the_whole_way_of_the_pages() {
    let whole = Whole::new();
    // Before macOS is here there is no list, so nothing can be erased for a download.
    assert_eq!(whole.page().problem.unwrap().kind, FailureKind::NoMacos);
    let about = whole.bench.about(Some(&whole.system), Some(&whole.pc), RELEASE).unwrap();
    assert!(!about.agreed && !about.notice.here);
    assert_eq!(whole.get_macos().unwrap_err().kind, FailureKind::NotAgreed);
    whole.bench.agreed.store(true, Ordering::SeqCst);
    assert!(whole.get_macos().unwrap().body.contains("We asked Apple for macOS Sequoia"));
    // Not while a job downloads, and the other tests do that at the same time.
    let start = std::time::Instant::now();
    let about = loop {
        let about = whole.bench.about(Some(&whole.system), Some(&whole.pc), RELEASE).unwrap();
        if about.notice.here || start.elapsed() > Duration::from_secs(20) {
            break about;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(about.agreed && about.notice.here && about.notice.size.as_deref() == Some("3 MB"));

    assert_eq!(whole.page().list[0].state, RowState::Replug);
    whole.plug(2);
    let row = whole.page().list.remove(0);
    assert_eq!(row.state, RowState::Ready);
    assert!(whole.write(&row.id, "ERASE").is_err(), "nobody has looked at it");
    whole.bench.place().unwrap().desk.look(&row.id).unwrap();
    assert_eq!(whole.write(&row.id, "").unwrap_err().stick, Some(StickState::NothingChanged));
    assert!(whole.root.join("stick/Holiday.jpg").exists());
    let done = whole.write(&row.id, "ERASE").unwrap();
    assert!(done.released && whole.root.join("stick/com.apple.recovery.boot/BaseSystem.dmg").exists());
    assert!(!StickNote::left(&whole.system.folders.temporary), "it ended, and the person was told");
    // The guide of this PC, with the settings of the files. Secure Boot is off already, so it is not in it.
    let ready = whole.system.ready(&whole.pc, RELEASE, &whole.of().2).unwrap();
    assert_eq!(whole.pc.guide(RELEASE, &whole.of().2, &ready.advice, false).unwrap().must[0].title, "VT-d");
}

/// All of macOS on the stick. The next start of Hackbook still knows it, for the guide.
#[test]
fn the_way_without_internet() {
    let whole = Whole::new();
    whole.whole.set(true);
    let id = whole.with_stick("");
    let place = whole.bench.place().unwrap();
    assert!(place.macos.whole.is_some());
    place.desk.look(&id).unwrap();
    assert!(whole.write(&id, "ERASE").unwrap().released && whole.root.join("stick.area").exists());
    let store = IdentityStore::open(&whole.system.folders.identities).unwrap();
    let kept = serde_json::to_value(store.starts::<Value>().unwrap()).unwrap();
    assert_eq!(kept["installer"]["whole"], true);
    // What is on this PC now is only the small part, and new startup files change nothing about the stick.
    whole.whole.set(false);
    whole.get_macos().unwrap();
    whole.page();
    whole.plug(7);
    let id = whole.page().list[0].id.clone();
    let place = whole.bench.place().unwrap();
    let offers = place.desk.look(&id).unwrap().offers;
    assert!(offers.contains(&How::Update), "{offers:?}");
    let done = work(&place, &whole.system, Order { id: &id, how: How::Update, saved: false, typed: "" }, &|_| (), &Default::default(), &|| true).unwrap();
    assert!(done.whole);
    assert_eq!(serde_json::to_value(store.starts::<Value>().unwrap()).unwrap()["installer"]["whole"], true);

    // The other way is chosen again: the page asks for a stick for that one.
    whole.whole.set(false);
    whole.get_macos().unwrap();
    whole.page();
    assert!(whole.bench.place().unwrap().macos.whole.is_none());
}

#[test]
fn only_the_files_for_this_pc_version_and_drive_count() {
    let mut whole = Whole::new();
    let (_, _, drive) = whole.of();
    let other = whole.pc.detection.profile.drives[1].key.as_str().to_owned();
    let kind = |whole: &Whole, release, drive: &str| whole.system.ready(&whole.pc, release, drive).err().map(|failure| failure.kind);
    assert_eq!(kind(&whole, RELEASE, &drive), None);
    for (release, drive) in [(RELEASE, other.as_str()), (RELEASE, "no such drive"), (Release::Sonoma, &drive)] {
        assert_eq!(kind(&whole, release, drive), Some(FailureKind::NoFiles), "{release:?} {drive}");
    }
    // A saved report can come from another PC of the same kind.
    whole.pc.opened = true;
    assert_eq!(kind(&whole, RELEASE, &drive), Some(FailureKind::NoFiles));
    whole.pc.opened = false;
    write_file(&whole.system.folders.builds.join("2026-12-22-141500-1a2b3c4d/EFI/OC/config.plist"), "changed");
    assert_eq!(kind(&whole, RELEASE, &drive), Some(FailureKind::NoFiles));
}

/// They are whole, but the page on the stick would not be the guide.
#[test]
fn files_of_an_older_hackbook_have_to_be_made_again() {
    let whole = Whole::new();
    whole.lay_down_a_build("<!doctype html>The USB stick is still missing");
    whole.bench.agreed.store(true, Ordering::SeqCst);
    whole.get_macos().unwrap();
    let problem = whole.page().problem.unwrap();
    assert_eq!((problem.kind, problem.title.as_str()), (FailureKind::NoFiles, "Make the startup files again"));
}

#[test]
fn a_page_that_was_closed_forgets_its_sticks() {
    let whole = Whole::new();
    let id = whole.with_stick("");
    let old = whole.bench.place().unwrap();
    whole.bench.close();
    assert!(whole.bench.place().is_none());
    // Opened again, the same stick has to be plugged in once more, and its old number is gone.
    let row = whole.page().list.remove(0);
    assert!(row.state == RowState::Replug && row.id != id);
    assert!(!Arc::ptr_eq(&old, &whole.bench.place().unwrap()));
    // So does another drive, whose files are not there.
    let of = (0, RELEASE, whole.pc.detection.profile.drives[1].key.as_str().to_owned());
    assert_eq!(whole.bench.page(&whole.system, &whole.pc, of.clone(), false).problem.unwrap().kind, FailureKind::NoFiles);
    assert!(whole.bench.place().is_none());
    // While a stick is made there is no second desk.
    let page = whole.bench.page(&whole.system, &whole.pc, of, true);
    assert!(page.list.is_empty() && page.problem.is_some() && whole.bench.place().is_none());
}

#[test]
fn a_drive_service_that_went_away_is_asked_again_later() {
    let whole = Whole::new();
    let id = whole.with_stick("");
    fs::remove_file(whole.root.join("sticks.json")).unwrap();
    let problem = whole.page().problem.unwrap();
    assert!(problem.kind == FailureKind::ByHand && problem.by_hand.len() == 4);
    whole.plug(2);
    let page = whole.page();
    assert!(page.problem.is_none() && page.list[0].state == RowState::Replug && page.list[0].id != id);
}

#[test]
fn a_made_up_pc_never_reaches_the_real_drives() {
    let mut whole = Whole::new();
    whole.system.sticks = None;
    assert_eq!(whole.system.drives().err().map(|failure| failure.kind), Some(FailureKind::ByHand));
}

#[test]
fn a_failed_try_does_not_ask_to_plug_the_stick_in_again() {
    let whole = Whole::new();
    let id = whole.with_stick(", \"fault\": \"busy\"");
    whole.bench.place().unwrap().desk.look(&id).unwrap();
    assert_eq!(whole.write(&id, "ERASE").unwrap_err().stick, Some(StickState::NothingChanged));
    let row = whole.page().list.remove(0);
    assert_eq!((row.id, row.state), (id, RowState::Ready));
}

/// An update was cut short. After the repair the stick can have the old files or the new ones, and only with the new ones
/// it is the installer that the next start of Hackbook asks about.
#[test]
fn a_repair_is_remembered_only_with_the_new_files() {
    let whole = Whole::new();
    let id = whole.with_stick("");
    whole.bench.place().unwrap().desk.look(&id).unwrap();
    whole.write(&id, "ERASE").unwrap();
    let marker = whole.root.join("stick/hackbook-usb.json");
    let complete: Value = serde_json::from_slice(&fs::read(&marker).unwrap()).unwrap();
    let installer = || serde_json::to_value(IdentityStore::open(&whole.system.folders.identities).unwrap().starts::<Value>().unwrap()).unwrap()["installer"].clone();
    let remembered = installer();
    assert!(remembered.is_object());

    for (number, new) in [(3, false), (5, true)] {
        let mut half = complete.clone();
        half["state"] = "updating".into();
        half["update"] = json!({ "before": "00".repeat(32), "after": "00".repeat(32), "buildId": "another one", "appVersion": "1" });
        if new {
            // The update to the files of this job.
            half["buildId"] = "another one".into();
            half["update"]["after"] = complete["efiHash"].clone();
            half["update"]["buildId"] = complete["buildId"].clone();
        } else {
            half["update"]["before"] = complete["efiHash"].clone();
            half["buildId"] = "an old one".into();
        }
        fs::write(&marker, half.to_string()).unwrap();
        whole.plug(number);
        whole.page();
        let id = whole.page().list[0].id.clone();
        let place = whole.bench.place().unwrap();
        assert_eq!(place.desk.look(&id).unwrap().offers[0], How::Repair);
        let order = Order { id: &id, how: How::Repair, saved: false, typed: "" };
        let done = work(&place, &whole.system, order, &|_| (), &Default::default(), &|| true).unwrap();
        if new {
            assert!(done.older.is_none() && installer().is_object() && matches!(ending(Ok(done)), JobEvent::Finished(_)));
            continue;
        }
        assert_eq!(installer(), remembered, "nothing was changed for the next start");
        let JobEvent::Failed(why) = ending(Ok(done)) else { panic!("it went on to the guide") };
        assert_eq!((why.title.as_str(), why.stick), ("Your USB stick is as before", Some(StickState::NothingChanged)));
        assert!(why.body.contains("choose it again") && !why.body.contains("guide"), "{}", why.body);
    }
}

#[test]
fn a_run_that_ended_in_the_middle_is_told_at_the_next_start() {
    let whole = Whole::new();
    let folder = &whole.system.folders.temporary;
    let id = whole.with_stick("");
    whole.bench.place().unwrap().desk.look(&id).unwrap();
    let place = whole.bench.place().unwrap();
    let seen = AtomicBool::new(false);
    let order = Order { id: &id, how: How::Erase, saved: true, typed: "ERASE" };
    let show = |now: hackbook_core::make::Now| {
        // The note is written before the first change.
        if now.title == "Erasing the stick" {
            assert!(folder.join("stick-not-finished").exists());
            seen.store(true, Ordering::SeqCst);
        }
    };
    work(&place, &whole.system, order, &show, &Default::default(), &|| true).unwrap();
    assert!(seen.load(Ordering::SeqCst) && !folder.join("stick-not-finished").exists());
    // A crash leaves it.
    write_file(&folder.join("stick-not-finished"), "");
    assert!(StickNote::left(folder) && !StickNote::left(folder));
}

#[test]
fn a_stick_that_failed_after_the_window_was_gone_is_told_later() {
    for (heard, left) in [(true, false), (false, true)] {
        let whole = Whole::new();
        let id = whole.with_stick(", \"fault\": \"write\"");
        let place = whole.bench.place().unwrap();
        place.desk.look(&id).unwrap();
        let order = Order { id: &id, how: How::Erase, saved: true, typed: "ERASE" };
        let failure = work(&place, &whole.system, order, &|_| (), &Default::default(), &|| heard).unwrap_err();
        assert_eq!(failure.stick, Some(StickState::PartlyWritten));
        assert_eq!(StickNote::left(&whole.system.folders.temporary), left);
    }
}

#[test]
fn no_other_job_starts_while_a_stick_is_made() {
    let jobs = Jobs::default();
    let (events, heard) = page();
    let talk = jobs.start_stick(Default::default(), JobEvent::tasks(&["a"]), events).unwrap();
    assert!(jobs.makes_stick());
    let cancel = Cancel::new();
    assert!(jobs.start(Running::Macos(cancel.clone())).is_err());
    assert!(jobs.play(job::write(), page().0).is_err());
    assert!(jobs.start_stick(Default::default(), JobEvent::tasks(&["b"]), page().0).is_err());
    // The page is drawn again: the job goes on, and the new page hears all it needs.
    jobs.end();
    assert!(jobs.makes_stick());
    let (events, new) = page();
    assert!(jobs.watch(events));
    talk.end(failed());
    assert_eq!((kinds(&heard), kinds(&new)), (vec!["tasks".to_owned()], vec!["tasks".to_owned(), "failed".to_owned()]));
    // Also a page that comes after the end learns how it ended.
    let (events, late) = page();
    assert!(jobs.watch(events) && kinds(&late) == ["tasks", "failed"]);
    assert!(!jobs.makes_stick() && jobs.start(Running::Macos(cancel)).is_ok());
    assert!(!Jobs::default().watch(page().0));
}

#[test]
fn a_stick_that_is_stopped_still_says_how_it_ended() {
    let jobs = Jobs::default();
    let stop = hackbook_usb::Stop::default();
    let (events, heard) = page();
    let talk = jobs.start_stick(stop, JobEvent::tasks(&["a"]), events).unwrap();
    assert!(jobs.stop() && jobs.makes_stick(), "it runs until it has reached a safe end");
    talk.end(failed());
    assert_eq!(kinds(&heard), ["tasks", "failed"]);
    // A download just ends.
    let cancel = Cancel::new();
    let mine = jobs.start(Running::Macos(cancel.clone())).unwrap();
    assert!(jobs.stop() && cancel.is_cancelled() && !mine.is_mine());
}

#[test]
fn a_fault_in_the_job_is_told_and_blocks_nothing() {
    let jobs = Jobs::default();
    let (events, heard) = page();
    let talk = jobs.start_stick(Default::default(), JobEvent::tasks(&["a"]), events).unwrap();
    drop(talk);
    assert!(!jobs.makes_stick() && kinds(&heard) == ["tasks", "failed"]);
}

#[test]
fn the_program_ends_only_after_the_stick() {
    let jobs = Arc::new(Jobs::default());
    let talk = jobs.start_stick(Default::default(), JobEvent::tasks(&["a"]), page().0).unwrap();
    let begin = Instant::now();
    assert!(talk.is_heard());
    let work = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        assert!(!talk.is_heard());
        talk.end(failed());
    });
    jobs.wind_down();
    assert!(begin.elapsed() >= Duration::from_millis(300) && !jobs.makes_stick());
    work.join().unwrap();
}

#[test]
fn a_made_up_stick_never_has_the_number_of_a_real_one() {
    assert!(sample::sticks().iter().all(|stick| stick.id.parse::<usize>().is_err() && made_up(&stick.id).is_some()));
    assert!(made_up("1").is_none() && made_up("").is_none());
}

#[test]
fn the_ends_of_the_jobs_come_as_data() {
    let end = |finished| serde_json::to_value(JobEvent::Finished(finished)).unwrap();
    let note = Question { title: "c".into(), body: "d".into() };
    assert_eq!(
        end(Finished::Macos(GotMacos { title: "a".into(), body: "b".into(), note: Some(note.clone()) })),
        json!({ "kind": "finished", "data": { "title": "a", "body": "b", "note": { "title": "c", "body": "d" } } })
    );
    assert_eq!(
        end(Finished::Stick(stick::Done { title: "a".into(), body: "b".into(), notes: vec![note], released: true, whole: false, older: None })),
        json!({ "kind": "finished", "data": { "title": "a", "body": "b", "notes": [{ "title": "c", "body": "d" }], "released": true, "whole": false } })
    );
    let failure = stick::failure(hackbook_usb::Problem::NoService.into());
    let data = serde_json::to_value(JobEvent::Failed(failure)).unwrap();
    assert_eq!((&data["data"]["kind"], &data["data"]["stick"], &data["data"]["stopped"]), (&json!("by_hand"), &json!("nothingChanged"), &json!(false)));
    assert_eq!(data["data"]["by_hand"].as_array().unwrap().len(), 4);
}
