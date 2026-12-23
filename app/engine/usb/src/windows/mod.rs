//! Drives on Windows. Windows has no service like UDisks2, so there are two processes:
//!
//! ```text
//! client    in the app. Reads everything without special rights, and asks the writer for the rest
//! pipe      what the two say to each other
//! writer    the same program again, with administrator rights. Windows asks the person once for each job.
//!           It reads the drives and checks the rules by itself, and does only the steps in `pipe::Ask`
//! system    the only file that calls Windows
//! facts     what the answers of Windows mean. Pure, and tested on Linux too
//! ```
//!
//! Windows opens every volume as soon as somebody looks at it. So "unmounted" means here that the writer holds it
//! locked, and nobody else can open it until it lets go.

// Its tests run everywhere, but only Windows needs all of it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod facts;

#[cfg(any(windows, hackbook_check_windows))]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod client;
#[cfg(any(windows, hackbook_check_windows))]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod pipe;
#[cfg(any(windows, hackbook_check_windows))]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod system;
#[cfg(any(windows, hackbook_check_windows))]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod writer;
