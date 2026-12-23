//! The power controller of 300-series boards (R5.5). Without it, macOS can't store
//! its start-up settings there. The PCI id decides, not the name on the box.

use hackbook_types::{ChipsetClass, CpuGeneration, Evidence, PciId, Tri};

use super::{place, Part};
use crate::aml::writer::{buffer, device, eisa, join, macos_only, name, scope};
use crate::pc::{Pc, INTEL};

const RULE: &str = "06.R5.5";
const NAME: &[u8; 4] = b"PMCR";

pub(crate) fn rule(pc: &Pc) -> Part {
    let (essential, evidence) = match pc.lpc_id() {
        Some(PciId { vendor: INTEL, device: 0xA303..=0xA30A }) => (true, Evidence::Verified),
        // QM370, HM370 and CM246. Sources disagree on HM370.
        Some(PciId { vendor: INTEL, device: 0xA30C..=0xA30E }) => (false, Evidence::Uncertain),
        // B365 and H310C are older chips with a new name. Dortania disagrees on B365.
        Some(PciId { vendor: INTEL, device: 0xA2CA | 0xA2CC }) => {
            return Part::not_needed(RULE, "acpi.reason.pmcOtherChipset").evidence(Evidence::Uncertain);
        }
        Some(_) => return Part::not_needed(RULE, "acpi.reason.pmcOtherChipset"),
        None => {
            let class = pc.profile.board.chipset.value().map(|chipset| chipset.class).unwrap_or_default();
            let maybe = class == ChipsetClass::Intel300
                || (class == ChipsetClass::Unknown && pc.generation() == CpuGeneration::CoffeeLake);
            return if maybe {
                Part::failed(RULE, false, "acpi.reason.pmcNotCertain", "acpi.nvram")
            } else {
                Part::not_needed(RULE, "acpi.reason.pmcOtherChipset")
            };
        }
    };
    let failed = |reason| Part::failed(RULE, essential, reason, "acpi.nvram");
    let Some(lpc) = pc.lpc else { return failed("acpi.reason.noLpc") };
    match pc.has_member(lpc.path, NAME) {
        Tri::No => {}
        Tri::Yes => return Part::present(RULE, "acpi.reason.pmcPresent"),
        Tri::Unknown => return failed("acpi.reason.nameNotCertain"),
    }
    // Memory from 0xFE000000, 0x10000 bytes, readable and writable. Then the end tag.
    let resources = [0x86, 0x09, 0x00, 0x01, 0x00, 0x00, 0x00, 0xFE, 0x00, 0x00, 0x01, 0x00, 0x79, 0x00];
    let members = [name(*b"_HID", eisa("APP9876")), macos_only(11), name(*b"_CRS", buffer(&resources))];
    let body = scope(&place(pc, lpc.path), device(*NAME, join(members)));
    Part::made(RULE, "acpi.reason.pmcAdded", evidence).essential(essential).table(
        pc,
        "PMC",
        "PMCR",
        0x1000,
        "Power controller for macOS",
        body,
    )
}
