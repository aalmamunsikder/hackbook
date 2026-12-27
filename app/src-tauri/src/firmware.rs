//! The restart into the BIOS, and the way back to the guide. The order of the steps and the note are in
//! `hackbook_host::firmware`.

use crate::commands::{root, Jobs, Pcs, Source};
use crate::why::not_now;
use hackbook_core::guide::{Line, Way};
use hackbook_core::make::{Failure, FailureKind};
use hackbook_core::pc;
use hackbook_desk::real::TURN;
use hackbook_desk::why::Visit;
use hackbook_host::firmware::{drop_note, into_bios, leave_note, take_note, Back, Firmware, From, MadeUp, May, Refused};
use hackbook_host::Folders;
use serde::Serialize;
use std::sync::{MutexGuard, TryLockError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::State;

/// The PC that is restarted. A debug build, and so every test, only ever gets a made-up one: the folder that
/// `HACKBOOK_BIOS` names, and without it one that can do nothing.
fn this_pc() -> Box<dyn Firmware> {
    if cfg!(debug_assertions) {
        return Box::new(MadeUp(std::env::var_os("HACKBOOK_BIOS").unwrap_or_else(|| "/nonexistent".into()).into()));
    }
    #[cfg(target_os = "linux")]
    return Box::new(logind::Logind);
    #[cfg(windows)]
    return Box::new(hackbook_host::ThisWindows);
    // In macOS there is no such way.
    #[cfg(not(any(target_os = "linux", windows)))]
    Box::new(MadeUp("/nonexistent".into()))
}

#[derive(Serialize)]
pub struct Open {
    /// Hackbook can restart this PC into the BIOS.
    possible: bool,
    /// What the system asks before it, or nothing.
    asks: Option<&'static str>,
    way: Way,
    /// The Windows recovery key, if there may be a Windows.
    key: Option<Line>,
}

fn asks(may: May) -> Option<&'static str> {
    match may {
        May::Asks if cfg!(windows) => Some("Windows first asks if you allow this. Choose Yes."),
        May::Asks => Some("Your system may ask for your password first."),
        May::Yes | May::No => None,
    }
}

/// How this PC gets into its BIOS. Without a number it is checked first. A report comes from another PC, so there is no way
/// to restart that one.
#[tauri::command(async)]
pub fn way_into_the_bios(pcs: State<Pcs>, pc: Option<usize>) -> Result<Open, String> {
    let source = pc.map(|pc| pcs.get(pc)).transpose()?;
    let ((way, key), here) = match source.as_deref() {
        Some(Source::Real(pc)) => (pc.way_into_the_bios(), !pc.opened),
        Some(Source::Sample(_)) => return Err("This is a sample PC.".into()),
        None => (pc::check(&root())?.way_into_the_bios(), true),
    };
    let may = if here { this_pc().may() } else { May::No };
    Ok(Open { possible: may != May::No, asks: asks(may), way, key })
}

fn now() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// Nothing may be half finished when the PC goes down. The guard keeps the next job from beginning in the last moment.
fn nothing_runs(jobs: &Jobs, visit: &Visit) -> Result<MutexGuard<'static, ()>, Failure> {
    not_now(jobs)?;
    let works = || Failure::new(FailureKind::Other, "Not now", "Hackbook is still working on files. Wait until it is finished, and then restart.");
    let turn = match TURN.try_lock() {
        Ok(turn) => turn,
        Err(TryLockError::Poisoned(turn)) => turn.into_inner(),
        Err(TryLockError::WouldBlock) => return Err(works()),
    };
    if visit.holds() || hackbook_efi::Writing::is_going_on() {
        return Err(works());
    }
    Ok(turn)
}

/// What became of the restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Went {
    Restarts,
    /// The person has said no to the question of the system. They can choose it again.
    NotAllowed,
    /// This PC can't do it, so the page shows the keys from now on.
    Refused,
}

/// Restarts this PC into the BIOS. Only after the person has said yes on the sheet about it. Unless it `Restarts`, nothing
/// has changed.
#[tauri::command(async)]
pub fn restart_into_the_bios(jobs: State<Jobs>, visit: State<Visit>, from: From) -> Result<Went, Failure> {
    let _turn = nothing_runs(&jobs, &visit)?;
    restart(this_pc().as_ref(), Folders::of_this_user().ok().as_ref(), from)
}

fn restart(pc: &dyn Firmware, folders: Option<&Folders>, from: From) -> Result<Went, Failure> {
    let folder = folders.map(|folders| &folders.temporary);
    // Before the restart, because afterwards nobody knows how long this program still runs.
    folder.inspect(|folder| leave_note(folder, now(), pc.up(), from));
    let done = into_bios(pc);
    if done.is_err() {
        folder.inspect(|folder| drop_note(folder));
    }
    match done {
        Ok(()) => Ok(Went::Restarts),
        Err(Refused::Person) => Ok(Went::NotAllowed),
        Err(Refused::System) => Ok(Went::Refused),
        Err(Refused::Busy) => Err(Failure::new(FailureKind::Other, "Not now", "Another program is still working, for example an update. Wait until it is finished, and then restart. Nothing was changed.")),
    }
}

/// The person has come back from the BIOS. Only the first question gets that answer.
#[tauri::command(async)]
pub fn back_from_the_bios() -> Option<Back> {
    take_note(&Folders::of_this_user().ok()?.temporary, now(), this_pc().up())
}

/// The part of Linux that starts and stops the PC: man org.freedesktop.login1.
#[cfg(target_os = "linux")]
mod logind {
    use gtk::gio::{bus_get_sync, BusType, Cancellable, DBusCallFlags};
    use gtk::glib::{Error, ToVariant, Variant};
    use hackbook_host::firmware::{up, Firmware, May, Refused};
    use std::time::Duration;

    pub struct Logind;

    const NAME: &str = "org.freedesktop.login1";
    const MANAGER: &str = "org.freedesktop.login1.Manager";
    const SHORT: i32 = 10_000;
    /// For a call that can ask for the password: G_MAXINT means no limit. Otherwise the PC could restart after Hackbook has
    /// said that it does not.
    const NO_LIMIT: i32 = i32::MAX;

    fn call(interface: &str, method: &str, with: Option<Variant>, may_ask: bool) -> Result<Variant, Error> {
        let bus = bus_get_sync(BusType::System, Cancellable::NONE)?;
        let (flags, limit) = if may_ask { (DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION, NO_LIMIT) } else { (DBusCallFlags::NONE, SHORT) };
        bus.call_sync(Some(NAME), "/org/freedesktop/login1", interface, method, with.as_ref(), None, flags, limit, Cancellable::NONE)
    }

    /// GLib puts the name of the error at the start of its text. A closed password window is "access denied".
    pub(super) fn refused(text: &str) -> Refused {
        if text.starts_with("GDBus.Error:org.freedesktop.DBus.Error.AccessDenied:") { Refused::Person } else { Refused::System }
    }

    /// The kinds of things that programs hold back at this moment: "shutdown:sleep". "shutdown" is also for a restart.
    fn held_back(property: &str) -> Option<String> {
        text(&call("org.freedesktop.DBus.Properties", "Get", Some((MANAGER, property).to_variant()), false).ok()?)
    }

    pub(super) fn text(answer: &Variant) -> Option<String> {
        answer.get::<(Variant,)>()?.0.get()
    }

    pub(super) fn holds_restarts(kinds: &str) -> bool {
        kinds.split(':').any(|kind| kind == "shutdown")
    }

    impl Firmware for Logind {
        fn may(&self) -> May {
            let answer = call(MANAGER, "CanRebootToFirmwareSetup", None, false).ok().and_then(|answer| answer.get::<(String,)>());
            answer.map_or(May::No, |(answer,)| May::of_logind(&answer))
        }

        /// The second kind came with systemd 257, so its absence says nothing.
        fn blocked(&self) -> Option<bool> {
            let strong = held_back("BlockInhibited")?;
            Some(holds_restarts(&strong) || held_back("BlockWeakInhibited").is_some_and(|weak| holds_restarts(&weak)))
        }

        /// Taking it back never asks for a password. The person has just said no, or could not know what it is for.
        fn aim(&self, bios: bool) -> Result<(), Refused> {
            call(MANAGER, "SetRebootToFirmwareSetup", Some((bios,).to_variant()), bios).map(|_| ()).map_err(|error| refused(error.message()))
        }

        fn restart(&self) -> Result<(), Refused> {
            call(MANAGER, "Reboot", Some((true,).to_variant()), true).map(|_| ()).map_err(|error| refused(error.message()))
        }

        fn up(&self) -> Option<Duration> {
            up()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn made_up(answer: &str) -> (PathBuf, Folders, MadeUp) {
        let folder = std::env::temp_dir().join(format!("hackbook-restart-{answer}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("answer"), answer).unwrap();
        (folder.clone(), Folders::below(&folder.join("hackbook")).unwrap(), MadeUp(folder))
    }

    /// The most important one: nothing in a test can restart the PC that runs it.
    #[test]
    fn a_test_never_gets_the_real_pc() {
        assert!(std::env::var_os("HACKBOOK_BIOS").is_none());
        let pc = this_pc();
        assert_eq!((pc.may(), into_bios(pc.as_ref())), (May::No, Err(Refused::System)));
    }

    #[test]
    fn the_way_back_leads_to_the_same_page_only_after_a_restart() {
        for from in [From::Guide, From::Answer] {
            let (folder, folders, pc) = made_up("yes");
            assert_eq!(restart(&pc, Some(&folders), from).unwrap(), Went::Restarts);
            assert_eq!(take_note(&folders.temporary, now(), pc.up()), Some(Back { from, restarted: true, soon: true }));
            std::fs::remove_dir_all(folder).unwrap();
        }
        for (answer, went) in [("stuck", Some(Went::Refused)), ("closed", Some(Went::NotAllowed)), ("busy", None), ("later", None)] {
            let (folder, folders, pc) = made_up(answer);
            let done = restart(&pc, Some(&folders), From::Guide);
            assert_eq!(done.as_ref().ok(), went.as_ref(), "{answer}");
            assert!(done.err().is_none_or(|failure| failure.body.contains("an update")));
            assert_eq!(take_note(&folders.temporary, now(), pc.up()), None, "{answer}");
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_words_of_logind_are_read() {
        use logind::holds_restarts;
        assert!(holds_restarts("shutdown") && holds_restarts("sleep:shutdown:idle"));
        let answer = (gtk::glib::ToVariant::to_variant("shutdown:sleep"),);
        assert_eq!(logind::text(&gtk::glib::ToVariant::to_variant(&answer)).as_deref(), Some("shutdown:sleep"));
        assert_eq!(logind::refused("GDBus.Error:org.freedesktop.DBus.Error.AccessDenied: Access denied"), Refused::Person);
        assert_eq!(logind::refused("GDBus.Error:org.freedesktop.DBus.Error.NoReply: AccessDenied"), Refused::System);
        assert!(!holds_restarts("") && !holds_restarts("handle-power-key:handle-suspend-key:sleep"));
    }

    #[test]
    fn a_pc_with_work_going_on_is_not_restarted() {
        use crate::commands::JobEvent;
        let (jobs, visit) = (Jobs::default(), Visit::default());
        let stick = jobs.start_stick(Default::default(), JobEvent::tasks(&["a"]), tauri::ipc::Channel::new(|_| Ok(()))).unwrap();
        assert!(nothing_runs(&jobs, &visit).is_err_and(|failure| failure.body.contains("USB stick is being made")));
        stick.end(JobEvent::Failed(Failure::new(FailureKind::Stick, "a", "b")));
        let turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Another thread, as in the program: the same one must not ask twice.
        let refused = std::thread::scope(|scope| scope.spawn(|| nothing_runs(&jobs, &visit).err()).join().unwrap());
        drop(turn);
        assert!(refused.is_some_and(|failure| failure.body.contains("still working")));
    }

    #[test]
    fn only_a_system_that_asks_is_announced() {
        assert!(asks(May::Asks).is_some() && asks(May::Yes).is_none() && asks(May::No).is_none());
    }
}
