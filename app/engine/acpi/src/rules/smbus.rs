//! The device that Apple's driver for the small internal bus looks for (R5.16). It only makes the
//! PC more like a Mac: macOS also starts without it. A touchpad on that bus needs it more.

use hackbook_types::{CpuVendor, Evidence};

use super::{place, Part};
use crate::aml::writer::{device, int, join, macos_only, name, scope, text};
use crate::pc::{Pc, INTEL};

const RULE: &str = "06.R5.16";

pub(crate) fn rule(pc: &Pc) -> Part {
    if pc.cpu_vendor() != CpuVendor::Intel {
        return Part::not_needed(RULE, "acpi.reason.busOnlyForIntel");
    }
    // Up to the 9 series it is function 3, then 4.
    let is_bus = |f: &&hackbook_types::PciFunction| f.id.vendor == INTEL && f.class.is_some_and(|class| class.base_and_sub() == 0x0C05);
    let Some(function) = [3, 4].into_iter().find_map(|number| pc.function_at(0x1f, number).filter(is_bus)) else {
        return Part::not_needed(RULE, "acpi.reason.busNotSeen");
    };
    // VoodooRMI and VoodooSMBus want the bus for themselves, and no properties of others on it.
    if pc.is_laptop() && hackbook_kexts::needs_smbus(pc.profile) {
        return Part::not_needed(RULE, "acpi.reason.busForTouchpad");
    }
    let Some(bus) = pc.locate(function) else { return Part::not_needed(RULE, "acpi.reason.busNotSeen") };
    if !pc.is_free(&pc.child_path(bus, b"BUS0")) || !pc.is_address_free(bus, 0) {
        return Part::present(RULE, "acpi.reason.busPresent");
    }
    let members = [name(*b"_CID", text("smbus")), name(*b"_ADR", int(0)), macos_only(15)];
    let body = scope(&place(pc, bus), device(*b"BUS0", join(members)));
    Part::made(RULE, "acpi.reason.busAdded", Evidence::ReferenceOnly).table(pc, "BUS0", "BUS0", 0, "Internal bus for macOS", body)
}
