//! The main table opens a scope of something that it declares only under a condition (R3).
//! macOS stops at that scope and does not start, whether the condition is true or not. Windows does not
//! mind. Seen on 2026-12-26 with macOS Sequoia in a virtual PC, also with a scope of something that is
//! nowhere, and both start after the repair.
//!
//! The fields of the main table are the same: it does not start if their region, or the fields that they are
//! made of, are declared only under a condition. Seen on 2026-12-27, also in a virtual PC.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use hackbook_types::{Bytes, Evidence, GeneratedTable, Message};

use super::firmware::faults;
use super::old_cpu::REMOVED;
use super::{Change, Part, Rename};
use crate::aml::reader::{constant, read, Block, Early, FieldList, Kind, Namespace, Needs, Node, Orphan, PathId, Value, NEVER};
use crate::aml::writer::{join, path, scope, table, when, Maker};
use crate::aml::{Path, Stop};
use crate::check::bad_parts;
use crate::rename::replaced;
use crate::simulate::apply;
use crate::table::{Table, HEADER};

const RULE: &str = "06.R3";
/// Every try reads the tables once more, so somebody could make us busy for a long time.
const MOST_TRIES: usize = 64;
/// So many changes can be made, and so many times the other tables are read for them.
const MOST_ASIDE: usize = 256;
/// So many scopes in a row go into one condition.
const MOST_SCOPES: usize = 16;
const NOTHING: u8 = 0xA3;
/// The name of our table with what was in the main table, in its header.
const MOVED: &str = "SCOPES";
pub(crate) const MOVED_ID: &[u8; 8] = b"SCOPES\0\0";
const IF: u8 = 0xA0;
const ELSE: u8 = 0xA1;
const WHILE: u8 = 0xA2;
const SCOPE: u8 = 0x10;

/// Repairs `tables`, as far as it can, and says how. Nothing if there is no such mistake.
/// What is left of it, the rule for scopes reports.
pub(crate) fn repair(original: &Namespace, tables: &mut Vec<Table>, maker: Maker) -> Option<Part> {
    let (stop, faulty) = (original.stop, faults(original).next().is_some());
    let mut work = Work { firmware: tables.len(), tables: tables.clone(), maker, renames: Vec::new(), moved: BTreeMap::new(), evidence: Evidence::ReferenceOnly };
    let mut tries = 0;
    if faulty {
        while let Some((made, after, sure)) = next(&work.tables, stop, &mut tries) {
            work.renames.extend(made);
            work.tables = after;
            if sure == Evidence::Uncertain {
                work.evidence = sure;
            }
        }
        work = main_aside(&work, stop).unwrap_or(work);
    }
    // One by one, because every change needs places that are still the same as before.
    while work.renames.len() < MOST_TRIES {
        let Some((made, after)) = separated(&work.tables, stop) else { break };
        work.renames.extend(made);
        work.tables = after;
    }
    if faulty {
        work = others_aside(work, tables, stop);
    }
    let lost = !work.moved.is_empty() && read(&work.tables, stop).is_ok_and(|ns| wanted_too_early(&ns, work.firmware));
    *tables = work.tables.clone();
    let part = (!work.renames.is_empty()).then(|| work.part())?;
    Some(if lost { part.notice(Message::warning("acpi.partTooEarly")) } else { part })
}

/// Something wants a thing at once that comes only later: a table of the PC wants what is only in our own one
/// now, or our own has it in the wrong order. macOS leaves out what stands there, or that whole table, and goes
/// on. Outside a condition of the main table nothing does, see `needed_early`.
fn wanted_too_early(ns: &Namespace, firmware: usize) -> bool {
    let start = ns.nodes.partition_point(|node| node.table < firmware);
    let is_ours = |path: PathId| ns.first_object(path).is_some_and(|first| first >= start);
    ns.needs.iter().any(|one| one.node < start && is_ours(one.target))
        || ns.nodes.iter().take(start).any(|node| node.kind == Kind::Scope && is_ours(node.path))
        || ns.uses.outside.iter().any(|(table, _, path)| *table < firmware && is_ours(*path))
        || !misplaced(ns, firmware).is_empty()
}

/// The tables with all changes so far.
#[derive(Clone)]
struct Work {
    /// Those of the PC, and then our own one if something has moved.
    tables: Vec<Table>,
    firmware: usize,
    maker: Maker,
    renames: Vec<Rename>,
    /// What our own table gets, by table, step and place. Then it has the same order as before, only that
    /// fields come after all scopes of their table, and those that are made of others at the very end.
    moved: BTreeMap<(usize, usize, usize), Vec<u8>>,
    evidence: Evidence,
}

impl Work {
    /// A scope becomes a condition that is never true, in the same place and as long as before, and a list of
    /// fields becomes bytes that do nothing. If what was missing could be there after all, it all goes into a
    /// table of our own, which is read later and asks first. Otherwise no system has ever seen it.
    fn aside(&mut self, fault: &Orphan, (rename, inside): (Rename, Vec<u8>)) -> Option<()> {
        let step = match &fault.fields {
            None => 0,
            Some(fields) if !fields.on_fields => 1,
            // One can be made of another one, and that one was found first.
            Some(_) => 2 + self.renames.len(),
        };
        apply(&rename.patch, &mut self.tables);
        self.renames.push(rename);
        self.evidence = Evidence::Uncertain;
        self.tables.truncate(self.firmware);
        if !inside.is_empty() {
            self.moved.insert((fault.table, step, fault.at), inside);
        }
        if !self.moved.is_empty() {
            let all = self.moved.values().flatten().copied().collect();
            self.tables.push(Table::read(&table(self.maker, MOVED, 0, all))?);
        }
        Some(())
    }

    fn part(&self) -> Part {
        let own = self.tables.get(self.firmware).zip("SSDT-SCOPES.aml".parse().ok()).map(|(own, file_name)| GeneratedTable {
            file_name,
            comment: "Parts of the tables of this PC that macOS reads too early".into(),
            bytes: Bytes(own.bytes.clone()),
        });
        let part = Part::made(RULE, "acpi.reason.scopeRepaired", self.evidence).essential(true);
        Part { renames: self.renames.clone(), table: own, ..part }
    }
}

/// Every scope of the main table that is still without a target is put aside, and all fields that are too
/// early, also those that are too early only now. All or nothing: `None` if one of them can't be.
fn main_aside(work: &Work, stop: &Stop) -> Option<Work> {
    let mut work = work.clone();
    loop {
        let ns = read(&work.tables, stop).ok()?;
        // Every list of fields takes a change of its own, so with too many of them it can't work out.
        if faults(&ns).filter(|one| one.fields.is_some()).count() > MOST_ASIDE {
            return None;
        }
        // The first one is in no other one. Fields that are made of others which still have to move come after those.
        let waiting = waiting(&ns);
        let ready = |one: &&Orphan| one.fields.as_ref().is_none_or(|fields| !fields.needs.iter().any(|need| waiting.contains(need)));
        let Some(fault) = faults(&ns).find(ready).or_else(|| faults(&ns).next()).cloned() else {
            // For a scope this was never a reason to stop: macOS starts, and only a piece is missing.
            let scopes: usize = work.moved.iter().filter(|((_, step, _), _)| *step == 0).map(|(_, inside)| inside.len()).sum();
            return misplaced(&ns, work.firmware).iter().all(|at| *at < HEADER + scopes).then_some(work);
        };
        if work.renames.len() >= MOST_ASIDE {
            return None;
        }
        // Fields of this scope that would come too early in our table go behind all scopes first.
        let list = out_of_order(&ns, &fault, work.firmware).and_then(|list| Some((switched_off(&ns, &list)?, list)));
        let (step, fault) = match list {
            Some(found) => found,
            None => (switched_off(&ns, &fault)?, fault),
        };
        work.aside(&fault, step)?;
    }
}

/// A list of fields in this scope that needs something which comes only later. In the main table that is fine
/// for a region, but in ours it is not, see [`misplaced`]. What others are made of comes first.
fn out_of_order(ns: &Namespace, fault: &Orphan, firmware: usize) -> Option<Orphan> {
    if fault.fields.is_some() {
        return None;
    }
    // The nodes are in the order of the tables.
    let main = ns.nodes.get(..ns.nodes.partition_point(|node| node.table == 0))?;
    let own = ns.nodes.partition_point(|node| node.table < firmware);
    let after = |at: usize| main.partition_point(|node| node.name_at < at);
    let last = after(fault.end);
    let needs = |list: &FieldList| list.needs.iter().filter_map(|need| ns.first_object(*need)).collect::<Vec<_>>();
    let late = |list: &&FieldList| needs(list).iter().any(|first| (after(list.at)..last).contains(first) || *first >= own);
    let inside = ns.field_lists.iter().filter(|list| (fault.at..fault.end).contains(&list.at));
    let lists: Vec<_> = inside.filter(late).take(MOST_ASIDE).collect();
    // So many can't move one by one.
    if lists.len() == MOST_ASIDE {
        return None;
    }
    let waits = |list: &FieldList| needs(list).iter().any(|first| lists.iter().any(|other| (after(other.at)..after(other.end)).contains(first)));
    let list = lists.iter().find(|list| !waits(list)).or(lists.first())?;
    Some(list.too_early(*list.needs.first()?))
}

/// All fields of the main table that still have to move.
fn waiting(ns: &Namespace) -> HashSet<PathId> {
    let lists: BTreeMap<usize, usize> = faults(ns).filter(|one| one.fields.is_some()).map(|one| (one.at, one.end)).collect();
    let within = |node: &&Node| lists.range(..=node.name_at).next_back().is_some_and(|(_, end)| node.name_at < *end);
    ns.nodes.iter().filter(|node| node.table == 0 && ns.is_loose_field(node)).filter(within).map(|node| node.path).collect()
}

/// The places in our own table that need, or ask for, something which comes only later. In a condition macOS
/// goes from top to bottom and gives up at the first thing that it does not find.
fn misplaced(ns: &Namespace, firmware: usize) -> Vec<usize> {
    let late = |target: PathId, before: usize| ns.first_object(target).is_some_and(|first| first >= before);
    // The nodes are in the order of the tables, and our own table is the last one.
    let start = ns.nodes.partition_point(|node| node.table < firmware);
    let after = |at: usize| start + ns.nodes.get(start..).unwrap_or_default().partition_point(|node| node.name_at < at);
    let needs = ns.needs.iter().filter(|one| one.node >= start && late(one.target, one.node));
    let asks = ns.uses.outside.iter().filter(|(table, at, target)| *table >= firmware && late(*target, after(*at)));
    needs.filter_map(|one| ns.nodes.get(one.node)).map(|node| node.name_at).chain(asks.map(|(_, at, _)| *at)).collect()
}

/// The same for the other tables, one by one: what they open is there under a condition, or has moved. This
/// is only an extra, because macOS starts without such a table. `start` are the tables before everything.
fn others_aside(mut work: Work, start: &[Table], stop: &Stop) -> Work {
    let waiting: BTreeSet<usize> = match read(&work.tables, stop) {
        Ok(ns) if faults(&ns).next().is_none() => too_early(&ns, work.firmware).orphans.into_iter().map(|(table, _)| table).collect(),
        _ => return work,
    };
    let Ok(start) = read(start, stop) else { return work };
    let is_good = |work: &Work| bad_parts(&start, &[work.part()]).is_empty();
    let (mut good, mut tries) = (waiting.is_empty() || is_good(&work), 0);
    for table in waiting {
        // The first look at the table and the final check read everything as well.
        tries += 4;
        // The final check must like the result, or it would stop the whole build because of this table.
        if let Some(new) = with_table(&work, table, stop, &mut tries).filter(|new| !good || is_good(new)) {
            good = good || is_good(&new);
            work = new;
        }
    }
    work
}

/// Puts everything aside that macOS can't open in this table, and in others that need what moves. All or
/// nothing: with half of a table, methods could look for things that macOS does not have.
fn with_table(work: &Work, first: usize, stop: &Stop, tries: &mut usize) -> Option<Work> {
    let start = read(&work.tables, stop).ok()?;
    let known = too_early(&start, work.firmware);
    let (mut new, mut touched) = (work.clone(), BTreeSet::from([first]));
    loop {
        *tries += 1;
        if *tries > MOST_ASIDE || new.renames.len() >= MOST_ASIDE {
            return None;
        }
        let ns = read(&new.tables, stop).ok()?;
        let now = too_early(&ns, work.firmware);
        let Some(&place) = now.orphans.iter().find(|place| touched.contains(&place.0) || !known.orphans.contains(place)) else {
            let fine = now.others.iter().all(|place| !touched.contains(&place.0) && known.others.contains(place))
                && ns.dark.iter().all(|(table, _)| !touched.contains(table))
                && misplaced(&ns, work.firmware).len() <= misplaced(&start, work.firmware).len()
                && same_objects(&start, &ns);
            return fine.then_some(new);
        };
        // Tables that we may remove stay as they are.
        let id = ns.tables.get(place.0)?.oem_table_id;
        let scope = ns.orphan_scopes.iter().find(|one| (one.table, one.at) == place)?.clone();
        let late = ns.at(scope.path).any(|node| node.kind != Kind::Scope && node.conditional);
        if !late || REMOVED.iter().any(|(removed, _)| *removed == id) {
            return None;
        }
        let step = switched_off(&ns, &scope)?;
        touched.insert(place.0);
        new.aside(&scope, step)?;
    }
}

/// Places in the other tables that want something before it is there.
struct TooEarly {
    /// Scopes that macOS can't open.
    orphans: BTreeSet<(usize, usize)>,
    /// Everything else that needs, or asks for, what is in our own table. That one is the last.
    others: BTreeSet<(usize, usize)>,
}

fn too_early(ns: &Namespace, firmware: usize) -> TooEarly {
    let ours: HashSet<PathId> = ns.nodes.iter().filter(|node| node.table >= firmware && node.kind != Kind::Scope).map(|node| node.path).collect();
    let place = |node: &Node| (node.table, node.name_at);
    let needs = ns.needs.iter().filter(|one| ours.contains(&one.target)).filter_map(|one| ns.nodes.get(one.node)).map(place);
    let scopes = ns.nodes.iter().filter(|node| node.kind == Kind::Scope && node.conditional && ours.contains(&node.path)).map(place);
    let asks = ns.uses.outside.iter().filter(|(.., path)| ours.contains(path)).map(|(table, at, _)| (*table, *at));
    let other = |place: &(usize, usize)| (1..firmware).contains(&place.0);
    TooEarly {
        orphans: ns.orphan_scopes.iter().map(|one| (one.table, one.at)).filter(other).collect(),
        others: needs.chain(scopes).chain(asks).filter(other).collect(),
    }
}

/// Nothing got another path.
fn same_objects(before: &Namespace, after: &Namespace) -> bool {
    let objects = |ns: &Namespace| ns.nodes.iter().filter(|node| node.kind != Kind::Scope).count();
    let same = |node: &Node| before.id(&after.path_of(node.path)).is_some_and(|id| before.objects(id) == after.objects(node.path));
    objects(before) == objects(after) && after.nodes.iter().filter(|node| node.kind != Kind::Scope).all(same)
}

/// The change that switches this scope or these fields off, and what our own table gets for it.
fn switched_off(ns: &Namespace, fault: &Orphan) -> Option<(Rename, Vec<u8>)> {
    if let Some(fields) = &fault.fields {
        return fields_off(ns, fault, fields);
    }
    let (bytes, at, end) = (ns.bytes(fault.table), fault.at, fault.end);
    // The blocks are in the order of the tables.
    let block = ns.blocks.binary_search_by_key(&(fault.table, at), |one| (one.table, one.at)).ok().and_then(|found| ns.blocks.get(found))?;
    let name = length_end(bytes, at + 1)?;
    // The byte in front keeps the conditions before and after it apart, see `separated`. It takes
    // one byte of the name, which has at least four.
    let (_, size) = length(ns, block, end - 1)?;
    let mut start = [&[NOTHING, IF], &size[..], &[0]].concat();
    start.resize(block.start - at, NOTHING);
    if block.start - name < NEVER.len() + 1 {
        return None;
    }
    let target = ns.path_of(fault.path);
    let mut inside = Vec::new();
    if !ns.exists(&target).is_no() {
        inside = asked(ns, fault, &[&target], scope(&target, bytes.get(block.start..end)?.to_vec()))?;
    }
    let comment = format!("Scope {} is read later", target.to_acpi().map(|path| path.to_string()).unwrap_or_default());
    let change = |new: &[u8]| replaced(ns.tables, fault.table, at, new, &ns.uses.volatile, &comment);
    // A condition right after the block around it would run in that block. A scope of which nothing is left
    // joins nothing. That does not work if something in it is different at every start.
    let joins = block.limit == end && matches!(bytes.get(end), Some(&(IF | WHILE)));
    let gone = if joins { change(&vec![NOTHING; end - at]) } else { None };
    let rename = gone.or_else(|| change(&start))?;
    if fault.table == 0 && !inside.is_empty() && needed_early(ns, fault) {
        return None;
    }
    Some((Rename { order: 0, change: Change::Aside { table: fault.table, at, end }, ..rename }, inside))
}

/// `inside`, but only if all of `targets` are there. `None` if we could not read all of what moves, because
/// our own tables hold nothing that we can't read.
fn asked(ns: &Namespace, fault: &Orphan, targets: &[&Path], inside: Vec<u8>) -> Option<Vec<u8>> {
    let unread = |(table, area): &(usize, std::ops::Range<usize>)| *table == fault.table && area.start < fault.end && area.end > fault.at;
    if ns.dark.iter().chain(&ns.uses.dark).any(unread) {
        return None;
    }
    let question = |target: &Path| join([vec![0x5B, 0x12], path(target), vec![0]]);
    let asked = targets.iter().rev().fold(inside, |inside, target| when(question(target), inside));
    // The byte between two of them keeps them apart, see `separated`.
    Some(join([asked, vec![NOTHING]]))
}

/// The same for a list of fields. Methods find their fields by the same names as before, because they run only
/// when all tables are read. What the main table does with them before that would fail.
fn fields_off(ns: &Namespace, fault: &Orphan, fields: &Early) -> Option<(Rename, Vec<u8>)> {
    if fields.stuck {
        return None;
    }
    let moving = objects_in(ns, fault);
    if needed_early(ns, fault) || ns.uses.outside.iter().any(|(table, _, path)| *table == 0 && moving.contains(path)) {
        return None;
    }
    let targets: Vec<Path> = fields.needs.iter().map(|id| ns.path_of(*id)).collect();
    let mut inside = Vec::new();
    if !targets.iter().any(|target| ns.exists(target).is_no()) {
        let list = ns.bytes(fault.table).get(fault.at..fault.end)?.to_vec();
        inside = asked(ns, fault, &targets.iter().collect::<Vec<_>>(), scope(&ns.path_of(fields.scope), list))?;
    }
    let comment = format!("Field on {} is read later", ns.acpi_path(fault.path).map(|path| path.to_string()).unwrap_or_default());
    let nothing = vec![NOTHING; fault.end - fault.at];
    let rename = replaced(ns.tables, fault.table, fault.at, &nothing, &ns.uses.volatile, &comment)?;
    Some((Rename { order: 0, change: Change::Aside { table: fault.table, at: fault.at, end: fault.end }, ..rename }, inside))
}

/// Everything of the main table that moves with this scope or list of fields.
fn objects_in(ns: &Namespace, fault: &Orphan) -> HashSet<PathId> {
    let inside = |node: &&Node| node.kind != Kind::Scope && node.table == 0 && (fault.at..fault.end).contains(&node.name_at);
    ns.nodes.iter().filter(inside).map(|node| node.path).collect()
}

/// Something in the main table that stays where it is needs what moves, for example the parent in a longer
/// name. macOS makes an empty place for it then and starts, but what moves can't come there any more.
fn needed_early(ns: &Namespace, fault: &Orphan) -> bool {
    let moving = objects_in(ns, fault);
    // What stands in another such scope, or in a scope of something that moves, moves too.
    let follows = |node: &Node| faults(ns).any(|one| (one.at..one.end).contains(&node.name_at));
    let within = |scope: PathId| std::iter::successors(Some(scope), |at| ns.parent(*at)).any(|at| moving.contains(&at));
    // Fields follow too, as soon as what they need has moved. macOS reads what is under a condition later, but
    // still before our table.
    let stays = |node: &Node| node.table == 0 && !follows(node) && !ns.is_loose_field(node) && (!node.conditional || fault.fields.is_some());
    ns.needs.iter().any(|one| moving.contains(&one.target) && !within(one.scope) && ns.nodes.get(one.node).is_some_and(stays))
}

/// One change after which there are fewer mistakes than before.
fn next(tables: &[Table], stop: &Stop, tries: &mut usize) -> Option<(Vec<Rename>, Vec<Table>, Evidence)> {
    let ns = read(tables, stop).ok()?;
    let before = faults(&ns).count();
    // Fields that miss the same thing need the same change.
    let mut seen = HashSet::new();
    let once = |fault: &&Orphan| fault.fields.is_none() || (seen.len() < MOST_ASIDE && seen.insert(fault.path));
    for fault in faults(&ns).filter(once) {
        let taken_in = if fault.fields.is_none() { taken_in(&ns, fault) } else { Vec::new() };
        let taken_in = taken_in.into_iter().map(|edits| (edits, Evidence::ReferenceOnly));
        // What was conditional is always there then. A device still says itself whether it works.
        let opened = opened(&ns, fault).map(|edits| (edits, Evidence::Uncertain));
        let name = ns.acpi_path(fault.path).map(|path| path.to_string()).unwrap_or_default();
        for (edits, sure) in taken_in.chain(opened) {
            *tries += 1;
            if *tries > MOST_TRIES {
                return None;
            }
            let Some((made, after)) = patches(&ns, &edits, &name) else { continue };
            let in_time = |new: &Namespace| too_soon(new).iter().zip(too_soon(&ns)).all(|(new, old)| *new <= old);
            // Fields that miss something can move, but those that only have the wrong place can't.
            let lost = |ns: &Namespace| faults(ns).filter(|one| one.fields.as_ref().is_some_and(|fields| fields.lost)).count();
            let better = |new: &Namespace| faults(new).count() < before && lost(new) <= lost(&ns) && new.dark.len() <= ns.dark.len() && in_time(new) && strays(new) <= strays(&ns);
            if read(&after, stop).is_ok_and(|new| better(&new)) {
                return Some((made, after, sure));
            }
        }
    }
    None
}

/// So many longer or second names of the main table stand before what they name: first those where it comes
/// later without a condition, then the others. macOS makes an empty place for them, and the real thing can't
/// come there any more. Under a condition only that is lost, but without one macOS probably stops.
fn too_soon(ns: &Namespace) -> [usize; 2] {
    let certain = |node: &Node| node.table == 0 && !node.conditional && node.kind != Kind::Scope;
    let mut first: HashMap<PathId, usize> = HashMap::new();
    for (at, node) in ns.nodes.iter().enumerate().filter(|(_, node)| certain(node)) {
        first.entry(node.path).or_insert(at);
    }
    let concerned = |one: &&Needs| ns.nodes.get(one.node).is_some_and(|node| certain(node) && !ns.is_loose_field(node)) && ns.objects(one.target) > 0;
    let places = || ns.needs.iter().filter(concerned).map(|one| (one.node, first.get(&one.target)));
    [places().filter(|(own, there)| there.is_some_and(|at| at > own)).count(), places().filter(|(_, there)| there.is_none()).count()]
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

/// So many conditions of the main table run in the scope of the one before them, whatever is in them. Not all
/// of them do harm, but a repair may not make a new one. Unlike [`joined`], which looks for one known mistake.
fn strays(ns: &Namespace) -> usize {
    let (mut last, mut found): (Option<&Block>, _) = (None, 0);
    for block in ns.blocks.iter().filter(|one| one.table == 0 && one.op != SCOPE) {
        // Only the outermost ones, because macOS runs each of them as a whole.
        if last.is_none_or(|last| block.at >= last.end) {
            found += usize::from(last.is_some_and(|last| block.at == last.end && block.scope != last.scope));
            last = Some(block);
        }
    }
    found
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
        let sure = |one: &Node| {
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
    // With two conditions for the same name, nobody knows which one is true.
    let only = |path| ns.at(path).find(|node| node.kind != Kind::Scope).filter(|_| ns.objects(path) == 1);
    let declared = only(fault.path).filter(|node| node.table == 0 && node.name_at < fault.at);
    let Some(own) = declared.and_then(|node| around(ns, node.name_at).last()) else { return Vec::new() };
    // What comes after `own`, scope by scope.
    let mut run: Vec<&Orphan> = vec![fault];
    while let Some(next) = run.last().and_then(|last| faults(ns).find(|one| one.fields.is_none() && one.at == last.end)) {
        let here = |place: usize| (own.start..own.end).contains(&place);
        if run.len() >= MOST_SCOPES || !only(next.path).is_some_and(|n| n.table == 0 && here(n.name_at)) {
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
    let extra = usize::from(*ns.bytes(block.table).get(at)? >> 6);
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
    // No system reads the fields if the condition is not true, so it always is. With an `Else` something that
    // is never there would come as well, and the fields can move instead.
    // The same if the condition can never be true.
    let never = |block: &&Block| {
        let bytes = ns.bytes(0);
        let question = length_end(bytes, block.at + 1).and_then(|at| constant(bytes, at, block.start));
        block.op == IF && matches!(question, Some((Value::Int(0), _)))
    };
    if fault.fields.as_ref().is_some_and(|fields| fields.stuck || !partners.is_empty() || blocks.iter().any(never)) {
        return None;
    }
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
