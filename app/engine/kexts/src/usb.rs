//! Our own USB map: `UTBMap.kext`, a kext without code that tells USBToolBox which ports
//! exist (04, section 3.13). macOS can use at most 15 ports on each controller.
//!
//! `XhciPortLimit` is never used to get around that: it can damage data.

use std::collections::BTreeSet;

use hackbook_types::{AcpiPath, PciId, SubsystemId, UsbSpeed};
use serde::{Deserialize, Serialize};

use crate::plist::Plist;
use crate::KextError;

/// A USB 3 socket counts as two ports.
pub const MAX_PORTS: usize = 15;
/// The `CFBundleIdentifier` of our map.
pub const USB_MAP_ID: &str = "org.hackbook.usbmap";
pub(crate) const USB_MAP_VERSION: &str = "1.0.0";
pub(crate) const USB_TOOL_BOX: &str = "com.dhinakg.USBToolBox.kext";

/// The result of the USB check.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbMap {
    pub controllers: Vec<UsbMapController>,
    /// Controllers whose ports are not known well enough. USBToolBox clears away what other
    /// maps say about them and leaves all ports on, as with `UTBDefault.kext`.
    #[serde(default)]
    pub open: Vec<ControllerMatch>,
    /// Sockets that already lost a port because there were more than 15.
    #[serde(default)]
    pub left_out: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbMapController {
    pub matcher: ControllerMatch,
    /// A USB 3 controller. Older ones have other port names.
    pub xhci: bool,
    pub ports: Vec<UsbMapPort>,
}

/// How macOS finds the controller. Two controllers with the same PCI id need one of the
/// other two ways.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ControllerMatch {
    PciId { id: PciId, subsystem: Option<SubsystemId> },
    /// Bus, device and function.
    Place(u8, u8, u8),
    AcpiName(AcpiPath),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbMapPort {
    /// The number of the port on its controller, from 1.
    pub index: u8,
    pub speed: UsbSpeed,
    pub plug: UsbPlug,
    /// Something was plugged in here during the check.
    pub used_in_check: bool,
}

/// Apple's numbers for connectors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UsbPlug {
    TypeAUsb2,
    TypeAUsb3,
    TypeCUsb2,
    /// The port stays the same when the plug is turned around.
    TypeCWithSwitch,
    TypeCWithoutSwitch,
    /// Also for Bluetooth chips and cameras.
    Internal,
}

impl UsbPlug {
    const fn number(self) -> i128 {
        match self {
            UsbPlug::TypeAUsb2 => 0,
            UsbPlug::TypeAUsb3 => 3,
            UsbPlug::TypeCUsb2 => 8,
            UsbPlug::TypeCWithSwitch => 9,
            UsbPlug::TypeCWithoutSwitch => 10,
            UsbPlug::Internal => 255,
        }
    }
}

impl UsbMapPort {
    fn is_usb3(&self) -> bool {
        matches!(self.speed, UsbSpeed::Super | UsbSpeed::SuperPlus)
    }
}

impl UsbMapController {
    /// The ports that go into the map, sorted, and those that do not fit. Built-in devices
    /// come first, then ports that the user tried, then fast ports.
    pub fn split_ports(&self) -> (Vec<UsbMapPort>, Vec<UsbMapPort>) {
        let mut ports = self.ports.clone();
        ports.sort_by_key(|p| (p.plug != UsbPlug::Internal, !p.used_in_check, !p.is_usb3(), p.index));
        let mut left_out = ports.split_off(ports.len().min(MAX_PORTS));
        ports.sort_by_key(|port| port.index);
        left_out.sort_by_key(|port| port.index);
        (ports, left_out)
    }
}

fn text(value: impl ToString) -> Plist {
    Plist::Text(value.to_string())
}

fn dict<const N: usize>(entries: [(&str, Plist); N]) -> Plist {
    Plist::Dict(entries.into_iter().map(|(key, value)| (key.to_owned(), value)).collect())
}

/// The `Info.plist` of `UTBMap.kext`.
pub fn usb_map_plist(map: &UsbMap) -> Result<Vec<u8>, KextError> {
    let bad = |problem: &str| KextError::Invalid { name: "UTBMap.kext".into(), problem: problem.into() };
    let mut ids = BTreeSet::new();
    let mut personalities = Vec::new();
    let every = map.controllers.iter().map(|c| (&c.matcher, Some(c))).chain(map.open.iter().map(|matcher| (matcher, None)));
    for (number, (matcher, controller)) in every.enumerate() {
        let name = format!("Controller {}", number + 1);
        let mut entries = vec![
            ("CFBundleIdentifier".to_owned(), text(USB_TOOL_BOX)),
            ("IOClass".to_owned(), text("USBToolBox")),
            ("IOMatchCategory".to_owned(), text("USBToolBox")),
            ("IOProviderClass".to_owned(), text("IOPCIDevice")),
        ];
        match matcher {
            ControllerMatch::PciId { id, subsystem } => {
                if !ids.insert(*id) {
                    return Err(bad("two controllers have the same id"));
                }
                entries.push(("IOPCIPrimaryMatch".to_owned(), text(format!("0x{:04x}{:04x}", id.device, id.vendor))));
                if let Some(id) = subsystem {
                    entries.push(("IOPCISecondaryMatch".to_owned(), text(format!("0x{:04x}{:04x}", id.device, id.vendor))));
                }
            }
            ControllerMatch::Place(bus, device, function) => {
                let place = dict([("pcidebug", text(format!("{bus}:{device}:{function}")))]);
                entries.push(("IOPropertyMatch".to_owned(), place));
            }
            ControllerMatch::AcpiName(path) => {
                let name = path.as_str().trim_start_matches('\\').rsplit('.').next().unwrap_or_default();
                entries.push(("IONameMatch".to_owned(), text(name)));
            }
        }
        let Some(controller) = controller else {
            personalities.push((name, Plist::Dict(entries)));
            continue;
        };
        let mut seen = BTreeSet::new();
        if controller.ports.is_empty() || !controller.ports.iter().all(|port| port.index > 0 && seen.insert(port.index)) {
            return Err(bad("a port number is missing or used twice"));
        }
        let (ports, _) = controller.split_ports();
        let highest = ports.iter().map(|port| port.index).max().unwrap_or_default();
        let index = |index: u8| Plist::Data(u32::from(index).to_le_bytes().to_vec());
        let (mut slow, mut fast) = (0u32, 0u32);
        let named = ports.iter().map(|port| {
            let (kind, count) = match (controller.xhci, port.is_usb3()) {
                (true, true) => ("SS", &mut fast),
                (true, false) => ("HS", &mut slow),
                (false, _) => ("PRT", &mut slow),
            };
            *count += 1;
            // `PRT1`, but `HS01`.
            let name = if controller.xhci { format!("{kind}{count:02}") } else { format!("{kind}{count}") };
            let plug = || Plist::Integer(port.plug.number());
            // macOS Tahoe reads the two names with `usb-port`, and everything before it the other two.
            (name, dict([("UsbConnector", plug()), ("port", index(port.index)), ("usb-port-number", index(port.index)), ("usb-port-type", plug())]))
        });
        let named = Plist::Dict(named.collect());
        entries.push(("IOProviderMergeProperties".to_owned(), dict([("port-count", index(highest)), ("ports", named)])));
        personalities.push((name, Plist::Dict(entries)));
    }
    if map.controllers.is_empty() {
        return Err(bad("the map is empty"));
    }
    let info = dict([
        ("CFBundleDevelopmentRegion", text("English")),
        ("CFBundleIdentifier", text(USB_MAP_ID)),
        ("CFBundleInfoDictionaryVersion", text("6.0")),
        ("CFBundleName", text("UTBMap")),
        ("CFBundlePackageType", text("KEXT")),
        ("CFBundleShortVersionString", text(USB_MAP_VERSION)),
        ("CFBundleVersion", text(USB_MAP_VERSION)),
        ("IOKitPersonalities", Plist::Dict(personalities)),
        ("OSBundleLibraries", dict([(USB_TOOL_BOX, text("1.0.0"))])),
        ("OSBundleRequired", text("Root")),
    ]);
    Ok(info.to_xml().into_bytes())
}
