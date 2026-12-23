//! A note that a USB stick is being changed right now. If Hackbook or the computer ends in the
//! middle, the note is still there at the next start, and the person learns that this stick is
//! not ready. It says nothing about the stick.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

const NAME: &str = "stick-not-finished";

/// Make one right before a stick is changed. It does not end by itself: after a crash that is the
/// whole point.
pub struct StickNote {
    /// Locked, so that a second window knows that the work still goes on.
    file: File,
    path: PathBuf,
}

impl StickNote {
    /// `folder` is [`crate::Folders::temporary`]. `None` if it can't be written. That is no reason
    /// not to make the stick.
    pub fn begin(folder: &Path) -> Option<StickNote> {
        let path = folder.join(NAME);
        let file = File::create(&path).ok()?;
        file.try_lock().ok()?;
        let _ = file.sync_all();
        Some(StickNote { file, path })
    }

    /// The work has ended, and the person was told how.
    pub fn end(self) {
        let _ = fs::remove_file(&self.path);
        drop(self.file);
    }

    /// Whether an earlier run ended in the middle. It says so only once.
    pub fn left(folder: &Path) -> bool {
        let path = folder.join(NAME);
        let Ok(file) = File::open(&path) else { return false };
        match file.try_lock() {
            Ok(()) => fs::remove_file(&path).is_ok(),
            // Another window is still working.
            Err(TryLockError::WouldBlock | TryLockError::Error(_)) => false,
        }
    }
}
