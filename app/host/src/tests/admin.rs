use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use hackbook_acpi::TableSource;
use hackbook_prepare::{AcpiTables, TableFolder, TablesError};
use hackbook_types::Tri;

use super::{programs, script, TestFolder};
use crate::admin::linux::ask;
use crate::helper::serve;
use crate::{AdminError, AdminTables, HELPER_ARGUMENT};

/// Runs `lines` in place of `pkexec`. In them, `answer` is a good answer.
fn with_pkexec(lines: &str, stopped: &dyn Fn() -> bool, after_password: Duration) -> Result<usize, AdminError> {
    let _one = programs();
    let folder = TestFolder::new();
    let pkexec = folder.0.join("pkexec");
    prepare(&folder, &pkexec, lines);
    ask(&pkexec, Path::new("/made/up/hackbook"), stopped, after_password).map(|tables| tables.len())
}

fn prepare(folder: &TestFolder, pkexec: &Path, lines: &str) {
    let tables = folder.0.join("tables");
    fs::create_dir(&tables).unwrap();
    fs::write(tables.join("DSDT"), "DSDT main").unwrap();
    fs::write(tables.join("SSDT1"), "SSDT one").unwrap();
    let mut answer = Vec::new();
    serve(&TableFolder::live(&tables), &mut answer, &|| false).unwrap();
    let file = folder.0.join("answer");
    fs::write(&file, answer).unwrap();
    script(pkexec, &format!("answer='{}'\n{lines}", file.display()));
}

const LONG: Duration = Duration::from_secs(20);

#[test]
fn the_tables_come_through() {
    let _one = programs();
    let folder = TestFolder::new();
    let pkexec = folder.0.join("pkexec");
    // Exactly these arguments, and nothing from our environment.
    let check = format!(
        r#"[ "$#" = 3 ] && [ "$1" = --disable-internal-agent ] && [ "$2" = /made/up/hackbook ] || exit 3
[ "$3" = {HELPER_ARGUMENT} ] && [ -z "$HOME$USER$DISPLAY" ] || exit 3
exec cat "$answer""#
    );
    prepare(&folder, &pkexec, &check);
    let tables = AdminTables::with_programs(&pkexec, "/made/up/hackbook");
    let pc = tables.ask(&|| false).unwrap();
    assert_eq!(pc.source, TableSource::LivePc);
    assert_eq!(pc, TableFolder::live(folder.0.join("tables")).read(&|| false).unwrap());
    assert_eq!(tables.read(&|| false).unwrap(), pc);
}

#[test]
fn nobody_is_cut_off_while_typing() {
    // The password takes much longer than the time that the helper has afterwards.
    let answer = with_pkexec("sleep 1\nexec cat \"$answer\"", &|| false, Duration::from_millis(400));
    assert_eq!(answer, Ok(2));
}

#[test]
fn a_helper_that_hangs_is_given_up() {
    let start = Instant::now();
    let answer = with_pkexec("head -c 8 \"$answer\"\nexec sleep 30", &|| false, Duration::from_millis(300));
    assert_eq!(answer, Err(AdminError::TooSlow));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn stop_works_before_and_after_the_password() {
    for lines in ["exec sleep 30", "head -c 8 \"$answer\"\nexec sleep 30"] {
        let start = Instant::now();
        let stopped = || start.elapsed() > Duration::from_millis(400);
        assert_eq!(with_pkexec(lines, &stopped, LONG), Err(AdminError::Stopped));
        assert!(start.elapsed() < Duration::from_secs(5));
    }
    // Already stopped: no window opens at all.
    let asked = Cell::new(0);
    let stopped = || {
        asked.set(asked.get() + 1);
        true
    };
    assert_eq!(ask(Path::new("/missing"), Path::new("/x"), &stopped, LONG), Err(AdminError::Stopped));
    assert_eq!(asked.get(), 1);
}

/// Stop has to close the password window, which means that `pkexec` has to end.
#[test]
fn stop_ends_the_program() {
    let folder = TestFolder::new();
    let file = folder.0.join("number");
    let lines = format!("echo $$ > '{}.new'\nmv '{0}.new' '{0}'\nexec sleep 30", file.display());
    assert_eq!(with_pkexec(&lines, &|| file.exists(), LONG), Err(AdminError::Stopped));
    let number = fs::read_to_string(&file).unwrap();
    assert!(!Path::new("/proc").join(number.trim()).exists());
}

/// The numbers and texts of the real `pkexec`, version 127.
#[test]
fn each_refusal_has_its_own_error() {
    let refused = |code: u8, words: &str| {
        let lines = format!("echo 'Error {words}' >&2\nexit {code}");
        with_pkexec(&lines, &|| false, LONG).unwrap_err()
    };
    let as_user = "executing command as another user:";
    assert_eq!(refused(126, &format!("{as_user} Request dismissed")), AdminError::Declined);
    assert_eq!(refused(127, &format!("{as_user} Not authorized")), AdminError::NotAllowed);
    assert_eq!(refused(127, &format!("{as_user} No authentication agent found.")), AdminError::NoPasswordWindow);
    assert_eq!(refused(127, "getting authority: made up"), AdminError::NoPasswordWindow);
    assert_eq!(refused(127, "accessing /made/up/hackbook: Permission denied"), AdminError::CouldNotStart);
    // A helper that says nothing at all.
    assert_eq!(refused(0, ""), AdminError::CouldNotStart);

    let missing = AdminTables::with_programs("/made/up/pkexec", "/made/up/hackbook");
    assert_eq!(missing.ask(&|| false), Err(AdminError::NoPasswordWindow));
}

#[test]
fn a_wrong_answer_is_not_used() {
    for lines in ["echo hello", "head -c 20 \"$answer\"", "cat \"$answer\"\necho", "exec yes HKBKTBL1"] {
        assert_eq!(with_pkexec(lines, &|| false, LONG), Err(AdminError::Broken), "{lines}");
    }
}

#[test]
fn errors_fit_the_ones_of_prepare() {
    for error in [AdminError::Declined, AdminError::NotAllowed, AdminError::NoPasswordWindow, AdminError::CouldNotStart] {
        assert_eq!(TablesError::from(error), TablesError::NeedsRights);
    }
    assert_eq!(TablesError::from(AdminError::Stopped), TablesError::Cancelled);
    assert_eq!(TablesError::from(AdminError::Tables(TablesError::Empty)), TablesError::Empty);
}

#[test]
fn a_program_that_others_can_change_is_noticed() {
    let folder = TestFolder::new();
    fs::write(folder.0.join("hackbook"), "x").unwrap();
    let protected = |path: &Path| AdminTables::with_programs("/usr/bin/pkexec", path).is_protected();
    assert_eq!(protected(&folder.0.join("hackbook")), Tri::No);
    assert_eq!(protected(&folder.0.join("missing")), Tri::Unknown);
    let own = AdminTables::of_this_app().unwrap();
    assert_eq!(format!("{own:?}"), "AdminTables");
}

/// The window shows our sentence only if the policy names the same argument.
#[test]
fn the_policy_fits_the_program() {
    // The second one is in `hackbook-usb`, which this crate does not know.
    for (policy, argument) in [
        (include_str!("../../polkit/dev.hackbook.read-tables.policy"), HELPER_ARGUMENT),
        (include_str!("../../polkit/dev.hackbook.start-list.policy"), "--hackbook-start-list"),
    ] {
        assert!(policy.contains(&format!("exec.argv1\">{argument}</annotate>")));
        assert!(policy.contains("<allow_active>auth_admin</allow_active>"));
        for wrong in ["allow_gui", ">yes<", "_keep"] {
            assert!(!policy.contains(wrong));
        }
    }
    // Without them in the packages, the window shows only a path.
    let package = include_str!("../../../src-tauri/tauri.package.json");
    for name in ["read-tables", "start-list"] {
        let line = format!(r#""/usr/share/polkit-1/actions/dev.hackbook.{name}.policy": "../host/polkit/dev.hackbook.{name}.policy""#);
        assert_eq!(package.matches(&line).count(), 2, "{line}");
    }
}

#[test]
fn another_helper_gets_its_words() {
    let _one = programs();
    let folder = TestFolder::new();
    let pkexec = folder.0.join("pkexec");
    let run = |lines: &str| {
        script(&pkexec, lines);
        AdminTables::with_programs(&pkexec, "/made/up/hackbook").run(&["--words", "once"])
    };
    assert_eq!(run(r#"[ "$#$1$2$3$4$HOME" = 4--disable-internal-agent/made/up/hackbook--wordsonce ] && echo good"#), Ok(b"good\n".to_vec()));
    assert_eq!(run("echo 'Request dismissed' >&2\nexit 126"), Err(AdminError::Declined));
    assert_eq!(run("exit 1"), Err(AdminError::CouldNotStart));
}
