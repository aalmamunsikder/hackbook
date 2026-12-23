//! The one path from a checked PC to a finished EFI folder. Order and owners are in
//! `docs/specs/00-review.md`, sections 6 and 9.
//!
//! 0. [`rehearse`]: says for each macOS whether the steps below would refuse the PC.
//! 1. [`select`]: the choices and the Mac model. The app then makes or loads the identity.
//! 2. [`fetch_for_plan`]: one small download, only for AMD processors.
//! 3. [`plan`]: everything else that has to be decided. It writes nothing and uses no
//!    network, so it is also the preview. It works for a macOS that is not offered.
//! 4. [`build`]: downloads, and the finished folder. A macOS that nobody has tested on such
//!    a PC needs the yes of the person: [`PlanInput::untested_accepted`]. The folder then
//!    says that it is untested.
//!
//! This crate decides nothing. It asks each owner in the right order, stops at the first
//! problem, and turns every problem into one [`hackbook_types::UserError`] with
//! [`PrepareError::user_error`]. [`texts`] has the English words, and [`next_step`] leaves out
//! advice to choose another macOS if there is none for this PC.
//!
//! It never writes to a stick or asks for administrator rights. **Nothing here was tested on
//! real hardware**, as `NOTES.md` says.

mod build;
mod catalogue;
mod elsewhere;
mod error;
mod plan;
mod rehearse;
mod run;
mod tables;
pub mod texts;
mod tries;

#[cfg(test)]
mod tests;

pub use build::{build, fetch_for_plan, finish_kept, MakeValidator, Stopped, Workshop};
pub use catalogue::CheckedFiles;
pub use elsewhere::next_step;
pub use error::{InternalCause, MissingCause, PrepareError};
pub use plan::{plan, select, Extras, Papers, PlanInput, Prepared, Selected, Selection, Summary};
pub use rehearse::rehearse;
pub use run::{Run, Step, StepEvent, StepState, Stop};
pub use tables::{AcpiTables, NoTables, PcTables, TableFolder, TableName, TablesError};
pub use tries::{try_words, TryWords};
