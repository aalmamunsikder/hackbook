//! Hides drives that can crash macOS (R5.12). It carries out the requests of the
//! resolved plan that are addressed to ACPI, and refuses every one that it can't do.

use std::collections::{BTreeSet, HashMap, HashSet};

use hackbook_types::{
    Carrier, DeviceKey, Drive, Evidence, Message, PciFunction, StorageController, StorageMode, Tri,
};

use super::{place, Part};
use crate::aml::writer::{buffer, join, macos_properties, scope, text};
use crate::pc::Pc;

const RULE: &str = "06.R5.12";

/// The part, and the devices that it switches off.
pub(crate) fn rule(pc: &Pc) -> (Part, BTreeSet<DeviceKey>) {
    let requests = pc.resolved.disable.iter().filter(|request| request.carried_out_by == Carrier::Acpi);
    let wanted: BTreeSet<_> = requests.map(|request| request.device.clone()).collect();
    if wanted.is_empty() {
        return (Part::not_needed(RULE, "acpi.reason.nothingToHide"), wanted);
    }
    let known = Known::new(pc);
    let failed = |reason, key: &DeviceKey| {
        let name = known.drives.get(key).map(|drive| drive.model.clone());
        let part = Part::failed(RULE, true, reason, "acpi.driveNotHidden");
        let notice = Message::blocker("acpi.driveNotHidden").with("drive", name.unwrap_or_default());
        (part.notice(notice), BTreeSet::new())
    };
    // Two drives can sit behind one controller, which is one device.
    let (mut scopes, mut done) = (Vec::new(), HashSet::new());
    for key in &wanted {
        if *key == pc.resolved.install_drive || *key == pc.resolved.gpu.display {
            return failed("acpi.reason.planContradictsItself", key);
        }
        let Some(function) = known.nvme_function(key) else { return failed("acpi.reason.notAnNvmeDrive", key) };
        let Some(device) = pc.locate(function) else { return failed("acpi.reason.driveHasNoPath", key) };
        if pc.has_member(device, b"_DSM") != Tri::No {
            return failed("acpi.reason.driveHasProperties", key);
        }
        if !done.insert(device) {
            continue;
        }
        // With this class, Apple's NVMe driver no longer takes the drive.
        let class = vec![text("class-code"), buffer(&[0xFF, 0x08, 0x01, 0x00])];
        scopes.push(scope(&place(pc, device), macos_properties(class)));
    }
    // The class value is known from OpCore Simplify only, and nobody has tested it for us.
    let part = Part::made(RULE, "acpi.reason.driveHidden", Evidence::ReferenceOnly).essential(true);
    let part = part.table(pc, "HIDE-NVME", "NVMEOFF", 0, "Hides unsupported drives from macOS", join(scopes));
    (part, wanted)
}

/// The lists of the profile by key, because there can be many drives to hide.
struct Known<'a> {
    drives: HashMap<&'a DeviceKey, &'a Drive>,
    functions: HashMap<&'a DeviceKey, &'a PciFunction>,
    controllers: HashMap<&'a DeviceKey, &'a StorageController>,
    /// The controller of the drive that gets the new macOS.
    of_target: Option<&'a DeviceKey>,
}

/// The first entry counts if a key is there twice, as everywhere else.
fn by_key<T>(list: &[T], key: fn(&T) -> &DeviceKey) -> HashMap<&DeviceKey, &T> {
    list.iter().rev().map(|one| (key(one), one)).collect()
}

impl<'a> Known<'a> {
    fn new(pc: &Pc<'a>) -> Self {
        let drives = by_key(&pc.profile.drives, |drive| &drive.key);
        let of_target = drives.get(&pc.resolved.install_drive).and_then(|drive| drive.controller.as_ref());
        let functions = by_key(&pc.profile.pci, |function| &function.key);
        let controllers = by_key(&pc.profile.storage, |controller| &controller.key);
        Known { drives, functions, controllers, of_target }
    }

    /// The PCI function of an NVMe drive or of its controller.
    fn nvme_function(&self, key: &DeviceKey) -> Option<&'a PciFunction> {
        let controller = self.drives.get(key).and_then(|drive| drive.controller.as_ref()).unwrap_or(key);
        // The drive with the new macOS must not sit behind the same controller.
        let function = *self.functions.get(controller).filter(|_| self.of_target != Some(controller))?;
        let by_class = function.class.is_some_and(|class| class.0 == 0x01_0802);
        let by_mode = self.controllers.get(controller).is_some_and(|c| c.mode == StorageMode::Nvme);
        (by_class || by_mode).then_some(function)
    }
}
