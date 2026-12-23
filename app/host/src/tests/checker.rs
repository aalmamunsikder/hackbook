use std::fs::{self, File};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use hackbook_build::{ConfigValidator, Part, UnpackedPart, Verdict};
use hackbook_types::{Sha256Hash, TreeEntry, TreeManifest};
use sha2::{Digest, Sha256};

use super::{names, programs, TestFolder};
use crate::checker::linux::{run, verdict, LONGEST};
use crate::SettingsChecker;

/// A made-up OpenCore download with a script in place of `ocvalidate`.
struct World {
    folder: TestFolder,
    temporary: PathBuf,
    config: PathBuf,
}

impl World {
    fn new() -> Self {
        let folder = TestFolder::new();
        let (temporary, config) = (folder.0.join("temporary"), folder.0.join("config.plist"));
        fs::create_dir(&temporary).unwrap();
        fs::write(&config, "made-up settings").unwrap();
        World { folder, temporary, config }
    }

    fn part(&self, lines: &str) -> UnpackedPart {
        let program = format!("#!/bin/sh\n{lines}\n");
        fs::write(self.folder.0.join("ocvalidate"), &program).unwrap();
        let entry = TreeEntry {
            path: "ocvalidate".parse().unwrap(),
            size: program.len().try_into().unwrap(),
            sha256: Sha256Hash(Sha256::digest(&program).into()),
        };
        let files = TreeManifest::new(vec![entry]).unwrap();
        UnpackedPart { folder: self.folder.0.clone(), part: Part { version: "9.8.7".into(), files } }
    }

    fn check(&self, lines: &str) -> Verdict {
        let _one = programs();
        let checker = SettingsChecker::new(&self.part(lines), &self.temporary);
        assert_eq!(checker.opencore_version().as_deref(), Some("9.8.7"));
        let verdict = checker.check(&self.config);
        assert!(names(&self.temporary).is_empty(), "something is left");
        verdict
    }
}

const NOTE: &str = "echo 'NOTE: This version is only compatible with OpenCore version 9.8.7!'";

#[test]
fn a_good_config_passes() {
    assert_eq!(World::new().check(&format!("{NOTE}\necho 'No issues found.'")), Verdict::NoErrors);
}

#[test]
fn errors_are_counted() {
    let world = World::new();
    assert_eq!(world.check(&format!("{NOTE}\necho 'Found 3 issues requiring attention.' >&2\nexit 1")), Verdict::Errors(3));
    assert_eq!(world.check(&format!("{NOTE}\nexit 1")), Verdict::Errors(1));
    assert_eq!(world.check(&format!("{NOTE}\nexit 255")), Verdict::Errors(1));
}

/// Unknown is not a pass.
#[test]
fn everything_else_is_not_an_answer() {
    let world = World::new();
    for lines in ["echo fine", "echo 'OpenCore version 9.8.70'", &format!("{NOTE}\nexit 127"), &format!("{NOTE}\nkill -9 $$")] {
        assert_eq!(world.check(lines), Verdict::CouldNotRun, "{lines}");
    }
    assert_eq!(verdict(0, "OpenCore version 9.8.7! Found 1 issue requiring attention.", "9.8.7"), Verdict::Errors(1));
}

/// It gets a private copy and nothing that says who uses this computer.
#[test]
fn the_program_sees_only_a_copy() {
    let world = World::new();
    let lines = format!(
        r#"{NOTE}
[ "$#" = 1 ] && [ "$1" != '{}' ] && [ "$(cat "$1")" = 'made-up settings' ] || exit 1
[ "$(stat -c %a "$1")" = 600 ] && [ "$(stat -c %a .)" = 700 ] || exit 1
[ -z "$HOME$USER$LOGNAME$XDG_RUNTIME_DIR" ] || exit 1
echo changed > "$1""#,
        world.config.display()
    );
    assert_eq!(world.check(&lines), Verdict::NoErrors);
    assert_eq!(fs::read_to_string(&world.config).unwrap(), "made-up settings");
}

#[test]
fn another_program_is_never_started() {
    let world = World::new();
    let part = world.part("exit 0");
    let checker = |part: &UnpackedPart| SettingsChecker::new(part, &world.temporary);
    let refused = |checker: SettingsChecker| {
        assert_eq!(checker.opencore_version(), None);
        assert_eq!(checker.check(&world.config), Verdict::CouldNotRun);
        assert!(names(&world.temporary).is_empty());
    };
    // Same length, other content; then longer; then missing; then not in the list.
    fs::write(world.folder.0.join("ocvalidate"), "#!/bin/sh\nexit 1\n").unwrap();
    refused(checker(&part));
    fs::write(world.folder.0.join("ocvalidate"), "#!/bin/sh\nexit 0\n#").unwrap();
    refused(checker(&part));
    fs::remove_file(world.folder.0.join("ocvalidate")).unwrap();
    refused(checker(&part));
    let mut part = world.part("exit 0");
    part.part.files = TreeManifest::default();
    refused(checker(&part));
}

/// The program was compared once. What happens to the file later makes no difference.
#[test]
fn a_later_change_has_no_effect() {
    let _one = programs();
    let world = World::new();
    let checker = SettingsChecker::new(&world.part(NOTE), &world.temporary);
    fs::write(world.folder.0.join("ocvalidate"), "#!/bin/sh\nexit 1\n").unwrap();
    assert_eq!(checker.check(&world.config), Verdict::NoErrors);
}

#[test]
fn a_program_that_hangs_or_floods_is_ended() {
    let _one = programs();
    let world = World::new();
    let start = Instant::now();
    let hang = run(b"#!/bin/sh\nexec sleep 30\n", &world.config, &world.temporary, Duration::from_millis(300));
    assert_eq!(hang, None);
    // It closes its output and runs on.
    let quiet = b"#!/bin/sh\nexec sleep 30 >&- 2>&-\n";
    assert_eq!(run(quiet, &world.config, &world.temporary, Duration::from_millis(300)), None);
    assert_eq!(run(b"#!/bin/sh\nexec yes\n", &world.config, &world.temporary, LONGEST), None);
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(names(&world.temporary).is_empty());
}

#[test]
fn copies_from_a_crash_are_removed() {
    let world = World::new();
    let hour = SystemTime::now() - Duration::from_secs(3600);
    for (name, old) in [("check-0123456789abcdef", true), ("check-0123456789abcdee", false), ("check-mine", true)] {
        let folder = world.temporary.join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("config.plist"), "x").unwrap();
        if old {
            File::open(&folder).unwrap().set_modified(hour).unwrap();
        }
    }
    let _one = programs();
    let _ = SettingsChecker::new(&world.part(NOTE), &world.temporary).check(&world.config);
    assert_eq!(names(&world.temporary), ["check-0123456789abcdee", "check-mine"]);
}

/// The program repeats values that it does not like, so also serial numbers.
#[test]
fn its_words_come_without_private_values() {
    let _one = programs();
    let world = World::new();
    let says = |lines: &str| SettingsChecker::new(&world.part(lines), &world.temporary).opinion(b"settings", &["SECRET1".into(), String::new()]);
    let good = says(&format!("{NOTE}\necho 'No issues found.'")).unwrap();
    assert_eq!((good.problems, good.lines.len()), (0, 0));
    let bad = says(&format!("{NOTE}\necho 'Serial SECRET1 is wrong!'\necho\necho 'CheckMisc returns 1 error!'\necho 'Found 1 issue requiring attention.'\nexit 1")).unwrap();
    assert_eq!((bad.problems, bad.lines), (1, vec!["Serial [private] is wrong!".to_owned()]));
    assert!(says("echo fine").is_none(), "another version is not an answer");
    assert!(names(&world.temporary).is_empty());
}
