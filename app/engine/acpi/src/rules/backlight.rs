//! Screen brightness (R5.6) and the light sensor that macOS expects with it (R5.7).

use hackbook_types::{AcpiOutcome, Evidence, FormFactor, GpuFamily, Message, Tri};

use super::{place, Part};
use crate::aml::writer::{device, eisa, int, join, macos_only, name, package, scope, text};
use crate::aml::Path;
use crate::pc::Pc;

const RULE: &str = "06.R5.6";
const SENSOR_RULE: &str = "06.R5.7";

/// Both parts, in the order of the tables.
pub(crate) fn rules(pc: &Pc) -> [Part; 2] {
    let panel = panel(pc);
    let sensor = if panel.result.outcome == AcpiOutcome::Generated {
        sensor(pc)
    } else {
        Part::not_needed(SENSOR_RULE, "acpi.reason.noBrightnessControl")
    };
    [panel, sensor]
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
    let Some(gpu) = gpu.filter(|gpu| gpu.vendor() == hackbook_types::GpuVendor::Intel) else {
        return Part::not_needed(RULE, "acpi.reason.panelOnOtherGpu");
    };
    let number = match gpu.family.or_unknown() {
        GpuFamily::IronLake | GpuFamily::SandyBridge | GpuFamily::IvyBridge => 14,
        GpuFamily::Haswell | GpuFamily::Broadwell => 15,
        GpuFamily::Skylake | GpuFamily::KabyLake | GpuFamily::AmberLake => 16,
        GpuFamily::CoffeeLake | GpuFamily::CometLake | GpuFamily::IceLake => 19,
        // WhateverXe asks for this table too, and takes the number of the newest graphics.
        GpuFamily::IntelXeLp => 19,
        _ => return Part::failed(RULE, false, "acpi.reason.panelTypeNotKnown", "acpi.brightnessLimited"),
    };
    let failed = |reason| Part::failed(RULE, false, reason, "acpi.brightnessLimited");
    let Some(igpu) = pc.igpu() else { return failed("acpi.reason.noGraphicsPath") };
    match pc.has_member(igpu, b"PNLF") {
        Tri::No => {}
        Tri::Yes => return failed("acpi.reason.brightnessNameTaken"),
        Tri::Unknown => return failed("acpi.reason.nameNotCertain"),
    }
    let members = [
        name(*b"_HID", eisa("APP0002")),
        name(*b"_CID", text("backlight")),
        name(*b"_UID", int(number)),
        macos_only(11),
    ];
    let body = scope(&place(pc, igpu), device(*b"PNLF", join(members)));
    let sure = if gpu.family.or_unknown() == GpuFamily::IntelXeLp { Evidence::Uncertain } else { Evidence::Verified };
    let part = Part::made(RULE, "acpi.reason.brightnessAdded", sure);
    let part = part.table(pc, "PNLF", "PNLF", 0, "Screen brightness for macOS", body);
    // These need a value of the panel's own controller that we do not set.
    if number == 14 { part.notice(Message::warning("acpi.brightnessLimited")) } else { part }
}

fn sensor(pc: &Pc) -> Part {
    // It gets one that its own driver can set.
    if pc.profile.board.is_surface() {
        return Part::not_needed(SENSOR_RULE, "acpi.reason.surface");
    }
    if !pc.ns.devices_with(&["ACPI0008"]).is_empty() {
        return Part::present(SENSOR_RULE, "acpi.reason.sensorPresent");
    }
    if pc.ns.may_mention("ACPI0008") || !pc.is_free(&Pc::system_path(b"ALS0")) {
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
