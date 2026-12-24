//! The main table opens a scope of something that it declares only under a condition (R3).
//! If the condition fails, macOS stops at that scope and does not start. Windows does not mind.

use hackbook_types::Evidence;

use super::firmware::faults;
use super::{Change, Part, Rename};
use crate::aml::reader::{read, Block, Kind, Namespace, Orphan};
use crate::aml::Stop;
use crate::rename::replaced;
use crate::simulate::apply;
use crate::table::Table;

const RULE: &str = "06.R3";
/// Every try reads the tables once more, so somebody could make us busy for a long time.
const MOST_TRIES: usize = 64;
/// So many scopes in a row go into one condition.
const MOST_SCOPES: usize = 16;
const NOTHING: u8 = 0xA3;
const IF: u8 = 0xA0;
const ELSE: u8 = 0xA1;
const SCOPE: u8 = 0x10;

/// Repairs `tables`, as far as it can, and says how. Nothing if there is no such mistake.
/// What is left of it, the rule for scopes reports.
pub(crate) fn repair(original: &Namespace, tables: &mut Vec<Table>) -> Option<Part> {
    let (mut renames, mut evidence, mut tries) = (Vec::new(), Evidence::ReferenceOnly, 0);
    if faults(original).next().is_none() {
        return None;
    }
    while let Some((made, after, sure)) = next(tables, original.stop, &mut tries) {
        renames.extend(made);
        *tables = after;
        if sure == Evidence::Uncertain {
            evidence = sure;
        }
    }
    let part = Part::made(RULE, "acpi.reason.scopeRepaired", evidence).essential(true);
    (!renames.is_empty()).then_some(Part { renames, ..part })
}

/// One change after which there are fewer mistakes than before.
fn next(tables: &[Table], stop: &Stop, tries: &mut usize) -> Option<(Vec<Rename>, Vec<Table>, Evidence)> {
    let ns = read(tables, stop).ok()?;
    let before = faults(&ns).count();
    for fault in faults(&ns) {
        let taken_in = taken_in(&ns, fault).into_iter().map(|edits| (edits, Evidence::ReferenceOnly));
        // What was conditional is always there then. A device still says itself whether it works.
        let opened = opened(&ns, fault).map(|edits| (edits, Evidence::Uncertain));
        let name = ns.acpi_path(fault.path).map(|path| path.to_string()).unwrap_or_default();
        for (edits, sure) in taken_in.chain(opened) {
            *tries += 1;
            if *tries > MOST_TRIES {
                return None;
            }
            let Some((made, after)) = patches(&ns, &edits, &name) else { continue };
            let better = |new: &Namespace| faults(new).count() < before && new.dark.len() <= ns.dark.len();
            if read(&after, stop).is_ok_and(|new| better(&new)) {
                return Some((made, after, sure));
            }
        }
    }
    None
}

/// New bytes for a place.
type Edit = (usize, Vec<u8>);

/// The patches for the edits, and the tables as they are afterwards.
fn patches(ns: &Namespace, edits: &[Edit], name: &str) -> Option<(Vec<Rename>, Vec<Table>)> {
    let (mut tables, mut made) = (ns.tables.to_vec(), Vec::new());
    for (at, bytes) in edits {
        let comment = format!("Repair of the scope {name}");
        let rename = replaced(&tables, 0, *at, bytes, &ns.uses.volatile, &comment)?;
        let rename = Rename { order: 0, change: Change::Block { at: *at }, ..rename };
        apply(&rename.patch, &mut tables);
        made.push(rename);
    }
    Some((made, tables))
}

/// The conditions around a place of the main table, the innermost last.
fn around<'n>(ns: &'n Namespace, at: usize) -> impl Iterator<Item = &'n Block> {
    ns.blocks.iter().filter(move |one| one.table == 0 && one.op != SCOPE && (one.start..one.end).contains(&at))
}

/// Makes the condition longer, so that the scope right after it belongs to it. Several scopes
/// may follow each other. The way with the most of them comes first.
fn taken_in(ns: &Namespace, fault: &Orphan) -> Vec<Vec<Edit>> {
    let declared = ns.at(fault.path).filter(|node| node.table == 0 && node.kind != Kind::Scope && node.name_at < fault.at);
    let Some(own) = declared.last().and_then(|node| around(ns, node.name_at).last()) else { return Vec::new() };
    // What comes after `own`, scope by scope.
    let mut run: Vec<&Orphan> = vec![fault];
    while let Some(next) = run.last().and_then(|last| faults(ns).find(|one| one.at == last.end)) {
        let here = |place: usize| (own.start..own.end).contains(&place);
        if run.len() >= MOST_SCOPES || !ns.at(next.path).any(|n| n.table == 0 && n.kind != Kind::Scope && here(n.name_at)) {
            break;
        }
        run.push(next);
    }
    (1..=run.len()).rev().filter_map(|count| longer(ns, own, fault.at, run.get(..count)?)).collect()
}

fn longer(ns: &Namespace, own: &Block, from: usize, scopes: &[&Orphan]) -> Option<Vec<Edit>> {
    let end = scopes.last()?.end;
    let mut chain = vec![own];
    // Blocks that end at the same place as the condition have to grow with it.
    while let Some(outer) = chain.last().filter(|outer| outer.limit < end) {
        let parents = ns.blocks.iter().filter(|one| one.table == 0 && one.start <= outer.at && one.end == outer.limit);
        chain.push(parents.last().filter(|parent| parent.op == SCOPE && parent.end == from)?);
    }
    if own.end != from || (chain.len() > 1 && !scopes.iter().all(|one| one.absolute)) {
        return None;
    }
    chain.into_iter().map(|block| length(ns, block, end)).collect()
}

/// The length bytes of a block that ends at `end`, as many as it has now.
fn length(ns: &Namespace, block: &Block, end: usize) -> Option<Edit> {
    let at = block.at + 1;
    let extra = usize::from(*ns.bytes(0).get(at)? >> 6);
    let size = end.checked_sub(at)?;
    let room = if extra == 0 { 0x3F } else { (1 << (4 + 8 * extra)) - 1 };
    if size > room {
        return None;
    }
    if extra == 0 {
        return Some((at, vec![size as u8]));
    }
    let mut bytes = vec![(extra << 6 | size & 0x0F) as u8];
    bytes.extend((size >> 4).to_le_bytes().iter().take(extra));
    Some((at, bytes))
}

/// Takes the condition away, with its `Else`, so that everything in it is always declared. Only
/// if it does nothing but declare things, and nothing else has the same names.
fn opened(ns: &Namespace, fault: &Orphan) -> Option<Vec<Edit>> {
    let mut nodes = ns.at(fault.path).filter(|node| node.kind != Kind::Scope);
    let node = nodes.next().filter(|node| node.table == 0 && node.conditional && node.name_at < fault.at)?;
    if nodes.next().is_some() {
        return None;
    }
    let mut blocks: Vec<&Block> = around(ns, node.name_at).collect();
    let partners = blocks.iter().filter_map(|one| {
        let other = |other: &&Block| match one.op {
            IF => other.op == ELSE && other.at == one.end,
            _ => other.op == IF && other.end == one.at,
        };
        ns.blocks.iter().filter(|block| block.table == 0).find(other)
    });
    let partners: Vec<_> = partners.collect();
    blocks.extend(partners);
    let fine = |block: &&Block| {
        let inside = |table: usize, at: usize| table == 0 && (block.start..block.end).contains(&at);
        let mut members = ns.nodes.iter().filter(|one| one.kind != Kind::Scope && inside(one.table, one.name_at));
        matches!(block.op, IF | ELSE)
            && !ns.actions.iter().any(|(table, at)| inside(*table, *at))
            && members.all(|one| ns.objects(one.path) == 1)
    };
    blocks.iter().all(fine).then(|| blocks.iter().map(|one| (one.at, vec![NOTHING; one.start - one.at])).collect())
}
