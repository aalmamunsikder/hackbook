//! Build: puts the planned files into one new folder, checks everything, and only
//! then gives the folder its final name. Spec 07, sections 2.2, 5.2 and 6.
//!
//! ```text
//! <folder of the caller>/
//!   .staging-<id>.lock              locked while the job runs
//!   .staging-<id>/                  work in progress, never offered to anybody
//!   2026-12-22-141500-1a2b3c4d/     finished: every check passed
//!     .hackbook-build               marker: we made this folder
//!     build-manifest.json           size and SHA-256 of every file, no serial numbers
//!     EFI/ ...                      what goes on the stick
//! ```
//!
//! The rename is the last step that can fail, so a crash at any earlier point
//! leaves only a staging folder. [`BuildFolder::clean_up`] removes it later.
//!
//! This crate decides nothing about hardware, downloads nothing and never writes to
//! a stick. How the crates around it fit:
//!
//! - `fetch` hands over checked files through [`PartSource`]. If it unpacks
//!   downloads into folders, [`UnpackedParts`] is all that is needed.
//! - The app runs `ocvalidate` behind [`ConfigValidator`]. There is no build without it.
//! - All contact with the computer goes through [`Host`], so the tests can make
//!   every single step fail.

mod check;
mod config;
mod error;
mod host;
mod job;
mod layout;
pub use layout::{APP_FILE, COPY_FILE, ENTRY_PICTURE_FILE, FOR_MACOS, GRAPHICS_FILE, LIST_FILE};
mod parts;
mod place;
mod store;

pub use check::{CheckResult, ConfigValidator, LABELS_FROM_FILES, MENU_PICTURES, Problem, ProblemKind, Verdict};
pub use error::{BuildError, FolderProblem};
pub use host::{DriveKind, Host, Kind, RealHost};
pub use job::{CancelToken, Job, JobEvent, JobOutcome, JobSnapshot, Stage, StageState, StageSummary, Unit};
pub use parts::{Part, PartError, PartSource, UnpackedPart, UnpackedParts};
pub use store::{BuildFolder, BuildInfo, BuildInput, BuildResult, EditedFiles, BuildStopped, CleanUp, FinishedBuild, KeptBuild};

#[cfg(test)]
mod tests;
