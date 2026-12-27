//! Reads the ports of the USB controllers from Linux. Everything here is open to a normal
//! user, and nothing is written. On Windows, `windows` does the same.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use hackbook_types::{AcpiPath, PciAddress, PciId, SubsystemId, UsbHostKind, UsbSpeed};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub controllers: Vec<Controller>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Controller {
    pub place: PciAddress,
    pub id: PciId,
    pub subsystem: Option<SubsystemId>,
    pub acpi: Option<AcpiPath>,
    pub kind: UsbHostKind,
    /// The system says that it can be unplugged, for example with a dock.
    pub removable: bool,
    pub ports: Vec<Port>,
    /// As many ports were found as the controller says it has.
    pub complete: bool,
}

/// One port. A USB 3 socket has two of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub key: PortKey,
    /// The number on the controller, as macOS counts too. `None` if the system does not say it
    /// for certain.
    pub number: Option<u8>,
    pub speed: UsbSpeed,
    pub firmware: Firmware,
    /// The other half of the same socket.
    pub peer: Option<PortKey>,
    /// Ports with the same value are in the same place.
    pub location: Option<u32>,
    pub type_c: bool,
    pub device: Option<Plugged>,
}

/// Names a port for as long as the computer runs. Each half counts from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PortKey {
    pub controller: PciAddress,
    pub usb3: bool,
    pub own: u8,
}

/// What the firmware says about a port. It can be wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Firmware {
    Socket,
    BuiltIn,
    Unused,
    Unknown,
}

/// The name is only for the screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plugged {
    pub name: Option<String>,
    pub what: DeviceKind,
    /// A Bluetooth chip or a camera. They are usually built in.
    pub often_built_in: bool,
    /// Everything behind a hub, also behind a second hub in the first one.
    pub behind: Vec<Behind>,
}

/// Something that is plugged into a hub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Behind {
    /// The numbers of the ports from hub to hub, so that something new is recognised without its name.
    pub way: Vec<u8>,
    pub name: Option<String>,
    pub what: DeviceKind,
}

/// What a device is for. One that does several things counts as the first of these that fits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeviceKind {
    Hub,
    Bluetooth,
    Camera,
    Drive,
    Keyboard,
    Mouse,
    #[default]
    Other,
}

impl DeviceKind {
    /// From the class, the subclass and the protocol of the device or of a part of it.
    pub(crate) fn of(code: [u8; 3]) -> DeviceKind {
        match code {
            [0x09, ..] => DeviceKind::Hub,
            [0xe0, 1, 1] => DeviceKind::Bluetooth,
            [0x0e, ..] => DeviceKind::Camera,
            [0x08, ..] => DeviceKind::Drive,
            [0x03, 1, 1] => DeviceKind::Keyboard,
            [0x03, 1, 2] => DeviceKind::Mouse,
            _ => DeviceKind::Other,
        }
    }

    pub(crate) fn often_built_in(self) -> bool {
        matches!(self, DeviceKind::Bluetooth | DeviceKind::Camera)
    }
}

const LONGEST_NAME: usize = 60;
/// USB allows five hubs, one behind the other.
pub(crate) const DEEPEST: usize = 5;

fn text(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    Some(text.trim().to_owned()).filter(|text| !text.is_empty())
}

fn hex(path: &Path) -> Option<u32> {
    let text = text(path)?;
    u32::from_str_radix(text.strip_prefix("0x").unwrap_or(&text), 16).ok()
}

fn hex16(path: &Path) -> Option<u16> {
    hex(path).and_then(|n| n.try_into().ok())
}

fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
    names.sort();
    names
}

/// The last part of where a link points to.
fn link(path: &Path) -> Option<String> {
    Some(fs::read_link(path).ok()?.file_name()?.to_str()?.to_owned())
}

/// `usb2-port14` to the bus 2 and the port 14.
fn port_name(name: &str) -> Option<(u16, u8)> {
    let (bus, port) = name.strip_prefix("usb")?.split_once("-port")?;
    Some((bus.parse().ok()?, port.parse().ok()?))
}

/// The hub inside a controller that holds one half of its ports.
struct Half {
    controller: PciAddress,
    usb3: bool,
    speed: UsbSpeed,
    dir: PathBuf,
}

/// `root` is `/`, or the folder of a made-up system, which looks like Linux everywhere.
pub fn read(root: &Path) -> Scan {
    #[cfg(any(windows, hackbook_check_windows))]
    if cfg!(windows) && root == Path::new("/") {
        return crate::windows::read();
    }
    let devices = root.join("sys/bus/usb/devices");
    let mut halves: BTreeMap<u16, Half> = BTreeMap::new();
    for name in names(&devices) {
        let Some(bus) = name.strip_prefix("usb").and_then(|bus| bus.parse().ok()) else { continue };
        let dir = devices.join(&name);
        // The link ends in `0000:00:14.0/usb1`. Controllers that are not on PCI don't matter here.
        let Ok(target) = fs::read_link(&dir) else { continue };
        let place = target.parent().and_then(Path::file_name).and_then(|name| name.to_str()).and_then(|name| name.parse().ok());
        let Some(controller) = place else { continue };
        let speed = match text(&dir.join("speed")).as_deref() {
            Some("1.5") => UsbSpeed::Low,
            Some("12") => UsbSpeed::Full,
            Some("480") => UsbSpeed::High,
            Some("5000") => UsbSpeed::Super,
            Some("10000" | "20000" | "20000x2") => UsbSpeed::SuperPlus,
            _ => UsbSpeed::Unknown,
        };
        halves.insert(bus, Half { controller, usb3: matches!(speed, UsbSpeed::Super | UsbSpeed::SuperPlus), speed, dir });
    }

    let mut found: BTreeMap<PciAddress, Controller> = BTreeMap::new();
    let mut seen_halves = Vec::new();
    for (bus, half) in &halves {
        let pci = root.join(format!("sys/bus/pci/devices/{}", half.controller));
        if !found.contains_key(&half.controller) {
            let Some(controller) = controller(&pci, half.controller) else { continue };
            found.insert(half.controller, controller);
        }
        let Some(controller) = found.get_mut(&half.controller) else { continue };
        let ports = ports(*bus, half, &halves);
        let promised = text(&half.dir.join("maxchild")).and_then(|n| n.parse::<usize>().ok());
        // Two hubs of the same kind would give two ports the same name.
        let twice = seen_halves.contains(&(half.controller, half.usb3));
        seen_halves.push((half.controller, half.usb3));
        controller.complete &= promised == Some(ports.len()) && half.speed != UsbSpeed::Unknown && !twice;
        if !twice {
            controller.ports.extend(ports);
        }
    }
    let mut controllers: Vec<Controller> = found.into_values().collect();
    for controller in &mut controllers {
        controller.ports.sort_by_key(|port| port.key);
    }
    Scan { controllers }
}

fn controller(pci: &Path, place: PciAddress) -> Option<Controller> {
    let subsystem = (hex16(&pci.join("subsystem_vendor")), hex16(&pci.join("subsystem_device")));
    Some(Controller {
        place,
        id: PciId { vendor: hex16(&pci.join("vendor"))?, device: hex16(&pci.join("device"))? },
        subsystem: match subsystem {
            (Some(vendor), Some(device)) if vendor != 0 && vendor != 0xffff => Some(SubsystemId { vendor, device }),
            _ => None,
        },
        acpi: text(&pci.join("firmware_node/path")).and_then(|path| path.parse().ok()),
        kind: match hex(&pci.join("class")).map(|class| class & 0xff) {
            Some(0x00) => UsbHostKind::Uhci,
            Some(0x10) => UsbHostKind::Ohci,
            Some(0x20) => UsbHostKind::Ehci,
            Some(0x30) => UsbHostKind::Xhci,
            Some(0x40) => UsbHostKind::Usb4,
            _ => UsbHostKind::Unknown,
        },
        removable: is_removable(pci),
        ports: Vec::new(),
        complete: true,
    })
}

/// The controller is in something that can be unplugged. The kernel says it if the firmware marks the socket. For other
/// PCs, everything behind a socket of a Thunderbolt chip counts, but not the chip's own controller: its ports are in the PC.
fn is_removable(pci: &Path) -> bool {
    let whole = fs::canonicalize(pci).unwrap_or_else(|_| pci.to_owned());
    let on_pci = |dir: &Path| dir.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.parse::<PciAddress>().is_ok());
    let inside = |dir: &Path| names(dir).into_iter().map(|name| dir.join(name)).filter(|dir| on_pci(dir)).collect::<Vec<_>>();
    // The chip's own bridge has a port with the part that runs Thunderbolt.
    let is_socket = |chip: &Path| inside(chip).iter().flat_map(|port| inside(port)).any(|part| hex(&part.join("class")) == Some(0x0c_0340));
    let steps: Vec<&Path> = whole.ancestors().take_while(|dir| on_pci(dir)).collect();
    steps.iter().any(|dir| text(&dir.join("removable")).as_deref() == Some("removable")) || steps.iter().skip(3).any(|chip| is_socket(chip))
}

fn ports(bus: u16, half: &Half, halves: &BTreeMap<u16, Half>) -> Vec<Port> {
    let dir = half.dir.join(format!("{bus}-0:1.0"));
    let one = |name: String| {
        let (_, own) = port_name(&name).filter(|(of, _)| *of == bus)?;
        let port = dir.join(&name);
        let peer = link(&port.join("peer")).and_then(|name| {
            let (bus, own) = port_name(&name)?;
            let other = halves.get(&bus).filter(|other| other.controller == half.controller && other.usb3 != half.usb3)?;
            Some(PortKey { controller: other.controller, usb3: other.usb3, own })
        });
        Some(Port {
            key: PortKey { controller: half.controller, usb3: half.usb3, own },
            number: hex(&port.join("firmware_node/adr")).and_then(|adr| u8::try_from(adr).ok()).filter(|n| *n > 0),
            speed: half.speed,
            firmware: match text(&port.join("connect_type")).as_deref() {
                Some("hotplug") => Firmware::Socket,
                Some("hardwired") => Firmware::BuiltIn,
                Some("not used") => Firmware::Unused,
                _ => Firmware::Unknown,
            },
            peer,
            location: hex(&port.join("location")).filter(|location| *location != 0),
            type_c: port.join("connector").exists(),
            device: port.join("device").exists().then(|| plugged(&port.join("device"))),
        })
    };
    names(&dir).into_iter().filter_map(one).collect()
}

/// A name as it can be shown.
pub(crate) fn clean(name: &str) -> Option<String> {
    let clean: String = name.chars().filter(|c| !c.is_control()).take(LONGEST_NAME).collect();
    Some(clean.trim().to_owned()).filter(|name| !name.is_empty())
}

/// The parts of a device are folders such as `1-6:1.0`, and what is behind a hub such as `1-6.2`.
fn plugged(dir: &Path) -> Plugged {
    let kinds = kinds(dir);
    let what = kinds.iter().min().copied().unwrap_or_default();
    let mut found = Vec::new();
    if what == DeviceKind::Hub {
        // `device` is only a link, and the names below the hub begin with its real name.
        let real = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned());
        behind(&real, &[], &mut found);
    }
    Plugged { name: product(dir), what, often_built_in: kinds.iter().any(|kind| kind.often_built_in()), behind: found }
}

fn product(dir: &Path) -> Option<String> {
    text(&dir.join("product")).and_then(|name| clean(&name))
}

fn kinds(dir: &Path) -> Vec<DeviceKind> {
    let part = |name: &String| {
        let code = |file: &str| hex(&dir.join(name).join(file)).and_then(|code| u8::try_from(code).ok());
        Some(DeviceKind::of([code("bInterfaceClass")?, code("bInterfaceSubClass").unwrap_or(0), code("bInterfaceProtocol").unwrap_or(0)]))
    };
    names(dir).iter().filter(|name| name.contains(':')).filter_map(part).collect()
}

fn behind(hub: &Path, way: &[u8], found: &mut Vec<Behind>) {
    if way.len() >= DEEPEST {
        return;
    }
    let own = hub.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    for name in names(hub) {
        let Some(port) = name.strip_prefix(own).and_then(|rest| rest.strip_prefix('.')).and_then(|port| port.parse().ok()) else { continue };
        let (dir, way) = (hub.join(&name), [way, &[port]].concat());
        let what = kinds(&dir).into_iter().min().unwrap_or_default();
        found.push(Behind { way: way.clone(), name: product(&dir), what });
        if what == DeviceKind::Hub {
            behind(&dir, &way, found);
        }
    }
}
