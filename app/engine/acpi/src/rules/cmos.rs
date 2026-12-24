//! PCs of HP lose the settings of their clock when macOS writes to it, and report "005" at the next
//! start (R5.17). With only the first two ports, macOS leaves the rest alone.

use hackbook_types::Evidence;

use super::{resources, Change, Part, Rename};
use crate::aml::reader::Value;
use crate::pc::Pc;
use crate::rename::replaced;

const RULE: &str = "06.R5.17";
/// Ports 0x70 to 0x77 as one range.
const ALL: [u8; 7] = [0x01, 0x70, 0x00, 0x70, 0x00, 0x01, 0x08];

pub(crate) fn rule(pc: &Pc) -> Part {
    let board = &pc.profile.board;
    // Workstations need every port.
    if !(board.has_word("HP") || board.has_word("Hewlett-Packard")) || super::clock::workstation(pc) {
        return Part::not_needed(RULE, "acpi.reason.clockKeepsSettings");
    }
    let mut renames = Vec::new();
    for clock in pc.ns.devices_with(&["PNP0B00"]) {
        let Some(node) = pc.ns.child(clock, b"_CRS").and_then(|own| pc.ns.at(own).next()) else { continue };
        let Value::Buffer(area) = &node.value else { continue };
        let data = pc.ns.bytes(node.table).get(area.clone()).unwrap_or_default();
        for (_, item) in resources(data).into_iter().filter(|(tag, item)| *tag == 0x47 && data.get(item.clone()) == Some(&ALL[..])) {
            let at = area.start + item.end - 1;
            let comment = "Keeps the settings of the clock on PCs of HP";
            let Some(rename) = replaced(pc.ns.tables, node.table, at, &[0x02], &pc.ns.uses.volatile, comment) else {
                return Part::failed(RULE, false, "acpi.reason.noSafePattern", "acpi.clockSettings");
            };
            renames.push(Rename { change: Change::Value { table: node.table, at }, ..rename });
        }
    }
    if renames.is_empty() {
        return Part::not_needed(RULE, "acpi.reason.clockKeepsSettings");
    }
    let part = Part::made(RULE, "acpi.reason.clockShortened", Evidence::ReferenceOnly);
    Part { renames, ..part }
}
