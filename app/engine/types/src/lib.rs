//! Shared types of the Hackbook engine.
//!
//! This crate has no input or output and makes no decisions. It only holds the
//! words that the other engine crates use to talk to each other, so that no
//! crate needs its own version of "a graphics card" or "a macOS release".
//!
//! Rules that hold everywhere:
//!
//! - Unknown is never read as "no" and never as "yes". See [`Tri`] and [`Fact`].
//! - Every enum that describes hardware has an `Unknown` or `Other` value.
//! - No serial numbers, network addresses, user names or machine ids.
//! - Reading any text or JSON gives a value or an error, never a panic.

#[macro_use]
mod macros;

mod build;
mod cpu;
mod facts;
mod gpu;
mod ids;
mod macos;
mod message;
mod plan;
mod processor_name;
mod profile;
mod support;

pub use build::*;
pub use cpu::*;
pub use facts::*;
pub use gpu::*;
pub use ids::*;
pub use macos::*;
pub use message::*;
pub use plan::*;
pub use processor_name::*;
pub use profile::*;
pub use support::*;
