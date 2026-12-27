//! Mistakes in the firmware's own tables (R3 and 4.4).

use std::collections::{HashMap, HashSet};

use hackbook_types::{AcpiPatch, Bytes, Evidence, Message, TableFilter};

use super::{Change, Part, Rename};
use crate::aml::reader::{Kind, Namespace, Orphan, PathId};
use crate::reference_data::REPAIRS;
use crate::simulate::places;

const SCOPE_RULE: &str = "06.R3";
const REPAIR_RULE: &str = "06.R3.repair";
const MOST_LOOKS: usize = 64;

/// The main table opens a scope of something that it has not certainly declared, or it has fields that come
/// too early or can't work. macOS can't load such a table. What gets here could not be repaired, so the build
/// stops.
pub(crate) fn scopes(ns: &Namespace) -> Part {
    // One that can't be repaired is the reason, whatever else is wrong.
    let stuck = faults(ns).find(|one| one.fields.as_ref().is_some_and(|fields| fields.stuck));
    // Each look goes through the whole table, so only the first ones get it.
    let stops = || faults(ns).enumerate().find(|(number, one)| *number >= MOST_LOOKS || !ns.loads_anyway(one)).map(|(_, one)| one);
    if let Some(fault) = stuck.or_else(stops) {
        let unread = ns.path_of(fault.path);
        let reason =
            if ns.exists(&unread).is_unknown() { "acpi.reason.scopeNotCertain" } else { "acpi.reason.scopeFault" };
        let place = unread.to_acpi().map(|path| path.to_string()).unwrap_or_default();
        let notice = Message::blocker("acpi.firmwareFault").with("place", place);
        return Part::failed(SCOPE_RULE, true, reason, "acpi.firmwareFault").evidence(Evidence::ReferenceOnly).notice(notice);
    }
    if ns.unclear_fields || faults(ns).next().is_some() {
        return Part::failed(SCOPE_RULE, false, "acpi.reason.fieldsNotCertain", "acpi.fieldsNotCertain").evidence(Evidence::ReferenceOnly);
    }
    // A fault in another table only loses that table.
    let elsewhere = ns.orphan_scopes.iter().any(|one| one.table != 0);
    let reason = if elsewhere { "acpi.reason.scopeFaultElsewhere" } else { "acpi.reason.noScopeFault" };
    Part::not_needed(SCOPE_RULE, reason).evidence(Evidence::ReferenceOnly)
}

/// Scopes of the main table that macOS may not find, and then its fields without their region or their other
/// fields, and those that can't work where they are. It reads all conditions only after the rest, so an `If`
/// and an `Else` that both declare the target are no better than one of them.
pub(crate) fn faults<'n>(ns: &'n Namespace) -> impl Iterator<Item = &'n Orphan> {
    ns.orphan_scopes.iter().filter(|one| one.table == 0).chain(&ns.early_fields)
}

/// Things that the main table declares twice: (path, places of the names).
fn doubles(ns: &Namespace) -> HashMap<PathId, Vec<usize>> {
    let mut found: HashMap<_, Vec<_>> = HashMap::new();
    for node in ns.nodes.iter().filter(|n| n.table == 0 && !n.conditional && n.kind != Kind::Scope) {
        found.entry(node.path).or_default().push(node.name_at);
    }
    found.retain(|_, places| places.len() > 1);
    found
}

/// Applies a known repair if its pattern occurs once and the reader agrees that this
/// very name is there twice.
pub(crate) fn repairs(ns: &Namespace) -> Vec<Part> {
    let doubles = doubles(ns);
    let names: HashSet<usize> = doubles.values().flatten().copied().collect();
    let mut parts = Vec::new();
    let Some(main) = ns.tables.first().filter(|_| !names.is_empty()) else {
        return vec![Part::not_needed(REPAIR_RULE, "acpi.reason.noDoubleNames")];
    };
    for repair in &REPAIRS {
        let (Ok(find), Ok(replace)) = (repair.find.parse::<Bytes>(), repair.replace.parse::<Bytes>()) else { continue };
        let table = TableFilter { signature: main.signature, oem_table_id: main.oem_table_id, length: 0 };
        let patch = AcpiPatch { comment: repair.comment.into(), table, find, replace, ..AcpiPatch::default() };
        let [hit] = places(&patch, main)[..] else { continue };
        let changed: Vec<_> = (0..patch.find.len()).filter(|at| patch.find.get(*at) != patch.replace.get(*at)).collect();
        let covers = |at: &usize| changed.iter().all(|byte| (*at..at + 4).contains(byte));
        let Some(name_at) = (0..patch.find.len()).filter(covers).find(|at| names.contains(&(hit + at))) else {
            continue;
        };
        let patch = AcpiPatch { count: 1, ..patch };
        let part = Part::made(REPAIR_RULE, "acpi.reason.doubleNameRepaired", Evidence::ReferenceOnly);
        let rename = Rename { patch, name_at, order: 0, replacement: None, change: Change::Name };
        parts.push(Part { renames: vec![rename], ..part });
    }
    if parts.len() < doubles.len() {
        parts.push(Part::failed(REPAIR_RULE, false, "acpi.reason.doubleNames", "acpi.firmwareMistake"));
    }
    parts
}
