use super::words::{explain, About, Kind};
use super::*;
use crate::logs::Name;
use hackbook_startlog::{diagnose, Crash, FileKind, Log, Sure};

const BEGIN: &str = "00:000 00:000 OC: Starting OpenCore...\n00:010 00:010 OC: Loaded configuration of 39184 bytes\n00:012 00:002 OC: OpenCore DBG-108-2025-12-01 is loading in Optional mode (0/0)...\n";
const MISSING: &str = "00:060 00:046 OC: Driver HfsPlus.efi at 1 cannot be found!\n";
const MENU: &str = "00:100 00:040 OCB: Showing menu...\n";
const MACOS: &str = "05:000 04:900 OCB: Should boot from 1. Install macOS Sequoia (T:32|F:0|G:0|E:1|DEF:0)\n05:500 00:500 AAPL: #[EB|LOG:INIT] 2026-12-23T10:15:05\n07:000 01:500 OC: Prelinked status - Success\n08:000 01:000 AAPL: [EB|#LOG:EXITBS:START] 2026-12-23T10:15:08\n";
const ABOUT: About<'static> = About { name: "SanDisk Ultra", key: Some("F8") };

fn name(file: &str, kind: FileKind) -> Name {
    Name { file: file.into(), kind, time: "2026-12-23 14:32:05".into() }
}

fn starts(log: Option<&str>, crash: Option<&str>) -> Starts {
    let read = log.map(|text| Log::read(text.as_bytes(), &[]).unwrap());
    let report = crash.map(|text| Crash::read(text.as_bytes(), &[]).unwrap());
    let (log, crash) = (log.map(|_| name("one.txt", FileKind::Start)), crash.map(|_| name("two.txt", FileKind::Crash)));
    Starts {
        folder: PathBuf::new(), files: log.iter().chain(&crash).cloned().collect(), log, opencore: None, chosen: None, crash, crash_reason: None, older_crash: None,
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
    Tried { place: String::new(), seen: seen.map(str::to_owned).into_iter().collect(), stage, change: change.into(), all: all.iter().map(|&id| id.to_owned()).collect() }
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
    assert!(why.tries[0].text.starts_with("Try this first.") && why.tries[2].text.contains("Above 4G"));

    // The first try is not offered again. The log can't say if it helped, so the person has to.
    let last = tried("otherMemorySettings", Some("zero.txt"), Some(Stage::HandedOver), &["otherMemorySettings"]);
    let (next, _) = explain(&starts(Some(&log), None), &files(), Some(&last), &ABOUT);
    assert_eq!(next.tries.iter().map(|one| one.id).collect::<Vec<_>>(), ["flipVirtualMap", "pciAddresses"]);
    assert!(next.ask && !next.in_vain && next.compared.is_some_and(|text| text.contains("screen")) && next.tries[0].text.starts_with("Try this next."));

    // It stopped where the log can still see it: then the try was in vain.
    let short = [BEGIN, MENU, MACOS.split("08:000").next().unwrap()].concat();
    let last = tried("otherMemorySettings", Some("zero.txt"), diagnose(Some(&Log::read(short.as_bytes(), &[]).unwrap()), None).stage, &["otherMemorySettings"]);
    let (vain, _) = explain(&starts(Some(&short), None), &files(), Some(&last), &ABOUT);
    assert!(!vain.ask && vain.in_vain && vain.compared.is_some(), "{vain:?}");

    // Nothing is left to try, and nothing is promised.
    let all = tried("pciAddresses", Some("zero.txt"), Some(Stage::HandedOver), &["otherMemorySettings", "flipVirtualMap", "pciAddresses"]);
    let (end, _) = explain(&starts(Some(&log), None), &files(), Some(&all), &ABOUT);
    assert!(!end.ask && end.tries.is_empty() && end.text.contains("photo") && end.compared.is_some_and(|text| !text.contains("takes its place")));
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

#[test]
fn a_drive_inside_the_pc_gets_no_false_promise() {
    let place = |outside| Place { id: String::new(), name: "Disk".into(), detail: "", outside };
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
            assert!(why.way.reached < why.way.stages.len() && (why.kind != Kind::Tries || !why.tries.is_empty() || why.text.contains("photo") || why.sure != Some(Sure::Possible)), "{why:?}");
        }
    }
}

#[test]
fn only_one_drive_outside_the_pc_is_chosen_by_itself() {
    let place = |id: &str, outside| Place { id: id.into(), name: id.into(), detail: "", outside };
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
    let memory = Memory { installer: Some(installer), tried: Some(tried("flipVirtualMap", None, Some(Stage::Menu), &["flipVirtualMap"])) };
    let store = IdentityStore::open(&folder).unwrap();
    assert_eq!(store.starts::<Memory>(), None);
    store.remember_starts(&memory).unwrap();
    assert_eq!(IdentityStore::open(&folder).unwrap().starts::<Memory>(), Some(memory));
    assert!(mark(Path::new("/run/media/me/STICK")).len() == 16);
    std::fs::remove_dir_all(&folder).unwrap();
}
