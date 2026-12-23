//! Workstation boards list bridges for processor sockets that they do not have (R5.14).
//! macOS from Big Sur on stops when it meets one. The firmware has a variable, `PRBM`,
//! that says which sockets are in use, and with 0 all of these bridges are gone.

use hackbook_types::{Evidence, MacRelease};

use super::{place, Part};
use crate::aml::reader::Kind;
use crate::aml::writer::{in_macos, int, method, scope, when};
use crate::aml::Path;
use crate::pc::Pc;

const RULE: &str = "06.R5.14";

pub(crate) fn rule(pc: &Pc) -> Part {
    let old_release = pc.resolved.target.release < MacRelease::BigSur;
    if old_release || !pc.profile.cpu.is_hedt().is_yes() {
        return Part::not_needed(RULE, "acpi.reason.socketsNotAffected");
    }
    let failed = |reason| Part::failed(RULE, true, reason, "acpi.sockets");
    let bridge = Pc::system_path(b"UNC0");
    let Some(id) = pc.ns.id(&bridge).filter(|id| pc.ns.fixed(*id).is_some()) else {
        return if pc.is_free(&bridge) {
            Part::not_needed(RULE, "acpi.reason.socketsNotAffected")
        } else {
            failed("acpi.reason.nameNotCertain")
        };
    };
    // Without the variable, or with a start routine of its own, nobody knows what to write.
    let writable = pc.ns.id(&Path(vec![*b"PRBM"])).is_some_and(|variable| {
        let mut objects = pc.ns.at(variable);
        let fits = |node: &crate::aml::reader::Node| !node.conditional && matches!(node.kind, Kind::Field { .. } | Kind::Name);
        objects.next().is_some_and(fits) && objects.next().is_none()
    });
    if !writable {
        return failed("acpi.reason.noSafePattern");
    }
    if !pc.is_free(&pc.child_path(id, b"_INI")) {
        return failed("acpi.reason.nameNotCertain");
    }
    // Store (Zero, \PRBM)
    let set = [vec![0x70], int(0), b"\\PRBM".to_vec()].concat();
    let body = scope(&place(pc, id), method(*b"_INI", 0, when(in_macos(), set)));
    Part::made(RULE, "acpi.reason.socketsOff", Evidence::Verified).essential(true).table(
        pc,
        "UNC",
        "UNC",
        0,
        "Hides the sockets that this board does not have",
        body,
    )
}
