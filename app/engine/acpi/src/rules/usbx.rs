//! Power for USB devices (R5.2). It sits in `\_SB` and does not depend on the PC.

use hackbook_types::{CpuGeneration as G, Evidence, MacModelId};

use super::Part;
use crate::aml::writer::{device, dsm_query, give, int, join, macos_only, method, name, package, scope, text};
use crate::aml::Path;
use crate::pc::Pc;

const RULE: &str = "06.R5.2";
const NAME: &[u8; 4] = b"USBX";

pub(crate) fn rule(pc: &Pc) -> Part {
    if !model_wants_it(pc.model).unwrap_or(!is_old(pc.generation())) {
        return Part::not_needed(RULE, "acpi.reason.usbPowerOnlyForNewer");
    }
    match pc.ns.exists(&Pc::system_path(NAME)) {
        hackbook_types::Tri::No => {}
        hackbook_types::Tri::Yes => return Part::present(RULE, "acpi.reason.usbPowerPresent"),
        _ => return Part::failed(RULE, false, "acpi.reason.nameNotCertain", "acpi.usbPower"),
    }
    let (values, evidence) = values(pc.model);
    let properties = values.into_iter().flat_map(|(key, value)| [text(key), int(value)]).collect();
    // The device does not exist outside macOS, so its method needs no test of its own.
    let dsm = method(*b"_DSM", 4, join([dsm_query(), give(package(properties))]));
    let body = device(*NAME, join([name(*b"_ADR", int(0)), dsm, macos_only(15)]));
    Part::made(RULE, "acpi.reason.usbPowerAdded", evidence).table(
        pc,
        "USBX",
        "USBX",
        0x1000,
        "USB power for macOS",
        scope(&Path(vec![*b"_SB_"]), body),
    )
}

fn is_old(generation: G) -> bool {
    matches!(
        generation,
        G::Penryn | G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::Haswell | G::Broadwell
    )
}

/// Family and number: `iMac19,1` is `iMac` and 19.
fn parts(model: &MacModelId) -> (&str, u8) {
    let model = model.as_str();
    let (family, number) = model.split_at(model.find(|c: char| c.is_ascii_digit()).unwrap_or(model.len()));
    (family, number.split(',').next().and_then(|n| n.parse().ok()).unwrap_or(0))
}

/// Macs from the end of 2015 on ask for these values, so an older PC that pretends to be one
/// needs them too. `None` if there is no model yet.
fn model_wants_it(model: Option<&MacModelId>) -> Option<bool> {
    let (family, major) = parts(model?);
    Some(match family {
        "iMac" => major >= 16,
        "iMacPro" => true,
        "MacPro" => major >= 7,
        "Macmini" => major >= 8,
        "MacBook" => major >= 9,
        "MacBookPro" => major >= 13,
        "MacBookAir" => major >= 8,
        _ => return None,
    })
}

/// The table of 06, section 4.3.
fn values(model: Option<&MacModelId>) -> (Vec<(&'static str, u64)>, Evidence) {
    let all = |supply, port| {
        vec![
            ("kUSBSleepPowerSupply", supply),
            ("kUSBSleepPortCurrentLimit", port),
            ("kUSBWakePowerSupply", supply),
            ("kUSBWakePortCurrentLimit", port),
        ]
    };
    match model.map_or(("", 0), parts) {
        ("Macmini", 8) => (all(0x0C80, 0x0834), Evidence::ReferenceOnly),
        ("MacBook", 9) => (all(0x05DC, 0x05DC), Evidence::ReferenceOnly),
        ("MacBookPro", 13..=16) | ("MacBookAir", 9) => (
            vec![("kUSBSleepPortCurrentLimit", 0x0BB8), ("kUSBWakePortCurrentLimit", 0x0BB8)],
            Evidence::ReferenceOnly,
        ),
        // OpenCore's sample values, also for the models that nobody lists.
        _ => (all(0x13EC, 0x0834), Evidence::Verified),
    }
}
