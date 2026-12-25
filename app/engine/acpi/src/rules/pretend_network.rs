//! A network port that is not there (R5.26). The App Store and iMessage ask for the address of a
//! built-in port. A PC without one that macOS can use gets this one, with the driver NullEthernet.

use hackbook_types::{Evidence, Tri};

use super::Part;
use crate::aml::writer::{buffer, device, dsm_query, give, join, macos_only, method, name, package, scope, text};
use crate::aml::Path;
use crate::pc::Pc;

const RULE: &str = "06.R5.26";
const NAME: &[u8; 4] = b"HKNE";

/// `address` is the one that the Mac's ROM value has too. `None` if the PC has a card of its own.
pub(crate) fn rule(pc: &Pc, address: Option<[u8; 6]>) -> Part {
    let Some(address) = address else {
        return Part::not_needed(RULE, "acpi.reason.ownNetwork");
    };
    if pc.ns.exists(&Pc::system_path(NAME)) != Tri::No {
        return Part::failed(RULE, false, "acpi.reason.nameNotCertain", "acpi.optionalLeftOut");
    }
    // macOS reads texts of device properties as bytes with a zero at the end.
    let words = |value: &str| buffer(&[value.as_bytes(), &[0]].concat());
    let properties = vec![
        text("built-in"), buffer(&[0]),
        text("IOName"), text("ethernet"),
        text("name"), words("ethernet"),
        text("model"), words("Pretended network port"),
        text("device_type"), words("ethernet"),
    ];
    let members = [
        // The driver looks for this id, and asks `MAC` for the address.
        name(*b"_HID", text("NULE0000")),
        name(*b"MAC_", buffer(&address)),
        method(*b"_DSM", 4, join([dsm_query(), give(package(properties))])),
        macos_only(15),
    ];
    let body = scope(&Path(vec![*b"_SB_"]), device(*NAME, join(members)));
    let part = Part::made(RULE, "acpi.reason.networkPretended", Evidence::ReferenceOnly);
    part.table(pc, "NETWORK", "NETWORK", 0, "A pretended network port for the driver NullEthernet", body)
}
