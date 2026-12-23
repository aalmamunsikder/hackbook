//! The window frame. Windows and macOS draw the shadow of a frameless window
//! themselves. On Linux nobody does, so the page draws it inside a clear margin,
//! and we tell the desktop that this margin is not part of the window.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use tauri::{App, LogicalSize, Manager, PhysicalPosition, WebviewWindow};

/// A window appears once its page is drawn. After this time it appears anyway, so that a slow
/// start or a fault is never a program that nobody can see.
const PATIENCE: Duration = Duration::from_secs(8);

struct Look {
    drawn: bool,
    /// The real title, while the window says that it is still starting.
    title: Option<String>,
}
static LOOK: Mutex<Look> = Mutex::new(Look { drawn: false, title: None });

/// Call it at the start, on the main thread.
pub fn never_hidden(app: &App) -> tauri::Result<()> {
    let window = app.get_webview_window("main").expect("the main window is in tauri.conf.json");
    let title = window.title()?;
    std::thread::spawn(move || {
        std::thread::sleep(PATIENCE);
        // Nothing here may wait for the main thread, which may wait for this lock.
        let mut look = LOOK.lock().unwrap_or_else(PoisonError::into_inner);
        if !look.drawn {
            let _ = window.set_title(&format!("{title} is starting"));
            look.title = Some(title);
            let _ = window.show();
        }
    });
    Ok(())
}

/// The page is drawn.
pub fn drawn(window: &WebviewWindow) -> tauri::Result<()> {
    let mut look = LOOK.lock().unwrap_or_else(PoisonError::into_inner);
    look.drawn = true;
    if let Some(title) = look.title.take() {
        window.set_title(&title)?;
    }
    window.show()?;
    window.set_focus()
}

#[cfg(target_os = "linux")]
pub const MARGIN: i32 = 32;

#[cfg(not(target_os = "linux"))]
pub fn prepare(app: &mut App, size: Size) -> tauri::Result<()> {
    let window = app.get_webview_window("main").expect("the main window is in tauri.conf.json");
    place(&window, size, 0.0)
}

#[cfg(not(target_os = "linux"))]
pub fn inset(_window: &WebviewWindow) -> bool {
    false
}

/// Of a window without its margin. Below the usual height the pages scroll.
#[derive(Clone, Copy)]
pub struct Size {
    pub usual: (f64, f64),
    pub least: (f64, f64),
}
pub const HACKBOOK: Size = Size { usual: (1120.0, 660.0), least: (1040.0, 560.0) };

/// Of one side, in points: how long the window is, and how far from the start of the room.
/// A window that is longer than the room begins where the room begins, so its buttons stay in reach.
fn fit(room: f64, usual: f64, least: f64, around: f64) -> (f64, f64) {
    let long = (room - around).clamp(least, usual) + around;
    (long, ((room - long) / 2.0).max(0.0))
}

/// In the middle of the screen, without the part that the taskbar covers. A small screen, or
/// one with large text, has less room than the usual size.
fn place(window: &WebviewWindow, size: Size, around: f64) -> tauri::Result<()> {
    let Some(monitor) = window.primary_monitor()? else {
        return window.set_size(LogicalSize::new(size.usual.0 + around, size.usual.1 + around));
    };
    let (area, k) = (*monitor.work_area(), monitor.scale_factor());
    let (width, left) = fit(f64::from(area.size.width) / k, size.usual.0, size.least.0, around);
    let (height, top) = fit(f64::from(area.size.height) / k, size.usual.1, size.least.1, around);
    window.set_size(LogicalSize::new(width, height))?;
    // The hidden window does not know its new size yet, so center() would use the old one.
    window.set_position(PhysicalPosition::new(area.position.x + (left * k) as i32, area.position.y + (top * k) as i32))
}

#[cfg(target_os = "linux")]
pub fn prepare(app: &mut App, size: Size) -> tauri::Result<()> {
    use gtk::prelude::*;
    use tauri::Emitter;

    let window = app.get_webview_window("main").expect("the main window is in tauri.conf.json");
    let gtk_window = window.gtk_window()?;
    // tao gives the window an empty title bar on Wayland. GTK would then set the shadow
    // width to 0 on every layout and shape() back to 32, sixty times a second.
    gtk_window.set_titlebar(None::<&gtk::Widget>);
    let start = floating(&gtk_window);
    let around = if start { f64::from(2 * MARGIN) } else { 0.0 };
    least(&window, size, start)?;
    place(&window, size, around)?;

    gtk_window.connect_size_allocate(|w, _| shape(w));
    let page = window.clone();
    let was = std::cell::Cell::new(start);
    let update = std::rc::Rc::new(move |w: &gtk::ApplicationWindow| {
        shape(w);
        let now = floating(w);
        if was.replace(now) != now {
            let _ = least(&page, size, now);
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
fn least(window: &WebviewWindow, size: Size, floating: bool) -> tauri::Result<()> {
    let around = if floating { f64::from(2 * MARGIN) } else { 0.0 };
    window.set_min_size(Some(LogicalSize::new(size.least.0 + around, size.least.1 + around)))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_stays_in_the_free_part_of_the_screen() {
        // A usual screen, and a small one with a taskbar.
        assert_eq!(fit(1032.0, 660.0, 560.0, 0.0), (660.0, 186.0));
        assert_eq!(fit(612.0, 660.0, 560.0, 0.0), (612.0, 0.0));
        // Too small for it: the top left corner is in reach.
        assert_eq!(fit(1024.0, 1120.0, 1040.0, 0.0), (1040.0, 0.0));
        // The margin for the shadow counts too.
        assert_eq!(fit(1000.0, 660.0, 560.0, 64.0), (724.0, 138.0));
    }
}
