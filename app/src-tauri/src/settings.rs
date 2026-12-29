//! What the Settings sheet shows and does. The choices themselves (appearance, external drives)
//! are kept by the window.

use crate::commands::{Jobs, Pcs, Source};
use crate::real::{host, open_cache, TURN};
use crate::show::open_folder;
use crate::stick::Bench;
use hackbook_build::{BuildFolder, RealHost};
use hackbook_core::make::{Failure, FailureKind};
use hackbook_core::pc::Pc;
use hackbook_host::{Folders, IdentityStore, PcKey};
use serde::Serialize;
use std::sync::{Arc, MutexGuard, TryLockError};
use tauri::State;

/// What is on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Kept {
    pub version: &'static str,
    /// "859 MB". `None` if there is nothing, or if a job is using it.
    pub downloads: Option<String>,
    /// A job is using the downloads, so nobody can say how large they are.
    pub busy: bool,
    /// There are finished startup files.
    pub files: bool,
    /// The PC can get a new serial number.
    pub serial: bool,
}

fn in_words(failure: Failure) -> String {
    format!("{}. {}", failure.title, failure.body)
}

fn folders() -> Result<Folders, String> {
    Folders::of_this_user().map_err(|e| in_words(host(e.user_error())))
}

fn size_text(bytes: u64) -> String {
    match bytes.div_ceil(1_000_000) {
        mb if mb < 1000 => format!("{mb} MB"),
        mb => format!("{:.1} GB", mb as f64 / 1000.0),
    }
}

/// A saved report comes from another PC, and a sample PC is made up.
fn this_pc(source: &Source) -> Option<&Pc> {
    match source {
        Source::Real(pc) if !pc.opened => Some(pc),
        _ => None,
    }
}

pub fn kept(folders: &Folders, pc: Option<&Pc>) -> Kept {
    let size = || open_cache(folders).ok()?.1.size().ok();
    let (bytes, busy) = match turn() {
        Ok(_turn) => (size(), false),
        Err(_) => (None, true),
    };
    let builds = BuildFolder::open(&RealHost, &folders.builds).and_then(|builds| builds.finished());
    Kept {
        version: env!("CARGO_PKG_VERSION"),
        downloads: bytes.filter(|bytes| *bytes > 0).map(size_text),
        busy,
        files: builds.is_ok_and(|builds| !builds.is_empty()),
        serial: pc.is_some(),
    }
}

/// A build or a download has the files. Also one that was stopped a moment ago.
fn turn() -> Result<MutexGuard<'static, ()>, Failure> {
    match TURN.try_lock() {
        Ok(turn) => Ok(turn),
        Err(TryLockError::Poisoned(turn)) => Ok(turn.into_inner()),
        Err(TryLockError::WouldBlock) => Err(Failure::new(FailureKind::Other, "Hackbook is still working", "It is using these files right now. Try again when it is finished. After Stop, that can take half a minute.")),
    }
}

pub fn delete(folders: &Folders, bench: &Bench) -> Result<(), Failure> {
    let _turn = turn()?;
    let (_, cache) = open_cache(folders)?;
    // The page with the sticks would look for the image of macOS.
    bench.forget_macos();
    cache.clear().map(drop).map_err(|e| Failure::known(&hackbook_fetch::FetchFailure::from(e).user_error()))
}

pub fn renew(folders: &Folders, pc: &Pc) -> Result<bool, Failure> {
    let _turn = turn()?;
    let wrong = |e: hackbook_host::StoreError| host(e.user_error());
    IdentityStore::open(&folders.identities).map_err(wrong)?.renew(&PcKey::of(&pc.detection.profile).map_err(wrong)?).map_err(wrong)
}

#[tauri::command(async)]
pub fn kept_here(pcs: State<Pcs>, pc: Option<usize>) -> Result<Kept, String> {
    let source = pc.map(|pc| pcs.get(pc)).transpose()?;
    Ok(kept(&folders()?, source.as_deref().and_then(this_pc)))
}

#[tauri::command(async)]
pub fn delete_downloads(jobs: State<Jobs>, bench: State<Arc<Bench>>) -> Result<(), String> {
    // The stick gets its copy from there.
    if jobs.makes_stick() {
        return Err("A USB stick is being made right now. Wait until it is finished.".into());
    }
    delete(&folders()?, &bench).map_err(in_words)
}

/// `false` if this PC had no serial number yet, so there was nothing to change.
#[tauri::command(async)]
pub fn new_serial_number(pcs: State<Pcs>, pc: usize) -> Result<bool, String> {
    let source = pcs.get(pc)?;
    let pc = this_pc(&source).ok_or("This works only for the PC that Hackbook runs on.")?;
    renew(&folders()?, pc).map_err(in_words)
}

/// The folder with everything that Hackbook has made.
#[tauri::command(async)]
pub fn show_builds() -> Result<(), String> {
    open_folder(&folders()?.builds)
}

/// The number of a newer Hackbook. The window sets `ask` at most once a day, and never if the person has turned it off.
/// `known` is the last answer.
#[tauri::command(async)]
pub fn newer_version(known: Option<String>, ask: bool) -> Option<String> {
    // Test builds never ask, but they can show how it looks.
    if cfg!(debug_assertions) {
        return std::env::var("HACKBOOK_NEWER").ok();
    }
    let asked = || hackbook_desk::news::newer(&hackbook_desk::real::http().ok()?);
    ask.then(asked).flatten().or_else(|| hackbook_desk::news::still_newer(&known?))
}

#[tauri::command(async)]
pub fn show_newer_version() -> Result<(), String> {
    crate::show::open_news_page()
}

/// What a person copies to connect an AI agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Agents {
    pub claude_code: String,
    pub codex: String,
    pub opencode: String,
    /// The same for OpenCode's settings file. Its form differs from the one that most agents have.
    pub opencode_json: String,
    /// For every agent that starts a program itself.
    pub command: String,
    /// The form that most agents have in their settings file.
    pub json: String,
    /// macOS runs Hackbook from a place that is gone later. An agent would not find it there.
    pub passing: bool,
}

/// An app that was only downloaded and opened runs from a folder with another name each time, and a disk image or a stick
/// is taken out one day. Both end when the person moves the app with the Finder.
fn passes(program: &str) -> bool {
    program.contains("/AppTranslocation/") || program.starts_with("/Volumes/")
}

/// One word for the terminal of this system, whatever is in the path.
fn word(path: &str, windows: bool) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:".contains(c) || (windows && c == '\\');
    if path.chars().all(plain) {
        path.to_owned()
    } else if windows {
        format!("\"{path}\"")      // a file name can't have this mark there
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

fn agents(program: &str, windows: bool) -> Agents {
    let passing = !windows && passes(program);
    let quoted = serde_json::Value::from(program);
    let program = word(program, windows);
    Agents {
        claude_code: format!("claude mcp add --scope user hackbook -- {program} mcp"),
        codex: format!("codex mcp add hackbook -- {program} mcp"),
        opencode: format!("opencode mcp add hackbook --global -- {program} mcp"),
        opencode_json: format!("{{ \"mcp\": {{ \"servers\": {{ \"hackbook\": {{\n  \"type\": \"local\",\n  \"command\": [{quoted}, \"mcp\"] }} }} }} }}"),
        command: format!("{program} mcp"),
        json: format!("{{ \"mcpServers\": {{ \"hackbook\": {{\n  \"command\": {quoted},\n  \"args\": [\"mcp\"] }} }} }}"),
        passing,
    }
}

/// `None` if the program for agents is not beside this one.
#[tauri::command(async)]
pub fn for_agents() -> Option<Agents> {
    let program = std::env::current_exe().ok()?.with_file_name(format!("hackbook-cli{}", std::env::consts::EXE_SUFFIX));
    program.is_file().then(|| program.to_str().map(|path| agents(path, cfg!(windows))))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_one_word_in_the_terminal() {
        assert_eq!(agents("/opt/hackbook/hackbook-cli", false).claude_code, "claude mcp add --scope user hackbook -- /opt/hackbook/hackbook-cli mcp");
        assert_eq!(word("/home/a b/it's $(x)/hackbook-cli", false), r"'/home/a b/it'\''s $(x)/hackbook-cli'");
        assert_eq!(word(r"C:\Program Files\Hackbook\hackbook-cli.exe", true), "\"C:\\Program Files\\Hackbook\\hackbook-cli.exe\"");
        assert_eq!(agents("/a/hackbook-cli", false).codex, "codex mcp add hackbook -- /a/hackbook-cli mcp");
        let there = agents(r"C:\a b\hackbook-cli.exe", true);
        let others: serde_json::Value = serde_json::from_str(&there.json).unwrap();
        assert_eq!(others["mcpServers"]["hackbook"]["command"], r"C:\a b\hackbook-cli.exe");
        assert_eq!(there.opencode, "opencode mcp add hackbook --global -- \"C:\\a b\\hackbook-cli.exe\" mcp");
        // What OpenCode 2.3.2 writes itself after that line.
        let own: serde_json::Value = serde_json::from_str(&there.opencode_json).unwrap();
        assert_eq!(own, serde_json::json!({ "mcp": { "servers": { "hackbook": { "type": "local", "command": [r"C:\a b\hackbook-cli.exe", "mcp"] } } } }));
    }

    /// The program is inside the app, and the way to it stays the same only in a folder like Applications.
    #[test]
    fn a_mac_app_has_to_be_in_its_place_first() {
        let there = agents("/Users/a b/Applications/Hackbook.app/Contents/MacOS/hackbook-cli", false);
        assert_eq!((there.passing, there.command.as_str()), (false, "'/Users/a b/Applications/Hackbook.app/Contents/MacOS/hackbook-cli' mcp"));
        assert!(!agents("/Applications/Hackbook.app/Contents/MacOS/hackbook-cli", false).passing);
        for path in ["/private/var/folders/x1/T/AppTranslocation/6E1C-4B/d/Hackbook.app/Contents/MacOS/hackbook-cli", "/Volumes/SanDisk Ultra/Hackbook.app/Contents/MacOS/hackbook-cli"] {
            assert!(agents(path, false).passing, "{path}");
        }
    }

    #[test]
    fn downloads_in_use_are_not_called_none() {
        let root = std::env::temp_dir().join(format!("hackbook-kept-{}", std::process::id()));
        let folders = Folders::below(&root).unwrap();
        let turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = kept(&folders, None);
        assert!(now.busy && now.downloads.is_none());
        drop(turn);
        // Another test can have the downloads for a moment.
        let now = std::iter::repeat_with(|| kept(&folders, None)).find(|now| !now.busy).unwrap();
        assert!(now.downloads.is_none() && !now.files);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!([1, 859_000_000, 999_000_001, 1_250_000_000].map(size_text), ["1 MB", "859 MB", "1.0 GB", "1.2 GB"]);
    }
}
