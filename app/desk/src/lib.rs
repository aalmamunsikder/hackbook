//! What the window and the agent interface have in common: folders, downloads, builds, finished
//! files and the editor. Nothing in here shows anything, so both do exactly the same.

pub mod after;
pub mod card;
pub mod editor;
pub mod first;
pub mod installed;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod tune;
pub mod logs;
pub mod news;
pub mod real;
pub mod system;
pub mod why;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

pub fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|broken| broken.into_inner())
}

pub use hackbook_usb::run_writer_if_asked;
pub use hackbook_usb::start_list::run_start_list_if_asked;

/// Test builds can look at a made-up system in a folder.
pub fn root() -> PathBuf {
    let folder = if cfg!(debug_assertions) { std::env::var_os("HACKBOOK_ROOT") } else { None };
    folder.map_or_else(|| "/".into(), PathBuf::from)
}

/// How long ago, in words. Both are seconds since 1970.
pub fn ago(then: u64, now: u64) -> String {
    const HOUR: u64 = 60 * 60;
    const DAY: u64 = 24 * HOUR;
    // The clock was changed, so nobody can say.
    let Some(passed) = now.checked_sub(then) else { return "some time ago".into() };
    let (count, word) = match passed {
        0..HOUR => return "less than an hour ago".into(),
        HOUR..DAY => (passed / HOUR, "hour"),
        _ if passed < 60 * DAY => (passed / DAY, "day"),
        _ if passed < 730 * DAY => (passed / (30 * DAY), "month"),
        _ => (passed / (365 * DAY), "year"),
    };
    format!("{count} {word}{} ago", if count == 1 { "" } else { "s" })
}
