//! The management engine device (R5.8), for boards of one generation with a
//! processor of the other: Sandy Bridge on 7 series, or Ivy Bridge on 6 series.

use hackbook_types::{CpuGeneration, Evidence, PciId};

use super::{place, Part};
use crate::aml::writer::{device, int, join, macos_only, name, scope};
use crate::pc::{Pc, INTEL};

const RULE: &str = "06.R5.8";
const ADDRESS: u64 = 0x0016_0000;

pub(crate) fn rule(pc: &Pc) -> Part {
    let other_chipset = match pc.generation() {
        CpuGeneration::SandyBridge => 0x1E3A,
        CpuGeneration::IvyBridge => 0x1C3A,
        _ => return Part::not_needed(RULE, "acpi.reason.imeiOnlyForOlder"),
    };
    let known = [PciId::new(INTEL, 0x1E3A), PciId::new(INTEL, 0x1C3A)];
    let found = pc.profile.pci.iter().find(|f| known.contains(&f.id));
    match found.or_else(|| pc.function_at(0x16, 0)) {
        Some(function) if function.id == PciId::new(INTEL, other_chipset) => {}
        Some(_) => return Part::not_needed(RULE, "acpi.reason.imeiMatches"),
        None => return Part::not_needed(RULE, "acpi.reason.imeiNotSeen").evidence(Evidence::Uncertain),
    }
    let failed = |reason| Part::failed(RULE, false, reason, "acpi.graphicsHelper");
    let Some(root) = pc.root else { return failed("acpi.reason.noPciRoot") };
    let names = [b"IMEI", b"HECI", b"MEI_"].map(|name| pc.has_member(root, name));
    if !pc.is_address_free(root, ADDRESS) || names.iter().any(|state| state.is_yes()) {
        return Part::present(RULE, "acpi.reason.imeiPresent");
    }
    if names.iter().any(|state| state.is_unknown()) {
        return failed("acpi.reason.nameNotCertain");
    }
    let members = join([name(*b"_ADR", int(ADDRESS)), macos_only(15)]);
    let body = scope(&place(pc, root), device(*b"IMEI", members));
    Part::made(RULE, "acpi.reason.imeiAdded", Evidence::Verified).table(
        pc,
        "IMEI",
        "IMEI",
        0,
        "Management engine device for macOS",
        body,
    )
}
