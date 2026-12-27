//! ACPI: reads the tables of a PC and plans the small tables that macOS needs. Spec 06.
//!
//! [`plan`] is the only step: tables, hardware profile and resolved plan in, an
//! [`hackbook_types::AcpiPlan`] out. It is pure: no files, no clock, no chance. The
//! reader and the writer of ACPI Machine Language are our own, so no compiler runs
//! on the user's PC. None of this was tested on real hardware, and the tables have
//! not been compared with `iasl` yet.

mod aml;
mod check;
mod fingerprint;
mod pc;
mod plan;
mod reference_data;
mod rename;
mod rules;
mod simulate;
mod sleep;
mod table;
#[cfg(test)]
mod tests;

pub use fingerprint::{structure_id, StructureId};
pub use plan::{plan, plan_unless, stay_asleep, refused_without_tables, started_through_opencore, AcpiInput, Asked, NotRead};
pub use sleep::deep_sleep;
pub use table::{RawTable, TableSource, KNOWN_TABLE_MAKERS, OUR_CREATOR_ID, OUR_OEM_ID};
