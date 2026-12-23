//! The part that runs as administrator. Keep it small: it reads one fixed folder, writes to
//! its output, and ends.

use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::time::Duration;

use hackbook_prepare::{AcpiTables, TableFolder, TablesError};

use crate::frames;

/// The only argument of the helper. It is also in the polkit policy.
pub const HELPER_ARGUMENT: &str = "--hackbook-read-tables";

/// Reading takes far less than a second. After this time the helper ends itself, because
/// the app has no right to stop a program of the administrator.
const LONGEST: Duration = Duration::from_secs(20);

/// Call this first in `main`, before any window library is touched. After `true`, the
/// program has done its work as the helper and must end.
pub fn run_helper_if_asked() -> bool {
    match asked(std::env::args_os().skip(1)) {
        Asked::No => return false,
        Asked::Wrongly => {}
        Asked::Yes => {
            let _ = std::thread::Builder::new().spawn(|| {
                std::thread::sleep(LONGEST);
                std::process::exit(1);
            });
            // An error means that nobody listens any more, so there is nobody to tell.
            let tables = TableFolder::live(TableFolder::LINUX);
            let _ = serve(&tables, &mut io::stdout().lock(), &|| nobody_listens(&io::stdout()));
        }
    }
    true
}

/// The window must not run with these rights. False on systems other than Linux, where we
/// don't look yet.
pub fn is_administrator() -> bool {
    #[cfg(target_os = "linux")]
    {
        rustix::process::geteuid().is_root()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    No,
    Yes,
    /// With something else beside it. Do nothing, and above all open no window.
    Wrongly,
}

pub(crate) fn asked(arguments: impl Iterator<Item = OsString>) -> Asked {
    let arguments: Vec<OsString> = arguments.collect();
    match arguments.as_slice() {
        [only] if only == HELPER_ARGUMENT => Asked::Yes,
        all if all.iter().any(|one| one == OsStr::new(HELPER_ARGUMENT)) => Asked::Wrongly,
        _ => Asked::No,
    }
}

/// `TableFolder` brings the limits, and leaves out what we must not read.
pub(crate) fn serve(tables: &dyn AcpiTables, out: &mut dyn Write, gone: &dyn Fn() -> bool) -> io::Result<()> {
    frames::write_start(out)?;
    match tables.read(gone) {
        Ok(pc) => frames::write_tables(out, &pc.tables),
        Err(TablesError::Cancelled) => Ok(()),
        Err(error) => frames::write_error(out, error),
    }
}

/// The app has closed its end of our output.
#[cfg(target_os = "linux")]
pub(crate) fn nobody_listens(out: &impl std::os::fd::AsFd) -> bool {
    use rustix::event::{poll, PollFd, PollFlags, Timespec};
    let mut wait = [PollFd::new(out, PollFlags::empty())];
    let _ = poll(&mut wait, Some(&Timespec { tv_sec: 0, tv_nsec: 0 }));
    wait[0].revents().intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL)
}

#[cfg(not(target_os = "linux"))]
fn nobody_listens(_: &io::Stdout) -> bool {
    false
}
