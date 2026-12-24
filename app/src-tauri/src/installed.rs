//! "Your Hackintosh", while macOS runs. The work is in `hackbook_desk::installed`.

use hackbook_core::after::Id;
use hackbook_core::make::Failure;
use hackbook_desk::installed::{Home, Overview};
use std::sync::Arc;
use tauri::State;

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
