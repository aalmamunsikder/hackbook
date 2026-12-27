//! Looks for drives with startup files, and for what OpenCore wrote on them.

use crate::editor::Desk;
use hackbook_build::{Host, Kind, RealHost};
use hackbook_efi::SHORT_CRASH;
use hackbook_startlog::{diagnose_with, file_kind, Crash, Diagnosis, FileKind, Line, Log, Reports, Stage, FILE_MOST};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// More of them say nothing new.
const FILES_MOST: usize = 40;

/// The places where drives are open on this system.
fn drives() -> Vec<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(folders) = std::env::var_os("HACKBOOK_DRIVES") {
        return std::env::split_paths(&folders).filter(|folder| !folder.as_os_str().is_empty()).collect();
    }
    if cfg!(windows) {
        return ('A'..='Z').map(|letter| PathBuf::from(format!("{letter}:\\"))).collect();
    }
    mounts(&std::fs::read_to_string("/proc/mounts").unwrap_or_default())
}

/// Startup files are always on a drive in the old format of Windows.
fn mounts(text: &str) -> Vec<PathBuf> {
    text.lines().filter_map(|line| {
        let mut parts = line.split(' ').skip(1);
        let (folder, format) = (parts.next()?, parts.next()?);
        // A space is written as \040.
        let plain = [("\\040", " "), ("\\011", "\t"), ("\\012", "\n"), ("\\134", "\\")].iter().fold(folder.to_owned(), |text, (code, sign)| text.replace(code, sign));
        matches!(format, "vfat" | "msdos" | "exfat" | "fuseblk" | "ntfs3").then(|| PathBuf::from(plain))
    }).collect()
}

/// OpenCore takes the time from the clock on the mainboard. Linux often runs that one in world time, Windows never does.
pub(crate) fn clock_is_world_time() -> bool {
    !cfg!(windows) && says_world_time(&std::fs::read_to_string(crate::root().join("etc/adjtime")).unwrap_or_default())
}

/// The third line is UTC or LOCAL. Without the file it is UTC.
fn says_world_time(adjtime: &str) -> bool {
    adjtime.lines().nth(2).is_none_or(|line| line.trim() != "LOCAL")
}

/// Drives that are connected and have startup files or logs on them.
pub fn places() -> Vec<PathBuf> {
    drives().into_iter().filter(|drive| is_place(drive)).collect()
}

fn is_place(drive: &Path) -> bool {
    ["EFI/OC/config.plist", "EFI/OC/OpenCore.efi"].iter().any(|file| drive.join(file).is_file()) || !names(drive).is_empty()
}

/// The place that somebody means who has chosen a folder. It can be `EFI` or `EFI/OC` in it.
pub(crate) fn place_of(folder: &Path) -> Option<PathBuf> {
    folder.ancestors().take(3).find(|place| is_place(place)).map(Path::to_owned)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Name {
    pub file: String,
    pub kind: FileKind,
    /// By the clock of the PC, which OpenCore reads as world time.
    pub time: String,
}

/// The newest first.
fn names(folder: &Path) -> Vec<Name> {
    let mut found: Vec<Name> = RealHost.list(folder).unwrap_or_default().into_iter().filter(|(_, kind)| *kind == Kind::File).filter_map(|(name, _)| {
        let file = name.into_string().ok()?;
        let (kind, time) = file_kind(&file)?;
        Some(Name { file, kind, time })
    }).collect();
    found.sort_by(|a, b| (&b.time, b.kind, &b.file).cmp(&(&a.time, a.kind, &a.file)));
    found
}

/// Every log and crash report of a drive, the newest first.
pub(crate) fn all(place: &Path) -> Vec<Name> {
    names(&folder_of(place))
}

/// Every file but the crash reports that OpenCore has only saved once more. It leaves the report in the memory of the PC,
/// so later starts can write the same one again, with a new time. It then says nothing about the start before it. The report of
/// another crash always has other numbers in it.
pub(crate) fn without_repeats(place: &Path, names: &[Name]) -> Vec<Name> {
    let folder = folder_of(place);
    let mut known: Vec<Vec<u8>> = Vec::new();
    let mut kept: Vec<Name> = names.iter().rev().filter(|name| {
        let Some(bytes) = (name.kind == FileKind::Crash).then(|| words_of(&folder, name)).flatten() else { return true };
        let new = bytes.is_empty() || !known.contains(&bytes);
        known.push(bytes);
        new
    }).cloned().collect();
    kept.reverse();
    kept
}

/// What is in a file, without the zeros at its end.
fn words_of(folder: &Path, name: &Name) -> Option<Vec<u8>> {
    let mut bytes = RealHost.read(&folder.join(&name.file), FILE_MOST).ok()?;
    bytes.truncate(bytes.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1));
    Some(bytes)
}

/// The start before the new ones, if nobody has gone on from the start menu since `seen`, and no crash report has come.
/// The person has done that to get the report, so the start before it is still the one to explain.
pub(crate) fn only_waited<'a>(place: &Path, names: &'a [Name], seen: &[String]) -> Option<&'a str> {
    let folder = folder_of(place);
    let new: Vec<&Name> = names.iter().filter(|name| !seen.contains(&name.file)).collect();
    let waited = |name: &&Name| name.kind == FileKind::Start && RealHost.read(&folder.join(&name.file), FILE_MOST).ok().and_then(|bytes| Log::read(&bytes, &[])).is_some_and(|log| log.stage == Stage::Menu);
    let before = names.iter().find(|name| name.kind == FileKind::Start && seen.contains(&name.file));
    before.filter(|_| !new.is_empty() && new.iter().all(waited)).map(|name| name.file.as_str())
}

/// Whether OpenCore can save crash reports with these settings.
pub(crate) fn reports(desk: &Desk) -> Reports {
    match (desk.is_on(APPLE_PANIC), desk.is_on(SHORT_CRASH)) {
        (None, _) => Reports::Unknown,
        (Some(true), short) if short != Some(true) => Reports::Saved,
        _ => Reports::Lost,
    }
}

/// OpenCore writes the crash report of macOS to a file.
pub(crate) const APPLE_PANIC: &str = "Misc/Debug/ApplePanic";

/// The file to explain after a change, when `seen` were there before it. Their names decide and not their times, because
/// the clock of a PC can go back. A crash report from the first new start is still about the time before the change.
/// `another`: see [`another_system`].
pub(crate) fn newest_since<'a>(names: &'a [Name], seen: &[String], another: impl Fn(&Name) -> bool) -> Option<&'a str> {
    let new = |kind| names.iter().filter(move |name| name.kind == kind && !seen.contains(&name.file));
    let starts: Vec<&Name> = new(FileKind::Start).collect();
    let explained = match new(FileKind::Crash).next().map(|crash| (crash, crashed(&starts, crash, &another))) {
        Some((crash, _)) if starts.is_empty() => Some(crash),
        Some((crash, Some(at))) if at < starts.len() => Some(crash),
        _ => newest(&starts, &another),
    };
    explained.map(|name| name.file.as_str())
}

/// The newest start that has tried macOS. If there is none, the newest one.
fn newest<'a>(starts: &[&'a Name], another: impl Fn(&Name) -> bool) -> Option<&'a Name> {
    starts.iter().take(FILES_MOST).find(|name| !another(name)).or(starts.first()).copied()
}

/// Which of the starts the report is about, if nobody has tried macOS after that. OpenCore saves the crash of one
/// start during the next one, so it is the one before the start that fetched the report. Its log can be missing.
fn crashed(starts: &[&Name], crash: &Name, another: impl Fn(&Name) -> bool) -> Option<usize> {
    let fetched = starts.iter().position(|start| start.time <= crash.time)?;
    starts.iter().take(fetched).all(|name| another(name)).then_some(fetched + 1)
}

/// Windows or something else was chosen in this start, and not macOS.
pub(crate) fn another_system(place: &Path, name: &Name) -> bool {
    RealHost.read(&folder_of(place).join(&name.file), FILE_MOST).ok().and_then(|bytes| Log::read(&bytes, &[])).is_some_and(|log| log.another_system())
}

/// Everything about the starts from one drive.
#[derive(Clone, Debug, Serialize)]
pub struct Starts {
    pub folder: PathBuf,
    /// At most 40.
    pub files: Vec<Name>,
    /// The start that is explained.
    pub log: Option<Name>,
    pub opencore: Option<String>,
    pub chosen: Option<String>,
    /// That is not macOS, so the log says nothing about it.
    pub another_system: bool,
    /// The start that should be explained, if nothing could be read from its file.
    pub unread: Option<Unread>,
    pub crash: Option<Name>,
    pub crash_reason: Option<String>,
    /// A crash report from before the start that is explained.
    pub older_crash: Option<Name>,
    /// The start that has fetched the crash report went on to macOS. Only the person knows how that went.
    pub later_start: Option<Name>,
    #[serde(flatten)]
    pub diagnosis: Diagnosis,
    /// The last lines, or the ones that were searched.
    pub lines: Vec<Line>,
    pub crash_lines: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unread {
    #[serde(flatten)]
    pub name: Name,
    /// OpenCore has made the file, but there is nothing in it.
    pub empty: bool,
}

/// What to look at.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    /// One of the files. Otherwise the newest start, but one of Windows only if nobody has tried macOS.
    pub file: Option<&'a str>,
    pub search: &'a str,
    pub lines: usize,
}

/// The folder with the logs. Somebody may point to the folder `EFI` below it.
fn folder_of(place: &Path) -> PathBuf {
    let up = |steps: usize| place.ancestors().nth(steps).filter(|folder| !folder.as_os_str().is_empty()).map(Path::to_owned);
    let tries = [Some(place.to_owned()), up(1), up(2)];
    tries.into_iter().flatten().find(|folder| !names(folder).is_empty()).unwrap_or_else(|| place.to_owned())
}

/// Reads the logs of a drive or folder. The numbers in the settings beside them are taken out too.
pub fn read(place: &Path, look: Look<'_>) -> Starts {
    let folder = folder_of(place);
    let desk = Desk::default();
    let _ = desk.open_folder(&folder);
    let private = desk.secrets();
    let files = names(&folder);
    let fresh = without_repeats(&folder, &files);
    let bytes = |name: &Name| RealHost.read(&folder.join(&name.file), FILE_MOST).ok();
    let start = |name: &Name| Log::read(&bytes(name)?, &private);
    let end = |name: &Name| Crash::read(&bytes(name)?, &private);

    let starts: Vec<&Name> = files.iter().filter(|name| name.kind == FileKind::Start).collect();
    let crashes: Vec<&Name> = fresh.iter().filter(|name| name.kind == FileKind::Crash).collect();
    let (log, crash) = match look.file.and_then(|file| files.iter().find(|name| name.file.eq_ignore_ascii_case(file))) {
        Some(name) if name.kind == FileKind::Start => (Some(name), None),
        // The newest start until then has fetched the report. It is about the one before. If it was saved once more, the
        // first one tells the start.
        Some(name) => {
            let same = |other: &&&Name| words_of(&folder, other) == words_of(&folder, name);
            let name = if crashes.contains(&name) { name } else { crashes.iter().find(same).copied().unwrap_or(name) };
            (starts.iter().filter(|start| start.time <= name.time).nth(1).copied(), Some(name))
        }
        None if look.file.is_some() => (None, None),
        None => {
            let another = |name: &Name| another_system(&folder, name);
            match crashes.first().map(|crash| (*crash, crashed(&starts, crash, another))) {
                Some((crash, _)) if starts.is_empty() => (None, Some(crash)),
                // Without the log of that start, the report has to say something itself.
                Some((crash, Some(at))) if at < starts.len() || end(crash).is_some() => (starts.get(at).copied(), Some(crash)),
                _ => (newest(&starts, another), None),
            }
        }
    };
    let (read_log, read_crash) = (log.and_then(start), crash.and_then(end));
    let unread = log.filter(|_| read_log.is_none() && read_crash.is_none())
        .map(|name| Unread { name: name.clone(), empty: bytes(name).is_some_and(|bytes| bytes.iter().all(|byte| *byte == 0)) });
    let reports = reports(&desk);
    let mut diagnosis = diagnose_with(read_log.as_ref(), read_crash.as_ref(), reports);
    if let Some(Unread { name, empty }) = &unread {
        let why = if *empty { "is empty" } else { "could not be read" };
        diagnosis.summary = format!("OpenCore began, but its log {} {why}.", name.file);
        diagnosis.next = vec!["The drive may have lost its connection. Ask the person to use another USB socket directly on the PC, without a hub, to start once more and to come back with the drive.".into()];
    }
    let reached = |name: &Name| start(name).is_some_and(|log| log.stage.can_be_good());
    // In the order of `starts`, so the newest one until the report.
    let later_start = crash.filter(|_| read_crash.is_some()).and_then(|crash| starts.iter().find(|start| start.time <= crash.time)).filter(|start| log != Some(**start) && reached(start)).map(|name| (*name).clone());
    if let Some(later) = &later_start {
        diagnosis.next.insert(0, format!("This crash report is about an older start. A newer one, {}, went on to macOS. Ask the person first: did the list of languages, the installer or macOS appear then? If so, change nothing.", later.file));
    }
    // Somebody has only waited for the report, and none has come.
    if let (None, Some(now), true) = (look.file, log, diagnosis.stage == Some(Stage::Menu)) {
        if let Some(before) = starts.iter().skip_while(|start| **start != now).nth(1).filter(|before| reached(before)) {
            let why = if reports == Reports::Lost { " With the settings on this drive OpenCore can't save one: Misc/Debug/ApplePanic has to be on and Kernel/Quirks/PanicNoKextDump off." } else { "" };
            diagnosis.next.insert(0, format!("The start before this one, {}, went on to macOS. Look at that file too. If macOS crashed then and the person has started once more only to get the crash report, there is none.{why}", before.file));
        }
    }
    let older_crash = if crash.is_none() { crashes.first().map(|name| (*name).clone()) } else { None };
    let lines = |lines: &[Line]| hackbook_startlog::pick(lines, look.search, look.lines).into_iter().cloned().collect();
    Starts {
        diagnosis,
        opencore: read_log.as_ref().and_then(|log| log.opencore.clone()),
        chosen: read_log.as_ref().and_then(|log| log.chosen.clone()),
        another_system: read_log.as_ref().is_some_and(Log::another_system),
        unread,
        crash_reason: read_crash.as_ref().and_then(|crash| crash.reason.clone()),
        lines: read_log.as_ref().map(|log| lines(&log.lines)).unwrap_or_default(),
        crash_lines: read_crash.as_ref().map(|crash| hackbook_startlog::pick_crash(&crash.lines, look.search, look.lines).into_iter().cloned().collect()).unwrap_or_default(),
        log: log.filter(|_| read_log.is_some()).cloned(),
        crash: crash.filter(|_| read_crash.is_some()).cloned(),
        older_crash,
        later_start,
        files: files.into_iter().take(FILES_MOST).collect(),
        folder,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn drives_with_strange_names() {
        let text = "/dev/a / ext4 rw 0 0\n/dev/b /run/media/me/MY\\040STICK vfat rw 0 0\n/dev/c /boot/efi vfat rw 0 0\nshort\n";
        assert_eq!(mounts(text), [PathBuf::from("/run/media/me/MY STICK"), PathBuf::from("/boot/efi")]);
    }

    #[test]
    fn the_clock_of_the_mainboard() {
        assert!(says_world_time("") && says_world_time("0.0 0 0.0\n0\nUTC\n"));
        assert!(!says_world_time("0.0 0 0.0\n0\nLOCAL\n"));
    }

    #[test]
    fn a_crash_belongs_to_the_start_before_it() {
        let folder = std::env::temp_dir().join(format!("hackbook-logs-{}", std::process::id()));
        fs::create_dir_all(folder.join("EFI/OC")).unwrap();
        let begin = "00:000 00:000 OC: Starting OpenCore...\n00:100 00:100 OCB: Showing menu...\n";
        let whole = format!("{begin}05:000 04:900 OCB: Should boot from 2. Install macOS Sequoia (T:2|F:0|G:0|E:1|DEF:0)\n06:000 01:000 AAPL: [EB|#LOG:EXITBS:START] x\n");
        let put = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
        let look = Look { file: None, search: "", lines: 5 };
        let empty = read(&folder, look);
        assert!(empty.log.is_none() && empty.files.is_empty() && !empty.diagnosis.next.is_empty());

        put("opencore-2026-12-23-100000.txt", &whole);
        put("notes.txt", "x");
        let first = read(&folder.join("EFI/OC"), look);
        assert_eq!((first.log.unwrap().time.as_str(), first.chosen.as_deref(), first.files.len()), ("2026-12-23 10:00:00", Some("Install macOS Sequoia"), 1));

        put("opencore-2026-12-23-100500.txt", begin);
        put("panic-2026-12-23-100502.txt", "panic(cpu 0 caller 0x1): \"Invalid frame pointer\"\n");
        let second = read(&folder, look);
        assert_eq!(second.log.unwrap().time, "2026-12-23 10:00:00");
        assert_eq!((second.diagnosis.causes[0].id, second.crash.unwrap().time.as_str()), ("crashMemory", "2026-12-23 10:05:02"));

        // A start after the crash is explained by itself.
        put("opencore-2026-12-23-110000.txt", &whole);
        let third = read(&folder, look);
        assert_eq!((third.log.unwrap().time.as_str(), third.crash.is_none(), third.older_crash.is_some()), ("2026-12-23 11:00:00", true, true));
        let chosen = read(&folder, Look { file: Some("PANIC-2026-12-23-100502.txt"), search: "frame", lines: 5 });
        assert_eq!((chosen.log.unwrap().time.as_str(), chosen.crash_lines.len()), ("2026-12-23 10:00:00", 1));
        fs::remove_dir_all(&folder).unwrap();
    }

    const MACOS: &str = "00:000 00:000 OC: Starting OpenCore...\n05:000 04:900 OCB: Should boot from 2. Install macOS Sequoia (T:2|F:0|G:0|E:1|DEF:0)\n06:000 01:000 AAPL: [EB|#LOG:EXITBS:START] x\n";
    const WAITED: &str = "00:000 00:000 OC: Starting OpenCore...\n00:100 00:100 OCB: Showing menu...\n";
    const WINDOWS: &str = "00:000 00:000 OC: Starting OpenCore...\n05:000 04:900 OCB: Should boot from 1. Windows (T:32|F:0|G:0|E:0|DEF:0)\n";
    const PANIC: &str = "panic(cpu 0 caller 0x1): \"Invalid frame pointer\"\n";

    /// What is said about a folder with these files: kind, hour and text.
    fn seen(name: &str, files: &[(&str, &str, &str)], file: Option<&str>) -> Starts {
        let folder = std::env::temp_dir().join(format!("hackbook-logs-{name}-{}", std::process::id()));
        fs::create_dir_all(folder.join("EFI/OC")).unwrap();
        for (kind, hour, text) in files {
            fs::write(folder.join(format!("{kind}-2026-12-23-{hour}0000.txt")), text).unwrap();
        }
        let found = read(&folder, Look { file, search: "", lines: 5 });
        fs::remove_dir_all(&folder).unwrap();
        found
    }

    #[test]
    fn a_start_of_windows_is_not_explained_as_one_of_macos() {
        let check = |files: &[(&str, &str, &str)], log: &str, crash: Option<&str>, another: bool| {
            let found = seen("windows", files, None);
            let hour = |name: &Option<Name>| name.as_ref().map(|name| name.time[11..13].to_owned());
            assert_eq!((hour(&found.log).as_deref(), hour(&found.crash).as_deref(), found.another_system), (Some(log), crash, another));
        };
        let (macos, windows, panic) = (|hour| ("opencore", hour, MACOS), |hour| ("opencore", hour, WINDOWS), ("panic", "11", PANIC));
        check(&[macos("10"), windows("11")], "10", None, false);
        check(&[windows("10"), windows("11")], "11", None, true);
        // The start of Windows has fetched the report, or came after the one that did.
        check(&[macos("10"), windows("11"), panic], "10", Some("11"), false);
        check(&[macos("10"), windows("11"), panic, windows("12")], "10", Some("11"), false);
        // macOS was tried again after that.
        check(&[macos("10"), windows("11"), panic, macos("12"), windows("13")], "12", None, false);
        // Who asks for one file gets it.
        assert_eq!(seen("named", &[macos("10"), windows("11")], Some("opencore-2026-12-23-110000.txt")).chosen.as_deref(), Some("Windows"));
    }

    /// OpenCore can save the same report at every start. The last one here went well.
    #[test]
    fn a_report_that_was_saved_again_blames_no_later_start() {
        let hour = |name: &Option<Name>| name.as_ref().map(|name| name.time[11..13].to_owned());
        let zeros = format!("{PANIC}\0\0\0");
        let files = [("opencore", "10", MACOS), ("opencore", "11", WAITED), ("panic", "11", PANIC), ("opencore", "12", MACOS), ("panic", "12", &zeros), ("opencore", "13", WAITED), ("panic", "13", PANIC)];
        let found = seen("repeats", &files[..5], None);
        assert_eq!((hour(&found.log).as_deref(), hour(&found.crash), found.files.len()), (Some("12"), None, 5));
        assert!(found.diagnosis.causes.iter().all(|cause| !cause.id.starts_with("crash")) && hour(&found.older_crash).as_deref() == Some("11"));
        assert_eq!(hour(&seen("repeats", &files, None).crash), None);
        // Who asks for a repeated one gets it with the start that has crashed.
        let asked = seen("repeats", &files, Some("panic-2026-12-23-130000.txt"));
        assert_eq!((hour(&asked.log).as_deref(), hour(&asked.crash).as_deref()), (Some("10"), Some("11")));
        // Another crash is new.
        let other = PANIC.replace("0x1", "0x2");
        assert_eq!(hour(&seen("repeats", &[files[0], files[1], files[2], files[3], ("opencore", "13", WAITED), ("panic", "13", &other)], None).log).as_deref(), Some("12"));
    }

    #[test]
    fn a_newer_start_may_have_gone_well() {
        let found = seen("later", &[("opencore", "10", MACOS), ("opencore", "11", MACOS), ("panic", "11", PANIC)], None);
        assert!(found.later_start.is_some_and(|one| one.time.contains(" 11:")) && found.crash.is_some());
        assert!(found.diagnosis.next[0].contains("change nothing"), "{:?}", found.diagnosis.next);
        // Somebody has only waited for the report.
        let waited = seen("later", &[("opencore", "10", MACOS), ("opencore", "11", WAITED), ("panic", "11", PANIC)], None);
        assert!(waited.later_start.is_none() && waited.crash.is_some());
    }

    /// Files of Hackbook 1.4.0: the person has done everything right, and there is no report all the same.
    #[test]
    fn waiting_for_a_report_that_never_comes() {
        let folder = std::env::temp_dir().join(format!("hackbook-logs-waited-{}", std::process::id()));
        fs::create_dir_all(folder.join("EFI/OC")).unwrap();
        let put = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
        let config = |short: bool| put("EFI/OC/config.plist", &format!("<plist version=\"1.0\"><dict><key>Kernel</key><dict><key>Quirks</key><dict><key>PanicNoKextDump</key><{short}/></dict></dict><key>Misc</key><dict><key>Debug</key><dict><key>ApplePanic</key><true/></dict></dict></dict></plist>"));
        put("EFI/OC/OpenCore.efi", "MZ");
        put("opencore-2026-12-23-100000.txt", MACOS);
        let next = || read(&folder, Look { file: None, search: "", lines: 5 }).diagnosis.next.join("\n");
        config(true);
        assert!(next().contains("Set Kernel/Quirks/PanicNoKextDump to false"));
        config(false);
        assert!(!next().contains("PanicNoKextDump"));
        put("opencore-2026-12-23-110000.txt", WAITED);
        assert!(next().contains("opencore-2026-12-23-100000.txt, went on to macOS") && !next().contains("PanicNoKextDump"));
        config(true);
        assert!(next().contains("Kernel/Quirks/PanicNoKextDump off"));
        let names = all(&folder);
        let old = ["opencore-2026-12-23-100000.txt".to_owned()];
        assert_eq!(only_waited(&folder, &names, &old), Some(old[0].as_str()));
        put("opencore-2026-12-23-120000.txt", MACOS);
        assert_eq!(only_waited(&folder, &all(&folder), &old), None);
        assert_eq!(only_waited(&folder, &names, &[]), None);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_with_nothing_in_it_is_still_a_start() {
        for (text, empty) in [("", true), ("\0\0\0\0", true), ("Hello", false)] {
            let found = seen("empty", &[("opencore", "10", MACOS), ("opencore", "11", text)], None);
            assert!(found.log.is_none() && found.diagnosis.stage.is_none(), "{found:?}");
            assert!(found.unread.is_some_and(|one| one.empty == empty && one.name.time.contains(" 11:")));
            assert!(found.diagnosis.summary.contains("opencore-2026-12-23-110000.txt") && !found.diagnosis.next[0].contains("no log"));
        }
        // The report explains the start before it, whatever is left of the logs.
        let found = seen("report", &[("opencore", "10", ""), ("opencore", "11", ""), ("panic", "11", PANIC)], None);
        assert!(found.unread.is_none() && found.crash.is_some());
        // An empty report says nothing, so the only start is explained.
        assert!(seen("nothing", &[("opencore", "11", MACOS), ("panic", "11", "")], None).log.is_some());
    }

    #[test]
    fn only_what_came_after_a_change_tells_about_it() {
        let name = |kind, hour: &str| Name { file: format!("{kind:?}-{hour}"), kind, time: format!("2026-12-23 {hour}:00:00") };
        let (start, crash) = (|hour| name(FileKind::Start, hour), |hour| name(FileKind::Crash, hour));
        let seen = ["Start-10".to_owned()];
        let newest_since = |names: &[Name], seen: &[String]| super::newest_since(names, seen, |_| false).map(str::to_owned);
        let some = |file: &str| Some(file.to_owned());
        assert_eq!(newest_since(&[start("10")], &seen), None);
        assert_eq!(newest_since(&[start("11"), start("10")], &seen), some("Start-11"));
        // The first new start brings the report of the start before the change.
        assert_eq!(newest_since(&[crash("11"), start("11"), start("10")], &seen), some("Start-11"));
        assert_eq!(newest_since(&[crash("12"), start("12"), start("11"), start("10")], &seen), some("Crash-12"));
        assert_eq!(newest_since(&[start("13"), crash("12"), start("12"), start("10")], &seen), some("Start-13"));
        // The clock went back by some hours.
        assert_eq!(newest_since(&[start("10"), start("07")], &seen), some("Start-07"));
        // Windows was started last.
        let windows = |names: &[Name], hours: &[&str]| super::newest_since(names, &seen, |name| hours.iter().any(|hour| name.file.ends_with(hour))).map(str::to_owned);
        assert_eq!(windows(&[start("12"), start("11"), start("10")], &["12"]), some("Start-11"));
        assert_eq!(windows(&[start("13"), crash("12"), start("12"), start("11"), start("10")], &["12", "13"]), some("Crash-12"));
        // An old start does not tell about the change.
        assert_eq!(windows(&[start("11"), start("10")], &["11"]), some("Start-11"));
    }
}
