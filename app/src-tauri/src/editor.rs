//! The editor for startup files: the commands of the window. The work is in `hackbook_desk::editor`,
//! which the agent interface uses too.

use crate::commands::{open, Jobs, Pcs, Source};
use crate::show::open_folder;
use crate::stick::Bench;
use hackbook_core::make::{Failure, FailureKind};
use hackbook_core::versions::Release;
pub use hackbook_desk::editor::Desk;
use hackbook_desk::editor::{Ask, Frame, Offer, Opened, OwnFiles, Review, Saved, Shown, Updated, Version};
use hackbook_efi::{Edit, List};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

fn failure(title: &str, body: impl Into<String>) -> Failure {
    Failure::new(FailureKind::Other, title, body)
}

const MAKES_STICK: &str = "A USB stick is being made right now. Wait until it is finished, or stop it first.";

fn not_now(jobs: &Jobs) -> Result<(), Failure> {
    if jobs.makes_stick() { Err(failure("Not now", MAKES_STICK)) } else { Ok(()) }
}

/// The stick gets these files from now on.
pub(crate) fn use_folder(jobs: &Jobs, bench: &Bench, folder: Option<PathBuf>) {
    if folder.is_some() {
        *open(&jobs.made) = folder;
        bench.close();
    }
}

/// In a test build a text file can stand in for the person in a file dialog: it has the path.
pub(crate) fn made_up_choice() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(file) = std::env::var_os("HACKBOOK_PICK").filter(|file| !file.is_empty()) {
        return Some(PathBuf::from(std::fs::read_to_string(file).unwrap_or_default().trim()));
    }
    None
}

#[tauri::command(async)]
pub fn editor_places() -> Result<Vec<OwnFiles>, Failure> {
    Desk::places()
}

#[tauri::command(async)]
pub fn editor_open_own(desk: State<Desk>, id: &str) -> Result<Frame, Failure> {
    desk.open_own(id)
}

/// The files for this version and drive. Nothing if they are gone.
#[tauri::command(async)]
pub fn editor_open_made(desk: State<Desk>, pcs: State<Pcs>, pc: usize, release: Release, drive: &str) -> Result<Option<Frame>, Failure> {
    let source = pcs.get(pc).map_err(|error| failure("Check this PC again", error))?;
    let Source::Real(real) = &*source else { return Err(failure("This is a sample PC", "It has no files.")) };
    desk.open_made(real, release, drive)
}

/// Puts an earlier version in the place of files with damaged settings, and opens it.
#[tauri::command(async)]
pub fn editor_repair(desk: State<Desk>, jobs: State<Jobs>, id: &str) -> Result<Frame, Failure> {
    not_now(&jobs)?;
    desk.repair(id)
}

/// Nothing if the person has closed the dialog.
#[tauri::command]
pub async fn editor_open_folder(app: AppHandle, window: WebviewWindow, desk: State<'_, Desk>) -> Result<Option<Opened>, Failure> {
    let picked = made_up_choice().or_else(|| {
        let dialog = app.dialog().file().set_parent(&window).set_title("Choose the Folder or USB Stick with EFI in It");
        dialog.blocking_pick_folder()?.into_path().ok()
    });
    picked.map(|folder| desk.open_folder(&folder)).transpose()
}

#[tauri::command]
pub fn editor_close(desk: State<Desk>) {
    desk.close();
}

/// `reveal` shows serial numbers. Without `ask` it is only the frame, for the overview.
#[tauri::command(async)]
pub fn editor_page(desk: State<Desk>, ask: Option<Ask>, reveal: bool) -> Result<Shown, Failure> {
    desk.page(ask, reveal)
}

#[tauri::command(async)]
pub fn editor_edit(desk: State<Desk>, edit: Edit) -> Result<(), Failure> {
    desk.edit(&edit)
}

#[tauri::command(async)]
pub fn editor_undo(desk: State<Desk>) -> Result<bool, Failure> {
    desk.undo()
}

#[tauri::command(async)]
pub fn editor_redo(desk: State<Desk>) -> Result<bool, Failure> {
    desk.redo()
}

/// A driver, table or tool from this computer. `false` if the person has closed the dialog.
#[tauri::command]
pub async fn editor_add(app: AppHandle, window: WebviewWindow, desk: State<'_, Desk>, list: List) -> Result<bool, Failure> {
    let picked = made_up_choice().or_else(|| {
        let dialog = app.dialog().file().set_parent(&window);
        match list {
            List::Kexts => dialog.set_title("Choose a Driver (.kext)").blocking_pick_folder(),
            List::Tables => dialog.set_title("Choose a Hardware Table (.aml)").add_filter("Hardware table", &["aml", "AML"]).blocking_pick_file(),
            List::Drivers | List::Tools => dialog.set_title("Choose a File (.efi)").add_filter("Program for the start", &["efi", "EFI"]).blocking_pick_file(),
        }?.into_path().ok()
    });
    let Some(picked) = picked else { return Ok(false) };
    desk.add_file(list, &picked).map(|()| true)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DmarSummary {
    pub input_bytes: usize,
    pub output_bytes: usize,
    pub checksum: String,
    pub drhd_units: usize,
    pub kept_rmrr_ranges: Vec<String>,
    pub stripped_rmrr_count: usize,
    pub flags: String,
}

/// Picks an OEM `dmar.aml`, builds a surgical `SSDT-DMAR.aml`, and adds it to the open EFI.
#[tauri::command]
pub async fn editor_patch_dmar(app: AppHandle, window: WebviewWindow, desk: State<'_, Desk>, keep_igpu_rmrr: bool) -> Result<Option<DmarSummary>, Failure> {
    let picked = app
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Choose OEM DMAR Table (.aml)")
        .add_filter("ACPI DMAR table", &["aml", "AML", "bin"])
        .blocking_pick_file()
        .and_then(|p| p.into_path().ok());
    let Some(picked) = picked else { return Ok(None) };
    let raw = std::fs::read(&picked).map_err(|e| Failure::new(hackbook_core::make::FailureKind::Other, "Could not read DMAR table", e.to_string()))?;
    let policy = hackbook_acpi::dmar::DmarPolicy { keep_igpu_rmrr, clear_opt_in_flag: true };
    let patched = hackbook_acpi::dmar::patch(&raw, policy).map_err(|e| Failure::new(hackbook_core::make::FailureKind::Other, "Could not patch DMAR table", e.to_string()))?;
    let tmp = std::env::temp_dir().join("SSDT-DMAR.aml");
    std::fs::write(&tmp, &patched.bytes).map_err(|e| Failure::new(hackbook_core::make::FailureKind::Other, "Could not write SSDT-DMAR.aml", e.to_string()))?;
    let add_res = desk.add_file(List::Tables, &tmp);
    let _ = std::fs::remove_file(&tmp);
    add_res?;
    let checksum = patched.bytes.get(9).copied().unwrap_or(0);
    Ok(Some(DmarSummary {
        input_bytes: raw.len(),
        output_bytes: patched.bytes.len(),
        checksum: format!("0x{checksum:02x}"),
        drhd_units: patched.drhd_count,
        kept_rmrr_ranges: patched.kept_rmrr_ranges.iter().map(|(b, l)| format!("0x{b:08x}..0x{l:08x}")).collect(),
        stripped_rmrr_count: patched.stripped_rmrr_count,
        flags: format!("0x{:02x} -> 0x{:02x}", patched.original_flags, patched.patched_flags),
    }))
}

#[tauri::command(async)]
pub fn editor_drivers(desk: State<Desk>, list: List) -> Result<Vec<Offer>, Failure> {
    desk.offers(list)
}

/// Downloads drivers from GitHub, if they are not here yet, and puts them into the files.
#[tauri::command(async)]
pub fn editor_get_drivers(desk: State<Desk>, files: Vec<String>) -> Result<(), Failure> {
    desk.get_drivers(&files)
}

/// All drivers that have a newer version, or only this one.
#[tauri::command(async)]
pub fn editor_update_drivers(desk: State<Desk>, file: Option<&str>) -> Result<(), Failure> {
    desk.update_drivers(file)
}

/// Puts the newest OpenCore into the files, with a copy of the ones from before.
#[tauri::command(async)]
pub fn editor_update_opencore(desk: State<Desk>, jobs: State<Jobs>, bench: State<Arc<Bench>>) -> Result<Updated, Failure> {
    not_now(&jobs)?;
    let (updated, folder) = desk.renew()?;
    use_folder(&jobs, &bench, folder);
    Ok(updated)
}

#[tauri::command]
pub fn editor_stop_getting(desk: State<Desk>) {
    desk.stop_getting();
}

#[tauri::command(async)]
pub fn editor_review(desk: State<Desk>) -> Result<Review, Failure> {
    desk.review()
}

#[tauri::command(async)]
pub fn editor_save(desk: State<Desk>, jobs: State<Jobs>, bench: State<Arc<Bench>>, mark: &str) -> Result<Saved, Failure> {
    not_now(&jobs)?;
    let (saved, folder) = desk.save(mark)?;
    use_folder(&jobs, &bench, folder);
    Ok(saved)
}

#[tauri::command(async)]
pub fn editor_versions(desk: State<Desk>) -> Result<Vec<Version>, Failure> {
    desk.versions()
}

#[tauri::command(async)]
pub fn editor_restore(desk: State<Desk>, jobs: State<Jobs>, bench: State<Arc<Bench>>, id: &str) -> Result<Saved, Failure> {
    not_now(&jobs)?;
    let (saved, folder) = desk.restore(id)?;
    use_folder(&jobs, &bench, folder);
    Ok(saved)
}

/// The folder with the files in the file manager.
#[tauri::command(async)]
pub fn editor_show(desk: State<Desk>) -> Result<(), Failure> {
    open_folder(&desk.folder()?).map_err(|error| failure("The folder can't be shown", error))
}
