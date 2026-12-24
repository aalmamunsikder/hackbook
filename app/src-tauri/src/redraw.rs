//! WebKit, or WebView2 on Windows, draws the window in a process of its own. If that process ends by a fault,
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
#[cfg_attr(target_os = "macos", allow(dead_code))]
struct Faults(Vec<Instant>);

#[cfg_attr(target_os = "macos", allow(dead_code))]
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

/// The same with WebView2. It shows a page of its own about the fault, and that one can't be used without a frame.
#[cfg(windows)]
pub fn prepare(app: &tauri::App) -> tauri::Result<()> {
    use tauri::Manager;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    };
    use webview2_com::ProcessFailedEventHandler;

    let window = app.get_webview_window("main").expect("the main window is in tauri.conf.json");
    let handle = app.handle().clone();
    window.with_webview(move |view| {
        let faults = std::cell::RefCell::new(Faults::default());
        let heard = ProcessFailedEventHandler::create(Box::new(move |view, event| {
            let (Some(view), Some(event)) = (view, event) else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            // SAFETY: the event is alive as long as we are asked, and the place for the answer is ours.
            unsafe { event.ProcessFailedKind(&mut kind)? };
            let all = kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
            // WebView2 starts its other helpers again without us.
            if !all && kind != COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                return Ok(());
            }
            handle.state::<crate::commands::Jobs>().end();
            // Without the main process there is nothing left that could load a page.
            if !all && faults.borrow_mut().try_again(Instant::now()) {
                handle.state::<Redrawn>().0.store(true, Ordering::SeqCst);
                // SAFETY: we are on the thread of the window, where WebView2 calls us.
                unsafe { view.Reload()? };
            } else {
                give_up(&handle);
            }
            Ok(())
        }));
        // Without this Hackbook works all the same. Only a fault would not be repaired.
        // SAFETY: this runs on the thread of the window, and WebView2 keeps what it was given.
        let _ = unsafe {
            view.controller().CoreWebView2().and_then(|core| core.add_ProcessFailed(&heard, &mut Default::default()))
        };
    })
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn prepare(_app: &tauri::App) -> tauri::Result<()> {
    Ok(())
}

#[cfg(any(target_os = "linux", windows))]
const TITLE: &str = "Hackbook can't draw its window";
#[cfg(any(target_os = "linux", windows))]
const WORDS: &str = "This happened several times in a row, so Hackbook closes now. Files that were finished are still there. If a USB stick was being made, make it again. Restart the computer and open Hackbook again.";

/// A window of Windows itself, which needs no page.
#[cfg(windows)]
fn give_up(app: &tauri::AppHandle) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    let words = WORDS.replace("This happened several times in a row, so", "The part of Windows that draws it has stopped, so");
    let end = app.clone();
    app.dialog().message(words).title(TITLE).kind(MessageDialogKind::Error).show(move |_| end.exit(1));
}

#[cfg(target_os = "linux")]
fn give_up(app: &tauri::AppHandle) {
    use gtk::prelude::*;
    let dialog = gtk::MessageDialog::new(
        None::<&gtk::Window>,
        gtk::DialogFlags::MODAL,
        gtk::MessageType::Error,
        gtk::ButtonsType::Close,
        TITLE,
    );
    dialog.set_secondary_text(Some(WORDS));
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
