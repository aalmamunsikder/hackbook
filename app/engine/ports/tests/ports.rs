//! Made-up PCs in a folder that looks like `/sys`. Windows has no such links and names.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use hackbook_kexts::{usb_map_plist, ControllerMatch, UsbPlug, MAX_PORTS};
use hackbook_ports::{read, Choice, DeviceKind, HandRow, Locked, Place, Plug, PortCheck, Reach, SocketKind, Switch, Used};
use hackbook_types::MacRelease;

static COUNT: AtomicU32 = AtomicU32::new(0);

struct Pc(PathBuf);

impl Drop for Pc {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn put(dir: &Path, name: &str, text: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join(name), format!("{text}\n")).unwrap();
}

impl Pc {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("hackbook-ports-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(root.join("sys/bus/usb/devices")).unwrap();
        fs::create_dir_all(root.join("sys/bus/pci/devices")).unwrap();
        Pc(root)
    }

    fn pci(&self, place: &str) -> PathBuf {
        self.0.join("sys/devices/pci0000:00").join(place)
    }

    fn controller(&self, place: &str, device: &str, name: &str) -> &Self {
        let dir = self.pci(place);
        for (file, text) in [("vendor", "0x1b21"), ("device", device), ("class", "0x0c0330"), ("subsystem_vendor", "0x1849"), ("subsystem_device", "0x1234")] {
            put(&dir, file, text);
        }
        put(&dir.join("firmware_node"), "path", name);
        symlink(format!("../../../devices/pci0000:00/{place}"), self.0.join("sys/bus/pci/devices").join(place)).unwrap();
        self
    }

    /// One half of a controller. Each port is `connect_type` and its number on the controller.
    fn half(&self, place: &str, bus: u8, speed: &str, ports: &[(&str, u8)]) -> &Self {
        let dir = self.pci(place).join(format!("usb{bus}"));
        put(&dir, "speed", speed);
        put(&dir, "maxchild", &ports.len().to_string());
        for (own, (kind, number)) in ports.iter().enumerate() {
            let port = self.port(place, bus, own + 1);
            put(&port, "connect_type", kind);
            put(&port, "location", "0x00000000");
            if *number > 0 {
                put(&port.join("firmware_node"), "adr", &format!("0x{number:08x}"));
            }
        }
        symlink(format!("../../../devices/pci0000:00/{place}/usb{bus}"), self.0.join(format!("sys/bus/usb/devices/usb{bus}"))).unwrap();
        self
    }

    fn port(&self, place: &str, bus: u8, own: usize) -> PathBuf {
        self.pci(place).join(format!("usb{bus}/{bus}-0:1.0/usb{bus}-port{own}"))
    }

    fn pair(&self, place: &str, (slow, a): (u8, usize), (fast, b): (u8, usize)) -> &Self {
        symlink(format!("../../../usb{fast}/{fast}-0:1.0/usb{fast}-port{b}"), self.port(place, slow, a).join("peer")).unwrap();
        symlink(format!("../../../usb{slow}/{slow}-0:1.0/usb{slow}-port{a}"), self.port(place, fast, b).join("peer")).unwrap();
        self
    }

    fn plug(&self, place: &str, bus: u8, own: usize, name: &str, class: [&str; 3]) -> &Self {
        let dir = self.pci(place).join(format!("usb{bus}/{bus}-{own}"));
        put(&dir, "product", name);
        let part = dir.join(format!("{bus}-{own}:1.0"));
        for (file, code) in ["bInterfaceClass", "bInterfaceSubClass", "bInterfaceProtocol"].iter().zip(class) {
            put(&part, file, code);
        }
        symlink(format!("../../{bus}-{own}"), self.port(place, bus, own).join("device")).unwrap();
        self
    }

    /// Something in a hub that is plugged in already. `way` is `6.2` for the second port of the hub in port 6.
    fn plug_behind(&self, place: &str, bus: u8, way: &str, name: &str, class: [&str; 3]) -> &Self {
        let mut dir = self.pci(place).join(format!("usb{bus}"));
        for (at, _) in way.match_indices('.').chain([(way.len(), "")]) {
            dir.push(format!("{bus}-{}", &way[..at]));
        }
        put(&dir, "product", name);
        for (file, code) in ["bInterfaceClass", "bInterfaceSubClass", "bInterfaceProtocol"].iter().zip(class) {
            put(&dir.join(format!("{bus}-{way}:1.0")), file, code);
        }
        self
    }

    fn unplug(&self, place: &str, bus: u8, own: usize) -> &Self {
        fs::remove_file(self.port(place, bus, own).join("device")).unwrap();
        fs::remove_dir_all(self.pci(place).join(format!("usb{bus}/{bus}-{own}"))).unwrap();
        self
    }

    fn check(&self) -> PortCheck {
        PortCheck::start(read(&self.0))
    }
}

const XHC: &str = "0000:00:15.0";
const STICK: [&str; 3] = ["08", "06", "50"];

fn slow(kind: &str, from: u8, count: u8) -> Vec<(&str, u8)> {
    (from..from + count).map(|number| (kind, number)).collect()
}

/// 4 slow and 2 fast ports. The first two sockets are fast, the third is slow, the fourth is a camera.
fn small() -> Pc {
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_");
    pc.half(XHC, 1, "480", &[("hotplug", 1), ("hotplug", 2), ("hotplug", 3), ("hardwired", 4)]);
    pc.half(XHC, 2, "10000", &[("hotplug", 5), ("hotplug", 6)]);
    pc.pair(XHC, (1, 1), (2, 1)).pair(XHC, (1, 2), (2, 2));
    pc.plug(XHC, 1, 4, "Camera", ["0e", "01", "00"]);
    pc
}

fn indexes(check: &PortCheck, all: bool) -> Vec<u8> {
    check.outcome(all).map.unwrap().controllers[0].ports.iter().map(|port| port.index).collect()
}

#[test]
fn the_person_sees_sockets_and_not_ports() {
    let pc = small();
    let mut check = pc.check();
    let seen: Vec<_> = check.sockets().iter().map(|s| (s.kind, s.ports, s.usb3, s.tried)).collect();
    use SocketKind::{BuiltIn, Outside};
    assert_eq!(seen, [(Outside, 2, true, false), (Outside, 2, true, false), (Outside, 1, false, false), (BuiltIn, 1, false, true)]);
    assert!(!check.too_many() && check.can_map() && check.most_ports() == 6);

    pc.plug(XHC, 2, 1, "Stick", STICK);
    assert_eq!(check.update(read(&pc.0)), [0]);
    let socket = &check.sockets()[0];
    assert!(socket.tried && socket.usb3_seen && socket.in_use && socket.device.as_deref() == Some("Stick"));
    assert!(check.update(read(&pc.0)).is_empty(), "the same look brings nothing new");

    pc.unplug(XHC, 2, 1).plug(XHC, 1, 2, "Stick", STICK);
    assert_eq!(check.update(read(&pc.0)), [1]);
    let sockets = check.sockets();
    assert!(sockets[0].tried && !sockets[0].in_use, "a socket stays tried after the stick is gone");
    assert!(sockets[1].tried && !sockets[1].usb3_seen, "a slow stick in a fast socket is told");
}

#[test]
fn both_halves_of_a_socket_are_kept_with_the_right_plug() {
    let pc = small();
    let mut check = pc.check();
    pc.plug(XHC, 2, 1, "Stick", STICK);
    check.update(read(&pc.0));
    let map = check.outcome(true).map.unwrap();
    let ports: Vec<_> = map.controllers[0].ports.iter().map(|p| (p.index, p.plug, p.used_in_check)).collect();
    use UsbPlug::{Internal, TypeAUsb2, TypeAUsb3};
    // Nothing is dropped while there is room, also not a socket that was not tried.
    assert_eq!(ports, [(1, TypeAUsb3, true), (2, TypeAUsb3, false), (3, TypeAUsb2, false), (4, Internal, true), (5, TypeAUsb3, true), (6, TypeAUsb3, false)]);
    assert_eq!(map.controllers[0].matcher, ControllerMatch::Place(0, 0x15, 0));
    let plist = String::from_utf8(usb_map_plist(&map, &"iMac20,1".parse().unwrap(), MacRelease::Sequoia).unwrap()).unwrap();
    assert!(plist.contains("<string>0:21:0</string>") && plist.contains("SS02") && plist.contains("HS04"));
}

/// 14 slow ports and 6 fast ones, and 6 fast sockets.
fn big() -> Pc {
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_");
    let mut ports = slow("hotplug", 1, 11);
    ports.extend([("not used", 12), ("hardwired", 13), ("not used", 14)]);
    pc.half(XHC, 1, "480", &ports).half(XHC, 2, "5000", &slow("hotplug", 15, 6));
    for n in 1..=6 {
        pc.pair(XHC, (1, n), (2, n));
    }
    pc
}

#[test]
fn never_more_than_15_and_the_tried_ones_first() {
    let pc = big();
    pc.plug(XHC, 1, 14, "Bluetooth", ["e0", "01", "01"]);
    let mut check = pc.check();
    assert!(check.too_many());
    // The last sockets are tried, so the first ones have to wait.
    for own in 7..=11 {
        pc.plug(XHC, 1, own, "Stick", STICK);
        check.update(read(&pc.0));
        pc.unplug(XHC, 1, own);
        check.update(read(&pc.0));
    }
    for own in [5, 6] {
        pc.plug(XHC, 2, own, "Stick", STICK);
        check.update(read(&pc.0));
    }
    for all in [false, true] {
        let outcome = check.outcome(all);
        let map = outcome.map.as_ref().unwrap();
        let ports = indexes(&check, all);
        assert_eq!(ports.len(), MAX_PORTS);
        for tried in [7, 8, 9, 10, 11, 5, 6, 19, 20, 14] {
            assert!(ports.contains(&tried), "{tried} was used");
        }
        // The other four have their slow half, so a keyboard works in each. Only the first has room for the fast one.
        assert_eq!(ports, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 14, 15, 19, 20]);
        let lost: Vec<usize> = outcome.left_out.clone();
        // Three sockets lose their fast half, and the empty built-in place everything.
        assert_eq!((lost.len(), outcome.missed.len(), outcome.only_slow.len()), (4, 3, 3));
        // Nobody can miss the empty place, so the warning does not count it.
        assert_eq!(map.left_out, 3);
        assert_eq!(map.controllers[0].split_ports().1, [], "the driver plan has nothing more to cut");
        assert_eq!(map.controllers[0].ports.iter().find(|p| p.index == 14).unwrap().plug, UsbPlug::Internal);
    }
}

#[test]
fn unused_ports_go_only_after_a_yes_and_what_was_seen_wins() {
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_");
    pc.half(XHC, 1, "480", &[("hotplug", 1), ("not used", 2), ("not used", 3), ("unknown", 4), ("hardwired", 5)]);
    let mut check = pc.check();
    assert_eq!(indexes(&check, false), [1, 2, 3, 4, 5]);
    assert_eq!(indexes(&check, true), [1, 4, 5]);
    assert!(check.outcome(true).left_out.is_empty());
    // The firmware is wrong about port 2: the person found a socket there.
    pc.plug(XHC, 1, 2, "Stick", STICK);
    check.update(read(&pc.0));
    assert_eq!(indexes(&check, true), [1, 2, 4, 5]);
    assert_eq!((check.sockets()[1].kind, check.sockets()[2].kind), (SocketKind::Outside, SocketKind::Unclear));
}

#[test]
fn a_chip_that_never_moves_is_built_in() {
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_");
    pc.half(XHC, 1, "12", &[]);
    fs::remove_file(pc.0.join("sys/bus/usb/devices/usb1")).unwrap();
    pc.half(XHC, 2, "480", &slow("hotplug", 1, 3));
    pc.plug(XHC, 2, 1, "Bluetooth", ["e0", "01", "01"]).plug(XHC, 2, 2, "Mouse", ["03", "01", "02"]).plug(XHC, 2, 3, "Camera", ["0e", "01", "00"]);
    let mut check = pc.check();
    let kinds = |check: &PortCheck| check.sockets().iter().map(|s| s.kind).collect::<Vec<_>>();
    use SocketKind::{BuiltIn, Outside};
    assert_eq!(kinds(&check), [BuiltIn, Outside, BuiltIn]);
    // A camera on a cable that is pulled out is not built in, also after it is back.
    pc.unplug(XHC, 2, 3);
    check.update(read(&pc.0));
    pc.plug(XHC, 2, 3, "Camera", ["0e", "01", "00"]);
    check.update(read(&pc.0));
    assert_eq!(kinds(&check), [BuiltIn, Outside, Outside]);
}

/// The key for airplane mode takes the chip off the bus, and nobody has plugged it in when it is back.
#[test]
fn a_chip_that_goes_away_for_a_moment_stays_built_in() {
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_").half(XHC, 1, "480", &slow("hardwired", 1, 4));
    let chip = |on: bool| if on { pc.plug(XHC, 1, 4, "Bluetooth", ["e0", "01", "01"]) } else { pc.unplug(XHC, 1, 4) };
    let fourth = |check: &PortCheck| (check.sockets()[3].kind, check.outcome(false).map.unwrap().controllers[0].ports[3].plug);
    let built_in = (SocketKind::BuiltIn, UsbPlug::Internal);
    let spot = |used: &Used| serde_json::to_value(used).unwrap()[0]["spot"].as_str().unwrap().to_owned();
    chip(true);
    let mut check = pc.check();
    for on in [false, true] {
        chip(on);
        check.update(read(&pc.0));
        assert_eq!((fourth(&check), spot(&check.used(&Used::default())).as_str()), (built_in, "builtIn"), "{on}");
    }
    // It was not there in the first look.
    chip(false);
    let mut late = pc.check();
    chip(true);
    late.update(read(&pc.0));
    let used = late.used(&Used::default());
    assert_eq!((fourth(&late), spot(&used).as_str()), (built_in, "builtIn"));
    // An older Hackbook has kept it as something from the outside.
    let old: Used = serde_json::from_str(&serde_json::to_string(&used).unwrap().replace("builtIn", "outside")).unwrap();
    let next = PortCheck::start_with(read(&pc.0), &old);
    assert_eq!((fourth(&next), next.used(&old)), (built_in, used));
    // The firmware is wrong about a port in which a stick was, also after a camera.
    chip(false);
    let mut check = pc.check();
    pc.plug(XHC, 1, 4, "Stick", STICK);
    check.update(read(&pc.0));
    assert_eq!(fourth(&check).0, SocketKind::Outside);
    chip(false);
    late.update(read(&pc.0));
    pc.plug(XHC, 1, 4, "Stick", STICK);
    late.update(read(&pc.0));
    assert_eq!(fourth(&late).0, SocketKind::Outside);
}

#[test]
fn a_type_c_socket_is_recognised() {
    let pc = small();
    put(&pc.port(XHC, 2, 2).join("connector"), "x", "");
    let ports = pc.check().outcome(false).map.unwrap().controllers[0].ports.clone();
    assert_eq!((ports[1].plug, ports[5].plug), (UsbPlug::TypeCWithSwitch, UsbPlug::TypeCWithSwitch));

    // Without a switch, the other side of the plug is a port of its own at the same place.
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_");
    pc.half(XHC, 1, "480", &slow("hotplug", 1, 2)).half(XHC, 2, "10000", &slow("hotplug", 3, 3));
    pc.pair(XHC, (1, 1), (2, 1)).pair(XHC, (1, 2), (2, 2));
    for (bus, own) in [(1, 2), (2, 2), (2, 3)] {
        put(&pc.port(XHC, bus, own), "location", "0x80000007");
    }
    let check = pc.check();
    assert_eq!(check.sockets().iter().map(|s| (s.ports, s.type_c)).collect::<Vec<_>>(), [(2, false), (3, true)]);
    let ports = check.outcome(false).map.unwrap().controllers[0].ports.clone();
    assert!([2, 4, 5].iter().all(|n| ports.iter().any(|p| p.index == *n && p.plug == UsbPlug::TypeCWithoutSwitch)));
}

#[test]
fn numbers_are_never_guessed() {
    let without_number = small();
    fs::remove_dir_all(without_number.port(XHC, 2, 2).join("firmware_node")).unwrap();
    let same_number = small();
    put(&same_number.port(XHC, 2, 2).join("firmware_node"), "adr", "0x00000005");
    let missing_port = small();
    put(&missing_port.pci(XHC).join("usb1"), "maxchild", "9");
    let strange_speed = small();
    put(&strange_speed.pci(XHC).join("usb2"), "speed", "fast");
    for pc in [without_number, same_number, missing_port, strange_speed] {
        let check = pc.check();
        assert!(!check.can_map() && check.outcome(true).map.is_none());
        assert!(!check.sockets().is_empty(), "the sockets are still shown");
    }
}

#[test]
fn a_second_controller_without_numbers_stays_open() {
    let pc = small();
    let other = "0000:03:00.0";
    pc.controller(other, "0x2222", "\\_SB_.PCI0.RP05.XHC2").half(other, 3, "480", &[("hotplug", 0), ("hotplug", 0)]);
    let map = pc.check().outcome(true).map.unwrap();
    assert_eq!(map.controllers.len(), 1);
    assert_eq!(map.open, [ControllerMatch::AcpiName("\\_SB_.PCI0.RP05.XHC2".parse().unwrap())]);
    let plist = String::from_utf8(usb_map_plist(&map, &"iMac20,1".parse().unwrap(), MacRelease::Sequoia).unwrap()).unwrap();
    // `XHC2` is a name in Macs too. So USBToolBox clears away what Apple says about it.
    assert!(map.apple_names);
    assert_eq!((plist.matches("IOProviderClass").count(), plist.matches("IOProviderMergeProperties").count()), (2, 1));
    assert!(plist.contains("<string>XHC2</string>"));
}

#[test]
fn a_controller_is_found_by_what_stays_the_same() {
    let others = |first: (&str, &str), second: (&str, &str)| {
        let pc = Pc::new();
        for (bus, place, (id, name)) in [(1, "0000:03:00.0", first), (2, "0000:04:00.0", second)] {
            pc.controller(place, id, name).half(place, bus, "480", &[("hotplug", 1)]);
        }
        let map = pc.check().outcome(false).map;
        map.map(|map| map.controllers.into_iter().map(|c| c.matcher).collect::<Vec<_>>()).unwrap_or_default()
    };
    assert!(matches!(others(("0x1", "\\_SB_.PCI0.XHC0"), ("0x1", "\\_SB_.PCI0.XHC1"))[..], [ControllerMatch::AcpiName(_), ControllerMatch::AcpiName(_)]));
    // The same name twice on different branches, but two kinds of chip.
    assert!(matches!(others(("0x1", "\\_SB_.PCI0.RP01.PXSX"), ("0x2", "\\_SB_.PCI0.RP02.PXSX"))[..], [ControllerMatch::PciId { .. }, ControllerMatch::PciId { .. }]));
    // Nothing tells them apart for sure: no map is better than a map on the wrong one.
    assert!(others(("0x1", "\\_SB_.PCI0.RP01.PXSX"), ("0x1", "\\_SB_.PCI0.RP02.PXSX")).is_empty());
}

#[test]
fn a_dock_is_not_part_of_this_pc() {
    let pc = small();
    let mut check = pc.check();
    let dock = "0000:2a:00.0";
    pc.controller(dock, "0x3333", "\\_SB_.PCI0.TDM0.XHCD").half(dock, 3, "480", &slow("hotplug", 1, 2)).plug(dock, 3, 1, "Stick", STICK);
    put(&pc.pci(dock), "removable", "removable");
    assert!(check.update(read(&pc.0)).is_empty());
    assert_eq!(check.sockets().len(), 4);
    let map = check.outcome(false).map.unwrap();
    assert!(map.controllers.len() == 1 && map.open.is_empty());
}

/// The firmware does not mark the socket, but the dock is behind a Thunderbolt chip. The chip has a controller too, and
/// its ports are in the PC.
#[test]
fn a_dock_behind_a_thunderbolt_chip_is_not_part_of_this_pc() {
    const CHIP: &str = "0000:00:1c.0/0000:01:00.0";
    let behind = |way: &str| {
        let pc = small();
        let (place, whole) = ("0000:2a:00.0", format!("{CHIP}/{way}/0000:2a:00.0"));
        pc.controller(place, "0x3333", "\\_SB_.PCI0.TDM0.XHCD").half(place, 3, "480", &slow("hotplug", 1, 2));
        put(&pc.pci(&format!("{CHIP}/0000:02:00.0/0000:03:00.0")), "class", "0x0c0340");
        fs::create_dir_all(pc.pci(&whole).parent().unwrap()).unwrap();
        fs::rename(pc.pci(place), pc.pci(&whole)).unwrap();
        for (link, to) in [(format!("sys/bus/pci/devices/{place}"), whole.clone()), ("sys/bus/usb/devices/usb3".into(), format!("{whole}/usb3"))] {
            fs::remove_file(pc.0.join(&link)).unwrap();
            symlink(format!("../../../devices/pci0000:00/{to}"), pc.0.join(link)).unwrap();
        }
        let scan = read(&pc.0);
        scan.controllers.iter().find(|controller| controller.id.device == 0x3333).unwrap().removable
    };
    assert!(behind("0000:02:01.0/0000:05:00.0/0000:06:02.0"));
    assert!(!behind("0000:02:02.0"));
}

#[test]
fn a_controller_that_resets_loses_nothing() {
    let pc = small();
    let mut check = pc.check();
    pc.plug(XHC, 1, 3, "Stick", STICK);
    check.update(read(&pc.0));
    let before = check.outcome(true);
    for bus in [1, 2] {
        fs::remove_file(pc.0.join(format!("sys/bus/usb/devices/usb{bus}"))).unwrap();
        check.update(read(&pc.0));
        assert_eq!(check.outcome(true), before);
    }
}

#[test]
fn a_strange_or_empty_system_gives_nothing() {
    let empty = Pc::new();
    let check = empty.check();
    assert!(check.sockets().is_empty() && check.outcome(true).map.is_none() && !check.too_many());
    assert!(read(Path::new("/does/not/exist")).controllers.is_empty());
    let long = small();
    long.plug(XHC, 1, 3, &format!("A\u{1b}[31m{}", "x".repeat(500)), STICK);
    let name = long.check().sockets()[2].device.clone().unwrap();
    assert!(name.chars().count() <= 60 && !name.chars().any(char::is_control));
}

/// Only looks, and prints no names. Run it with `--ignored --nocapture`.
#[test]
#[ignore = "looks at this computer"]
fn this_computer() {
    let check = PortCheck::start(read(Path::new("/")));
    println!("most ports on one controller: {}, a map is possible: {}", check.most_ports(), check.can_map());
    for socket in check.sockets() {
        println!("{:?}, ports {}, usb3 {}, type c {}, in use {}", socket.kind, socket.ports, socket.usb3, socket.type_c, socket.in_use);
    }
    for all in [false, true] {
        let outcome = check.outcome(all);
        let map = outcome.map.expect("a map");
        println!("all tried {all}: {:?}, left out {}", map.controllers.iter().map(|c| c.ports.len()).collect::<Vec<_>>(), outcome.left_out.len());
        usb_map_plist(&map, &"iMac20,1".parse().unwrap(), MacRelease::Sequoia).expect("a file");
    }
}

/// Nobody has to try a socket if the firmware names them and they fit.
#[test]
fn a_pc_that_names_its_sockets_needs_no_help() {
    // At most 15 ports: all of them go into the map, whatever the firmware says.
    assert!(small().check().sure());
    let silent = Pc::new();
    silent.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_").half(XHC, 1, "480", &slow("unknown", 1, 10));
    assert!(silent.check().sure());

    // More than 15, and nobody says which ones are sockets.
    let silent = Pc::new();
    silent.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_").half(XHC, 1, "480", &slow("unknown", 1, 16));
    assert!(!silent.check().sure());
    let all_unused = Pc::new();
    all_unused.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_").half(XHC, 1, "480", &slow("not used", 1, 16));
    assert!(!all_unused.check().sure());

    // Too many sockets, but each of them works, some without their fast half.
    let check = big().check();
    assert!(check.sure() && check.outcome(false).only_slow.len() == 2);
    // 16 sockets with one slow port each: one of them would be dead, so the person has to say which.
    let dead = Pc::new();
    dead.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_").half(XHC, 1, "480", &slow("hotplug", 1, 16));
    assert!(!dead.check().sure());

    // 18 ports, as in many laptops, but only some are sockets. The others fill what is left.
    let laptop = Pc::new();
    laptop.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_");
    let mut ports = slow("hotplug", 1, 4);
    ports.extend([("hardwired", 5), ("not used", 6), ("not used", 7), ("not used", 8), ("not used", 9), ("hardwired", 10), ("not used", 11), ("not used", 12)]);
    let mut fast = slow("hotplug", 13, 3);
    fast.extend([("not used", 16), ("not used", 17), ("not used", 18)]);
    laptop.half(XHC, 1, "480", &ports).half(XHC, 2, "5000", &fast).plug(XHC, 1, 8, "Bluetooth", ["e0", "01", "01"]);
    let check = laptop.check();
    assert!(check.sure());
    let map = check.outcome(false).map.unwrap();
    let kept: Vec<_> = map.controllers[0].ports.iter().map(|port| port.index).collect();
    assert_eq!(kept.len(), MAX_PORTS);
    assert!([1, 2, 3, 4, 5, 8, 10, 13, 14, 15].iter().all(|n| kept.contains(n)), "{kept:?}");
    assert!(!map.apple_names && map.left_out == 0);

    // The numbers are missing, so there is no map to be sure of.
    let blind = small();
    fs::remove_dir_all(blind.port(XHC, 2, 2).join("firmware_node")).unwrap();
    assert!(!blind.check().sure());
}

/// Nobody has tried anything, and not everything fits. Then each socket works at least with its slow half.
#[test]
fn without_help_no_socket_is_dead() {
    let check = big().check();
    let outcome = check.outcome(false);
    let ports = &outcome.map.unwrap().controllers[0].ports;
    let kept: Vec<_> = ports.iter().map(|port| port.index).collect();
    assert_eq!(kept.len(), MAX_PORTS);
    // 11 slow halves of sockets, and four of the six fast ones.
    assert!((1..=11).all(|n| kept.contains(&n)), "{kept:?}");
    assert_eq!((outcome.left_out.iter().filter(|id| outcome.only_slow.contains(id)).count(), kept.iter().filter(|n| **n >= 15).count()), (2, 4));
}

/// Hackbook saw them in use on an earlier day, so nobody has to try them again.
#[test]
fn sockets_in_use_are_remembered() {
    let pc = big();
    pc.plug(XHC, 1, 14, "Bluetooth", ["e0", "01", "01"]);
    let mut check = pc.check();
    for own in [5, 6] {
        pc.plug(XHC, 2, own, "Secret Stick", STICK);
        check.update(read(&pc.0));
        pc.unplug(XHC, 2, own);
        check.update(read(&pc.0));
    }
    let used = check.used(&Used::default());
    let text = serde_json::to_string(&used).unwrap();
    assert!(!text.contains("Secret") && !text.contains("Bluetooth"), "{text}");
    let used: Used = serde_json::from_str(&text).unwrap();

    // The next day everything is unplugged, and Bluetooth is off.
    pc.unplug(XHC, 1, 14);
    let next = PortCheck::start_with(read(&pc.0), &used);
    let without = indexes(&pc.check(), false);
    assert!(!without.contains(&19) && !without.contains(&20), "{without:?}");
    let ports = indexes(&next, false);
    assert!((1..=11).all(|n| ports.contains(&n)), "every socket still works: {ports:?}");
    assert!([14, 19, 20].iter().all(|n| ports.contains(n)), "{ports:?}");
    assert_eq!(next.outcome(false).map.unwrap().controllers[0].ports.iter().find(|p| p.index == 14).unwrap().plug, UsbPlug::Internal);
    assert_eq!(next.sockets().iter().filter(|s| s.tried).count(), 3);
    assert_eq!(next.used(&used), used, "nothing new");

    // What is tried now still comes before it.
    let mut next = next;
    for own in 1..=4 {
        pc.plug(XHC, 2, own, "Stick", STICK);
        next.update(read(&pc.0));
    }
    let ports = indexes(&next, false);
    assert!((15..=18).all(|n| ports.contains(&n)) && !ports.contains(&20), "{ports:?}");

    // Another card in the same place has other sockets.
    fs::write(pc.pci(XHC).join("device"), "0x2222\n").unwrap();
    assert!(PortCheck::start_with(read(&pc.0), &used).sockets().iter().filter(|s| s.tried).count() == 4, "only what is plugged in now");
}

/// A mouse that always stays in looks built in, if the firmware does not name the socket. Once it was somewhere else, it is not.
#[test]
fn a_socket_that_was_used_once_is_never_built_in() {
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_").half(XHC, 1, "480", &slow("unknown", 1, 3));
    pc.plug(XHC, 1, 1, "Mouse", ["03", "01", "02"]);
    let mut check = pc.check();
    let used = check.used(&Used::default());
    assert_eq!(check.sockets()[0].kind, SocketKind::BuiltIn);
    pc.unplug(XHC, 1, 1);
    // Hackbook was closed when somebody took it out.
    assert_eq!(PortCheck::start_with(read(&pc.0), &used).sockets()[0].kind, SocketKind::Outside);
    check.update(read(&pc.0));
    let used = check.used(&used);
    pc.plug(XHC, 1, 1, "Mouse", ["03", "01", "02"]);
    let next = PortCheck::start_with(read(&pc.0), &used);
    assert_eq!(next.sockets()[0].kind, SocketKind::Outside);
    assert_eq!(next.used(&used), used);
}

// ---- the choice by hand ---------------------------------------------------

const HUB: [&str; 3] = ["09", "00", "00"];

fn at(controller: &str, port: u8) -> Place {
    Place { controller: controller.parse().unwrap(), port }
}

fn row(check: &PortCheck, choice: &Choice, place: Place) -> HandRow {
    check.places(choice).into_iter().flat_map(|controller| controller.rows).find(|row| row.place == place).unwrap()
}

/// The numbers of the ports that are on, of each controller that has a map.
fn on(check: &PortCheck, choice: &Choice) -> Vec<Vec<u8>> {
    check.map_of(choice).unwrap().controllers.iter().map(|one| one.ports.iter().map(|port| port.index).collect()).collect()
}

fn plug(check: &PortCheck, choice: &Choice, port: u8) -> UsbPlug {
    check.map_of(choice).unwrap().controllers[0].ports.iter().find(|one| one.index == port).unwrap().plug
}

/// What the startup files need of every choice, whatever the person does.
fn is_usable(check: &PortCheck, choice: &Choice) {
    let map = check.map_of(choice).unwrap();
    assert!(map.by_hand && map.left_out == 0 && check.still_fits(&map));
    assert!(map.controllers.iter().all(|one| (1..=MAX_PORTS).contains(&one.ports.len()) && one.split_ports().1.is_empty()));
    usb_map_plist(&map, &"iMac20,1".parse().unwrap(), MacRelease::Sequoia).unwrap();
    assert_eq!(on(check, &check.choice_from(&map, [])), on(check, choice), "it can be opened again");
}

#[test]
fn a_choice_never_has_more_than_15_ports() {
    let check = big().check();
    let mut choice = check.start_choice();
    is_usable(&check, &choice);
    // 11 slow halves and 4 of the 6 fast ones. Port 5 is the first without its fast half.
    assert_eq!(check.places(&choice)[0].used, MAX_PORTS);
    let locked = Switch { on: false, locked: Some(Locked::NoRoom { needs: 1, free: 0 }) };
    let fifth = row(&check, &choice, at(XHC, 5));
    assert_eq!((fifth.usb2, fifth.usb3), (Some(Switch { on: true, locked: None }), Some(locked)));
    assert!(fifth.is_on() && fifth.is_slower());
    let before = choice.clone();
    assert!(!check.turn_fast(&mut choice, at(XHC, 5), true) && choice == before);

    // Whatever is pressed, in whatever order.
    for round in 0..3 {
        for port in 1..=20 {
            check.turn_socket(&mut choice, at(XHC, port), port % 4 != round);
            check.turn_fast(&mut choice, at(XHC, 21 - port), port % 3 != round);
            is_usable(&check, &choice);
        }
    }
    // The start is always one step away.
    assert_eq!(check.all_that_fit(&choice), before);
}

#[test]
fn a_socket_without_room_for_its_fast_half_gets_the_slow_one() {
    let check = big().check();
    let mut choice = check.start_choice();
    assert!(check.turn_socket(&mut choice, at(XHC, 11), false) && check.turn_socket(&mut choice, at(XHC, 6), false));
    assert!(check.turn_fast(&mut choice, at(XHC, 5), true));
    assert!(check.turn_socket(&mut choice, at(XHC, 6), true));
    let sixth = row(&check, &choice, at(XHC, 6));
    assert!(sixth.is_slower() && check.places(&choice)[0].used == MAX_PORTS);
    // Now there is no room at all, and the eleventh says so.
    assert!(!check.turn_socket(&mut choice, at(XHC, 11), true));
    assert_eq!(row(&check, &choice, at(XHC, 11)).usb2.unwrap().locked, Some(Locked::NoRoom { needs: 1, free: 0 }));
    // On once more changes nothing, also if there is room again.
    check.turn_socket(&mut choice, at(XHC, 10), false);
    assert!(check.turn_socket(&mut choice, at(XHC, 6), true) && row(&check, &choice, at(XHC, 6)).is_slower());
}

/// A Type-C socket without a switch: 2, with the fast halves 21 and 22. 20 slow sockets are beside it.
fn both_sides() -> Pc {
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_");
    pc.half(XHC, 1, "480", &slow("hotplug", 1, 20)).half(XHC, 2, "10000", &slow("hotplug", 21, 2));
    pc.pair(XHC, (1, 2), (2, 1));
    for (bus, own) in [(1, 2), (2, 1), (2, 2)] {
        put(&pc.port(XHC, bus, own), "location", "0x80000007");
    }
    pc
}

#[test]
fn the_fast_half_of_a_usb_c_socket_can_cost_two_ports() {
    let pc = both_sides();
    let check = pc.check();
    let mut choice = check.start_choice();
    let second = |choice: &Choice| row(&check, choice, at(XHC, 2));
    assert_eq!((second(&choice).socket.ports, second(&choice).usb3.unwrap().locked), (3, Some(Locked::NoRoom { needs: 2, free: 0 })));
    check.turn_socket(&mut choice, at(XHC, 1), false);
    assert_eq!(second(&choice).usb3.unwrap().locked, Some(Locked::NoRoom { needs: 2, free: 1 }));
    assert!(!check.turn_fast(&mut choice, at(XHC, 2), true), "one of the two would be a plug that works only one way round");
    check.turn_socket(&mut choice, at(XHC, 3), false);
    assert!(check.turn_fast(&mut choice, at(XHC, 2), true) && second(&choice).usb3.unwrap().on);
    let numbers = on(&check, &choice).remove(0);
    assert!(numbers.len() == MAX_PORTS && [2, 21, 22].iter().all(|port| numbers.contains(port)), "{numbers:?}");
    assert_eq!(plug(&check, &choice, 21), UsbPlug::TypeCWithoutSwitch);
    is_usable(&check, &choice);
}

/// The automatic map can have room for only one of the two.
#[test]
fn half_of_a_fast_half_is_not_in_the_start() {
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_");
    pc.half(XHC, 1, "480", &slow("hotplug", 1, 14)).half(XHC, 2, "10000", &slow("hotplug", 21, 2)).pair(XHC, (1, 2), (2, 1));
    for (bus, own) in [(1, 2), (2, 1), (2, 2)] {
        put(&pc.port(XHC, bus, own), "location", "0x80000007");
    }
    let check = pc.check();
    assert!(indexes(&check, true).contains(&21) && !indexes(&check, true).contains(&22));
    let choice = check.start_choice();
    assert_eq!(on(&check, &choice), [(1..=14).collect::<Vec<u8>>()]);
    is_usable(&check, &choice);
}

/// The place of the half that was taken out goes to the next socket, as long as there is one that wants it.
#[test]
fn no_place_stays_free_while_a_switch_still_fits() {
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_");
    // 1 has two fast halves, 9 and 10. The others have one each.
    pc.half(XHC, 1, "480", &slow("hotplug", 1, 8)).half(XHC, 2, "5000", &slow("hotplug", 9, 9)).pair(XHC, (1, 1), (2, 1));
    for (bus, own) in [(1, 1), (2, 1), (2, 2)] {
        put(&pc.port(XHC, bus, own), "location", "0x80000007");
    }
    for own in 2..=8 {
        pc.pair(XHC, (1, own), (2, own + 1));
    }
    let check = pc.check();
    let choice = check.start_choice();
    assert_eq!(check.places(&choice)[0].used, MAX_PORTS);
    assert!((1..=8).all(|own| row(&check, &choice, at(XHC, own)).is_on()));
    assert!(check.places(&choice)[0].rows.iter().all(|row| row.usb3.is_none_or(|half| half.on || half.locked.is_some())), "a switch that is off has no room");
    assert_eq!(on(&check, &check.all_that_fit(&choice)), on(&check, &choice));
    is_usable(&check, &choice);
}

/// The system did not know which halves belong together. Now it does, and one of the two is off in the old map.
#[test]
fn a_map_with_only_the_fast_half_does_not_fit_any_more() {
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_").half(XHC, 1, "480", &slow("hotplug", 1, 2)).half(XHC, 2, "5000", &slow("hotplug", 3, 1));
    let check = pc.check();
    let mut choice = check.start_choice();
    let whole = check.map_of(&choice).unwrap();
    assert!(check.turn_fast(&mut choice, at(XHC, 3), false));
    let slower = check.map_of(&choice).unwrap();
    assert!(check.turn_socket(&mut choice, at(XHC, 3), true) && check.turn_socket(&mut choice, at(XHC, 1), false));
    let dead = check.map_of(&choice).unwrap();
    assert!([&whole, &slower, &dead].iter().all(|map| check.still_fits(map)));
    pc.pair(XHC, (1, 1), (2, 1));
    let check = pc.check();
    assert_eq!([&whole, &slower, &dead].map(|map| check.still_fits(map)), [true, true, false]);
}

const CARD: &str = "0000:03:00.0";

/// `big`, and a card with two fast sockets.
fn with_card(kind: &str) -> Pc {
    let pc = big();
    pc.controller(CARD, "0x2222", "\\_SB_.PCI0.RP05.CARD").half(CARD, 3, "480", &slow(kind, 1, 2)).half(CARD, 4, "5000", &slow(kind, 3, 2));
    pc.pair(CARD, (3, 1), (4, 1)).pair(CARD, (3, 2), (4, 2));
    pc
}

#[test]
fn each_controller_has_its_own_15_ports_and_keeps_one() {
    let check = with_card("hotplug").check();
    let mut choice = check.start_choice();
    let used = |choice: &Choice| check.places(choice).iter().map(|one| one.used).collect::<Vec<_>>();
    assert_eq!(used(&choice), [15, 4]);
    // The same number is another socket on the other controller.
    assert!(check.turn_socket(&mut choice, at(CARD, 1), false));
    assert!(row(&check, &choice, at(XHC, 1)).is_on() && !row(&check, &choice, at(CARD, 1)).is_on());
    assert_eq!(used(&choice), [15, 2]);
    // The last socket stays, but not its fast half.
    assert_eq!(row(&check, &choice, at(CARD, 2)).usb2.unwrap().locked, Some(Locked::LastPort));
    assert_eq!(row(&check, &choice, at(CARD, 2)).usb3.unwrap().locked, None);
    assert!(!check.turn_socket(&mut choice, at(CARD, 2), false));
    assert!(check.turn_fast(&mut choice, at(CARD, 2), false) && used(&choice) == [15, 1]);
    is_usable(&check, &choice);
}

#[test]
fn usb_2_off_takes_usb_3_with_it() {
    let check = small().check();
    let mut choice = check.start_choice();
    assert_eq!(on(&check, &choice), [[1, 2, 3, 4, 5, 6]]);
    check.turn_socket(&mut choice, at(XHC, 1), false);
    assert_eq!(on(&check, &choice), [[2, 3, 4, 6]]);
    // USB 3 brings USB 2 back.
    check.turn_fast(&mut choice, at(XHC, 1), true);
    assert_eq!(on(&check, &choice), [[1, 2, 3, 4, 5, 6]]);
    check.turn_fast(&mut choice, at(XHC, 1), false);
    assert_eq!(on(&check, &choice), [[1, 2, 3, 4, 6]]);
    // A slow socket has no such half, and 5 is no socket of its own.
    assert_eq!(row(&check, &choice, at(XHC, 3)).usb3, None);
    let before = choice.clone();
    for (place, fast) in [(at(XHC, 3), true), (at(XHC, 5), true), (at(XHC, 99), true), (at(CARD, 1), true)] {
        assert!(!check.turn_fast(&mut choice, place, fast) && choice == before);
    }
}

#[test]
fn a_fast_port_without_a_partner_stands_alone() {
    let pc = Pc::new();
    pc.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_").half(XHC, 1, "480", &slow("hotplug", 1, 1)).half(XHC, 2, "5000", &slow("hotplug", 2, 1));
    let check = pc.check();
    let mut choice = check.start_choice();
    let alone = row(&check, &choice, at(XHC, 2));
    assert_eq!((alone.usb2, alone.usb3), (None, Some(Switch { on: true, locked: None })));
    assert!(check.turn_fast(&mut choice, at(XHC, 2), false) && on(&check, &choice) == [[1]]);
    assert!(check.turn_socket(&mut choice, at(XHC, 2), true) && check.turn_socket(&mut choice, at(XHC, 1), false));
    assert_eq!(row(&check, &choice, at(XHC, 2)).usb3, Some(Switch { on: true, locked: Some(Locked::LastPort) }));
    assert!(!check.turn_fast(&mut choice, at(XHC, 2), false));
    is_usable(&check, &choice);
}

/// The firmware is wrong about some of them, or the controller would have no socket at all.
#[test]
fn a_controller_with_only_unused_ports_still_starts_with_ports() {
    let check = with_card("not used").check();
    assert_eq!(check.outcome(true).map.unwrap().open.len(), 1, "the automatic map leaves it to macOS then");
    let choice = check.start_choice();
    let card = &check.places(&choice)[1];
    assert_eq!((card.reach, card.used), (Reach::Open, 4));
    assert!(card.rows.iter().all(|row| row.unused && row.is_on()));
    // On the other one they are off.
    assert_eq!(check.places(&choice)[0].rows.iter().filter(|row| row.unused).map(|row| (row.place.port, row.is_on())).collect::<Vec<_>>(), [(12, false), (14, false)]);
    is_usable(&check, &choice);
    let only = Pc::new();
    only.controller(XHC, "0x1111", "\\_SB_.PCI0.XHC_").half(XHC, 1, "480", &slow("not used", 1, 16));
    let check = only.check();
    assert!(check.outcome(true).map.is_none());
    is_usable(&check, &check.start_choice());
}

#[test]
fn the_plug_and_the_halves_give_the_number_of_apple() {
    let check = small().check();
    let mut choice = check.start_choice();
    assert_eq!((plug(&check, &choice, 1), plug(&check, &choice, 3), plug(&check, &choice, 4)), (UsbPlug::TypeAUsb3, UsbPlug::TypeAUsb2, UsbPlug::Internal));
    for port in [1, 3] {
        assert!(check.set_plug(&mut choice, at(XHC, port), Plug::UsbC));
    }
    check.set_plug(&mut choice, at(XHC, 4), Plug::UsbA);
    check.set_plug(&mut choice, at(XHC, 2), Plug::BuiltIn);
    let numbers = |ports: [u8; 6]| ports.map(|port| plug(&check, &choice, port));
    use UsbPlug::{Internal, TypeAUsb2, TypeCUsb2, TypeCWithSwitch};
    assert_eq!(numbers([1, 2, 3, 4, 5, 6]), [TypeCWithSwitch, Internal, TypeCUsb2, TypeAUsb2, TypeCWithSwitch, Internal]);
    let map = check.map_of(&choice).unwrap();
    let file = String::from_utf8(usb_map_plist(&map, &"iMac20,1".parse().unwrap(), MacRelease::Sequoia).unwrap()).unwrap();
    for number in [0, 8, 9, 255] {
        assert!(file.contains(&format!("<integer>{number}</integer>")), "{number}");
    }
    assert!(!check.set_plug(&mut choice, at(XHC, 5), Plug::UsbC), "5 is a half of the first socket");
    // The plug stays when the socket is off, and when everything goes back to the start.
    check.turn_socket(&mut choice, at(XHC, 1), false);
    assert_eq!(row(&check, &choice, at(XHC, 1)).plug, Plug::UsbC);
    choice = check.all_that_fit(&choice);
    assert_eq!(plug(&check, &choice, 5), TypeCWithSwitch);
}

#[test]
fn only_the_sockets_that_were_used() {
    let pc = with_card("hotplug");
    let mut check = pc.check();
    let start = check.start_choice();
    assert_eq!(check.only_used(&start), start, "nothing was ever used, so nothing is turned off");
    for own in [6, 9] {
        pc.plug(XHC, 1, own, "Stick", STICK);
        check.update(read(&pc.0));
        pc.unplug(XHC, 1, own);
        check.update(read(&pc.0));
    }
    // 13 is a built-in place. Its chip is off now, and Hackbook has never seen it.
    let used = check.only_used(&start);
    assert_eq!(on(&check, &used), [vec![6, 9, 13, 20], vec![1, 2, 3, 4]], "nobody has tried the card");
    is_usable(&check, &used);
    // Also from an earlier day.
    let next = PortCheck::start_with(read(&pc.0), &check.used(&Used::default()));
    assert_eq!(on(&next, &next.only_used(&next.start_choice())), on(&check, &used));
    // What the person calls built in is.
    let mut own = start;
    check.set_plug(&mut own, at(XHC, 7), Plug::BuiltIn);
    assert_eq!(on(&check, &check.only_used(&own))[0], [6, 7, 9, 13, 20]);
}

#[test]
fn something_new_behind_a_hub_is_news() {
    let pc = small();
    pc.plug(XHC, 1, 3, "USB2.0 Hub", HUB).plug_behind(XHC, 1, "3.1", "Second Hub", HUB);
    let mut check = pc.check();
    assert_eq!(check.sockets()[2].what, Some(DeviceKind::Hub));
    pc.plug_behind(XHC, 1, "3.1.4", "Red Stick", STICK);
    let before = check.sockets().remove(2);
    assert_eq!(check.update(read(&pc.0)), [2]);
    let socket = check.sockets().remove(2);
    let stick = socket.new_behind(&before).unwrap();
    assert_eq!((stick.way.as_slice(), stick.name.as_deref(), stick.what), (&[1, 4][..], Some("Red Stick"), DeviceKind::Drive));
    assert!(before.new_behind(&socket).is_none());
    assert!(check.update(read(&pc.0)).is_empty());
    fs::remove_dir_all(pc.pci(XHC).join("usb1/1-3/1-3.1/1-3.1.4")).unwrap();
    assert!(check.update(read(&pc.0)).is_empty(), "pulling it out is no news");
}

#[test]
fn a_device_says_what_it_is() {
    let what = |class| {
        let pc = small();
        pc.plug(XHC, 1, 3, "Device", class);
        pc.check().sockets()[2].what
    };
    let kinds = [HUB, STICK, ["03", "01", "01"], ["03", "01", "02"], ["e0", "01", "01"], ["0e", "01", "00"], ["ff", "00", "00"]].map(what);
    use DeviceKind::{Bluetooth, Camera, Drive, Hub, Keyboard, Mouse, Other};
    assert_eq!(kinds, [Hub, Drive, Keyboard, Mouse, Bluetooth, Camera, Other].map(Some));
}

/// Old controllers and those without numbers are told, and nobody can change them.
#[test]
fn a_controller_that_nobody_can_choose() {
    let pc = small();
    pc.controller(CARD, "0x2222", "\\_SB_.PCI0.RP05.CARD").half(CARD, 3, "480", &[("hotplug", 0), ("hotplug", 0)]);
    let old = "0000:00:1a.0";
    pc.controller(old, "0x3333", "\\_SB_.PCI0.EHCI").half(old, 4, "480", &slow("hotplug", 1, 2));
    put(&pc.pci(old), "class", "0x0c0320");
    let check = pc.check();
    let mut choice = check.start_choice();
    let all = check.places(&choice);
    assert_eq!(all.iter().map(|one| (one.reach, one.rows.is_empty())).collect::<Vec<_>>(), [(Reach::Open, false), (Reach::Old, true), (Reach::CantTell, true)]);
    assert!(!check.turn_socket(&mut choice, at(old, 1), false));
    assert_eq!(check.map_of(&choice).unwrap().open.len(), 2);
    is_usable(&check, &choice);
}
