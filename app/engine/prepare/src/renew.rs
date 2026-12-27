//! What a new build would bring for files from an earlier version of the app.

use std::collections::BTreeMap;

use hackbook_fetch::Catalogue;
use hackbook_kexts::{choose_kexts, downloads, Download, KextCatalogue, KextChoices, KextInput, KextSelection};
use hackbook_types::{AcpiHints, ComponentId, HardwareProfile};

use crate::catalogue::{holder, kext_catalogue};
use crate::error::{device_name, PrepareError};
use crate::plan::{Selected, Selection};

/// They depend on the tables of the PC, and nobody reads those only for a question.
const ONLY_WITH_TABLES: [&str; 3] = ["ecenabler", "yogasmc", "voodooi2c"];

/// A driver that this version of the app would add, and the device that it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewDriver {
    /// `IntelMausi.kext`
    pub file: String,
    pub device: Option<String>,
}

/// Drivers that the plan has today and that are not among `old`, the downloads of the finished files.
pub fn new_drivers(selection: &Selection<'_>, selected: &Selected, catalogue: &Catalogue, old: &BTreeMap<ComponentId, String>) -> Result<Vec<NewDriver>, PrepareError> {
    let facts = kext_catalogue(catalogue)?;
    let chosen = choose_kexts(&KextInput {
        profile: selection.profile,
        plan: &selected.resolved,
        smbios: &selected.mac,
        acpi: &AcpiHints::default(),
        catalogue: &facts,
        data: selection.data,
        usb_map: None,
        choices: &KextChoices::default(),
    }).map_err(PrepareError::Kexts)?;
    let all = downloads().map_err(PrepareError::Kexts)?;
    let kernels = selected.resolved.target.release;
    let found = chosen.kexts.iter().filter(|kext| !kext.devices.is_empty()).filter_map(|kext| {
        let builds: Vec<_> = all.iter().filter(|build| build.id == kext.id && catalogue.component(&build.component).is_some()).collect();
        // One of its builds is there, or another version of the same driver.
        let known = builds.iter().any(|build| old.contains_key(&build.component));
        let build = builds.iter().find(|build| fits(build, kernels)).filter(|_| !known)?;
        let file = build.file.as_str().rsplit('/').next()?.to_owned();
        if ONLY_WITH_TABLES.iter().any(|start| build.component.to_string().starts_with(start)) {
            return None;
        }
        let device = kext.devices.first().map(|key| device_name(selection.profile, key)).filter(|name| name != "a device");
        Some(NewDriver { file, device })
    });
    let touchpad = newer_i2c(selection.profile, &chosen, &all, &facts, old);
    Ok(installer_driver(selection, catalogue, old).into_iter().chain(touchpad).chain(found).collect())
}

/// Older files have the release of VoodooI2C, which does not know the I2C controllers of newer laptops.
fn newer_i2c(profile: &HardwareProfile, chosen: &KextSelection, all: &[Download], facts: &KextCatalogue, old: &BTreeMap<ComponentId, String>) -> Option<NewDriver> {
    let kext = chosen.kexts.iter().find(|kext| kext.id.as_str() == "VoodooI2C")?;
    let build = |component: &str| all.iter().find(|build| build.component.as_str() == component);
    let (release, newer) = (build("voodooi2c")?, build("voodooi2c-gen11")?);
    let takes = |build: &Download| {
        let meta = facts.get(&build.component, &build.file)?;
        profile.pci.iter().filter_map(|function| meta.takes(function.id)).reduce(|a, b| a || b)
    };
    let better = takes(release) == Some(false) && takes(newer) == Some(true);
    (better && old.contains_key(&release.component) && !old.contains_key(&newer.component)).then(|| NewDriver {
        file: newer.file.to_string(),
        device: kext.devices.first().map(|key| device_name(profile, key)).filter(|name| name != "a device"),
    })
}

/// Older versions gave some processors a driver that stops them before the start menu.
fn installer_driver(selection: &Selection<'_>, catalogue: &Catalogue, old: &BTreeMap<ComponentId, String>) -> Option<NewDriver> {
    let cpu = &selection.profile.cpu;
    let has = |file| holder(catalogue, file, false).is_ok_and(|id| old.contains_key(&id));
    let right = "HfsPlusLegacy.efi";
    (!cpu.generation().has_random_numbers() && has("HfsPlus.efi") && !has(right))
        .then(|| NewDriver { file: right.into(), device: Some(cpu.display_name.clone()).filter(|name| !name.is_empty()) })
}

fn fits(build: &hackbook_kexts::Download, release: hackbook_types::MacRelease) -> bool {
    build.kernel.overlaps(&release.kernel_range())
}
