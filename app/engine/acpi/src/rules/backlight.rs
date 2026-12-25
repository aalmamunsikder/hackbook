//! Screen brightness (R5.6) and the light sensor that macOS expects with it (R5.7).

use hackbook_types::{AcpiOutcome, Evidence, FormFactor, GpuFamily, GpuVendor, Message, Tri};

use super::usb_hub::answers;
use super::xosi::everywhere;
use super::{place, Change, Part, Rename};
use crate::aml::eval::is_present;
use crate::aml::reader::{Kind, Value};
use crate::aml::writer::{and, area, device, eisa, int, join, macos_only, method, name, otherwise, package, scope, store, text, when, words};
use crate::aml::Path;
use crate::pc::Pc;
use crate::rename::replaced;

const RULE: &str = "06.R5.6";
const KEYS_RULE: &str = "06.R5.6.keys";
const SENSOR_RULE: &str = "06.R5.7";

/// All parts, in the order of the tables.
pub(crate) fn rules(pc: &Pc) -> [Part; 3] {
    let panel = panel(pc);
    if panel.result.outcome != AcpiOutcome::Generated {
        let none = |rule| Part::not_needed(rule, "acpi.reason.noBrightnessControl");
        return [panel, none(KEYS_RULE), none(SENSOR_RULE)];
    }
    [panel, keys(pc), sensor(pc)]
}

/// Some firmware reports the brightness keys only if its own `NBCF` is not 0.
fn keys(pc: &Pc) -> Part {
    let ns = pc.ns;
    let found = ns.nodes.iter().find(|node| {
        node.kind == Kind::Name && ns.last_name(node.path) == *b"NBCF" && matches!(node.value, Value::Int(0))
    });
    let Some(node) = found else { return Part::not_needed(KEYS_RULE, "acpi.reason.keysReported") };
    // `Zero`, or a byte with its prefix.
    let edit = match ns.bytes(node.table).get(node.body.clone()) {
        Some([0x00]) => Some((node.body.start, 0x01)),
        Some([0x0A, 0x00]) => Some((node.body.start + 1, 0x01)),
        _ => None,
    };
    let rename = edit.and_then(|(at, new)| {
        let rename = replaced(ns.tables, node.table, at, &[new], &ns.uses.volatile, "Reports the brightness keys")?;
        Some(Rename { change: Change::Value { table: node.table, at }, ..rename })
    });
    let Some(rename) = rename else {
        return Part::failed(KEYS_RULE, false, "acpi.reason.noSafePattern", "acpi.brightnessLimited");
    };
    let part = Part::made(KEYS_RULE, "acpi.reason.keysOn", Evidence::ReferenceOnly);
    Part { renames: vec![rename], ..part }
}

fn panel(pc: &Pc) -> Part {
    let has_panel = match pc.form() {
        FormFactor::Laptop | FormFactor::Tablet => !pc.profile.has_internal_panel.is_no(),
        FormFactor::MiniPc => false,
        _ => pc.profile.has_internal_panel.is_yes(),
    };
    if !has_panel {
        return Part::not_needed(RULE, "acpi.reason.noPanel");
    }
    // The resolved plan says what shows the picture. Nobody looks at monitors again.
    let gpu = pc.profile.integrated_gpu().filter(|gpu| gpu.key == pc.resolved.gpu.display);
    // The graphics inside Ryzen processors, with the driver NootedRed.
    let amd = |family| family == GpuFamily::VegaApu;
    let Some(gpu) = gpu.filter(|gpu| gpu.vendor() == GpuVendor::Intel || amd(gpu.family.or_unknown())) else {
        return Part::not_needed(RULE, "acpi.reason.panelOnOtherGpu");
    };
    let number = match gpu.family.or_unknown() {
        GpuFamily::IronLake | GpuFamily::SandyBridge | GpuFamily::IvyBridge => 14,
        GpuFamily::Haswell | GpuFamily::Broadwell => 15,
        GpuFamily::Skylake | GpuFamily::KabyLake | GpuFamily::AmberLake => 16,
        GpuFamily::CoffeeLake | GpuFamily::CometLake | GpuFamily::IceLake => 19,
        // WhateverXe asks for this table too, and takes the number of the newest graphics.
        GpuFamily::IntelXeLp => 19,
        // The number that the reference uses for them.
        GpuFamily::VegaApu => 19,
        _ => return Part::failed(RULE, false, "acpi.reason.panelTypeNotKnown", "acpi.brightnessLimited"),
    };
    let failed = |reason| Part::failed(RULE, false, reason, "acpi.brightnessLimited");
    let place_of = |amd| if amd { pc.profile.pci_function(&gpu.key).and_then(|function| pc.locate(function)).or(pc.root) } else { pc.igpu() };
    let Some(igpu) = place_of(amd(gpu.family.or_unknown())) else { return failed("acpi.reason.noGraphicsPath") };
    // Something of the firmware with this name gets another one.
    let taken = match pc.has_member(igpu, b"PNLF") {
        Tri::No => None,
        Tri::Yes => match everywhere(pc, b"PNLF", b"XNLF") {
            Some(rename) => Some(rename),
            None => return failed("acpi.reason.brightnessNameTaken"),
        },
        Tri::Unknown => return failed("acpi.reason.nameNotCertain"),
    };
    let old = number == 14;
    // The settings of the graphics chip, where its memory is.
    let own_region = old && [b"HKPC", b"HKBR"].iter().all(|name| pc.has_member(igpu, name).is_no());
    let members = [
        name(*b"_HID", eisa("APP0002")),
        name(*b"_CID", text("backlight")),
        name(*b"_UID", int(number)),
        macos_only(11),
        if own_region { old_panel() } else { Vec::new() },
    ];
    let settings = if own_region {
        join([area(*b"HKPC", 2, int(0), int(0x14)), words(*b"HKPC", &[(0x10, *b"HKBR")])])
    } else {
        Vec::new()
    };
    let body = scope(&place(pc, igpu), join([settings, device(*b"PNLF", join(members))]));
    let sure = if gpu.family.or_unknown() == GpuFamily::IntelXeLp { Evidence::Uncertain } else { Evidence::Verified };
    let sure = if old || taken.is_some() || amd(gpu.family.or_unknown()) { Evidence::ReferenceOnly } else { sure };
    let part = Part::made(RULE, "acpi.reason.brightnessAdded", sure);
    let part = Part { renames: taken.into_iter().collect(), ..part };
    let part = part.table(pc, "PNLF", "PNLF", 0, "Screen brightness for macOS", body);
    // These need a value of the panel's own controller, which we could not set.
    if old && !own_region { part.notice(Message::warning("acpi.brightnessLimited")) } else { part }
}

/// `_INI` of the panel for graphics up to Ivy Bridge. macOS counts the steps of the light up to
/// 0x710, and the firmware often uses another number. The light itself stays as it is.
fn old_panel() -> Vec<u8> {
    const STEPS: u64 = 0x710;
    let (level, most, local0, local1) = (|| b"HKLV".to_vec(), || b"HKMX".to_vec(), || vec![0x60], || vec![0x61]);
    let set_level = || store(local0(), level());
    let set_most = || store(int(STEPS << 16), most());
    let two = |op: u8, a: Vec<u8>, b: Vec<u8>| [vec![op], a, b].concat();
    let new_level = [
        // Multiply (HKLV, 0x710, Local0), Divide (Local0, Local1, , Local0)
        [vec![0x77], level(), int(STEPS), local0()].concat(),
        [vec![0x78], local0(), local1(), vec![0x00], local0()].concat(),
        // The larger of the two always comes first.
        when(two(0x94, int(STEPS), local1()), join([set_most(), set_level()])),
        otherwise(join([set_level(), set_most()])),
    ];
    // Zero means that the firmware did not set it, and then macOS does.
    let differs = two(0x90, local1(), vec![0x92, 0x93].into_iter().chain(local1()).chain(int(STEPS)).collect());
    let body = [
        area(*b"HKMM", 0, and(b"HKBR".to_vec(), int(0xFFFF_FFF0)), int(0xC_8258)),
        words(*b"HKMM", &[(0x4_8254, *b"HKLV"), (0xC_8254, *b"HKMX")]),
        // ShiftRight (HKMX, 16, Local1)
        [vec![0x7A], most(), int(16), local1()].concat(),
        when(differs, join(new_level)),
    ];
    // Without the test, another system that ignores `_STA` could run it.
    method(*b"_INI", 0, when(crate::aml::writer::in_macos(), join(body)))
}

fn sensor(pc: &Pc) -> Part {
    // It gets one that its own driver can set.
    if pc.profile.board.is_surface() {
        return Part::not_needed(SENSOR_RULE, "acpi.reason.surface");
    }
    let own = pc.ns.devices_with(&["ACPI0008"]);
    let states: Vec<Tri> = own.iter().map(|id| is_present(pc.ns, *id, &[])).collect();
    if states.contains(&Tri::Yes) {
        return Part::present(SENSOR_RULE, "acpi.reason.sensorPresent");
    }
    if states.contains(&Tri::Unknown) {
        let forced = if let [only] = own[..] { answers(pc, only, 15).filter(|_| pc.ns.fixed(only).is_some()) } else { None };
        let Some((body, rename)) = forced else {
            return Part::present(SENSOR_RULE, "acpi.reason.sensorPresent").evidence(Evidence::Uncertain);
        };
        let part = Part::made(SENSOR_RULE, "acpi.reason.sensorForced", Evidence::ReferenceOnly);
        let part = Part { renames: rename.into_iter().collect(), ..part };
        return part.table(pc, "ALS0", "ALS0", 0, "Light sensor for macOS", body);
    }
    // One that is certainly off does not disturb ours.
    if own.is_empty() && pc.ns.may_mention("ACPI0008") {
        return Part::failed(SENSOR_RULE, false, "acpi.reason.nameNotCertain", "acpi.brightnessLimited");
    }
    if !pc.is_free(&Pc::system_path(b"ALS0")) {
        return Part::failed(SENSOR_RULE, false, "acpi.reason.nameNotCertain", "acpi.brightnessLimited");
    }
    let members = [
        name(*b"_HID", text("ACPI0008")),
        name(*b"_CID", text("smc-als")),
        name(*b"_ALI", int(300)),
        name(*b"_ALR", package(vec![package(vec![int(100), int(300)])])),
        macos_only(15),
    ];
    let body = scope(&Path(vec![*b"_SB_"]), device(*b"ALS0", join(members)));
    Part::made(SENSOR_RULE, "acpi.reason.sensorAdded", Evidence::Verified).table(
        pc,
        "ALS0",
        "ALS0",
        0,
        "Light sensor for macOS",
        body,
    )
}
