//! Lets a PC stay asleep that wakes up at once (R5.20). Only for a person who asks for it, because
//! the keyboard and the mouse can't wake the PC then either.

use hackbook_types::Evidence;

use super::usb_hub::renamed;
use super::Part;
use crate::aml::reader::{Kind, ROOT};
use crate::aml::writer::{arg, give, in_macos, int, join, method, package, path, scope, store, when};
use crate::aml::{Path, Seg};
use crate::pc::Pc;

const RULE: &str = "06.R5.20";
/// Methods that tell which event wakes the PC, and their new names.
const ANSWERS: [(&Seg, &Seg); 2] = [(b"GPRW", b"XPRW"), (b"UPRW", b"YPRW")];
/// The events of USB, the network and sound.
const EVENTS: [u64; 2] = [0x6D, 0x0D];
/// Switches of the firmware: waking by USB and by the network.
const SWITCHES: [&Seg; 2] = [b"USWE", b"WOLE"];

/// Nobody has asked for it. The hints say whether it would be possible.
pub(crate) fn not_asked() -> Part {
    Part::not_needed(RULE, "acpi.reason.notAsked")
}

pub(crate) fn rule(pc: &Pc) -> Part {
    let mut renames = Vec::new();
    let mut body = Vec::new();
    for (old, new) in ANSWERS {
        let mut nodes = pc.ns.id(&Path(vec![*old])).into_iter().flat_map(|id| pc.ns.at(id));
        if !nodes.any(|node| matches!(node.kind, Kind::Method { arguments: 2 })) {
            continue;
        }
        let comment = format!("{} to {}", String::from_utf8_lossy(old), String::from_utf8_lossy(new));
        let Some(rename) = renamed(pc, ROOT, old, new, &comment) else {
            return Part::failed(RULE, false, "acpi.reason.noSafePattern", "acpi.wakesAlone");
        };
        renames.push(rename);
        // The second number is the deepest sleep that the event ends. 0 means none.
        let asks = |event: u64| [vec![0x93, arg(0)], int(event)].concat();
        let never = EVENTS.map(|event| when(asks(event), give(package(vec![int(event), int(0)]))));
        let own = give([path(&Path(vec![*new])), vec![arg(0), arg(1)]].concat());
        body.push(method(*old, 2, join([when(in_macos(), join(never)), own])));
    }
    let off = SWITCHES.into_iter().filter(|name| {
        let mut nodes = pc.ns.id(&Path(vec![**name])).into_iter().flat_map(|id| pc.ns.at(id));
        nodes.next().is_some_and(|node| matches!(node.kind, Kind::Field { .. }) && !node.conditional) && nodes.next().is_none()
    });
    let off: Vec<_> = off.map(|name| store(int(0), path(&Path(vec![*name])))).collect();
    if !off.is_empty() {
        body.push(when(in_macos(), join(off)));
    }
    if body.is_empty() {
        return Part::not_needed(RULE, "acpi.reason.noWakeEvents");
    }
    let part = Part::made(RULE, "acpi.reason.staysAsleep", Evidence::ReferenceOnly);
    Part { renames, ..part }.table(pc, "PRW", "PRW", 0, "Stops USB devices from waking the PC", scope(&Path::default(), join(body)))
}
