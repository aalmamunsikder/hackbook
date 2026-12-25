//! The reader and the writer against the second decoder. Both were written by the same
//! team from the same grammar, so this finds slips, but it does not replace `iasl`.

use std::collections::BTreeSet;

use hackbook_types::*;

use super::decoder::{asl, decode, decode_with, name_text, Decoded, Item, Object, What};
use super::fixtures::*;
use super::golden;
use super::generator::{Encoder, Generator};
use crate::aml::eval::is_present;
use crate::aml::reader::{read, Kind, Namespace, Node, PathId, Value};
use crate::aml::writer::*;
use crate::aml::Stop;
use crate::simulate::apply;
use crate::table::{RawTable, Table};

// --- the comparison ------------------------------------------------------------

fn path(ns: &Namespace, id: PathId) -> String {
    super::decoder::path_text(&ns.path_of(id).0)
}

/// A node of the reader in the words of the decoder.
fn translate(ns: &Namespace, node: &Node) -> Object {
    let kind = match node.kind {
        Kind::Processor { id } => format!("Processor {id}"),
        Kind::Method { arguments } => format!("Method {arguments}"),
        Kind::Region { space } => format!("Region {space}"),
        Kind::Field { bits, region: None } => format!("Field {bits} of ?"),
        Kind::Field { bits, region: Some(id) } if ns.path_of(id).0.is_empty() => format!("Field {bits} of nothing"),
        Kind::Field { bits, region: Some(id) } => format!("Field {bits} of {}", path(ns, id)),
        other => format!("{other:?}"),
    };
    let value = match &node.value {
        Value::None => String::new(),
        value => format!("{value:?}").replace(['(', ')'], " ").trim().to_owned(),
    };
    let (table, name_at, conditional) = (node.table, node.name_at, node.conditional);
    Object { kind, path: path(ns, node.path), table, name_at, body: node.body.clone(), conditional, value }
}

/// Everything that the reader and the decoder say about the same tables must agree.
fn compare(ns: &Namespace, other: &Decoded) -> Result<(), String> {
    let same = |what: &str, ok: bool, detail: &dyn Fn() -> String| if ok { Ok(()) } else { Err(format!("{what}: {}", detail())) };
    let ours: Vec<_> = ns.nodes.iter().map(|node| translate(ns, node)).collect();
    let first = ours.iter().zip(&other.objects).find(|(a, b)| a != b);
    same("objects", first.is_none(), &|| format!("{first:#?}"))?;
    let (a, b) = (ours.len(), other.objects.len());
    same("number of objects", a == b, &|| format!("{a} and {b}"))?;

    let names: BTreeSet<_> = ns.uses.names.iter().map(|one| (one.table, one.at, one.count)).collect();
    same("names", names == other.names, &|| format!("{:?}", names.symmetric_difference(&other.names).collect::<Vec<_>>()))?;
    let volatile: BTreeSet<_> = ns.uses.volatile.iter().map(|(table, area)| (*table, area.start, area.end)).collect();
    let changing = &other.changing;
    same("changing bytes", volatile == *changing, &|| format!("{:?}", volatile.symmetric_difference(changing).collect::<Vec<_>>()))?;
    let asked: Vec<_> = ns.uses.osi.iter().map(|one| (one.in_method, one.text.clone())).collect();
    let questions: Vec<_> = other.questions.iter().map(|one| (one.2, one.3.clone())).collect();
    same("_OSI", asked == questions, &|| format!("{asked:?} and {questions:?}"))?;
    let orphans: Vec<_> = ns.orphan_scopes.iter().map(|one| (one.table, path(ns, one.path))).collect();
    same("scopes without a target", orphans == other.orphans, &|| format!("{orphans:?} and {:?}", other.orphans))
}

pub fn loaded(tables: &[RawTable]) -> Vec<Table> {
    tables.iter().map(|table| Table::read(&table.0).unwrap()).filter(Table::has_code).collect()
}

fn decoded(tables: &[Table]) -> Decoded {
    decode(&tables.iter().map(|table| &table.bytes[..]).collect::<Vec<_>>())
}

/// Correct tables: both must read everything, and in the same way.
fn check_correct(tables: &[RawTable], what: &str) -> Decoded {
    let tables = loaded(tables);
    let (stop, other) = (Stop::never(), decoded(&tables));
    let ns = read(&tables, &stop).unwrap();
    if let Some((table, area, why)) = other.unread.first() {
        let tree = asl(&other.trees[*table], &tables[*table].bytes);
        let before = &tree[..tree.find("<<").unwrap_or(0)];
        let near = before.char_indices().rev().nth(300).map_or(0, |(at, _)| at);
        panic!("{what}: the decoder stopped in table {table} at {area:?}, {why}, after {}", &before[near..]);
    }
    assert!(ns.dark.is_empty() && ns.uses.dark.is_empty(), "{what}: the reader did not read all");
    assert!(ns.uses.unresolved.is_empty(), "{what}: names without an object");
    if let Err(text) = compare(&ns, &other) {
        panic!("{what}: {text}");
    }
    other
}

/// What we made for a PC, with the few names of the firmware that our tables use.
/// Called for every plan of every test.
pub fn check_own_table(bytes: &[u8]) {
    // What we give a new name stands beside the new object.
    let scopes = decode(&[bytes]).objects.into_iter().filter(|one| one.kind == "Scope");
    let mut known: Vec<String> = scopes.flat_map(|one| ["XSTA", "XCRS"].map(|new| format!("{}.{new}", one.path))).collect();
    known.push("\\STAS".into());
    let mut known: Vec<_> = known.iter().map(|path| (path.as_str(), 0)).collect();
    // The firmware's own methods that some of our tables call.
    known.extend([("\\_SB.PCI0.PEG0.PEGP._OFF", 0), ("\\_SB.PCI0.PEG0.PEGP._PS3", 0), ("\\_SB.PCI0.PEG0.PEGP._DSM", 4)]);
    known.extend([("\\_SB.PCI0.RP05.PXSX.XDSM", 4), ("\\_TZ.WQBI", 1)]);
    known.extend([("\\XPRW", 2), ("\\YPRW", 2), ("\\USWE", 0), ("\\WOLE", 0)]);
    let result = decode_with(&[bytes], &known);
    assert!(result.unread.is_empty(), "{:?}: {}", result.unread, asl(&result.trees[0], bytes));
    let paths: BTreeSet<_> = result.objects.iter().filter(|one| one.kind != "Scope").map(|one| &one.path).collect();
    let objects = result.objects.iter().filter(|one| one.kind != "Scope").count();
    assert_eq!(paths.len(), objects, "a name twice in one table");
}

/// Our table with parts of the main table. It calls what the firmware has, so both are read together, after
/// the changes. If the firmware has something that is no code, that is not better in our table.
pub fn check_moved(firmware: &[RawTable], plan: &AcpiPlan) {
    let mut tables = loaded(firmware);
    if !decoded(&tables).unread.is_empty() {
        return;
    }
    plan.patches.iter().for_each(|patch| apply(patch, &mut tables));
    let own = tables.len();
    tables.extend(plan.tables.iter().map(|table| Table::read(&table.bytes).unwrap()));
    let result = decoded(&tables);
    assert!(result.unread.is_empty(), "{:?}: {}", result.unread, asl(&result.trees[own], &tables[own].bytes));
    assert!(result.orphans.iter().all(|(table, _)| *table != 0), "{:?}", result.orphans);
}

// --- made-up programs ------------------------------------------------------------

#[test]
fn both_read_the_same_in_made_up_tables() {
    let mut objects = 0;
    for seed in 1..=400u64 {
        let count = 1 + seed as usize % 3;
        let make = |encoder| Generator::new(seed, encoder).tables(count);
        let (short, by_writer, roomy) = (make(Encoder::Shortest), make(Encoder::Writer), make(Encoder::Roomy));
        for at in 0..count {
            // The same program, so the writer must give the same bytes.
            assert_eq!(short[at].asl, by_writer[at].asl, "{seed}");
            assert!(short[at].aml == by_writer[at].aml, "{seed}: the writer differs");
            assert_eq!(short[at].asl, roomy[at].asl, "{seed}");
        }
        for pieces in [short, roomy] {
            let raw = |(at, one): (usize, &super::generator::Piece)| {
                if at == 0 { dsdt(one.aml.clone()) } else { ssdt("MADEUP", one.aml.clone()) }
            };
            let tables: Vec<_> = pieces.iter().enumerate().map(raw).collect();
            let result = check_correct(&tables, &format!("seed {seed}"));
            for (at, one) in pieces.iter().enumerate() {
                assert_eq!(asl(&result.trees[at], &tables[at].0), one.asl, "{seed}");
            }
            objects += result.objects.len();
        }
    }
    assert!(objects > 10_000, "{objects}");
}

#[test]
fn both_read_the_same_in_damaged_tables() {
    let mut random = Random(0x5EED);
    let mut correct = 0;
    for round in 0..2000u64 {
        let mut body = Generator::new(round % 200 + 1, Encoder::Shortest).tables(1).remove(0).aml;
        if round % 2 == 0 {
            // A name of the table in the place of another one: doubles, names that hide
            // others, wrong targets and wrong numbers of arguments.
            let whole = loaded(&[dsdt(body.clone())]);
            let places: Vec<_> = decoded(&whole).names.into_iter().collect();
            for _ in 0..1 + random.next(3) {
                let mut place = || {
                    let (_, at, count) = places[random.next(places.len())];
                    at - 36 + 4 * random.next(count)
                };
                let (from, to) = (place(), place());
                body.copy_within(from..from + 4, to);
            }
        } else {
            for _ in 0..1 + random.next(2) {
                let at = random.next(body.len());
                body[at] = if random.next(2) == 0 { random.next(256) as u8 } else { body[random.next(body.len())] };
            }
        }
        let tables = loaded(&[dsdt(body)]);
        let (stop, other) = (Stop::never(), decoded(&tables));
        let ns = read(&tables, &stop).unwrap();
        let all_read = ns.dark.is_empty() && ns.uses.dark.is_empty();
        match other.unread.first() {
            None if all_read => {
                correct += 1;
                if let Err(text) = compare(&ns, &other) {
                    panic!("round {round}: {text}");
                }
            }
            // The decoder takes the first declaration, the reader says "unknown".
            None => assert!(other.clash, "round {round}: the reader did not read all"),
            // The reader steps over bare values and does not ask whether a statement
            // gives a value. Everything else that is wrong must be dark.
            Some((_, _, why)) if all_read => {
                assert!(["no term", "a statement gives no value"].contains(why), "round {round}: {why}");
            }
            Some(_) => {}
        }
    }
    assert!(correct > 500, "{correct}");
}

#[test]
fn both_read_the_same_in_the_busy_pc() {
    assert!(check_correct(&super::hostile::busy_pc().tables, "busy PC").objects.len() > 20);
}

// --- our own tables ------------------------------------------------------------------

/// The ASL of a table with the header stripped.
fn text_of(bytes: &[u8]) -> String {
    let result = decode_with(&[bytes], &[("\\STAS", 0), ("\\_SB.PCI0.XHC.RHUB.XSTA", 0)]);
    asl(&result.trees[0], bytes)
}

/// `_STA` with an answer for macOS and one for the others.
fn sta(macos: &str, others: &str) -> String {
    let test = "If (_OSI (\"Darwin\"))";
    format!("Method (_STA, 0) {{ {test} {{ Return ({macos}) }} Else {{ Return ({others}) }} }}")
}

/// `_DSM` that gives these properties to macOS.
fn dsm(properties: &str) -> String {
    format!(
        "Method (_DSM, 4) {{ If (_OSI (\"Darwin\")) {{ If (LNot (Arg2)) {{ Return (Buffer (0x01) {{ 0x03 }}) }} \
         Return (Package (0x02) {{ {properties} }}) }} Return (Buffer (0x01) {{ 0x00 }}) }}"
    )
}

fn fake_ec() -> String {
    format!("Scope (\\_SB.PCI0.LPCB) {{ Device (EC) {{ Name (_HID, \"ACID0001\") {} }} }}", sta("0x0F", "0x00"))
}

fn check_text(plan: &AcpiPlan, file: &str, expected: &str) {
    assert_eq!(text_of(bytes(plan, file)), expected, "{file}");
}

#[test]
fn the_bytes_in_the_spec_mean_what_the_spec_says() {
    // Not made by our writer: these bytes stand in 06, section 4.5.
    assert_eq!(text_of(&golden::hex(golden::EC)), fake_ec());
    let awac = "Scope (\\) { Method (_INI, 0) { If (_OSI (\"Darwin\")) { Store (0x01, STAS) } } }";
    assert_eq!(text_of(&golden::hex(golden::AWAC)), awac);
    let plug = format!("Scope (\\_SB.PR00) {{ {} }}", dsm("\"plugin-type\", 0x01"));
    assert_eq!(text_of(&golden::hex(golden::PLUG)), plug);
}

/// With the steps of the light, for graphics up to Ivy Bridge. The places are 0x48254 and 0xC8254.
const OLD_PANEL: &str = "Scope (\\_SB.PCI0.GFX0) { OperationRegion (HKPC, 0x02, 0x00, 0x14) Field (HKPC, 0x03) { , 128, HKBR, 32 } Device (PNLF) { Name (_HID, EisaId (\"APP0002\")) Name (_CID, \"backlight\") Name (_UID, 0x0E) Method (_STA, 0) { If (_OSI (\"Darwin\")) { Return (0x0B) } Else { Return (0x00) } } Method (_INI, 0) { If (_OSI (\"Darwin\")) { OperationRegion (HKMM, 0x00, And (HKBR, 0xFFFFFFF0, ), 0xC8258) Field (HKMM, 0x03) { , 2364064, HKLV, 32, , 4194272, HKMX, 32 } ShiftRight (HKMX, 0x10, Local1) If (LAnd (Local1, LNot (LEqual (Local1, 0x710)))) { Multiply (HKLV, 0x710, Local0) Divide (Local0, Local1, , Local0) If (LGreater (0x710, Local1)) { Store (0x7100000, HKMX) Store (Local0, HKLV) } Else { Store (Local0, HKLV) Store (0x7100000, HKMX) } } } } } }";

#[test]
fn every_table_of_ours_means_what_the_spec_says() {
    // 06, R5.1 and R5.2, with the default power values of 4.3.
    let plan = TestPc::desktop(CpuCodename::Skylake, pci0([lpcb([clock(), controller(None)])])).plan();
    let off = format!("Scope (\\_SB.PCI0.LPCB.H_EC) {{ {} }} {}", sta("0x00", "0x0F"), fake_ec());
    check_text(&plan, "EC", &off);
    let usbx = |values: &str, count: u8| {
        format!(
            "Scope (\\_SB) {{ Device (USBX) {{ Name (_ADR, 0x00) Method (_DSM, 4) {{ If (LNot (Arg2)) \
             {{ Return (Buffer (0x01) {{ 0x03 }}) }} Return (Package (0x{count:02X}) {{ {values} }}) }} {} }} }}",
            sta("0x0F", "0x00")
        )
    };
    let four = |supply: &str, port: &str| {
        format!(
            "\"kUSBSleepPowerSupply\", {supply}, \"kUSBSleepPortCurrentLimit\", {port}, \
             \"kUSBWakePowerSupply\", {supply}, \"kUSBWakePortCurrentLimit\", {port}"
        )
    };
    check_text(&plan, "USBX", &usbx(&four("0x13EC", "0x834"), 8));
    let two = "\"kUSBSleepPortCurrentLimit\", 0xBB8, \"kUSBWakePortCurrentLimit\", 0xBB8".to_owned();
    for (model, values, count) in [
        ("Macmini8,1", four("0xC80", "0x834"), 8),
        ("MacBook9,1", four("0x5DC", "0x5DC"), 8),
        ("MacBookPro16,1", two.clone(), 4),
        ("MacBookAir9,1", two, 4),
    ] {
        let mut pc = TestPc::desktop(CpuCodename::Skylake, pci0([lpcb([clock()])]));
        pc.model = Some(model.parse().unwrap());
        check_text(&pc.plan(), "USBX", &usbx(&values, count));
    }

    // R5.3 with processors that are devices, on Intel and on AMD.
    let processor = |n: u8, more: &str| {
        let head = format!("Name (_HID, \"ACPI0007\") Name (_UID, 0x{n:02X}) {}", sta("0x0F", "0x00"));
        format!("Processor (CP{n:02X}, 0x{n:02X}, 0x510, 0x06) {{ {head}{more} }}")
    };
    let body = join([processor_devices(2), pci0([lpcb([clock()])])]);
    let plan = TestPc::desktop(CpuCodename::AlderLakeS, body.clone()).plan();
    let first = processor(0, &format!(" {}", dsm("\"plugin-type\", 0x01")));
    check_text(&plan, "PLUG-ALT", &format!("Scope (\\_SB) {{ {first} {} }}", processor(1, "")));
    let plan = TestPc::desktop(CpuCodename::Vermeer, body).plan();
    check_text(&plan, "PLUG-ALT", &format!("Scope (\\_SB) {{ {} {} }}", processor(0, ""), processor(1, "")));

    // R5.4 and R5.5. The clock has ports 0x70 to 0x77 and interrupt 8 (bit 8 of 0x0100).
    // The controller has 0x10000 bytes of memory from 0xFE000000. Both end with 79 00.
    let plan = TestPc::desktop(CpuCodename::CoffeeLakeS, pci0([lpcb([])])).bridge(0xA305).plan();
    let ports = "0x47, 0x01, 0x70, 0x00, 0x70, 0x00, 0x01, 0x08, 0x22, 0x00, 0x01, 0x79, 0x00";
    let rtc = format!("Name (_HID, EisaId (\"PNP0B00\")) Name (_CRS, Buffer (0x0D) {{ {ports} }}) {}", sta("0x0F", "0x00"));
    check_text(&plan, "RTC0", &format!("Scope (\\_SB.PCI0.LPCB) {{ Device (RTC0) {{ {rtc} }} }}"));
    let memory = "0x86, 0x09, 0x00, 0x01, 0x00, 0x00, 0x00, 0xFE, 0x00, 0x00, 0x01, 0x00, 0x79, 0x00";
    let pmc = format!("Name (_HID, EisaId (\"APP9876\")) {} Name (_CRS, Buffer (0x0E) {{ {memory} }})", sta("0x0B", "0x00"));
    check_text(&plan, "PMC", &format!("Scope (\\_SB.PCI0.LPCB) {{ Device (PMCR) {{ {pmc} }} }}"));

    // R5.6, R5.7 and R5.10.
    let touch = device(*b"TPD0", hid("PNP0C50"));
    let ask = method(*b"ASK1", 0, join([asks_for("Windows 2015"), asks_for("Windows 2013"), asks_for("Linux")]));
    let body = pci0([lpcb([clock()]), device(*b"GFX0", adr(0x2_0000)), touch, ask]);
    let plan = TestPc::laptop(CpuCodename::CoffeeLakeH, body).igpu(GpuFamily::CoffeeLake).plan();
    let panel = "Name (_HID, EisaId (\"APP0002\")) Name (_CID, \"backlight\") Name (_UID, 0x13)";
    let panel = format!("Scope (\\_SB.PCI0.GFX0) {{ Device (PNLF) {{ {panel} {} }} }}", sta("0x0B", "0x00"));
    check_text(&plan, "PNLF", &panel);
    let old = TestPc::laptop(CpuCodename::IvyBridge, pci0([lpcb([clock()]), device(*b"GFX0", adr(0x2_0000))]));
    check_text(&old.igpu(GpuFamily::IvyBridge).plan(), "PNLF", OLD_PANEL);
    let light = "Name (_HID, \"ACPI0008\") Name (_CID, \"smc-als\") Name (_ALI, 0x12C) \
                 Name (_ALR, Package (0x01) { Package (0x02) { 0x64, 0x12C } })";
    check_text(&plan, "ALS0", &format!("Scope (\\_SB) {{ Device (ALS0) {{ {light} {} }} }}", sta("0x0F", "0x00")));
    let windows = "LOr (LEqual (Arg0, \"Windows 2013\"), LEqual (Arg0, \"Windows 2015\"))";
    let xosi = format!("If (_OSI (\"Darwin\")) {{ Return ({windows}) }} Return (_OSI (Arg0))");
    check_text(&plan, "XOSI", &format!("Scope (\\) {{ Method (XOSI, 1) {{ {xosi} }} }}"));

    // R5.8.
    let plan = TestPc::desktop(CpuCodename::SandyBridge, pci0([lpcb([clock()])]))
        .with(function("0000:00:16.0", 0x8086, 0x1E3A, 0x07_8000))
        .plan();
    let imei = format!("Device (IMEI) {{ Name (_ADR, 0x160000) {} }}", sta("0x0F", "0x00"));
    check_text(&plan, "IMEI", &format!("Scope (\\_SB.PCI0) {{ {imei} }}"));

    // R5.11, without and with a status that the hub already has.
    for (own, answer) in [(None, "0x0F"), (Some(constant_status(15)), "\\_SB.PCI0.XHC.RHUB.XSTA")] {
        let hub = device(*b"RHUB", join([adr(0)].into_iter().chain(own)));
        let body = pci0([lpcb([clock()]), device(*b"XHC_", join([adr(0x14_0000), hub]))]);
        let pc = TestPc::desktop(CpuCodename::CometLakeS, body).chipset(ChipsetClass::Intel400).board("ASUS");
        let plan = pc.with(function("0000:00:14.0", 0x8086, 0x06ED, 0x0C_0330)).plan();
        check_text(&plan, "USBRHUB", &format!("Scope (\\_SB.PCI0.XHC.RHUB) {{ {} }}", sta("0x00", answer)));
    }

    // R5.12, and the table that only marks our builds.
    let slot = device(*b"RP05", join([adr(0x1D_0000), device(*b"PXSX", adr(0))]));
    let mut pc = TestPc::laptop(CpuCodename::KabyLake, pci0([lpcb([clock(), device(*b"EC__", hid("PNP0C09"))]), slot]));
    pc.model = Some("MacBookPro12,1".parse().unwrap());
    check_text(&pc.plan(), "HACKBOOK", "Name (HKBK, 0x01)");
    let mut drive = function("0000:03:00.0", 0x144D, 0xA808, 0x01_0802);
    drive.acpi = Some(AcpiLocation { path: "\\_SB.PCI0.RP05".parse().unwrap(), below: vec![(0, 0)] });
    pc.resolved.disable.push(DisableRequest {
        device: drive.key.clone(),
        why: MessageKey::from_static("test"),
        mandatory: true,
        carried_out_by: Carrier::Acpi,
    });
    let class = dsm("\"class-code\", Buffer (0x04) { 0xFF, 0x08, 0x01, 0x00 }");
    check_text(&pc.with(drive).plan(), "HIDE-NVME", &format!("Scope (\\_SB.PCI0.RP05.PXSX) {{ {class} }}"));
}

// --- what the comparison found -----------------------------------------------------------

/// Reads one main table with both, and gives the reader's answer to a question.
fn ask<T>(body: Vec<u8>, question: impl Fn(&Namespace) -> T) -> T {
    let (tables, stop) = (loaded(&[dsdt(body)]), Stop::never());
    let ns = read(&tables, &stop).unwrap();
    question(&ns)
}

#[test]
fn only_a_single_name_is_searched_for_further_up() {
    let target = scope(&p("\\_SB"), device(*b"AAAA", device(*b"BBBB", Vec::new())));
    let opens = |name: &[u8]| {
        let body = [&[0x10][..], &package_length(name.len()), name].concat();
        join([target.clone(), scope(&p("\\_SB"), device(*b"CCCC", device(*b"DDDD", body)))])
    };
    let orphans = |name: &[u8]| ask(opens(name), |ns| ns.orphan_scopes.len());
    // `AAAA` is found from `\_SB.CCCC.DDDD`. `AAAA.BBBB` is not, and ACPI would refuse
    // the table. The reader once found it, and so missed the mistake of the firmware.
    assert_eq!(orphans(b"AAAA"), 0);
    assert_eq!(orphans(b"\x2EAAAABBBB"), 1);
    assert_eq!(orphans(b"^^\x2EAAAABBBB"), 0);
    for name in [&b"AAAA"[..], b"\x2EAAAABBBB", b"^^\x2EAAAABBBB"] {
        let tables = loaded(&[dsdt(opens(name))]);
        assert_eq!(decoded(&tables).orphans.len(), orphans(name));
    }
}

#[test]
fn contradicting_declarations_make_a_call_unreadable() {
    // `If (One) { Method (TWIN, 1) } Else { Method (TWIN, second) }`, and a call.
    let read_all = |second: u8| {
        let one = |count| method(*b"TWIN", count, give(int(0)));
        let call = method(*b"CALL", 0, [&b"TWIN"[..], &[0x01], &give(int(0))].concat());
        let body = join([when(int(1), one(1)), otherwise(one(second)), call]);
        ask(body, |ns| ns.dark.is_empty() && ns.uses.dark.is_empty())
    };
    assert!(read_all(1));
    assert!(!read_all(0) && !read_all(2));
    // Nobody can take `_OSI` away from the system.
    let own = join([method(*b"_OSI", 0, give(int(0))), method(*b"ASKS", 0, asks_for("Windows 2015"))]);
    assert_eq!(ask(own, |ns| ns.uses.osi.len()), 1);
}

#[test]
fn every_mention_of_the_windows_question_counts() {
    // As a link in a list, in the size of a buffer, and as the target of an alias.
    let question = [b"_OSI".to_vec(), text("Windows 2015")].concat();
    let sized_buffer = [vec![0x11], package_length(question.len()), question].concat();
    let alias = [&[0x06][..], b"_OSI", b"OSI2"].concat();
    for body in [name(*b"LIST", package(vec![b"_OSI".to_vec()])), name(*b"SIZE", sized_buffer), alias] {
        assert_eq!(ask(body.clone(), |ns| ns.uses.osi.len()), 1);
        // Outside a method that is too early for a new name, so nothing is renamed.
        let touch = device(*b"TPD0", hid("PNP0C50"));
        let asks = method(*b"ASK1", 0, asks_for("Windows 2015"));
        let main = pci0([lpcb([clock()]), touch, asks]);
        let plan = TestPc::laptop(CpuCodename::KabyLake, join([body, main])).plan();
        assert_eq!(result(&plan, "06.R5.10").reason.as_str(), "acpi.reason.asksTooEarly");
        assert!(plan.patches.is_empty());
    }
}

// --- the status of a device ----------------------------------------------------------------

/// A made-up condition or number for `_STA`.
fn made_up_value(random: &mut Random, depth: usize) -> Vec<u8> {
    match random.next(if depth == 0 { 4 } else { 9 }) {
        0 => int([0, 1, 11, 15][random.next(4)]),
        1 => b"STAS".to_vec(),
        2 => b"MODE".to_vec(),
        3 => [b"_OSI".to_vec(), text(["Darwin", "Windows 2015"][random.next(2)])].concat(),
        4 => [vec![0x92], made_up_value(random, depth - 1)].concat(),
        // `LAnd`, `LOr`, `LEqual`, and `LGreater`, which the reader does not work out.
        n => [vec![[0x90, 0x91, 0x93, 0x94][n - 5]], made_up_value(random, depth - 1), made_up_value(random, depth - 1)]
            .concat(),
    }
}

fn made_up_code(random: &mut Random, depth: usize) -> Vec<u8> {
    let mut code = Vec::new();
    for _ in 0..random.next(3) {
        if depth > 0 {
            let test = made_up_value(random, 2);
            code.extend(when(test, made_up_code(random, depth - 1)));
            if random.next(2) == 0 {
                code.extend(otherwise(made_up_code(random, depth - 1)));
            }
        }
    }
    if random.next(4) > 0 {
        code.extend(give(int([0, 1, 11, 15, 15][random.next(5)])));
    }
    code
}

/// Runs the code of a method with known values, as a system would. `None` if it ends
/// without a `Return`.
fn run(code: &[Item], bytes: &[u8], values: &[(&str, u64)]) -> Option<u64> {
    let value = |item: &Item| evaluate(item, bytes, values);
    let mut skip_else = false;
    for item in code {
        match &item.what {
            What::Op("Return", items) => return Some(value(&items[0])),
            What::If(test, body) => {
                skip_else = value(test) != 0;
                if let Some(answer) = skip_else.then(|| run(body, bytes, values)).flatten() {
                    return Some(answer);
                }
            }
            What::Else(body) if !skip_else => {
                if let Some(answer) = run(body, bytes, values) {
                    return Some(answer);
                }
            }
            What::Else(_) => {}
            other => panic!("{other:?}"),
        }
    }
    None
}

fn evaluate(item: &Item, bytes: &[u8], values: &[(&str, u64)]) -> u64 {
    let truth = |yes: bool| if yes { u64::MAX } else { 0 };
    let value = |item: &Item| evaluate(item, bytes, values);
    match &item.what {
        What::Int(number) => *number,
        What::Name(name) => values.iter().find(|(known, _)| *known == name_text(name)).unwrap().1,
        What::Call(_, items) => match &items[0].what {
            What::Text(area) => truth(&bytes[area.clone()] == b"Darwin"),
            other => panic!("{other:?}"),
        },
        What::Op("LNot", items) => truth(value(&items[0]) == 0),
        What::Op("LAnd", items) => truth(value(&items[0]) != 0 && value(&items[1]) != 0),
        What::Op("LOr", items) => truth(value(&items[0]) != 0 || value(&items[1]) != 0),
        What::Op("LEqual", items) => truth(value(&items[0]) == value(&items[1])),
        What::Op("LGreater", items) => truth(value(&items[0]) > value(&items[1])),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_known_status_is_the_same_in_every_run() {
    let mut random = Random(0xC10C);
    let mut certain = 0;
    for round in 0..4000 {
        let code = made_up_code(&mut random, 3);
        let fields = region(*b"GNVS", 0, 0x7000_0000, &[(*b"STAS", 8), (*b"MODE", 8)]);
        let body = join([fields, scope(&p("\\_SB"), device(*b"DEV0", method(*b"_STA", 0, code)))]);
        let tables = loaded(&[dsdt(body)]);
        let other = decoded(&tables);
        let method = other.objects.iter().find(|one| one.path == "\\_SB.DEV0._STA").unwrap();
        let bytes = &tables[0].bytes;
        // The method is the only one, so its code is the deepest list of the tree.
        let What::Block(_, _, _, devices, _) = &other.trees[0][2].what else { panic!() };
        let What::Block(_, _, _, members, _) = &devices[0].what else { panic!() };
        let What::Method(_, _, code, area) = &members[0].what else { panic!() };
        assert_eq!(*area, method.body);

        let stop = Stop::never();
        let ns = read(&tables, &stop).unwrap();
        let (id, switch) = (ns.id(&p("\\_SB.DEV0")).unwrap(), ns.id(&p("\\STAS")).unwrap());
        for set in [None, Some(1)] {
            let overrides: Vec<_> = set.iter().map(|value| (switch, *value)).collect();
            let answer = is_present(&ns, id, &overrides);
            certain += usize::from(!answer.is_unknown());
            for stas in [0, 1, 15].into_iter().filter(|value| set.is_none_or(|set| set == *value)) {
                for mode in [0, 1, 15] {
                    let result = run(code, bytes, &[("STAS", stas), ("MODE", mode)]);
                    // Present, enabled and working.
                    let present: Tri = result.map(|status| status & 0b1011 == 0b1011).into();
                    let text = || format!("round {round}: {}", asl(&other.trees[0], bytes));
                    assert!(answer.is_unknown() || answer == present, "{answer:?}, {present:?}, {}", text());
                }
            }
        }
    }
    assert!(certain > 2000, "{certain}");
}
