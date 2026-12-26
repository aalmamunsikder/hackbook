#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod after;
mod commands;
mod editor;
mod frame;
mod installed;
mod ports;
mod redraw;
mod settings;
mod setup;
mod show;
mod stick;
mod why;

use hackbook_desk::{real, system};
use tauri::{Emitter, Manager};

fn main() {
    // Hackbook starts itself with administrator rights only to read one folder. That copy never
    // opens a window, and the window never runs with those rights.
    if hackbook_host::run_helper_if_asked() {
        return;
    }
    // On Windows also to write the installer drive, after the person has allowed it.
    if hackbook_desk::run_writer_if_asked() {
        return;
    }
    // And to add OpenCore to the start list of the PC, on Linux too.
    if hackbook_desk::run_start_list_if_asked() {
        return;
    }
    let context = tauri::generate_context!();
    if let Some(setup) = setup::find() {
        std::process::exit(setup::run(setup, context));
    }
    if hackbook_host::is_administrator() {
        eprintln!("Please start Hackbook without administrator rights.");
        std::process::exit(1);
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::Jobs::default())
        .manage(commands::Pcs::default())
        .manage(std::sync::Arc::<stick::Bench>::default())
        .manage(std::sync::Arc::<ports::Checking>::default())
        .manage(editor::Desk::default())
        .manage(hackbook_desk::why::Visit::default())
        .manage(after::Samples::default())
        .manage(installed::Area(hackbook_desk::installed::Home::open().map(std::sync::Arc::new)))
        .manage(redraw::Redrawn::default())
        .setup(|app| {
            frame::prepare(app, frame::HACKBOOK)?;
            frame::never_hidden(app)?;
            redraw::prepare(app)?;
            ports::remember_in_background(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            // Nobody closes the window by accident while a stick is half finished. The page says so.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.state::<commands::Jobs>().makes_stick() {
                    api.prevent_close();
                    let _ = window.emit("stick-is-being-made", ());
                } else if window.state::<hackbook_desk::why::Visit>().holds() {
                    // It takes a few seconds, and then the window closes by itself.
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::ready,
            redraw::redrawn,
            commands::demo,
            commands::system,
            commands::sample,
            commands::check,
            commands::tell_shape,
            commands::cores_in_doubt,
            commands::tell_cores,
            commands::tell_display,
            commands::questions,
            commands::tries_so_far,
            commands::last_files,
            commands::guide,
            ports::ports,
            ports::wait_for_ports,
            ports::keep_ports,
            ports::skip_ports,
            commands::build,
            commands::show_files,
            commands::stop,
            stick::about_macos,
            stick::get_macos,
            stick::sticks,
            stick::wait_for_sticks,
            stick::close_sticks,
            stick::look_at_stick,
            stick::may_erase,
            stick::write,
            stick::watch_stick,
            stick::last_stick,
            stick::show_macos,
            settings::kept_here,
            settings::delete_downloads,
            settings::new_serial_number,
            settings::show_builds,
            settings::for_agents,
            settings::newer_version,
            settings::show_newer_version,
            editor::editor_places,
            editor::editor_open_own,
            editor::editor_open_made,
            editor::editor_open_folder, editor::editor_repair,
            editor::editor_close,
            editor::editor_page,
            editor::editor_edit,
            editor::editor_undo,
            editor::editor_redo,
            editor::editor_add,
            editor::editor_patch_dmar,
            editor::editor_drivers,
            editor::editor_get_drivers,
            editor::editor_update_drivers,
            editor::editor_update_opencore,
            editor::editor_stop_getting,
            editor::editor_review,
            editor::editor_save,
            editor::editor_versions,
            editor::editor_restore,
            editor::editor_show,
            after::after,
            after::tell_after,
            after::fix_after,
            after::graphics_done,
            after::change_start_list,
            after::plan_sound,
            after::put_sound,
            installed::in_macos,
            installed::look_at_macos,
            installed::tell_home,
            installed::play_music,
            installed::stop_music,
            installed::home_greeted,
            installed::home_can_open,
            installed::home_open_files,
            installed::home_updates,
            installed::home_ready,
            installed::home_startup,
            installed::home_set_startup,
            installed::home_tiles,
            installed::home_repair,
            installed::home_change,
            installed::home_change_drive,
            installed::home_solved,
            installed::home_backups,
            installed::home_update_stick,
            installed::home_export,
            installed::home_settings,
            installed::home_patcher,
            why::returning,
            why::macos_runs,
            why::start_over,
            why::start_drives,
            why::wait_for_drive,
            why::choose_drive,
            why::why_it_stopped,
            why::start_log,
            why::plan_change,
            why::stop_plan,
            why::make_change,
            why::undo_change,
            commands::save_report,
            commands::open_report,
        ])
        .build(context)
        .expect("Hackbook could not start")
        .run(|app, event| {
            // The window is gone. A stick is brought to a safe end before the program ends too.
            if let tauri::RunEvent::Exit = event {
                installed::stop_music(app.state());
                app.state::<commands::Jobs>().wind_down();
                while app.state::<hackbook_desk::why::Visit>().holds() {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        });
}
