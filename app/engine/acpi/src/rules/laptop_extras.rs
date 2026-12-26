//! Additional laptop ACPI SSDT generators:
//! - `SSDT-GPI0.aml`: Enables Intel GPIO controller for VoodooI2C interrupt mode (touchpad & touchscreen without polling).
//! - `SSDT-I2C.aml`: Ensures I2C0/I2C1 host controllers stay enabled under macOS.
//! - `SSDT-ALSD.aml`: Exposes an `ACPI0008` Ambient Light Sensor device for `SMCLightSensor`.
//! - `SSDT-FixShutdown.aml`: Intercepts `_PTS(5)` (S5 shutdown) via `_PTS -> ZPTS` rename on systems that reboot on shutdown.

use hackbook_types::Evidence;

use super::usb_hub::renamed;
use super::Part;
use crate::aml::reader::{Kind, ROOT};
use crate::aml::writer::{arg, device, give, in_macos, int, join, macos_only, method, name, path, scope, text, when};
use crate::aml::{Path, Seg};
use crate::pc::Pc;

const RULE_GPI0: &str = "06.R5.GPI0";
const RULE_I2C: &str = "06.R5.I2C";
const RULE_ALSD: &str = "06.R5.ALSD";
const RULE_SHUTDOWN: &str = "06.R5.PTS";

/// Generates `SSDT-GPI0.aml` enabling an existing `GPI0` device under macOS (`_OSI ("Darwin")`).
pub(crate) fn gpio_rule(pc: &Pc) -> Part {
    if !pc.is_laptop() {
        return Part::not_needed(RULE_GPI0, "acpi.reason.laptopOnly");
    }
    let Some(gpio_id) = pc.ns.device_paths().find(|&id| pc.ns.last_name(id) == *b"GPI0") else {
        return Part::not_needed(RULE_GPI0, "acpi.reason.noGpioDevice");
    };
    let gpio_path = pc.ns.path_of(gpio_id);
    // Avoid colliding if GPI0 already defines _STA in firmware (user needs XSTA rename in that case).
    if pc.ns.child(gpio_id, b"_STA").is_some() {
        return Part::present(RULE_GPI0, "acpi.reason.gpioAlreadyHasSta");
    }
    let body = scope(&gpio_path, macos_only(0x0F));
    Part::made(RULE_GPI0, "acpi.reason.gpioEnabled", Evidence::Verified).table(
        pc,
        "GPI0",
        "GPI0",
        0,
        "Enables Intel GPIO controller for VoodooI2C interrupt mode",
        body,
    )
}

/// Generates `SSDT-I2C.aml` enabling `I2C0` / `I2C1` devices that have no `_STA` method under macOS.
pub(crate) fn i2c_rule(pc: &Pc) -> Part {
    if !pc.is_laptop() {
        return Part::not_needed(RULE_I2C, "acpi.reason.laptopOnly");
    }
    let mut scopes = Vec::new();
    for target in [b"I2C0", b"I2C1"] {
        if let Some(id) = pc.ns.device_paths().find(|&id| pc.ns.last_name(id) == *target) {
            if pc.ns.child(id, b"_STA").is_none() {
                scopes.push(scope(&pc.ns.path_of(id), macos_only(0x0F)));
            }
        }
    }
    if scopes.is_empty() {
        return Part::not_needed(RULE_I2C, "acpi.reason.noI2cNeedsSta");
    }
    Part::made(RULE_I2C, "acpi.reason.i2cEnabled", Evidence::Verified).table(
        pc,
        "I2C",
        "I2C",
        0,
        "Enables Intel I2C controllers for touchpad and touchscreen",
        join(scopes),
    )
}

/// Generates `SSDT-ALSD.aml` (`ACPI0008`) for `SMCLightSensor` when no ambient light sensor is declared.
pub(crate) fn alsd_rule(pc: &Pc) -> Part {
    if !pc.is_laptop() {
        return Part::not_needed(RULE_ALSD, "acpi.reason.laptopOnly");
    }
    if pc.ns.may_mention("ACPI0008") {
        return Part::present(RULE_ALSD, "acpi.reason.alsdAlreadyPresent");
    }
    let sb = Path(vec![*b"_SB_"]);
    if !pc.is_free(&Path(vec![*b"_SB_", *b"ALSD"])) {
        return Part::present(RULE_ALSD, "acpi.reason.alsdAlreadyPresent");
    }
    let alsd = device(*b"ALSD", join([name(*b"_HID", text("ACPI0008")), macos_only(0x0F)]));
    Part::made(RULE_ALSD, "acpi.reason.alsdAdded", Evidence::ReferenceOnly).table(
        pc,
        "ALSD",
        "ALSD",
        0,
        "Exposes ACPI0008 Ambient Light Sensor for SMCLightSensor",
        scope(&sb, alsd),
    )
}

/// Generates `SSDT-FixShutdown.aml` (`_PTS -> ZPTS`) intercepting S5 shutdown (`Arg0 == 5`) under macOS.
pub(crate) fn fix_shutdown_rule(pc: &Pc) -> Part {
    let old: &Seg = b"_PTS";
    let new: &Seg = b"ZPTS";
    let has_pts = pc
        .ns
        .id(&Path(vec![*old]))
        .into_iter()
        .flat_map(|id| pc.ns.at(id))
        .any(|node| matches!(node.kind, Kind::Method { arguments: 1 }));
    if !has_pts {
        return Part::not_needed(RULE_SHUTDOWN, "acpi.reason.noPtsMethod");
    }
    let Some(rename) = renamed(pc, ROOT, old, new, "_PTS to ZPTS (FixShutdown)") else {
        return Part::failed(RULE_SHUTDOWN, false, "acpi.reason.noSafePattern", "acpi.shutdownLater");
    };
    let is_s5 = [vec![0x93, arg(0)], int(5)].concat();
    let call_zpts = [path(&Path(vec![*new])), vec![arg(0)]].concat();
    let pts = method(*old, 1, join([when(in_macos(), when(is_s5, give(int(0)))), call_zpts]));
    let part = Part::made(RULE_SHUTDOWN, "acpi.reason.fixShutdownAdded", Evidence::ReferenceOnly);
    Part { renames: vec![rename], ..part }.table(
        pc,
        "FixShutdown",
        "FIXSHUT",
        0,
        "Prevents reboot on shutdown under macOS by handling _PTS(5)",
        scope(&Path::default(), pts),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aml::reader::read;
    use crate::aml::writer::{device as aml_device, method as aml_method, scope as aml_scope, table as aml_table, Maker};
    use crate::aml::Stop;
    use crate::table::{checksum, Table};
    use hackbook_types::{
        AcpiOutcome, DarwinVersion, DeviceKey, Fact, FormFactor, GpuPlan, HardwareProfile, InternetPlan, MacRelease, MacTarget,
        Offer, ResolvedPlan,
    };

    fn laptop_profile() -> HardwareProfile {
        let mut p = HardwareProfile::default();
        p.form_factor = Fact::measured(FormFactor::Laptop, "sysfs:dmi");
        p
    }

    fn dummy_resolved() -> ResolvedPlan {
        let nobody = DeviceKey::cpu();
        ResolvedPlan {
            target: MacTarget::whole(MacRelease::Tahoe, DarwinVersion::new(25, 0, 0)),
            offer: Offer::Offered,
            gpu: GpuPlan { display: nobody.clone(), roles: Default::default(), cable_move: None },
            install_drive: nobody,
            disable: Vec::new(),
            internet: InternetPlan::NotSolved,
            pending_drive_mode_change: false,
            needs: Default::default(),
            not_working: Vec::new(),
            decisions: Vec::new(),
        }
    }

    fn dsdt(body: Vec<u8>) -> Table {
        let mut bytes = aml_table(Maker::OURS, "DSDT", 2, body);
        bytes[0..4].copy_from_slice(b"DSDT");
        bytes[9] = 0;
        let c = 0u8.wrapping_sub(checksum(&bytes));
        bytes[9] = c;
        Table::read(&bytes).unwrap()
    }

    #[test]
    fn generates_valid_gpi0_i2c_alsd_and_fixshutdown_ssdts() {
        let sb = Path(vec![*b"_SB_"]);
        let pci0 = aml_device(*b"PCI0", join([aml_device(*b"GPI0", vec![]), aml_device(*b"I2C0", vec![])]));
        let pts = aml_method(*b"_PTS", 1, give(int(0)));
        let base = [dsdt(join([aml_scope(&sb, pci0), pts]))];
        let stop = Stop::never();
        let ns = read(&base, &stop).unwrap();
        let profile = laptop_profile();
        let resolved = dummy_resolved();
        let pc = Pc::new(&profile, &resolved, None, &ns, Maker::OURS);

        for (part, expected_file) in [
            (gpio_rule(&pc), "SSDT-GPI0.aml"),
            (i2c_rule(&pc), "SSDT-I2C.aml"),
            (alsd_rule(&pc), "SSDT-ALSD.aml"),
            (fix_shutdown_rule(&pc), "SSDT-FixShutdown.aml"),
        ] {
            assert_eq!(part.result.outcome, AcpiOutcome::Generated, "{expected_file}");
            let tbl = part.table.as_ref().expect(expected_file);
            assert_eq!(tbl.file_name.as_str(), expected_file);
            assert_eq!(checksum(&tbl.bytes.0), 0, "checksum failed for {expected_file}");
            let parsed = Table::read(&tbl.bytes.0).expect("valid ACPI header");
            assert!(read(&[parsed], &Stop::never()).is_ok(), "AML parse failed for {expected_file}");
        }
    }
}
