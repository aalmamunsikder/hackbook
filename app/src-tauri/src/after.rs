//! "After Installing": what works in macOS, and what helps. The work is in `hackbook_desk::after`. The sample PCs have
//! no files and no stick, so their answers are only in the memory.

use crate::commands::{open, Jobs, Pcs, Source};
use crate::stick::Bench;
use crate::why::{leave, not_now};
use hackbook_core::after::{self, Answers, Fix, Id, View, SAMPLE_SOUNDS};
use hackbook_core::first::{self, Outcome};
use hackbook_core::make::{Failure, FailureKind};
use hackbook_core::versions::Release;
use hackbook_core::Report;
use hackbook_desk::after::{sound, After};
use hackbook_desk::why::{Done, Plan, Visit};
use hackbook_usb::start_list::Step;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tauri::{State, WebviewWindow};

/// What was said about a sample PC, and the number of its sound settings.
#[derive(Clone)]
struct Made {
    answers: Answers,
    sound: u16,
}

impl Default for Made {
    fn default() -> Made {
        Made { answers: Answers::default(), sound: SAMPLE_SOUNDS[0] }
    }
}

#[derive(Default)]
pub struct Samples(Mutex<HashMap<(usize, Release), Made>>);

impl Samples {
    fn change<T>(&self, pc: usize, release: Release, work: impl FnOnce(&mut Made) -> T) -> T {
        work(open(&self.0).entry((pc, release)).or_default())
    }

    fn view(&self, pc: usize, report: &Report, release: Release) -> View {
        self.change(pc, release, |made| after::view(report.pc.to_string(), release, after::sample_checks(report, release), &made.answers))
    }
}

fn gone(error: String) -> Failure {
    Failure::new(FailureKind::Other, "Check this PC again", error)
}

fn no_stick() -> Failure {
    Failure::new(FailureKind::Other, "This is a sample PC", "It has no startup files and no stick.")
}

/// The list of what to try in macOS, with the answers so far.
#[tauri::command(async)]
pub fn after(pcs: State<Pcs>, samples: State<Samples>, pc: usize, release: Release, drive: &str) -> Result<View, Failure> {
    Ok(match &*pcs.get(pc).map_err(gone)? {
        Source::Real(real) => After { pc: real, release, drive }.view(),
        Source::Sample(report) => samples.view(pc, report, release),
    })
}

/// `works`: how it went. Nothing: something was changed for it, so it has to be tried again.
#[tauri::command(async)]
pub fn tell_after(pcs: State<Pcs>, samples: State<Samples>, pc: usize, release: Release, drive: &str, id: Id, works: Option<bool>) -> Result<View, Failure> {
    match &*pcs.get(pc).map_err(gone)? {
        Source::Real(real) => {
            let after = After { pc: real, release, drive };
            works.map_or_else(|| after.open_again(id), |works| after.tell(id, works))
        }
        Source::Sample(report) => {
            samples.change(pc, release, |made| match works {
                Some(works) => made.answers.tell(id, works, Some(made.sound), 0),
                None => made.answers.open_again(id),
            });
            Ok(samples.view(pc, report, release))
        }
    }
}

/// The steps for the graphics are done in macOS. A sample PC needs none.
#[tauri::command(async)]
pub fn graphics_done(pcs: State<Pcs>, samples: State<Samples>, pc: usize, release: Release, drive: &str) -> Result<View, Failure> {
    match &*pcs.get(pc).map_err(gone)? {
        Source::Real(real) => After { pc: real, release, drive }.patched(),
        Source::Sample(report) => Ok(samples.view(pc, report, release)),
    }
}

#[tauri::command(async)]
pub fn fix_after(pcs: State<Pcs>, samples: State<Samples>, pc: usize, release: Release, drive: &str, id: Id) -> Result<Fix, Failure> {
    match &*pcs.get(pc).map_err(gone)? {
        Source::Real(real) => After { pc: real, release, drive }.fix(id),
        Source::Sample(report) => {
            let check = after::sample_checks(report, release).into_iter().find(|check| check.id == id).ok_or_else(no_stick)?;
            Ok(samples.change(pc, release, |made| after::sample_fix(report, release, &check, &made.answers, made.sound)))
        }
    }
}

/// OpenCore in the start list of this PC. `place` is the id of the drive, if there is more than one.
#[tauri::command(async)]
pub fn change_start_list(pcs: State<Pcs>, samples: State<Samples>, pc: usize, release: Release, drive: &str, step: Step, place: Option<&str>) -> Result<Outcome, Failure> {
    match &*pcs.get(pc).map_err(gone)? {
        Source::Real(real) => After { pc: real, release, drive }.start_list(step, place),
        Source::Sample(_) => {
            let (outcome, listed) = first::outcome(step, first::sample(step))?;
            samples.change(pc, release, |made| {
                made.answers.listed = listed.flatten();
                made.answers.works.remove(&Id::Start);
            });
            Ok(outcome)
        }
    }
}

/// What other sound settings would change on this drive. Nothing is written yet.
#[tauri::command(async)]
pub fn plan_sound(visit: State<Visit>, id: &str, number: u16) -> Result<Plan, Failure> {
    visit.look(id)?;
    visit.plan(&sound(number), false)
}

/// Writes what [`plan_sound`] has planned, and changes the finished files on this computer in the same way.
#[tauri::command(async)]
pub fn put_sound(window: WebviewWindow, pcs: State<Pcs>, samples: State<Samples>, visit: State<Visit>, jobs: State<Jobs>, bench: State<Arc<Bench>>, pc: usize, release: Release, drive: &str, number: u16) -> Result<Option<Done>, Failure> {
    match &*pcs.get(pc).map_err(gone)? {
        Source::Real(real) => {
            not_now(&jobs)?;
            let done = After { pc: real, release, drive }.put_sound(&visit, number);
            leave(&window, &visit);
            let (done, folder) = done?;
            crate::editor::use_folder(&jobs, &bench, folder);
            Ok(Some(done))
        }
        Source::Sample(_) => {
            samples.change(pc, release, |made| {
                made.sound = number;
                made.answers.open_again(Id::Sound);
            });
            Ok(None)
        }
    }
}
