//! Fields of the main table that macOS reads before their region or their other fields are there. Seen on
//! 2026-12-27 with macOS 15 in a virtual PC: it stops while it reads the main table, before anything else.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_types::*;

use super::decoder::{decode, Decoded, Item, NameString, Names, Unit, What};
use super::fixtures::*;
use crate::aml::reader::read;
use crate::aml::writer::*;
use crate::aml::{Seg, Stop};
use crate::rules::firmware::faults;
use crate::simulate::apply;
use crate::table::{RawTable, Table};
use AcpiOutcome::*;

const RULE: &str = "06.R3";

// --- the pieces ----------------------------------------------------------------

fn place(own: &[u8]) -> Vec<u8> {
    join([vec![0x5B, 0x80], own.to_vec(), vec![0], int(0x1000), int(0x20)])
}

/// A list of fields: its kind, the names that it needs, and fields of 8 bits.
fn list(kind: u8, needs: &[&[u8]], fields: &[Seg]) -> Vec<u8> {
    let bank: &[u8] = if kind == 0x87 { &[1, 1] } else { &[1] };
    let fields = fields.iter().flat_map(|own| [&own[..], &[8]].concat()).collect();
    let body = join([needs.concat(), bank.to_vec(), fields]);
    join([vec![0x5B, kind], package_length(body.len()), body])
}

fn field(region: &[u8], fields: &[Seg]) -> Vec<u8> {
    list(0x81, &[region], fields)
}

fn index(first: &[u8], second: &[u8], own: Seg) -> Vec<u8> {
    list(0x86, &[first, second], &[own])
}

fn bank(region: &[u8], number: &[u8], own: Seg) -> Vec<u8> {
    list(0x87, &[region, number], &[own])
}

fn does() -> Vec<u8> {
    vec![0x70, 0x01, 0x5B, 0x31]
}

/// A condition that can't be taken away, because it does something as well.
fn busy(body: Vec<u8>) -> Vec<u8> {
    when(int(1), join([body, does()]))
}

fn asks(path: &str, inside: Vec<u8>) -> Vec<u8> {
    when(join([vec![0x5B, 0x12], crate::aml::writer::path(&p(path)), vec![0]]), inside)
}

fn at_root(inside: Vec<u8>) -> Vec<u8> {
    scope(&p("\\"), inside)
}

/// The plan for this main table, how the table is after it, and our own table with what has moved.
fn repaired(main: Vec<u8>) -> (AcpiPlan, Vec<u8>, Option<Vec<u8>>) {
    let pc = TestPc::desktop(CpuCodename::Haswell, join([main, pci0([lpcb([clock()])])]));
    let plan = pc.plan();
    let mut tables = super::compare::loaded(&pc.tables);
    plan.patches.iter().for_each(|patch| apply(patch, &mut tables));
    let own = plan.tables.iter().find(|table| table.file_name.as_str() == "SSDT-SCOPES.aml");
    (plan.clone(), tables[0].bytes[36..].to_vec(), own.map(|own| own.bytes[36..].to_vec()))
}

/// How many mistakes the reader sees in this main table.
fn count(main: Vec<u8>, others: &[Vec<u8>]) -> usize {
    let raw = std::iter::once(dsdt(main)).chain(others.iter().map(|body| ssdt("OTHER", body.clone())));
    let tables = super::compare::loaded(&raw.collect::<Vec<RawTable>>());
    faults(&read(&tables, &Stop::never()).unwrap()).count()
}

// --- what is a mistake -------------------------------------------------------------

#[test]
fn only_what_stops_macos_is_a_mistake() {
    let (area, bits) = (|| place(b"AREA"), || field(b"AREA", &[*b"BITS"]));
    let device = |inside| device(*b"DEV0", inside);
    let two = || field(b"AREA", &[*b"INDX", *b"DATA"]);
    let good = [
        join([area(), bits()]),
        // macOS knows all names of the table before it looks at the first field.
        join([bits(), area()]),
        join([device(bits()), area()]),
        // The one nearby is there only sometimes, but there is another one further up.
        join([area(), device(join([when(int(1), area()), bits()]))]),
        // Both under the same condition, or in a method.
        when(int(0), join([area(), bits()])),
        when(int(1), bits()),
        method(*b"RUNS", 0, bits()),
        join([area(), two(), index(b"INDX", b"DATA", *b"IND0"), bank(b"AREA", b"INDX", *b"BNK0")]),
        // The number of the bank may come later, unlike the two fields of an index.
        join([area(), bank(b"AREA", b"INDX", *b"BNK0"), two()]),
        // One there anyway, and one under a condition as well.
        join([when(int(1), area()), area(), bits()]),
    ];
    for main in good {
        assert_eq!(count(main.clone(), &[]), 0, "{main:02X?}");
        let (plan, after, _) = repaired(main.clone());
        assert_eq!((outcome(&plan, RULE), plan.patches.len()), (NotNeeded, 0));
        assert!(after.starts_with(&main));
    }
    // It makes no difference whether the condition is true.
    let bad = [
        join([when(int(1), area()), bits()]),
        join([when(int(0), area()), bits()]),
        join([when(int(1), area()), otherwise(area()), bits()]),
        join([when(int(1), device(area())), field(b"\\.DEV0AREA", &[*b"BITS"])]),
        // A name of two parts is not looked for further up, and neither is one that says where.
        join([area(), device(Vec::new()), field(b"\\.DEV0AREA", &[*b"BITS"])]),
        bits(),
        field(b"AREA", &[]),
        join([area(), index(b"INDX", b"DATA", *b"IND0"), two()]),
        join([area(), when(int(1), two()), index(b"INDX", b"DATA", *b"IND0")]),
        join([area(), when(int(1), two()), bank(b"AREA", b"INDX", *b"BNK0")]),
        join([when(int(1), area()), when(int(1), two()), bank(b"AREA", b"INDX", *b"BNK0")]),
    ];
    for main in bad {
        assert_eq!(count(main.clone(), &[]), 1, "{main:02X?}");
    }
    // The main table is the first one, so another one can't help. A mistake in that one only loses that one.
    assert_eq!(count(bits(), &[area()]), 1);
    assert_eq!(count(join([when(int(1), area())]), &[bits()]), 0);
}

// --- the repair ----------------------------------------------------------------------

#[test]
fn a_condition_that_only_declares_a_region_is_opened() {
    let maybe = when(int(1), place(b"AREA"));
    let (plan, after, own) = repaired(join([maybe.clone(), field(b"AREA", &[*b"BITS"])]));
    assert_eq!((outcome(&plan, RULE), plan.is_blocked(), plan.patches.len(), own), (Generated, false, 1, None), "{:?}", plan.results);
    assert_eq!(result(&plan, RULE).evidence, Evidence::Uncertain);
    assert!(after.starts_with(&join([vec![0xA3; 3], maybe[3..].to_vec(), field(b"AREA", &[*b"BITS"])])));
}

/// The run `region-if` in the virtual PC.
#[test]
fn a_field_moves_if_its_region_has_a_condition() {
    let bits = field(b"AREA", &[*b"BIT4"]);
    let gap = name(*b"ZZZZ", int(1));
    let (plan, after, own) = repaired(join([busy(place(b"AREA")), gap.clone(), bits.clone()]));
    assert_eq!((outcome(&plan, RULE), plan.is_blocked(), plan.patches.len()), (Generated, false, 1), "{:?}", plan.results);
    assert!(plan.patches[0].comment == "Field on \\AREA is read later");
    assert!(after.starts_with(&join([busy(place(b"AREA")), gap.clone(), vec![0xA3; bits.len()]])));
    assert_eq!(own, Some(join([asks("\\AREA", at_root(bits.clone())), vec![0xA3]])));
    // With an `Else`, opening would bring something that is never there.
    let both = join([when(int(1), place(b"AREA")), otherwise(name(*b"ELSE", int(1)))]);
    let (plan, after, own) = repaired(join([both.clone(), bits.clone()]));
    assert!(!plan.is_blocked() && after.starts_with(&both));
    assert_eq!(own, Some(join([asks("\\AREA", at_root(bits.clone())), vec![0xA3]])));
    // Right at the start of a scope whose name has no letters.
    let inside = |list: Vec<u8>| device(*b"DEV0", [&[0x10, list.len() as u8 + 3, b'^', 0][..], &list].concat());
    let (plan, after, own) = repaired(join([busy(place(b"AREA")), gap.clone(), inside(bits.clone())]));
    assert!(!plan.is_blocked() && after.starts_with(&join([busy(place(b"AREA")), gap.clone(), inside(vec![0xA3; bits.len()])])), "{:?}", plan.results);
    assert_eq!(own, Some(join([asks("\\AREA", at_root(bits.clone())), vec![0xA3]])));
    // In a device its names stay in that device.
    let (plan, _, own) = repaired(join([busy(place(b"AREA")), gap, device(*b"DEV0", bits.clone())]));
    assert!(!plan.is_blocked());
    assert_eq!(own, Some(join([asks("\\AREA", scope(&p("\\DEV0"), bits)), vec![0xA3]])));
}

#[test]
fn what_is_made_of_other_fields_moves_with_them_and_behind_them() {
    let (first, second) = (index(b"INDX", b"DATA", *b"IND0"), bank(b"AREA", b"IND0", *b"BNK0"));
    let base = field(b"AREA", &[*b"INDX", *b"DATA"]);
    let both = |a: &str, b: &str, inside: &Vec<u8>| join([asks(a, asks(b, at_root(inside.clone()))), vec![0xA3]]);
    let wanted = join([
        join([asks("\\AREA", at_root(base.clone())), vec![0xA3]]),
        both("\\INDX", "\\DATA", &first),
        both("\\AREA", "\\IND0", &second),
    ]);
    // The number of a bank may stand behind it in the main table, but not in ours.
    for lists in [[&base, &first, &second], [&base, &second, &first], [&second, &base, &first]] {
        let lists = join(lists.into_iter().cloned());
        let (plan, after, own) = repaired(join([busy(place(b"AREA")), lists.clone()]));
        assert_eq!((outcome(&plan, RULE), plan.is_blocked(), plan.patches.len()), (Generated, false, 3), "{:?}", plan.results);
        assert!(after.starts_with(&join([busy(place(b"AREA")), vec![0xA3; lists.len()]])));
        assert_eq!(own.as_ref(), Some(&wanted));
    }
}

/// The runs `index-after` and `fields-after`: no condition at all, only the wrong order.
#[test]
fn an_index_field_before_its_fields_moves_behind_them() {
    let first = index(b"INDX", b"DATA", *b"IND0");
    let rest = join([place(b"AREA"), field(b"AREA", &[*b"INDX", *b"DATA"])]);
    let (plan, after, own) = repaired(join([first.clone(), rest.clone()]));
    assert_eq!((outcome(&plan, RULE), plan.is_blocked(), plan.patches.len()), (Generated, false, 1), "{:?}", plan.results);
    assert!(after.starts_with(&join([vec![0xA3; first.len()], rest])));
    assert_eq!(own, Some(join([asks("\\INDX", asks("\\DATA", at_root(first))), vec![0xA3]])));
}

/// A scope moves, and with it the region for fields that stand somewhere else.
#[test]
fn fields_follow_a_scope_that_moves() {
    let there = busy(scope(&p("\\_SB"), device(*b"DEV0", Vec::new())));
    let inside = scope(&p("\\_SB.DEV0"), join([place(b"AREA"), method(*b"RUNS", 0, Vec::new())]));
    let bits = field(b"\\/\x03_SB_DEV0AREA", &[*b"BITS"]);
    for main in [[there.clone(), name(*b"ZZZZ", int(1)), inside.clone(), bits.clone()], [there, bits.clone(), name(*b"ZZZZ", int(1)), inside]] {
        let (plan, _, own) = repaired(join(main));
        assert_eq!((outcome(&plan, RULE), plan.is_blocked(), plan.patches.len()), (Generated, false, 2), "{:?}", plan.results);
        // Always behind the scope, because our table is read from top to bottom.
        assert!(own.unwrap().ends_with(&join([asks("\\_SB.DEV0.AREA", at_root(bits.clone())), vec![0xA3]])));
    }
}

#[test]
fn fields_of_something_that_is_nowhere_are_switched_off() {
    let bits = field(b"AREA", &[*b"BITS"]);
    let (plan, after, own) = repaired(bits.clone());
    assert_eq!((outcome(&plan, RULE), plan.is_blocked(), plan.patches.len(), own), (Generated, false, 1, None), "{:?}", plan.results);
    assert!(after.starts_with(&vec![0xA3; bits.len()]));
}

/// macOS runs the conditions of the main table before it reads ours. Whatever needs the fields there would fail.
#[test]
fn fields_that_are_needed_at_once_stop_the_build() {
    let start = || join([busy(place(b"AREA")), field(b"AREA", &[*b"BITS"])]);
    let used = [
        when(equal(b"BITS", int(1)), device(*b"DEV1", Vec::new())),
        name(*b"SIZE", vec![0x11, 5, b'B', b'I', b'T', b'S']),
        [&b"\x06BITSNEXT"[..]].concat(),
        when(int(1), index(b"BITS", b"BITS", *b"IND0")),
    ];
    for used in used {
        let (plan, ..) = repaired(join([start(), used]));
        assert_eq!((outcome(&plan, RULE), notice(&plan, RULE)), (Blocked, Some("acpi.firmwareFault")), "{:?}", plan.results);
        assert_eq!(result(&plan, RULE).notice.as_ref().unwrap().args["place"], "\\AREA");
        assert!(plan.patches.is_empty() && plan.tables.is_empty());
    }
    // A method runs much later.
    let (plan, ..) = repaired(join([start(), method(*b"RUNS", 0, give(b"BITS".to_vec()))]));
    assert_eq!((outcome(&plan, RULE), plan.is_blocked()), (Generated, false));
    // If the condition can be opened, the fields are there in time.
    let (plan, ..) = repaired(join([when(int(1), place(b"AREA")), field(b"AREA", &[*b"BITS"]), when(equal(b"BITS", int(1)), name(*b"DEV1", int(1)))]));
    assert_eq!((outcome(&plan, RULE), plan.is_blocked(), plan.patches.len()), (Generated, false, 1));
}

/// One region in the device and one further out, both only sometimes. The fields must not end up on the wrong one.
#[test]
fn fields_with_a_choice_of_regions_stop_the_build() {
    let near = |test| device(*b"DEV0", join([when(int(test), place(b"AREA")), field(b"AREA", &[*b"BITS"])]));
    for test in [0, 1] {
        let (plan, ..) = repaired(join([when(int(1), place(b"AREA")), near(test)]));
        assert_eq!((outcome(&plan, RULE), notice(&plan, RULE)), (Blocked, Some("acpi.firmwareFault")), "{:?}", plan.results);
        assert_eq!(result(&plan, RULE).notice.as_ref().unwrap().args["place"], "\\DEV0.AREA");
        // If the outer one is always there, macOS takes that one, and nothing has to change.
        assert_eq!(outcome(&repaired(join([place(b"AREA"), near(test)])).0, RULE), NotNeeded);
    }
}

/// Nobody is stopped because of something that we could not read.
#[test]
fn a_region_that_we_perhaps_did_not_see_only_warns() {
    let dark = device(*b"DARK", join([b"NOPE".to_vec(), place(b"AREA")]));
    let (plan, after, _) = repaired(join([dark.clone(), field(b"\\.DARKAREA", &[*b"BITS"])]));
    assert_eq!((outcome(&plan, RULE), notice(&plan, RULE)), (SkippedOptional, Some("acpi.fieldsNotCertain")), "{:?}", plan.results);
    assert!(!plan.is_blocked() && after.starts_with(&dark));
    // The same if the fields themselves can't be read.
    let odd = join([vec![0x5B, 0x81, 12], b"AREA\x01BAD\x07\x08\x08".to_vec()]);
    let (plan, ..) = repaired(join([busy(place(b"AREA")), odd]));
    assert_eq!((outcome(&plan, RULE), notice(&plan, RULE), plan.is_blocked()), (SkippedOptional, Some("acpi.fieldsNotCertain"), false));
}

/// An empty place that macOS makes for a longer name is in the way of the real device. So a condition stays
/// if such a name would get out of it, or if the device would.
#[test]
fn opening_a_condition_takes_no_device_away() {
    let second = when(int(1), join([place(b"AREA"), b"\x06\\.DEV0OLD_NEXT".to_vec()]));
    let first = busy(device(*b"DEV0", name(*b"OLD_", int(1))));
    let (plan, after, own) = repaired(join([first.clone(), name(*b"ZZZZ", int(1)), second.clone(), field(b"AREA", &[*b"BITS"])]));
    assert!(!plan.is_blocked() && own.is_some(), "{:?} {after:02X?}", plan.results);
    assert!(after.starts_with(&join([first, name(*b"ZZZZ", int(1)), second])));
    let early = b"\x08\\.DEV0XYZW\x01".to_vec();
    let maybe = when(int(1), join([device(*b"DEV0", Vec::new()), place(b"AREA")]));
    let (plan, after, own) = repaired(join([early.clone(), maybe.clone(), field(b"AREA", &[*b"BITS"])]));
    assert!(!plan.is_blocked() && own.is_some());
    assert!(after.starts_with(&join([early, maybe])));
}

/// The last thing in a block is switched off, and a condition follows. macOS would run that one inside the block.
#[test]
fn a_scope_at_the_end_of_a_block_joins_nothing() {
    let next = || when(int(1), name(*b"NEXT", int(1)));
    let first = |last: Vec<u8>| scope(&p("\\_SB"), join([name(*b"AAAA", int(1)), last]));
    let early = scope(&p("\\NONE"), name(*b"XYZW", int(5)));
    let (plan, after, _) = repaired(join([first(early.clone()), next()]));
    assert_eq!((plan.is_blocked(), plan.patches.len()), (false, 1));
    assert!(after.starts_with(&join([first(vec![0xA3; early.len()]), next()])));
    // The place of a region can be different at every start, so then a condition has to do.
    let early = scope(&p("\\NONE"), place(b"AREA"));
    let (plan, after, _) = repaired(join([first(early.clone()), next()]));
    let start = first(early).len() - scope(&p("\\NONE"), place(b"AREA")).len();
    assert_eq!((plan.is_blocked(), &after[start..start + 2]), (false, &[0xA3, 0xA0][..]));
}

/// The same if a repair makes the join: the last thing in the opened condition is a scope that ends with one.
#[test]
fn a_repair_joins_no_other_conditions() {
    let ends_with_one = |more: Vec<u8>| scope(&p("\\_SB"), join([more, when(int(1), name(*b"INNE", int(1)))]));
    let next = || when(int(1), device(*b"NEXT", Vec::new()));
    let maybe = when(int(1), join([place(b"AREA"), ends_with_one(name(*b"AAAA", int(1)))]));
    let bits = field(b"AREA", &[*b"BITS"]);
    let (plan, after, own) = repaired(join([maybe.clone(), next(), bits.clone()]));
    assert_eq!((outcome(&plan, RULE), plan.is_blocked(), plan.patches.len()), (Generated, false, 1), "{:?}", plan.results);
    assert!(after.starts_with(&join([maybe.clone(), next(), vec![0xA3; bits.len()]])));
    assert_eq!(own, Some(join([asks("\\AREA", at_root(bits.clone())), vec![0xA3]])));
    // Two in the same scope may join.
    let same = when(int(1), join([place(b"AREA"), at_root(when(int(1), name(*b"INNE", int(1))))]));
    let (plan, after, own) = repaired(join([same.clone(), next(), bits.clone()]));
    assert!(!plan.is_blocked() && own.is_none() && after.starts_with(&[&[0xA3; 3], &same[3..], &next()].concat()));
    // With anything between them it is opened.
    let (plan, after, own) = repaired(join([maybe.clone(), vec![0xA3], next(), bits]));
    assert!(!plan.is_blocked() && own.is_none() && after.starts_with(&[&[0xA3; 3], &maybe[3..], &[0xA3], &next()].concat()));
    // The same for the scope of a device.
    let long = scope(&p("\\DEV0"), join((b'A'..b'N').map(|n| name([b'X', b'Y', b'Z', n], int(1)))));
    let maybe = when(int(1), join([device(*b"DEV0", Vec::new()), ends_with_one(Vec::new())]));
    let (plan, after, own) = repaired(join([maybe.clone(), next(), long.clone()]));
    assert!(!plan.is_blocked() && own.is_some() && after.starts_with(&join([maybe, next()])), "{:?}", plan.results);
    // And if a condition grows over the scope behind it, together with what it stands in.
    let nested = |more: Vec<u8>| scope(&p("\\_SB"), when(int(1), join([device(*b"DEV0", Vec::new()), more])));
    let short = scope(&p("\\_SB.DEV0"), name(*b"XYZW", int(1)));
    let (plan, after, own) = repaired(join([nested(Vec::new()), short.clone(), name(*b"ZZZZ", int(1)), next()]));
    assert!(!plan.is_blocked() && own.is_none() && after.starts_with(&nested(short.clone())));
    let (plan, after, own) = repaired(join([nested(Vec::new()), short.clone(), next()]));
    let open = scope(&p("\\_SB"), join([vec![0xA3; 3], device(*b"DEV0", Vec::new())]));
    assert!(!plan.is_blocked() && own.is_none() && after.starts_with(&join([open, short, next()])), "{:?}", plan.results);
}

/// What is under such a condition is not in this PC, so the repair must not bring it.
#[test]
fn a_condition_that_is_never_true_stays() {
    let bits = field(b"AREA", &[*b"BITS"]);
    for zero in [vec![0], vec![0x0A, 0], vec![0x0B, 0, 0]] {
        let inside = join([place(b"AREA"), device(*b"NOTH", Vec::new())]);
        for never in [when(zero.clone(), inside.clone()), when(zero.clone(), when(int(1), inside.clone())), when(int(1), when(zero.clone(), inside.clone()))] {
            let (plan, after, own) = repaired(join([never.clone(), name(*b"ZZZZ", int(1)), bits.clone()]));
            assert_eq!((outcome(&plan, RULE), plan.is_blocked(), plan.patches.len()), (Generated, false, 1), "{:?}", plan.results);
            assert!(after.starts_with(&never));
            assert_eq!(own, Some(join([asks("\\AREA", at_root(bits.clone())), vec![0xA3]])));
        }
    }
}

/// In the main table a region may come after its fields, in ours it may not. So such fields go behind the
/// scope that they were in, and what is made of them follows.
#[test]
fn fields_in_a_scope_that_moves_come_after_their_region() {
    let there = || join([busy(device(*b"DEV0", Vec::new())), name(*b"ZZZZ", int(1))]);
    let within = |inside: Vec<u8>| scope(&p("\\DEV0"), inside);
    let nothing = |list: &Vec<u8>| vec![0xA3; list.len()];
    let entry = |needs: &[&str], list: &Vec<u8>| {
        let inside = needs.iter().rev().fold(within(list.clone()), |inside, need| asks(need, inside));
        join([inside, vec![0xA3]])
    };
    let (base, first) = (field(b"AREA", &[*b"INDX", *b"DATA"]), index(b"INDX", b"DATA", *b"IND0"));
    let (ends, area) = (|| method(*b"_STA", 0, give(int(15))), || place(b"AREA"));
    let on_base = entry(&["\\DEV0.INDX", "\\DEV0.DATA"], &first);
    let on_area = entry(&["\\DEV0.AREA"], &base);
    // Which lists come out of the scope, in our order.
    let cases = [
        (vec![base.clone(), area(), first.clone(), ends()], vec![on_area.clone(), on_base.clone()]),
        (vec![first.clone(), base.clone(), area(), ends()], vec![on_area, on_base.clone()]),
        (vec![area(), first.clone(), base.clone(), ends()], vec![on_base]),
        (vec![area(), base.clone(), first.clone(), ends()], vec![]),
    ];
    for (inside, behind) in cases {
        let (plan, _, own) = repaired(join([there(), within(join(inside.clone()))]));
        assert_eq!((outcome(&plan, RULE), plan.is_blocked(), plan.patches.len()), (Generated, false, 1 + behind.len()), "{:?}", plan.results);
        let gone = |list: &Vec<u8>| behind.iter().any(|entry| contains(entry, list));
        let stays = join(inside.iter().map(|one| if gone(one) { nothing(one) } else { one.clone() }));
        assert_eq!(own, Some(join([join([asks("\\DEV0", within(stays)), vec![0xA3]]), join(behind)])));
    }
    // Something in the scope needs the fields at once, so there is no good order. macOS starts all the same, and
    // the plan says that something may be missing.
    let used = when(equal(b"INDX", int(1)), name(*b"XYZW", int(1)));
    let second = join([b"\x06OLD_NEXT".to_vec(), name(*b"OLD_", int(1))]);
    for inside in [join([base, used, area()]), second, when(int(1), join([field(b"AREA", &[*b"BITS"]), area()]))] {
        let (plan, _, own) = repaired(join([there(), within(inside.clone())]));
        assert_eq!((outcome(&plan, RULE), notice(&plan, RULE), plan.is_blocked()), (Generated, Some("acpi.partTooEarly"), false), "{:?}", plan.results);
        assert_eq!(own, Some(join([asks("\\DEV0", within(inside)), vec![0xA3]])));
    }
}

/// Our table is the last one. What another table does with the fields before that fails, so the plan says it.
#[test]
fn another_table_that_wants_the_fields_at_once_is_not_kept_secret() {
    let main = || join([busy(place(b"AREA")), field(b"AREA", &[*b"INDX", *b"DATA"]), pci0([lpcb([clock()])])]);
    let plan = |main: Vec<u8>, other: Vec<u8>| TestPc::desktop(CpuCodename::Haswell, main).with_table(ssdt("OTHER", other)).plan();
    let keep = || device(*b"KEEP", Vec::new());
    let wants = [
        when(equal(b"INDX", int(1)), device(*b"THUN", Vec::new())),
        when(int(1), when(equal(b"INDX", int(1)), device(*b"THUN", Vec::new()))),
        index(b"INDX", b"DATA", *b"IND0"),
        when(int(1), index(b"INDX", b"DATA", *b"IND0")),
        b"\x06INDXNEXT".to_vec(),
    ];
    for other in wants {
        let plan = plan(main(), join([other.clone(), keep()]));
        assert_eq!((outcome(&plan, RULE), notice(&plan, RULE), plan.is_blocked()), (Generated, Some("acpi.partTooEarly"), false), "{other:02X?}");
    }
    // A method runs later, and something of its own with the same name is another thing.
    let own = device(*b"DEV1", join([name(*b"INDX", int(1)), when(equal(b"INDX", int(1)), name(*b"XYZW", int(1)))]));
    for other in [method(*b"RUNS", 0, give(b"INDX".to_vec())), own, keep()] {
        assert_eq!(notice(&plan(main(), other), RULE), None);
    }
    // Nothing moves if the condition can be opened.
    let opened = join([when(int(1), place(b"AREA")), field(b"AREA", &[*b"INDX", *b"DATA"]), pci0([lpcb([clock()])])]);
    assert_eq!(notice(&plan(opened, when(equal(b"INDX", int(1)), keep())), RULE), None);
}

/// A repair in one place does not hide that another one could not be judged.
#[test]
fn a_warning_stays_next_to_a_repair() {
    let dark = join([device(*b"DARK", join([b"NOPE".to_vec(), place(b"ARE2")])), field(b"\\.DARKARE2", &[*b"BIT2"])]);
    for first in [busy(place(b"AREA")), when(int(1), place(b"AREA"))] {
        let main = join([first, field(b"AREA", &[*b"BITS"])]);
        assert_eq!(notice(&repaired(main.clone()).0, RULE), None);
        let (plan, ..) = repaired(join([main, dark.clone()]));
        assert_eq!((outcome(&plan, RULE), notice(&plan, RULE), plan.is_blocked()), (Generated, Some("acpi.fieldsNotCertain"), false), "{:?}", plan.results);
    }
}

// --- fields that can't work where they are ---------------------------------------------------

fn alias(old: &Seg, new: &Seg) -> Vec<u8> {
    [&[0x06][..], old, new].concat()
}

/// `Scope` with this name as it stands in the code, so a single one is looked for further up.
fn near(own: &[u8], inside: Vec<u8>) -> Vec<u8> {
    join([vec![0x10], package_length(own.len() + inside.len()), own.to_vec(), inside])
}

fn numbers() -> Vec<u8> {
    join([name(*b"INDX", int(1)), name(*b"DATA", int(1))])
}

fn first() -> Vec<u8> {
    index(b"INDX", b"DATA", *b"IND0")
}

/// The device `DEV0` with a region, a scope that means this device again, and something behind that.
fn again(inside: Vec<u8>, later: Vec<u8>) -> Vec<u8> {
    device(*b"DEV0", join([place(b"AREA"), near(b"DEV0", inside), later]))
}

fn empty(own: &Seg) -> Vec<u8> {
    device(*own, Vec::new())
}

/// A field of a buffer. macOS notes its name only when it gets there.
fn of_buffer(own: &Seg) -> Vec<u8> {
    join([name(*b"BUF0", vec![0x11, 7, 0x0A, 4, 0, 0, 0, 0]), b"\x8ABUF0\0".to_vec(), own.to_vec()])
}

fn verdict(main: &[u8]) -> (AcpiOutcome, Option<String>) {
    let (plan, after, _) = repaired(main.to_vec());
    let place = result(&plan, RULE).notice.as_ref().and_then(|notice| notice.args.get("place")).map(ToString::to_string);
    assert_eq!(plan.is_blocked(), outcome(&plan, RULE) == Blocked, "{:?}", plan.results);
    assert!(after.starts_with(main), "{main:02X?}");
    (outcome(&plan, RULE), place)
}

/// macOS 15 stopped in the virtual PC with each of the first ones: `warn-number`, `warn-devices`, `warn-early`,
/// `warn-near` and `fine-near`. The place is what does not fit, or what macOS does not find.
#[test]
fn fields_that_can_not_work_stop_the_build() {
    let on = |region: &[u8]| device(*b"DEV1", field(region, &[*b"BITS"]));
    let stops = [
        (join([name(*b"AREA", int(1)), field(b"AREA", &[*b"BITS"])]), "\\AREA"),
        (join([empty(b"INDX"), empty(b"DATA"), first()]), "\\INDX"),
        (join([first(), numbers()]), "\\INDX"),
        (again(on(b"^AREA"), empty(b"DEV0")), "\\DEV0.DEV0.DEV1.BITS"),
        (again(on(b"\\.DEV0AREA"), empty(b"DEV0")), "\\DEV0.DEV0.DEV1.BITS"),
        // The same with one device, or without one around the fields.
        (join([name(*b"INDX", int(1)), empty(b"DATA"), first()]), "\\DATA"),
        (again(field(b"AREA", &[*b"BITS"]), empty(b"DEV0")), "\\DEV0.DEV0.BITS"),
        // The device that macOS makes the second time counts for what comes after it.
        (again(join([empty(b"DEV1"), near(b"DEV1", field(b"\\.DEV0AREA", &[*b"BITS"]))]), empty(b"DEV0")), "\\DEV0.DEV0.DEV1.BITS"),
        // Another mistake that could be repaired does not hide it.
        (join([field(b"NONE", &[*b"BIT2"]), name(*b"AREA", int(1)), field(b"AREA", &[*b"BITS"])]), "\\AREA"),
    ];
    for (main, place) in stops {
        assert_eq!(verdict(&main), (Blocked, Some(place.into())), "{main:02X?}");
        // The same fields in a method or under a condition are read when all tables are there.
        assert_eq!(count(when(int(1), main.clone()), &[]), 0);
        assert_eq!(count(method(*b"RUNS", 0, main), &[]), 0);
    }
}

/// Things that look almost the same, and macOS starts. Seen in the virtual PC: `warn-second`, `fine-second`,
/// `fine-numbers` and `fine-bank`. The others follow from the code of ACPICA.
#[test]
fn fields_that_only_look_strange_are_left_alone() {
    let (area, two) = (|| place(b"AREA"), || field(b"AREA", &[*b"INDX", *b"DATA"]));
    let on = |region: &[u8]| device(*b"DEV1", field(region, &[*b"BITS"]));
    let good = [
        join([area(), alias(b"AREA", b"NEXT"), field(b"NEXT", &[*b"BITS"])]),
        join([area(), two(), alias(b"INDX", b"ALI0"), alias(b"DATA", b"ALI1"), index(b"ALI0", b"ALI1", *b"IND0")]),
        join([numbers(), first()]),
        join([area(), numbers(), bank(b"AREA", b"INDX", *b"BNK0")]),
        // A second name of a second name, and before the region itself.
        join([alias(b"AREA", b"NEXT"), alias(b"NEXT", b"LAST"), bank(b"LAST", b"INDX", *b"BNK0"), field(b"LAST", &[*b"BITS"]), numbers(), area()]),
        // Nothing nearer comes later, or not for certain, or the name says where.
        again(on(b"^AREA"), Vec::new()),
        again(on(b"^AREA"), when(int(1), empty(b"DEV0"))),
        device(*b"DEV0", join([area(), scope(&p("\\DEV0"), on(b"^AREA")), empty(b"DEV0")])),
        // A scope with a whole name inside such a scope is what it was.
        again(scope(&p("\\DEV0"), on(b"^AREA")), empty(b"DEV0")),
        // Without a field of its own there is nothing that macOS could miss.
        again(field(b"\\.DEV0AREA", &[]), empty(b"DEV0")),
        join([list(0x86, &[b"INDX", b"DATA"], &[]), area(), two()]),
        // The field of a buffer that comes later is not there yet when macOS looks.
        again(field(b"AREA", &[*b"BITS"]), of_buffer(b"DEV0")),
        join([area(), device(*b"DEV0", join([field(b"AREA", &[*b"BITS"]), of_buffer(b"AREA")]))]),
        join([area(), two(), device(*b"DEV0", join([first(), of_buffer(b"INDX")]))]),
        // A scope of a number or a text, also if it is that only the second time.
        join([name(*b"DEV0", int(1)), near(b"DEV0", name(*b"XYZW", int(1)))]),
        join([name(*b"DEV0", b"\x0DAB\0".to_vec()), near(b"DEV0", Vec::new())]),
        again(name(*b"XYZW", int(1)), name(*b"DEV0", int(1))),
        // What a scope with another place holds does no harm if it is no region.
        again(join([numbers(), method(*b"RUNS", 0, place(b"ARE2")), when(int(1), place(b"ARE2"))]), empty(b"DEV0")),
        again(join([numbers(), place(b"\\.DEV0ARE2")]), join([empty(b"DEV0"), bank(b"\\.DEV0AREA", b"\\.DEV0INDX", *b"BNK0")])),
        // A second name of something that is complete, or that needs nothing more.
        join([area(), two(), alias(b"INDX", b"ALI0")]),
        join([alias(b"NUMB", b"ALI0"), alias(b"DEV0", b"ALI1"), alias(b"RUNS", b"ALI2"), name(*b"NUMB", int(1)), empty(b"DEV0"), method(*b"RUNS", 0, Vec::new())]),
        join([area(), when(int(1), alias(b"INDX", b"ALI0")), two()]),
    ];
    for main in good {
        let (plan, after, _) = repaired(main.clone());
        assert_eq!((outcome(&plan, RULE), notice(&plan, RULE)), (NotNeeded, None), "{main:02X?}");
        assert!(after.starts_with(&main) && count(main, &[]) == 0);
    }
}

/// The scope means a device under a condition, and there is another one with that name further out. That is a
/// mistake of the scope, not of the fields in it: it can be repaired. If not, macOS takes the other one and
/// goes on, so nobody is stopped.
#[test]
fn a_scope_that_comes_too_early_does_not_make_its_fields_useless() {
    let main = |outer: Vec<u8>, maybe: Vec<u8>, inside: Vec<u8>, after: Vec<u8>| {
        repaired(join([place(b"AREA"), device(*b"DEV0", outer), device(*b"DEV1", join([maybe, near(b"DEV0", inside)])), after])).0
    };
    let (bits, busy) = (|| field(b"AREA", &[*b"BITS"]), || busy(empty(b"DEV0")));
    for maybe in [when(int(1), empty(b"DEV0")), busy()] {
        let plan = main(Vec::new(), maybe, bits(), Vec::new());
        assert_eq!((outcome(&plan, RULE), notice(&plan, RULE), plan.is_blocked()), (Generated, None, false), "{:?}", plan.results);
    }
    // The second name keeps the scope where it is.
    let keeps = || b"\x06\\/\x03DEV1DEV0BITSNEXT".to_vec();
    let own = || join([place(b"ARE2"), field(b"ARE2", &[*b"BITS"])]);
    let starts = [
        main(Vec::new(), busy(), bits(), keeps()),
        main(Vec::new(), busy(), own(), keeps()),
        main(Vec::new(), busy(), field(b"\\AREA", &[*b"BITS"]), keeps()),
        // A field may meet something with its name.
        main(name(*b"BITS", int(1)), busy(), bits(), keeps()),
        main(Vec::new(), busy(), bits(), join([keeps(), device(*b"DEV3", join([busy(), near(b"DEV0", bits())])), b"\x06\\/\x03DEV3DEV0BITSLAST".to_vec()])),
    ];
    for plan in starts {
        assert_eq!((outcome(&plan, RULE), notice(&plan, RULE), plan.is_blocked()), (SkippedOptional, Some("acpi.fieldsNotCertain"), false), "{:?}", plan.results);
    }
    let (all, area) = (|| join([bits(), place(b"ARE2"), empty(b"DEV2")]), || place(b"AREA"));
    let stops = [
        // The other one has something with the same name already.
        main(bits(), busy(), name(*b"BITS", int(1)), keeps()),
        // Somebody looks for the things in the place that was meant.
        main(Vec::new(), busy(), all(), join([keeps(), field(b"\\/\x03DEV1DEV0ARE2", &[*b"BIT2"])])),
        main(Vec::new(), busy(), all(), join([keeps(), scope(&p("\\DEV1.DEV0.DEV2"), Vec::new())])),
        // Two of them want the same one.
        main(Vec::new(), busy(), name(*b"BITS", int(1)), join([keeps(), device(*b"DEV3", join([busy(), near(b"DEV0", name(*b"BITS", int(1)))])), b"\x06\\/\x03DEV3DEV0BITSLAST".to_vec()])),
        // There is no other one, or macOS can't open it.
        repaired(join([area(), device(*b"DEV1", join([busy(), near(b"DEV0", bits())])), keeps()])).0,
        repaired(join([area(), method(*b"DEV0", 0, Vec::new()), device(*b"DEV1", join([busy(), near(b"DEV0", bits())])), keeps()])).0,
    ];
    for (number, plan) in stops.iter().enumerate() {
        assert_eq!((outcome(plan, RULE), plan.is_blocked()), (Blocked, true), "{number} {:?}", plan.results);
        assert_eq!(result(plan, RULE).notice.as_ref().unwrap().args["place"], "\\DEV1.DEV0", "{number}");
    }
}

/// Fields that macOS looks for in another place, and their region is missing as well. In our own table they get
/// the whole path of their scope, and that is right for both. Seen only with the loader of ACPICA.
#[test]
fn fields_with_the_wrong_place_can_move_if_something_is_missing() {
    let bits = || field(b"\\ARE2", &[*b"BITS"]);
    let entry = |need: &str, place: &str, list: Vec<u8>| join([asks(need, scope(&p(place), list)), vec![0xA3]]);
    let moved = entry("\\ARE2", "\\DEV0", bits());
    // Opening the condition would leave them in the wrong place, so they move in both cases.
    for maybe in [busy(place(b"ARE2")), when(int(1), place(b"ARE2"))] {
        let start = || join([maybe.clone(), name(*b"ZZZZ", int(1))]);
        let (plan, after, own) = repaired(join([start(), again(bits(), empty(b"DEV0"))]));
        assert_eq!((outcome(&plan, RULE), notice(&plan, RULE), plan.is_blocked(), plan.patches.len()), (Generated, None, false, 1), "{:?}", plan.results);
        assert!(after.starts_with(&join([start(), again(vec![0xA3; bits().len()], empty(b"DEV0"))])));
        assert_eq!(own.as_ref(), Some(&moved));
        // Another list that misses the same region goes with them.
        let other = field(b"ARE2", &[*b"BIT2"]);
        let (plan, _, own) = repaired(join([start(), again(bits(), empty(b"DEV0")), other.clone()]));
        assert!(!plan.is_blocked(), "{:?}", plan.results);
        assert_eq!(own, Some(join([moved.clone(), entry("\\ARE2", "\\", other)])));
    }
    // The same for a device around them, and for fields that are made of others.
    let (two, inner) = (busy(field(b"AREA", &[*b"INDX", *b"DATA"])), index(b"\\INDX", b"\\DATA", *b"IND0"));
    let (plan, _, own) = repaired(join([place(b"AREA"), two, again(device(*b"DEV1", inner.clone()), empty(b"DEV0"))]));
    assert!(!plan.is_blocked(), "{:?}", plan.results);
    assert_eq!(own, Some(join([asks("\\INDX", asks("\\DATA", scope(&p("\\DEV0.DEV1"), inner))), vec![0xA3]])));
    // An index field on the field of a buffer that comes later moves behind it, as it did before.
    let last = index(b"INDX", b"INDX", *b"IND0");
    let (plan, _, own) = repaired(join([last.clone(), of_buffer(b"INDX")]));
    assert_eq!((notice(&plan, RULE), plan.is_blocked()), (None, false), "{:?}", plan.results);
    assert_eq!(own, Some(join([asks("\\INDX", asks("\\INDX", at_root(last))), vec![0xA3]])));
    // A region that is nowhere: no system has these fields.
    let (plan, _, own) = repaired(again(bits(), empty(b"DEV0")));
    assert_eq!((outcome(&plan, RULE), plan.is_blocked(), own), (Generated, false, None), "{:?}", plan.results);
}

/// Nobody has seen what macOS does with these, or we did not see all of the table. So the PC may try.
#[test]
fn what_is_not_proven_only_warns() {
    let bits = |region: &[u8]| field(region, &[*b"BITS"]);
    let number = || join([name(*b"AREA", int(1)), bits(b"AREA")]);
    let shifted = || again(bits(b"AREA"), empty(b"DEV0"));
    let warns = [
        join([empty(b"AREA"), bits(b"AREA")]),
        join([place(b"AREA"), bits(b"NEXT"), alias(b"AREA", b"NEXT")]),
        join([name(*b"NUMB", int(1)), alias(b"NUMB", b"NEXT"), bits(b"NEXT")]),
        // No field, or something else that has its name. Then macOS perhaps takes that.
        join([name(*b"AREA", int(1)), field(b"AREA", &[])]),
        join([name(*b"BITS", int(1)), number()]),
        join([device(*b"INDX", name(*b"IND0", int(1))), name(*b"DATA", int(1)), first()]),
        again(bits(b"AREA"), device(*b"DEV0", name(*b"BITS", int(1)))),
        join([name(*b"NUMB", int(1)), again(bits(b"NUMB"), device(*b"DEV0", name(*b"BITS", int(1))))]),
        // The second time a device from another place has moved to where the field is looked for.
        again(near(b"DEV0", empty(b"BITS")), device(*b"DEV0", join([near(b"DEV0", bits(b"\\.DEV0AREA")), empty(b"DEV0")]))),
        // The second time macOS does not find this scope.
        join([empty(b"DEV2"), again(near(b"^DEV2", Vec::new()), empty(b"DEV0"))]),
        // A device that meets a field or a number with its own name the second time.
        device(*b"DEV0", join([place(b"AREA"), near(b"DEV0", device(*b"DEV0", field(b"\\.DEV0AREA", &[*b"DEV0", *b"BITS"])))])),
        device(*b"DEV0", join([place(b"AREA"), near(b"DEV0", device(*b"DEV0", join([name(*b"DEV0", int(1)), field(b"\\.DEV0AREA", &[*b"BITS"])])))])),
        // A field of a buffer that comes later is in front of a number, or it is all that there is.
        join([name(*b"AREA", int(1)), device(*b"DEV0", join([bits(b"AREA"), of_buffer(b"AREA")]))]),
        join([bits(b"AREA"), of_buffer(b"AREA")]),
        join([list(0x86, &[b"INDX", b"INDX"], &[]), of_buffer(b"INDX")]),
        again(bits(b"AREA"), device(*b"DEV0", of_buffer(b"BITS"))),
        join([place(b"AREA"), bank(b"AREA", b"INDX", *b"BNK0"), of_buffer(b"INDX")]),
        // ACPICA stops at each of the others, but nobody has tried them with macOS. First a scope of something
        // that can't be opened.
        join([method(*b"DEV0", 0, Vec::new()), near(b"DEV0", Vec::new())]),
        join([place(b"DEV0"), near(b"DEV0", Vec::new())]),
        join([place(b"AREA"), field(b"AREA", &[*b"DEV0"]), near(b"DEV0", Vec::new())]),
        join([b"\x5B\x01DEV0\0".to_vec(), near(b"DEV0", Vec::new())]),
        join([b"\x5B\x02DEV0".to_vec(), near(b"DEV0", Vec::new())]),
        join([name(*b"DEV0", vec![0x12, 3, 1, 1]), near(b"DEV0", Vec::new())]),
        join([empty(b"DEV1"), alias(b"DEV1", b"DEV0"), near(b"DEV0", Vec::new())]),
        again(Vec::new(), method(*b"DEV0", 0, Vec::new())),
        join([method(*b"DEV0", 0, Vec::new()), device(*b"DEV1", join([near(b"DEV0", Vec::new()), empty(b"DEV0")]))]),
        // A region in a scope that means another device the second time, and numbers for an index field.
        again(place(b"ARE2"), empty(b"DEV0")),
        again(device(*b"DEV1", place(b"ARE2")), empty(b"DEV0")),
        again(numbers(), join([empty(b"DEV0"), index(b"\\.DEV0INDX", b"\\.DEV0DATA", *b"IND0")])),
        // A second name of something that macOS completes only later.
        join([place(b"AREA"), alias(b"INDX", b"ALI0"), field(b"AREA", &[*b"INDX"])]),
        join([alias(b"MUT0", b"ALI0"), b"\x5B\x01MUT0\0".to_vec()]),
        join([alias(b"EVT0", b"ALI0"), b"\x5B\x02EVT0".to_vec()]),
        join([alias(b"BITS", b"ALI0"), of_buffer(b"BITS")]),
    ];
    let dark = || device(*b"DARK", b"NOPE".to_vec());
    for main in warns.into_iter().chain([join([dark(), number()]), join([dark(), shifted()])]) {
        let (plan, after, _) = repaired(main.clone());
        assert_eq!((outcome(&plan, RULE), notice(&plan, RULE), plan.is_blocked()), (SkippedOptional, Some("acpi.fieldsNotCertain"), false), "{main:02X?}");
        assert!(after.starts_with(&main));
    }
}

/// macOS makes an empty place for a second name of something that is not there yet, and a bank is happy with that.
/// Such a PC starts, so it stays as it is.
#[test]
fn a_bank_may_stand_on_an_empty_place() {
    let bits = || bank(b"AREA", b"INDX", *b"BNK0");
    let second = || b"\x06INDXNEXT".to_vec();
    for later in [Vec::new(), busy(field(b"AREA", &[*b"INDX"]))] {
        let main = join([place(b"AREA"), second(), later.clone(), bits()]);
        let (plan, after, _) = repaired(main.clone());
        assert_eq!((outcome(&plan, RULE), notice(&plan, RULE)), (NotNeeded, None), "{:?}", plan.results);
        assert!(after.starts_with(&main));
        // Too late, or somewhere else, or not certain. The two fields of an index have to be real.
        let elsewhere = device(*b"DEV0", second());
        for main in [join([bits(), second()]), join([elsewhere, bits()]), join([when(int(1), second()), bits()]), join([second(), index(b"INDX", b"INDX", *b"IND0")])] {
            assert_eq!(count(join([place(b"AREA"), later.clone(), main]), &[]), 1);
        }
    }
}

// --- a macOS that reads tables ----------------------------------------------------------

/// What is there, and what each thing is made of.
type World = BTreeMap<Names, String>;

/// The whole path of a name, if it is there.
fn find(world: &World, scope: &Names, name: &NameString) -> Option<Names> {
    let base = if name.root { &[][..] } else { scope.get(..scope.len().checked_sub(name.up)?)? };
    let far = !name.root && name.up == 0 && name.segs.len() == 1;
    let lengths = (if far { 0 } else { base.len() }..=base.len()).rev();
    lengths.map(|length| [&base[..length], &name.segs].concat()).find(|path| path.is_empty() || world.contains_key(path))
}

fn declared(scope: &Names, name: &NameString) -> Names {
    let base = if name.root { &[][..] } else { &scope[..scope.len() - name.up] };
    [base, &name.segs].concat()
}

/// Runs the code of a table from top to bottom, as Windows does. `None` at the first thing that is missing.
fn run(world: &mut World, scope: &Names, code: &[Item]) -> Option<()> {
    let mut was_true = false;
    for item in code {
        let truth = |test: &Item, world: &World| match &test.what {
            What::Int(value) => Some(*value != 0),
            What::Op("CondRefOf", items) => match &items[0].what {
                What::Name(name) => Some(find(world, scope, name).is_some()),
                other => panic!("{other:?}"),
            },
            // A comparison with a field, which is never right here.
            What::Op("LEqual", items) => match &items[0].what {
                What::Name(name) | What::Call(name, _) => find(world, scope, name).map(|_| false),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
        match &item.what {
            What::If(test, body) => {
                was_true = truth(test, world)?;
                if was_true {
                    run(world, scope, body)?;
                }
            }
            What::Else(body) if !was_true => run(world, scope, body)?,
            What::Block(word, name, _, body, _) => {
                let inner = if *word == "Scope" { find(world, scope, name)? } else { declared(scope, name) };
                if *word != "Scope" {
                    world.insert(inner.clone(), word.to_string());
                }
                run(world, &inner, body)?;
            }
            what => declare(world, scope, what, None)?,
        }
    }
    Some(())
}

/// One declaration without a block. `made` are the fields that are complete already, if that matters.
fn declare(world: &mut World, scope: &Names, what: &What, made: Option<&mut Vec<Names>>) -> Option<()> {
    match what {
        What::Region(name, ..) => drop(world.insert(declared(scope, name), "Region".into())),
        What::Named(name, _) => drop(world.insert(declared(scope, name), "Name".into())),
        What::Alias(old, new) => {
            let old = find(world, scope, old)?;
            world.insert(declared(scope, new), format!("{old:?}"));
        }
        What::Field(word, names, _, _, units) => {
            let needs = names.iter().map(|name| find(world, scope, name)).collect::<Option<Vec<_>>>()?;
            if *word == "IndexField" && made.as_ref().is_some_and(|made| needs.iter().any(|one| !made.contains(one))) {
                return None;
            }
            let own: Vec<Names> = units.iter().filter_map(|unit| if let Unit::Named(own, ..) = unit { Some([&scope[..], &[*own]].concat()) } else { None }).collect();
            own.iter().for_each(|path| drop(world.insert(path.clone(), format!("{word} of {needs:?}"))));
            made.into_iter().for_each(|made| made.extend(own.clone()));
        }
        _ => {}
    }
    Some(())
}

/// macOS: all names first, then the fields, and every condition only after all tables. `None` if it stops.
/// The second value says whether something was lost on the way.
fn macos(tables: &Decoded) -> Option<(World, bool)> {
    let (mut world, mut later, mut lost) = (World::new(), Vec::new(), false);
    for name in [b"_SB_", b"_PR_", b"_GPE", b"_SI_", b"_TZ_", b"_REV", b"_OS_", b"_GL_", b"_OSI"] {
        world.insert(vec![*name], "given".into());
    }
    for (at, tree) in tables.trees.iter().enumerate() {
        let mut made = Vec::new();
        for pass in 1..=2 {
            if load(&mut world, &Vec::new(), tree, pass, &mut made, &mut later, &mut lost).is_none() {
                assert_eq!(at, 0, "our own table does not fit");
                return None;
            }
        }
    }
    for (scope, code) in &later {
        lost |= run(&mut world, scope, code).is_none();
    }
    Some((world, lost))
}

type Later<'a> = Vec<(Names, &'a [Item])>;

fn load<'a>(world: &mut World, scope: &Names, code: &'a [Item], pass: u8, made: &mut Vec<Names>, later: &mut Later<'a>, lost: &mut bool) -> Option<()> {
    for (at, item) in code.iter().enumerate() {
        match &item.what {
            What::If(..) if pass == 1 => {
                let both = matches!(code.get(at + 1), Some(Item { what: What::Else(_), .. }));
                later.push((scope.clone(), &code[at..=at + usize::from(both)]));
            }
            What::Block(word, name, _, body, _) => {
                let inner = if *word == "Scope" { find(world, scope, name)? } else { declared(scope, name) };
                if *word != "Scope" {
                    world.insert(inner.clone(), word.to_string());
                }
                load(world, &inner, body, pass, made, later, lost)?;
            }
            What::Field(_, _, _, _, units) if pass == 1 => {
                for unit in units {
                    if let Unit::Named(own, ..) = unit {
                        world.insert([&scope[..], &[*own]].concat(), "not yet".into());
                    }
                }
            }
            what @ (What::Region(..) | What::Named(..)) if pass == 1 => declare(world, scope, what, None)?,
            what @ What::Field(..) if pass == 2 => declare(world, scope, what, Some(&mut *made))?,
            // This one only makes an empty place.
            What::Alias(old, _) if pass == 2 => {
                if declare(world, scope, &item.what, None).is_none() {
                    world.insert(declared(scope, old), "empty".into());
                    *lost = true;
                }
            }
            _ => {}
        }
    }
    Some(())
}

/// So many conditions run in the scope of the one before them, because the two touch each other.
fn strays(code: &[Item]) -> usize {
    fn collect(code: &[Item], within: usize, found: &mut Vec<(usize, usize, usize)>) {
        for item in code {
            match &item.what {
                What::If(..) | What::Else(_) => found.push((item.at, item.end, within)),
                What::Block(_, _, _, body, _) => collect(body, item.at, found),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    collect(code, 0, &mut found);
    found.windows(2).filter(|two| two[0].1 == two[1].0 && two[0].2 != two[1].2).count()
}

// --- made-up tables ----------------------------------------------------------------------

struct Made {
    random: Random,
    next: usize,
    regions: Vec<Names>,
    fields: Vec<Names>,
}

impl Made {
    fn own(&mut self, letter: u8) -> Seg {
        self.next += 1;
        format!("{}{:03}", letter as char, self.next).into_bytes().try_into().unwrap()
    }

    /// One of the last few, by its last name if that is enough, or by its whole path.
    fn one_of(&mut self, regions: bool, scope: &Names) -> Option<Vec<u8>> {
        let list = if regions { &self.regions } else { &self.fields };
        let path = list.get(list.len().checked_sub(1 + self.random.next(6))?)?.clone();
        let near = path[..path.len() - 1] == scope[..(path.len() - 1).min(scope.len())];
        Some(if near && self.random.next(2) == 0 { path[path.len() - 1].to_vec() } else { crate::aml::writer::path(&crate::aml::Path(path)) })
    }

    fn list(&mut self, kind: u8, scope: &Names) -> Option<Vec<u8>> {
        let first = self.one_of(kind != 0x86, scope)?;
        let second = if kind == 0x81 { None } else { Some(self.one_of(false, scope)?) };
        let own: Vec<Seg> = (0..1 + self.random.next(3)).map(|_| self.own(b'F')).collect();
        self.fields.extend(own.iter().map(|own| [&scope[..], &[*own]].concat()));
        let needs: Vec<&[u8]> = std::iter::once(&first).chain(&second).map(|name| &name[..]).collect();
        Some(list(kind, &needs, &own))
    }

    fn piece(&mut self, scope: &Names, depth: usize) -> Vec<u8> {
        let nothing = vec![0xA3];
        match self.random.next(20) {
            0..=4 => {
                // Sometimes the name of one that is somewhere else.
                let again = self.regions.last().map(|path| path[path.len() - 1]).filter(|_| self.random.next(6) == 0);
                let own = again.unwrap_or_else(|| self.own(b'R'));
                let path = [&scope[..], &[own]].concat();
                if self.regions.contains(&path) {
                    return nothing;
                }
                self.regions.push(path);
                place(&own)
            }
            5..=8 => self.list(0x81, scope).unwrap_or(nothing),
            9 | 10 => self.list(0x86, scope).unwrap_or(nothing),
            11 => self.list(0x87, scope).unwrap_or(nothing),
            12 => name(self.own(b'N'), int(1)),
            13 | 14 if depth < 4 => {
                let own = self.own(b'D');
                device(own, self.pieces(&[&scope[..], &[own]].concat(), depth + 1))
            }
            15..=17 if depth < 4 => {
                let test = int([1, 1, 1, 0][self.random.next(4)]);
                let maybe = when(test, self.pieces(scope, depth + 1));
                if self.random.next(4) == 0 { join([maybe, otherwise(name(self.own(b'E'), int(1)))]) } else { maybe }
            }
            18 if self.random.next(2) == 0 => {
                let Some(field) = self.one_of(false, scope) else { return nothing };
                if self.random.next(2) == 0 { when(equal(&field, int(1)), Vec::new()) } else { join([vec![0x06], field, self.own(b'A').to_vec()]) }
            }
            _ => nothing,
        }
    }

    fn pieces(&mut self, scope: &Names, depth: usize) -> Vec<u8> {
        join((0..1 + self.random.next(4)).map(|_| self.piece(scope, depth)).collect::<Vec<_>>())
    }
}

/// The reader says exactly when macOS stops. After the repair it does not, everything is there that a system
/// has that goes from top to bottom, and every field is made of the same things.
#[test]
fn made_up_fields_are_all_there_after_the_repair() {
    let (mut mistakes, mut opened, mut moved, mut refused) = (0, 0, 0, 0);
    for seed in 1..=4000u64 {
        let mut made = Made { random: Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1), next: 0, regions: Vec::new(), fields: Vec::new() };
        let mut pieces: Vec<Vec<u8>> = (0..4 + made.random.next(8)).map(|_| made.piece(&Vec::new(), 0)).collect();
        // The wrong order now and then.
        if seed % 7 == 0 {
            let (from, to) = (made.random.next(pieces.len()), made.random.next(pieces.len()));
            pieces.swap(from, to);
        }
        let main = join(pieces);
        let before = dsdt(main.clone());
        let stops = macos(&decode(&[&before.0])).is_none();
        assert_eq!(count(main.clone(), &[]) > 0, stops, "{seed}: {main:02X?}");
        let pc = TestPc::desktop(CpuCodename::Haswell, join([main, pci0([lpcb([clock()])])]));
        let plan = pc.plan();
        if !stops {
            assert!(outcome(&plan, RULE) == NotNeeded && !plan.is_blocked(), "{seed}");
            continue;
        }
        mistakes += 1;
        if plan.is_blocked() {
            assert_eq!(notice(&plan, RULE), Some("acpi.firmwareFault"), "{seed}: {:?}", plan.results.iter().filter(|r| r.outcome == Blocked).collect::<Vec<_>>());
            refused += 1;
            continue;
        }
        let mut tables = super::compare::loaded(&pc.tables);
        plan.patches.iter().for_each(|patch| apply(patch, &mut tables));
        let own = plan.tables.iter().find(|table| table.file_name.as_str() == "SSDT-SCOPES.aml");
        tables.extend(own.map(|own| Table::read(&own.bytes).unwrap()));
        if own.is_some() { moved += 1 } else { opened += 1 }
        let after = decode(&tables.iter().map(|table| &table.bytes[..]).collect::<Vec<_>>());
        assert!(strays(&after.trees[0]) <= strays(&decode(&[&pc.tables[0].0]).trees[0]), "{seed}: {:02X?}", pc.tables[0].0);
        let (after, lost) = macos(&after).unwrap_or_else(|| panic!("{seed} still stops: {:02X?}", pc.tables[0].0));
        // Without a mistake in the order, all of it has to be there.
        let mut wanted = macos(&decode(&[&dsdt(Vec::new()).0])).unwrap().0;
        let whole = decode(&[&pc.tables[0].0]);
        let complete = run(&mut wanted, &Vec::new(), &whole.trees[0]).is_some();
        if complete && !lost {
            let differs = |path: &&Names| after.get(*path) != wanted.get(*path);
            let words = |path: &Names| path.iter().map(|part| String::from_utf8_lossy(part).into_owned() + ".").collect::<String>();
            let different: BTreeSet<String> = after.keys().chain(wanted.keys()).filter(differs).map(words).collect();
            assert!(different.is_empty(), "{seed}: {different:?} {:02X?}", pc.tables[0].0);
        }
        // Only a second name for something under a condition is lost, as it was before.
        let has_second_name = pc.tables[0].0.windows(5).any(|bytes| bytes[0] == b'A' && bytes[1..4].iter().all(u8::is_ascii_digit));
        assert!(!complete || !lost || has_second_name, "{seed}: {:02X?}", pc.tables[0].0);
    }
    assert!(mistakes > 900 && opened > 200 && moved > 400 && refused < mistakes / 3, "{mistakes} {opened} {moved} {refused}");
}
