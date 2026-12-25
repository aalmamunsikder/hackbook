//! The app's side of the helper: asks for the password through `pkexec`, and reads the answer.
//! On Windows it asks the system directly.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use hackbook_prepare::{AcpiTables, PcTables, TablesError};
use hackbook_types::Tri;

/// Why there are no tables. [`crate::texts`] has the words for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AdminError {
    /// The person closed the password window. That is a decision, not a fault.
    #[error("the password window was closed")]
    Declined,
    /// Wrong passwords, or this user may never do this.
    #[error("the system did not give administrator rights")]
    NotAllowed,
    /// `pkexec` or polkit is missing, or the desktop has nothing that asks for a password.
    #[error("this system can't show a password window")]
    NoPasswordWindow,
    #[error("the helper could not be started")]
    CouldNotStart,
    #[error("the answer of the helper is damaged")]
    Broken,
    /// Counted from the moment when the password was right.
    #[error("the helper took too long")]
    TooSlow,
    #[error("stopped")]
    Stopped,
    /// The helper ran, but could not read the tables.
    #[error("the helper found no usable tables: {0}")]
    Tables(TablesError),
    /// Only on Windows, which shows some tables only in part. A part is never used.
    #[error("the system did not hand over all tables")]
    Incomplete,
    #[error("reading the tables is not possible on this system yet")]
    NotYet,
}

/// The nearest answer that `hackbook-prepare` has. Use [`AdminTables::ask`] for the exact one.
impl From<AdminError> for TablesError {
    fn from(error: AdminError) -> Self {
        match error {
            AdminError::Declined
            | AdminError::NotAllowed
            | AdminError::NoPasswordWindow
            | AdminError::CouldNotStart => TablesError::NeedsRights,
            AdminError::Broken | AdminError::Incomplete => TablesError::Disk(io::ErrorKind::InvalidData),
            AdminError::TooSlow => TablesError::Disk(io::ErrorKind::TimedOut),
            AdminError::Stopped => TablesError::Cancelled,
            AdminError::Tables(error) => error,
            AdminError::NotYet => TablesError::NotRead,
        }
    }
}

/// The live tables of this PC. Each reading opens a password window, so read once and keep
/// the [`PcTables`].
#[derive(Clone)]
pub struct AdminTables {
    /// `None` if this system has no `pkexec`.
    pkexec: Option<PathBuf>,
    program: PathBuf,
}

/// Without the paths, which can contain the user's name.
impl fmt::Debug for AdminTables {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AdminTables")
    }
}

/// Fixed places, so that a changed `PATH` can't give us another program. The last one is NixOS.
const PKEXEC: [&str; 2] = ["/usr/bin/pkexec", "/run/wrappers/bin/pkexec"];

impl AdminTables {
    /// Uses this very program as the helper. Its `main` must call
    /// [`crate::run_helper_if_asked`] first.
    pub fn of_this_app() -> Result<Self, AdminError> {
        let program = std::env::current_exe().map_err(|_| AdminError::CouldNotStart)?;
        let pkexec = PKEXEC.iter().map(PathBuf::from).find(|path| path.is_file());
        Ok(AdminTables { pkexec, program })
    }

    /// For tests with a made-up `pkexec`, and for a package with a separate helper.
    pub fn with_programs(pkexec: impl Into<PathBuf>, helper: impl Into<PathBuf>) -> Self {
        AdminTables { pkexec: Some(pkexec.into()), program: helper.into() }
    }

    /// Only root can change the helper and the folders above it. `No` for a program in a
    /// build folder or in a home folder: see "Security" in the docs of this crate. On Windows,
    /// this is about reading the tables, and that needs no helper. The writer for drives is one, and it
    /// holds its own file instead: see `hold_own_program` in `hackbook-usb`.
    pub fn is_protected(&self) -> Tri {
        if cfg!(windows) {
            return Tri::Yes;
        }
        only_root_can_change(&self.program)
    }

    /// Starts this program with other words, and gives everything that it writes. The words name one of its helpers,
    /// which ends by itself. Nobody can stop it in between, because it may be in the middle of a change.
    #[cfg(target_os = "linux")]
    pub fn run(&self, words: &[&str]) -> Result<Vec<u8>, AdminError> {
        linux::run(self.pkexec.as_deref().ok_or(AdminError::NoPasswordWindow)?, &self.program, words)
    }

    /// Opens the password window and waits for the person as long as it takes. `stopped` is
    /// asked about ten times a second. Runs on the calling thread, so never call it on the
    /// one that draws the window.
    pub fn ask(&self, stopped: &dyn Fn() -> bool) -> Result<PcTables, AdminError> {
        #[cfg(target_os = "linux")]
        {
            let pkexec = self.pkexec.as_deref().ok_or(AdminError::NoPasswordWindow)?;
            let tables = linux::ask(pkexec, &self.program, stopped, linux::AFTER_PASSWORD)?;
            Ok(PcTables { tables, source: hackbook_acpi::TableSource::LivePc })
        }
        #[cfg(windows)]
        {
            let _ = &self.pkexec;
            let tables = crate::windows::read(stopped)?;
            Ok(PcTables { tables, source: hackbook_acpi::TableSource::LivePc })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = (stopped, &self.pkexec);
            Err(AdminError::NotYet)
        }
    }
}

impl AcpiTables for AdminTables {
    fn read(&self, stopped: &dyn Fn() -> bool) -> Result<PcTables, TablesError> {
        Ok(self.ask(stopped)?)
    }
}

fn only_root_can_change(program: &Path) -> Tri {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(program) = program.canonicalize() else { return Tri::Unknown };
        let mut answer = Tri::Yes;
        for path in program.ancestors() {
            match path.symlink_metadata() {
                Ok(data) if data.uid() != 0 || data.mode() & 0o022 != 0 => return Tri::No,
                Ok(_) => {}
                Err(_) => answer = Tri::Unknown,
            }
        }
        answer
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = program;
        Tri::Unknown
    }
}

#[cfg(target_os = "linux")]
pub(crate) mod linux {
    use std::io::{ErrorKind, Read};
    use std::path::Path;
    use std::process::{ChildStderr, ChildStdout, Command, Stdio};
    use std::time::{Duration, Instant};

    use hackbook_acpi::RawTable;

    use super::AdminError;
    use crate::frames::{read_start, read_tables, FrameError};
    use crate::helper::HELPER_ARGUMENT;
    use crate::program::{GaveUp, Patient, Running};

    /// Longer than the helper gives itself.
    pub const AFTER_PASSWORD: Duration = Duration::from_secs(30);
    /// For the last words of a `pkexec` that has already given up.
    const LAST_WORDS: Duration = Duration::from_secs(2);

    pub fn ask(
        pkexec: &Path,
        helper: &Path,
        stopped: &dyn Fn() -> bool,
        after_password: Duration,
    ) -> Result<Vec<RawTable>, AdminError> {
        if stopped() {
            return Err(AdminError::Stopped);
        }
        let (mut running, output, errors) = start(pkexec, helper, &[HELPER_ARGUMENT])?;

        // Both pipes are closed before `running` ends. That is what stops the helper.
        let mut output = Patient { pipe: output, stopped, until: None, gave_up: None };
        let answer = read_start(&mut output).and_then(|()| {
            // Our own program has answered, so the password was right.
            output.until = Instant::now().checked_add(after_password);
            read_tables(&mut output)
        });
        match (answer, output.gave_up) {
            (Ok(tables), _) => Ok(tables),
            (Err(_), Some(GaveUp::Stopped)) => Err(AdminError::Stopped),
            (Err(_), Some(GaveUp::TooSlow)) => Err(AdminError::TooSlow),
            (Err(FrameError::Tables(error)), None) => Err(AdminError::Tables(error)),
            (Err(FrameError::Broken), None) => Err(AdminError::Broken),
            (Err(FrameError::NothingCame), None) => Err(last_words(&mut running, errors, stopped)),
        }
    }

    /// No helper of ours writes more than this.
    const MOST: u64 = 1 << 16;

    pub fn run(pkexec: &Path, helper: &Path, words: &[&str]) -> Result<Vec<u8>, AdminError> {
        let (mut running, output, errors) = start(pkexec, helper, words)?;
        let mut answer = Vec::new();
        output.take(MOST).read_to_end(&mut answer).map_err(|_| AdminError::Broken)?;
        if answer.is_empty() { Err(last_words(&mut running, errors, &|| false)) } else { Ok(answer) }
    }

    fn start(pkexec: &Path, helper: &Path, words: &[&str]) -> Result<(Running, ChildStdout, ChildStderr), AdminError> {
        let child = Command::new(pkexec)
            // Otherwise it would ask in the terminal, if there is one, where nobody looks.
            .arg("--disable-internal-agent")
            .arg(helper)
            .args(words)
            .env_clear()
            .env("LC_ALL", "C")
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut running = Running::new(child.map_err(|error| match error.kind() {
            ErrorKind::NotFound => AdminError::NoPasswordWindow,
            _ => AdminError::CouldNotStart,
        })?);
        let pipes = running.child().and_then(|child| Some((child.stdout.take()?, child.stderr.take()?)));
        let (output, errors) = pipes.ok_or(AdminError::CouldNotStart)?;
        Ok((running, output, errors))
    }

    fn last_words(running: &mut Running, errors: ChildStderr, stopped: &dyn Fn() -> bool) -> AdminError {
        let until = Instant::now().checked_add(LAST_WORDS);
        let errors = Patient { pipe: errors, stopped, until, gave_up: None };
        let mut words = Vec::new();
        let _ = errors.take(4096).read_to_end(&mut words);
        let code = running.end(LAST_WORDS).and_then(|status| status.code());
        why_not(code, &String::from_utf8_lossy(&words))
    }

    /// 126 and 127 are described in the manual of `pkexec`. The texts are in the program and
    /// are not translated. They are only compared, and never handed on.
    fn why_not(code: Option<i32>, words: &str) -> AdminError {
        let says = |text: &str| words.contains(text);
        match code {
            Some(126) => AdminError::Declined,
            Some(127) if says("Not authorized") => AdminError::NotAllowed,
            Some(127)
                if says("No authentication agent found")
                    || says("Error getting authority")
                    || says("Error checking for authorization") =>
            {
                AdminError::NoPasswordWindow
            }
            _ => AdminError::CouldNotStart,
        }
    }
}
