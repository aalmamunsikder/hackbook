//! Folders in the file manager, and two pages in the browser.

use hackbook_core::card::Address;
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
    open_page(hackbook_desk::news::PAGE).map_err(|()| format!("The browser could not be opened. The page is {}", hackbook_desk::news::PAGE))
}

/// The form for a report, with its lines filled in. An [`Address`] can't be anything else. The person sends it, or not.
pub fn open_form(address: &Address) -> Result<(), String> {
    open_page(address.as_str()).map_err(|()| "Choose Copy Text, and paste it on github.com/aalmamunsikder/hackbook/issues. Nothing was sent.".into())
}

/// Test builds can write the address into a file, so that no test opens a real browser.
fn open_page(address: &str) -> Result<(), ()> {
    #[cfg(debug_assertions)]
    if let Some(file) = std::env::var_os("HACKBOOK_BROWSER") {
        return std::fs::write(file, address).map_err(drop);
    }
    if cfg!(test) {
        return Err(());
    }
    #[cfg(target_os = "linux")]
    return gtk::gio::AppInfo::launch_default_for_uri(address, gtk::gio::AppLaunchContext::NONE).map_err(drop);
    #[cfg(not(target_os = "linux"))]
    {
        // The file manager of Windows can show a folder in place of a page whose address has a question in it.
        let (program, first) = if cfg!(windows) { ("rundll32", Some("url.dll,FileProtocolHandler")) } else { ("open", None) };
        std::process::Command::new(program).args(first).arg(address).spawn().map(drop).map_err(drop)
    }
}
