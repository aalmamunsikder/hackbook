//! The system clock (R5.4). macOS needs the old clock `PNP0B00`. Many newer PCs
//! switch it off and offer `ACPI000E` instead. The tables decide, never the chipset.

use hackbook_types::{CpuGeneration, Evidence, MacRelease, Message, Tri};

use super::usb_hub::{answers, with_own_status};
use super::{place, resources, Part};
use crate::aml::eval::is_present;
use crate::aml::reader::{Kind, PathId, Value};
use crate::aml::writer::{buffer, device, eisa, in_macos, int, join, macos_only, method, name, scope, status, when};
use crate::aml::Path;
use crate::pc::Pc;

const RULE: &str = "06.R5.4";

pub(crate) fn rule(pc: &Pc) -> Part {
    let clocks = pc.ns.devices_with(&["PNP0B00"]);
    let has_new_clock = !pc.ns.devices_with(&["ACPI000E"]).is_empty();
    let certain = |id: &&_| pc.ns.fixed(**id).is_some();
    let states: Vec<Tri> = clocks.iter().filter(certain).map(|id| is_present(pc.ns, *id, &[])).collect();
    if pc.resolved.target.release >= MacRelease::BigSur {
        if let Some(part) = whole_range(pc, &clocks, has_new_clock) {
            return part;
        }
    }
    if states.contains(&Tri::Yes) {
        return Part::not_needed(RULE, "acpi.reason.clockWorks");
    }
    if let Some(part) = switch_on(pc, &clocks) {
        return part;
    }
    // Code decides about the only clock, and we don't know how.
    if let (false, [clock], [Tri::Unknown]) = (has_new_clock, &clocks[..], &states[..]) {
        if let Some((body, rename)) = answers(pc, *clock, 15) {
            let part = Part::made(RULE, "acpi.reason.clockForced", Evidence::ReferenceOnly).essential(true);
            let part = Part { renames: rename.into_iter().collect(), ..part };
            return part.table(pc, "RTC0", "RTC0", 0, "System clock for macOS", body);
        }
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

/// Boards for these large processors forget some ports of the clock, and macOS from Big Sur on
/// stops because of that.
pub(super) fn workstation(pc: &Pc) -> bool {
    use CpuGeneration as G;
    let affected = matches!(pc.generation(), G::Haswell | G::Broadwell | G::Skylake | G::KabyLake | G::CascadeLake);
    affected && pc.profile.cpu.is_hedt().is_yes()
}

/// A clock with all ports instead of one with a gap. `None` if the usual way is right.
fn whole_range(pc: &Pc, clocks: &[PathId], has_new_clock: bool) -> Option<Part> {
    if !workstation(pc) {
        // Other boards may have few ports, but nothing missing between them.
        let [clock] = clocks else { return None };
        let gap = ports(pc, *clock).map(|ports| ports.checked_shr(ports.trailing_zeros()).unwrap_or(0)).is_some_and(|ports| ports & ports.wrapping_add(1) != 0);
        if !gap || has_new_clock || !is_present(pc.ns, *clock, &[]).is_yes() {
            return None;
        }
        let part = another(pc, clocks).filter(|part| part.table.is_some())?;
        return Some(part.evidence(Evidence::ReferenceOnly).essential(false));
    }
    let whole = |id: &PathId| ports(pc, *id).is_some_and(|ports| ports == 0xff);
    if clocks.is_empty() || clocks.iter().any(whole) {
        return None;
    }
    // Beside a new clock, the old one is off already.
    if has_new_clock { Some(fake(pc, "acpi.reason.clockGap", Evidence::Verified)) } else { another(pc, clocks) }
}

/// Our own clock instead of the only one of the firmware.
fn another(pc: &Pc, clocks: &[PathId]) -> Option<Part> {
    let mut part = fake(pc, "acpi.reason.clockGap", Evidence::Verified);
    if part.table.is_none() {
        return Some(part);
    }
    let failed = |reason| Some(Part::failed(RULE, true, reason, "acpi.clock"));
    let [clock] = clocks else { return failed("acpi.reason.noSafePattern") };
    if pc.ns.fixed(*clock).is_none() {
        return failed("acpi.reason.noSafePattern");
    }
    let off = match pc.has_member(*clock, b"_STA") {
        Tri::No => status(int(0), int(15)),
        Tri::Yes => match with_own_status(pc, *clock, "Status of the old clock to XSTA") {
            Some((body, rename)) => {
                part.renames.push(rename);
                body
            }
            None => return failed("acpi.reason.noSafePattern"),
        },
        Tri::Unknown => return failed("acpi.reason.nameNotCertain"),
    };
    let body = join([scope(&place(pc, *clock), off), new_clock(pc)?]);
    Some(part.table(pc, "RTC0", "RTC0", 0, "System clock for macOS", body))
}

/// Which of the ports 0x70 to 0x77 the clock has, one bit for each. `None` if the tables
/// don't say it plainly.
pub(super) fn ports(pc: &Pc, clock: PathId) -> Option<u8> {
    let mut nodes = pc.ns.at(pc.ns.child(clock, b"_CRS")?);
    let node = nodes.next().filter(|node| !node.conditional)?;
    let Value::Buffer(area) = &node.value else { return None };
    let data = pc.ns.bytes(node.table).get(area.clone())?;
    let mut found = 0;
    for (tag, item) in resources(data) {
        // A range of ports.
        if let (0x47, Some([_, low, 0, high, 0, _, length])) = (tag, data.get(item)) {
            if low == high {
                let ports = (0..*length).filter_map(|step| low.checked_add(step)).filter(|port| (0x70..0x78).contains(port));
                ports.for_each(|port| found |= 1 << (port - 0x70));
            }
        }
    }
    Some(found)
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
    let Some(body) = new_clock(pc) else { return failed("acpi.reason.nameNotCertain") };
    let evidence = if lpc.by_name_only { Evidence::Uncertain } else { evidence };
    Part::made(RULE, reason, evidence).essential(true).table(pc, "RTC0", "RTC0", 0, "System clock for macOS", body)
}

/// The device itself, under the first free name.
fn new_clock(pc: &Pc) -> Option<Vec<u8>> {
    let lpc = pc.lpc?;
    let own = [b"RTC0", b"RTC1", b"RTC2"].into_iter().find(|name| pc.is_free(&pc.child_path(lpc.path, name)))?;
    // Ports 0x70 to 0x77, interrupt 8, end tag.
    let resources = [0x47, 0x01, 0x70, 0x00, 0x70, 0x00, 0x01, 0x08, 0x22, 0x00, 0x01, 0x79, 0x00];
    let members = [name(*b"_HID", eisa("PNP0B00")), name(*b"_CRS", buffer(&resources)), macos_only(15)];
    Some(scope(&place(pc, lpc.path), device(*own, join(members))))
}
