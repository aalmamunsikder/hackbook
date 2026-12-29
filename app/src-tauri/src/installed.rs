//! "Your Hackintosh", while macOS runs. The work is in `hackbook_desk::installed`.

use hackbook_core::after::Id;
use crate::editor::made_up_choice;
use hackbook_core::make::{Failure, FailureKind};
use hackbook_desk::editor::{Desk, Frame};
use hackbook_desk::installed::{self, Answer, Backups, Change, Home, Overview, Problem, Ready, Repair, Set, Startup, Tile, Updates};
use std::sync::Arc;
use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

/// `None` on every other system.
pub struct Area(pub Option<Arc<Home>>);

/// The person sees this area. That is known at once, before anything is looked at.
#[tauri::command]
pub fn in_macos(area: State<Area>) -> bool {
    area.0.is_some()
}

#[tauri::command]
pub async fn look_at_macos(area: State<'_, Area>) -> Result<Option<Overview>, String> {
    let Some(home) = area.0.clone() else { return Ok(None) };
    tauri::async_runtime::spawn_blocking(move || Some(home.look())).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub fn tell_home(area: State<Area>, id: Id, works: bool) -> Result<Option<Overview>, Failure> {
    area.0.as_ref().map(|home| home.tell(id, works)).transpose()
}

#[tauri::command]
pub fn play_music(area: State<Area>) -> Result<Option<String>, Failure> {
    area.0.as_ref().map_or(Ok(None), |home| home.play())
}

#[tauri::command]
pub fn stop_music(area: State<Area>) {
    if let Some(home) = &area.0 {
        home.quiet();
    }
}

/// The pages below exist only in macOS.
fn home(area: &State<Area>) -> Result<Arc<Home>, Failure> {
    area.0.clone().ok_or_else(|| Failure::new(FailureKind::Other, "This needs macOS", "Open Hackbook in the macOS of your hackintosh."))
}

#[tauri::command]
pub fn home_greeted(area: State<Area>) -> Result<(), Failure> {
    home(&area)?.greeted();
    Ok(())
}

/// Whether the startup files can be opened without a password.
#[tauri::command(async)]
pub fn home_can_open(area: State<Area>) -> Result<bool, Failure> {
    Ok(home(&area)?.can_open())
}

/// macOS can ask for the password. That takes as long as the person needs.
#[tauri::command(async)]
pub fn home_open_files(area: State<Area>, desk: State<Desk>) -> Result<Frame, Failure> {
    home(&area)?.open_files(&desk)
}

#[tauri::command(async)]
pub fn home_updates(area: State<Area>, desk: State<Desk>) -> Result<Updates, Failure> {
    Ok(home(&area)?.updates(&desk))
}

#[tauri::command(async)]
pub fn home_ready(area: State<Area>) -> Result<Vec<Ready>, Failure> {
    Ok(home(&area)?.ready())
}

#[tauri::command(async)]
pub fn home_startup(desk: State<Desk>) -> Result<Startup, Failure> {
    installed::startup(&desk)
}

#[tauri::command(async)]
pub fn home_set_startup(desk: State<Desk>, what: Set) -> Result<Startup, Failure> {
    installed::set(&desk, what)?;
    installed::startup(&desk)
}

#[tauri::command(async)]
pub fn home_tiles(area: State<Area>) -> Result<Vec<Tile>, Failure> {
    Ok(home(&area)?.tiles())
}

#[tauri::command(async)]
pub fn home_repair(area: State<Area>, id: Problem) -> Result<Repair, Failure> {
    Ok(home(&area)?.repair(id))
}

/// The person has said that the PC does not wake up after a sleep.
#[tauri::command(async)]
pub fn home_no_wake(area: State<Area>) -> Result<Repair, Failure> {
    Ok(home(&area)?.no_wake())
}

/// Changes how macOS sleeps, or takes that back. macOS asks for the password, and that takes as long as the person needs.
#[tauri::command(async)]
pub fn home_hibernation(area: State<Area>, answer: Answer) -> Result<(), Failure> {
    home(&area)?.hibernation(answer)
}

/// The files that are open would not know about a change beside them, so they are closed.
#[tauri::command(async)]
pub fn home_change(area: State<Area>, desk: State<Desk>, id: Problem, change: Change) -> Result<(), Failure> {
    home(&area)?.change(id, change)?;
    desk.close();
    Ok(())
}

#[tauri::command(async)]
pub fn home_change_drive(area: State<Area>, desk: State<Desk>, id: Problem) -> Result<bool, Failure> {
    let changed = home(&area)?.change_drive(id)?;
    desk.close();
    Ok(changed)
}

#[tauri::command(async)]
pub fn home_solved(area: State<Area>, desk: State<Desk>, id: Problem, works: bool) -> Result<(), Failure> {
    let done = home(&area)?.solved(id, works);
    if !works {
        desk.close();
    }
    done
}

#[tauri::command(async)]
pub fn home_backups(area: State<Area>, desk: State<Desk>) -> Result<Backups, Failure> {
    home(&area)?.backups(&desk)
}

#[tauri::command(async)]
pub fn home_update_stick(area: State<Area>, desk: State<Desk>) -> Result<(), Failure> {
    home(&area)?.update_stick(&desk)
}

/// The editor reads the files of the drive anew after that.
#[tauri::command(async)]
pub fn home_update_drive(area: State<Area>, desk: State<Desk>) -> Result<(), Failure> {
    home(&area)?.update_drive()?;
    desk.close();
    Ok(())
}

/// The name of the chosen folder. Nothing if the person has closed the dialog.
#[tauri::command]
pub async fn home_export(app: AppHandle, window: WebviewWindow, area: State<'_, Area>, desk: State<'_, Desk>) -> Result<Option<String>, Failure> {
    let home = home(&area)?;
    let picked = made_up_choice().or_else(|| {
        let dialog = app.dialog().file().set_parent(&window).set_title("Choose a Folder for the Copy");
        dialog.blocking_pick_folder()?.into_path().ok()
    });
    let Some(folder) = picked else { return Ok(None) };
    home.export(&desk, &folder)?;
    Ok(Some(folder.file_name().map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned())))
}

#[tauri::command(async)]
pub fn home_settings(area: State<Area>, page: &str) -> Result<(), Failure> {
    home(&area)?.settings(page)
}

#[tauri::command(async)]
pub fn home_patcher(area: State<Area>) -> Result<(), Failure> {
    home(&area)?.open_patcher()
}
