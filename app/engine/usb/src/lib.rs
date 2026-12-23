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
//! - Windows needs a program with administrator rights of its own (07, 7.4). Until it is
//!   there, everything ends with [`Problem::NotYetHere`].
//!
//! It was tested with a made-up UDisks2 and with folders. It has never written to a real
//! stick, and no PC was ever started with a stick from it.

mod contents;
mod drive;
mod error;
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
mod sticks;
pub mod texts;
mod update;
mod write;

use std::path::PathBuf;

pub use drive::{Drive, DriveError, Drives, Facts, Identity, Mounted, NewVolume, Output, Reading, Watch};
pub use error::{Problem, StickState, UsbError};
pub use load::{Load, RecoveryFile, RecoveryFiles};
pub use make::{Made, MadeWhat};
pub use progress::{Step, StepState, StickEvent, Stop};
pub use rules::{
    partition_size, size_text, smallest_stick, verdict, Allowed, Block, Contents, Hide, Needed, Verdict, ERASE_WORD,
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

/// Not there yet. "Save a copy" works everywhere.
#[cfg(not(target_os = "linux"))]
pub fn drives_of_this_computer(_: &[PathBuf]) -> Result<Box<dyn Drives>, UsbError> {
    Err(Problem::NotYetHere.into())
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
