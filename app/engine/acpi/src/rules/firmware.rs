//! Mistakes in the firmware's own tables (R3 and 4.4).

use std::collections::{HashMap, HashSet};

use hackbook_types::{AcpiPatch, Bytes, Evidence, TableFilter};

use super::{Part, Rename};
use crate::aml::reader::{Kind, Namespace, PathId};
use crate::reference_data::REPAIRS;
use crate::simulate::places;

const SCOPE_RULE: &str = "06.R3";
const REPAIR_RULE: &str = "06.R3.repair";

/// The main table opens a scope of something that it has not certainly declared.
/// macOS can't load such a table, and we can't repair it yet, so the build stops.
pub(crate) fn scopes(ns: &Namespace) -> Part {
    let mut orphans = ns.orphan_scopes.iter().map(|(table, path)| (*table == 0, *path));
    // A fault in another table only loses that table.
    if let Some((_, path)) = orphans.clone().find(|(main, _)| *main) {
        let unread = ns.path_of(path);
        let reason =
            if ns.exists(&unread).is_unknown() { "acpi.reason.scopeNotCertain" } else { "acpi.reason.scopeFault" };
        return Part::failed(SCOPE_RULE, true, reason, "acpi.firmwareFault").evidence(Evidence::ReferenceOnly);
    }
    let reason =
        if orphans.next().is_some() { "acpi.reason.scopeFaultElsewhere" } else { "acpi.reason.noScopeFault" };
    Part::not_needed(SCOPE_RULE, reason).evidence(Evidence::ReferenceOnly)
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
        parts.push(Part { renames: vec![Rename { patch, name_at, order: 0, replacement: None, interrupts: false }], ..part });
    }
    if parts.len() < doubles.len() {
        parts.push(Part::failed(REPAIR_RULE, false, "acpi.reason.doubleNames", "acpi.firmwareMistake"));
    }
    parts
}
