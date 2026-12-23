//! Looks for drives with startup files, and for what OpenCore wrote on them.

use crate::editor::Desk;
use hackbook_build::{Host, Kind, RealHost};
use hackbook_startlog::{diagnose, file_kind, Crash, Diagnosis, FileKind, Line, Log, FILE_MOST};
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

/// The file to explain after a change, when `seen` were there before it. Their names decide and not their times, because
/// the clock of a PC can go back. A crash report from the first new start is still about the time before the change.
pub(crate) fn newest_since<'a>(names: &'a [Name], seen: &[String]) -> Option<&'a str> {
    let new = |kind| names.iter().filter(move |name| name.kind == kind && !seen.contains(&name.file));
    let mut starts = new(FileKind::Start);
    let (last, one_more, crash) = (starts.next(), starts.next().is_some(), new(FileKind::Crash).next());
    let explained = match (last, crash) {
        (Some(last), Some(crash)) if one_more && crash.time >= last.time => Some(crash),
        (None, crash) => crash,
        (last, _) => last,
    };
    explained.map(|name| name.file.as_str())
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
    pub crash: Option<Name>,
    pub crash_reason: Option<String>,
    /// A crash report from before the start that is explained.
    pub older_crash: Option<Name>,
    #[serde(flatten)]
    pub diagnosis: Diagnosis,
    /// The last lines, or the ones that were searched.
    pub lines: Vec<Line>,
    pub crash_lines: Vec<Line>,
}

/// What to look at.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    /// One of the files. The newest start otherwise.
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
    let bytes = |name: &Name| RealHost.read(&folder.join(&name.file), FILE_MOST).ok();
    let start = |name: &Name| Log::read(&bytes(name)?, &private);
    let end = |name: &Name| Crash::read(&bytes(name)?, &private);

    let starts: Vec<&Name> = files.iter().filter(|name| name.kind == FileKind::Start).collect();
    let crashes: Vec<&Name> = files.iter().filter(|name| name.kind == FileKind::Crash).collect();
    let (log, crash) = match look.file.and_then(|file| files.iter().find(|name| name.file.eq_ignore_ascii_case(file))) {
        Some(name) if name.kind == FileKind::Start => (Some(name), None),
        // The newest start until then has fetched the report. It is about the one before.
        Some(name) => (starts.iter().filter(|start| start.time <= name.time).nth(1).copied(), Some(name)),
        None if look.file.is_some() => (None, None),
        // OpenCore saves the crash of one start during the next one. So the newest log then
        // belongs to the start that only fetched the report.
        None => match (starts.first(), crashes.first()) {
            (Some(newest), Some(crash)) if crash.time >= newest.time => (starts.get(1).copied(), Some(*crash)),
            (newest, None) => (newest.copied(), None),
            (Some(newest), Some(_)) => (Some(*newest), None),
            (None, crash) => (None, crash.copied()),
        },
    };
    let (read_log, read_crash) = (log.and_then(start), crash.and_then(end));
    let older_crash = if crash.is_none() { crashes.first().map(|name| (*name).clone()) } else { None };
    let lines = |lines: &[Line]| hackbook_startlog::pick(lines, look.search, look.lines).into_iter().cloned().collect();
    Starts {
        diagnosis: diagnose(read_log.as_ref(), read_crash.as_ref()),
        opencore: read_log.as_ref().and_then(|log| log.opencore.clone()),
        chosen: read_log.as_ref().and_then(|log| log.chosen.clone()),
        crash_reason: read_crash.as_ref().and_then(|crash| crash.reason.clone()),
        lines: read_log.as_ref().map(|log| lines(&log.lines)).unwrap_or_default(),
        crash_lines: read_crash.as_ref().map(|crash| lines(&crash.lines)).unwrap_or_default(),
        log: log.filter(|_| read_log.is_some()).cloned(),
        crash: crash.filter(|_| read_crash.is_some()).cloned(),
        older_crash,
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
        let whole = format!("{begin}05:000 04:900 OCB: Should boot from 2. Install macOS Sequoia (T:32|F:0|G:0|E:1|DEF:0)\n06:000 01:000 AAPL: [EB|#LOG:EXITBS:START] x\n");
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

    #[test]
    fn only_what_came_after_a_change_tells_about_it() {
        let name = |kind, hour: &str| Name { file: format!("{kind:?}-{hour}"), kind, time: format!("2026-12-23 {hour}:00:00") };
        let (start, crash) = (|hour| name(FileKind::Start, hour), |hour| name(FileKind::Crash, hour));
        let seen = ["Start-10".to_owned()];
        assert_eq!(newest_since(&[start("10")], &seen), None);
        assert_eq!(newest_since(&[start("11"), start("10")], &seen), Some("Start-11"));
        // The first new start brings the report of the start before the change.
        assert_eq!(newest_since(&[crash("11"), start("11"), start("10")], &seen), Some("Start-11"));
        assert_eq!(newest_since(&[crash("12"), start("12"), start("11"), start("10")], &seen), Some("Crash-12"));
        assert_eq!(newest_since(&[start("13"), crash("12"), start("12"), start("10")], &seen), Some("Start-13"));
        // The clock went back by some hours.
        assert_eq!(newest_since(&[start("10"), start("07")], &seen), Some("Start-07"));
    }
}
