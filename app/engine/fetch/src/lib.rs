//! Downloads: a fixed catalogue, checked files, a cache and safe unpacking. Spec 07.
//!
//! - [`Catalogue`] is the only source of versions, addresses and hashes. It can't
//!   hold a download without a hash.
//! - [`Fetcher`] gets the files that a plan names, and unpacks them. It decides
//!   nothing.
//! - [`Cache`] keeps files under the name of their hash, and hashes them again on
//!   every use.
//! - `recovery` gets macOS from Apple. It exists only with the cargo feature of the
//!   same name, which is on (00, B15).
//!
//! This crate writes only below the folder that the caller names. It sends nothing
//! about the PC or the user. See `CATALOGUE.md` for how the catalogue is made.

mod address;
mod cache;
mod catalogue;
mod download;
mod error;
mod fetcher;
mod http;
mod system;
pub mod maintainer;
mod progress;
#[cfg(feature = "recovery")]
pub mod recovery;
mod time;
mod tree;
mod trust;
mod unpack;

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;

pub use address::{HttpsUrl, WebUrl};
pub use cache::{Cache, Cleaned};
pub use catalogue::*;
pub use error::*;
pub use fetcher::{Fetched, Fetcher, Unpacked};
pub use http::{Headers, Http, Method, Reply, Request, SendError, UreqHttp};
pub use progress::*;
pub use time::{Clock, DiskSpace, SystemClock, UnknownSpace, UtcTime};
pub use tree::{hash_folder, tree_hash};
pub use trust::*;
pub use unpack::UnpackLimits;
