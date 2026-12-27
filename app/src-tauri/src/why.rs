//! After a start from the installer drive: what the window can ask for. The work is in `hackbook_desk::why`.

use crate::commands::Jobs;
use hackbook_core::make::{Failure, FailureKind};
use hackbook_desk::why::{self, Answer, Done, Found, LogText, Plan, Return, Visit, Why};
use std::time::Duration;
use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

/// So long one question waits. The page asks again as long as it is open.
const WAIT: Duration = Duration::from_secs(10);

pub(crate) fn not_now(jobs: &Jobs) -> Result<(), Failure> {
    if jobs.makes_stick() {
        return Err(Failure::new(FailureKind::Other, "Not now", "A USB stick is being made right now. Wait until it is finished, or stop it first."));
    }
    Ok(())
}

/// The installer drive from before, if nobody has said yet how it went.
#[tauri::command(async)]
pub fn returning() -> Option<Return> {
    why::returning()
}

#[tauri::command(async)]
pub fn macos_runs() {
    why::macos_runs();
}

/// Only what Hackbook remembers. The drive and the files stay.
#[tauri::command(async)]
pub fn start_over() {
    why::start_over();
}

/// Drives that are connected now and have startup files or logs.
#[tauri::command(async)]
pub fn start_drives() -> Found {
    Visit::drives()
}

/// The same again as soon as one has come or gone, and otherwise after a few seconds.
#[tauri::command]
pub async fn wait_for_drive() -> Result<Found, String> {
    tauri::async_runtime::spawn_blocking(|| Visit::wait(WAIT)).await.map_err(|_| "Something went wrong on our side.".into())
}

/// Asks for the drive. Its id, or nothing if the person closes the dialog.
#[tauri::command]
pub async fn choose_drive(app: AppHandle, window: WebviewWindow, visit: State<'_, Visit>) -> Result<Option<String>, Failure> {
    let picked = crate::editor::made_up_choice().or_else(|| {
        let dialog = app.dialog().file().set_parent(&window).set_title("Choose the Drive That You Started From");
        dialog.blocking_pick_folder()?.into_path().ok()
    });
    picked.map(|folder| visit.choose(&folder)).transpose()
}

#[tauri::command(async)]
pub fn why_it_stopped(visit: State<Visit>, id: &str) -> Result<Why, Failure> {
    visit.why(id)
}

#[tauri::command(async)]
pub fn start_log(visit: State<Visit>) -> Result<LogText, Failure> {
    visit.log()
}

/// What the screen showed last: a name of `Seen` and the line that the person could read. Gives the next thing to try.
/// `helped`: whether macOS came further with the last change, if the answer before has asked for it. `step`: what the person
/// has done by hand before the screen showed this.
#[tauri::command(async)]
pub fn screen_showed(visit: State<Visit>, seen: &str, line: &str, helped: Option<bool>, step: Option<&str>) -> Result<Answer, Failure> {
    step.map(|step| visit.helped(step, seen, line)).transpose()?;
    visit.saw(seen, line, helped)
}

/// The same answer again, after the last change was taken back.
#[tauri::command(async)]
pub fn next_answer(visit: State<Visit>) -> Result<Answer, Failure> {
    visit.answer()
}

/// `shown`: the step on the page. `missing`: the BIOS does not have the setting.
#[tauri::command(async)]
pub fn did_not_help(visit: State<Visit>, shown: &str, missing: bool) -> Result<Answer, Failure> {
    visit.did_not_help(shown, missing)
}

/// The installer or macOS was on the screen, so nothing has to be changed.
#[tauri::command(async)]
pub fn installer_appeared(visit: State<Visit>) -> Result<(), Failure> {
    visit.appeared()
}

/// The page for a PC that has never started from the drive.
#[tauri::command(async)]
pub fn passed_by(visit: State<Visit>) -> Result<Why, Failure> {
    visit.passed_by()
}

#[tauri::command(async)]
pub fn how_to_restart(visit: State<Visit>) -> Result<String, Failure> {
    visit.how_to_restart()
}

/// What `change` would do: "repair", or the id of a try. It can need a download. `helped`: macOS came further with the
/// last try, so it stays.
#[tauri::command(async)]
pub fn plan_change(visit: State<Visit>, change: &str, helped: bool) -> Result<Plan, Failure> {
    visit.plan(change, helped)
}

#[tauri::command]
pub fn stop_plan(visit: State<Visit>) {
    visit.stop();
}

/// Makes the change that was planned last.
#[tauri::command(async)]
pub fn make_change(window: WebviewWindow, visit: State<Visit>, jobs: State<Jobs>) -> Result<Done, Failure> {
    not_now(&jobs)?;
    let done = visit.apply();
    leave(&window, &visit);
    done
}

#[tauri::command(async)]
pub fn undo_change(window: WebviewWindow, visit: State<Visit>, jobs: State<Jobs>) -> Result<(), Failure> {
    not_now(&jobs)?;
    let done = visit.undo();
    leave(&window, &visit);
    done
}

/// Closes the window if somebody wanted that during a change.
pub(crate) fn leave(window: &WebviewWindow, visit: &Visit) {
    if visit.may_leave() {
        let _ = window.close();
    }
}
