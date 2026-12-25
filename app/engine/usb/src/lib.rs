//! The USB stick: which one may be used, erasing it, writing it, and reading everything
//! back. Spec 07, sections 7 and 8.
//!
//! **This crate erases drives.** Its order of importance: never the wrong drive, never claim
//! more than was checked, and only then speed and convenience.
//!
//! ```text
//! drives_of_this_computer    what the system says about drives (Linux: UDisks2)
//!   -> Sticks::open          before the screen asks for a stick
//!   -> list                  only sticks that pass the rules, all others are counted
//!   -> look                  what is on the chosen one
//!   -> confirm               what the person ticked and typed. The rules are checked here,
//!                            not in the window
//!   -> make, update, repair  one job. Checks everything again right before it changes a thing
//! ```
//!
//! - The rules are in [`verdict`]. They are pure, and nothing turns them off. What could not
//!   be found out is `Unknown`, and then the drive is not offered.
//! - The window gets random names for sticks, never a device name or a serial number.
//! - Every error says what state the stick is in: [`StickState`].
//! - On Windows a second process of this program gets administrator rights and does only the few steps that need
//!   them (07, 7.4). See `windows/writer.rs`. The `main` of the app has to call [`run_writer_if_asked`] first.
//! - On other systems everything ends with [`Problem::NotYetHere`].
//!
//! On Linux it is tested with a made-up UDisks2 and with folders, and one real drive was written. On Windows it is tested
//! with a disk that is a file, never with a real stick.

mod contents;
mod drive;
mod error;
// Linux has its own, and only checks ours.
#[cfg(any(windows, hackbook_check_windows, all(test, target_os = "linux")))]
mod fat32;
/// Without it, a release build can't even be asked to use a made-up stick.
#[cfg(debug_assertions)]
pub mod folder_stick;
#[cfg(target_os = "linux")]
mod linux;
mod load;
mod make;
mod marker;
mod progress;
mod rules;
// macOS can't change the start list, but the answers have the same form there.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub mod start_list;
mod sticks;
pub mod texts;
mod update;
#[cfg(any(windows, hackbook_check_windows, all(test, target_os = "linux")))]
mod windows;
mod write;

use std::path::PathBuf;

pub use drive::{Area, Drive, DriveError, Drives, Facts, Identity, Mounted, NewArea, NewVolume, Output, Reading, Watch};
pub use error::{Problem, StickState, UsbError};
pub use load::{Load, RecoveryFile, RecoveryFiles};
pub use make::{Made, MadeWhat};
pub use progress::{Step, StepState, StickEvent, Stop};
pub use rules::{
    partition_size, size_text, smallest_stick, verdict, Allowed, Block, Contents, Hide, Needed, Room, Verdict, ERASE_WORD,
    PART_MAX, PART_START, USB_MAX_BYTES, USB_MIN_BYTES, WRITE_HEADROOM,
};
pub use sticks::{
    Choice, Clock, Confirmed, HiddenDrives, InsideView, Moment, RealClock, StickList, StickView, Sticks, VolumeView,
};

/// The real drives of this computer. `ours` are the folders with the builds and the
/// downloads: a drive that holds one of them is never offered.
#[cfg(target_os = "linux")]
pub fn drives_of_this_computer(ours: &[PathBuf]) -> Result<Box<dyn Drives>, UsbError> {
    Ok(Box::new(linux::UDisks::of_this_computer(ours)?))
}

#[cfg(windows)]
pub fn drives_of_this_computer(ours: &[PathBuf]) -> Result<Box<dyn Drives>, UsbError> {
    Ok(Box::new(windows::client::WindowsDrives::of_this_computer(ours)))
}

/// Keeps the PC awake until the answer is dropped, for a long download or build. `None` if the system does not let us.
pub fn keep_awake() -> Option<Box<dyn std::any::Any + Send>> {
    #[cfg(target_os = "linux")]
    return linux::keep_awake(&zbus::blocking::Connection::system().ok()?, "Getting macOS");
    #[cfg(windows)]
    return windows::system::keep_awake("Getting macOS").map(|awake| Box::new(awake) as _);
    #[cfg(not(any(target_os = "linux", windows)))]
    None
}

/// The same, but a disk that is a file counts as a USB drive. For `tests/windows_drive.rs`.
#[cfg(all(any(windows, hackbook_check_windows), debug_assertions))]
#[doc(hidden)]
pub fn drives_with_images(ours: &[PathBuf]) -> Box<dyn Drives> {
    Box::new(windows::client::WindowsDrives::with_images(ours))
}

/// Not there yet. "Save a copy" works everywhere.
#[cfg(not(any(target_os = "linux", windows)))]
pub fn drives_of_this_computer(_: &[PathBuf]) -> Result<Box<dyn Drives>, UsbError> {
    Err(Problem::NotYetHere.into())
}

/// On Windows the app starts itself a second time with administrator rights, and that copy does the few steps that need
/// them. Call this first in `main`, and end the program if it says `true`.
pub fn run_writer_if_asked() -> bool {
    #[cfg(windows)]
    {
        // From the very start, so that nobody can put another program in its place while it runs.
        windows::system::hold_own_program();
        windows::writer::run_if_asked()
    }
    #[cfg(not(windows))]
    false
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
