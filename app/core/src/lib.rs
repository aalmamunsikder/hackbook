//! Hackbook's core. It knows nothing about windows or web views.
//!
//! [`pc`] checks the real PC with the engine in `app/engine`. It only reads.
//! [`make`] builds the startup files for it, downloads included. [`advice`] is what the person
//! has to know and do then, and [`after`] asks what works in macOS. [`ports`] finds out
//! which USB ports macOS has to know. [`macos`] gets macOS from Apple, [`stick`] makes the USB stick, and
//! [`guide`] leads through the installation.
//! The PCs in [`sample`] are made up and drive the demo mode. [`job`] and [`usb`] belong to it.

pub mod advice;
pub mod after;
pub mod card;
mod drives;
pub mod first;
pub mod graphics;
pub mod guide;
mod install;
pub mod job;
pub mod macos;
pub mod make;
mod offers;
mod paper;
pub mod pc;
pub mod ports;
mod progress;
pub mod renew;
pub mod report;
mod rows;
pub mod sample;
pub mod stick;
pub mod usb;
pub mod versions;
mod words;

pub use report::{Part, PartKind, Report, Tone};
pub use versions::{Choice, Release};
