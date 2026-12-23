//! Folders in the file manager, and one page in the browser.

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

/// The page with the newest version, in the person's own browser.
pub fn open_news_page() -> Result<(), String> {
    let wrong = |_| format!("The browser could not be opened. The page is {}", hackbook_desk::news::PAGE);
    #[cfg(target_os = "linux")]
    return gtk::gio::AppInfo::launch_default_for_uri(hackbook_desk::news::PAGE, gtk::gio::AppLaunchContext::NONE).map_err(wrong);
    #[cfg(not(target_os = "linux"))]
    {
        let program = if cfg!(windows) { "explorer" } else { "open" };
        std::process::Command::new(program).arg(hackbook_desk::news::PAGE).spawn().map(drop).map_err(wrong)
    }
}
