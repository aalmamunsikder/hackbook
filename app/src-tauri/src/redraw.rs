//! WebKit draws the window in a process of its own. If that process ends by a fault,
//! nothing draws our frameless window any more: it disappears, and Hackbook runs on unseen.
//! So the page is loaded again, and the person is told. After several faults in a short
//! time that does not help, so a plain dialog says so and Hackbook ends.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tauri::State;

/// Whether the page was loaded again and nobody has been told yet.
#[derive(Default)]
pub struct Redrawn(AtomicBool);

/// The page asks this once when it starts.
#[tauri::command]
pub fn redrawn(state: State<Redrawn>) -> bool {
    state.0.swap(false, Ordering::SeqCst)
}

/// Decides from the times of the faults if another try makes sense.
#[derive(Default)]
struct Faults(Vec<Instant>);

impl Faults {
    const MOST: usize = 3;
    const WITHIN: Duration = Duration::from_secs(60);

    fn try_again(&mut self, now: Instant) -> bool {
        self.0.retain(|at| now.duration_since(*at) < Self::WITHIN);
        self.0.push(now);
        self.0.len() < Self::MOST
    }
}

#[cfg(target_os = "linux")]
pub fn prepare(app: &tauri::App) -> tauri::Result<()> {
    use tauri::Manager;
    use webkit2gtk::{WebProcessTerminationReason, WebViewExt};

    let window = app.get_webview_window("main").expect("the main window is in tauri.conf.json");
    let handle = app.handle().clone();
    window.with_webview(move |view| {
        let faults = std::cell::RefCell::new(Faults::default());
        view.inner().connect_web_process_terminated(move |view, reason| {
            let why = match reason {
                WebProcessTerminationReason::Crashed => "a fault",
                WebProcessTerminationReason::ExceededMemoryLimit => "too little memory",
                _ => "an unknown reason",
            };
            eprintln!("The part that draws the window stopped because of {why}.");
            // Nobody listens to the running job any more, and the new page doesn't know it.
            // A stick is finished all the same, and the new page hears of it with `watch_stick`.
            handle.state::<crate::commands::Jobs>().end();
            if faults.borrow_mut().try_again(Instant::now()) {
                handle.state::<Redrawn>().0.store(true, Ordering::SeqCst);
                view.reload();
            } else {
                give_up(&handle);
            }
        });
    })
}

#[cfg(not(target_os = "linux"))]
pub fn prepare(_app: &tauri::App) -> tauri::Result<()> {
    Ok(())
}

#[cfg(target_os = "linux")]
fn give_up(app: &tauri::AppHandle) {
    use gtk::prelude::*;
    let dialog = gtk::MessageDialog::new(
        None::<&gtk::Window>,
        gtk::DialogFlags::MODAL,
        gtk::MessageType::Error,
        gtk::ButtonsType::Close,
        "Hackbook can't draw its window",
    );
    dialog.set_secondary_text(Some(
        "This happened several times in a row, so Hackbook closes now. Files that were finished are still there. If a USB stick was being made, make it again. Restart the computer and open Hackbook again.",
    ));
    let app = app.clone();
    dialog.connect_response(move |dialog, _| {
        dialog.close();
        app.exit(1);
    });
    dialog.show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_gives_up_only_after_several_faults_in_a_short_time() {
        let (start, s) = (Instant::now(), Duration::from_secs);
        let mut quick = Faults::default();
        assert_eq!([0, 5, 10].map(|at| quick.try_again(start + s(at))), [true, true, false]);
        let mut slow = Faults::default();
        assert!([0, 40, 80, 120, 160].iter().all(|at| slow.try_again(start + s(*at))));
    }
}
