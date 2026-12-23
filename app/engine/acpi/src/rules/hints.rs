//! Facts from the tables for the kext and config crates (R5.13 and 2.2).

use hackbook_types::{AcpiHints, Evidence, Tri};

use super::Part;
use crate::aml::eval::is_present;
use crate::aml::reader::{Kind, Namespace, PathId};
use crate::pc::Pc;

/// Everything that does not depend on the outcome of a rule.
pub(crate) fn hints(pc: &Pc) -> AcpiHints {
    let path = |id: Option<PathId>| id.and_then(|id| pc.ns.acpi_path(id));
    let mut xhci: Vec<_> = pc.xhci().into_iter().filter_map(|(_, id)| pc.ns.acpi_path(id)).collect();
    xhci.sort();
    xhci.dedup();
    AcpiHints {
        pci_root: path(pc.root),
        lpc: path(pc.lpc.map(|lpc| lpc.path)),
        igpu: path(pc.igpu()),
        xhci,
        i2c_hid_devices: pc.i2c_touch_devices().into_iter().filter_map(|id| pc.ns.acpi_path(id)).collect(),
        ec_has_wide_fields: wide_fields(pc.ns),
        gpio_trackpad_ready: gpio_ready(pc),
        paths: pc.all_paths(),
        ..AcpiHints::default()
    }
}

/// Fields of the embedded controller (address space 3) with more than 8 bits.
fn wide_fields(ns: &Namespace) -> Tri {
    let mut result = Tri::No;
    for node in &ns.nodes {
        match node.kind {
            Kind::Field { bits: 9.., region: Some(region) } if ns.is_controller_region(region) => return Tri::Yes,
            Kind::Field { bits: 9.., region: None } => result = Tri::Unknown,
            _ => {}
        }
    }
    // A field list that we could not read may contain one.
    let field = |bytes: &[u8]| bytes.windows(2).any(|pair| matches!(pair, [0x5B, 0x81 | 0x87]));
    let hidden = ns.dark.iter().any(|(table, area)| ns.bytes(*table).get(area.clone()).is_some_and(field));
    if hidden { Tri::Unknown } else { result }
}

/// The touchpad has an interrupt line, and the controller of that line is on.
fn gpio_ready(pc: &Pc) -> Tri {
    let touch = pc.i2c_touch_devices();
    let mut controllers = pc.ns.nodes.iter().filter(|n| {
        n.kind == Kind::Device && pc.ns.last_name(n.path) == *b"GPI0" && pc.ns.fixed(n.path).is_some()
    });
    let (Some(controller), None) = (controllers.next(), controllers.next()) else { return Tri::Unknown };
    // A GPIO descriptor (0x8C) of the kind "interrupt" (0) in the device itself.
    let has_line = |id: &PathId| {
        let device = pc.ns.at(*id).find(|node| node.kind == Kind::Device);
        let bytes = device.and_then(|node| pc.ns.bytes(node.table).get(node.body.clone()));
        bytes.is_some_and(|bytes| bytes.windows(5).any(|part| matches!(part, [0x8C, _, 0, 1, 0])))
    };
    match is_present(pc.ns, controller.path, &[]) {
        Tri::Yes if !touch.is_empty() && touch.iter().all(has_line) => Tri::Yes,
        Tri::No => Tri::No,
        _ => Tri::Unknown,
    }
}

/// Two batteries that are certainly there. macOS expects one, and joining them needs a table
/// that we don't make. A battery that the firmware may switch off doesn't count: many laptops
/// describe a second one that was never sold.
pub(crate) fn two_batteries(pc: &Pc) -> Part {
    const RULE: &str = "06.R5.13";
    let there = pc.ns.devices_with(&["PNP0C0A"]).into_iter().filter(|id| is_present(pc.ns, *id, &[]).is_yes());
    if pc.is_laptop() && there.count() > 1 {
        Part::failed(RULE, false, "acpi.reason.batteriesNotJoined", "acpi.twoBatteries")
    } else {
        Part::not_needed(RULE, "acpi.reason.noSecondBattery")
    }
}

/// Laptops up to Broadwell often need a change of the interrupt lines for sound. That
/// is not built yet (3.12), so the user hears about it.
pub(crate) fn old_laptop_sound(pc: &Pc) -> Part {
    use hackbook_types::CpuGeneration as G;
    const RULE: &str = "06.3.12";
    let old = matches!(
        pc.generation(),
        // The first two are Clarksfield and Arrandale.
        G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::Haswell | G::Broadwell
    );
    if pc.is_laptop() && old {
        Part::failed(RULE, false, "acpi.reason.interruptsNotBuilt", "acpi.oldLaptopSound")
    } else {
        Part::not_needed(RULE, "acpi.reason.interruptsFine").evidence(Evidence::Verified)
    }
}
