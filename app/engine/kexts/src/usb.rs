//! Our own USB map: `HackbookUSB.kext`, a kext without code that tells macOS which ports exist
//! (04, section 3.13). macOS can use at most 15 ports on each controller.
//!
//! macOS has a driver for such maps itself, because Apple's own maps work the same way. It takes a
//! map only for the Mac model that is named in it. What it finds in a map wins over the firmware:
//! `AppleUSBXHCIPCI::createPort` of macOS 15.4 asks only the map if there is one.
//!
//! Apple's driver adds maps together. So a controller whose name is also in a map of Apple would get
//! the ports of both. Only such a PC still needs USBToolBox, which clears away the map of Apple.
//!
//! `XhciPortLimit` is never used to get around that: it can damage data.

use std::collections::BTreeSet;

use hackbook_types::{AcpiPath, MacModelId, MacRelease, PciId, SubsystemId, UsbSpeed};
use serde::{Deserialize, Serialize};

use crate::plist::Plist;
use crate::KextError;

/// A USB 3 socket counts as two ports.
pub const MAX_PORTS: usize = 15;
/// The `CFBundleIdentifier` of our map.
pub const USB_MAP_ID: &str = "org.hackbook.usbmap";
/// This key in the `Info.plist` of our map says that the person has chosen the ports by hand. It says nothing about them.
pub const USB_BY_HAND: &str = "HackbookPortsByHand";
/// The file on a drive that has the key.
pub const USB_MAP_INFO: &str = "EFI/OC/Kexts/HackbookUSB.kext/Contents/Info.plist";
pub(crate) const USB_MAP_VERSION: &str = "1.1.0";
pub(crate) const USB_TOOL_BOX: &str = "com.dhinakg.USBToolBox.kext";

/// The result of the USB check.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbMap {
    pub controllers: Vec<UsbMapController>,
    /// Controllers whose ports are not known well enough. macOS asks the firmware about them.
    #[serde(default)]
    pub open: Vec<ControllerMatch>,
    /// Sockets that already lost a port because there were more than 15.
    #[serde(default)]
    pub left_out: usize,
    /// A controller has a name that maps of Apple use too, see [`is_name_of_apple`].
    #[serde(default)]
    pub apple_names: bool,
    /// The person has chosen the ports, so one that they need can be off.
    #[serde(default)]
    pub by_hand: bool,
}

impl UsbMap {
    /// Startup files with the other map would do the same. The order of the controllers says nothing: cards can change places.
    pub fn makes_the_same(&self, other: &UsbMap) -> bool {
        let plain = |controller: &UsbMapController| {
            let mut controller = controller.clone();
            controller.ports.iter_mut().for_each(|port| port.used_in_check = false);
            controller
        };
        let theirs: Vec<_> = other.controllers.iter().map(plain).collect();
        (self.left_out, self.apple_names, self.by_hand) == (other.left_out, other.apple_names, other.by_hand)
            && (self.controllers.len(), self.open.len()) == (other.controllers.len(), other.open.len())
            && self.controllers.iter().all(|controller| theirs.contains(&plain(controller)))
            && self.open.iter().all(|matcher| other.open.contains(matcher))
    }
}

/// `XHC1` and `EHC1` are the names of controllers in real Macs, and macOS has maps for them.
pub fn is_name_of_apple(path: &AcpiPath) -> bool {
    let name = path.as_str().rsplit(['.', '\\']).next().unwrap_or_default();
    ["XHC", "EHC"].iter().any(|kind| name.strip_prefix(kind).is_some_and(|rest| matches!(rest.as_bytes(), [b'1'..=b'9'])))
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

/// The driver that reads the map.
fn driver(map: &UsbMap, release: MacRelease) -> (&'static str, &'static str) {
    match release {
        _ if map.apple_names => (USB_TOOL_BOX, "USBToolBox"),
        // Newer macOS still has this older one, so an update of macOS does not switch the map off.
        MacRelease::HighSierra | MacRelease::Mojave => ("com.apple.driver.AppleUSBMergeNub", "AppleUSBMergeNub"),
        _ => ("com.apple.driver.AppleUSBHostMergeProperties", "AppleUSBHostMergeProperties"),
    }
}

/// The `Info.plist` of `HackbookUSB.kext`, for a PC that says it is this Mac model.
pub fn usb_map_plist(map: &UsbMap, model: &MacModelId, release: MacRelease) -> Result<Vec<u8>, KextError> {
    let bad = |problem: &str| KextError::Invalid { name: "HackbookUSB.kext".into(), problem: problem.into() };
    let (identifier, class) = driver(map, release);
    let id_data = |id: u16| Plist::Data(u32::from(id).to_le_bytes().to_vec());
    let mut ids = BTreeSet::new();
    let mut personalities = Vec::new();
    // An entry without ports only makes USBToolBox clear away the map of Apple.
    let open = map.open.iter().filter(|_| map.apple_names).map(|matcher| (matcher, None));
    let every = map.controllers.iter().map(|c| (&c.matcher, Some(c))).chain(open);
    for (number, (matcher, controller)) in every.enumerate() {
        let name = format!("Controller {}", number + 1);
        let mut entries = vec![("CFBundleIdentifier".to_owned(), text(identifier)), ("IOClass".to_owned(), text(class))];
        // How the PCI device below the controller is found.
        let mut found_by = Vec::new();
        match matcher {
            ControllerMatch::PciId { id, subsystem } => {
                if !ids.insert(*id) {
                    return Err(bad("two controllers have the same id"));
                }
                if map.apple_names {
                    found_by.push(("IOPCIPrimaryMatch".to_owned(), text(format!("0x{:04x}{:04x}", id.device, id.vendor))));
                    if let Some(id) = subsystem {
                        found_by.push(("IOPCISecondaryMatch".to_owned(), text(format!("0x{:04x}{:04x}", id.device, id.vendor))));
                    }
                } else {
                    // Only a driver of the PCI device itself can use the two keys above.
                    let mut same = vec![("device-id".to_owned(), id_data(id.device)), ("vendor-id".to_owned(), id_data(id.vendor))];
                    if let Some(id) = subsystem {
                        same.extend([("subsystem-id".to_owned(), id_data(id.device)), ("subsystem-vendor-id".to_owned(), id_data(id.vendor))]);
                    }
                    found_by.push(("IOPropertyMatch".to_owned(), Plist::Dict(same)));
                }
            }
            ControllerMatch::Place(bus, device, function) => {
                let place = dict([("pcidebug", text(format!("{bus}:{device}:{function}")))]);
                found_by.push(("IOPropertyMatch".to_owned(), place));
            }
            ControllerMatch::AcpiName(path) => {
                let name = path.as_str().trim_start_matches('\\').rsplit('.').next().unwrap_or_default();
                found_by.push(("IONameMatch".to_owned(), text(name)));
            }
        }
        if map.apple_names {
            entries.extend([("IOMatchCategory".to_owned(), text("USBToolBox")), ("IOProviderClass".to_owned(), text("IOPCIDevice"))]);
            entries.append(&mut found_by);
        } else {
            entries.extend([
                ("IOParentMatch".to_owned(), Plist::Dict(found_by)),
                ("IOProviderClass".to_owned(), text("AppleUSBHostController")),
                ("model".to_owned(), text(model)),
            ]);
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
    let libraries: Vec<_> = map.apple_names.then(|| (USB_TOOL_BOX.to_owned(), text("1.0.0"))).into_iter().collect();
    let mut info = vec![
        ("CFBundleDevelopmentRegion", text("English")),
        ("CFBundleIdentifier", text(USB_MAP_ID)),
        ("CFBundleInfoDictionaryVersion", text("6.0")),
        ("CFBundleName", text("HackbookUSB")),
        ("CFBundlePackageType", text("KEXT")),
        ("CFBundleShortVersionString", text(USB_MAP_VERSION)),
        ("CFBundleVersion", text(USB_MAP_VERSION)),
        ("IOKitPersonalities", Plist::Dict(personalities)),
        ("OSBundleLibraries", Plist::Dict(libraries)),
        ("OSBundleRequired", text("Root")),
    ];
    if map.by_hand {
        info.push((USB_BY_HAND, Plist::Bool(true)));
    }
    let info = Plist::Dict(info.into_iter().map(|(key, value)| (key.to_owned(), value)).collect());
    Ok(info.to_xml().into_bytes())
}

/// Whether this `Info.plist` is a map with ports that a person has chosen.
pub fn is_usb_map_by_hand(info: &[u8]) -> bool {
    Plist::read(info).is_ok_and(|info| info.get(USB_BY_HAND) == Some(&Plist::Bool(true)))
}

/// Whether this `Info.plist` has exactly these ports with these plugs. `None` if it is no map that we can read.
pub fn is_usb_map_of(info: &[u8], map: &UsbMap) -> Option<bool> {
    let port = |one: &Plist| match (one.get("port")?, one.get("UsbConnector")?) {
        (Plist::Data(index), Plist::Integer(plug)) => Some((*index.first()?, *plug)),
        _ => None,
    };
    let mut there = Vec::new();
    for (_, one) in Plist::read(info).ok()?.get("IOKitPersonalities")?.dict()? {
        // An entry for a controller that is left to macOS has no ports.
        let Some(ports) = one.get("IOProviderMergeProperties") else { continue };
        let mut ports = ports.get("ports")?.dict()?.iter().map(|(_, one)| port(one)).collect::<Option<Vec<_>>>()?;
        ports.sort_unstable();
        there.push(ports);
    }
    let mut wanted: Vec<Vec<(u8, i128)>> = map.controllers.iter().map(|one| {
        let mut ports: Vec<_> = one.split_ports().0.iter().map(|port| (port.index, port.plug.number())).collect();
        ports.sort_unstable();
        ports
    }).collect();
    there.sort_unstable();
    wanted.sort_unstable();
    Some(there == wanted)
}
