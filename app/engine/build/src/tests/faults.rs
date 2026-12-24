//! Every single step of a build, a copy and a clean-up is made to fail once, and is
//! made the last step before the power goes out.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::Ordering;

use hackbook_types::MessageKey;

use super::world::*;
use crate::*;

struct Before {
    earlier: FinishedBuild,
    files: BTreeMap<PathBuf, Vec<u8>>,
}

fn with_earlier_build() -> (World, Before) {
    let world = World::new();
    let earlier = world.build().unwrap().build;
    let files = contents(&earlier.folder);
    (world, Before { earlier, files })
}

/// The promise of this crate: the earlier build is untouched, a new one is there only
/// if it is complete, and the next start removes the rest. Returns the new build and
/// removes it, so that the next round starts fresh.
fn check_promise(world: &World, before: &Before, note: &str) -> Option<FinishedBuild> {
    assert_eq!(contents(&before.earlier.folder), before.files, "{note}");
    let store = world.store();
    let finished = store.finished().unwrap();
    let visible = world.folder.names().iter().filter(|name| !name.starts_with('.')).count();
    assert_eq!(visible, finished.len(), "something looks finished, {note}");
    for build in &finished {
        store.verify(build).unwrap();
    }
    let done = store.clean_up().unwrap();
    assert_eq!((done.running, done.left), (0, 0), "{note}");
    assert_eq!(world.folder.names().len(), finished.len(), "something was left, {note}");
    assert_eq!(contents(&before.earlier.folder), before.files, "{note}");
    let mut new: Vec<_> = finished.into_iter().filter(|build| *build != before.earlier).collect();
    assert!(new.len() <= 1, "{note}");
    let new = new.pop();
    if let Some(build) = &new {
        fs::remove_dir_all(&build.folder).unwrap();
    }
    new
}

/// Runs `work` with a fault at step 1, 2, 3 and so on, until there is no such step.
fn at_every_step(mut work: impl FnMut(&TestHost, &str) -> bool) {
    for (kind, dead) in [(ErrorKind::StorageFull, false), (ErrorKind::Other, false), (ErrorKind::Other, true)] {
        let mut step = 1;
        loop {
            let host = TestHost::failing(step, kind, dead);
            let note = format!("step {step}, {kind:?}, dead: {dead}");
            let ok = work(&host, &note);
            if host.steps.load(Ordering::Relaxed) < step {
                assert!(ok, "{note}");
                break;
            }
            step += 1;
        }
        assert!(step > 5, "only {step} steps");
    }
}

/// Test 23, for every step.
#[test]
fn a_build_survives_a_fault_at_every_step() {
    let (world, before) = with_earlier_build();
    at_every_step(|host, note| {
        let result = world.build_on(host);
        let new = check_promise(&world, &before, note);
        match &result {
            Ok(result) => assert_eq!(new.as_ref(), Some(&result.build), "{note}"),
            Err(stopped) => {
                assert_eq!(new, None, "{note}");
                assert_eq!(stopped.error.for_user().data_state, hackbook_types::DataState::NothingChanged);
            }
        }
        result.is_ok()
    });
}

#[test]
fn a_copy_survives_a_fault_at_every_step() {
    let source = World::new();
    let built = source.build().unwrap().build;
    let (world, before) = with_earlier_build();
    at_every_step(|host, note| {
        let result = BuildFolder::open(host, &world.folder.0)
            .map_err(BuildStopped::from)
            .and_then(|store| store.save_copy(&built, &quiet_job()));
        let new = check_promise(&world, &before, note);
        assert_eq!(new, result.as_ref().ok().map(|result| result.build.clone()), "{note}");
        result.is_ok()
    });
    source.store().verify(&built).unwrap();
}

#[test]
fn a_clean_up_can_be_interrupted_at_every_step() {
    let (world, before) = with_earlier_build();
    at_every_step(|host, note| {
        // Dies while the check program runs, with all files in place.
        let steps = TestHost::default();
        world.build_on(&steps).unwrap();
        let last = steps.steps.load(Ordering::Relaxed) - 3;
        check_promise(&world, &before, note).unwrap();
        world.build_on(&TestHost::failing(last, ErrorKind::Other, true)).unwrap_err();
        assert_eq!(world.folder.names().len(), 3, "{note}");

        let result = BuildFolder::open(host, &world.folder.0).and_then(|store| store.clean_up());
        assert_eq!(check_promise(&world, &before, note), None);
        matches!(result, Ok(CleanUp { removed: 1, running: 0, left: 0 }))
    });
}

#[test]
fn cancelling_works_at_every_step() {
    let (world, before) = with_earlier_build();
    let mut cancelled = 0;
    for step in 1.. {
        let job = quiet_job();
        let host = TestHost { cancel_at: Some((step, job.cancel_token())), ..TestHost::default() };
        let result = world.build_as(&host, &job);
        let note = format!("cancelled at step {step}");
        let outcome = job.snapshot().finished;
        match result {
            Ok(_) => assert_eq!(outcome, Some(JobOutcome::Done), "{note}"),
            Err(stopped) => {
                assert_eq!((stopped.error, outcome), (BuildError::Cancelled, Some(JobOutcome::Cancelled)), "{note}");
                assert_eq!(world.folder.names().len(), 1, "{note}");
                cancelled += 1;
            }
        }
        let new = check_promise(&world, &before, &note);
        assert_eq!(new.is_some(), outcome == Some(JobOutcome::Done));
        if host.steps.load(Ordering::Relaxed) < step {
            break;
        }
    }
    assert!(cancelled > 50, "{cancelled}");
}

#[test]
fn a_failure_is_the_last_event() {
    let mut world = World::new();
    world.parts.damaged = Some(path("HfsPlus.efi"));
    let job = quiet_job();
    world.build_as(&RealHost, &job).unwrap_err();
    let snapshot = job.snapshot();
    assert_eq!(snapshot.finished, Some(JobOutcome::Failed));
    let last = job.events_after(0).unwrap().pop().unwrap();
    assert_eq!((last.stage, last.state), (Stage::Assemble, StageState::Failed));
    assert_eq!(last.message, MessageKey::from_static("build.stage.assemble"));
    assert!(!last.can_cancel);
}

const DIE_IN: &str = "HACKBOOK_TEST_DIE_IN";
const DIE_AT: &str = "HACKBOOK_TEST_DIE_AT";

/// Not a test of its own: the next test runs it in a second process, which dies.
#[test]
fn process_that_dies() {
    let (Ok(folder), Ok(step)) = (std::env::var(DIE_IN), std::env::var(DIE_AT)) else { return };
    let world = World::at(TestFolder(folder.into()));
    let host = TestHost { abort: true, ..TestHost::failing(step.parse().unwrap(), ErrorKind::Other, true) };
    let _ = world.build_on(&host);
}

/// Test 23 with a real process that stops without any chance to tidy up.
#[test]
fn a_dead_process_leaves_nothing_that_looks_finished() {
    let (world, before) = with_earlier_build();
    let steps = TestHost::default();
    world.build_on(&steps).unwrap();
    check_promise(&world, &before, "no fault").unwrap();
    let steps = steps.steps.load(Ordering::Relaxed);
    // Once with every part of the work, up to the very last step after the rename.
    let places = (0..=12).map(|part| (steps * part / 12).max(1));
    let mut left_overs = 0;
    for step in places {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::faults::process_that_dies"])
            .env(DIE_IN, &world.folder.0)
            .env(DIE_AT, step.to_string())
            .output()
            .unwrap()
            .status;
        assert!(!status.success(), "step {step}");
        left_overs += world.folder.names().iter().filter(|name| name.starts_with('.')).count();
        let new = check_promise(&world, &before, &format!("process died at step {step}"));
        assert_eq!(new.is_some(), step == steps, "{step}");
    }
    assert!(left_overs > 10, "{left_overs}");
}

#[test]
fn a_change_survives_a_fault_at_every_step() {
    let (world, before) = with_earlier_build();
    let source = World::new();
    let built = source.build().unwrap().build;
    let change = EditedFiles { puts: vec![("EFI/OC/config.plist".parse().unwrap(), b"changed".to_vec())], gone: vec![], opencore: None };
    at_every_step(|host, note| {
        let result = BuildFolder::open(host, &world.folder.0)
            .map_err(BuildStopped::from)
            .and_then(|store| store.save_edit(&built, &change, &quiet_job()));
        let new = check_promise(&world, &before, note);
        assert_eq!(new, result.as_ref().ok().map(|result| result.build.clone()), "{note}");
        result.is_ok()
    });
    source.store().verify(&built).unwrap();
}
