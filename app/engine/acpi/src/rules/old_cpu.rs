//! Processor tables of Sandy and Ivy Bridge that make macOS panic (R5.9).

use hackbook_types::{AcpiDelete, CpuGeneration, Evidence, Message, TableFilter};

use super::Part;
use crate::pc::Pc;

const RULE: &str = "06.R5.9";
/// The ids of these tables, and their names.
pub(crate) const REMOVED: [([u8; 8], &str); 2] = [(*b"CpuPm\0\0\0", "CpuPm"), (*b"Cpu0Ist\0", "Cpu0Ist")];

pub(crate) fn rule(pc: &Pc) -> Part {
    if !matches!(pc.generation(), CpuGeneration::SandyBridge | CpuGeneration::IvyBridge) {
        return Part::not_needed(RULE, "acpi.reason.oldTablesOnlyForOlder");
    }
    let is_there = |id: &[u8; 8]| pc.ns.tables.iter().any(|t| t.signature == *b"SSDT" && t.oem_table_id == *id);
    let deletes: Vec<_> = (REMOVED.into_iter().filter(|(id, _)| is_there(id)))
        .map(|(oem_table_id, name)| AcpiDelete {
            comment: format!("Removes {name}, which stops macOS on this processor"),
            // No length: it may change with a BIOS update.
            table: TableFilter { signature: *b"SSDT", oem_table_id, length: 0 },
            all: true,
        })
        .collect();
    if deletes.is_empty() {
        return Part::not_needed(RULE, "acpi.reason.oldTablesNotThere");
    }
    let part = Part::made(RULE, "acpi.reason.oldTablesRemoved", Evidence::Verified).essential(true);
    // It also slows down a Windows that is started from the OpenCore menu.
    Part { deletes, ..part }.notice(Message::warning("acpi.oldProcessorTables"))
}
