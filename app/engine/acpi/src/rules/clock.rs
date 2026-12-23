//! The system clock (R5.4). macOS needs the old clock `PNP0B00`. Many newer PCs
//! switch it off and offer `ACPI000E` instead. The tables decide, never the chipset.

use hackbook_types::{Evidence, Message, Tri};

use super::{place, Part};
use crate::aml::eval::is_present;
use crate::aml::reader::Kind;
use crate::aml::writer::{buffer, device, eisa, in_macos, int, join, macos_only, method, name, scope, when};
use crate::aml::Path;
use crate::pc::Pc;

const RULE: &str = "06.R5.4";

pub(crate) fn rule(pc: &Pc) -> Part {
    let clocks = pc.ns.devices_with(&["PNP0B00"]);
    let has_new_clock = !pc.ns.devices_with(&["ACPI000E"]).is_empty();
    let certain = |id: &&_| pc.ns.fixed(**id).is_some();
    let states: Vec<Tri> = clocks.iter().filter(certain).map(|id| is_present(pc.ns, *id, &[])).collect();
    if states.contains(&Tri::Yes) {
        return Part::not_needed(RULE, "acpi.reason.clockWorks");
    }
    if let Some(part) = switch_on(pc, &clocks) {
        return part;
    }
    let maybe_hidden = pc.ns.may_mention("PNP0B00");
    if clocks.is_empty() && !maybe_hidden {
        return fake(pc, "acpi.reason.clockMissing", Evidence::ReferenceOnly);
    }
    if has_new_clock {
        let part = fake(pc, "acpi.reason.clockOff", Evidence::Verified);
        return if part.table.is_some() { part.notice(Message::warning("acpi.clockAdded")) } else { part };
    }
    // Every old clock is certainly off, and there is no new one. macOS would have none.
    if !maybe_hidden && states.len() == clocks.len() && states.iter().all(|state| state.is_no()) {
        return fake(pc, "acpi.reason.clockOff", Evidence::Uncertain);
    }
    Part::not_needed(RULE, "acpi.reason.clockNotCertain").evidence(Evidence::Uncertain)
}

/// The firmware has a switch between the two clocks, named `STAS`. We set it for macOS.
fn switch_on(pc: &Pc, clocks: &[crate::aml::reader::PathId]) -> Option<Part> {
    let switch = pc.ns.id(&Path(vec![*b"STAS"]))?;
    let mut objects = pc.ns.at(switch);
    let object = objects.next().filter(|node| !node.conditional)?;
    let writable = matches!(object.kind, Kind::Field { .. } | Kind::Name) && objects.next().is_none();
    let works = |id: &crate::aml::reader::PathId| {
        pc.ns.fixed(*id).is_some() && is_present(pc.ns, *id, &[(switch, 1)]).is_yes()
    };
    if !writable || !clocks.iter().any(works) || !pc.is_free(&Path(vec![*b"_INI"])) {
        return None;
    }
    let set = [vec![0x70], int(1), b"STAS".to_vec()].concat();
    let body = scope(&Path::default(), method(*b"_INI", 0, when(in_macos(), set)));
    let part = Part::made(RULE, "acpi.reason.clockSwitched", Evidence::Verified).essential(true);
    Some(part.table(pc, "AWAC", "AWACSTAS", 0, "Switches the system clock on for macOS", body))
}

/// A clock device that only macOS sees.
fn fake(pc: &Pc, reason: &'static str, evidence: Evidence) -> Part {
    let failed = |reason| Part::failed(RULE, true, reason, "acpi.clock");
    let Some(lpc) = pc.lpc else { return failed("acpi.reason.noLpc") };
    let free = [b"RTC0", b"RTC1", b"RTC2"].into_iter().find(|name| pc.is_free(&pc.child_path(lpc.path, name)));
    let Some(own) = free else { return failed("acpi.reason.nameNotCertain") };
    // Ports 0x70 to 0x77, interrupt 8, end tag.
    let resources = [0x47, 0x01, 0x70, 0x00, 0x70, 0x00, 0x01, 0x08, 0x22, 0x00, 0x01, 0x79, 0x00];
    let members = [name(*b"_HID", eisa("PNP0B00")), name(*b"_CRS", buffer(&resources)), macos_only(15)];
    let body = scope(&place(pc, lpc.path), device(*own, join(members)));
    let evidence = if lpc.by_name_only { Evidence::Uncertain } else { evidence };
    Part::made(RULE, reason, evidence).essential(true).table(pc, "RTC0", "RTC0", 0, "System clock for macOS", body)
}
