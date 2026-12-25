//! Mistakes in the firmware's own tables (R3 and 4.4).

use std::collections::{HashMap, HashSet};

use hackbook_types::{AcpiPatch, Bytes, Evidence, Message, TableFilter};

use super::{Change, Part, Rename};
use crate::aml::reader::{Block, Kind, Namespace, Orphan, PathId};
use crate::reference_data::REPAIRS;
use crate::simulate::places;

const SCOPE_RULE: &str = "06.R3";
const REPAIR_RULE: &str = "06.R3.repair";

/// The main table opens a scope of something that it has not certainly declared.
/// macOS can't load such a table. What gets here could not be repaired, so the build stops.
pub(crate) fn scopes(ns: &Namespace) -> Part {
    let orphans = ns.orphan_scopes.iter().filter(|one| !in_both_cases(ns, one.path));
    let mut orphans = orphans.map(|one| (one.table == 0, one.path));
    // A fault in another table only loses that table.
    if let Some((_, path)) = orphans.clone().find(|(main, _)| *main) {
        let unread = ns.path_of(path);
        let reason =
            if ns.exists(&unread).is_unknown() { "acpi.reason.scopeNotCertain" } else { "acpi.reason.scopeFault" };
        let place = unread.to_acpi().map(|path| path.to_string()).unwrap_or_default();
        let notice = Message::blocker("acpi.firmwareFault").with("place", place);
        return Part::failed(SCOPE_RULE, true, reason, "acpi.firmwareFault").evidence(Evidence::ReferenceOnly).notice(notice);
    }
    let reason =
        if orphans.next().is_some() { "acpi.reason.scopeFaultElsewhere" } else { "acpi.reason.noScopeFault" };
    Part::not_needed(SCOPE_RULE, reason).evidence(Evidence::ReferenceOnly)
}

/// Scopes of the main table that macOS may not find.
pub(crate) fn faults<'n>(ns: &'n Namespace) -> impl Iterator<Item = &'n Orphan> {
    ns.orphan_scopes.iter().filter(|one| one.table == 0 && !in_both_cases(ns, one.path))
}

/// An `If` and its `Else` both declare it, so it is always there.
fn in_both_cases(ns: &Namespace, path: PathId) -> bool {
    let within = |outer: &Block, at: usize| (outer.start..outer.end).contains(&at);
    let conditions = || ns.blocks.iter().filter(|one| one.op != 0x10);
    // The conditions around a place, the innermost last.
    let around = |table: usize, at: usize| conditions().filter(move |one| one.table == table && within(one, at));
    let alone = ns.at(path).filter(|node| node.kind != Kind::Scope).filter_map(|node| {
        let mut around = around(node.table, node.name_at);
        around.next().filter(|_| around.next().is_none())
    });
    let alone: Vec<&Block> = alone.collect();
    let pair = |one: &&Block, other: &&Block| {
        one.table == other.table && one.op == 0xA0 && other.op == 0xA1 && one.end == other.at
    };
    alone.iter().any(|one| alone.iter().any(|other| pair(one, other)))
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
