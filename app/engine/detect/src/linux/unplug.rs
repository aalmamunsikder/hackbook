//! The one answer to "can this device be unplugged". Drives, network devices, USB
//! devices and PCI functions all take it from here.

use std::collections::BTreeSet;

use hackbook_data::{HardwareData, PciGroup};
use hackbook_types::{PciAddress, PciId, Tri};

use super::devices::usb_place;
use super::pci::Node;
use super::tree::Tree;

/// Bridges of Thunderbolt and USB4 controllers and root ports of processors that have
/// one. Those that are too new for the table are found by their name in the system's own
/// list or the report, and in a live scan by the other signs in [`Unplug::find`].
pub(crate) fn is_thunderbolt(id: PciId, name: &str, data: &HardwareData) -> bool {
    data.pci_in(PciGroup::ThunderboltBridge, id) || name.contains("Thunderbolt") || name.contains("USB4")
}

#[derive(Default)]
pub(crate) struct Unplug {
    /// Folders of the bridges that something can be plugged in below.
    bridges: BTreeSet<String>,
}

impl Unplug {
    pub fn find(tree: &Tree, nodes: &[Node], data: &HardwareData) -> Unplug {
        let mut bridges = BTreeSet::new();
        for node in nodes {
            let is_bridge = node.class() == 0x0604;
            if is_bridge && (is_thunderbolt(node.function.id, &node.function.name, data) || has_hot_plug(tree, &node.dir)) {
                bridges.insert(node.dir.clone());
            }
            // The host controller of a Thunderbolt chip sits on one port of the chip's own
            // bridge. The sockets are on the other ports.
            let is_host = (node.class(), node.interface()) == (0x0c03, 0x40) || node.class() == 0x0880 && node.function.id.vendor == 0x8086;
            let chip = node.dir.rsplit_once('/').and_then(|(port, _)| port.rsplit_once('/')).map(|(chip, _)| chip);
            if let Some(chip) = chip.filter(|chip| is_host && last_is_pci(chip)) {
                bridges.insert(chip.to_owned());
            }
        }
        Unplug { bridges }
    }

    /// Looks at the device in `dir` and at everything between it and the main board: a
    /// built-in part of a dock can be unplugged together with the dock.
    ///
    /// For PCI the kernel only says "removable" if the firmware marks the socket, and
    /// says nothing otherwise. That is a "no" on an ordinary bridge. Below a bridge that
    /// is made for hot-plug, it stays unknown.
    pub fn answer(&self, tree: &Tree, dir: &str) -> Tri {
        let mut answer: Option<Tri> = None;
        let mut below_socket = false;
        for end in dir.match_indices('/').map(|(at, _)| at).chain([dir.len()]) {
            let Some(step) = dir.get(..end) else {
                continue;
            };
            let on_pci = last_is_pci(step);
            if !on_pci && step.rsplit('/').next().and_then(usb_place).is_none() {
                continue;
            }
            let file = format!("{step}/removable");
            let own = match tree.text(&file).as_deref() {
                Some("removable") => return Tri::Yes,
                // On PCI this is about the whole PC, so the sockets above no longer matter.
                // On USB it is only about the hub above.
                Some("fixed") if on_pci => {
                    answer = Some(Tri::No);
                    below_socket = self.bridges.contains(step);
                    continue;
                }
                Some("fixed") => Tri::No,
                None if on_pci && !below_socket && !tree.exists(&file) => Tri::No,
                _ => Tri::Unknown,
            };
            answer = Some(answer.map_or(own, |above| above.or(own)));
            below_socket |= self.bridges.contains(step);
        }
        answer.unwrap_or(Tri::Unknown)
    }
}

fn last_is_pci(dir: &str) -> bool {
    dir.rsplit('/').next().is_some_and(|name| name.parse::<PciAddress>().is_ok())
}

/// The kernel makes a small helper device for each service of a bridge. The one for
/// hot-plug has the number 4, as in `0000:00:1c.0:pcie004` or `0000:06:01.0:pcie204`.
fn has_hot_plug(tree: &Tree, dir: &str) -> bool {
    let is_hot_plug = |name: &String| {
        let service = name.rsplit_once(":pcie").and_then(|(_, number)| u32::from_str_radix(number, 16).ok());
        service.is_some_and(|service| service & 0xff == 4)
    };
    tree.list(dir).iter().any(is_hot_plug)
}
