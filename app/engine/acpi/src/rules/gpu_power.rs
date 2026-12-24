//! Switches off the second graphics chip of a laptop that macOS does not use (R5.19). Hidden, but
//! with power, it empties the battery and makes the laptop hot.

use std::collections::BTreeSet;

use hackbook_types::{DeviceKey, Evidence, GpuKind, GpuRole};

use super::Part;
use crate::aml::reader::{Kind, PathId};
use crate::aml::writer::{buffer, device, int, join, macos_only, method, name, path, scope, text};
use crate::aml::{Path, Seg};
use crate::pc::Pc;

const RULE: &str = "06.R5.19";
/// A486D8F8-0BDA-471B-A72B-6042A6B5BEE0: how NVIDIA's laptops ask about their power.
const OPTIMUS: [u8; 16] =
    [0xF8, 0xD8, 0x86, 0xA4, 0xDA, 0x0B, 0x1B, 0x47, 0xA7, 0x2B, 0x60, 0x42, 0xA6, 0xB5, 0xBE, 0xE0];

/// The part, and the graphics chips without power.
pub(crate) fn rule(pc: &Pc) -> (Part, BTreeSet<DeviceKey>) {
    let roles = &pc.resolved.gpu.roles;
    let unused = pc.profile.gpus.iter().filter(|gpu| {
        pc.is_laptop()
            && gpu.kind.or_unknown() == GpuKind::Discrete
            && gpu.key != pc.resolved.gpu.display
            && roles.get(&gpu.key) == Some(&GpuRole::Disabled)
    });
    let unused: Vec<_> = unused.collect();
    if unused.is_empty() {
        return (Part::not_needed(RULE, "acpi.reason.noUnusedGraphics"), BTreeSet::new());
    }
    let own = Pc::system_path(b"DGPU");
    let (mut code, mut off) = (Vec::new(), BTreeSet::new());
    for gpu in unused {
        let place = pc.profile.pci_function(&gpu.key).and_then(|function| pc.locate(function));
        if let Some(steps) = place.and_then(|place| power_off(pc, place)) {
            code.extend(steps);
            off.insert(gpu.key.clone());
        }
    }
    // The hint in the settings says what that means for the battery.
    if code.is_empty() || !pc.is_free(&own) {
        return (Part::not_needed(RULE, "acpi.reason.powerNotKnown").evidence(Evidence::Uncertain), BTreeSet::new());
    }
    let members = [name(*b"_HID", text("DGPU1000")), method(*b"_INI", 0, code), macos_only(15)];
    let body = scope(&Path(vec![*b"_SB_"]), device(*b"DGPU", join(members)));
    let part = Part::made(RULE, "acpi.reason.graphicsPowerOff", Evidence::ReferenceOnly);
    (part.table(pc, "DGPU", "DGPU", 0, "Switches off the graphics that macOS does not use", body), off)
}

/// The calls that take the power away, if the firmware has them.
fn power_off(pc: &Pc, gpu: PathId) -> Option<Vec<u8>> {
    let has = |own: &Seg, count: u8| {
        let mut nodes = pc.ns.child(gpu, own).into_iter().flat_map(|id| pc.ns.at(id));
        let good = nodes.next().is_some_and(|node| node.kind == Kind::Method { arguments: count } && !node.conditional);
        good && nodes.next().is_none()
    };
    let call = |own: &Seg| path(&pc.child_path(gpu, own));
    if has(b"_OFF", 0) {
        return Some(call(b"_OFF"));
    }
    if !has(b"_PS3", 0) {
        return None;
    }
    // Without the question before it, `_PS3` only pretends on many laptops.
    let ask = if has(b"_DSM", 4) {
        join([call(b"_DSM"), buffer(&OPTIMUS), int(0x100), int(0x1A), buffer(&[0x01, 0x00, 0x00, 0x03])])
    } else {
        Vec::new()
    };
    Some(join([ask, call(b"_PS3")]))
}
