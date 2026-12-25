//! The whole macOS installer for a stick, so that nobody needs the internet to install.
//!
//! Apple offers it as one file, `InstallAssistant.pkg`, of 12 to 18 GB. Nothing of it has to be unpacked in Apple's
//! recovery system: this crate reads the small installer app out of it, and lays out a volume that holds the app with
//! the whole package in its place as `SharedSupport.dmg`, as Apple's own package does when a Mac opens it.
//!
//! ```text
//! InstallAssistant.pkg   an archive (xar): a small packed app, and the system image as it is. Signed by Apple
//!   -> package::read     where both are
//!   -> payload::read     the files of the app
//!   -> hfs::Volume       a volume in the format that every recovery system opens by itself (HFS+)
//!   -> Installer         all of it together
//! ```
//!
//! Everything here is a plan in memory. Only [`Installer::write`] moves the bytes, and it writes where it is told.

pub mod hfs;
mod installer;
pub mod package;
pub mod payload;

#[cfg(any(test, debug_assertions))]
pub use installer::made_up;
pub use installer::{Installer, NAME, START};

/// What is wrong with a file from Apple. For the log, never for the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the installer from Apple can't be read: {0}")]
pub struct Unreadable(pub &'static str);

#[cfg(test)]
mod tests;
