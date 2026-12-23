//! What the driver BigSurface looks for on Microsoft Surface PCs: a charger and a battery that it
//! can report to, a light sensor, and the controller behind the touch screen.

use hackbook_types::Evidence;

use super::{place, Part};
use crate::aml::writer::{arg, device, give, int, join, macos_only, method, name, package, path, scope, text};
use crate::aml::{Path, Seg};
use crate::pc::Pc;

const RULE: &str = "06.R5.15";
/// Where the controller of the touch screen is: 00:16.4.
const TOUCH: u64 = 0x0016_0004;

pub(crate) fn rule(pc: &Pc) -> Part {
    if !pc.profile.board.is_surface() {
        return Part::not_needed(RULE, "acpi.reason.noSurface");
    }
    let failed = |reason| Part::failed(RULE, false, reason, "acpi.surface");
    if ![b"ADP0", b"BAT0", b"ALS0"].into_iter().all(|own| pc.is_free(&Pc::system_path(own))) {
        return failed("acpi.reason.nameNotCertain");
    }
    let mut body = scope(&Path(vec![*b"_SB_"]), join([charger(), battery(), sensor()]));
    // Models without this place have no such screen, and the rest still helps them.
    if let Some(root) = pc.root.filter(|root| pc.is_address_free(*root, TOUCH) && pc.is_free(&pc.child_path(*root, b"IPTS"))) {
        let members = [name(*b"_ADR", int(TOUCH)), macos_only(15)];
        body.extend(scope(&place(pc, root), device(*b"IPTS", join(members))));
    }
    Part::made(RULE, "acpi.reason.surface", Evidence::ReferenceOnly).table(pc, "SURFACE", "SURFACE", 0, "Battery, charger and touch screen of a Surface", body)
}

/// `Store (Arg0, <name>)`
fn keep(own: &Seg) -> Vec<u8> {
    [&[0x70, arg(0)], &own[..]].concat()
}

fn charger() -> Vec<u8> {
    let own = Pc::system_path(b"ADP0");
    // Notify (ADP0, 0x80): the state has changed.
    let changed = [vec![0x86], path(&own), int(0x80)].concat();
    let members = [
        name(*b"_HID", text("ACPI0003")),
        name(*b"SPSR", int(0)),
        method(*b"XPSR", 1, join([keep(b"SPSR"), changed])),
        method(*b"_PSR", 0, give(b"SPSR".to_vec())),
        name(*b"_PCL", package(vec![path(&Path(vec![*b"_SB_"]))])),
        macos_only(15),
    ];
    device(*b"ADP0", join(members))
}

fn battery() -> Vec<u8> {
    let members = [
        name(*b"_HID", crate::aml::writer::eisa("PNP0C0A")),
        name(*b"_UID", int(0)),
        name(*b"_PCL", package(vec![path(&Path(vec![*b"_SB_"]))])),
        macos_only(31),
    ];
    device(*b"BAT0", join(members))
}

fn sensor() -> Vec<u8> {
    let step = |percent, light| package(vec![int(percent), int(light)]);
    let members = [
        name(*b"_HID", text("ACPI0008")),
        name(*b"_CID", text("smc-als")),
        name(*b"_ALI", int(300)),
        name(*b"_ALR", package(vec![step(70, 0), step(73, 10), step(85, 80), step(100, 300), step(150, 1000)])),
        method(*b"XALI", 1, keep(b"_ALI")),
        macos_only(15),
    ];
    device(*b"ALS0", join(members))
}
