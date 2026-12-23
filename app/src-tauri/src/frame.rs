//! The window frame. Windows and macOS draw the shadow of a frameless window
//! themselves. On Linux nobody does, so the page draws it inside a clear margin,
//! and we tell the desktop that this margin is not part of the window.

use tauri::{App, WebviewWindow};

#[cfg(target_os = "linux")]
pub const MARGIN: i32 = 32;

#[cfg(not(target_os = "linux"))]
pub fn prepare(_app: &mut App) -> tauri::Result<()> {
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn inset(_window: &WebviewWindow) -> bool {
    false
}

/// Of the window without its margin. Below the usual height the pages scroll.
#[cfg(target_os = "linux")]
const HEIGHT: f64 = 660.0;
#[cfg(target_os = "linux")]
const LEAST_HEIGHT: f64 = 560.0;

#[cfg(target_os = "linux")]
pub fn prepare(app: &mut App) -> tauri::Result<()> {
    use gtk::prelude::*;
    use tauri::{Emitter, LogicalSize, Manager};

    let window = app.get_webview_window("main").expect("the main window is in tauri.conf.json");
    let gtk_window = window.gtk_window()?;
    // tao gives the window an empty title bar on Wayland. GTK would then set the shadow
    // width to 0 on every layout and shape() back to 32, sixty times a second.
    gtk_window.set_titlebar(None::<&gtk::Widget>);
    let start = floating(&gtk_window);
    let around = if start { f64::from(2 * MARGIN) } else { 0.0 };
    least(&window, start)?;
    let monitor = window.primary_monitor()?;
    // A small screen, or one with large text, has less room than the usual height.
    let room = monitor.as_ref().map_or(HEIGHT, |m| f64::from(m.work_area().size.height) / m.scale_factor() - around);
    let height = room.clamp(LEAST_HEIGHT, HEIGHT);
    window.set_size(LogicalSize::new(1120.0 + around, height + around))?;
    // The hidden window does not know its new size yet, so center() would use the old one.
    if let Some(m) = monitor {
        let (area, k) = (*m.work_area(), m.scale_factor());
        let middle = |at: i32, room: u32, size: f64| at + ((f64::from(room) - (size + around) * k) / 2.0) as i32;
        window.set_position(tauri::PhysicalPosition::new(
            middle(area.position.x, area.size.width, 1120.0),
            middle(area.position.y, area.size.height, height),
        ))?;
    }

    gtk_window.connect_size_allocate(|w, _| shape(w));
    let page = window.clone();
    let was = std::cell::Cell::new(start);
    let update = std::rc::Rc::new(move |w: &gtk::ApplicationWindow| {
        shape(w);
        let now = floating(w);
        if was.replace(now) != now {
            let _ = least(&page, now);
            let _ = page.emit("frame", now);
        }
    });
    if let Some(screen) = WidgetExt::screen(&gtk_window) {
        let (same, w) = (update.clone(), gtk_window.clone());
        screen.connect_composited_changed(move |_| same(&w));
    }
    gtk_window.connect_window_state_event(move |w, _| {
        update(w);
        gtk::glib::Propagation::Proceed
    });
    Ok(())
}

/// The smallest size, with the margin only while there is one. Otherwise the
/// window comes back too tall after it was maximised.
#[cfg(target_os = "linux")]
fn least(window: &WebviewWindow, floating: bool) -> tauri::Result<()> {
    let around = if floating { f64::from(2 * MARGIN) } else { 0.0 };
    window.set_min_size(Some(tauri::LogicalSize::new(1040.0 + around, LEAST_HEIGHT + around)))
}

/// Not maximised, full screen or snapped to a side.
#[cfg(target_os = "linux")]
fn floating(w: &gtk::ApplicationWindow) -> bool {
    use gtk::{gdk::WindowState, prelude::*};
    // Without a compositor the clear margin would be black, so there is none then.
    if !WidgetExt::screen(w).is_some_and(|s| s.is_composited()) {
        return false;
    }
    w.window().is_none_or(|g| {
        !g.state().intersects(WindowState::MAXIMIZED | WindowState::FULLSCREEN | WindowState::TILED)
    })
}

#[cfg(target_os = "linux")]
fn shape(w: &gtk::ApplicationWindow) {
    use gtk::{cairo, prelude::*};
    let Some(g) = w.window() else { return };
    let m = if floating(w) { MARGIN } else { 0 };
    g.set_shadow_width(m, m, m, m);
    // Clicks on the shadow go to whatever is behind it, except for a thin edge to resize with.
    let grip = (m - 6).max(0);
    let area = cairo::RectangleInt::new(grip, grip, g.width() - 2 * grip, g.height() - 2 * grip);
    g.input_shape_combine_region(&cairo::Region::create_rectangle(&area), 0, 0);
}

#[cfg(target_os = "linux")]
pub fn inset(window: &WebviewWindow) -> bool {
    window.gtk_window().map(|w| floating(&w)).unwrap_or(false)
}
