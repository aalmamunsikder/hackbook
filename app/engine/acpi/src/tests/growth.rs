//! The time must grow with the size of the tables, not faster. Every shape here
//! repeats one thing that a rule or the reader once looked up again and again. With
//! such a mistake, the sizes in these tests take minutes instead of moments.

use std::cell::Cell;
use std::time::{Duration, Instant};

use hackbook_types::*;

use super::fixtures::*;
use crate::aml::writer::*;
use crate::plan::{plan_unless, started_through_opencore, AcpiInput};

type Shape = (&'static str, fn(usize) -> Vec<u8>);

/// Four letters for a number, always different below 26^3 * 36.
fn own_name(n: usize) -> [u8; 4] {
    let letter = |shift: usize| b'A' + (n / shift % 26) as u8;
    [letter(17_576), letter(676), letter(26), letter(1)]
}

fn system(body: Vec<u8>) -> Vec<u8> {
    scope(&p("\\_SB"), body)
}

/// `count` devices with names of their own and this id.
fn devices(count: usize, id: &str) -> Vec<u8> {
    system(join((0..count).map(|n| device(own_name(n), hid(id)))))
}

/// One part over and over again.
fn again(part: Vec<u8>, count: usize) -> Vec<u8> {
    part.repeat(count)
}

/// A field of 16 bits on the region `REG_`.
fn wide_field() -> Vec<u8> {
    let list = [&b"REG_\x01"[..], b"WIDE", &[16]].concat();
    [vec![0x5B, 0x81], package_length(list.len()), list].concat()
}

fn plain_region(space: u8) -> Vec<u8> {
    [&[0x5B, 0x80][..], b"REG_", &[space, 0, 1]].concat()
}

const SHAPES: [Shape; 25] = [
    ("the same scope", |n| again([vec![0x10, 5], b"_SB_".to_vec()].concat(), n)),
    ("the same scope of a device", |n| again(scope(&p("\\_SB.PCI0"), vec![]), n)),
    ("scopes, then devices of one path", |n| {
        let path = p("\\_SB.PCI0.LPCB");
        let scopes = again(scope(&path, vec![]), n);
        [scopes, scope(&p("\\_SB.PCI0"), again(device(*b"LPCB", adr(1)), n))].concat()
    }),
    ("the same device with an id", |n| system(again(device(*b"SAME", hid("PNP0C09")), n))),
    ("the same device below the bus", |n| {
        let slow = method(*b"_ADR", 0, join([again(when(int(1), vec![0xA3]), n), give(int(5))]));
        let once = device(*b"SAME", slow);
        scope(&p("\\_SB.PCI0"), [once, again(device(*b"SAME", vec![]), n)].concat())
    }),
    ("the same processor", |n| system(again(processor(*b"CPUX", 1, 0, 0, vec![]), n))),
    ("many clocks", |n| devices(n, "PNP0B00")),
    ("many controllers", |n| devices(n, "PNP0C09")),
    ("many bus roots", |n| [devices(n / 2, "PNP0A03"), scope(&p("\\_GPE"), join((0..n / 2).map(|n| device(own_name(n), hid("PNP0A08")))))].concat()),
    ("many touchpads", |n| devices(n, "PNP0C50")),
    ("many processors", |n| system(join((0..n).map(|n| device(own_name(n), name(*b"_HID", text("ACPI0007"))))))),
    ("fields on a region that is there often", |n| [again(plain_region(0), n), again(wide_field(), n)].concat()),
    ("fields that come too early", |n| [when(int(1), join([plain_region(0), vec![0x5B, 0x31]])), again(wide_field(), n)].concat()),
    ("fields that come too early, and conditions", |n| {
        [when(int(1), plain_region(0)), again(when(int(1), vec![0xA3]), n), again(wide_field(), n)].concat()
    }),
    ("fields of nothing, and names that wait for them", |n| [again(wide_field(), n), again(b"\x06WIDENEXT".to_vec(), n)].concat()),
    ("a scope that moves with fields before their region", |n| {
        let inside = [again(wide_field(), n), plain_region(0)].concat();
        [when(int(1), join([device(*b"SOME", vec![]), vec![0x5B, 0x31]])), name(*b"ZZZZ", int(1)), scope(&p("\\SOME"), inside)].concat()
    }),
    ("scopes that mean something else later", |n| {
        let inside = again([&b"\x10\x0bSAME"[..], &[0x10, 5], b"SAME"].concat(), n);
        [device(*b"SAME", vec![]), device(*b"SOME", join([inside, device(*b"SAME", vec![])])), wide_field()].concat()
    }),
    ("fields on something that is no region", |n| {
        [again(name(*b"REG_", int(1)), n), again(wide_field(), n)].concat()
    }),
    ("the same name twice in the main table", |n| again(name(*b"SAME", int(1)), n)),
    ("buffers inside buffers", |n| {
        // Each one stands where the size of the one around it should be.
        let mut body = name(*b"DEEP", vec![]);
        let left = |at: usize| (n - at) * 5 - 1;
        for at in 0..n {
            let long = left(at);
            body.push(0x11);
            body.push(0xC0 | (long & 15) as u8);
            body.extend((long >> 4).to_le_bytes().iter().take(3));
        }
        body
    }),
    ("many ids in one device", |n| {
        let ids = again(eisa("PNP0C09"), 250);
        let list = [vec![0x12], package_length(ids.len() + 1), vec![250], ids].concat();
        system(device(*b"SAME", again(name(*b"_CID", list), n / 50)))
    }),
    ("texts without an end", |n| again([vec![0x10, 7], b"_SB_".to_vec(), vec![0x0D, 0x41]].concat(), n)),
    ("copies of the hub", |n| {
        let hub = device(*b"RHUB", join([adr(0), method(*b"_STA", 0, give(int(15)))]));
        system(join((0..n / 4).map(|n| device(own_name(n), hub.clone()))))
    }),
    ("questions about Windows", |n| method(*b"ASKS", 0, again(asks_for("Windows 2015"), n))),
    ("a long way up", |n| [again(vec![b'^'], n), b"_SB_".to_vec()].concat()),
];

/// PCs that together make every rule look at the tables.
fn curious_pcs(body: Vec<u8>) -> Vec<TestPc> {
    let hub = device(*b"RHUB", join([adr(0), method(*b"_STA", 0, give(int(15)))]));
    let members = [lpcb([]), device(*b"GFX0", adr(0x2_0000)), device(*b"XHC_", join([adr(0x14_0000), hub]))];
    let main = join([switch(), pci0(members), body]);
    let laptop = TestPc::laptop(CpuCodename::IceLakeU, main.clone()).igpu(GpuFamily::IceLake).bridge(0xA30D);
    let laptop = laptop.with(function("0000:00:14.0", 0x8086, 0x34ED, 0x0C_0330));
    let old = TestPc::desktop(CpuCodename::SandyBridge, main);
    vec![laptop, old.with(function("0000:00:16.0", 0x8086, 0x1E3A, 0x07_8000))]
}

fn time(shape: &Shape, count: usize) -> (usize, Duration) {
    let pcs = curious_pcs(shape.1(count));
    let size = pcs[0].tables[0].0.len();
    let start = Instant::now();
    pcs.iter().for_each(|pc| drop(pc.plan()));
    (size, start.elapsed())
}

/// Eight times the size may take about eight times as long. With a lookup that goes
/// through the whole list each time it would be 64 times. A busy computer can spoil
/// one measurement, but not three.
fn grows_evenly(shape: &Shape) {
    let (small, big) = (1000, 8000);
    let mut seen = Vec::new();
    for _ in 0..3 {
        let (before, after) = (time(shape, small).1, time(shape, big).1);
        if after < before * 20 + Duration::from_millis(100) {
            return;
        }
        seen.push((before, after));
    }
    panic!("{}: {seen:?}", shape.0);
}

#[test]
fn time_grows_with_the_size_1() {
    SHAPES.iter().step_by(3).for_each(grows_evenly);
}

#[test]
fn time_grows_with_the_size_2() {
    SHAPES.iter().skip(1).step_by(3).for_each(grows_evenly);
}

#[test]
fn time_grows_with_the_size_3() {
    SHAPES.iter().skip(2).step_by(3).for_each(grows_evenly);
}

#[test]
fn many_scopes_of_one_path_take_a_moment() {
    // Finding safety6: 480 KB took 14 seconds in an optimised build, and the time
    // grew with the square of the number of scopes.
    let table = dsdt(again([vec![0x10, 5], b"_SB_".to_vec()].concat(), 80_000));
    let start = Instant::now();
    assert_eq!(started_through_opencore(&[table], Tri::Unknown), Tri::Unknown);
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
}

#[test]
fn a_million_buffers_inside_each_other_do_not_fill_the_stack() {
    let (_, body) = SHAPES.iter().find(|shape| shape.0 == "buffers inside buffers").unwrap();
    for pc in curious_pcs(body(1_500_000)) {
        assert!(!pc.plan().results.is_empty());
    }
}

#[test]
fn many_drives_behind_one_controller_take_a_moment() {
    let slot = device(*b"RP01", join([adr(1), device(*b"PXSX", adr(0))]));
    let mut pc = TestPc::desktop(CpuCodename::CoffeeLakeS, pci0([lpcb([clock()]), slot])).bridge(0xA2C9);
    let mut controller = function("0000:01:00.0", 0x144D, 0xA808, 0x01_0802);
    let place = AcpiLocation { path: "\\_SB.PCI0.RP01".parse().unwrap(), below: vec![(0, 0)] };
    controller.acpi = Some(place);
    for n in 0..20_000u32 {
        let own = format!("0000:{:02x}:{:02x}.{}", 16 + n / 256, n / 8 % 32, n % 8);
        let mut drive = Drive::new(key(&own), "Test drive");
        drive.controller = Some(controller.key.clone());
        pc.resolved.disable.push(DisableRequest {
            device: drive.key.clone(),
            why: MessageKey::from_static("test"),
            mandatory: true,
            carried_out_by: Carrier::Acpi,
        });
        pc.profile.drives.push(drive);
    }
    let pc = pc.with(controller);
    let start = Instant::now();
    let plan = pc.plan();
    assert!(files(&plan).contains(&"HIDE-NVME"));
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
}

#[test]
fn planning_can_be_stopped_at_any_time() {
    let pcs = curious_pcs(devices(20_000, "PNP0C50"));
    let input = AcpiInput {
        tables: &pcs[0].tables,
        source: pcs[0].source,
        direct_start_confirmed: false,
        profile: &pcs[0].profile,
        resolved: &pcs[0].resolved,
        model: None,
        asked: Default::default(),
        pretend_network: None,
    };
    assert_eq!(plan_unless(&input, &|| false), Some(crate::plan(&input)));
    let asked = Cell::new(0usize);
    for limit in [1, 2, 1000, 25_000, 70_000, 150_000] {
        asked.set(0);
        // Yes only once. Half a plan must not get out even if the answer changes back.
        let stopped = || asked.replace(asked.get() + 1) == limit;
        assert_eq!(plan_unless(&input, &stopped), None, "{limit}");
        assert_eq!(asked.get(), limit + 1);
    }
}

/// Not a check, only numbers for a person: `cargo test --release measure -- --ignored --nocapture`.
#[test]
#[ignore = "prints a table and takes long"]
fn measure() {
    let max: usize = std::env::var("GROWTH_MAX").ok().and_then(|n| n.parse().ok()).unwrap_or(40_000);
    for shape in &SHAPES {
        print!("{:42}", shape.0);
        for count in [max / 8, max / 4, max / 2, max] {
            let (size, time) = time(shape, count);
            print!(" {:5} KB {:7.3} s", size >> 10, time.as_secs_f64());
        }
        println!();
    }
}
