//! Runs OpenCore's `ocvalidate`, which comes with the OpenCore download for Linux, Windows and macOS.
//!
//! Its text can hold serial numbers, so it never leaves this file. Exit codes: 05, section
//! 3.15, layer 3. Its text names the version and the number of problems. The real program of
//! OpenCore 1.0.8 ran here on Linux with settings that Hackbook made. If the text of another
//! version is different, a build stops with "could not run"; nothing passes by mistake.

use std::path::{Path, PathBuf};

use hackbook_build::{ConfigValidator, UnpackedPart, Verdict};

/// Without the check program every build stops at its end, so nobody should begin one.
pub const CAN_CHECK: bool = cfg!(any(target_os = "linux", target_os = "macos", windows));

/// The name of the program in the catalogue.
const PROGRAM: &str = if cfg!(windows) {
    "ocvalidate.exe"
} else if cfg!(target_os = "macos") {
    "ocvalidate.mac"
} else {
    "ocvalidate"
};

/// `ocvalidate` of one unpacked OpenCore. It keeps the bytes that were compared with the
/// catalogue, so nobody can swap the program between the comparison and the start.
pub struct SettingsChecker {
    /// The program and its OpenCore version. `None` if it is missing or not the right one.
    program: Option<(Vec<u8>, String)>,
    temporary: PathBuf,
}

impl SettingsChecker {
    /// `temporary` is a private folder on a drive where programs may run, for example
    /// `Folders::temporary`. A missing or changed program is not an error here: then the build
    /// stops with `BuildError::NoValidator`. One that gives no answer stops it with `CheckerDidNotRun`.
    pub fn new(opencore: &UnpackedPart, temporary: &Path) -> Self {
        SettingsChecker { program: checked_program(opencore), temporary: temporary.to_owned() }
    }
}

/// What `ocvalidate` says about settings that a person has changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opinion {
    /// 0 if nothing is wrong.
    pub problems: u32,
    /// Its own lines, without private values.
    pub lines: Vec<String>,
}

impl SettingsChecker {
    /// `None` if it could not run, for example on another system. `secrets` are taken out of its
    /// text, because it repeats values that it does not like.
    pub fn opinion(&self, config: &[u8], secrets: &[String]) -> Option<Opinion> {
        #[cfg(any(target_os = "linux", target_os = "macos", windows, hackbook_check_windows))]
        {
            let (program, version) = self.program.as_ref()?;
            let (code, text) = run::run_bytes(program, config, &self.temporary, run::LONGEST)?;
            let problems = match run::verdict(code, &text, version) {
                Verdict::NoErrors => 0,
                Verdict::Errors(count) => count,
                Verdict::CouldNotRun => return None,
            };
            let lines = if problems == 0 { Vec::new() } else { run::lines(&text, secrets) };
            Some(Opinion { problems, lines })
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows, hackbook_check_windows)))]
        {
            let _ = (config, secrets);
            None
        }
    }
}

impl ConfigValidator for SettingsChecker {
    /// The version of the download. The hash proves that the program belongs to it, and
    /// `check` compares it with what the program says itself.
    fn opencore_version(&self) -> Option<String> {
        self.program.as_ref().map(|(_, version)| version.clone())
    }

    fn check(&self, config: &Path) -> Verdict {
        #[cfg(any(target_os = "linux", target_os = "macos", windows, hackbook_check_windows))]
        {
            let Some((program, version)) = &self.program else { return Verdict::CouldNotRun };
            match run::run(program, config, &self.temporary, run::LONGEST_IN_A_BUILD) {
                Some((code, text)) => run::verdict(code, &text, version),
                None => Verdict::CouldNotRun,
            }
        }
        // Not yet: the program file of another system needs its own way to start.
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows, hackbook_check_windows)))]
        {
            let _ = (config, &self.temporary);
            Verdict::CouldNotRun
        }
    }
}

fn checked_program(opencore: &UnpackedPart) -> Option<(Vec<u8>, String)> {
    use hackbook_build::{Host, RealHost};
    use sha2::{Digest, Sha256};

    // Not yet on other systems, so say at once that there is no program.
    if !CAN_CHECK || opencore.part.version.is_empty() {
        return None;
    }
    let entry = opencore.part.files.get(&PROGRAM.parse().ok()?)?;
    let file = opencore.folder.join(entry.path.as_str());
    let bytes = RealHost.read(&file, entry.size.saturating_add(1)).ok()?;
    let same = <[u8; 32]>::from(Sha256::digest(&bytes)) == entry.sha256.0;
    same.then(|| (bytes, opencore.part.version.clone()))
}

#[cfg(any(target_os = "linux", target_os = "macos", windows, hackbook_check_windows))]
pub(crate) mod run {
    use std::fs;
    use std::io::{self, ErrorKind};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use hackbook_build::{Host, RealHost, Verdict};

    use super::PROGRAM;
    use crate::program::{read_all, Running};

    /// While somebody waits for an answer in the editor.
    pub const LONGEST: Duration = Duration::from_secs(15);
    /// At the end of a build. A virus scanner can hold a program that is new to it.
    pub const LONGEST_IN_A_BUILD: Duration = Duration::from_secs(60);
    const CONFIG_MAX: u64 = 16 << 20;
    const TEXT_MAX: u64 = 1 << 20;
    const PREFIX: &str = "check-";
    /// Much longer than any check, so that the folder of another window is left alone.
    const OLD: Duration = Duration::from_secs(10 * 60);

    /// Exit code and text. `None` if it did not run to its end.
    pub fn run(program: &[u8], config: &Path, temporary: &Path, longest: Duration) -> Option<(i32, String)> {
        run_bytes(program, &RealHost.read(config, CONFIG_MAX).ok()?, temporary, longest)
    }

    pub fn run_bytes(program: &[u8], config: &[u8], temporary: &Path, longest: Duration) -> Option<(i32, String)> {
        remove_old(temporary);
        let folder = OwnFolder::new(temporary).ok()?;
        let file = folder.0.join(PROGRAM);
        RealHost.write_new(&file, program).ok()?;
        // On Windows every file may be started.
        #[cfg(unix)]
        fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o700)).ok()?;
        RealHost.write_new(&folder.0.join("config.plist"), config).ok()?;

        let until = Instant::now().checked_add(longest)?;
        // One pipe for both outputs, so that neither can fill up while we read the other.
        let (text, output) = io::pipe().ok()?;
        let mut running = Running::new(start(&folder.0, &file, output).ok()?);
        let bytes = read_all(text, TEXT_MAX, until)?;
        // No code if a signal ended it.
        let code = running.end(until.saturating_duration_since(Instant::now()))?.code()?;
        Some((code, String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn start(folder: &Path, program: &Path, output: io::PipeWriter) -> io::Result<Child> {
        let mut command = Command::new(program);
        // Only the name: on Windows the checker gets its arguments in the old code page of the PC, and
        // the way to this folder can have letters that are not in it, such as those of a user name.
        command.arg("config.plist").env_clear().current_dir(folder);
        #[cfg(windows)]
        {
            // Otherwise a black window opens for a moment.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
            // Some libraries of Windows don't load without it.
            command.envs(std::env::var_os("SystemRoot").map(|folder| ("SystemRoot", folder)));
        }
        command.stdin(Stdio::null()).stdout(output.try_clone()?).stderr(output);
        for _ in 0..50 {
            match command.spawn() {
                // Another thread started a program while our file was still open for writing.
                Err(error) if error.kind() == ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                result => return result,
            }
        }
        Err(ErrorKind::ExecutableFileBusy.into())
    }

    /// 0: fine, 1: problems, 255: it can't read the config. We made that file, so this is a
    /// problem of the config as well. Everything else is not an answer.
    pub fn verdict(code: i32, text: &str, version: &str) -> Verdict {
        let mut words = text.split(|c: char| !c.is_ascii_alphanumeric() && c != '.');
        if !words.any(|word| word.trim_matches('.') == version) {
            return Verdict::CouldNotRun;
        }
        match (code, problems(text)) {
            (0, 0) => Verdict::NoErrors,
            // Windows gives the last one back as -1.
            (0 | 1 | 255 | -1, count) => Verdict::Errors(count.max(1)),
            _ => Verdict::CouldNotRun,
        }
    }

    /// The lines about the settings, without the frame around them and without private values.
    pub fn lines(text: &str, secrets: &[String]) -> Vec<String> {
        const LINES_MAX: usize = 40;
        let frame = ["NOTE:", "Completed validating", "Found ", "Serialisation returns", "Check"];
        let about = text.lines().map(str::trim).filter(|line| !line.is_empty() && !frame.iter().any(|start| line.starts_with(start)));
        about.take(LINES_MAX).map(|line| {
            let line = secrets.iter().filter(|secret| !secret.is_empty()).fold(line.to_owned(), |line, secret| line.replace(secret.as_str(), "[private]"));
            line.chars().filter(|c| !c.is_control()).take(300).collect()
        }).collect()
    }

    /// From "Found 3 issues requiring attention". 0 if it says nothing like that.
    fn problems(text: &str) -> u32 {
        let counts = text.split("Found ").skip(1).filter_map(|rest| {
            let (number, rest) = rest.split_once(' ')?;
            if rest.starts_with("issue") { number.parse::<u32>().ok() } else { None }
        });
        counts.max().unwrap_or(0)
    }

    /// Holds a copy of the serial numbers for a moment. Removed in any case.
    struct OwnFolder(PathBuf);

    impl OwnFolder {
        fn new(temporary: &Path) -> io::Result<Self> {
            let name = crate::random_name().map_err(|_| ErrorKind::Other)?;
            let folder = temporary.join(format!("{PREFIX}{name}"));
            RealHost.create_folder(&folder)?;
            Ok(OwnFolder(folder))
        }
    }

    impl Drop for OwnFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Left over from a crash.
    fn remove_old(temporary: &Path) {
        for entry in fs::read_dir(temporary).into_iter().flatten().flatten() {
            let ours = entry.file_name().to_str().and_then(|name| name.strip_prefix(PREFIX)).is_some_and(|rest| {
                rest.len() == 16 && rest.bytes().all(|byte| byte.is_ascii_hexdigit())
            });
            let data = entry.metadata().ok().filter(fs::Metadata::is_dir);
            let age = data.and_then(|data| data.modified().ok()?.elapsed().ok());
            if ours && age.is_some_and(|age| age > OLD) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}
