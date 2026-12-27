//! Checks the whole result before anybody may use it (06, R7): does to copies what
//! OpenCore will do, reads the outcome again and compares.

use std::collections::{BTreeSet, HashSet};

use hackbook_types::{AcpiOutcome, AcpiPatch};

use crate::aml::reader::{read, segment_places, Kind, Namespace, Node, Value};
use crate::aml::Seg;
use crate::rules::conditions::MOVED_ID;
use crate::rules::interrupts::{interrupt_items, without_taken};
use crate::rules::{Change, Part, Rename};
use crate::simulate::{apply, deleted, places};
use crate::table::{checksum, Table};

/// The places in `parts` that must not be used. Empty means that all is well.
/// `original` are the tables as they were read, before any repair.
pub(crate) fn bad_parts(original: &Namespace, parts: &[Part]) -> BTreeSet<usize> {
    let mut bad = BTreeSet::new();
    let mut ours: Vec<(usize, Table)> = Vec::new();
    for (at, part) in parts.iter().enumerate().filter(|(_, p)| p.result.outcome == AcpiOutcome::Generated) {
        match part.table.as_ref().map(|table| Table::read(&table.bytes).filter(|read| is_sound(read, &table.bytes))) {
            Some(Some(table)) => ours.push((at, table)),
            // Repairs and deletes have no table of their own.
            None if !part.renames.is_empty() || !part.deletes.is_empty() => {}
            _ => drop(bad.insert(at)),
        }
    }

    // OpenCore adds our tables after its changes, so what moved needs them from us.
    let renames = in_order(parts);
    for (at, own) in &mut ours {
        if parts.get(*at).is_some_and(has_moved) {
            let (after, missed) = settled(own, &renames);
            *own = after;
            bad.extend(missed);
        }
    }

    // OpenCore's order: delete, patch, add.
    let mut tables = original.tables.to_vec();
    let mut any_deleted = false;
    for delete in parts.iter().flat_map(|part| &part.deletes) {
        for at in deleted(delete, &tables) {
            if let Some(table) = tables.get_mut(at) {
                // An empty place, so that the others keep their numbers.
                *table = Table { signature: [0; 4], oem_id: [0; 6], oem_table_id: [0; 8], bytes: Vec::new() };
                any_deleted = true;
            }
        }
    }
    let unpatched = tables.clone();
    if !renames.is_empty() {
        let (names, interrupts) = (segment_places(original), interrupt_places(original));
        for (at, rename) in renames.iter().filter(|(_, rename)| !is_for_moved(rename)) {
            if !is_clean(rename, &tables, &names, &interrupts) {
                bad.insert(*at);
            }
            apply(&rename.patch, &mut tables);
        }
    }
    if !bad.is_empty() {
        return bad;
    }

    let firmware = tables.len();
    tables.extend(ours.iter().map(|(_, table)| table.clone()));
    let everybody = || (0..parts.len()).filter(|at| changes_something(parts, *at)).collect();
    let Ok(result) = read(&tables, original.stop) else { return everybody() };
    let owner = |table: usize| table.checked_sub(firmware).and_then(|at| ours.get(at)).map(|(part, _)| *part);

    // Our tables: readable, every parent there, every name new.
    let unclear = result.dark.iter().chain(&result.uses.dark).map(|(table, _)| *table);
    let orphans = result.orphan_scopes.iter().map(|one| one.table);
    // What moves out of the main table is no better there than it was before.
    let is_moved = |part: &usize| parts.get(*part).is_some_and(has_moved);
    let unresolved = result.uses.unresolved.iter().copied().filter_map(owner).filter(|part| !is_moved(part));
    bad.extend(unclear.chain(orphans).filter_map(owner).chain(unresolved));
    for node in result.nodes.iter().filter(|node| node.kind != Kind::Scope) {
        if let Some(part) = owner(node.table) {
            let before = original.id(&result.path_of(node.path)).map_or(0, |id| original.objects(id));
            let most = if is_moved(&part) { before.max(1) } else { 1 };
            if result.objects(node.path) > most {
                bad.insert(part);
            }
        }
    }
    // Every renamed method has its replacement.
    for (at, rename) in &renames {
        let defined = |path| {
            result.id(path).is_some_and(|id| result.at(id).any(|n| n.table >= firmware && n.kind != Kind::Scope))
        };
        if rename.replacement.as_ref().is_some_and(|path| !defined(path)) {
            bad.insert(*at);
        }
    }

    // The firmware's own tables: nothing but the planned names may differ.
    let without_deleted = if any_deleted { read(&unpatched, original.stop) } else { Err(crate::aml::Bad) };
    let before = if any_deleted { without_deleted.as_ref().ok() } else { Some(original) };
    let same = before.is_some_and(|before| is_same(before, &result, firmware, &renames));
    if !same {
        let with_renames: BTreeSet<_> = renames.iter().map(|(at, _)| *at).collect();
        bad.extend(if with_renames.is_empty() { everybody() } else { with_renames });
    }
    bad
}

fn is_sound(table: &Table, bytes: &[u8]) -> bool {
    table.signature == *b"SSDT" && table.bytes.len() == bytes.len() && table.checksum_ok()
}

fn changes_something(parts: &[Part], at: usize) -> bool {
    parts.get(at).is_some_and(|part| part.result.outcome == AcpiOutcome::Generated)
}

/// All renames in the order in which OpenCore applies them, each with its part.
pub(crate) fn in_order(parts: &[Part]) -> Vec<(usize, Rename)> {
    let all = parts.iter().enumerate().flat_map(|(at, part)| part.renames.iter().map(move |r| (at, r.clone())));
    let mut all: Vec<_> = all.collect();
    all.sort_by_key(|(_, rename)| rename.order);
    all
}

fn letters(rename: &Rename) -> Option<(&[u8], &[u8])> {
    let area = rename.name_at..rename.name_at.checked_add(4)?;
    Some((rename.patch.find.get(area.clone())?, rename.patch.replace.get(area)?))
}

/// Table and place of every interrupt item in a resource list.
fn interrupt_places(ns: &Namespace) -> HashSet<(usize, usize)> {
    let places = |node: &Node| {
        let Value::Buffer(area) = &node.value else { return Vec::new() };
        let data = ns.bytes(node.table).get(area.clone()).unwrap_or_default();
        interrupt_items(data).into_iter().map(|at| (node.table, area.start + at)).collect()
    };
    ns.nodes.iter().flat_map(places).collect()
}

/// It hits names or interrupt items only, at least one, exactly one if it is meant for one place, and
/// it changes nothing around them. From an interrupt item it may only take. What the start of a block
/// may become is a question for [`is_same`], here only its place counts.
fn is_clean(
    rename: &Rename,
    tables: &[Table],
    names: &HashSet<(usize, usize)>,
    interrupts: &HashSet<(usize, usize)>,
) -> bool {
    let patch = &rename.patch;
    let place = match rename.change {
        Change::Block { at } => Some((0, at)),
        Change::Aside { table, at, .. } | Change::Value { table, at } => Some((table, at)),
        Change::Name | Change::Interrupts => None,
    };
    if let Some(place) = place {
        let unlimited = AcpiPatch { count: 0, ..patch.clone() };
        let hit = |(table, content): (usize, &Table)| {
            places(&unlimited, content).into_iter().map(move |hit| (table, hit + rename.name_at)).collect::<Vec<_>>()
        };
        return patch.count == 1 && tables.iter().enumerate().flat_map(hit).eq([place]);
    }
    let names = if rename.change == Change::Interrupts { interrupts } else { names };
    let outside = |at: usize| !(rename.name_at..rename.name_at + 4).contains(&at);
    let only_name = patch.find.len() == patch.replace.len()
        && letters(rename).is_some()
        && patch.find.iter().zip(patch.replace.iter()).enumerate().all(|(at, (a, b))| a == b || !outside(at));
    let unlimited = AcpiPatch { count: 0, ..patch.clone() };
    let hits: Vec<_> = (tables.iter().enumerate())
        .flat_map(|(at, table)| places(&unlimited, table).into_iter().map(move |hit| (at, hit)))
        .collect();
    let only_takes = rename.change != Change::Interrupts
        || letters(rename).is_some_and(|(old, new)| old.try_into().is_ok_and(|old: Seg| without_taken(old) == new));
    only_name
        && only_takes
        && !hits.is_empty()
        && (patch.count == 0 || hits.len() == patch.count as usize)
        && hits.iter().all(|(table, hit)| names.contains(&(*table, hit + rename.name_at)))
}

/// Has this part a table with things that were in the main table?
pub(crate) fn has_moved(part: &Part) -> bool {
    part.table.is_some() && !asides(part.renames.iter()).is_empty()
}

/// A change only for that table. OpenCore can't do it, so it never gets it.
pub(crate) fn is_for_moved(rename: &Rename) -> bool {
    rename.patch.table.signature == *b"SSDT" && rename.patch.table.oem_table_id == *MOVED_ID
}

/// That table after all changes that are for it or for every table, and the parts whose change does
/// not fit in it at exactly one place.
pub(crate) fn settled(moved: &Table, renames: &[(usize, Rename)]) -> (Table, BTreeSet<usize>) {
    let (mut tables, mut missed) = ([moved.clone()], BTreeSet::new());
    for (at, rename) in renames {
        if is_for_moved(rename) && places(&AcpiPatch { count: 0, ..rename.patch.clone() }, &tables[0]).len() != 1 {
            missed.insert(*at);
        }
        apply(&rename.patch, &mut tables);
    }
    let [mut table] = tables;
    let sum = checksum(&table.bytes);
    if let Some(byte) = table.bytes.get_mut(9) {
        *byte = byte.wrapping_sub(sum);
    }
    (table, missed)
}

/// Where the scopes were whose contents are somewhere else now, each with its table.
fn asides<'r>(renames: impl Iterator<Item = &'r Rename>) -> Vec<(usize, std::ops::Range<usize>)> {
    let area = |rename: &Rename| if let Change::Aside { table, at, end } = rename.change { Some((table, at..end)) } else { None };
    renames.filter_map(area).collect()
}

fn is_same(before: &Namespace, after: &Namespace, firmware: usize, renames: &[(usize, Rename)]) -> bool {
    let pairs: Vec<_> = renames.iter().filter(|(_, rename)| rename.change == Change::Name).filter_map(|(_, rename)| letters(rename)).collect();
    // A repaired scope: things move out of a condition or into one, but nothing comes or goes.
    let blocks = renames.iter().any(|(_, rename)| matches!(rename.change, Change::Block { .. } | Change::Aside { .. }));
    let moved = asides(renames.iter().map(|(_, rename)| rename));
    // A name never stands at the very start. That is the place of a scope around it whose name has no letters.
    let stays = |node: &&Node| !moved.iter().any(|(table, area)| *table == node.table && area.start < node.name_at && node.name_at < area.end);
    let faults = |ns: &Namespace| crate::rules::firmware::faults(ns).count() + crate::rules::conditions::joined(ns).count();
    if blocks && faults(after) >= faults(before) {
        return false;
    }
    let name_ok = |a: &Seg, b: &Seg| a == b || pairs.iter().any(|(from, to)| *from == a && *to == b);
    let node_ok = |(a, b): (&Node, &Node)| {
        let kind = match (a.kind, b.kind) {
            (Kind::Field { bits: a, .. }, Kind::Field { bits: b, .. }) => a == b,
            (a, b) => a == b,
        };
        let (from, to) = (before.path_of(a.path).0, after.path_of(b.path).0);
        let longer = blocks && a.table == 0 && a.kind == Kind::Scope && a.body.start == b.body.start && a.body.end < b.body.end;
        kind && (a.table, a.name_at) == (b.table, b.name_at)
            && (a.body == b.body || longer)
            && (a.conditional == b.conditional || (blocks && a.table == 0))
            && from.len() == to.len()
            && from.iter().zip(&to).all(|(a, b)| name_ok(a, b))
    };
    let dark = |ns: &Namespace| ns.dark.iter().chain(&ns.uses.dark).filter(|(table, _)| *table < firmware).count();
    let own = after.nodes.iter().filter(|node| node.table < firmware);
    let stayed = before.nodes.iter().filter(stays);
    stayed.clone().count() == own.clone().count()
        && stayed.zip(own).all(node_ok)
        && dark(after) <= dark(before)
}
