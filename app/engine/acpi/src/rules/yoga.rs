//! Yoga laptops of Lenovo have a sensor method that forgets to hand its answer on (R5.18). The
//! driver YogaSMC wants it.

use hackbook_types::Evidence;

use super::usb_hub::renamed;
use super::{place, Part};
use crate::aml::reader::{Kind, Node};
use crate::aml::writer::{arg, give, method, path, scope};
use crate::aml::Path;
use crate::pc::Pc;

const RULE: &str = "06.R5.18";

pub(crate) fn rule(pc: &Pc) -> Part {
    let real = Path(vec![*b"_TZ_", *b"WQBI"]);
    let only = |at: &Path| {
        let mut nodes = pc.ns.at(pc.ns.id(at)?);
        nodes.next().filter(|node| nodes.next().is_none() && node.kind == Kind::Method { arguments: 1 } && !node.conditional)
    };
    // `Return` is missing.
    let forgets = |node: &&Node| pc.ns.bytes(node.table).get(node.body.clone()).is_some_and(|code| !code.contains(&0xA4));
    let device = Pc::system_path(b"WMIS");
    let broken = only(&device.child(*b"WQBI")).filter(forgets).filter(|_| only(&real).is_some());
    let (Some(_), Some(device)) = (broken, pc.ns.id(&device)) else {
        return Part::not_needed(RULE, "acpi.reason.sensorsAnswer");
    };
    let Some(rename) = renamed(pc, device, b"WQBI", b"XQBI", "Sensors of a Yoga to XQBI") else {
        return Part::failed(RULE, false, "acpi.reason.noSafePattern", "acpi.sensors");
    };
    let answer = [path(&real), vec![arg(0)]].concat();
    let part = Part::made(RULE, "acpi.reason.sensorsRepaired", Evidence::ReferenceOnly);
    let part = Part { renames: vec![rename], ..part };
    part.table(pc, "WMIS", "WMIS", 0, "Sensors of a Yoga laptop", scope(&place(pc, device), method(*b"WQBI", 1, give(answer))))
}
