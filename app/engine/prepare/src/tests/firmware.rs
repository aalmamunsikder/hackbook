//! Made-up ACPI tables, byte by byte. No real PC has them.

use hackbook_acpi::{RawTable, TableSource};

use crate::tables::PcTables;

type Seg = [u8; 4];

/// A thing with a length in front, as AML writes it.
fn sized(op: &[u8], body: Vec<u8>) -> Vec<u8> {
    let length = if body.len() < 63 {
        vec![body.len() as u8 + 1]
    } else if body.len() < 4000 {
        let all = body.len() + 2;
        vec![0x40 | (all & 15) as u8, (all >> 4) as u8]
    } else {
        panic!("too long for a test table")
    };
    [op, &length, &body].concat()
}

fn int(value: u32) -> Vec<u8> {
    if value < 2 { vec![value as u8] } else { [&[0x0C][..], &value.to_le_bytes()].concat() }
}

fn text(value: &str) -> Vec<u8> {
    [&[0x0D], value.as_bytes(), &[0]].concat()
}

/// `PNP0A08` as a number.
fn eisa(id: &str) -> Vec<u8> {
    let bytes = id.as_bytes();
    let letters = bytes[..3].iter().fold(0_u32, |sum, b| sum << 5 | u32::from(b - 0x40));
    int((letters << 16 | u32::from_str_radix(&id[3..], 16).unwrap()).swap_bytes())
}

fn name(name: &Seg, value: Vec<u8>) -> Vec<u8> {
    [&[0x08], &name[..], &value].concat()
}

fn device(name: &Seg, members: &[Vec<u8>]) -> Vec<u8> {
    sized(&[0x5B, 0x82], [name.to_vec(), members.concat()].concat())
}

fn system_bus(body: Vec<u8>) -> Vec<u8> {
    sized(&[0x10], [b"\\_SB_".to_vec(), body].concat())
}

fn hid(id: &str) -> Vec<u8> {
    name(b"_HID", eisa(id))
}

fn adr(address: u32) -> Vec<u8> {
    name(b"_ADR", int(address))
}

fn processors(count: u8) -> Vec<u8> {
    let one = |n: u8| sized(&[0x5B, 0x83], vec![b'P', b'R', b'0', b'0' + n, n, 0x10, 0x18, 0, 0, 6]);
    system_bus((0..count).flat_map(one).collect())
}

/// The bridge with the clock, and a real embedded controller for a laptop.
fn bridge(name: &Seg, address: u32, controller: bool) -> Vec<u8> {
    let mut members = vec![adr(address), device(b"RTC_", &[hid("PNP0B00")])];
    if controller {
        members.push(device(b"H_EC", &[hid("PNP0C09")]));
    }
    device(name, &members)
}

pub fn table(signature: &[u8; 4], body: Vec<u8>) -> Vec<u8> {
    let length = (36 + body.len()) as u32;
    let mut bytes = [
        &signature[..],
        &length.to_le_bytes(),
        &[2, 0],
        b"FAKEPC",
        b"MADE UP ",
        &1_u32.to_le_bytes(),
        b"TEST",
        &1_u32.to_le_bytes(),
        &body,
    ]
    .concat();
    bytes[9] = bytes.iter().fold(0_u8, |sum, b| sum.wrapping_add(*b)).wrapping_neg();
    bytes
}

fn dsdt(processors: Vec<u8>, devices: &[Vec<u8>]) -> Vec<u8> {
    let head = [hid("PNP0A08"), name(b"_CID", eisa("PNP0A03"))];
    let root = device(b"PCI0", &[&head[..], devices].concat());
    table(b"DSDT", [processors, system_bus(root)].concat())
}

fn live(tables: Vec<Vec<u8>>) -> PcTables {
    PcTables { tables: tables.into_iter().map(RawTable).collect(), source: TableSource::LivePc }
}

pub fn intel_desktop() -> PcTables {
    live(vec![dsdt(processors(6), &[bridge(b"LPCB", 0x1F_0000, false)])])
}

/// The same with a method that lets USB wake the PC, as many mainboards have it.
pub fn intel_desktop_that_wakes() -> PcTables {
    let answer = sized(&[0x12], vec![2, 0x0A, 1, 0x0A, 4]);
    let method = sized(&[0x14], [&b"GPRW"[..], &[2, 0xA4], &answer].concat());
    live(vec![dsdt([method, processors(6)].concat(), &[bridge(b"LPCB", 0x1F_0000, false)])])
}

/// The same with a slot for a second NVMe drive. `own` says that the maker did something with it.
pub fn intel_desktop_with_slot(own: bool) -> PcTables {
    let method = sized(&[0x14], [b"_DSM".to_vec(), vec![4, 0xA4, 0]].concat());
    let drive = device(b"PXSX", &[adr(0), if own { method } else { Vec::new() }]);
    let slot = device(b"RP05", &[adr(0x1C_0004), drive]);
    live(vec![dsdt(processors(6), &[bridge(b"LPCB", 0x1F_0000, false), slot])])
}

pub fn amd_desktop() -> PcTables {
    live(vec![dsdt(processors(6), &[bridge(b"SBRG", 0x14_0003, false)])])
}

pub fn ice_lake_laptop() -> PcTables {
    let touchpad = device(b"TPD0", &[name(b"_HID", text("TEST0001")), name(b"_CID", eisa("PNP0C50"))]);
    let devices = [
        bridge(b"LPCB", 0x1F_0000, true),
        device(b"GFX0", &[adr(0x2_0000)]),
        device(b"XHC_", &[adr(0x14_0000), device(b"RHUB", &[adr(0)])]),
        touchpad,
    ];
    live(vec![dsdt(processors(4), &devices)])
}
