//! Turns a faulty USB root hub off for macOS, which then finds the ports itself (R5.11).

use hackbook_types::{ChipsetClass, CpuGeneration, Evidence, Tri};

use super::{place, Part};
use crate::aml::eval::is_present;
use crate::aml::reader::PathId;
use crate::aml::writer::{int, path, scope, status};
use crate::aml::Seg;
use crate::pc::Pc;
use crate::rename::targeted;

const RULE: &str = "06.R5.11";

pub(crate) fn rule(pc: &Pc) -> Part {
    let asus = pc.has_desktop_rules() && pc.profile.board.has_word_start("ASUS");
    let class = pc.profile.board.chipset.value().map(|chipset| chipset.class).unwrap_or_default();
    let essential = if asus && class == ChipsetClass::Intel400 {
        true
    } else if pc.is_laptop() && pc.generation() == CpuGeneration::IceLake {
        false
    } else if asus && class == ChipsetClass::Unknown && pc.generation() == CpuGeneration::CometLake {
        return Part::failed(RULE, false, "acpi.reason.hubNotCertain", "acpi.usbPorts");
    } else {
        return Part::not_needed(RULE, "acpi.reason.hubNotAffected");
    };
    let failed = |reason| Part::failed(RULE, essential, reason, "acpi.usbPorts");
    let Some(hub) = pc.main_xhci().and_then(|controller| pc.child_at(controller, 0)) else {
        return failed("acpi.reason.hubNotFound");
    };
    let made = |body: Vec<u8>| {
        Part::made(RULE, "acpi.reason.hubOff", Evidence::Verified).essential(essential).table(
            pc,
            "USBRHUB",
            "USBRHUB",
            0x1000,
            "Rebuilds the USB ports for macOS",
            scope(&place(pc, hub), body),
        )
    };
    match (pc.has_member(hub, b"_STA"), is_present(pc.ns, hub, &[])) {
        (Tri::No, _) => made(status(int(0), int(15))),
        (Tri::Yes, Tri::No) => Part::not_needed(RULE, "acpi.reason.hubAlreadyOff"),
        (Tri::Yes, _) => match with_own_status(pc, hub, "Status of the USB root hub to XSTA") {
            Some((body, rename)) => Part { renames: vec![rename], ..made(body) },
            None => failed("acpi.reason.noSafePattern"),
        },
        (Tri::Unknown, _) => failed("acpi.reason.nameNotCertain"),
    }
}

/// The device has a status of its own. It gets the name `XSTA`, and other systems still
/// see its answer. For macOS the device is off.
pub(super) fn with_own_status(pc: &Pc, hub: PathId, comment: &str) -> Option<(Vec<u8>, super::Rename)> {
    let rename = renamed(pc, hub, b"_STA", b"XSTA", comment)?;
    Some((status(int(0), path(&pc.child_path(hub, b"XSTA"))), rename))
}

/// Gives a member of the device another name. Our table has a replacement for it.
pub(super) fn renamed(pc: &Pc, device: PathId, old: &Seg, new: &Seg, comment: &str) -> Option<super::Rename> {
    let path = pc.child_path(device, old);
    let mut nodes = pc.ns.at(pc.ns.id(&path)?);
    let node = nodes.next().filter(|node| !node.conditional)?;
    if nodes.next().is_some() || !pc.is_free(&pc.child_path(device, new)) {
        return None;
    }
    let mut rename = targeted(pc.ns.tables, node.table, node.name_at, new, &pc.ns.uses.volatile, comment)?;
    rename.replacement = Some(path);
    Some(rename)
}
