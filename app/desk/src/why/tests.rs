use super::words::{explain, About, Kind};
use super::*;
use crate::logs::{Name, Unread};
use hackbook_startlog::{diagnose, Crash, FileKind, Log, Sure};

const BEGIN: &str = "00:000 00:000 OC: Starting OpenCore...\n00:010 00:010 OC: Loaded configuration of 39184 bytes\n00:012 00:002 OC: OpenCore DBG-108-2025-12-01 is loading in Optional mode (0/0)...\n";
const MISSING: &str = "00:060 00:046 OC: Driver HfsPlus.efi at 1 cannot be found!\n";
const MENU: &str = "00:100 00:040 OCB: Showing menu...\n";
const MACOS: &str = "05:000 04:900 OCB: Should boot from 1. Install macOS Sequoia (T:2|F:0|G:0|E:1|DEF:0)\n05:500 00:500 AAPL: #[EB|LOG:INIT] 2026-12-23T10:15:05\n07:000 01:500 OC: Prelinked status - Success\n08:000 01:000 AAPL: [EB|#LOG:EXITBS:START] 2026-12-23T10:15:08\n";
const ABOUT: About<'static> = About { name: "SanDisk Ultra", key: Some("F8") };

fn name(file: &str, kind: FileKind) -> Name {
    Name { file: file.into(), kind, time: "2026-12-23 14:32:05".into() }
}

fn starts(log: Option<&str>, crash: Option<&str>) -> Starts {
    let read = log.map(|text| Log::read(text.as_bytes(), &[]).unwrap());
    let report = crash.map(|text| Crash::read(text.as_bytes(), &[]).unwrap());
    let (log, crash) = (log.map(|_| name("one.txt", FileKind::Start)), crash.map(|_| name("two.txt", FileKind::Crash)));
    Starts {
        another_system: read.as_ref().is_some_and(Log::another_system), unread: None,
        folder: PathBuf::new(), files: log.iter().chain(&crash).cloned().collect(), log, opencore: None, chosen: read.as_ref().and_then(|log| log.chosen.clone()), crash, crash_reason: None, older_crash: None, later_start: None,
        diagnosis: diagnose(read.as_ref(), report.as_ref()), lines: Vec::new(), crash_lines: Vec::new(),
    }
}

fn files() -> Files {
    Files { open: true, can_change: true, logs: Some(StartLogs::Full), tries: vec!["otherMemorySettings", "flipVirtualMap", "pciAddresses"], ..Files::default() }
}

fn finding(id: &str, level: Level, get: &[&str], fix: Option<&'static str>) -> Finding {
    Finding { id: id.into(), level, title: format!("Title of {id}"), text: "Text.".into(), fix, get: get.iter().map(|&file| file.to_owned()).collect(), open: Vec::new() }
}

fn tried(change: &str, seen: Option<&str>, stage: Option<Stage>, all: &[&str]) -> Tried {
    Tried { place: String::new(), seen: seen.map(str::to_owned).into_iter().collect(), stage, change: change.into(), all: all.iter().map(|&id| id.to_owned()).collect(), saw: None, was: None, helped: None }
}

#[test]
fn a_missing_file_has_a_repair_that_gets_it() {
    let files = Files { findings: vec![finding("missing:Drivers:HfsPlus.efi", Level::Problem, &["HfsPlus.efi"], None)], ..files() };
    let (why, work) = explain(&starts(Some(&[BEGIN, MISSING, MENU].concat()), None), &files, None, &ABOUT);
    assert_eq!((why.kind, why.sure, why.title.as_str()), (Kind::Reason, Some(Sure::Certain), "A file is missing on the drive"));
    assert!(why.text.contains("HfsPlus.efi") && why.repair.as_ref().is_some_and(|repair| repair.get) && why.tries.is_empty());
    assert_eq!((why.way.reached, why.way.here, why.log), (3, Some("It stopped here"), true));
    assert_eq!(work, Some(Work::Get(vec!["HfsPlus.efi".into()])));
    // On a drive that can't be changed there is no button for it.
    let (locked, work) = explain(&starts(Some(&[BEGIN, MISSING, MENU].concat()), None), &Files { can_change: false, ..files }, None, &ABOUT);
    assert!(locked.repair.is_none() && work.is_none() && locked.title == why.title);
}

#[test]
fn without_a_reason_there_are_tries_in_order() {
    let log = [BEGIN, MENU, MACOS].concat();
    let (why, work) = explain(&starts(Some(&log), None), &files(), None, &ABOUT);
    assert_eq!((why.kind, why.sure, why.way.reached, work), (Kind::Tries, Some(Sure::Possible), 5, None));
    assert_eq!(why.tries.iter().map(|one| one.id).collect::<Vec<_>>(), ["otherMemorySettings", "flipVirtualMap", "pciAddresses"]);
    assert!(why.question && why.tries[0].title == "Other startup settings" && why.tries[1].title == "One more startup setting" && why.tries[2].text.contains("Above 4G"));

    // The first try is not offered again. The log can't say if it helped, so the person has to.
    let last = tried("otherMemorySettings", Some("zero.txt"), Some(Stage::HandedOver), &["otherMemorySettings"]);
    let (next, _) = explain(&starts(Some(&log), None), &files(), Some(&last), &ABOUT);
    assert_eq!(next.tries.iter().map(|one| one.id).collect::<Vec<_>>(), ["flipVirtualMap", "pciAddresses"]);
    assert!(next.ask && !next.in_vain && next.compared.is_some_and(|text| text.contains("screen")));

    // It stopped where the log can still see it: then the try was in vain.
    let short = [BEGIN, MENU, MACOS.split("08:000").next().unwrap()].concat();
    let last = tried("otherMemorySettings", Some("zero.txt"), diagnose(Some(&Log::read(short.as_bytes(), &[]).unwrap()), None).stage, &["otherMemorySettings"]);
    let (vain, _) = explain(&starts(Some(&short), None), &files(), Some(&last), &ABOUT);
    assert!(!vain.ask && vain.in_vain && vain.compared.is_some(), "{vain:?}");

    // Nothing is left to try, and nothing is promised.
    let all = tried("pciAddresses", Some("zero.txt"), Some(Stage::HandedOver), &["otherMemorySettings", "flipVirtualMap", "pciAddresses"]);
    let (end, _) = explain(&starts(Some(&log), None), &files(), Some(&all), &ABOUT);
    assert!(end.ask && end.question && end.tries.is_empty() && end.text.contains("screen") && end.compared.is_some_and(|text| !text.contains("takes its place")));
    let helped = tried("flipVirtualMap", Some("zero.txt"), Some(Stage::Menu), &[]);
    assert!(explain(&starts(Some(&log), None), &files(), Some(&helped), &ABOUT).0.compared.is_some_and(|text| text.contains("further")));
}

#[test]
fn no_log_means_no_start_only_if_logs_are_on() {
    let (why, _) = explain(&starts(None, None), &files(), None, &ABOUT);
    assert_eq!((why.kind, why.way.reached, why.way.here, why.steps.len(), why.log), (Kind::NotStarted, 0, Some("It never started"), 3, false));
    assert!(why.steps[0].detail.contains("Tap F8") && why.status == "The files on the drive are in order." && why.restart.is_some());
    // A mistake that always stops the start explains it better.
    let broken = Files { findings: vec![finding("vault", Level::Stop, &[], Some("Fix"))], ..files() };
    let (why, work) = explain(&starts(None, None), &broken, None, &ABOUT);
    assert_eq!((why.kind, why.sure, work), (Kind::Reason, Some(Sure::Likely), Some(Work::Fix("vault".into()))));
    // With the log off nobody knows, so the log comes first.
    let (why, work) = explain(&starts(None, None), &Files { logs: Some(StartLogs::Off), ..files() }, None, &ABOUT);
    assert!(why.kind == Kind::Reason && why.repair.is_some_and(|repair| repair.title.contains("log")) && work == Some(Work::Logs));
    let (why, work) = explain(&starts(None, None), &Files::default(), None, &ABOUT);
    assert!(why.make_again && why.repair.is_none() && work.is_none());
}

#[test]
fn after_a_change_the_old_log_is_not_explained_again() {
    let log = [BEGIN, MENU, MACOS].concat();
    let same = tried(REPAIR, Some("one.txt"), Some(Stage::HandedOver), &[]);
    let (why, work) = explain(&starts(Some(&log), None), &files(), Some(&same), &ABOUT);
    assert!(why.kind == Kind::NotStarted && why.title.contains("no new start") && work.is_none() && why.tries.is_empty());
}

#[test]
fn a_crash_is_explained_by_its_report() {
    let log = [BEGIN, MENU, MACOS].concat();
    let (why, work) = explain(&starts(Some(&log), Some("panic(cpu 2 caller 0xffffff8012345678): \"Invalid frame pointer\"@/x/y.c:12\n")), &files(), None, &ABOUT);
    assert_eq!((why.kind, why.way.reached, work), (Kind::Tries, 5, None));
    assert!(why.sure != Some(Sure::Possible) && !why.tries.is_empty());
    let (alone, _) = explain(&starts(None, Some("panic(cpu 2 caller 0x1): \"Something new\"@/x/y.c:12\n")), &files(), None, &ABOUT);
    assert!(alone.way.reached == 5 && alone.log && alone.kind != Kind::NotStarted, "{alone:?}");
}

/// The list of everything that was loaded names Apple's driver for the processor on many PCs.
#[test]
fn a_driver_that_only_was_loaded_is_not_blamed() {
    let report = "panic(cpu 0 caller 0x1): \"Kernel trap\"\nKernel Extensions in backtrace:\n  as.vit9696.WhateverGreen(1.6.7)[x]@0x1\nloaded kexts:\ncom.apple.driver.AppleIntelCPUPowerManagementClient\t222.0.0\n";
    let (why, work) = explain(&starts(Some(&[BEGIN, MENU, MACOS].concat()), Some(report)), &files(), None, &ABOUT);
    assert_eq!((why.title.as_str(), work, why.repair), ("A driver that was added has crashed", None, None));
}

/// The drive has lost its connection. No driver and no change is to blame for that.
#[test]
fn a_log_that_ends_at_once_is_about_the_drive() {
    let short = [BEGIN, "00:065 00:053 OCCPU: MP services Pkg 1 Cores 4 Threads 8 - Success\n"].concat();
    let last = tried("flipVirtualMap", Some("zero.txt"), Some(Stage::HandedOver), &["flipVirtualMap"]);
    for tried in [None, Some(&last)] {
        let (why, work) = explain(&starts(Some(&short), None), &files(), tried, &ABOUT);
        assert_eq!((why.kind, why.sure, why.title.as_str(), work), (Kind::Reason, Some(Sure::Likely), "The drive may have lost its connection", None));
        assert!(["cable", "USB socket", "hub", "another drive"].iter().all(|word| why.text.contains(word)) && !why.text.contains("driver"), "{}", why.text);
        assert!(why.compared.is_none() && !why.in_vain && why.tries.is_empty() && why.way.reached == 2);
    }
}

#[test]
fn a_start_of_windows_is_no_failed_start_of_macos() {
    let log = [BEGIN, MENU, "05:000 04:900 OCB: Should boot from 1. Windows (T:32|F:0|G:0|E:0|DEF:0)\n"].concat();
    let last = tried("flipVirtualMap", Some("zero.txt"), Some(Stage::HandedOver), &["flipVirtualMap"]);
    for tried in [None, Some(&last)] {
        let (why, work) = explain(&starts(Some(&log), None), &files(), tried, &ABOUT);
        assert!(why.title.contains("not chosen") && why.text.starts_with("Windows was chosen") && !why.text.contains("damaged"), "{why:?}");
        assert!(why.compared.is_none() && work.is_none() && why.way.here == Some("Something else was chosen"));
    }
}

#[test]
fn an_empty_log_is_not_called_missing() {
    let unread = |empty| Starts { unread: Some(Unread { name: name("one.txt", FileKind::Start), empty }), ..starts(None, None) };
    let last = tried(REPAIR, Some("zero.txt"), Some(Stage::Menu), &[]);
    for tried in [None, Some(&last)] {
        let (why, work) = explain(&unread(true), &files(), tried, &ABOUT);
        assert_eq!((why.kind, why.title.as_str(), why.compared, work), (Kind::Reason, "The log of the start is empty", None, None));
        assert!(why.text.contains("USB socket") && why.time.is_some() && !why.log && why.way.reached == 1);
    }
    assert!(explain(&unread(false), &files(), None, &ABOUT).0.title.contains("can't be read"));
    // A mistake in the files is the likelier reason, but OpenCore began all the same.
    let broken = Files { findings: vec![finding("vault", Level::Stop, &[], Some("Fix"))], ..files() };
    let (why, work) = explain(&unread(true), &broken, None, &ABOUT);
    assert_eq!((why.title.as_str(), why.way.reached, why.way.here), ("Title of vault", 1, Some("Nothing is known after that")));
    assert!(work.is_some());
    // It was there before the change already.
    let same = tried(REPAIR, Some("one.txt"), None, &[]);
    assert!(explain(&unread(true), &files(), Some(&same), &ABOUT).0.title.contains("no new start"));
}

#[test]
fn a_repair_is_only_offered_if_it_changes_something() {
    let log = [BEGIN, MENU, MACOS].concat();
    let report = "panic(cpu 0 caller 0x1): \"max_cpus_from_firmware not yet initialized\"@/x/y.c:12\n";
    let (why, work) = explain(&starts(Some(&log), Some(report)), &files(), None, &ABOUT);
    assert!(work.is_some() && why.text.contains("One setting"));
    let (why, work) = explain(&starts(Some(&log), Some(report)), &Files { settled: words::BY_SETTING.to_vec(), ..files() }, None, &ABOUT);
    assert!(work.is_none() && why.repair.is_none() && !why.text.contains("One setting"), "{why:?}");
    // What the log did not know before can't be compared.
    let (why, _) = explain(&starts(Some(&log), None), &files(), Some(&tried(REPAIR, Some("zero.txt"), Some(Stage::Unknown), &[])), &ABOUT);
    assert_eq!(why.compared, None);
}

#[test]
fn clocks_get_one_more_driver() {
    let log = [BEGIN, "00:002 00:001 OCCPU: TSC Adjust 18446744073533302235\n", MENU, MACOS].concat();
    let (why, work) = explain(&starts(Some(&log), None), &files(), None, &ABOUT);
    assert!(why.repair.as_ref().is_some_and(|repair| repair.get) && why.text.contains("One more driver"), "{why:?}");
    assert!(matches!(work, Some(Work::Get(files)) if files == ["CpuTscSync.kext"]));
    let (why, work) = explain(&starts(Some(&log), None), &Files { has_clock_driver: true, ..files() }, None, &ABOUT);
    assert!(work.is_none() && !why.text.contains("One more driver"), "{why:?}");
}

/// Hackbook 1.4.0 gave Apple's usual driver also to processors that stop at it.
#[test]
fn a_stop_at_apples_driver_gets_the_other_one() {
    let log = [BEGIN, "00:070 00:010 OC: Driver HfsPlus.efi at 1 () is being loaded...\n"].concat();
    let (why, work) = explain(&starts(Some(&log), None), &files(), None, &ABOUT);
    assert!(why.sure == Some(Sure::Possible) && why.text.contains("HfsPlus.efi") && why.repair.as_ref().is_some_and(|repair| repair.get), "{why:?}");
    assert_eq!(work, Some(Work::Get(vec!["HfsPlusLegacy.efi".into()])));
}

#[test]
#[cfg(unix)]
fn a_copy_in_a_folder_does_not_say_where_macos_starts() {
    assert!(is_top(Path::new("/")) && is_top(Path::new("/dev")));
    assert!(!is_top(&std::env::temp_dir().join("copy of a stick")) && !is_top(Path::new(env!("CARGO_MANIFEST_DIR"))));
}

#[test]
fn a_drive_inside_the_pc_gets_no_false_promise() {
    let place = |outside| Place { id: String::new(), name: "Disk".into(), detail: "", outside, inside: false };
    assert!(place(true).promise().contains("inside this PC are not touched") && !place(false).promise().contains("inside this PC"));
}

#[test]
fn every_log_gets_a_title_and_a_text() {
    let parts = [BEGIN, MISSING, MENU, MACOS, "00:002 00:001 OC: Failed to parse configuration!\n", "05:100 00:100 OCB: Apple Secure Boot prohibits this boot entry, enforcing!\n", "05:200 00:100 OCABC: Incompatible OpenRuntime r12, require r13\n"];
    for bits in 1..1_u32 << parts.len() {
        let log: String = parts.iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1).map(|(_, part)| *part).collect();
        for files in [files(), Files::default(), Files { logs: Some(StartLogs::Off), ..files() }] {
            let (why, work) = explain(&starts(Some(&log), None), &files, None, &ABOUT);
            assert!(!why.title.is_empty() && !why.text.is_empty() && why.repair.is_some() == work.is_some(), "{log}\n{why:?}");
            assert!(![&why.title, &why.text].iter().any(|text| text.contains('\u{2014}') || text.contains("Misc/")), "{why:?}");
            assert!(why.way.reached < why.way.stages.len() && (why.kind != Kind::Tries || !why.tries.is_empty() || why.question || why.sure != Some(Sure::Possible)), "{why:?}");
        }
    }
}

#[test]
fn only_one_drive_outside_the_pc_is_chosen_by_itself() {
    let place = |id: &str, outside| Place { id: id.into(), name: id.into(), detail: "", outside, inside: false };
    assert_eq!(found(vec![place("in", false), place("a", true)]).one.as_deref(), Some("a"));
    assert_eq!(found(vec![place("in", false), place("a", true)]).drives[0].id, "a");
    assert_eq!(found(vec![place("a", true), place("b", true)]).one, None);
    assert_eq!(found(vec![place("in", false)]).one, None);
    assert_eq!(found(Vec::new()), Found { drives: Vec::new(), one: None });
}

#[test]
fn the_note_about_a_drive_has_no_path_and_can_be_read_back() {
    let folder = std::env::temp_dir().join(format!("hackbook-why-{}", std::process::id()));
    let installer = Installer { build: "0123".into(), release: Release::Sequoia, pc: "Home PC".into(), drive: "SanDisk Ultra".into(), size: "32 GB".into(), key: None, laptop: true, made_at: 5, runs: false, whole: false };
    let memory = Memory { installer: Some(installer), tried: Some(tried("flipVirtualMap", None, Some(Stage::Menu), &["flipVirtualMap"])), said: Some(Said { place: "01".into(), sight: Some(Sight { seen: Seen::Root, line: String::new() }), vain: vec!["usbSocket".into()], done: vec!["above4g".into()], seen: vec!["a.txt".into()] }) };
    let store = IdentityStore::open(&folder).unwrap();
    assert_eq!(store.starts::<Memory>(), None);
    store.remember_starts(&memory).unwrap();
    assert_eq!(IdentityStore::open(&folder).unwrap().starts::<Memory>(), Some(memory));
    assert!(mark(Path::new("/run/media/me/STICK")).len() == 16);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The two changes for Arrow Lake, in files that are there already, and back again.
#[test]
fn the_tries_for_arrow_lake_can_be_taken_back() {
    let folder = std::env::temp_dir().join(format!("hackbook-why-tries-{}", std::process::id()));
    let off = "<key>Kernel</key><dict><key>Quirks</key><dict><key>ProvideCurrentCpuInfo</key><true/></dict></dict>";
    let config = format!("<plist version=\"1.0\"><dict><key>ACPI</key><dict><key>Delete</key><array/></dict>{off}</dict></plist>");
    std::fs::create_dir_all(folder.join("EFI/OC")).unwrap();
    std::fs::write(folder.join("EFI/OC/OpenCore.efi"), "MZ").unwrap();
    std::fs::write(folder.join("EFI/OC/config.plist"), &config).unwrap();
    let desk = Desk::default();
    desk.open_used(&folder, "Drive", "", true).unwrap();
    let info = || desk.is_on("Kernel/Quirks/ProvideCurrentCpuInfo").unwrap();
    let change = |id: &str, back: bool| set(&desk, &settings_of(&desk, id, back)).unwrap();
    assert!(info() && !hides_table(&desk));
    change("noProcessorInfo", false);
    change("noIsolationTable", false);
    assert!(!info() && hides_table(&desk));
    let hidden = desk.way_to(&format!("ACPI/Delete/{HIDDEN_TABLE}")).unwrap();
    let page = desk.see(|editor| editor.page(&hidden, false)).unwrap();
    let rows: Vec<_> = page.groups.iter().flat_map(|group| &group.rows).map(|row| format!("{} {}", row.key, if let hackbook_efi::Control::Data { text } = &row.control { text } else { "" })).collect();
    assert!(rows.iter().any(|row| row.starts_with("TableSignature") && row.contains("44 4D 41 52")), "{rows:?}");
    change("noProcessorInfo", true);
    change("noIsolationTable", true);
    assert!(info() && !hides_table(&desk));
    std::fs::remove_dir_all(folder).unwrap();
}

// ---------------------------------------------------------------- what the screen showed last

/// A drive as after [`Visit::why`], with the end of a log that has no reason.
fn here(files: Files, laptop: Option<bool>) -> Here {
    let log = Log::read([BEGIN, MENU, MACOS].concat().as_bytes(), &[]).unwrap();
    let place = Place { id: "01".into(), name: "SanDisk Ultra".into(), detail: "", outside: true, inside: false };
    let facts = Facts { laptop, ..files.facts(&place, Some("Install macOS Sequoia"), None, &[]) };
    let screen = Screen { open: true, diagnosis: Some(diagnose(Some(&log), None)), files, facts, key: Some("F11".into()), stick: true, ..Screen::default() };
    Here { screen, stage: Some(Stage::HandedOver), ..Here::at(Path::new("/nonexistent"), place) }
}

fn with_text() -> Files {
    Files { text: true, ..files() }
}

fn see(here: &mut Here, seen: Seen, line: &str) -> Answer {
    here.screen.sight = Some(Sight { seen, line: line.into() });
    here.answer().unwrap()
}

fn id(answer: &Answer) -> Option<&'static str> {
    answer.card.as_ref().map(|card| card.id)
}

/// The words of the design, for a change by Hackbook and one by hand.
#[test]
fn an_answer_says_what_is_next() {
    let mut here = here(with_text(), Some(false));
    let files = see(&mut here, Seen::Exitbs, "LOG:EXITBS:START");
    assert_eq!((files.title.as_str(), id(&files)), ("macOS stopped while it took over", Some("otherMemorySettings")));
    assert!(files.text.contains("don't fit this PC yet") && files.restart.is_none() && files.again.is_none() && here.screen.offer == Some("otherMemorySettings"));
    assert_eq!(files.next.iter().map(|next| next.glyph).collect::<Vec<_>>(), [None, Some("ran"), Some("halted")]);
    assert!(files.next[0].step.detail.starts_with("Tap F11 when the screen goes dark, and choose SanDisk Ultra."));

    let hand = see(&mut here, Seen::Root, "");
    assert_eq!((hand.title.as_str(), id(&hand)), ("macOS can't see the USB stick", Some("usbSocket")));
    assert_eq!(hand.text, "Nothing is broken, and your files are as before. Most often the USB socket is the reason.");
    assert!(hand.card.unwrap().act.is_none() && hand.restart.is_some() && here.screen.offer.is_none());
    here.screen.vain.push("usbSocket".into());
    let next = see(&mut here, Seen::Root, "");
    assert_eq!((id(&next), next.text.as_str(), next.tried.clone()), (Some("xhciHandoff"), "Nothing is broken, and your files are as before.", vec!["Another USB socket"]));
    assert_eq!(next.again.as_deref(), Some("Another USB socket did not help. So here is the next change."));
    here.screen.vain.push("xhciHandoff".into());
    let end = see(&mut here, Seen::Root, "");
    assert!(end.card.is_none() && end.next.is_empty() && end.text.contains("no other change") && !end.again.unwrap().contains("next change"));
    // Another picture has nothing to do with the sockets.
    assert_eq!(see(&mut here, Seen::Exitbs, "").again, None);
    // Hackbook does not call every drive a stick.
    here.screen.stick = false;
    here.screen.vain.clear();
    assert!(see(&mut here, Seen::Circle, "").title.ends_with("see the drive"));
}

/// The stick can be in a socket that the person has turned off, so the usual advice could lead to another one of those.
#[test]
fn ports_that_the_person_chose_are_named() {
    let files = Files { usb_by_hand: true, ..with_text() };
    let mut here = here(files, Some(false));
    let first = see(&mut here, Seen::Root, "");
    assert_eq!((id(&first), first.card.unwrap().text.as_str()), (Some("usbSocket"), "You chose the USB ports yourself. Use a socket that you left on."));
    here.screen.vain.push("usbSocket".into());
    let next = see(&mut here, Seen::Root, "");
    assert_eq!((id(&next), next.card.as_ref().unwrap().title.as_str()), (Some("automaticUsb"), "Use the automatic USB map"));
    assert!(next.next[0].step.detail.contains("Use Automatic") && next.next.iter().any(|next| next.ask) && here.screen.offer.is_none());
    here.screen.vain.push("automaticUsb".into());
    let last = see(&mut here, Seen::Root, "");
    assert_eq!((id(&last), last.again.as_deref()), (Some("xhciHandoff"), Some("The automatic USB map did not help. So here is the next change.")));
}

/// Only the key in our own map counts.
#[test]
fn the_map_on_the_drive_says_who_chose() {
    let folder = std::env::temp_dir().join(format!("hackbook-by-hand-{}", std::process::id()));
    let info = folder.join(hackbook_kexts::USB_MAP_INFO);
    std::fs::create_dir_all(info.parent().unwrap()).unwrap();
    assert!(!usb_by_hand(&folder));
    let list = |inside: &str| format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>CFBundleName</key><string>HackbookUSB</string>{inside}</dict></plist>");
    std::fs::write(&info, list("")).unwrap();
    assert!(!usb_by_hand(&folder));
    std::fs::write(&info, list("<key>HackbookPortsByHand</key><true/>")).unwrap();
    assert!(usb_by_hand(&folder));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// These two can keep Windows from starting, and Hackbook is in Windows. So the way back stands on both pages.
#[test]
fn a_bios_setting_that_can_stop_windows_has_its_way_back() {
    let mut here = here(with_text(), Some(false));
    here.screen.vain = vec!["above4g".into()];
    let again = |answer: &Answer| answer.next.last().unwrap().step.detail.clone();
    let csm = see(&mut here, Seen::Stopped, "PCI Start Configuration");
    assert_eq!(id(&csm), Some("csmOff"));
    assert!(csm.card.as_ref().unwrap().text.ends_with("If Windows does not start afterwards, turn CSM on again. Nothing is lost."));
    assert!(again(&csm).starts_with("If your usual system does not start, change the setting back first."));
    here.screen.old_way = true;
    assert!(see(&mut here, Seen::Stopped, "PCI Start Configuration").card.unwrap().text.contains("turn it on again to go back to it"));
    here.screen.facts.inside = true;
    let drive = see(&mut here, Seen::Root, "");
    assert_eq!(id(&drive), Some("driveMode"));
    assert!(drive.card.as_ref().unwrap().text.contains("may not start until you change it back") && again(&drive).starts_with("If your usual system"));
    // The others change nothing for the usual system.
    here.screen.facts.inside = false;
    assert!(again(&see(&mut here, Seen::Root, "")).starts_with("Start your usual system"));
}

/// Every step by hand has a button for a screen that shows something else now.
#[test]
fn a_step_by_hand_can_have_helped() {
    let mut here = here(with_text(), Some(false));
    for (seen, vain, step) in [(Seen::Root, "", "usbSocket"), (Seen::Root, "usbSocket", "xhciHandoff"), (Seen::Black, "", "otherOutput"), (Seen::Stopped, "", "unplug")] {
        here.screen.vain = vec![vain.into()];
        let answer = see(&mut here, seen, "");
        assert_eq!((id(&answer), answer.next.iter().filter(|next| next.ask).count()), (Some(step), 1));
    }
    here.screen.vain.clear();
    assert!(see(&mut here, Seen::Exitbs, "").next.iter().all(|next| !next.ask), "Hackbook compares this one itself");
}

/// What did not help goes away before the person changes something by hand, so it is one change at a time.
#[test]
fn a_change_in_vain_is_taken_back_first() {
    let mut here = here(with_text(), Some(false));
    here.all = vec!["otherMemorySettings".into()];
    here.last = Some("otherMemorySettings".into());
    (here.ask, here.helped) = (true, Some(false));
    // The next change of the files takes its place at once.
    assert_eq!(id(&see(&mut here, Seen::Exitbs, "")), Some("flipVirtualMap"));
    assert_eq!(here.goes_back(true), Some("otherMemorySettings"));
    let hand = see(&mut here, Seen::Root, "");
    assert_eq!((id(&hand), here.screen.offer), (Some(BACK), Some(BACK)));
    // With the person's yes it stays.
    here.helped = Some(true);
    assert_eq!(here.goes_back(false), None);
    assert_eq!(id(&see(&mut here, Seen::Root, "")), Some("usbSocket"));
    // Nobody has said it yet, so what the person says now counts.
    here.helped = None;
    assert_eq!((here.goes_back(true), here.goes_back(false)), (None, Some("otherMemorySettings")));
}

#[test]
fn above_4g_and_its_start_option_are_never_offered_together() {
    let mut here = here(with_text(), Some(false));
    let first = see(&mut here, Seen::Stopped, "PCI Start Configuration");
    assert_eq!((id(&first), first.missing.is_some()), (Some("above4g"), true));
    here.screen.vain.push("above4g:missing".into());
    let second = see(&mut here, Seen::Stopped, "PCI Start Configuration");
    assert_eq!((id(&second), second.missing), (Some("pciAddresses"), None));
    assert!(second.again.unwrap().starts_with("Your BIOS doesn't have Above 4G Decoding."));
    // The person has it on, and it did not help.
    here.screen.vain = vec!["above4g".into()];
    assert_eq!(id(&see(&mut here, Seen::Stopped, "PCI Start Configuration")), Some("csmOff"));
}

#[test]
fn a_typed_line_with_a_known_reason_shows_its_page() {
    let mut here = here(with_text(), None);
    let known = see(&mut here, Seen::Panic, "panic(cpu 0 caller 0x1): max_cpus_from_firmware not yet initialized");
    let why = known.why.unwrap();
    assert!(why.title.contains("count the cores") && why.repair.is_some() && !why.question && here.repair.is_some());
    let memory = see(&mut here, Seen::Panic, "panic(cpu 0 caller 0x1): Invalid frame pointer").why.unwrap();
    assert!(!memory.tries.is_empty() && memory.tries.iter().all(|one| here.tries.contains(&one.id)));
    let unknown = see(&mut here, Seen::Panic, "panic(cpu 0 caller 0x1): something new");
    assert!(unknown.card.is_none() && unknown.why.is_none() && unknown.text.contains("does not know the reason"));
}

/// The line with the reason has often left the screen, so nobody has to look for it first.
#[test]
fn a_crash_on_the_screen_leads_to_its_report() {
    let of = |reports| here(Files { reports, ..with_text() }, Some(false));
    let mut saved = of(Reports::Saved);
    let first = see(&mut saved, Seen::Panic, "");
    assert_eq!((id(&first), first.type_line, saved.screen.offer), (Some("crashReport"), true, None));
    assert!(first.card.as_ref().unwrap().act.is_none() && first.restart.is_some() && first.next.len() == 3 && first.next[1].step.title.contains("start menu"), "{first:?}");
    // Neither a line without a known reason nor a driver from the list is the end.
    for line in ["panic(cpu 0 caller 0x1): something new", ">!AACPIPlatform 6.1"] {
        let typed = see(&mut saved, Seen::Panic, line);
        assert!(id(&typed) == Some("crashReport") && typed.again.as_deref() == Some("Hackbook finds no reason in this line."), "{typed:?}");
    }
    // A change that did not help stays for now: the report is about the crash with it.
    (saved.last, saved.ask, saved.helped) = (Some("otherMemorySettings".into()), true, Some(false));
    assert_eq!(id(&see(&mut saved, Seen::Panic, "")), Some("crashReport"));

    // Hackbook 1.4.0 and older made files with which OpenCore saves nothing.
    let mut lost = of(Reports::Lost);
    let change = see(&mut lost, Seen::Panic, "");
    assert_eq!((id(&change), change.type_line, lost.screen.offer), (Some("saveReport"), true, Some("saveReport")));
    assert!(change.next.iter().any(|next| next.step.detail.contains("Let macOS crash once more")), "{:?}", change.next);
    // It shows only more, so nobody asks if it has helped.
    let last = tried("saveReport", Some("zero.txt"), Some(Stage::HandedOver), &["saveReport"]);
    let (why, _) = explain(&starts(Some(&[BEGIN, MENU, MACOS].concat()), None), &files(), Some(&last), &ABOUT);
    assert!(!why.ask && !why.in_vain && why.compared.is_none());

    // There was no report, so a line is what is left.
    let mut none = of(Reports::Saved);
    none.screen.vain.push("crashReport".into());
    let typing = see(&mut none, Seen::Panic, "");
    assert_eq!((id(&typing), typing.type_line, typing.again.as_deref()), (Some("typeLine"), false, Some("There is no crash report on the USB stick.")));
    assert!(typing.tried.is_empty() && typing.card.unwrap().text.contains("Kernel Extensions in backtrace"));
}

/// The settings of `saveReport` in files that are there already.
#[test]
fn old_files_can_learn_to_save_reports() {
    let folder = drive("reports", "<key>Kernel</key><dict><key>Quirks</key><dict><key>PanicNoKextDump</key><true/></dict></dict><key>Misc</key><dict><key>Debug</key><dict><key>ApplePanic</key><true/></dict></dict>");
    let desk = Desk::default();
    let read = Files::read(&desk, &folder);
    assert!(read.reports == Reports::Lost && !read.has_mce_driver);
    set(&desk, &settings_of(&desk, "saveReport", false)).unwrap();
    assert_eq!((logs::reports(&desk), desk.is_on(SHORT_CRASH)), (Reports::Saved, Some(false)));
    let agent = try_next(&folder, "panic", "", Vec::new()).unwrap();
    assert!(agent.steps[0].id == "saveReport" && agent.steps[0].changes.iter().any(|one| one["path"] == "Kernel/Quirks/PanicNoKextDump" && one["to"] == false), "{:?}", agent.steps);
    std::fs::remove_dir_all(folder).unwrap();
}

/// A drive with these settings, after a start that went on to macOS.
fn drive(name: &str, settings: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("hackbook-why-{name}-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("EFI/OC")).unwrap();
    std::fs::write(folder.join("EFI/OC/OpenCore.efi"), "MZ").unwrap();
    std::fs::write(folder.join("EFI/OC/config.plist"), format!("<plist version=\"1.0\"><dict>{settings}</dict></plist>")).unwrap();
    std::fs::write(folder.join("opencore-2026-12-23-100000.txt"), [BEGIN, MENU, MACOS].concat()).unwrap();
    folder
}

const MCE: &str = "panic(cpu 3 caller 0x1): Kernel trap at 0x2, type 14=page fault\nKernel Extensions in backtrace:\n   com.apple.driver.AppleIntelMCEReporter(115.0)[x]@0x1->0x2\n\nloaded kexts:\ncom.apple.driver.AppleACPIPlatform\t6.1\n";

/// The driver of macOS that crashes on this PC can be turned off with one more. The agent gets the same change as the window.
#[test]
fn a_known_reason_has_its_repair() {
    let log = [BEGIN, MENU, MACOS].concat();
    let (why, work) = explain(&starts(Some(&log), Some(MCE)), &files(), None, &ABOUT);
    assert_eq!((why.title.as_str(), work), ("macOS's driver for processor errors has crashed", Some(Work::Get(vec!["AppleMCEReporterDisabler.kext".into()]))));
    assert!(why.text.contains("doesn't fit this processor") && why.repair.is_some_and(|repair| repair.get));
    let (there, work) = explain(&starts(Some(&log), Some(MCE)), &Files { has_mce_driver: true, ..files() }, None, &ABOUT);
    assert!(work.is_none() && !there.text.contains("One more driver") && there.title == why.title);
    assert!(crate::editor::known().drivers.iter().any(|driver| driver.file == words::MCE_DRIVER), "Hackbook can download it");

    let folder = drive("mce", "<key>Kernel</key><dict><key>Add</key><array/></dict>");
    std::fs::write(folder.join("opencore-2026-12-23-110000.txt"), [BEGIN, MENU].concat()).unwrap();
    std::fs::write(folder.join("panic-2026-12-23-110001.txt"), MCE).unwrap();
    let next = try_next(&folder, "panic", "", Vec::new()).unwrap();
    assert!(next.reason_is_known && next.reason == why.title);
    assert_eq!((next.steps[0].id, &next.steps[0].changes), ("repair", &vec![serde_json::json!({ "do": "addDrivers", "files": ["AppleMCEReporterDisabler.kext"] })]));
    // Without the report the typed line leads to the same.
    std::fs::remove_file(folder.join("panic-2026-12-23-110001.txt")).unwrap();
    std::fs::remove_file(folder.join("opencore-2026-12-23-110000.txt")).unwrap();
    let typed = try_next(&folder, "panic", "com.apple.driver.AppleIntelMCEReporter(115.0)[x]@0x1->0x2", Vec::new()).unwrap();
    assert!(typed.reason_is_known && typed.steps[0].changes == next.steps[0].changes, "{typed:?}");
    std::fs::remove_dir_all(folder).unwrap();
}

/// An agent that asks again with what did not help gets the next change, and never the way back of the last one.
#[test]
fn a_change_that_failed_is_no_next_step_for_a_known_reason() {
    let quirk = |name: &str, on: bool| format!("<key>{name}</key><{on}/>");
    let all: String = [("EnableWriteUnprotector", false), ("RebuildAppleMemoryMap", true), ("SetupVirtualMap", true), ("SyncRuntimePermissions", true)].map(|(name, on)| quirk(name, on)).concat();
    let folder = drive("vain", &format!("<key>Booter</key><dict><key>Quirks</key><dict>{all}</dict></dict>"));
    let line = "panic(cpu 0 caller 0x1): \"Invalid frame pointer\"@/x/y.c:12";
    let ask = |line: &str, vain: &[&str]| try_next(&folder, "panic", line, vain.iter().map(|&id| id.to_owned()).collect()).unwrap();
    let ids = |said: &Proposal| said.steps.iter().map(|step| step.id).collect::<Vec<_>>();
    let check = |line: &str| {
        let first = ask(line, &[]);
        assert!(first.reason_is_known && ids(&first) == ["otherMemorySettings", "flipVirtualMap", "pciAddresses"], "{first:?}");
        assert_eq!(ids(&ask(line, &["otherMemorySettings"])), ["flipVirtualMap", "pciAddresses"]);
        assert_eq!(ids(&ask(line, &["otherMemorySettings", "flipVirtualMap"])), ["pciAddresses"]);
        let end = ask(line, &["otherMemorySettings", "flipVirtualMap", "pciAddresses"]);
        assert!(end.steps.is_empty() && end.text.contains("no other change") && !end.text.contains("These changes help"), "{end:?}");
    };
    // The person has typed the line, and then the report is on the drive.
    check(line);
    std::fs::write(folder.join("opencore-2026-12-23-110000.txt"), [BEGIN, MENU].concat()).unwrap();
    std::fs::write(folder.join("panic-2026-12-23-110001.txt"), line).unwrap();
    check("");
    std::fs::remove_dir_all(folder).unwrap();

    // A repair keeps its place, because the one that failed can have been for another reason. But the agent hears it.
    let folder = drive("vain-repair", "<key>Kernel</key><dict><key>Add</key><array/></dict>");
    std::fs::write(folder.join("panic-2026-12-23-100001.txt"), MCE).unwrap();
    let about = |vain: Vec<String>| try_next(&folder, "panic", "", vain).unwrap().steps.remove(0);
    let (new, failed) = (about(Vec::new()), about(vec![REPAIR.into()]));
    assert!(new.changes == failed.changes && !new.about.contains("again") && failed.about.contains("don't make it again"), "{failed:?}");
    std::fs::remove_dir_all(folder).unwrap();
}

/// The person has to find the drive in the list, and to come back only after a second start.
#[test]
fn the_steps_to_a_report_are_complete() {
    for (key, words) in [(Some("F8"), "Tap F8 when"), (None, "Tap F8, F9, F11, F12 or Esc when")] {
        let done = words::done(&About { name: "SanDisk Ultra", key }, SAVE_REPORT, None, true);
        assert!(done.steps[0].detail.starts_with(words) && done.steps[0].detail.ends_with("Choose SanDisk Ultra. Let macOS crash once more."), "{:?}", done.steps);
        assert!(done.note.title.contains("second start") && !done.note.detail.contains("Come back"));
    }
    assert_eq!(words::done(&ABOUT, "flipVirtualMap", None, true).note.title, "If it stops again");
}

/// Every kind of repair is one that `change_files` knows.
#[test]
fn an_agent_can_make_every_repair() {
    let kinds = |work: Work| agent::repair(&work).map(|step| step.changes.iter().map(|one| one["do"].as_str().unwrap().to_owned()).collect::<Vec<_>>());
    assert_eq!(kinds(Work::Get(vec!["OpenCore.efi".into()])).unwrap(), ["startLogs"]);
    assert_eq!(kinds(Work::Logs).unwrap(), ["startLogs"]);
    assert_eq!(kinds(Work::Fix("vault".into())).unwrap(), ["fix"]);
    for id in words::BY_SETTING {
        assert!(kinds(Work::Set(words::settings(id, false).unwrap())).unwrap().iter().all(|kind| ["set", "option"].contains(&kind.as_str())), "{id}");
    }
    assert_eq!(kinds(Work::Earlier { id: String::new(), when: String::new() }), None);
}

/// OpenCore's log of a good start ends like one that stopped.
#[test]
fn a_good_start_is_not_told_as_a_failure() {
    let log = [BEGIN, MENU, MACOS].concat();
    let locked = Files { can_change: false, ..files() };
    for files in [files(), locked] {
        let (why, _) = explain(&starts(Some(&log), None), &files, None, &ABOUT);
        assert!(why.good && why.title == "macOS took over" && why.way.here == Some("The log ends here"), "{why:?}");
        assert!(why.way.open, "no warning sign beside a start that can have been good");
        assert!(why.text.contains("only you know what came next") && ![&why.title, &why.text].iter().any(|text| text.contains("stopped at")));
    }
    // A reason in the log can be harmless too.
    let (clocks, work) = explain(&starts(Some(&[BEGIN, "00:002 00:001 OCCPU: TSC Adjust 5\n", MENU, MACOS].concat()), None), &files(), None, &ABOUT);
    assert!(clocks.good && !clocks.question && work.is_some() && clocks.way.here == Some("The log ends here"));
    // Here it surely stopped.
    let (early, _) = explain(&starts(Some(&[BEGIN, MENU, MACOS.split("07:000").next().unwrap()].concat()), None), &files(), None, &ABOUT);
    assert!(!early.good && early.way.here == Some("It stopped here") && early.title == "macOS stopped at the beginning");
    let (crash, _) = explain(&starts(Some(&log), Some(MCE)), &files(), None, &ABOUT);
    assert!(!crash.good && crash.way.here == Some("It stopped here") && !crash.way.open && !early.way.open);
    // The start that has fetched the report went on to macOS.
    let later = Starts { later_start: Some(name("three.txt", FileKind::Start)), ..starts(Some(&log), Some(MCE)) };
    let (why, work) = explain(&later, &files(), None, &ABOUT);
    assert!(why.good && work.is_some() && why.compared == Some(words::LATER));

    // The agent hears it from the person.
    let folder = drive("good", "");
    let next = try_next(&folder, "installer", "", Vec::new()).unwrap();
    assert!(next.reason == "This start was good" && next.text.contains("Change nothing.") && next.steps.is_empty(), "{next:?}");
    assert!(try_next(&folder, "nothing", "", Vec::new()).is_err() && SEEN[..8] == Seen::NAMES);
    std::fs::remove_dir_all(folder).unwrap();
}

/// The person has waited in the start menu for the report, as the page said, and none has come.
#[test]
fn without_a_report_the_crash_is_still_what_it_is_about() {
    let folder = drive("waited", "<key>Kernel</key><dict><key>Quirks</key><dict><key>PanicNoKextDump</key><false/></dict></dict><key>Misc</key><dict><key>Debug</key><dict><key>ApplePanic</key><true/></dict></dict>");
    let first = "opencore-2026-12-23-100000.txt";
    let sight = Sight { seen: Seen::Panic, line: String::new() };
    let page = || {
        let place = place(&folder);
        let said = Said { place: place.id.clone(), sight: Some(sight.clone()), seen: vec![first.into()], ..Said::default() };
        Visit::default().why_in(&folder, place, Memory { said: Some(said), ..Memory::default() }).unwrap()
    };
    assert_eq!(page().answer.and_then(|answer| id(&answer)), Some("crashReport"));
    std::fs::write(folder.join("opencore-2026-12-23-110000.txt"), [BEGIN, MENU].concat()).unwrap();
    let waited = page();
    assert_eq!((waited.title.as_str(), waited.answer.as_ref().and_then(|answer| id(answer))), ("macOS took over", Some("typeLine")), "{waited:?}");
    // The report has come.
    std::fs::write(folder.join("panic-2026-12-23-110001.txt"), MCE).unwrap();
    let known = page();
    assert!(known.title.contains("processor errors") && known.answer.is_none() && known.repair.is_some());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn only_changes_that_fit_the_files_are_offered() {
    let mut dark = here(files(), Some(false));
    assert_eq!(id(&see(&mut dark, Seen::Bar, "")), Some("showStartText"));
    assert_eq!(id(&see(&mut here(with_text(), Some(false)), Seen::Bar, "")), Some("filmScreen"));
    // Nobody can change these files.
    let mut locked = here(Files { can_change: false, ..with_text() }, Some(false));
    assert_eq!(id(&see(&mut locked, Seen::Exitbs, "")), Some("above4g"));
    // Only the engine knows the graphics of the PC, and only what it has offered for these files counts.
    let place = Place { id: "01".into(), name: "Drive".into(), detail: "", outside: true, inside: false };
    let installer = Installer { build: "0123".into(), release: Release::Sequoia, pc: "Home PC".into(), drive: "Drive".into(), size: String::new(), key: None, laptop: true, made_at: 5, runs: false, whole: false };
    let intel = Files { platform: Some("00009B3E".into()), ..with_text() };
    let changes = |files: &Files, offered: &[String]| files.facts(&place, None, Some(&installer), offered).changes;
    assert!(changes(&intel, &["nextPlatformId".into(), "noStartText".into()]).ends_with(&["noStartText", "nextPlatformId"]));
    assert!(!changes(&intel, &[]).iter().any(|id| ["nextPlatformId", "noStartText"].contains(id)));
    assert!(!changes(&Files { platform: Some("12345678".into()), ..with_text() }, &["nextPlatformId".into()]).contains(&"nextPlatformId"));
    // The second part of the installation does not start from the installer drive.
    assert!(files().facts(&place, Some("macOS Installer"), None, &[]).inside && !files().facts(&place, Some("Install macOS Sequoia"), None, &[]).inside);
}

/// The table here is only a copy, because the engine does not tell its own.
#[test]
fn the_next_platform_is_the_one_of_the_engine() {
    let rows: serde_json::Value = serde_json::from_str(include_str!("../../../engine/config/data/igpu.json")).unwrap();
    let mut count = 0;
    for row in rows["rows"].as_array().unwrap().iter().filter(|row| row["next"].is_string()) {
        for shape in row["shapes"].as_array().unwrap() {
            assert_eq!(next_platform(row["platformId"].as_str().unwrap(), shape == "laptop"), row["next"].as_str(), "{row}");
            count += 1;
        }
    }
    assert!(count > 20);
}

#[test]
fn what_the_engine_has_offered_is_found_by_the_files() {
    let folder = std::env::temp_dir().join(format!("hackbook-why-last-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let of = |build: &str, id: &str| format!(r#"{{"format":1,"files":{{"build":"{build}","drive":"x","advice":{{"tries":[{{"id":"{id}","used":false}},{{"id":"used","used":true}}]}}}}}}"#);
    std::fs::write(folder.join("a-Sequoia.last"), of("one", "nextPlatformId")).unwrap();
    std::fs::write(folder.join("a-Tahoe.last"), of("two", "noStartText")).unwrap();
    std::fs::write(folder.join("b-Tahoe.last"), "{").unwrap();
    let folders = Folders { builds: folder.clone(), downloads: folder.clone(), identities: folder.clone(), backups: folder.clone(), temporary: folder.clone() };
    assert_eq!((offered(&folders, "one"), offered(&folders, "two"), offered(&folders, "three")), (vec!["nextPlatformId".to_owned()], vec!["noStartText".to_owned()], Vec::new()));
    std::fs::remove_dir_all(folder).unwrap();
}

/// The text on the screen and the number for the Intel graphics, in files that are there already, and back again.
#[test]
fn the_changes_for_the_screen_can_be_taken_back() {
    let folder = std::env::temp_dir().join(format!("hackbook-why-screen-{}", std::process::id()));
    let config = "<plist version=\"1.0\"><dict><key>DeviceProperties</key><dict><key>Add</key><dict><key>PciRoot(0x0)/Pci(0x2,0x0)</key><dict><key>AAPL,ig-platform-id</key><data>BwCbPg==</data></dict></dict></dict>\
        <key>NVRAM</key><dict><key>Add</key><dict><key>7C436110-AB2A-4BBB-A880-FE41995C9F82</key><dict><key>boot-args</key><string>-v debug=0x144 alcid=1</string></dict></dict></dict></dict></plist>";
    std::fs::create_dir_all(folder.join("EFI/OC")).unwrap();
    std::fs::write(folder.join("EFI/OC/OpenCore.efi"), "MZ").unwrap();
    std::fs::write(folder.join("EFI/OC/config.plist"), config).unwrap();
    let desk = Desk::default();
    desk.open_used(&folder, "Drive", "", true).unwrap();
    let change = |id: &str, back: bool| set(&desk, &settings_of(&desk, id, back)).unwrap();
    let options = || ["-v", "debug", "keepsyms", "alcid"].map(|word| desk.has_option(word));
    change("noStartText", false);
    assert_eq!(options(), [false, false, false, true]);
    change("noStartText", true);
    assert_eq!(options(), [true; 4]);
    assert!(settings_of(&desk, "showStartText", false).is_empty());
    assert_eq!(platform(&desk).as_deref(), Some("07009B3E"));
    set(&desk, &[Setting::Data(PLATFORM, next_platform("07009B3E", false).unwrap().into())]).unwrap();
    assert_eq!(platform(&desk).as_deref(), Some("00009B3E"));
    std::fs::remove_dir_all(folder).unwrap();
}

/// A certain reason, a repair or a crash report says more than a picture.
#[test]
fn the_question_only_comes_without_a_certain_reason() {
    let ask = |more: &str, crash: Option<&str>| explain(&starts(Some(&[BEGIN, more, MENU, MACOS].concat()), crash), &files(), None, &ABOUT).0.question;
    assert!(ask("", None));
    assert!(!ask("00:002 00:001 OCCPU: TSC Adjust 18446744073533302235\n", None));
    assert!(!ask("", Some("panic(cpu 2 caller 0x1): \"Something new\"@/x/y.c:12\n")));
    // Apple's starter refused this Mac model, so macOS never took over.
    let refused = [BEGIN, MENU, MACOS.split("07:000").next().unwrap(), "06:000 00:001 AAPL: This version is not supported on this platform\n"].concat();
    let why = explain(&starts(Some(&refused), None), &files(), None, &ABOUT).0;
    assert!(why.make_again && !why.question);
    let early = explain(&starts(Some(&[BEGIN, MENU].concat()), None), &files(), None, &ABOUT).0;
    assert!(!early.question);
}

/// After the way back there is no new start, and the page goes on all the same.
#[test]
fn taking_a_change_back_needs_no_new_start() {
    let log = [BEGIN, MENU, MACOS].concat();
    let back = tried(BACK, Some("one.txt"), Some(Stage::HandedOver), &["otherMemorySettings"]);
    let (why, _) = explain(&starts(Some(&log), None), &files(), Some(&back), &ABOUT);
    assert!(why.kind == Kind::Tries && why.question && !why.ask && !why.in_vain && why.compared.is_none(), "{why:?}");
    // The person has said it once, so nobody asks again.
    for helped in [true, false] {
        let last = Tried { helped: Some(helped), ..tried("otherMemorySettings", Some("zero.txt"), Some(Stage::HandedOver), &["otherMemorySettings"]) };
        let (why, _) = explain(&starts(Some(&log), None), &files(), Some(&last), &ABOUT);
        assert!(!why.ask && why.in_vain != helped && why.compared.unwrap().contains(if helped { "stays" } else { "did not help" }));
    }
}

#[test]
fn a_note_from_before_can_still_be_read() {
    let old = r#"{"installer":null,"tried":{"place":"01","seen":["a.txt"],"stage":"handedOver","change":"flipVirtualMap","all":["flipVirtualMap"]}}"#;
    let memory: Memory = serde_json::from_str(old).unwrap();
    assert!(memory.said.is_none() && memory.tried.is_some_and(|tried| tried.saw.is_none() && tried.helped.is_none()));
}

/// No sentence of any answer is left empty, has a dash or names something that this page can't know.
#[test]
fn every_answer_has_words() {
    let all: [&[&str]; 4] = [&[], &["above4g:missing"], &["above4g", "usbSocket", "unplug", "filmScreen", "otherOutput"], &["csmOff", "xhciHandoff"]];
    for (seen, vain) in Seen::ALL.into_iter().flat_map(|seen| all.map(|vain| (seen, vain))) {
        for (files, laptop) in [(files(), Some(true)), (with_text(), Some(false)), (Files::default(), None), (Files { reports: Reports::Saved, usb_by_hand: true, ..with_text() }, Some(false)), (Files { reports: Reports::Lost, ..with_text() }, None)] {
            for line in ["", "|IOPCI!F 2.9", "Forcing CS_RUNTIME for entitlement", "PCI configuration begin"] {
                let mut here = here(files.clone(), laptop);
                here.screen.vain = vain.iter().map(|&id| id.to_owned()).collect();
                let answer = see(&mut here, seen, line);
                let mut texts = vec![answer.title.clone(), answer.text.clone()];
                texts.extend(answer.again.clone());
                texts.extend(answer.card.iter().flat_map(|card| [card.title.clone(), card.text.clone()]));
                texts.extend(answer.next.iter().flat_map(|next| [next.step.title.clone(), next.step.detail.clone()]));
                assert!(texts.iter().all(|text| !text.is_empty() && !text.contains('\u{2014}') && !text.contains("tested") && !text.contains("  ")), "{seen:?} {texts:?}");
                assert!(answer.card.is_some() || answer.text.contains("agent"), "{seen:?} {vain:?} {line}");
            }
        }
    }
}
