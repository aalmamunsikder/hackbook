//! Reads the structure of the tables: names, nesting and exact byte places. It does
//! not run any code. Tables are untrusted input: every read is checked, nesting and
//! size are limited, and an area that cannot be read is remembered as "dark", so
//! that no rule takes "I did not see it" for "it is not there".

use std::cell::{Cell, OnceCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use hackbook_types::{AcpiPath, Tri};

use super::opcodes::{constant_size, is_segment, operands, starts_name, Arg};
use super::{eisa_id, eisa_text, Bad, Path, Seg, Stop};
use crate::table::{Table, HEADER};

/// Nesting of blocks and expressions together.
const MAX_DEPTH: u8 = 64;
/// Names in one path. Longer ones have no text form in [`AcpiPath`].
const MAX_NAMES: u8 = 48;
const MAX_NODES: usize = 1_000_000;
const MAX_PATHS: usize = 2_000_000;
/// Rounds to learn how many arguments the methods take. Real tables need two or three.
const MAX_ROUNDS: usize = 8;
/// The second byte of the three kinds of field lists.
const FIELD: u8 = 0x81;
const INDEX_FIELD: u8 = 0x86;
const BANK_FIELD: u8 = 0x87;

// --- names -----------------------------------------------------------------

/// A path that occurs in the tables. Equal paths have equal ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PathId(u32);

pub(crate) const ROOT: PathId = PathId(0);

/// Every path, stored once as "parent and last name".
struct Names {
    entries: Vec<(PathId, Seg, u8)>,
    index: HashMap<(PathId, Seg), PathId>,
}

impl Names {
    fn new() -> Self {
        Names { entries: vec![(ROOT, *b"____", 0)], index: HashMap::new() }
    }

    fn entry(&self, id: PathId) -> (PathId, Seg, u8) {
        self.entries.get(id.0 as usize).copied().unwrap_or((ROOT, *b"____", 0))
    }

    /// `None` for the root.
    fn parent(&self, id: PathId) -> Option<PathId> {
        (id != ROOT).then(|| self.entry(id).0)
    }

    fn child(&self, parent: PathId, name: Seg) -> Option<PathId> {
        self.index.get(&(parent, name)).copied()
    }

    fn add(&mut self, parent: PathId, name: Seg) -> Result<PathId, Bad> {
        if let Some(id) = self.child(parent, name) {
            return Ok(id);
        }
        let depth = self.entry(parent).2 + 1;
        let id = PathId(u32::try_from(self.entries.len()).map_err(|_| Bad)?);
        if depth > MAX_NAMES || self.entries.len() >= MAX_PATHS {
            return Err(Bad);
        }
        self.entries.push((parent, name, depth));
        self.index.insert((parent, name), id);
        Ok(id)
    }

    /// The path that `name` has in `base`, whether or not something is there.
    fn path(&mut self, base: PathId, name: &NameString) -> Result<PathId, Bad> {
        name.segments.iter().try_fold(base, |at, seg| self.add(at, *seg))
    }

    /// The scope that a name string starts from.
    fn base(&self, scope: PathId, name: &NameString) -> Option<PathId> {
        let start = if name.absolute { Some(ROOT) } else { Some(scope) };
        (0..name.up).fold(start, |at, _| at.and_then(|id| self.parent(id)))
    }

    /// Finds an existing path. A single name without a prefix is also searched for in
    /// every scope further up. Longer names are not (ACPI specification, section 5.3).
    /// `known` says which paths count.
    fn find(&self, scope: PathId, name: &NameString, known: impl Fn(PathId) -> bool) -> Option<PathId> {
        let mut base = self.base(scope, name)?;
        loop {
            let found = name.segments.iter().try_fold(base, |at, seg| self.child(at, *seg));
            if let Some(id) = found.filter(|id| known(*id)) {
                return Some(id);
            }
            if name.absolute || name.up > 0 || name.segments.len() != 1 {
                return None;
            }
            base = self.parent(base)?;
        }
    }
}

/// A name as it stands in the code.
#[derive(Clone, Debug)]
pub(crate) struct NameString {
    absolute: bool,
    up: u32,
    segments: Vec<Seg>,
    /// Place of the first segment.
    at: usize,
}

impl NameString {
    /// Place of the last segment, which is the name of the object itself.
    fn last_at(&self) -> usize {
        self.at + self.segments.len().saturating_sub(1) * 4
    }

    pub fn is(&self, name: &Seg) -> bool {
        self.segments == [*name]
    }
}

// --- what we find ----------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Scope,
    Device,
    Processor { id: u8 },
    PowerResource,
    ThermalZone,
    Method { arguments: u8 },
    Name,
    /// `space` 3 is the embedded controller.
    Region { space: u8 },
    /// `region` is `None` if we could not find it.
    Field { bits: u32, region: Option<PathId> },
    Alias,
    Mutex,
    Event,
}

/// The value of a `Name`. Texts and lists are places in the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    None,
    Int(u64),
    Text(Range<usize>),
    Buffer(Range<usize>),
    /// The area after the item count.
    Package(Range<usize>),
    Other,
}

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub kind: Kind,
    pub path: PathId,
    pub table: usize,
    /// Place of the four letters of its own name.
    pub name_at: usize,
    /// The contents: the code of a method, the members of a device.
    pub body: Range<usize>,
    /// Inside `If`, `Else` or `While`: we can't tell whether it exists.
    pub conditional: bool,
    pub value: Value,
}

/// A name that is used or declared somewhere, with the place of every segment.
#[derive(Clone, Debug)]
pub(crate) struct NameUse {
    pub table: usize,
    /// Place of the first segment.
    pub at: usize,
    pub count: usize,
}

/// `_OSI` in the code.
#[derive(Clone, Debug)]
pub(crate) struct OsiUse {
    pub in_method: bool,
    /// The question, if it stands there as a plain text.
    pub text: Option<String>,
}

/// `Scope`, `If`, `Else` or `While`, outside methods.
#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub table: usize,
    pub op: u8,
    /// Place of the opcode. The length follows it.
    pub at: usize,
    /// The first statement inside, after the name or the condition.
    pub start: usize,
    pub end: usize,
    /// Where the list ends that this block stands in.
    pub limit: usize,
    /// The scope that it stands in.
    pub scope: PathId,
}

/// A scope, outside any condition, whose target was not certainly declared before. Or a list of fields of
/// the main table for which something else is missing.
#[derive(Clone, Debug)]
pub(crate) struct Orphan {
    pub table: usize,
    /// What is missing, or what is there but can't be used for this.
    pub path: PathId,
    /// The whole block, from the opcode on.
    pub at: usize,
    pub end: usize,
    /// Its name starts at the root, so it means the same wherever it stands.
    pub absolute: bool,
    /// Only for a list of fields.
    pub fields: Option<Early>,
    /// Only for a scope: something further out has the same name, and that is certainly there.
    outer: Option<PathId>,
}

/// A list of fields that macOS reads too early.
#[derive(Clone, Debug)]
pub(crate) struct Early {
    /// The scope that it stands in.
    pub scope: PathId,
    /// Everything that has to be there first.
    pub needs: Vec<PathId>,
    /// These fields can't move. Either another thing with the same name is further out: which of them the PC
    /// uses depends on a condition, so after a change the fields could stand for something else. Or they would
    /// be no better in another place, see [`FieldList::never_works`] and [`Area`].
    pub stuck: bool,
    /// It needs other fields, not only a region.
    pub on_fields: bool,
    /// Only their place is wrong, see [`Area`].
    pub lost: bool,
}

/// `Field`, `IndexField` or `BankField` of the main table, outside any condition.
#[derive(Clone, Debug)]
pub(crate) struct FieldList {
    op: u8,
    pub at: usize,
    pub end: usize,
    scope: PathId,
    /// The region, or the two fields of an index field, or the region and the field of the bank.
    names: Vec<NameString>,
    /// What these names mean, in the same order.
    pub needs: Vec<PathId>,
    stuck: bool,
}

impl FieldList {
    /// This list as something that stands too early, because `path` is missing.
    pub fn too_early(&self, path: PathId) -> Orphan {
        let fields = Early { scope: self.scope, needs: self.needs.clone(), stuck: self.stuck, on_fields: self.op != FIELD, lost: false };
        Orphan { table: 0, path, at: self.at, end: self.end, absolute: false, fields: Some(fields), outer: None }
    }

    /// macOS may stop although all names are there: a field can only be made of some things.
    fn does_not_fit(&self, name: usize, kind: &Kind, later: bool) -> bool {
        match (self.op, name) {
            (FIELD, _) | (BANK_FIELD, 0) => !matches!(kind, Kind::Region { .. }),
            (INDEX_FIELD, _) if later => !matches!(kind, Kind::Field { .. }),
            _ => matches!(kind, Kind::Device | Kind::Processor { .. } | Kind::PowerResource | Kind::ThermalZone | Kind::Method { .. }),
        }
    }

    /// Those of them for which macOS certainly stops, each seen on 2026-12-27 with macOS 15 in a virtual PC: a
    /// field on a number instead of a region, an index field on a device, because macOS then looks for the new
    /// fields in that device, and an index field before the numbers that it is made of.
    fn never_works(&self, kind: &Kind, later: bool) -> bool {
        match self.op {
            FIELD => *kind == Kind::Name,
            INDEX_FIELD => *kind == Kind::Device || (later && *kind == Kind::Name),
            _ => false,
        }
    }
}

/// `Scope`, or something with members, in the main table and outside any condition.
struct Opener {
    /// Place of the opcode.
    at: usize,
    inside: Range<usize>,
    name: NameString,
    /// What is inside belongs to this.
    scope: PathId,
    /// `Scope`: it looks for something that is there already.
    looks: bool,
    /// macOS does not get further than this, so what is inside does not matter.
    orphan: bool,
}

/// macOS goes through a table twice. First it notes all names, also those of the fields, and then it puts the
/// fields together. Both times it looks up what a `Scope` means, and the second time something nearer can have
/// that name, because it comes later in the table. Then everything inside gets another place, but the fields
/// are noted only in the first one. macOS does not find them and stops, wherever their region is. Seen on
/// 2026-12-27 with macOS 15 in a virtual PC (AcpiDsLoad2BeginOp and AcpiDsGetFieldNames in its code).
struct Area {
    inside: Range<usize>,
    /// What it belongs to the first time.
    first: PathId,
    /// What it belongs to the second time. `None` if macOS does not find it then.
    second: Option<PathId>,
}

/// Goes through the areas from top to bottom.
#[derive(Default)]
struct Walk {
    next: usize,
    open: Vec<usize>,
}

impl Walk {
    /// The innermost area around this place. The places have to come in their order.
    fn area<'a>(&mut self, areas: &'a [Area], at: usize) -> Option<&'a Area> {
        while areas.get(self.next).is_some_and(|area| area.inside.start <= at) {
            self.open.push(self.next);
            self.next += 1;
        }
        while let Some(area) = self.open.last().and_then(|last| areas.get(*last)) {
            if at < area.inside.end {
                return Some(area);
            }
            self.open.pop();
        }
        None
    }

    /// What this place belongs to the second time.
    fn second(&mut self, areas: &[Area], at: usize) -> Option<PathId> {
        self.area(areas, at).map_or(Some(ROOT), |area| area.second)
    }
}

/// Something in the main table outside any condition.
struct Thing {
    /// The place of its name.
    at: usize,
    kind: Kind,
    /// The field of a buffer. macOS makes it only the second time, when it gets there.
    late: bool,
    /// ACPICA stops at a `Scope` of this. Nobody has tried it with macOS.
    closed: bool,
}

impl Thing {
    /// Whether macOS finds it the second time, when it has got to `at`.
    fn is_there(&self, at: usize) -> bool {
        !self.late || self.at < at
    }

    /// Other things can belong to it.
    fn has_members(&self) -> bool {
        matches!(self.kind, Kind::Device | Kind::Processor { .. } | Kind::PowerResource | Kind::ThermalZone | Kind::Method { .. })
    }
}

type Things = HashMap<PathId, Thing>;

fn is_there(things: &Things, id: PathId, at: usize) -> bool {
    id == ROOT || is_given(id) || things.get(&id).is_some_and(|one| one.is_there(at))
}

/// This declaration wants `target` to be there already. Without its region or its fields a field stops
/// macOS, see [`Early`]. For a name with several parts macOS makes an empty place where the parent is
/// missing. It goes on then, but the real parent can't come any more.
#[derive(Clone, Debug)]
pub(crate) struct Needs {
    /// The place of the declaration in `nodes`.
    pub node: usize,
    /// The scope that it stands in.
    pub scope: PathId,
    pub target: PathId,
}

/// Everything about single bytes. Only the last round collects it.
#[derive(Default)]
pub(crate) struct Uses {
    on: bool,
    pub names: Vec<NameUse>,
    pub osi: Vec<OsiUse>,
    /// Bytes that may change from one start to the next: large numbers and the
    /// place and size of memory regions.
    pub volatile: Vec<(usize, Range<usize>)>,
    /// Code of methods that we could not read.
    pub dark: Vec<(usize, Range<usize>)>,
    /// Names that are asked for or called outside methods, so already while the table is read: table, place
    /// of the first segment, and what it means.
    pub outside: Vec<(usize, usize, PathId)>,
    /// Tables that store to, or look at, something that no table declares.
    pub unresolved: HashSet<usize>,
}

/// What the tables have at one path. The answers that are asked for again and again
/// are kept, because a hostile table can open the same path a million times.
#[derive(Clone, Default)]
struct Here {
    nodes: Vec<u32>,
    /// Everything but scopes, which only open what is there already.
    objects: u32,
    first_object: Option<u32>,
    /// One of the objects is outside any condition.
    certain: bool,
    region: bool,
    controller_region: bool,
}

/// How many arguments follow a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Count {
    /// An `External` says so, and a declaration knows better.
    Hint(u8),
    Sure(u8),
    /// Two declarations contradict each other, so a call can't be read.
    Unclear,
}

#[derive(Default)]
struct Arguments {
    counts: HashMap<PathId, Count>,
    changed: bool,
}

impl Arguments {
    fn knows(&self, id: PathId) -> bool {
        self.counts.contains_key(&id)
    }

    fn of(&self, id: PathId) -> Option<u8> {
        match self.counts.get(&id)? {
            Count::Hint(count) | Count::Sure(count) => Some(*count),
            Count::Unclear => None,
        }
    }

    fn set(&mut self, id: PathId, new: Count) {
        let old = self.counts.get(&id).copied();
        let new = match (old, new) {
            // The system's own names stay what they are.
            (Some(old), _) if is_given(id) => old,
            (Some(old), Count::Hint(_)) => old,
            (Some(Count::Sure(a)), Count::Sure(b)) if a != b => Count::Unclear,
            (Some(Count::Unclear), _) => Count::Unclear,
            _ => new,
        };
        if old != Some(new) {
            self.changed = true;
            self.counts.insert(id, new);
        }
    }
}

/// The names of all tables together.
pub(crate) struct Namespace<'t> {
    pub tables: &'t [Table],
    pub stop: &'t Stop<'t>,
    names: Names,
    pub nodes: Vec<Node>,
    by_path: Vec<Here>,
    arguments: Arguments,
    /// Areas outside methods that we could not read.
    pub dark: Vec<(usize, Range<usize>)>,
    dark_names: HashSet<Seg>,
    pub orphan_scopes: Vec<Orphan>,
    /// Lists of fields that stop macOS. First those that need only a region.
    pub early_fields: Vec<Orphan>,
    /// The main table has fields for which something is missing, but that could be in an area that we could not read.
    pub unclear_fields: bool,
    /// All of them, from top to bottom.
    pub field_lists: Vec<FieldList>,
    openers: Vec<Opener>,
    /// The second names of the main table, outside any condition: place, path, scope, and what they stand for.
    second_names: Vec<(usize, PathId, PathId, NameString)>,
    /// What has to be there before something else: the region of a field, the object of a second name, the
    /// parent in a longer name.
    pub needs: Vec<Needs>,
    /// Areas that our repair has switched off. What is there never happens.
    pub dead: Vec<(usize, Range<usize>)>,
    pub blocks: Vec<Block>,
    /// Statements outside methods that do something instead of declaring something.
    pub actions: Vec<(usize, usize)>,
    pub uses: Uses,
    /// The devices with their ids. Many rules look for one.
    device_ids: OnceCell<Vec<(PathId, Vec<String>)>>,
}

/// How a condition starts that our repair has made out of a scope: `Zero`, and nothing in place of the
/// name, which had at least four letters, one of them for the byte in front. What follows never happens, so nobody needs to read it.
pub(crate) const NEVER: [u8; 3] = [0, 0xA3, 0xA3];

/// The names that every system has at the root.
const PREDEFINED: [&Seg; 9] = [b"_SB_", b"_PR_", b"_GPE", b"_SI_", b"_TZ_", b"_REV", b"_OS_", b"_GL_", b"_OSI"];

/// The predefined names get the first ids after the root.
fn is_given(id: PathId) -> bool {
    id != ROOT && id.0 as usize <= PREDEFINED.len()
}

/// Reads all tables with code. `Err` only if there is more than we are willing to
/// read, or if somebody wants us to stop.
pub(crate) fn read<'t>(tables: &'t [Table], stop: &'t Stop<'t>) -> Result<Namespace<'t>, Bad> {
    let mut ns = Namespace {
        tables,
        stop,
        names: Names::new(),
        nodes: Vec::new(),
        by_path: Vec::new(),
        arguments: Arguments::default(),
        dark: Vec::new(),
        dark_names: HashSet::new(),
        orphan_scopes: Vec::new(),
        early_fields: Vec::new(),
        unclear_fields: false,
        field_lists: Vec::new(),
        openers: Vec::new(),
        second_names: Vec::new(),
        needs: Vec::new(),
        dead: Vec::new(),
        blocks: Vec::new(),
        actions: Vec::new(),
        uses: Uses::default(),
        device_ids: OnceCell::new(),
    };
    for name in PREDEFINED {
        let id = ns.names.add(ROOT, *name)?;
        ns.arguments.set(id, Count::Sure(u8::from(name == b"_OSI")));
    }
    // A call does not say how many arguments follow, so the first round finds the
    // methods and the next ones read what the first could not.
    for _ in 0..MAX_ROUNDS {
        ns.arguments.changed = false;
        ns.round(false)?;
        if !ns.arguments.changed {
            break;
        }
    }
    ns.round(true)?;
    ns.collect_dark_names();
    ns.find_early_fields()?;
    Ok(ns)
}

impl<'t> Namespace<'t> {
    fn round(&mut self, collect: bool) -> Result<(), Bad> {
        self.nodes.clear();
        self.by_path.clear();
        self.dark.clear();
        self.orphan_scopes.clear();
        self.field_lists.clear();
        self.openers.clear();
        self.second_names.clear();
        self.needs.clear();
        self.dead.clear();
        self.blocks.clear();
        self.actions.clear();
        self.uses = Uses { on: collect, ..Uses::default() };
        for (table, content) in self.tables.iter().enumerate().filter(|(_, t)| t.has_code()) {
            let mut reader = Reader { ns: self, table, data: &content.bytes };
            reader.list(HEADER, content.bytes.len(), Place { scope: ROOT, depth: 0, conditional: false, method: false });
        }
        if self.nodes.len() >= MAX_NODES || self.stop.now() { Err(Bad) } else { Ok(()) }
    }

    /// Every four letters in the dark areas that could be a name.
    fn collect_dark_names(&mut self) {
        let dark = self.dark.iter().filter_map(|(table, area)| self.tables.get(*table)?.bytes.get(area.clone()));
        let names = dark.flat_map(|bytes| bytes.windows(4)).filter(|seg| is_segment(seg));
        self.dark_names = names.filter_map(|seg| seg.try_into().ok()).collect();
    }

    /// macOS first notes all names of a table, without those under a condition, and only then puts the fields
    /// together, from top to bottom. So a region may also come later. The two fields of an index field may
    /// not. All conditions of all tables wait until the last table is read. Shown with macOS 15 in a virtual
    /// PC on 2026-12-27.
    fn find_early_fields(&mut self) -> Result<(), Bad> {
        // The first one with each path.
        let mut certain = Things::new();
        for node in self.nodes.iter().filter(|node| node.table == 0 && !node.conditional && node.kind != Kind::Scope) {
            certain.entry(node.path).or_insert_with(|| self.thing(node));
        }
        let (areas, made) = self.areas(&certain)?;
        let shifted = self.shifted(&areas);
        // A second name for something that is not there makes an empty place, and that is enough for a bank.
        let mut empty: HashMap<PathId, usize> = HashMap::new();
        // Behind this place the second name of a region is as good as the region. Also seen in the virtual PC.
        let mut regions: HashMap<PathId, usize> = HashMap::new();
        let mut walk = Walk::default();
        for (at, own, scope, name) in std::mem::take(&mut self.second_names) {
            let is_region = |id: PathId| regions.contains_key(&id) || matches!(certain.get(&id), Some(Thing { kind: Kind::Region { .. }, .. }));
            let there = self.names.find(scope, &name, |id| is_there(&certain, id, at));
            // These are complete only when macOS gets to them, and a second name of half a thing stops ACPICA.
            // Nobody has tried it with macOS.
            self.unclear_fields |= there.and_then(|id| certain.get(&id)).is_some_and(|one| one.at > at && matches!(one.kind, Kind::Field { .. } | Kind::Mutex | Kind::Event));
            match there {
                Some(id) if is_region(id) && walk.second(&areas, at) == Some(scope) => drop(regions.entry(own).or_insert(at)),
                Some(_) => {}
                None => {
                    if let Some(base) = self.names.base(scope, &name) {
                        let path = self.names.path(base, &name)?;
                        // The empty place is in the way of the field of a buffer that comes later.
                        self.unclear_fields |= certain.contains_key(&path);
                        empty.entry(path).or_insert(at);
                    }
                }
            }
        }
        let dark = self.dark.iter().filter(|(table, _)| *table == 0).filter_map(|(_, area)| self.bytes(0).get(area.clone()));
        let dark: HashSet<Seg> = dark.flat_map(|bytes| bytes.windows(4)).filter_map(|four| four.try_into().ok()).collect();
        let is_whole = !self.dark.iter().any(|(table, _)| *table == 0);
        let mut lists = std::mem::take(&mut self.field_lists);
        let mut walk = Walk::default();
        for list in &mut lists {
            let is_there = |id: PathId| is_there(&certain, id, list.at);
            let second = walk.second(&areas, list.at);
            let moves = second != Some(list.scope);
            let own = self.fields_in(list);
            let mut strange = moves && (!own.is_empty() || list.names.iter().any(|name| !name.absolute));
            let (mut missing, mut useless, mut unclear) = (None, None, false);
            for (number, name) in list.names.iter().enumerate() {
                let is_empty = |id: PathId| list.op == BANK_FIELD && number == 1 && empty.get(&id).is_some_and(|at| *at < list.at);
                let there = self.names.find(list.scope, name, |id| is_there(id) || is_empty(id));
                // The field of a buffer that comes later is nearer. By the code of ACPICA it does not count, but
                // nobody has tried that with macOS, so it stops nobody.
                let hidden = there != self.names.find(list.scope, name, |id| is_there(id) || is_empty(id) || certain.contains_key(&id));
                if there.is_none() && name.segments.last().is_some_and(|last| dark.contains(last)) {
                    unclear = true;
                }
                let target = match there {
                    Some(id) => id,
                    // Under a condition, in another table, or nowhere.
                    None => match self.names.find(list.scope, name, |id| self.objects(id) > 0) {
                        Some(id) => id,
                        None => match self.names.base(list.scope, name) {
                            Some(base) => self.names.path(base, name)?,
                            // More steps up than there are.
                            None => {
                                unclear = true;
                                ROOT
                            }
                        },
                    },
                };
                let places = Cell::new(0);
                self.names.find(list.scope, name, |id| {
                    places.set(places.get() + usize::from(self.objects(id) > 0));
                    false
                });
                list.stuck |= places.get() > 1;
                let too_late = there.and_then(|id| certain.get(&id)).is_some_and(|Thing { at, kind, .. }| {
                    let later = *at > list.at;
                    let is_region = there.and_then(|id| regions.get(&id)).is_some_and(|at| *at < list.at);
                    strange |= list.does_not_fit(number, if is_region { &Kind::Region { space: 0 } } else { kind }, later);
                    // The second time macOS made another number, and this one has stayed empty.
                    strange |= list.op == INDEX_FIELD && there.is_some_and(|id| shifted.contains(&id));
                    if list.never_works(kind, later) && !hidden && self.objects(target) == 1 {
                        useless.get_or_insert(target);
                    }
                    list.op == INDEX_FIELD && later && !own.is_empty() && matches!(kind, Kind::Field { .. })
                });
                let not_tried = hidden && there.is_none() && (list.op != INDEX_FIELD || own.is_empty());
                strange |= not_tried;
                if (there.is_none() && !not_tried) || too_late {
                    missing.get_or_insert(target);
                }
                list.needs.push(target);
            }
            let is_in = |scope: PathId, field: PathId| {
                self.names.child(scope, self.last_name(field)).is_some_and(|id| is_there(id) || certain.contains_key(&id) || made.contains(&id))
            };
            // Without a field of its own macOS does not mind. If something else has the same name, it perhaps
            // takes that.
            let own: Vec<PathId> = own.into_iter().filter(|field| self.objects(*field) == 1).collect();
            let lost = own.iter().find_map(|field| second.filter(|second| moves && !is_in(*second, *field)).zip(Some(self.last_name(*field))));
            let is_new = |field: &PathId| !list.needs.iter().any(|need| is_in(*need, *field));
            useless = useless.filter(|_| !moves && missing.is_none() && own.iter().any(is_new));
            // If something is missing as well, the fields can move into our own table, and there they get their
            // right place.
            let lost = lost.filter(|_| missing.is_none());
            if let Some((second, name)) = lost {
                useless = Some(self.names.add(second, name)?);
            }
            // Nobody may be stopped because of something that we did not see.
            useless = useless.filter(|_| is_whole && !unclear);
            list.stuck |= useless.is_some();
            self.unclear_fields |= unclear || (strange && missing.is_none() && useless.is_none());
            if let Some(path) = useless.or(missing).filter(|_| !unclear) {
                let mut one = list.too_early(path);
                if let Some(fields) = &mut one.fields {
                    fields.lost = lost.is_some();
                }
                self.early_fields.push(one);
            }
        }
        self.field_lists = lists;
        self.early_fields.sort_by_key(|one| one.fields.as_ref().is_some_and(|fields| fields.on_fields));
        Ok(())
    }

    /// What the scopes and devices of the main table are the second time, and the devices that macOS makes only
    /// then, because they are in such an area.
    fn areas(&mut self, certain: &Things) -> Result<(Vec<Area>, HashSet<PathId>), Bad> {
        let (mut areas, mut made, mut walk) = (Vec::new(), HashSet::new(), Walk::default());
        for one in std::mem::take(&mut self.openers) {
            let there = |id: &PathId| certain.get(id).filter(|thing| thing.is_there(one.at));
            let mut second = match walk.second(&areas, one.at) {
                _ if one.orphan => Some(one.scope),
                None => None,
                Some(scope) if one.looks && !one.name.segments.is_empty() => {
                    let found = self.names.find(scope, &one.name, |id| is_there(certain, id, one.at) || made.contains(&id));
                    // macOS stops there, but nobody has seen it yet.
                    self.unclear_fields |= found.is_none() || [Some(one.scope), found].iter().flatten().filter_map(there).any(|thing| thing.closed);
                    found
                }
                Some(scope) => match self.names.base(scope, &one.name) {
                    Some(base) => Some(self.names.path(base, &one.name)?),
                    None => None,
                },
            };
            if !one.looks && second != Some(one.scope) {
                // Something that can't have members has this name already. What is inside then belongs to
                // something further out. We don't follow that.
                if second.as_ref().and_then(there).is_some_and(|thing| !thing.has_members()) {
                    self.unclear_fields = true;
                    second = None;
                }
                made.extend(second);
            }
            areas.push(Area { inside: one.inside, first: one.scope, second });
        }
        Ok((areas, made))
    }

    fn thing(&self, node: &Node) -> Thing {
        let closed = match node.kind {
            Kind::Method { .. } | Kind::Region { .. } | Kind::Field { .. } | Kind::Alias | Kind::Mutex | Kind::Event => true,
            Kind::Name => matches!(node.value, Value::Package(_)),
            _ => false,
        };
        let late = matches!(node.kind, Kind::Field { .. }) && !self.is_loose_field(node);
        Thing { at: node.name_at, kind: node.kind.clone(), late, closed }
    }

    /// The numbers in areas that belong to something else the second time: macOS then makes them again there, and
    /// these ones stay empty. With a region ACPICA stops at once. Nobody has tried that with macOS.
    fn shifted(&mut self, areas: &[Area]) -> HashSet<PathId> {
        let (mut found, mut walk) = (HashSet::new(), Walk::default());
        // A name that says where it belongs is the same both times.
        let whole: HashSet<usize> = self.needs.iter().map(|one| one.node).collect();
        for (number, node) in self.nodes.iter().enumerate().filter(|(_, node)| node.table == 0 && !node.conditional) {
            let is_region = matches!(node.kind, Kind::Region { .. });
            if (!is_region && node.kind != Kind::Name) || whole.contains(&number) {
                continue;
            }
            let moves = |area: &Area| area.second.is_some_and(|second| second != area.first);
            if walk.area(areas, node.name_at).is_some_and(moves) {
                self.unclear_fields |= is_region;
                found.insert(node.path);
            }
        }
        found
    }

    /// macOS does not find what this scope means, because it is there only under a condition, but it finds
    /// something further out with the same name and goes on. Then nobody may be stopped because of it.
    pub fn loads_anyway(&self, scope: &Orphan) -> bool {
        let Some(outer) = scope.outer.filter(|_| scope.table == 0) else { return false };
        let certain = |id: PathId| id == ROOT || is_given(id) || self.here(id).is_some_and(|here| here.certain);
        let inside = |at: usize| (scope.at..scope.end).contains(&at);
        let main = || self.nodes.iter().filter(|node| node.table == 0 && !node.conditional);
        let objects = main().filter(|node| node.kind != Kind::Scope && inside(node.name_at));
        let moving: HashSet<PathId> = objects.map(|node| node.path).collect();
        // All of it gets into the outer one, together with what other such scopes hold. Nothing there may have the
        // same name, unless it is a field that comes to it: for that ACPICA only writes a message.
        let others = self.orphan_scopes.iter().filter(|other| other.outer == scope.outer && other.path != scope.path).map(|other| other.path);
        let there: HashSet<PathId> = others.chain([outer]).collect();
        let members = main().filter(|node| node.kind != Kind::Scope && self.parent(node.path).is_some_and(|at| there.contains(&at)));
        let taken: HashSet<Seg> = members.map(|node| self.last_name(node.path)).collect();
        let is_free = |id: &PathId| !taken.contains(&self.last_name(*id));
        let is_field = |id: &PathId| self.at(*id).all(|node| matches!(node.kind, Kind::Field { .. }));
        let fits = moving.iter().filter(|id| self.parent(**id) == Some(scope.path)).all(|id| is_free(id) || is_field(id));
        // Whoever looks for it in the place that was meant finds nothing.
        let alone = !main().any(|node| node.kind == Kind::Scope && !inside(node.name_at) && moving.contains(&node.path));
        let fields = self.field_lists.iter().all(|list| {
            let finds = |(name, need): (&NameString, &PathId)| {
                moving.contains(need) || (name.up == 0 && self.names.find(outer, name, certain).is_some())
            };
            if inside(list.at) { list.names.iter().zip(&list.needs).all(finds) } else { !list.needs.iter().any(|need| moving.contains(need)) }
        });
        let opens = self.first_object(outer).and_then(|first| self.nodes.get(first)).is_none_or(|node| !self.thing(node).closed);
        fits && alone && fields && opens
    }

    /// The fields that this list declares. The nodes are in the order of the tables.
    fn fields_in(&self, list: &FieldList) -> Vec<PathId> {
        let after = |at: usize| self.nodes.partition_point(|node| node.table == 0 && node.name_at < at);
        self.nodes.get(after(list.at)..after(list.end)).unwrap_or_default().iter().map(|node| node.path).collect()
    }

    pub fn bytes(&self, table: usize) -> &'t [u8] {
        self.tables.get(table).map_or(&[], |table| &table.bytes)
    }

    fn here(&self, path: PathId) -> Option<&Here> {
        self.by_path.get(path.0 as usize)
    }

    /// Everything at this path. The list can be very long, so nobody may go through it
    /// once for every node.
    pub fn at(&self, path: PathId) -> impl Iterator<Item = &Node> {
        let list = self.here(path).map_or(&[][..], |here| here.nodes.as_slice());
        list.iter().filter_map(|node| self.nodes.get(*node as usize))
    }

    /// How many objects have this path. Scopes do not count.
    pub fn objects(&self, path: PathId) -> usize {
        self.here(path).map_or(0, |here| here.objects as usize)
    }

    /// It stands in a list of fields of the main table, outside any condition.
    pub fn is_loose_field(&self, node: &Node) -> bool {
        let before = self.field_lists.partition_point(|list| list.at < node.name_at);
        node.table == 0 && before.checked_sub(1).and_then(|at| self.field_lists.get(at)).is_some_and(|list| node.name_at < list.end)
    }

    /// The place in `nodes` of the first object with this path.
    pub fn first_object(&self, path: PathId) -> Option<usize> {
        self.here(path)?.first_object.map(|node| node as usize)
    }

    /// There is a memory region with this path.
    fn is_region(&self, path: PathId) -> bool {
        self.here(path).is_some_and(|here| here.region)
    }

    /// There is a region of the embedded controller with this path.
    pub fn is_controller_region(&self, path: PathId) -> bool {
        self.here(path).is_some_and(|here| here.controller_region)
    }

    pub fn path_of(&self, id: PathId) -> Path {
        let mut names = Vec::new();
        let mut at = id;
        while let Some(parent) = self.names.parent(at) {
            names.push(self.names.entry(at).1);
            at = parent;
        }
        names.reverse();
        Path(names)
    }

    pub fn acpi_path(&self, id: PathId) -> Option<AcpiPath> {
        self.path_of(id).to_acpi()
    }

    pub fn last_name(&self, id: PathId) -> Seg {
        self.names.entry(id).1
    }

    pub fn parent(&self, id: PathId) -> Option<PathId> {
        self.names.parent(id)
    }

    /// The id of a path, if it occurs anywhere, even without an object.
    pub fn id(&self, path: &Path) -> Option<PathId> {
        path.0.iter().try_fold(ROOT, |at, seg| self.names.child(at, *seg))
    }

    pub fn child(&self, parent: PathId, name: &Seg) -> Option<PathId> {
        self.names.child(parent, *name)
    }

    /// Nothing in the tables was left out because we could not read it.
    pub fn is_whole(&self) -> bool {
        self.dark.is_empty()
    }

    /// Is there an object with this path? `Unknown` if an area that we could not read
    /// contains the name.
    pub fn exists(&self, path: &Path) -> Tri {
        let seen = path.0.is_empty()
            || self.is_predefined(path)
            || self.id(path).is_some_and(|id| self.objects(id) > 0);
        match path.0.last() {
            _ if seen => Tri::Yes,
            Some(last) if self.dark_names.contains(last) => Tri::Unknown,
            _ => Tri::No,
        }
    }

    pub fn is_predefined(&self, path: &Path) -> bool {
        matches!(&path.0[..], [name] if PREDEFINED.contains(&name))
    }

    /// The one device or processor with this path that certainly exists.
    pub fn fixed(&self, id: PathId) -> Option<&Node> {
        let here = self.here(id).filter(|here| here.objects == 1)?;
        let object = self.nodes.get(here.first_object? as usize)?;
        let fits = matches!(object.kind, Kind::Device | Kind::Processor { .. });
        (fits && !object.conditional).then_some(object)
    }

    /// All ids that `_HID` and `_CID` of a device give as constants.
    fn ids_of(&self, device: PathId) -> Vec<String> {
        let names = [b"_HID", b"_CID"].into_iter().filter_map(|name| self.child(device, name));
        let nodes = names.flat_map(|id| self.at(id));
        nodes.flat_map(|node| self.texts(node.table, &node.value)).collect()
    }

    fn texts(&self, table: usize, value: &Value) -> Vec<String> {
        let data = self.bytes(table);
        match value {
            Value::Int(number) => u32::try_from(*number).ok().and_then(eisa_text).into_iter().collect(),
            Value::Text(area) => plain_text(data, area).into_iter().collect(),
            Value::Package(area) => {
                let (mut found, mut at) = (Vec::new(), area.start);
                while let Some((item, next)) = constant(data, at, area.end) {
                    if !matches!(item, Value::Package(_)) {
                        found.extend(self.texts(table, &item));
                    }
                    at = next;
                }
                found
            }
            _ => Vec::new(),
        }
    }

    /// Every device with one of these ids, in table order. The same path comes once.
    pub fn devices_with(&self, ids: &[&str]) -> Vec<PathId> {
        let known = self.device_ids.get_or_init(|| {
            let all = self.device_paths().map(|path| (path, self.ids_of(path)));
            all.filter(|(_, own)| !own.is_empty()).collect()
        });
        let fits = |own: &[String]| own.iter().any(|id| ids.contains(&id.as_str()));
        known.iter().filter(|(_, own)| fits(own)).map(|(path, _)| *path).collect()
    }

    /// The paths of all devices, in table order. The same path comes once.
    pub fn device_paths(&self) -> impl Iterator<Item = PathId> + '_ {
        let mut seen = HashSet::new();
        let devices = self.nodes.iter().filter(|node| node.kind == Kind::Device).map(|node| node.path);
        devices.filter(move |path| seen.insert(*path))
    }

    /// An area that we could not read, or a method that makes up an id while it runs,
    /// mentions this id. Then "no such device" is not proven.
    pub fn may_mention(&self, id: &str) -> bool {
        let packed = eisa_id(id).map(u32::to_le_bytes);
        let methods = self.nodes.iter().filter(|node| {
            matches!(node.kind, Kind::Method { .. }) && [*b"_HID", *b"_CID"].contains(&self.last_name(node.path))
        });
        let methods = methods.map(|node| (node.table, &node.body));
        let areas = self.dark.iter().map(|(table, area)| (*table, area)).chain(methods);
        areas.filter_map(|(table, area)| self.bytes(table).get(area.clone())).any(|bytes| {
            bytes.windows(id.len().max(1)).any(|part| part == id.as_bytes())
                || packed.is_some_and(|packed| bytes.windows(4).any(|part| part == packed))
        })
    }

    /// For the evaluator: the end of a value, and the object that a name means.
    pub fn skip_term(&self, table: usize, at: usize, end: usize, scope: PathId) -> Result<usize, Bad> {
        self.terms(table).term(at, end, scope, 0, &mut Uses::default())
    }

    fn terms(&self, table: usize) -> Terms<'_> {
        Terms { table, data: self.bytes(table), names: &self.names, arguments: &self.arguments, method: true }
    }

    pub fn find(&self, scope: PathId, name: &NameString) -> Option<PathId> {
        self.names.find(scope, name, |id| id == ROOT || is_given(id) || self.at(id).next().is_some())
    }
}

/// A text without control characters.
fn plain_text(data: &[u8], area: &Range<usize>) -> Option<String> {
    let bytes = data.get(area.clone())?;
    let ok = bytes.iter().all(|b| b.is_ascii_graphic() || *b == b' ');
    if ok { String::from_utf8(bytes.to_vec()).ok() } else { None }
}

// --- small pieces ----------------------------------------------------------

fn byte(data: &[u8], at: usize, end: usize) -> Result<u8, Bad> {
    if at < end { data.get(at).copied().ok_or(Bad) } else { Err(Bad) }
}

/// Moves on by `count` bytes, inside the area.
fn step(at: usize, count: usize, end: usize) -> Result<usize, Bad> {
    at.checked_add(count).filter(|next| *next <= end).ok_or(Bad)
}

/// The number that a package length holds, and the place after it.
fn package_number(data: &[u8], at: usize, end: usize) -> Result<(usize, usize), Bad> {
    let first = usize::from(byte(data, at, end)?);
    let extra = first >> 6;
    let next = step(at, 1 + extra, end)?;
    if extra == 0 {
        return Ok((first, next));
    }
    let more = data.get(at + 1..next).ok_or(Bad)?;
    let high = more.iter().rev().fold(0, |sum, b| sum << 8 | usize::from(*b));
    Ok((high << 4 | first & 0x0f, next))
}

/// Start and end of the body of a block. `at` is the place of its length.
pub(crate) fn package(data: &[u8], at: usize, end: usize) -> Result<Range<usize>, Bad> {
    let (length, start) = package_number(data, at, end)?;
    let stop = step(at, length, end)?;
    if stop < start { Err(Bad) } else { Ok(start..stop) }
}

/// A name and the place after it. The empty name has no segments.
pub(crate) fn name_string(data: &[u8], at: usize, end: usize) -> Result<(NameString, usize), Bad> {
    let mut at = at;
    let absolute = byte(data, at, end)? == b'\\';
    let mut up = 0;
    if absolute {
        at += 1;
    }
    while !absolute && byte(data, at, end)? == b'^' {
        up += 1;
        at += 1;
    }
    let (count, first) = match byte(data, at, end)? {
        0x00 => (0, at + 1),
        0x2E => (2, at + 1),
        0x2F => (usize::from(byte(data, at + 1, end)?), at + 2),
        _ => (1, at),
    };
    let next = step(first, count * 4, end)?;
    let segments = data.get(first..next).ok_or(Bad)?.chunks_exact(4);
    if count > usize::from(MAX_NAMES) || !segments.clone().all(is_segment) {
        return Err(Bad);
    }
    let segments = segments.filter_map(|seg| seg.try_into().ok()).collect();
    Ok((NameString { absolute, up, segments, at: first }, next))
}

/// A number constant and the place after it.
fn number(data: &[u8], at: usize, end: usize) -> Option<(u64, usize)> {
    let op = byte(data, at, end).ok()?;
    let next = step(at, constant_size(op)?, end).ok()?;
    let number = data.get(at + 1..next)?.iter().rev().fold(0, |sum, b| sum << 8 | u64::from(*b));
    let number = match op {
        0x01 => 1,
        0xFF => u64::MAX,
        _ => number,
    };
    Some((number, next))
}

/// A constant and the place after it. `None` for everything else.
pub(crate) fn constant(data: &[u8], at: usize, end: usize) -> Option<(Value, usize)> {
    if let Some((value, next)) = number(data, at, end) {
        return Some((Value::Int(value), next));
    }
    match byte(data, at, end).ok()? {
        0x0D => {
            let length = data.get(at + 1..end)?.iter().position(|b| *b == 0)?;
            Some((Value::Text(at + 1..at + 1 + length), at + 2 + length))
        }
        0x11 => {
            let body = package(data, at + 1, end).ok()?;
            // Only a number, so that buffers inside buffers can't pile up on the stack.
            let (_, start) = number(data, body.start, body.end)?;
            Some((Value::Buffer(start..body.end), body.end))
        }
        0x12 => {
            let body = package(data, at + 1, end).ok()?;
            Some((Value::Package(step(body.start, 1, body.end).ok()?..body.end), body.end))
        }
        _ => None,
    }
}

// --- expressions -----------------------------------------------------------

/// Reads expressions. It finds their end and notes the names on the way.
struct Terms<'a> {
    table: usize,
    data: &'a [u8],
    names: &'a Names,
    arguments: &'a Arguments,
    method: bool,
}

impl Terms<'_> {
    /// Reads a name string and notes it.
    fn name(&self, at: usize, end: usize, uses: &mut Uses) -> Result<(NameString, usize), Bad> {
        let (name, next) = name_string(self.data, at, end)?;
        if uses.on && !name.segments.is_empty() {
            uses.names.push(NameUse { table: self.table, at: name.at, count: name.segments.len() });
        }
        Ok((name, next))
    }

    /// Notes `_OSI` where it is named but not asked.
    fn mention(&self, name: &NameString, uses: &mut Uses) {
        if uses.on && name.is(b"_OSI") {
            uses.osi.push(OsiUse { in_method: self.method, text: None });
        }
    }

    fn outside(&self, name: &NameString, found: PathId, uses: &mut Uses) {
        if uses.on && !self.method {
            uses.outside.push((self.table, name.at, found));
        }
    }

    /// Reads one value or expression and gives the place after it.
    fn term(&self, at: usize, end: usize, scope: PathId, depth: u8, uses: &mut Uses) -> Result<usize, Bad> {
        if depth >= MAX_DEPTH {
            return Err(Bad);
        }
        let op = byte(self.data, at, end)?;
        if let Some(size) = constant_size(op) {
            let next = step(at, size, end)?;
            if uses.on && size > 4 {
                uses.volatile.push((self.table, at + 1..next));
            }
            return Ok(next);
        }
        if starts_name(op) {
            return self.call(at, end, scope, depth, uses);
        }
        match op {
            0x0D => constant(self.data, at, end).map(|(_, next)| next).ok_or(Bad),
            0x11..=0x13 => {
                let body = package(self.data, at + 1, end)?;
                if uses.on && self.items(op, &body, scope, depth, uses).is_err() {
                    uses.dark.push((self.table, body.clone()));
                }
                Ok(body.end)
            }
            0x60..=0x6E => Ok(at + 1),
            _ => {
                let (op, first) = if op == 0x5B {
                    (0x5B00 | u16::from(byte(self.data, at + 1, end)?), at + 2)
                } else {
                    (u16::from(op), at + 1)
                };
                self.operands(operands(op).ok_or(Bad)?, first, end, scope, depth, uses)
            }
        }
    }

    fn operands(
        &self,
        list: &[Arg],
        first: usize,
        end: usize,
        scope: PathId,
        depth: u8,
        uses: &mut Uses,
    ) -> Result<usize, Bad> {
        list.iter().try_fold(first, |at, arg| match arg {
            Arg::Term => self.term(at, end, scope, depth + 1, uses),
            Arg::Place => self.place(at, end, scope, depth + 1, uses),
            Arg::Name => {
                let (name, next) = self.name(at, end, uses)?;
                self.mention(&name, uses);
                Ok(next)
            }
            Arg::Raw(size) => step(at, usize::from(*size), end),
        })
    }

    /// Something to store to. A name here is not called.
    fn place(&self, at: usize, end: usize, scope: PathId, depth: u8, uses: &mut Uses) -> Result<usize, Bad> {
        let op = byte(self.data, at, end)?;
        let second = byte(self.data, at + 1, end);
        match (op, second) {
            // No place: the result is dropped.
            (0x00, _) => Ok(at + 1),
            (0x5B, Ok(0x31)) => Ok(at + 2),
            (0x60..=0x6E | 0x71 | 0x83 | 0x88, _) | (0x5B, Ok(0x12)) => self.term(at, end, scope, depth, uses),
            _ if starts_name(op) => {
                let (name, next) = self.name(at, end, uses)?;
                self.mention(&name, uses);
                if uses.on {
                    match self.names.find(scope, &name, |id| self.arguments.knows(id)) {
                        Some(found) => self.outside(&name, found, uses),
                        None => drop(uses.unresolved.insert(self.table)),
                    }
                }
                Ok(next)
            }
            _ => Err(Bad),
        }
    }

    /// A variable, or a call with its arguments.
    fn call(&self, at: usize, end: usize, scope: PathId, depth: u8, uses: &mut Uses) -> Result<usize, Bad> {
        let (name, next) = self.name(at, end, uses)?;
        let known = |id| self.arguments.knows(id);
        let found = self.names.find(scope, &name, known).ok_or(Bad)?;
        self.outside(&name, found, uses);
        let count = self.arguments.of(found).ok_or(Bad)?;
        if uses.on && name.is(b"_OSI") {
            let text = match constant(self.data, next, end) {
                Some((Value::Text(area), _)) => plain_text(self.data, &area),
                _ => None,
            };
            uses.osi.push(OsiUse { in_method: self.method, text });
        }
        (0..count).try_fold(next, |at, _| self.term(at, end, scope, depth + 1, uses))
    }

    /// The items of a package. A name in it is a link, not a call. A buffer has a size
    /// and then only bytes.
    fn items(&self, op: u8, body: &Range<usize>, scope: PathId, depth: u8, uses: &mut Uses) -> Result<(), Bad> {
        let mut at = match op {
            0x12 => step(body.start, 1, body.end)?,
            _ => self.term(body.start, body.end, scope, depth + 1, uses)?,
        };
        while at < body.end && op != 0x11 {
            at = if starts_name(byte(self.data, at, body.end)?) {
                let (name, next) = self.name(at, body.end, uses)?;
                self.mention(&name, uses);
                next
            } else {
                self.term(at, body.end, scope, depth + 1, uses)?
            };
        }
        Ok(())
    }
}

// --- declarations ----------------------------------------------------------

/// Where the reader is.
#[derive(Clone, Copy)]
struct Place {
    scope: PathId,
    depth: u8,
    conditional: bool,
    method: bool,
}

struct Reader<'n, 't> {
    ns: &'n mut Namespace<'t>,
    table: usize,
    data: &'t [u8],
}

impl Reader<'_, '_> {
    fn mark_dark(&mut self, area: Range<usize>, place: Place) {
        let list = if place.method { &mut self.ns.uses.dark } else { &mut self.ns.dark };
        list.push((self.table, area));
    }

    /// Reads a list of statements up to `end`. What cannot be read makes the rest dark.
    fn list(&mut self, start: usize, end: usize, place: Place) {
        let mut at = start;
        while at < end {
            if self.ns.stop.now() {
                return;
            }
            match self.statement(at, end, place) {
                Ok(next) if next > at => at = next,
                _ => return self.mark_dark(at..end, place),
            }
        }
    }

    /// A block with a length. If its head cannot be read, only this block is dark.
    fn block(
        &mut self,
        length_at: usize,
        end: usize,
        place: Place,
        read: impl FnOnce(&mut Self, Range<usize>, Place) -> Result<(), Bad>,
    ) -> Result<usize, Bad> {
        let body = package(self.data, length_at, end)?;
        let inner = Place { depth: place.depth + 1, ..place };
        if inner.depth >= MAX_DEPTH || read(self, body.clone(), inner).is_err() {
            self.mark_dark(body.clone(), place);
        }
        Ok(body.end)
    }

    fn name(&mut self, at: usize, end: usize) -> Result<(NameString, usize), Bad> {
        let (name, next) = name_string(self.data, at, end)?;
        if self.ns.uses.on && !name.segments.is_empty() {
            let one = NameUse { table: self.table, at: name.at, count: name.segments.len() };
            self.ns.uses.names.push(one);
        }
        Ok((name, next))
    }

    fn term(&mut self, at: usize, end: usize, place: Place) -> Result<usize, Bad> {
        let terms = Terms {
            table: self.table,
            data: self.data,
            names: &self.ns.names,
            arguments: &self.ns.arguments,
            method: place.method,
        };
        terms.term(at, end, place.scope, place.depth, &mut self.ns.uses)
    }

    /// The path that a declaration makes, whether or not something is there already.
    fn declared_path(&mut self, name: &NameString, place: Place) -> Result<PathId, Bad> {
        let base = self.ns.names.base(place.scope, name).ok_or(Bad)?;
        self.ns.names.path(base, name)
    }

    fn declare(
        &mut self,
        kind: Kind,
        name: &NameString,
        body: Range<usize>,
        value: Value,
        place: Place,
    ) -> Result<PathId, Bad> {
        if name.segments.is_empty() {
            return Err(Bad);
        }
        let path = self.declared_path(name, place)?;
        self.add_node(kind, path, name.last_at(), body, value, place)?;
        if name.absolute || name.up > 0 || name.segments.len() > 1 {
            self.needs(self.ns.names.parent(path), place);
        }
        Ok(path)
    }

    fn add_node(
        &mut self,
        kind: Kind,
        path: PathId,
        name_at: usize,
        body: Range<usize>,
        value: Value,
        place: Place,
    ) -> Result<(), Bad> {
        match kind {
            // An alias takes what its target takes.
            Kind::Scope | Kind::Alias => {}
            Kind::Method { arguments } => self.ns.arguments.set(path, Count::Sure(arguments)),
            _ => self.ns.arguments.set(path, Count::Sure(0)),
        }
        // Names that a method makes while it runs are not part of the tables.
        if place.method {
            return Ok(());
        }
        if self.ns.nodes.len() >= MAX_NODES {
            return Err(Bad);
        }
        let node = self.ns.nodes.len() as u32;
        let slot = path.0 as usize;
        if self.ns.by_path.len() <= slot {
            self.ns.by_path.resize(self.ns.names.entries.len().max(slot + 1), Here::default());
        }
        if let Some(here) = self.ns.by_path.get_mut(slot) {
            here.nodes.push(node);
            if kind != Kind::Scope {
                here.objects += 1;
                here.first_object.get_or_insert(node);
                here.certain |= !place.conditional;
            }
            here.region |= matches!(kind, Kind::Region { .. });
            here.controller_region |= kind == (Kind::Region { space: 3 });
        }
        let conditional = place.conditional;
        self.ns.nodes.push(Node { kind, path, table: self.table, name_at, body, conditional, value });
        Ok(())
    }

    /// Notes what the last node needs.
    fn needs(&mut self, target: Option<PathId>, place: Place) {
        if let Some((target, node)) = target.filter(|_| !place.method).zip(self.ns.nodes.len().checked_sub(1)) {
            self.ns.needs.push(Needs { node, scope: place.scope, target });
        }
    }

    fn statement(&mut self, at: usize, end: usize, place: Place) -> Result<usize, Bad> {
        let op = byte(self.data, at, end)?;
        match op {
            0x06 => {
                // Alias: the name it stands for, then the new name.
                let (target, next) = self.name(at + 1, end)?;
                if self.ns.uses.on && target.is(b"_OSI") {
                    self.ns.uses.osi.push(OsiUse { in_method: place.method, text: None });
                }
                let (name, next) = self.name(next, end)?;
                let found = self.ns.names.find(place.scope, &target, |id| self.ns.arguments.knows(id));
                let count = found.and_then(|id| self.ns.arguments.counts.get(&id).copied());
                let path = self.declare(Kind::Alias, &name, next..next, Value::None, place)?;
                if let Some(count) = count {
                    self.ns.arguments.set(path, count);
                }
                self.needs(found, place);
                if self.table == 0 && !place.conditional && !place.method {
                    self.ns.second_names.push((at, path, place.scope, target));
                }
                Ok(next)
            }
            0x08 => {
                let (name, start) = self.name(at + 1, end)?;
                let next = self.term(start, end, place)?;
                let value = constant(self.data, start, next).map_or(Value::Other, |(value, _)| value);
                self.declare(Kind::Name, &name, start..next, value, place)?;
                Ok(next)
            }
            0x10 => self.block(at + 1, end, place, |reader, body, place| reader.scope(at, body, end, place)),
            0x14 => self.block(at + 1, end, place, |reader, body, place| {
                let (name, next) = reader.name(body.start, body.end)?;
                let arguments = byte(reader.data, next, body.end)? & 7;
                let code = next + 1..body.end;
                let scope = reader.declare(Kind::Method { arguments }, &name, code.clone(), Value::None, place)?;
                if reader.ns.uses.on {
                    reader.list(code.start, code.end, Place { scope, method: true, ..place });
                }
                Ok(())
            }),
            0x15 => {
                // External: something in another table. It only tells the argument count.
                let (name, next) = self.name(at + 1, end)?;
                let kind = byte(self.data, next, end)?;
                let count = byte(self.data, next + 1, end)? & 7;
                let path = self.declared_path(&name, place)?;
                self.ns.arguments.set(path, Count::Hint(if kind == 8 { count } else { 0 }));
                Ok(next + 2)
            }
            // If and While have a condition, Else has none.
            0xA0..=0xA2 => self.block(at + 1, end, place, |reader, body, place| {
                if op == 0xA0 && reader.data.get(body.start..body.end).is_some_and(|inside| inside.starts_with(&NEVER)) {
                    reader.ns.dead.push((reader.table, body.clone()));
                    return Ok(());
                }
                let start = if op == 0xA1 { body.start } else { reader.term(body.start, body.end, place)? };
                reader.note_block(op, at, start..body.end, end, place);
                reader.list(start, body.end, Place { conditional: true, ..place });
                Ok(())
            }),
            // CreateDWordField and its relatives.
            0x8A..=0x8D | 0x8F => self.buffer_field(at + 1, 2, end, place),
            0x5B => self.long_statement(byte(self.data, at + 1, end)?, at, end, place),
            0xA3 => Ok(at + 1),
            _ => self.action(at, end, place),
        }
    }

    fn long_statement(&mut self, op: u8, at: usize, end: usize, place: Place) -> Result<usize, Bad> {
        let first = at + 2;
        match op {
            0x01 | 0x02 => {
                let (name, next) = self.name(first, end)?;
                let (kind, extra) = if op == 1 { (Kind::Mutex, 1) } else { (Kind::Event, 0) };
                self.declare(kind, &name, next..next, Value::None, place)?;
                step(next, extra, end)
            }
            0x13 => self.buffer_field(first, 3, end, place),
            // OperationRegion, DataTableRegion
            0x80 | 0x88 => {
                let (name, mut next) = self.name(first, end)?;
                let space = if op == 0x80 { byte(self.data, next, end)? } else { 0 };
                next += usize::from(op == 0x80);
                let values = next;
                for _ in 0..if op == 0x80 { 2 } else { 3 } {
                    next = self.term(next, end, place)?;
                }
                if self.ns.uses.on {
                    self.ns.uses.volatile.push((self.table, values..next));
                }
                self.declare(Kind::Region { space }, &name, values..next, Value::None, place)?;
                Ok(next)
            }
            FIELD | INDEX_FIELD | BANK_FIELD => self.block(first, end, place, |reader, body, place| reader.fields(op, at, body, place)),
            // Device, Processor, PowerResource, ThermalZone
            0x82..=0x85 => self.block(first, end, place, |reader, body, place| {
                let (name, next) = reader.name(body.start, body.end)?;
                let (kind, extra) = match op {
                    0x82 => (Kind::Device, 0),
                    0x83 => (Kind::Processor { id: byte(reader.data, next, body.end)? }, 6),
                    0x84 => (Kind::PowerResource, 3),
                    _ => (Kind::ThermalZone, 0),
                };
                let members = step(next, extra, body.end)?..body.end;
                let scope = reader.declare(kind, &name, members.clone(), Value::None, place)?;
                reader.opener(Opener { at, inside: members.clone(), name, scope, looks: false, orphan: false }, place);
                reader.list(members.start, members.end, Place { scope, ..place });
                Ok(())
            }),
            _ => self.action(at, end, place),
        }
    }

    fn note_block(&mut self, op: u8, at: usize, inside: Range<usize>, limit: usize, place: Place) {
        if !place.method {
            let block = Block { table: self.table, op, at, start: inside.start, end: inside.end, limit, scope: place.scope };
            self.ns.blocks.push(block);
        }
    }

    fn opener(&mut self, one: Opener, place: Place) {
        if self.table == 0 && !place.conditional && !place.method {
            self.ns.openers.push(one);
        }
    }

    fn action(&mut self, at: usize, end: usize, place: Place) -> Result<usize, Bad> {
        if !place.method {
            self.ns.actions.push((self.table, at));
        }
        self.term(at, end, place)
    }

    fn buffer_field(&mut self, first: usize, values: u8, end: usize, place: Place) -> Result<usize, Bad> {
        let at = (0..values).try_fold(first, |at, _| self.term(at, end, place))?;
        let (name, next) = self.name(at, end)?;
        self.declare(Kind::Field { bits: 0, region: Some(ROOT) }, &name, next..next, Value::None, place)?;
        Ok(next)
    }

    fn scope(&mut self, at: usize, body: Range<usize>, limit: usize, place: Place) -> Result<(), Bad> {
        let (name, next) = self.name(body.start, body.end)?;
        self.note_block(0x10, at, next..body.end, limit, place);
        let ns = &*self.ns;
        // Only what came before counts: tables are loaded from top to bottom.
        let certain = |id: PathId| id == ROOT || ns.here(id).is_some_and(|here| here.certain);
        let predefined = is_given;
        let any = |id: PathId| predefined(id) || ns.at(id).next().is_some();
        let base = ns.names.base(place.scope, &name).ok_or(Bad)?;
        let found = if name.segments.is_empty() { Some(base) } else { ns.names.find(place.scope, &name, any) };
        let orphan = !found.is_some_and(|id| certain(id) || predefined(id));
        let outer = ns.names.find(place.scope, &name, |id| certain(id) || predefined(id));
        let target = match found {
            Some(id) => id,
            None => self.declared_path(&name, place)?,
        };
        if orphan && !place.conditional && !place.method {
            let orphan = Orphan { table: self.table, path: target, at, end: body.end, absolute: name.absolute, fields: None, outer };
            self.ns.orphan_scopes.push(orphan);
        }
        if target != ROOT {
            self.add_node(Kind::Scope, target, name.last_at(), next..body.end, Value::None, place)?;
        }
        self.opener(Opener { at, inside: next..body.end, name, scope: target, looks: true, orphan }, place);
        self.list(next, body.end, Place { scope: target, ..place });
        Ok(())
    }

    /// The members of a Field, IndexField or BankField.
    fn fields(&mut self, op: u8, block: usize, body: Range<usize>, place: Place) -> Result<(), Bad> {
        let (first, mut at) = self.name(body.start, body.end)?;
        // The data of an index field, or the bank.
        let mut second = None;
        if op != FIELD {
            let (name, next) = self.name(at, body.end)?;
            (second, at) = (Some(name), next);
        }
        if self.table == 0 && !place.conditional && !place.method {
            let names = std::iter::once(&first).chain(&second).cloned().collect();
            self.ns.field_lists.push(FieldList { op, at: block, end: body.end, scope: place.scope, names, needs: Vec::new(), stuck: false });
        }
        let find = |name: &NameString| self.ns.names.find(place.scope, name, |id| self.ns.arguments.knows(id));
        // An index field has no region of its own.
        let region = if op == INDEX_FIELD { Some(ROOT) } else { self.ns.names.find(place.scope, &first, |id| self.ns.is_region(id)) };
        // Also if it comes only later.
        let needed = [region.filter(|_| op != INDEX_FIELD).or_else(|| find(&first)), second.as_ref().and_then(find)];
        if op == BANK_FIELD {
            at = self.term(at, body.end, place)?;
        }
        at = step(at, 1, body.end)?;
        while at < body.end {
            at = match byte(self.data, at, body.end)? {
                0x00 => package_number(self.data, at + 1, body.end)?.1,
                0x01 => step(at, 3, body.end)?,
                0x02 if byte(self.data, at + 1, body.end)? == 0x11 => package(self.data, at + 2, body.end)?.end,
                0x02 => self.name(at + 1, body.end)?.1,
                0x03 => step(at, 4, body.end)?,
                _ => {
                    let letters = self.data.get(at..step(at, 4, body.end)?).ok_or(Bad)?;
                    if !is_segment(letters) {
                        return Err(Bad);
                    }
                    let segments = letters.try_into().ok().into_iter().collect();
                    let name = NameString { absolute: false, up: 0, segments, at };
                    if self.ns.uses.on {
                        self.ns.uses.names.push(NameUse { table: self.table, at, count: 1 });
                    }
                    let (bits, next) = package_number(self.data, at + 4, body.end)?;
                    let bits = u32::try_from(bits).unwrap_or(u32::MAX);
                    self.declare(Kind::Field { bits, region }, &name, next..next, Value::None, place)?;
                    needed.into_iter().for_each(|target| self.needs(target, place));
                    next
                }
            };
        }
        Ok(())
    }
}

/// Table and place of every name segment that we have read, in method code as well.
pub(crate) fn segment_places(ns: &Namespace) -> HashSet<(usize, usize)> {
    let uses = ns.uses.names.iter();
    uses.flat_map(|one| (0..one.count).map(|n| (one.table, one.at + n * 4))).collect()
}
