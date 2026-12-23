//! Folders in the file manager.

use std::path::Path;

/// Opens a folder in the file manager of this desktop.
#[cfg(target_os = "linux")]
pub fn open_folder(folder: &Path) -> Result<(), String> {
    use gtk::gio::{prelude::FileExt, AppInfo, AppLaunchContext, File};
    let uri = File::for_path(folder).uri();
    AppInfo::launch_default_for_uri(&uri, AppLaunchContext::NONE).map_err(|_| "The folder could not be opened.".into())
}

#[cfg(not(target_os = "linux"))]
pub fn open_folder(folder: &Path) -> Result<(), String> {
    let program = if cfg!(windows) { "explorer" } else { "open" };
    std::process::Command::new(program).arg(folder).spawn().map(drop).map_err(|_| "The folder could not be opened.".into())
}
