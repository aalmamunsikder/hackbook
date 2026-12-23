//! The page for the USB ports, with made-up ports.

use hackbook_core::ports::{Kept, Page, State, Watch};
use hackbook_ports::{Controller, Firmware, Plugged, Port, PortKey, Scan};
use hackbook_types::{PciAddress, PciId, UsbHostKind, UsbSpeed};

const PLACE: PciAddress = PciAddress { segment: 0, bus: 0, device: 0x14, function: 0 };

fn key(usb3: bool, own: u8) -> PortKey {
    PortKey { controller: PLACE, usb3, own }
}

/// `fast` sockets with two halves, then `slow` ones, then a camera.
fn pc(fast: u8, slow: u8, firmware: Firmware) -> Scan {
    let port = |usb3: bool, own: u8, number: u8, firmware, peer| Port {
        key: key(usb3, own),
        number: Some(number),
        speed: if usb3 { UsbSpeed::Super } else { UsbSpeed::High },
        firmware,
        peer,
        location: None,
        type_c: false,
        device: None,
    };
    let mut ports: Vec<Port> = (1..=fast + slow).map(|n| port(false, n, n, firmware, (n <= fast).then(|| key(true, n)))).collect();
    let camera = fast + slow + 1;
    ports.push(Port { device: Some(Plugged { name: Some("Camera".into()), often_built_in: true }), ..port(false, camera, camera, Firmware::BuiltIn, None) });
    ports.extend((1..=fast).map(|n| port(true, n, camera + n, firmware, Some(key(false, n)))));
    Scan { controllers: vec![Controller {
        place: PLACE,
        id: PciId { vendor: 0x1b21, device: 0x1111 },
        subsystem: None,
        acpi: None,
        kind: UsbHostKind::Xhci,
        removable: false,
        ports,
        complete: true,
    }] }
}

fn with(mut scan: Scan, plugged: &[(bool, u8)]) -> Scan {
    for port in &mut scan.controllers[0].ports {
        if plugged.contains(&(port.key.usb3, port.key.own)) {
            port.device = Some(Plugged { name: Some("Red Stick".into()), often_built_in: false });
        }
    }
    scan
}

fn states(page: &Page) -> Vec<State> {
    page.rows.iter().map(|row| row.state).collect()
}

#[test]
fn the_page_follows_the_stick_from_socket_to_socket() {
    use State::{BuiltIn, Found, Now, Waiting};
    let empty = || pc(1, 2, Firmware::Socket);
    let mut watch = Watch::start(empty()).unwrap();
    let page = watch.page();
    assert_eq!((page.found, page.expected, page.enough), (0, 3, false));
    assert_eq!(states(&page), [Waiting, BuiltIn]);
    assert_eq!(page.live.title, "Waiting for the first socket");
    assert!(watch.keep().is_none(), "nothing was tried, so nothing is kept");

    // Socket numbers follow the person, not the PC.
    watch.look(with(empty(), &[(false, 3)]));
    let page = watch.page();
    assert_eq!(states(&page), [Now, Waiting, BuiltIn]);
    assert_eq!((page.live.title.as_str(), page.rows[0].detail.as_str()), ("Found socket 1", "USB 2, Red Stick is plugged in"));
    assert!(page.enough && page.ask.as_ref().unwrap().body.contains("2 more"));
    watch.look(empty());
    assert_eq!(states(&watch.page()), [Found, Waiting, BuiltIn]);
    assert_eq!(watch.page().live.title, "Found socket 1", "pulling it out is no news");

    // Both halves of one device, one after the other.
    watch.look(with(empty(), &[(false, 1)]));
    watch.look(with(empty(), &[(false, 1), (true, 1)]));
    let page = watch.page();
    assert_eq!((page.live.title.as_str(), page.rows[1].detail.as_str()), ("Found socket 2", "USB 3, Red Stick is plugged in"));

    // The same socket again.
    watch.look(empty());
    watch.look(with(empty(), &[(false, 3)]));
    assert_eq!(watch.page().live.title, "This is socket 1");
    watch.look(empty());
    watch.look(with(empty(), &[(false, 2)]));
    let page = watch.page();
    assert_eq!((page.live.title.as_str(), page.found, page.expected), ("All 3 sockets found", 3, 3));
    assert!(page.ask.is_none());
    assert_eq!(page.status, "5 of 15 ports are used. Everything fits.");
}

#[test]
fn a_mouse_that_was_there_from_the_start_counts() {
    let page = Watch::start(with(pc(0, 3, Firmware::Socket), &[(false, 2)])).unwrap().page();
    assert_eq!((page.found, page.live.title.as_str()), (1, "1 socket in use"));
    assert_eq!(page.rows[1].title, "2 more sockets");
}

#[test]
fn a_firmware_that_says_nothing_is_no_problem() {
    let empty = || pc(0, 3, Firmware::Unknown);
    let mut watch = Watch::start(empty()).unwrap();
    assert_eq!((watch.page().expected, watch.page().enough), (0, false));
    watch.look(with(empty(), &[(false, 2)]));
    let page = watch.page();
    assert_eq!((page.found, page.expected, page.live.title.as_str()), (1, 1, "Found socket 1"));
}

#[test]
fn sockets_that_were_tried_come_first_and_the_others_are_told() {
    // 8 fast sockets and a camera are 17 ports.
    let empty = || pc(8, 0, Firmware::Socket);
    let mut watch = Watch::start(empty()).unwrap();
    assert!(watch.page().body.contains("15") && watch.page().body.contains("17"));
    watch.look(with(empty(), &[(true, 8)]));
    let page = watch.page();
    assert!(!states(&page).contains(&State::Care));
    assert_eq!(page.status, "There is no room for all. The sockets that you try come first.");
    let kept = watch.keep().unwrap();
    let indexes: Vec<u8> = kept.map.controllers[0].ports.iter().map(|p| p.index).collect();
    assert!(indexes.len() == 15 && indexes.contains(&8) && indexes.contains(&17), "{indexes:?}");

    for own in 1..=7 {
        watch.look(with(empty(), &[(true, own)]));
    }
    let page = watch.page();
    assert!(states(&page).contains(&State::Care) && page.status.contains("only the sockets that you use"));
}

#[test]
fn the_result_is_only_used_for_the_same_ports_and_names_nothing() {
    let empty = || pc(1, 2, Firmware::Socket);
    let mut watch = Watch::start(empty()).unwrap();
    watch.look(with(empty(), &[(true, 1)]));
    let text = serde_json::to_string(&watch.keep().unwrap()).unwrap();
    assert!(!text.contains("Red") && !text.contains("Camera"));
    let kept: Kept = serde_json::from_str(&text).unwrap();
    let page = kept.page();
    assert!(page.saved && page.enough && page.ask.is_none());
    assert_eq!(states(&page), [State::Found, State::BuiltIn]);

    assert!(kept.still_fits(empty()) && kept.still_fits(with(empty(), &[(false, 2)])));
    assert!(!kept.still_fits(pc(0, 3, Firmware::Socket)), "other ports");
    assert!(!kept.still_fits(Scan::default()));
    let mut moved = empty();
    moved.controllers[0].place.device = 0x15;
    assert!(!kept.still_fits(moved));
    let mut card = empty();
    card.controllers.push(Controller { place: PciAddress { bus: 3, ..PLACE }, id: PciId { vendor: 0x1b21, device: 0x2222 }, ..card.controllers[0].clone() });
    assert!(!kept.still_fits(card), "a new card needs a new check");
}

#[test]
fn without_port_numbers_there_is_no_page() {
    let mut scan = pc(1, 2, Firmware::Socket);
    scan.controllers[0].ports[0].number = None;
    assert!(Watch::start(scan).is_none());
    assert!(Watch::start(Scan::default()).is_none());
}

/// The firmware can be wrong about a port that nobody tried, so it stays in the map as long as there is room.
#[test]
fn ports_that_the_firmware_calls_unused_fill_the_free_places() {
    let empty = || {
        let mut scan = pc(1, 2, Firmware::Socket);
        scan.controllers[0].ports[2].firmware = Firmware::Unused;
        scan
    };
    let mut watch = Watch::start(empty()).unwrap();
    watch.look(with(empty(), &[(true, 1)]));
    assert!(watch.keep().unwrap().map.controllers[0].ports.iter().any(|port| port.index == 3));
}
