//! Small questions about the PC that several rules ask.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_types::{
    Connector, DeviceKey, Drive, FormFactor, HardwareProfile, HwId, Monitor, PciAddress, PciDevicePath, PciFunction,
    StorageController, Tri,
};

/// Finds devices by key. Made once for each analysis: a search through the lists for every
/// device would take minutes with a damaged report that has very many of them.
pub(crate) struct Index<'a> {
    drives: BTreeMap<&'a DeviceKey, &'a Drive>,
    storage: BTreeMap<&'a DeviceKey, &'a StorageController>,
    usb: BTreeSet<&'a DeviceKey>,
    pci: BTreeMap<&'a DeviceKey, &'a PciFunction>,
    places: BTreeMap<&'a DeviceKey, Position>,
}

impl<'a> Index<'a> {
    pub fn new(profile: &'a HardwareProfile) -> Self {
        // If a key is there twice, the first entry counts, as in the lookups of the profile.
        fn first<'a, T>(list: &'a [T], key: fn(&T) -> &DeviceKey) -> BTreeMap<&'a DeviceKey, &'a T> {
            list.iter().rev().map(|item| (key(item), item)).collect()
        }
        let mut places: BTreeMap<&DeviceKey, Position> = BTreeMap::new();
        for f in &profile.pci {
            let place = (f.path.is_none(), f.path.clone(), f.address.is_none(), f.address);
            match places.get_mut(&f.key) {
                Some(old) if *old <= place => {}
                Some(old) => *old = place,
                None => {
                    places.insert(&f.key, place);
                }
            }
        }
        Index {
            drives: first(&profile.drives, |drive| &drive.key),
            storage: first(&profile.storage, |controller| &controller.key),
            usb: profile.usb.iter().map(|controller| &controller.key).collect(),
            pci: first(&profile.pci, |function| &function.key),
            places,
        }
    }

    pub fn storage(&self, key: &DeviceKey) -> Option<&'a StorageController> {
        self.storage.get(key).copied()
    }

    pub fn pci(&self, key: &DeviceKey) -> Option<&'a PciFunction> {
        self.pci.get(key).copied()
    }

    pub fn is_usb(&self, key: &DeviceKey) -> bool {
        self.usb.contains(key)
    }

    pub fn place(&self, key: &DeviceKey) -> Place {
        // A drive has the place of its controller.
        let parent = self.drives.get(key).and_then(|drive| drive.controller.as_ref()).unwrap_or(key);
        (self.places.get(parent).cloned().unwrap_or((true, None, true, None)), key.clone())
    }
}

/// Where the picture goes. A built-in screen is wired to one device for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    BuiltIn,
    External,
}

pub(crate) fn is_panel(monitor: &Monitor) -> bool {
    let built_in = [Connector::EmbeddedDisplayPort, Connector::Lvds, Connector::InternalOther];
    match monitor.internal_panel {
        Tri::Yes => true,
        Tri::No => false,
        Tri::Unknown => built_in.contains(&monitor.connector.or_unknown()),
    }
}

/// The screen, and whether we had to guess (step 1.4, with 00 C12).
pub(crate) fn screen(profile: &HardwareProfile) -> (Screen, bool) {
    let form = profile.form_factor.or_unknown();
    let built_in = profile.has_internal_panel.is_yes()
        || matches!(form, FormFactor::Laptop | FormFactor::Tablet | FormFactor::AllInOne)
        || profile.monitors.iter().any(is_panel)
        || (form == FormFactor::Unknown && profile.has_battery.is_yes());
    let guessed = !built_in && form == FormFactor::Unknown && !profile.has_internal_panel.is_no();
    (if built_in { Screen::BuiltIn } else { Screen::External }, guessed)
}

/// Sorts devices by PCI path, then by address, then by key. Devices without a path come last.
pub(crate) type Place = (Position, DeviceKey);
type Position = (bool, Option<PciDevicePath>, bool, Option<PciAddress>);

/// The name for people. The id helps when there is no name.
pub(crate) fn name(name: &str, id: Option<HwId>) -> String {
    let short: String = name.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    match id {
        _ if !short.is_empty() => short,
        Some(HwId::Pci(id) | HwId::Codec(id)) => id.to_string(),
        Some(HwId::Usb(id)) => id.to_string(),
        None => "?".into(),
    }
}
