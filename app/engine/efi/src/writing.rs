//! Tells the window that startup files are being changed. A folder EFI is replaced file by file, so a program that ends
//! in the middle can leave a drive that does not start.

use std::sync::atomic::{AtomicUsize, Ordering};

static NOW: AtomicUsize = AtomicUsize::new(0);

/// Startup files are being changed until this is dropped. Several can be there at the same time. Everything in
/// [`crate::save`] that writes holds one by itself. Never for a download, because nobody can close Hackbook meanwhile.
#[must_use = "it ends when it is dropped"]
pub struct Writing(());

impl Writing {
    pub fn begin() -> Writing {
        NOW.fetch_add(1, Ordering::SeqCst);
        Writing(())
    }

    /// Whether anybody changes startup files right now.
    pub fn is_going_on() -> bool {
        NOW.load(Ordering::SeqCst) > 0
    }
}

/// Also after a fault in the middle.
impl Drop for Writing {
    fn drop(&mut self) {
        NOW.fetch_sub(1, Ordering::SeqCst);
    }
}
