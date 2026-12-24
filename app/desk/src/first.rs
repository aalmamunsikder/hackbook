//! Asks the system for the right to change the start list, and for the change. The words are in `hackbook_core::first`.

use hackbook_core::first::sample;
use hackbook_core::make::{Failure, FailureKind};
use hackbook_usb::start_list::{self, Answer, Step};

const SAME: &str = "Nothing was changed.";

/// The name of the running system, if this PC was started with such a list. A made-up PC of a test has one.
pub fn here() -> Option<String> {
    (is_made_up() || start_list::has_start_list()).then(|| if cfg!(windows) { "Windows".into() } else { linux(&crate::root()) })
}

/// "Ubuntu"
fn linux(root: &std::path::Path) -> String {
    let words = ["etc/os-release", "usr/lib/os-release"].iter().find_map(|file| std::fs::read_to_string(root.join(file)).ok()).unwrap_or_default();
    let name = words.lines().find_map(|line| line.strip_prefix("NAME=")).unwrap_or_default().trim_matches(['"', '\'', ' ']);
    let name = name.strip_suffix(" GNU/Linux").or_else(|| name.strip_suffix(" Linux")).unwrap_or(name);
    if name.is_empty() || name.len() > 24 { "Linux".into() } else { name.into() }
}

/// A test must never reach the list of the computer that it runs on.
fn is_made_up() -> bool {
    crate::root() != std::path::Path::new("/")
}

pub fn change(step: Step, place: Option<&str>) -> Result<Answer, Failure> {
    if is_made_up() { Ok(sample(step)) } else { ask(step, place) }
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn declined() -> Failure {
    Failure::new(FailureKind::NoPassword, "Hackbook still needs your permission", format!("Without it, no program can change what this PC starts. {SAME}"))
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn unclear() -> Failure {
    Failure::new(FailureKind::Other, "No answer came back", "Hackbook can't tell whether the start list was changed. Restart the PC and look what starts. If it is the wrong system, open the BIOS and choose the right one on the page Boot.")
}

#[cfg(target_os = "linux")]
fn ask(step: Step, place: Option<&str>) -> Result<Answer, Failure> {
    use hackbook_host::{AdminError, AdminTables};
    let other = |title: &str, body: &str| Failure::new(FailureKind::Other, title, format!("{body} {SAME}"));
    let admin = AdminTables::of_this_app().map_err(|_| other("This could not be started", "Restart Hackbook and try again."))?;
    // As for the tables: a program that others can change must never get these rights.
    if admin.is_protected() != hackbook_types::Tri::Yes && !cfg!(debug_assertions) {
        return Err(other("Install Hackbook first", "To change the start list, Hackbook needs your password. That is only safe when Hackbook is installed on this PC, because no other program can change it there."));
    }
    let words: Vec<&str> = [start_list::START_LIST, step.word()].into_iter().chain(place).collect();
    let answer = admin.run(&words).map_err(|error| match error {
        AdminError::Declined => declined(),
        AdminError::NotAllowed => Failure::new(FailureKind::NoPassword, "Your system said no", format!("The password was not right, or this account may not make such changes. {SAME}")),
        AdminError::NoPasswordWindow => other("Your system shows no password window", "Hackbook needs the program pkexec and a desktop that asks for passwords."),
        _ => unclear(),
    })?;
    serde_json::from_slice(&answer).map_err(|_| unclear())
}

#[cfg(windows)]
fn ask(step: Step, place: Option<&str>) -> Result<Answer, Failure> {
    use hackbook_usb::DriveError;
    start_list::change_start_list(step, place).map_err(|error| match error {
        DriveError::Refused => declined(),
        DriveError::NotRunning => Failure::new(FailureKind::Other, "This could not be started", format!("Restart Hackbook and try again. {SAME}")),
        _ => unclear(),
    })
}

#[cfg(not(any(target_os = "linux", windows)))]
fn ask(_: Step, _: Option<&str>) -> Result<Answer, Failure> {
    Err(Failure::new(FailureKind::Other, "Do this in Windows or Linux", format!("macOS can't change the start list of this PC. Open Hackbook in Windows or Linux on the same PC. {SAME}")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_name_of_the_linux() {
        let root = std::env::temp_dir().join(format!("hackbook-name-{}", std::process::id()));
        std::fs::create_dir_all(root.join("etc")).unwrap();
        assert_eq!(super::linux(&root), "Linux");
        for (line, name) in [("NAME=\"Ubuntu\"", "Ubuntu"), ("NAME=\"Fedora Linux\"", "Fedora"), ("NAME=\"Debian GNU/Linux\"", "Debian"), ("NAME=NixOS", "NixOS"), ("NAME=\"\"", "Linux")] {
            std::fs::write(root.join("etc/os-release"), format!("PRETTY_NAME=\"Other 1\"\n{line}\n")).unwrap();
            assert_eq!(super::linux(&root), name);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
