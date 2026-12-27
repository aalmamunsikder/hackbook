//! Restarting this PC right into its BIOS, and the note that brings the person back to the guide.
//!
//! [`into_bios`] is the only way to a restart. It works with a [`Firmware`]: `crate::ThisWindows`, logind on Linux
//! (`src-tauri/src/firmware.rs`, because the connection to it is there), or [`MadeUp`] in every test and debug build.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum May {
    Yes,
    /// The system asks the person first: for a password, or for a yes.
    Asks,
    /// The PC can't do it, the person may not, or nobody could tell.
    No,
}

impl May {
    /// What `CanRebootToFirmwareSetup` of logind answers (man org.freedesktop.login1): "yes", "challenge", "no" or "na".
    /// Every other word is a no.
    pub fn of_logind(answer: &str) -> May {
        match answer {
            "yes" => May::Yes,
            "challenge" => May::Asks,
            _ => May::No,
        }
    }
}

/// Why the PC did not restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The person has not allowed it, or has closed the question of the system.
    Person,
    /// Another program holds restarts back, for example while it installs updates.
    Busy,
    /// The PC can't do it, or nobody could tell why.
    System,
}

/// This PC, or a made-up one. A step is `Ok` only if the system has accepted it.
pub trait Firmware {
    /// Asks only. Nothing changes.
    fn may(&self) -> May;
    /// Whether another program holds restarts back at this moment. `None` if nobody can tell.
    fn blocked(&self) -> Option<bool>;
    /// The next start opens the BIOS, or, with `false`, the usual system again.
    fn aim(&self, bios: bool) -> Result<(), Refused>;
    fn restart(&self) -> Result<(), Refused>;
    /// How long the system has been running. Time asleep counts.
    fn up(&self) -> Option<Duration>;
}

/// Restarts into the BIOS. If it is refused, nothing has changed, and a later restart leads to the usual system.
/// Only after the person has said yes to exactly this.
///
/// A system can let a password override another program that holds restarts back. A person who types it can't know that an
/// update would be cut off, so such a program is asked for first, and once more after the person had time to type.
pub fn into_bios(pc: &dyn Firmware) -> Result<(), Refused> {
    if pc.may() == May::No {
        return Err(Refused::System);
    }
    let free = || match pc.blocked() {
        Some(false) => Ok(()),
        Some(true) => Err(Refused::Busy),
        None => Err(Refused::System),
    };
    free()?;
    let done = pc.aim(true).and_then(|()| free()).and_then(|()| pc.restart());
    if done.is_err() {
        // Also if the first step has failed: it can have had an effect all the same.
        let _ = pc.aim(false);
    }
    done
}

/// The running system was surely started without UEFI, so it does not start any more once CSM is off.
/// `root`: the top of a Linux system, for tests.
pub fn started_the_old_way(root: &Path) -> bool {
    if cfg!(target_os = "linux") {
        return root.join("sys/firmware").is_dir() && !root.join("sys/firmware/efi").exists();
    }
    #[cfg(any(windows, hackbook_check_windows))]
    return crate::firmware_windows::started_the_old_way();
    #[cfg(not(any(windows, hackbook_check_windows)))]
    false
}

/// How long this system has been running.
pub fn up() -> Option<Duration> {
    #[cfg(target_os = "linux")]
    return seconds_up(&fs::read_to_string("/proc/uptime").ok()?);
    #[cfg(windows)]
    return Some(crate::firmware_windows::up());
    #[cfg(not(any(target_os = "linux", windows)))]
    None
}

/// "5025.11 9820.66": the first number.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn seconds_up(text: &str) -> Option<Duration> {
    Duration::try_from_secs_f64(text.split_whitespace().next()?.parse().ok()?).ok()
}

/// What Windows is asked to run as administrator, for `cmd.exe` in this folder of the system.
///
/// `/fw`: "causes the next restart to go to the firmware user interface", and `/a` with `/fw`: "to clear any pending boots
/// to firmware" (learn.microsoft.com/windows-server/administration/windows-commands/shutdown). The page does not name
/// the rights. They are needed because this is a value of the firmware, and by default only administrators may change those
/// ("Modify firmware environment values" in the security policy settings).
///
/// People report that the first try can end with error 203 and the second works. No page of Microsoft says so. If both fail, nothing stays behind.
/// All of it is one command, because Windows asks the person for each program.
#[cfg_attr(not(any(windows, hackbook_check_windows)), allow(dead_code))]
pub(crate) fn windows_command(system: &str) -> String {
    let shutdown = format!("{system}\\shutdown.exe");
    let restart = format!("{shutdown} /r /fw /t 0");
    format!("/d /c \"{restart} || {restart} || ({shutdown} /a /fw & exit 1)\"")
}

/// A PC in a folder, for tests. It never does anything but write into that folder: `calls` has what it was asked to do,
/// and `next` what its next start opens. `answer` says how it reacts: yes, asks, no, closed (it asks, and the person closes
/// the question), busy (an update is going on), later (one begins after the first step), or stuck, which accepts the first
/// step and refuses the restart. Without that file it can't do anything.
pub struct MadeUp(pub PathBuf);

impl MadeUp {
    fn answer(&self) -> String {
        fs::read_to_string(self.0.join("answer")).unwrap_or_default().trim().to_owned()
    }

    fn note(&self, call: &str) {
        let file = fs::OpenOptions::new().create(true).append(true).open(self.0.join("calls"));
        let _ = file.and_then(|mut file| writeln!(file, "{call}"));
    }

    fn write(&self, name: &str, text: &str) -> bool {
        fs::write(self.0.join(name), text).is_ok()
    }
}

impl Firmware for MadeUp {
    fn may(&self) -> May {
        match self.answer().as_str() {
            "yes" | "stuck" | "busy" | "later" => May::Yes,
            "asks" | "closed" => May::Asks,
            _ => May::No,
        }
    }

    fn blocked(&self) -> Option<bool> {
        let begun = || fs::read_to_string(self.0.join("calls")).is_ok_and(|calls| calls.ends_with("aim at the BIOS\n"));
        Some(match self.answer().as_str() {
            "busy" => true,
            "later" => begun(),
            _ => false,
        })
    }

    fn aim(&self, bios: bool) -> Result<(), Refused> {
        self.note(if bios { "aim at the BIOS" } else { "take it back" });
        if bios && self.answer() == "closed" {
            return Err(Refused::Person);
        }
        self.write("next", if bios { "BIOS" } else { "system" }).then_some(()).ok_or(Refused::System)
    }

    fn restart(&self) -> Result<(), Refused> {
        self.note("restart");
        // Then it has only just started.
        (self.answer() != "stuck" && self.write("up", "30")).then_some(()).ok_or(Refused::System)
    }

    fn up(&self) -> Option<Duration> {
        seconds_up(&fs::read_to_string(self.0.join("up")).unwrap_or_else(|_| "9000".into()))
    }
}

/// The page that the person was sent into the BIOS from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum From {
    #[default]
    Guide,
    /// macOS had stopped, and the page has named one setting to try.
    Answer,
}

/// The person has been in the BIOS and is back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Back {
    pub from: From,
    /// The system has really started again since then. Only then something in the BIOS can be different.
    pub restarted: bool,
    /// It was a moment ago, so the person is still at this step.
    pub soon: bool,
}

const NOTE: &str = "into-the-bios";
const ANSWER: &str = "answer";
/// Longer than anybody needs for some settings, and shorter than an installation of macOS.
const SOON: Duration = Duration::from_secs(60 * 60);
/// Clocks are set when a PC starts, and reading them takes a moment.
const UNSURE: Duration = Duration::from_secs(60);

/// Written right before the restart. It holds the time, how long the system had been running, and the page.
/// `folder` is [`crate::Folders::temporary`], and `now` counts from 1970.
pub fn leave_note(folder: &Path, now: Duration, up: Option<Duration>, from: From) {
    let up = up.map_or("-".into(), |up| up.as_secs().to_string());
    let text = format!("{} {up} {}", now.as_secs(), if from == From::Answer { ANSWER } else { "guide" });
    // Without it, Hackbook opens at its usual page. That is no reason not to restart.
    let _ = fs::write(folder.join(NOTE), text);
}

/// The PC did not restart.
pub fn drop_note(folder: &Path) {
    let _ = fs::remove_file(folder.join(NOTE));
}

/// Reads the note. It counts only once.
pub fn take_note(folder: &Path, now: Duration, up: Option<Duration>) -> Option<Back> {
    let text = fs::read_to_string(folder.join(NOTE)).ok()?;
    drop_note(folder);
    let mut words = text.split_whitespace();
    let mut number = || words.next().and_then(|number| number.parse().ok()).map(Duration::from_secs);
    let (then, up_then) = (number()?, number());
    let from = if words.next() == Some(ANSWER) { From::Answer } else { From::Guide };
    // Without a restart it would have been running since then.
    let restarted = up.zip(up_then).is_some_and(|(up, up_then)| up < up_then || up + UNSURE < up_then + now.saturating_sub(then));
    // A clock that was set back says nothing.
    let soon = now.checked_sub(then).or(up).is_some_and(|passed| passed <= SOON);
    Some(Back { from, restarted, soon })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(answer: &str) -> Folder {
            let folder = std::env::temp_dir().join(format!("hackbook-bios-{}", crate::random_name().unwrap()));
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("answer"), answer).unwrap();
            Folder(folder)
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join(name)).unwrap_or_default()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_pc_that_may_goes_into_the_bios() {
        for answer in ["yes", "asks"] {
            let folder = Folder::new(answer);
            assert_eq!(into_bios(&MadeUp(folder.0.clone())), Ok(()));
            assert_eq!((folder.read("calls").as_str(), folder.read("next").as_str()), ("aim at the BIOS\nrestart\n", "BIOS"));
        }
    }

    /// Otherwise the next restart, maybe days later, would surprise the person with the BIOS.
    #[test]
    fn a_refused_restart_leaves_nothing_behind() {
        let folder = Folder::new("stuck");
        assert_eq!(into_bios(&MadeUp(folder.0.clone())), Err(Refused::System));
        assert_eq!((folder.read("calls").as_str(), folder.read("next").as_str()), ("aim at the BIOS\nrestart\ntake it back\n", "system"));
        let folder = Folder::new("closed");
        assert_eq!(into_bios(&MadeUp(folder.0.clone())), Err(Refused::Person));
        assert_eq!((folder.read("calls").as_str(), folder.read("next").as_str()), ("aim at the BIOS\ntake it back\n", "system"));
    }

    /// A system that installs updates may not go down, whatever the person types.
    #[test]
    fn another_program_can_hold_the_restart_back() {
        let folder = Folder::new("busy");
        assert_eq!((into_bios(&MadeUp(folder.0.clone())), folder.read("calls").as_str()), (Err(Refused::Busy), ""));
        // It began while the person was typing the password.
        let folder = Folder::new("later");
        assert_eq!(into_bios(&MadeUp(folder.0.clone())), Err(Refused::Busy));
        assert_eq!((folder.read("calls").as_str(), folder.read("next").as_str()), ("aim at the BIOS\ntake it back\n", "system"));
    }

    #[test]
    fn a_pc_that_says_no_is_not_asked_to_do_anything() {
        for answer in ["no", "", "something else"] {
            let folder = Folder::new(answer);
            assert_eq!(into_bios(&MadeUp(folder.0.clone())), Err(Refused::System));
            assert_eq!(folder.read("calls"), "");
        }
        assert_eq!(MadeUp("/nonexistent".into()).may(), May::No);
    }

    #[test]
    fn the_first_step_that_fails_is_taken_back_too() {
        struct Slow(std::cell::RefCell<Vec<String>>, Option<bool>);
        impl Firmware for Slow {
            fn may(&self) -> May { May::Asks }
            fn blocked(&self) -> Option<bool> { self.1 }
            fn aim(&self, bios: bool) -> Result<(), Refused> {
                self.0.borrow_mut().push(format!("aim {bios}"));
                if bios { Err(Refused::System) } else { Ok(()) }
            }
            fn restart(&self) -> Result<(), Refused> { self.0.borrow_mut().push("restart".into()); Ok(()) }
            fn up(&self) -> Option<Duration> { None }
        }
        let pc = Slow(Default::default(), Some(false));
        assert_eq!(into_bios(&pc), Err(Refused::System));
        assert_eq!(*pc.0.borrow(), ["aim true", "aim false"]);
        // Nobody can tell if another program is at work, so nothing begins.
        let pc = Slow(Default::default(), None);
        assert_eq!((into_bios(&pc), pc.0.borrow().len()), (Err(Refused::System), 0));
    }

    #[test]
    fn only_a_clear_yes_of_logind_counts() {
        assert_eq!((May::of_logind("yes"), May::of_logind("challenge")), (May::Yes, May::Asks));
        for no in ["no", "na", "inhibited", "", "YES"] {
            assert_eq!(May::of_logind(no), May::No, "{no}");
        }
    }

    #[test]
    fn windows_gets_one_command_that_cleans_up_behind_itself() {
        assert_eq!(
            windows_command("C:\\Windows\\System32"),
            "/d /c \"C:\\Windows\\System32\\shutdown.exe /r /fw /t 0 || C:\\Windows\\System32\\shutdown.exe /r /fw /t 0 || (C:\\Windows\\System32\\shutdown.exe /a /fw & exit 1)\""
        );
    }

    #[test]
    fn the_note_counts_once_and_knows_a_real_restart() {
        const MINUTE: u64 = 60;
        let folder = Folder::new("");
        let secs = Duration::from_secs;
        let back = |up_then: Option<u64>, passed: i64, up: Option<u64>| {
            leave_note(&folder.0, secs(1_000_000), up_then.map(secs), From::Guide);
            take_note(&folder.0, secs(1_000_000_u64.saturating_add_signed(passed)), up.map(secs)).unwrap()
        };
        let is = |restarted, soon| Back { from: From::Guide, restarted, soon };
        assert_eq!(back(Some(9_000), 5 * 60, Some(MINUTE)), is(true, true));
        // The PC had only just been turned on, and the person takes longer than that.
        assert_eq!(back(Some(MINUTE), 20 * 60, Some(5 * MINUTE)), is(true, true));
        // Closed and opened again without a restart.
        assert_eq!(back(Some(9_000), 60, Some(9_060)), is(false, true));
        assert_eq!(back(Some(9_000), 3 * 3600, Some(MINUTE)), is(true, false));
        // The clock was set back.
        assert_eq!(back(Some(9_000), -7200, Some(MINUTE)), is(true, true));
        // Nobody could tell, so nothing is said about it.
        assert_eq!(back(None, 60, Some(MINUTE)), is(false, true));
        assert_eq!(take_note(&folder.0, secs(1_000_000), None), None, "it counts once");
        // It remembers the page, also if nobody can tell how long the system had been running.
        for up in [Some(secs(9_000)), None] {
            leave_note(&folder.0, secs(1_000_000), up, From::Answer);
            assert_eq!(take_note(&folder.0, secs(1_000_060), Some(secs(30))), Some(Back { from: From::Answer, ..is(up.is_some(), true) }));
        }
        leave_note(&folder.0, secs(1), None, From::Guide);
        drop_note(&folder.0);
        assert_eq!(take_note(&folder.0, secs(2), None), None);
        fs::write(folder.0.join(NOTE), "not a number").unwrap();
        assert_eq!(take_note(&folder.0, secs(2), None), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_start_without_uefi_is_seen() {
        let folder = Folder::new("");
        assert!(!started_the_old_way(&folder.0), "nobody can tell");
        fs::create_dir_all(folder.0.join("sys/firmware/acpi")).unwrap();
        assert!(started_the_old_way(&folder.0));
        fs::create_dir(folder.0.join("sys/firmware/efi")).unwrap();
        assert!(!started_the_old_way(&folder.0));
    }

    #[test]
    fn the_time_since_the_start_is_read() {
        assert_eq!(seconds_up("5025.11 9820.66\n"), Some(Duration::from_millis(5_025_110)));
        assert_eq!((seconds_up(""), seconds_up("-3 1"), seconds_up("a")), (None, None, None));
        assert!(!cfg!(target_os = "linux") || up().is_some());
    }
}
