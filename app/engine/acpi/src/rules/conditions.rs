//! The main table opens a scope of something that it declares only under a condition (R3).
//! macOS stops at that scope and does not start, whether the condition is true or not. Windows does not
//! mind. Seen on 2026-12-26 with macOS Sequoia in a virtual PC, also with a scope of something that is
//! nowhere, and both start after the repair.

use hackbook_types::{Bytes, Evidence, GeneratedTable};

use super::firmware::faults;
use super::{Change, Part, Rename};
use crate::aml::reader::{read, Block, Kind, Namespace, Orphan, NEVER};
use crate::aml::writer::{join, path, scope, table, when, Maker};
use crate::aml::Stop;
use crate::rename::replaced;
use crate::simulate::apply;
use crate::table::Table;

const RULE: &str = "06.R3";
/// Every try reads the tables once more, so somebody could make us busy for a long time.
const MOST_TRIES: usize = 64;
/// So many scopes can go into our own table.
const MOST_ASIDE: usize = 256;
/// So many scopes in a row go into one condition.
const MOST_SCOPES: usize = 16;
const NOTHING: u8 = 0xA3;
/// The name of our table with what was in the main table, in its header.
const MOVED: &str = "SCOPES";
pub(crate) const MOVED_ID: &[u8; 8] = b"SCOPES\0\0";
const IF: u8 = 0xA0;
const ELSE: u8 = 0xA1;
const SCOPE: u8 = 0x10;

/// Repairs `tables`, as far as it can, and says how. Nothing if there is no such mistake.
/// What is left of it, the rule for scopes reports.
pub(crate) fn repair(original: &Namespace, tables: &mut Vec<Table>, maker: Maker) -> Option<Part> {
    let (mut renames, mut evidence, mut tries) = (Vec::new(), Evidence::ReferenceOnly, 0);
    let mut own = None;
    if faults(original).next().is_some() {
        while let Some((made, after, sure)) = next(tables, original.stop, &mut tries) {
            renames.extend(made);
            *tables = after;
            if sure == Evidence::Uncertain {
                evidence = sure;
            }
        }
        if let Some((made, after, table)) = aside(tables, original.stop, maker).filter(|(made, ..)| !made.is_empty()) {
            renames.extend(made);
            *tables = after;
            (own, evidence) = (table, Evidence::Uncertain);
        }
    }
    // One by one, because every change needs places that are still the same as before.
    while renames.len() < MOST_TRIES {
        let Some((made, after)) = separated(tables, original.stop) else { break };
        renames.extend(made);
        *tables = after;
    }
    let part = Part::made(RULE, "acpi.reason.scopeRepaired", evidence).essential(true);
    (!renames.is_empty()).then_some(Part { renames, table: own, ..part })
}

/// Every scope that is still without a target becomes a condition that is never true, in the same
/// place and as long as before. If something could have its name after all, what was in the scope
/// goes into a table of our own, which is read later and asks first. Otherwise no system has ever
/// seen it. All or nothing: `None` if one of them can't be repaired like this.
fn aside(tables: &[Table], stop: &Stop, maker: Maker) -> Option<(Vec<Rename>, Vec<Table>, Option<GeneratedTable>)> {
    let (mut tables, firmware) = (tables.to_vec(), tables.len());
    let (mut renames, mut moved) = (Vec::new(), Vec::new());
    for _ in 0..=MOST_ASIDE {
        let ns = read(&tables, stop).ok()?;
        // The first one is in no other one.
        let Some(fault) = faults(&ns).next() else {
            let own = tables.get(firmware).zip("SSDT-SCOPES.aml".parse().ok()).map(|(own, file_name)| GeneratedTable {
                file_name,
                comment: "Parts of the main table that macOS reads too early".into(),
                bytes: Bytes(own.bytes.clone()),
            });
            return Some((renames, tables, own));
        };
        let (bytes, at, end) = (ns.bytes(0), fault.at, fault.end);
        let block = ns.blocks.iter().find(|one| one.table == 0 && one.op == SCOPE && one.at == at)?;
        let name = length_end(bytes, at + 1)?;
        // The byte in front keeps the conditions before and after it apart, see `separated`. It takes
        // one byte of the name, which has at least four.
        let (_, size) = length(&ns, block, end - 1)?;
        let mut start = [&[NOTHING, IF], &size[..], &[0]].concat();
        start.resize(block.start - at, NOTHING);
        if block.start - name < NEVER.len() + 1 {
            return None;
        }
        let target = ns.path_of(fault.path);
        if !ns.exists(&target).is_no() {
            // Our own tables hold nothing that we can't read.
            let unread = |(table, area): &(usize, std::ops::Range<usize>)| *table == 0 && area.start < end && area.end > at;
            if ns.dark.iter().chain(&ns.uses.dark).any(unread) {
                return None;
            }
            let question = join([vec![0x5B, 0x12], path(&target), vec![0]]);
            // The byte between two of them keeps them apart, see `separated`.
            moved.extend(join([when(question, scope(&target, bytes.get(block.start..end)?.to_vec())), vec![NOTHING]]));
        }
        let comment = format!("Scope {} is read later", target.to_acpi().map(|path| path.to_string()).unwrap_or_default());
        let rename = replaced(&tables, 0, at, &start, &ns.uses.volatile, &comment)?;
        let rename = Rename { order: 0, change: Change::Aside { at, end }, ..rename };
        apply(&rename.patch, &mut tables);
        renames.push(rename);
        tables.truncate(firmware);
        if !moved.is_empty() {
            tables.push(Table::read(&table(maker, MOVED, 0, moved.clone()))?);
        }
    }
    None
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

/// macOS joins two conditions that touch each other and runs both where the first one stands. If
/// that is inside a scope, a name in the second one without the sign for the root is looked for in
/// the wrong place. One byte that does nothing between the two keeps them apart.
fn separated(tables: &[Table], stop: &Stop) -> Option<(Vec<Rename>, Vec<Table>)> {
    let ns = read(tables, stop).ok()?;
    let mut places = joined(&ns).filter_map(|(second, name)| Some((name, (second.at, moved(&ns, second)?))));
    places.find_map(|(name, edit)| {
        let (made, after) = patches(&ns, &[edit], &name)?;
        read(&after, stop).is_ok_and(|new| new.dark.len() <= ns.dark.len()).then_some((made, after))
    })
}

/// Every condition that macOS would run in the scope of the one before it, and the name in it.
pub(crate) fn joined<'n>(ns: &'n Namespace) -> impl Iterator<Item = (&'n Block, String)> {
    ns.blocks.iter().filter_map(|second| {
        let name = guarded(ns, second)?;
        let touches = |first: &&Block| {
            let alone = around(ns, first.at).all(|outer| outer.at == first.at);
            let inside = first.limit < ns.bytes(0).len();
            first.table == 0 && first.op != SCOPE && first.end == second.at && inside && alone
        };
        ns.blocks.iter().find(touches).map(|_| (second, name))
    })
}

/// The name in `If (CondRefOf (\_SB.X)) { Scope (_SB.X) { … } }`, if `block` is that and nothing
/// else, outside of everything.
fn guarded(ns: &Namespace, block: &Block) -> Option<String> {
    let bytes = ns.bytes(0);
    if block.table != 0 || block.op != IF || block.limit != bytes.len() {
        return None;
    }
    let scope = inner_scope(ns, block)?;
    let name = bytes.get(length_end(bytes, scope.at + 1)?..scope.start)?;
    // More than one part, and named from the place where it stands.
    let several = matches!(name.first(), Some(0x2E | 0x2F));
    let question = bytes.get(length_end(bytes, block.at + 1)?..block.start)?;
    let same = question.strip_prefix(&[0x5B, 0x12, b'\\'])?.strip_suffix(&[0])? == name;
    let path = ns.nodes.iter().find(|node| node.table == 0 && (scope.at..scope.start).contains(&node.name_at))?.path;
    (several && same).then(|| ns.acpi_path(path).map(|path| path.to_string()).unwrap_or_default())
}

/// The scope that fills `block`, after bytes that do nothing.
fn inner_scope<'n>(ns: &'n Namespace, block: &Block) -> Option<&'n Block> {
    let first = ns.bytes(0).get(block.start..block.end)?.iter().position(|byte| *byte != NOTHING)?;
    let fills = |one: &&Block| one.table == 0 && one.op == SCOPE && one.at == block.start + first && one.end == block.end;
    ns.blocks.iter().find(fills)
}

fn length_end(bytes: &[u8], at: usize) -> Option<usize> {
    Some(at + 1 + usize::from(bytes.get(at)? >> 6))
}

/// The start of `block`, as long as before, with a byte that does nothing in front.
fn moved(ns: &Namespace, block: &Block) -> Option<Vec<u8>> {
    let (bytes, scope) = (ns.bytes(0), inner_scope(ns, block)?);
    let question = length_end(bytes, block.at + 1)?;
    let question = if scope.at > block.start {
        // There is a spare byte already.
        bytes.get(question..scope.at - 1)?.to_vec()
    } else {
        // Outside of everything the name means the same without the sign for the root. That is
        // only sure if it is always there.
        let node = ns.nodes.iter().find(|node| node.table == 0 && (scope.at..scope.start).contains(&node.name_at))?;
        let sure = |one: &crate::aml::reader::Node| {
            one.table == 0 && one.kind == Kind::Device && !one.conditional && one.name_at < block.at
        };
        ns.at(node.path).find(|one| sure(one))?;
        [&[0x5B, 0x12], bytes.get(question + 3..block.start)?].concat()
    };
    let (_, length) = length(ns, block, block.end - 1)?;
    Some([&[NOTHING, IF], &length[..], &question].concat())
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
