//! Reads what OpenCore wrote about a start, and says how far it came and what stopped it.
//!
//! OpenCore puts a file `opencore-2026-12-23-101500.txt` next to the folder `EFI`, and
//! `panic-…txt` when macOS has crashed. The full variant of OpenCore writes the made-up serial
//! numbers of the Mac into it. They are taken out while reading, so nothing here can show them.
//!
//! The file ends where macOS takes over: after that only a crash report tells more, and
//! OpenCore writes it when the PC starts from the same drive once more. What the person saw on the
//! screen fills the gap, see [`seen`].

mod cause;
mod hide;
pub mod seen;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_seen;

pub use cause::{diagnose, diagnose_with, known_texts, Cause, Diagnosis, Reports, Sure, THREADRIPPER};

use serde::{Deserialize, Serialize};

/// OpenCore's own limit is 256 KB.
pub const FILE_MOST: u64 = 2 << 20;
const LINES_MOST: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    /// What OpenCore wrote during a start.
    Start,
    /// The crash report of macOS.
    Crash,
}

/// The kind and the time in a file name: `2026-12-23 10:15:00`, by the clock of the PC. Nothing for any other file.
pub fn file_kind(name: &str) -> Option<(FileKind, String)> {
    let lower = name.to_ascii_lowercase();
    let (kind, time) = [("opencore-", FileKind::Start), ("panic-", FileKind::Crash)]
        .into_iter()
        .find_map(|(start, kind)| Some((kind, lower.strip_prefix(start)?.strip_suffix(".txt")?.to_owned())))?;
    let parts: Vec<&str> = time.split('-').collect();
    let [year, month, day, clock] = parts[..] else { return None };
    let right = |part: &str, length: usize| part.len() == length && part.bytes().all(|byte| byte.is_ascii_digit());
    if !(right(year, 4) && right(month, 2) && right(day, 2) && right(clock, 6)) {
        return None;
    }
    Some((kind, format!("{year}-{month}-{day} {}:{}:{}", &clock[..2], &clock[2..4], &clock[4..])))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    /// Counted from 1, as in the file.
    pub number: usize,
    /// Thousandths of a second since OpenCore began. Nothing in a crash report.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    pub text: String,
}

/// How far a start came. The later one is greater.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// The short variant writes only mistakes, so the file does not say how far it came.
    Unknown,
    /// OpenCore itself runs.
    OpenCore,
    Settings,
    /// The start menu is on screen.
    Menu,
    /// Somebody, or the time limit, has chosen a system.
    Chosen,
    /// Apple's own starter `boot.efi` runs.
    AppleStarter,
    /// The core of macOS was read and OpenCore has added the drivers.
    Kernel,
    /// macOS has taken over. OpenCore can't write anything after that.
    HandedOver,
}

impl Stage {
    pub fn words(self) -> &'static str {
        match self {
            Stage::Unknown => "The file has only mistakes, so it does not say how far the start came.",
            Stage::OpenCore => "OpenCore began, but did not get to its settings.",
            Stage::Settings => "OpenCore read its settings, but no start menu appeared.",
            Stage::Menu => "The start menu appeared, and nothing was started from it.",
            Stage::Chosen => "A system was chosen in the start menu, but Apple's starter did not run.",
            Stage::AppleStarter => "Apple's starter ran, but it did not load the core of macOS.",
            Stage::Kernel => "The core of macOS was loaded with the drivers. The file shows nothing after that, and it can have gone well.",
            Stage::HandedOver => "OpenCore did its work, and macOS took over. What happened after that is not in this file, and it can have gone well.",
        }
    }

    /// The log of a good start ends at the same place, so only the person knows how it went.
    pub fn can_be_good(self) -> bool {
        self >= Stage::Kernel
    }
}

/// One start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Log {
    pub lines: Vec<Line>,
    pub stage: Stage,
    /// "1.0.8", as OpenCore says it.
    pub opencore: Option<String>,
    /// The name of the system in the start menu.
    pub chosen: Option<String>,
    /// What kind of system OpenCore says it is, see [`Log::another_system`].
    pub chosen_type: Option<u32>,
    /// OpenCore ran out of room, so the end is missing.
    pub cut: bool,
}

/// What the first zero ends. OpenCore always writes the whole buffer.
fn text(bytes: &[u8]) -> (String, usize) {
    let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    (String::from_utf8_lossy(&bytes[..end]).into_owned(), end)
}

/// `12:345 00:001 OC: Text` without its two times.
fn split(line: &str) -> Option<(u64, &str)> {
    let time = |part: &str| {
        let (seconds, rest) = part.split_once(':')?;
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
        (digits(seconds) && rest.len() == 3 && digits(rest)).then_some(())?;
        seconds.parse::<u64>().ok()?.checked_mul(1000)?.checked_add(rest.parse().ok()?)
    };
    let (first, rest) = line.split_once(' ')?;
    let (second, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    time(second)?;
    Some((time(first)?, rest))
}

impl Log {
    /// `None` if OpenCore did not write this. `private` are the numbers in the settings, so that
    /// they are found in any place.
    pub fn read(bytes: &[u8], private: &[String]) -> Option<Log> {
        const BUFFER: usize = 256 << 10;
        let (text, length) = text(bytes);
        let mut hide = hide::Hide::new(private);
        let mut lines: Vec<Line> = Vec::new();
        for (index, line) in text.lines().take(LINES_MOST).enumerate() {
            let (at, words) = match split(line.trim_end()) {
                Some((at, words)) => (Some(at), words),
                None => (None, line.trim_end()),
            };
            lines.push(Line { number: index + 1, at, text: hide.line(words) });
        }
        if !lines.iter().any(|line| line.at.is_some()) {
            return None;
        }
        lines.retain(|line| !line.text.is_empty());
        let after = |start: &str| lines.iter().rev().find_map(|line| line.text.strip_prefix(start));
        // "OC: OpenCore DBG-108-2025-12-01 is loading in Optional mode (0/0)..."
        let opencore = after("OC: OpenCore ").and_then(|rest| version(rest.split(' ').next()?));
        // "OCB: Should boot from 2. Install macOS Sequoia (T:2|F:0|G:0|E:1|DEF:0)"
        let (chosen, kind) = after("OCB: Should boot from ").and_then(|rest| rest.split_once(". ")?.1.rsplit_once(" (T:")).unzip();
        let chosen_type = kind.and_then(|kind| kind.split('|').next()?.parse().ok());
        let chosen = chosen.map(str::to_owned);
        let stage = stage(&lines);
        Some(Log { stage, opencore, chosen, chosen_type, cut: length + 1024 >= BUFFER, lines })
    }

    /// The person has chosen Windows, Linux or a tool, so this start says nothing about macOS. OpenCore can't always
    /// tell what something is. Then it counts as macOS, and so does everything that has run Apple's starter.
    pub fn another_system(&self) -> bool {
        // OC_BOOT_WINDOWS, OC_BOOT_EXTERNAL_OS, OC_BOOT_EXTERNAL_TOOL and OC_BOOT_SYSTEM
        const OTHERS: u32 = 1 << 5 | 1 << 6 | 1 << 7 | 1 << 8;
        self.stage == Stage::Chosen && self.chosen_type.is_some_and(|kind| kind & OTHERS != 0)
    }
}

/// `DBG-108-2025-12-01`
fn version(name: &str) -> Option<String> {
    let digits = name.split('-').nth(1)?;
    let mut parts = digits.chars();
    let (first, second, rest) = (parts.next()?, parts.next()?, parts.as_str());
    (digits.len() >= 3 && digits.bytes().all(|byte| byte.is_ascii_digit())).then(|| format!("{first}.{second}.{rest}"))
}

/// The texts that show a stage. All of them have to be there word by word, see `known_texts`.
const STAGES: [(Stage, &[&str]); 7] = [
    (Stage::OpenCore, &["OC: Starting OpenCore...", "OC: Booter path"]),
    (Stage::Settings, &["OC: Loaded configuration of "]),
    (Stage::Menu, &["OCB: Showing menu..."]),
    (Stage::Chosen, &["OCB: Should boot from "]),
    (Stage::AppleStarter, &["AAPL: ", "EBPF: "]),
    (Stage::Kernel, &["OC: Prelinked status - ", "OC: Mkext status - "]),
    // Written by Apple's starter, so it is in no file of OpenCore.
    (Stage::HandedOver, &["LOG:EXITBS:START"]),
];

fn stage(lines: &[Line]) -> Stage {
    let mut last = Stage::Unknown;
    for line in lines {
        for (stage, texts) in STAGES {
            let fits = |text: &&str| if stage == Stage::HandedOver { line.text.contains(text) } else { line.text.starts_with(text) };
            if stage > last && texts.iter().any(|text| fits(&text)) {
                last = stage;
            }
        }
        // Back in the menu, for example after Esc or a system that could not be started.
        if last > Stage::Menu && last < Stage::HandedOver && line.text.starts_with("OCB: Showing menu...") {
            last = Stage::Menu;
        }
    }
    last
}

/// The crash report of macOS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    pub lines: Vec<Line>,
    /// What macOS says why it stopped.
    pub reason: Option<String>,
    /// The drivers that ran when it happened: `com.apple.iokit.IOPCIFamily`.
    pub drivers: Vec<String>,
}

impl Crash {
    pub fn read(bytes: &[u8], private: &[String]) -> Option<Crash> {
        let (text, _) = text(bytes);
        let mut hide = hide::Hide::new(private);
        let lines: Vec<Line> = text.lines().take(LINES_MOST).enumerate()
            .map(|(index, line)| Line { number: index + 1, at: None, text: hide.line(line.trim_end()) })
            .filter(|line| !line.text.is_empty()).collect();
        // "panic(cpu 0 caller 0xffffff8012345678): "reason""
        let reason = lines.iter().find_map(|line| Some(line.text.split_once("panic(")?.1.split_once("): ")?.1.trim_matches('"').to_owned()));
        let mut drivers = Vec::new();
        let mut inside = false;
        for line in &lines {
            let text = line.text.trim();
            if text.starts_with("Kernel Extensions in backtrace") {
                inside = true;
            } else if inside {
                // "com.apple.iokit.IOPCIFamily(2.9)[GUID-1]@0x...", and "dependency: com.apple...." below it
                if text.starts_with("dependency:") {
                    continue;
                }
                match text.split_once('(') {
                    Some((name, _)) if name.contains('.') && !name.contains(' ') => {
                        if !drivers.iter().any(|known| known == name) {
                            drivers.push(name.to_owned());
                        }
                    }
                    _ => inside = false,
                }
            }
        }
        (reason.is_some() || !drivers.is_empty()).then_some(Crash { lines, reason, drivers })
    }
}

/// The lines with these words, large and small letters alike, or the last ones. At most `most`.
pub fn pick<'a>(lines: &'a [Line], words: &str, most: usize) -> Vec<&'a Line> {
    let words = words.trim().to_lowercase();
    let found: Vec<&Line> = lines.iter().filter(|line| words.is_empty() || line.text.to_lowercase().contains(&words)).collect();
    let from = if words.is_empty() { found.len().saturating_sub(most) } else { 0 };
    found.into_iter().skip(from).take(most).collect()
}

/// The same for a crash report. Without words it begins at the reason: the end is only the list of all drivers.
pub fn pick_crash<'a>(lines: &'a [Line], words: &str, most: usize) -> Vec<&'a Line> {
    if !words.trim().is_empty() {
        return pick(lines, words, most);
    }
    let from = lines.iter().position(|line| line.text.contains("panic(")).unwrap_or(0);
    lines.iter().skip(from).take(most).collect()
}
