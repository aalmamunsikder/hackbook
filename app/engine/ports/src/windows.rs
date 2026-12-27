//! Reads the ports of the USB controllers from Windows, without administrator rights.
//!
//! `system` asks Windows and fills [`Host`]s, `raw` reads the answers that come as bytes, and this
//! file makes a [`Scan`] of them. Only `system` needs Windows, so the rules are tested everywhere.
//!
//! **Numbers.** Windows shows one hub inside an xHCI controller, with the USB 2 and the USB 3 ports
//! together. We take the number that it gives a port there as the number on the controller, like
//! USBToolBox does. That holds only for this kind of controller, and only if the answers about
//! the hub agree with each other. In all other cases there is no number, and so no map.

mod raw;
#[cfg(any(windows, hackbook_check_windows))]
mod system;

use std::collections::{BTreeMap, BTreeSet};

use hackbook_types::{AcpiPath, PciAddress, PciId, SubsystemId, UsbHostKind, UsbSpeed};

use crate::read::{clean, Behind, Controller, DeviceKind, Firmware, Plugged, Port, PortKey, Scan, DEEPEST};

#[cfg(any(windows, hackbook_check_windows))]
pub(crate) use system::read;

/// What Windows says about one controller. Nothing in it is private.
#[derive(Clone, Default)]
struct Host {
    /// Hardware ids and compatible ids.
    ids: Vec<String>,
    location_paths: Vec<String>,
    bus_number: Option<u32>,
    address: Option<u32>,
    /// Of the controller and of the PCI devices above it. 1 means that it never comes off.
    removal_policies: Vec<u32>,
    /// The hubs right below it. There should be one.
    hubs: Vec<Hub>,
}

#[derive(Clone, Default)]
struct Hub {
    count: Option<u8>,
    /// Only for a hub inside a controller.
    highest: Option<u8>,
    ports: Vec<Answers>,
    devices: Vec<Child>,
}

/// The answers about one port. `None` if Windows gave none that makes sense.
#[derive(Clone, Copy)]
struct Answers {
    port: u8,
    connection: Option<raw::Connection>,
    protocols: Option<raw::Protocols>,
    connector: Option<raw::Connector>,
}

/// Something that is plugged into a hub.
#[derive(Clone, Default)]
struct Child {
    port: Option<u32>,
    /// The name that it gives itself.
    name: Option<String>,
    /// Compatible ids of the device and of its parts.
    classes: Vec<String>,
    /// If it is a hub: what is plugged into it.
    behind: Vec<Child>,
}

fn scan(hosts: &[Host]) -> Scan {
    let mut found: BTreeMap<PciAddress, Controller> = BTreeMap::new();
    for controller in hosts.iter().filter_map(controller) {
        // Two with one address: then the address means something else than we think.
        if let Some(first) = found.get_mut(&controller.place) {
            first.complete = false;
            continue;
        }
        found.insert(controller.place, controller);
    }
    Scan { controllers: found.into_values().collect() }
}

/// Hexadecimal digits after `start` inside an id: `8086` in `PCI\VEN_8086&DEV_A0ED`.
fn after(id: &str, start: &str, digits: usize) -> Option<u32> {
    let text = id.split_once(start)?.1.get(..digits)?;
    text.bytes().all(|b| b.is_ascii_hexdigit()).then(|| u32::from_str_radix(text, 16).ok()).flatten()
}

/// `None` if it is not on PCI, or if its place is not known.
fn controller(host: &Host) -> Option<Controller> {
    let ids: Vec<String> = host.ids.iter().map(|id| id.to_uppercase()).filter(|id| id.starts_with("PCI\\")).collect();
    let find = |start: &str, digits| ids.iter().find_map(|id| after(id, start, digits));
    let vendor = u16::try_from(find("PCI\\VEN_", 4)?).ok().filter(|vendor| *vendor != 0 && *vendor != 0xffff)?;
    let id = PciId { vendor, device: u16::try_from(find("&DEV_", 4)?).ok()? };
    let place = place(host.bus_number?, host.address?)?;
    let kind = match find("&CC_", 6) {
        Some(0x0c_0300) => UsbHostKind::Uhci,
        Some(0x0c_0310) => UsbHostKind::Ohci,
        Some(0x0c_0320) => UsbHostKind::Ehci,
        Some(0x0c_0330) => UsbHostKind::Xhci,
        Some(0x0c_0340) => UsbHostKind::Usb4,
        _ => UsbHostKind::Unknown,
    };
    let (ports, complete) = match host.hubs.as_slice() {
        [hub] => ports(hub, place, kind),
        // Asleep, switched off, or not what we think.
        _ => (Vec::new(), false),
    };
    Some(Controller {
        place,
        id,
        // `SUBSYS_` has the device first, then the vendor.
        subsystem: find("&SUBSYS_", 8)
            .map(|both| SubsystemId { vendor: (both & 0xffff) as u16, device: (both >> 16) as u16 })
            .filter(|subsystem| subsystem.vendor != 0 && subsystem.vendor != 0xffff),
        acpi: host.location_paths.iter().find_map(|path| acpi(path)),
        kind,
        // What sits on the main bus is part of the PC. Behind that, a socket that allows
        // unplugging can be Thunderbolt, and then the ports may belong to a dock.
        removable: (place.segment, place.bus) != (0, 0) && host.removal_policies.iter().any(|policy| matches!(policy, 2 | 3)),
        ports,
        complete,
    })
}

/// Windows puts the segment above the 8 bits of the bus.
fn place(bus: u32, place: u32) -> Option<PciAddress> {
    let (device, function) = (u8::try_from(place >> 16).ok()?, u8::try_from(place & 0xffff).ok()?);
    (device < 32 && function < 8).then_some(PciAddress { segment: bus >> 8, bus: (bus & 0xff) as u8, device, function })
}

/// `ACPI(_SB_)#ACPI(PCI0)#ACPI(XHC_)`. With any other step in it, the controller has no name of
/// its own.
fn acpi(path: &str) -> Option<AcpiPath> {
    let names: Option<Vec<&str>> = path.split('#').map(|step| step.strip_prefix("ACPI(")?.strip_suffix(')')).collect();
    format!("\\{}", names?.join(".")).parse().ok()
}

/// The ports, and whether they are all there.
fn ports(hub: &Hub, place: PciAddress, kind: UsbHostKind) -> (Vec<Port>, bool) {
    // Only then is a number of Windows also that of the controller.
    let numbered = kind == UsbHostKind::Xhci && hub.count.is_some() && hub.count == hub.highest;
    let mut all: BTreeMap<u8, (UsbSpeed, raw::Connection, Option<raw::Connector>)> = BTreeMap::new();
    let mut twice = false;
    for answers in hub.ports.iter().filter(|answers| answers.port != 0) {
        // A port that did not answer is missing. The check then keeps what it saw before.
        let Some((speed, connection)) = speed(kind, answers.protocols).zip(answers.connection) else { continue };
        twice |= all.insert(answers.port, (speed, connection, answers.connector)).is_some();
    }
    let complete = hub.count.is_some_and(|count| all.len() == usize::from(count) && all.keys().last() == Some(&count))
        && hub.count == hub.highest
        && !twice
        && all.values().all(|(speed, ..)| *speed != UsbSpeed::Unknown);

    let is_fast = |port: u8| all.get(&port).map(|(speed, ..)| *speed == UsbSpeed::Super);
    // The other half, if Windows names one and it is of the other kind.
    let companion = |port: u8| {
        let other = all.get(&port)?.2?.companion?;
        (is_fast(other)? != is_fast(port)?).then_some(other)
    };
    // The slow ports that share their socket with a fast one. Of a Type-C socket without a
    // switch, both fast ports name the same slow one.
    let shared: BTreeSet<u8> = all.keys().filter(|port| is_fast(**port) == Some(true)).filter_map(|port| companion(*port)).collect();
    // If the firmware says nothing, Windows calls every port reachable. That tells nothing.
    let told = all.values().any(|(.., connector)| connector.is_some_and(|connector| !connector.reachable));

    let key = |port: u8| PortKey { controller: place, usb3: is_fast(port) == Some(true), own: port };
    let mut ports: Vec<Port> = all.iter().map(|(&port, (speed, connection, connector))| Port {
        key: key(port),
        number: numbered.then_some(port),
        speed: *speed,
        firmware: match connector {
            Some(connector) if connector.reachable && told => Firmware::Socket,
            // Built in or not used at all: Windows makes no difference. A device decides it.
            Some(connector) if !connector.reachable && connection.in_use => Firmware::BuiltIn,
            Some(connector) if !connector.reachable => Firmware::Unused,
            _ => Firmware::Unknown,
        },
        peer: companion(port).map(key),
        location: if shared.contains(&port) { Some(port.into()) } else { companion(port).filter(|_| is_fast(port) == Some(true)).map(u32::from) },
        type_c: connector.is_some_and(|connector| connector.type_c),
        device: connection.in_use.then(|| plugged(hub, port, connection.class)),
    }).collect();
    ports.sort_by_key(|port| port.key);
    (ports, complete)
}

/// `None` if a port of an xHCI controller did not say what it can do. How fast the fast ports
/// can be is not known, and it makes no difference for the map.
fn speed(kind: UsbHostKind, protocols: Option<raw::Protocols>) -> Option<UsbSpeed> {
    Some(match kind {
        UsbHostKind::Uhci | UsbHostKind::Ohci => UsbSpeed::Full,
        UsbHostKind::Ehci => UsbSpeed::High,
        UsbHostKind::Xhci => match protocols? {
            raw::Protocols { slow: true, usb3: false } => UsbSpeed::High,
            raw::Protocols { slow: false, usb3: true } => UsbSpeed::Super,
            _ => UsbSpeed::Unknown,
        },
        _ => UsbSpeed::Unknown,
    })
}

fn plugged(hub: &Hub, port: u8, class: [u8; 3]) -> Plugged {
    // For a moment after plugging in, Windows has no device yet.
    let mut here = hub.devices.iter().filter(|device| device.port == Some(port.into()));
    let device = here.next().filter(|_| here.next().is_none());
    let mut kinds = device.map(kinds).unwrap_or_default();
    kinds.push(DeviceKind::of(class));
    let mut found = Vec::new();
    if let Some(device) = device {
        behind(device, &[], &mut found);
    }
    Plugged {
        name: device.and_then(name),
        what: kinds.iter().min().copied().unwrap_or_default(),
        often_built_in: kinds.iter().any(|kind| kind.often_built_in()),
        behind: found,
    }
}

fn name(device: &Child) -> Option<String> {
    clean(device.name.as_deref()?)
}

fn kinds(device: &Child) -> Vec<DeviceKind> {
    let hub = is_hub(&device.classes).then_some(DeviceKind::Hub);
    hub.into_iter().chain(device.classes.iter().filter_map(|id| interface(id)).map(DeviceKind::of)).collect()
}

fn behind(hub: &Child, way: &[u8], found: &mut Vec<Behind>) {
    if way.len() >= DEEPEST {
        return;
    }
    for device in &hub.behind {
        let Some(port) = device.port.and_then(|port| u8::try_from(port).ok()) else { continue };
        let way = [way, &[port]].concat();
        found.push(Behind { way: way.clone(), name: name(device), what: kinds(device).into_iter().min().unwrap_or_default() });
        behind(device, &way, found);
    }
}

/// The driver of Windows for USB 3 has names of its own for hubs, and the older one only the class.
fn is_hub(classes: &[String]) -> bool {
    let known = |id: &String| ["USB\\USB20_HUB", "USB\\USB30_HUB"].iter().any(|hub| id.eq_ignore_ascii_case(hub));
    classes.iter().any(|id| known(id) || interface(id).is_some_and(|code| DeviceKind::of(code) == DeviceKind::Hub))
}

/// `USB\Class_e0&SubClass_01&Prot_01`: what a device or a part of it can do.
fn interface(id: &str) -> Option<[u8; 3]> {
    let id = id.to_uppercase();
    let id = id.strip_prefix("USB\\CLASS_").map(|_| id.as_str())?;
    let code = |start| after(id, start, 2).and_then(|code| u8::try_from(code).ok());
    // Some ids have only the class. For a camera that is enough.
    Some([code("CLASS_")?, code("&SUBCLASS_").unwrap_or(0), code("&PROT_").unwrap_or(0)])
}

#[cfg(test)]
mod tests {
    use hackbook_kexts::{ControllerMatch, UsbPlug};

    use super::*;
    use crate::{PortCheck, SocketKind};

    fn port(port: u8, usb3: bool) -> Answers {
        Answers {
            port,
            connection: Some(raw::Connection { in_use: false, class: [0; 3] }),
            protocols: Some(raw::Protocols { slow: !usb3, usb3 }),
            connector: Some(raw::Connector { reachable: true, type_c: false, companion: None }),
        }
    }

    impl Answers {
        fn with(mut self, companion: u8) -> Self {
            self.connector.as_mut().unwrap().companion = Some(companion);
            self
        }

        fn type_c(mut self) -> Self {
            self.connector.as_mut().unwrap().type_c = true;
            self
        }

        fn inside(mut self) -> Self {
            self.connector.as_mut().unwrap().reachable = false;
            self
        }

        fn used(mut self) -> Self {
            self.connection.as_mut().unwrap().in_use = true;
            self
        }
    }

    fn hub(ports: Vec<Answers>) -> Hub {
        let count = u8::try_from(ports.len()).ok();
        Hub { count, highest: count, ports, devices: Vec::new() }
    }

    fn host(hub: Hub) -> Host {
        Host {
            ids: vec![r"PCI\VEN_1B21&DEV_2142&SUBSYS_12341849&REV_00".into(), r"PCI\VEN_1B21&DEV_2142&CC_0C0330".into(), r"PCI\VEN_1B21&CC_0C03".into()],
            location_paths: vec!["PCIROOT(0)#PCI(1400)".into(), "ACPI(_SB_)#ACPI(PCI0)#ACPI(XHC_)".into()],
            bus_number: Some(0),
            address: Some(0x14_0000),
            removal_policies: vec![1],
            hubs: vec![hub],
        }
    }

    /// 1 and 5 are one socket, 2 and 6 another. 3 is a Bluetooth chip, and 4 is not reachable.
    fn usual() -> Host {
        let mut hub = hub(vec![
            port(1, false).with(5),
            port(2, false).with(6).type_c(),
            port(3, false).inside().used(),
            port(4, false).inside(),
            port(5, true).with(1),
            port(6, true).with(2).type_c(),
        ]);
        let classes = vec![r"USB\Class_e0&SubClass_01&Prot_01".into(), r"USB\Class_e0".into()];
        hub.devices.push(Child { port: Some(3), name: Some(" Radio\u{7}  ".into()), classes, behind: Vec::new() });
        host(hub)
    }

    fn only(host: &Host) -> Controller {
        let mut all = scan(std::slice::from_ref(host)).controllers;
        assert_eq!(all.len(), 1);
        all.remove(0)
    }

    #[test]
    fn a_usual_controller() {
        let found = only(&usual());
        assert_eq!(found.place.to_string(), "0000:00:14.0");
        assert_eq!((found.id.vendor, found.id.device), (0x1b21, 0x2142));
        assert_eq!(found.subsystem, Some(SubsystemId { vendor: 0x1849, device: 0x1234 }));
        assert_eq!(found.acpi.as_ref().map(AcpiPath::as_str), Some(r"\_SB.PCI0.XHC"));
        assert_eq!(found.kind, UsbHostKind::Xhci);
        assert!(found.complete && !found.removable);
        assert_eq!(found.ports.iter().filter_map(|port| port.number).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
        let firmware: Vec<Firmware> = found.ports.iter().map(|port| port.firmware).collect();
        assert_eq!(firmware[..4], [Firmware::Socket, Firmware::Socket, Firmware::BuiltIn, Firmware::Unused]);
        assert_eq!(found.ports[0].peer, Some(found.ports[4].key));
        assert_eq!(found.ports[4].peer, Some(found.ports[0].key));
        assert_eq!(found.ports[2].device, Some(Plugged { name: Some("Radio".into()), what: DeviceKind::Bluetooth, often_built_in: true, behind: Vec::new() }));
        assert_eq!(found.ports[4].speed, UsbSpeed::Super);
    }

    #[test]
    fn from_the_first_look_to_the_map() {
        let mut check = PortCheck::start(scan(&[usual()]));
        assert!(check.can_map());
        let mut later = usual();
        later.hubs[0].ports[4] = port(5, true).with(1).used();
        assert_eq!(check.update(scan(&[later])).len(), 1);
        let sockets = check.sockets();
        let kinds: Vec<(SocketKind, usize, bool)> = sockets.iter().map(|s| (s.kind, s.ports, s.tried)).collect();
        use SocketKind::{BuiltIn, Outside, Unclear};
        assert_eq!(kinds, [(Outside, 2, true), (Outside, 2, false), (BuiltIn, 1, true), (Unclear, 1, false)]);
        let map = check.outcome(false).map.unwrap();
        assert_eq!(map.controllers[0].matcher, ControllerMatch::Place(0, 0x14, 0));
        let plugs: Vec<(u8, UsbPlug)> = map.controllers[0].ports.iter().map(|port| (port.index, port.plug)).collect();
        use UsbPlug::{Internal, TypeAUsb2, TypeAUsb3, TypeCWithSwitch};
        assert_eq!(plugs, [(1, TypeAUsb3), (2, TypeCWithSwitch), (3, Internal), (4, TypeAUsb2), (5, TypeAUsb3), (6, TypeCWithSwitch)]);
        assert!(check.still_fits(&map));
    }

    /// 16 slow ports and 10 fast ones. Four fast sockets and two slow ones, and nothing else can be reached.
    #[test]
    fn a_pc_that_names_its_sockets_needs_no_help() {
        let ports = (1..=26).map(|number| match number {
            1..=4 => port(number, false).with(number + 16),
            5 | 6 => port(number, false),
            17..=20 => port(number, true).with(number - 16),
            _ => port(number, number > 16).inside(),
        });
        let check = PortCheck::start(scan(&[host(hub(ports.collect()))]));
        assert!(check.too_many() && check.sure());
        let outcome = check.outcome(false);
        assert!(outcome.left_out.is_empty());
        let map = outcome.map.unwrap();
        let kept: Vec<u8> = map.controllers[0].ports.iter().map(|port| port.index).collect();
        assert!(map.left_out == 0 && [1, 2, 3, 4, 5, 6, 17, 18, 19, 20].iter().all(|number| kept.contains(number)), "{kept:?}");
    }

    #[test]
    fn a_type_c_socket_without_a_switch() {
        // 2 names only one of the two fast ports, but both of them name 2.
        let check = |two: Answers| {
            let ports = vec![port(1, false).inside(), two, port(3, true).with(2).type_c(), port(4, true).with(2).type_c()];
            PortCheck::start(scan(&[host(hub(ports))])).sockets()
        };
        let sockets = check(port(2, false).with(3).type_c());
        assert_eq!(sockets.iter().map(|s| s.ports).collect::<Vec<_>>(), [1, 3]);
        assert!(sockets[1].type_c);
        // It names none, so nothing says for certain that they belong together.
        assert_eq!(check(port(2, false)).len(), 4);
    }

    #[test]
    fn numbers_only_if_everything_agrees() {
        let can_map = |change: &dyn Fn(&mut Host)| {
            let mut host = usual();
            change(&mut host);
            PortCheck::start(scan(&[host])).can_map()
        };
        assert!(can_map(&|_| {}));
        assert!(!can_map(&|host| host.hubs[0].highest = Some(8)), "the highest number is another one");
        assert!(!can_map(&|host| host.hubs[0].highest = None), "maybe not the hub of the controller");
        assert!(!can_map(&|host| host.hubs[0].count = None));
        assert!(!can_map(&|host| host.hubs[0].ports[1].connection = None), "one port says nothing");
        assert!(!can_map(&|host| host.hubs[0].ports[1].protocols = None));
        assert!(!can_map(&|host| host.hubs[0].ports[1].protocols = Some(raw::Protocols { slow: true, usb3: true })), "two kinds at once");
        assert!(!can_map(&|host| host.hubs[0].ports[1].protocols = Some(raw::Protocols { slow: false, usb3: false })));
        assert!(!can_map(&|host| host.hubs[0].ports[1].port = 1), "the same number twice");
        assert!(!can_map(&|host| host.hubs[0].ports[5].port = 9), "a gap");
        assert!(!can_map(&|host| host.hubs.push(Hub::default())), "two hubs");
        assert!(!can_map(&|host| host.hubs.clear()));
        assert!(!can_map(&|host| host.ids[1] = r"PCI\VEN_1B21&DEV_2142&CC_0C0320".into()), "another kind of controller");
        // What sits in the socket is not needed for the numbers.
        assert!(can_map(&|host| host.hubs[0].ports.iter_mut().for_each(|port| port.connector = None)));
    }

    #[test]
    fn a_port_that_is_silent_for_a_moment_changes_nothing() {
        let mut check = PortCheck::start(scan(&[usual()]));
        let mut silent = usual();
        silent.hubs[0].ports[0].connection = None;
        assert!(check.update(scan(&[silent])).is_empty());
        let mut asleep = usual();
        asleep.hubs.clear();
        assert!(check.update(scan(&[asleep])).is_empty());
        assert!(check.update(Scan::default()).is_empty());
        assert!(check.can_map());
    }

    #[test]
    fn firmware_that_says_nothing() {
        let found = only(&host(hub(vec![port(1, false), port(2, false).used()])));
        assert!(found.ports.iter().all(|port| port.firmware == Firmware::Unknown));
        // Without the device in the list, there is only no name.
        assert_eq!(found.ports[1].device, Some(Plugged::default()));
    }

    /// A hub in the first socket, with a stick, a second hub and a keyboard behind that one.
    #[test]
    fn what_is_behind_a_hub() {
        let child = |port, name: &str, class: &str, behind| Child { port: Some(port), name: Some(name.into()), classes: vec![class.into()], behind };
        let keyboard = child(4, "Keys", r"USB\Class_03&SubClass_01&Prot_01", Vec::new());
        let inner = child(2, "Inner Hub", r"USB\USB20_HUB", vec![keyboard]);
        let stick = child(1, "Red Stick", r"USB\Class_08&SubClass_06&Prot_50", Vec::new());
        let mut with_hub = usual();
        with_hub.hubs[0].ports[0] = port(1, false).with(5).used();
        with_hub.hubs[0].devices.push(child(1, "Outer Hub", r"USB\Class_09&SubClass_00&Prot_01", vec![inner.clone()]));
        let mut check = PortCheck::start(scan(&[with_hub.clone()]));
        let device = only(&with_hub).ports[0].device.clone().unwrap();
        assert_eq!((device.what, device.name.as_deref(), device.often_built_in), (DeviceKind::Hub, Some("Outer Hub"), false));
        let found: Vec<_> = device.behind.iter().map(|one| (one.way.clone(), one.name.as_deref().unwrap(), one.what)).collect();
        assert_eq!(found, [(vec![2], "Inner Hub", DeviceKind::Hub), (vec![2, 4], "Keys", DeviceKind::Keyboard)]);
        // The hub was there already, and the stick in it is news for its socket.
        with_hub.hubs[0].devices[1].behind.push(stick);
        assert_eq!(check.update(scan(&[with_hub.clone()])), [0]);
        assert!(check.update(scan(&[with_hub.clone()])).is_empty());
        // Hubs in hubs without an end give an end.
        let mut endless = inner;
        for _ in 0..50 {
            endless = child(1, "Hub", r"USB\USB30_HUB", vec![endless]);
        }
        with_hub.hubs[0].devices[1] = endless;
        assert_eq!(only(&with_hub).ports[0].device.as_ref().unwrap().behind.len(), DEEPEST);
    }

    #[test]
    fn halves_that_do_not_fit() {
        // Two slow ports, a port that is not there, and one that names itself through another.
        let found = only(&host(hub(vec![port(1, false).with(2), port(2, false).with(1), port(3, true).with(99), port(4, true).with(3)])));
        assert!(found.ports.iter().all(|port| port.peer.is_none() && port.location.is_none()));
    }

    #[test]
    fn old_controllers_have_no_numbers() {
        let mut old = usual();
        old.ids[1] = r"PCI\VEN_1B21&DEV_2142&CC_0C0320".into();
        old.hubs[0].ports.iter_mut().for_each(|port| port.protocols = None);
        let found = only(&old);
        assert_eq!(found.kind, UsbHostKind::Ehci);
        assert_eq!(found.ports.len(), 6);
        assert!(found.ports.iter().all(|port| port.number.is_none() && port.speed == UsbSpeed::High && !port.key.usb3));
    }

    #[test]
    fn controllers_without_a_clear_place() {
        let gone = |change: &dyn Fn(&mut Host)| {
            let mut host = usual();
            change(&mut host);
            scan(&[host]).controllers.is_empty()
        };
        assert!(gone(&|host| host.bus_number = None));
        assert!(gone(&|host| host.address = Some(0xffff_ffff)));
        assert!(gone(&|host| host.ids = vec![r"ACPI\VEN_ABCD&DEV_0001".into()]));
        assert!(gone(&|host| host.ids.clear()));
        // Two at the same place: only one, and it gets no map.
        assert!(!only_one_of(&[usual(), usual()]).complete);
    }

    fn only_one_of(hosts: &[Host]) -> Controller {
        let all = scan(hosts).controllers;
        assert_eq!(all.len(), 1);
        all[0].clone()
    }

    #[test]
    fn docks_and_cards() {
        let removable = |bus, policies: &[u32]| {
            only(&Host { bus_number: Some(bus), removal_policies: policies.to_vec(), ..usual() }).removable
        };
        assert!(removable(3, &[1, 3]));
        assert!(removable(3, &[2]));
        assert!(!removable(3, &[1, 1]));
        assert!(!removable(3, &[]));
        // The main bus never comes off, whatever Windows says.
        assert!(!removable(0, &[3]));
        assert!(removable(0x100, &[3]));
    }

    #[test]
    fn names() {
        assert_eq!(acpi("ACPI(_SB_)#ACPI(PCI0)#ACPI(PEG0)#PCI(0000)"), None);
        assert_eq!(acpi("PCIROOT(0)#PCI(1400)"), None);
        assert_eq!(acpi(""), None);
        assert_eq!(interface(r"USB\Class_0E&SubClass_03&Prot_00"), Some([0x0e, 3, 0]));
        assert_eq!(interface(r"USB\Class_0E"), Some([0x0e, 0, 0]));
        assert_eq!(interface(r"USB\DevClass_0E&SubClass_03&Prot_00"), None);
        assert_eq!(interface(r"USB\Class_é"), None);
    }
}

/// On a real PC. It can have no controller at all, for example in a virtual machine.
#[cfg(all(test, windows))]
mod on_windows {
    #[test]
    fn reads_this_computer() {
        let scan = crate::read(std::path::Path::new("/"));
        for controller in &scan.controllers {
            assert_ne!(controller.id.vendor, 0);
            assert!(controller.ports.len() < 256);
            assert!(controller.ports.iter().all(|port| port.number.is_none_or(|number| number == port.key.own)));
            assert!(controller.ports.iter().all(|port| port.key.controller == controller.place));
        }
        // No panic in what comes after it either.
        let check = crate::PortCheck::start(scan);
        let _ = (check.sockets(), check.outcome(false));
    }
}
