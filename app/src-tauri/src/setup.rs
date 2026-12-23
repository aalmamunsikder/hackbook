//! The setup for Windows. The file that people download is Hackbook itself with the usual installer attached to its
//! end (see `tools/setup.py`). This window asks and shows, and the installer does the work without a window of its own.
//! It also makes the shortcuts and the entry under Apps, with which Windows removes Hackbook again.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};

use hackbook_fetch::AppVersion;
use serde::Serialize;
use tauri::{Manager, State};

/// The last bytes of a setup. Before them are 8 bytes with the size of the installer.
const MARK: &[u8; 16] = b"Hackbook setup 1";
const END: u64 = 24;
const WINDOW: crate::frame::Size = crate::frame::Size { usual: (680.0, 440.0), least: (680.0, 440.0) };

/// Where Hackbook comes from in this window.
pub enum Setup {
    /// The installer at the end of this file.
    Attached { file: PathBuf, at: u64, size: u64 },
    /// Test builds only show the pages. The word says what is found: "new", "running", "fails" or a version.
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    MadeUp(String),
}

/// The installer runs, so the window stays.
#[derive(Default)]
struct Busy(AtomicBool);

/// What went wrong, for the person.
#[derive(Debug, Serialize)]
pub struct Trouble {
    title: &'static str,
    body: String,
}

fn trouble(title: &'static str, body: impl Into<String>) -> Trouble {
    Trouble { title, body: body.into() }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct About {
    version: &'static str,
    /// "40 MB", what Hackbook takes on the drive.
    size: String,
    /// The version that is on this PC.
    here: Option<String>,
    /// How that one compares with this one: "older", "same" or "newer".
    age: Option<&'static str>,
}

/// Is there an installer at the end of this program?
pub fn find() -> Option<Setup> {
    if cfg!(debug_assertions) {
        if let Ok(word) = std::env::var("HACKBOOK_SETUP") {
            return Some(Setup::MadeUp(word));
        }
    }
    let file = std::env::current_exe().ok()?;
    let (at, size) = attached(&mut File::open(&file).ok()?)?;
    Some(Setup::Attached { file, at, size })
}

/// Where the installer starts, and its size.
fn attached(file: &mut (impl Read + Seek)) -> Option<(u64, u64)> {
    let end = file.seek(SeekFrom::End(0)).ok()?.checked_sub(END)?;
    file.seek(SeekFrom::Start(end)).ok()?;
    let mut last = [0; END as usize];
    file.read_exact(&mut last).ok()?;
    let (size, mark) = last.split_at(8);
    let size = u64::from_le_bytes(size.try_into().ok()?);
    let at = end.checked_sub(size).filter(|at| size > 0 && *at > 0)?;
    (mark == MARK).then_some((at, size))
}

/// Runs the whole setup. The answer is what the program ends with.
pub fn run(setup: Setup, mut context: tauri::Context) -> i32 {
    let words: Vec<_> = std::env::args_os().skip(1).collect();
    let silent = words.iter().any(|word| word == "/S");
    // Without a window for an administrator's script. And without the part of Windows that draws our window,
    // the installer shows its own, and gets that part from Microsoft.
    if let Setup::Attached { .. } = setup {
        if silent || tauri::webview_version().is_err() {
            return setup.install(&words).ok().and_then(|end| end.code()).unwrap_or(1);
        }
    }
    if let Some(window) = context.config_mut().app.windows.first_mut() {
        window.url = tauri::WebviewUrl::App("setup.html".into());
        window.title = "Set up Hackbook".into();
        (window.width, window.height) = WINDOW.usual;
        (window.min_width, window.min_height) = (None, None);
        window.resizable = false;
        window.maximizable = false;
    }
    let made = tauri::Builder::default()
        .manage(setup)
        .manage(Busy::default())
        .setup(|app| {
            crate::frame::prepare(app, WINDOW)?;
            Ok(crate::frame::never_hidden(app)?)
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.state::<Busy>().0.load(Ordering::Acquire) {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![crate::commands::ready, setup_about, setup_install, setup_open])
        .run(context);
    i32::from(made.is_err())
}

impl Setup {
    /// Takes the installer out, starts it and waits for its end.
    fn install(&self, words: &[std::ffi::OsString]) -> io::Result<ExitStatus> {
        let Setup::Attached { file, at, size } = self else { return Err(io::ErrorKind::Unsupported.into()) };
        let random = hackbook_host::fresh_random().map_err(|_| io::Error::from(io::ErrorKind::Other))?;
        let folder = std::env::temp_dir().join(format!("hackbook-setup-{:016x}", u64::from_le_bytes(random[..8].try_into().unwrap_or_default())));
        // A new folder, so nobody else has put a file with this name there.
        fs::create_dir(&folder)?;
        let done = (|| {
            let program = folder.join("Hackbook-installer.exe");
            let mut from = File::open(file)?;
            from.seek(SeekFrom::Start(*at))?;
            let mut to = OpenOptions::new().write(true).create_new(true).open(&program)?;
            if io::copy(&mut from.take(*size), &mut to)? != *size {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            to.sync_all()?;
            drop(to);
            Command::new(&program).args(words).status()
        })();
        let _ = fs::remove_dir_all(&folder);
        done
    }
}

/// What the entry under Apps says about the Hackbook on this PC: its version and its folder.
#[cfg(windows)]
fn installed() -> Option<(String, PathBuf)> {
    let entry = |name| hackbook_host::own_setting(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Hackbook", name);
    let folder = PathBuf::from(entry("InstallLocation")?.trim_matches('"'));
    folder.join(PROGRAM).is_file().then_some((entry("DisplayVersion")?, folder))
}

#[cfg(not(windows))]
fn installed() -> Option<(String, PathBuf)> {
    None
}

const PROGRAM: &str = "hackbook.exe";

/// Windows does not let anybody write to a program that runs.
fn runs(program: &Path) -> bool {
    program.is_file() && OpenOptions::new().append(true).open(program).is_err()
}

fn size_text(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(10_000_000) * 10)
}

fn compare(here: Option<&str>) -> Option<&'static str> {
    let (here, ours) = (here?.parse::<AppVersion>().ok()?, env!("CARGO_PKG_VERSION").parse().ok()?);
    Some(match here.cmp(&ours) {
        std::cmp::Ordering::Less => "older",
        std::cmp::Ordering::Equal => "same",
        std::cmp::Ordering::Greater => "newer",
    })
}

#[tauri::command(async)]
fn setup_about(setup: State<Setup>) -> About {
    let (size, here) = match &*setup {
        // The window's program is the most of it, and the one for agents is a little smaller.
        Setup::Attached { at, .. } => (at.saturating_mul(2), installed().map(|(version, _)| version)),
        Setup::MadeUp(word) => (38_000_000, word.starts_with(|c: char| c.is_ascii_digit()).then(|| word.clone())),
    };
    About { version: env!("CARGO_PKG_VERSION"), size: size_text(size), age: compare(here.as_deref()), here }
}

/// `shortcut`: the person wants one on the desktop.
#[tauri::command(async)]
fn setup_install(app: tauri::AppHandle, setup: State<Setup>, busy: State<Busy>, shortcut: bool) -> Result<(), Trouble> {
    busy.0.store(true, Ordering::Release);
    let done = install(&app, &setup, shortcut);
    busy.0.store(false, Ordering::Release);
    done
}

fn install(app: &tauri::AppHandle, setup: &Setup, shortcut: bool) -> Result<(), Trouble> {
    const FAILED: &str = "Hackbook could not be installed";
    let in_use = || trouble("Hackbook is still open", "Close Hackbook, and also the AI agent if one is connected to it. Then try again.");
    if let Setup::MadeUp(word) = setup {
        std::thread::sleep(std::time::Duration::from_millis(1200));
        return match word.as_str() {
            "running" => Err(in_use()),
            "fails" => Err(trouble(FAILED, "Nothing was changed. Check that the drive has room, and try again.")),
            _ => Ok(()),
        };
    }
    if let Some((_, folder)) = installed() {
        if [PROGRAM, "hackbook-cli.exe"].iter().any(|name| runs(&folder.join(name))) {
            return Err(in_use());
        }
    }
    let link = app.path().desktop_dir().ok().map(|desktop| desktop.join("Hackbook.lnk"));
    let had = link.as_ref().is_some_and(|link| link.exists());
    let end = setup.install(&["/S".into()]);
    if !end.is_ok_and(|end| end.success()) || installed().is_none_or(|(version, _)| version != env!("CARGO_PKG_VERSION")) {
        return Err(trouble(FAILED, "Check that the drive has room, and that no security program holds the installer back. Then try again."));
    }
    // The installer always makes one. A link that was there before stays.
    if let Some(link) = link.filter(|_| !shortcut && !had) {
        let _ = fs::remove_file(link);
    }
    Ok(())
}

#[tauri::command(async)]
fn setup_open(app: tauri::AppHandle, setup: State<Setup>) -> Result<(), Trouble> {
    if let Setup::Attached { .. } = &*setup {
        let started = installed().is_some_and(|(_, folder)| Command::new(folder.join(PROGRAM)).current_dir(&folder).spawn().is_ok());
        if !started {
            return Err(trouble("Hackbook did not open", "Open it from the Start menu."));
        }
    }
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn setup(program: &[u8], installer: &[u8], size: u64, mark: &[u8]) -> Option<(u64, u64)> {
        attached(&mut Cursor::new([program, installer, &size.to_le_bytes(), mark].concat()))
    }

    #[test]
    fn the_installer_is_found_only_in_a_whole_setup() {
        assert_eq!(setup(b"program", b"installer", 9, MARK), Some((7, 9)));
        for (size, mark) in [(9, b"Hackbook setup 2"), (0, MARK), (16, MARK), (17, MARK), (u64::MAX, MARK)] {
            assert_eq!(setup(b"program", b"installer", size, mark), None, "{size}");
        }
        assert_eq!(attached(&mut Cursor::new(b"short")), None);
        assert_eq!(attached(&mut File::open(std::env::current_exe().unwrap()).unwrap()), None);
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert_eq!([None, Some("0.0.9"), Some(env!("CARGO_PKG_VERSION")), Some("10.0.0"), Some("x")].map(compare), [None, Some("older"), Some("same"), Some("newer"), None]);
        assert_eq!([1, 38_000_000, 40_000_001].map(size_text), ["10 MB", "40 MB", "50 MB"]);
    }
}
