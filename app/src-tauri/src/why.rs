//! After a start from the installer drive: what the window can ask for. The work is in `hackbook_desk::why`.

use crate::commands::Jobs;
use hackbook_core::make::{Failure, FailureKind};
use hackbook_desk::why::{self, Done, Found, LogText, Plan, Return, Visit, Why};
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
