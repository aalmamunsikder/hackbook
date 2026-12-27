//! The page for the USB ports, with made-up ports.

use hackbook_core::ports::{Change, Kept, Page, Seen, State, Table, TableRow, Watch};
use hackbook_ports::{Behind, Controller, DeviceKind, Firmware, Place, Plug, Plugged, Port, PortKey, Scan, Used};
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
    ports.push(Port { device: Some(Plugged { name: Some("Camera".into()), what: DeviceKind::Camera, often_built_in: true, behind: Vec::new() }), ..port(false, camera, camera, Firmware::BuiltIn, None) });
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
            port.device = Some(Plugged { name: Some("Red Stick".into()), what: DeviceKind::Drive, ..Plugged::default() });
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
    assert_eq!((page.found, page.live.title.as_str()), (1, "1 socket known already"));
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

    let fits = |scan| kept.clone().if_it_fits(scan).is_some();
    assert!(fits(empty()) && fits(with(empty(), &[(false, 2)])));
    assert!(!fits(pc(0, 3, Firmware::Socket)), "other ports");
    assert!(!fits(Scan::default()));
    let mut moved = empty();
    moved.controllers[0].place.device = 0x15;
    assert!(!fits(moved));
    let mut card = empty();
    card.controllers.push(Controller { place: PciAddress { bus: 3, ..PLACE }, id: PciId { vendor: 0x1b21, device: 0x2222 }, ..card.controllers[0].clone() });
    assert!(!fits(card), "a new card needs a new check");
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

/// The firmware names the sockets, and they fit. Then nobody has to try them.
#[test]
fn a_pc_that_names_its_sockets_needs_no_page() {
    let watch = Watch::start(pc(3, 2, Firmware::Socket)).unwrap();
    let page = watch.known().unwrap();
    assert!(page.by_itself && page.skip && page.saved && page.enough && page.ask.is_none() && page.tip.is_none());
    let rows: Vec<(&str, &str)> = page.rows.iter().map(|row| (row.title.as_str(), row.detail.as_str())).collect();
    assert_eq!(rows[..2], [("3 sockets", "USB 3"), ("2 sockets", "USB 2")]);
    assert_eq!((page.rows.len(), page.found, page.live.title.as_str()), (3, 5, "5 sockets found"));
    assert_eq!(page.status, "9 of 15 ports are used. Everything fits.");
    assert_eq!(watch.map().unwrap().controllers[0].ports.len(), 9);

    // Few ports, and the firmware says nothing: all of them go into the map.
    let page = Watch::start(pc(0, 3, Firmware::Unknown)).unwrap().known().unwrap();
    assert!(page.live.title == "All ports fit" && page.body.contains("no more than 15"));

    // 17 ports that all belong to sockets: each of them works, and the person may choose the fast ones.
    let empty = || pc(8, 0, Firmware::Socket);
    let full = Watch::start(empty()).unwrap();
    let page = full.known().unwrap();
    assert!(page.by_itself && !page.skip && page.enough && page.tip.is_some());
    assert_eq!(states(&page), [State::Found, State::Care, State::BuiltIn]);
    assert_eq!((page.rows[0].title.as_str(), page.rows[1].title.as_str(), page.status.as_str()), ("6 sockets", "2 sockets", "2 sockets are slower in macOS. You can go on."));
    assert_eq!(full.map().unwrap().controllers[0].ports.len(), 15);
    // The last socket was in use on an earlier day, so it is a fast one now.
    let mut watch = Watch::start(empty()).unwrap();
    watch.look(with(empty(), &[(true, 8)]));
    let used = watch.used(&Used::default());
    let fast = |watch: &Watch| watch.map().unwrap().controllers[0].ports.iter().any(|port| port.index == 17);
    let next = Watch::start_with(empty(), &used).unwrap();
    assert!(!fast(&full) && fast(&next) && next.known().is_some());
    // Without names from the firmware, the person sees at least that one.
    let next = Watch::start_with(pc(8, 0, Firmware::Unknown), &used).unwrap();
    assert!(next.known().is_none() && next.page().enough && next.page().live.title == "1 socket known already");
}

/// A result that an older Hackbook has kept says nothing about names that Apple uses too.
#[test]
fn an_older_result_learns_the_name_of_the_controller() {
    let named = || {
        let mut scan = with(pc(1, 2, Firmware::Socket), &[(true, 1)]);
        scan.controllers[0].acpi = Some("\\_SB.PCI0.XHC1".parse().unwrap());
        scan
    };
    let kept = Watch::start(named()).unwrap().keep().unwrap();
    let mut old = serde_json::to_value(&kept).unwrap();
    assert_eq!(old["map"]["apple_names"], true);
    old["map"].as_object_mut().unwrap().remove("apple_names");
    let old: Kept = serde_json::from_value(old).unwrap();
    assert!(!old.map.apple_names && old.if_it_fits(named()).unwrap().map.apple_names);
}

/// `pc`, and a second controller with `count` ports that nobody can tell apart.
fn beside_a_blind_controller(count: u8) -> Scan {
    let mut scan = pc(2, 3, Firmware::Socket);
    let place = PciAddress { bus: 3, device: 0, ..PLACE };
    let ports = (1..=count).map(|own| Port {
        key: PortKey { controller: place, usb3: false, own },
        number: None,
        firmware: Firmware::Unknown,
        peer: None,
        ..scan.controllers[0].ports[4].clone()
    });
    let blind = Controller { place, id: PciId { vendor: 0x1022, device: 0x2222 }, ports: ports.collect(), ..scan.controllers[0].clone() };
    scan.controllers.push(blind);
    scan
}

/// macOS uses 15 of its ports, and nobody knows which. So Hackbook does not say that everything fits.
#[test]
fn a_controller_with_too_many_ports_and_no_map_is_told() {
    let mut watch = Watch::start(beside_a_blind_controller(22)).unwrap();
    let page = watch.known().unwrap();
    assert!(!page.skip && page.enough && page.tip.is_some() && !page.status.contains("fits"), "{page:?}");
    assert!(page.rows.iter().any(|row| row.state == State::Care && row.title.contains("22")), "{:?}", page.rows);
    let told = watch.told();
    assert_eq!((told.most_ports_of_a_controller, told.needs_the_person, told.more_room.is_some()), (22, false, true));
    let of = |what| told.sockets.iter().filter(|socket| socket.in_macos == what).count();
    assert_eq!((of("works"), of("not known")), (6, 22));

    // Trying the others changes nothing about it, and the result says it too.
    let mut stick = beside_a_blind_controller(22);
    stick.controllers[0] = with(pc(2, 3, Firmware::Socket), &[(false, 3)]).controllers.remove(0);
    watch.look(stick);
    let kept = watch.keep().unwrap();
    let old: Kept = serde_json::from_value({
        let mut old = serde_json::to_value(&kept).unwrap();
        old.as_object_mut().unwrap().remove("unmapped");
        old
    }).unwrap();
    for page in [watch.page(), kept.page(), old.if_it_fits(beside_a_blind_controller(22)).unwrap().page()] {
        assert!(!page.status.contains("fits") && page.rows.iter().any(|row| row.title.contains("22")), "{page:?}");
    }

    // A controller with 10 ports is used whole, whoever numbers them.
    let page = Watch::start(beside_a_blind_controller(10)).unwrap().known().unwrap();
    assert!(page.skip && page.status.contains("fits"));
}

/// 4 fast sockets and a camera, and 10 ports about which the firmware says nothing. Not all of those get a place, and
/// nobody can miss them.
#[test]
fn ports_that_nobody_knows_are_not_missed() {
    let empty = || {
        let mut scan = pc(4, 10, Firmware::Unknown);
        for port in scan.controllers[0].ports.iter_mut().filter(|port| port.peer.is_some()) {
            port.firmware = Firmware::Socket;
        }
        scan
    };
    let mut watch = Watch::start(empty()).unwrap();
    assert!(watch.known().is_none(), "one of them can be a socket");
    for own in 1..=4 {
        watch.look(with(empty(), &[(true, own)]));
    }
    let kept = watch.keep().unwrap();
    for page in [watch.page(), kept.page()] {
        assert!(page.status.contains("Everything fits.") && page.tip.is_none(), "{page:?}");
    }
    assert!(watch.told().more_room.is_none());
    // What an older Hackbook has kept counts them.
    let mut old = kept.clone();
    old.map.left_out = 4;
    assert_eq!(old.if_it_fits(empty()).unwrap().map.left_out, 0);

    // Sockets that really lost their fast half are still told.
    let full = || pc(8, 0, Firmware::Unknown);
    let mut watch = Watch::start(full()).unwrap();
    for own in 1..=8 {
        watch.look(with(full(), &[(true, own)]));
    }
    let kept = watch.keep().unwrap();
    assert_eq!(kept.map.left_out, 1, "16 ports, and macOS has 15");
    let mut old = kept.clone();
    old.map.left_out = 5;
    for kept in [kept, old] {
        let kept = kept.if_it_fits(full()).unwrap();
        assert!(kept.map.left_out == 1 && kept.page().status.contains("no room") && kept.page().tip.is_some());
    }
}

// ---- the table for a choice by hand -----------------------------------------

fn at(port: u8) -> Place {
    Place { controller: PLACE, port }
}

fn table(watch: &Watch) -> Table {
    watch.page().table.expect("the table is open")
}

fn row(watch: &Watch, port: u8) -> TableRow {
    let find = |table: Table| table.controllers.into_iter().flat_map(|one| one.rows.into_iter().chain(one.unused.into_iter().flat_map(|part| part.rows))).find(|row| row.place == at(port));
    find(table(watch)).unwrap()
}

/// The table, opened as from the page that knows the sockets.
fn opened(scan: Scan, kept: Option<Kept>) -> Watch {
    let mut watch = Watch::start(scan).unwrap().with_kept(kept);
    watch.open_table(false);
    watch
}

fn name(port: u8, name: &str) -> Change {
    Change::Name { place: at(port), name: name.into() }
}

fn socket(port: u8, on: bool) -> Change {
    Change::Socket { place: at(port), on }
}

#[test]
fn the_table_has_a_row_for_each_socket() {
    let watch = opened(with(pc(2, 1, Firmware::Socket), &[(true, 1)]), None);
    let page = watch.page();
    assert_eq!((page.title, page.enough, page.saved, page.skip, page.rows.len()), ("Choose your USB ports", true, false, false, 0));
    let table = table(&watch);
    assert_eq!((table.picture.title.as_str(), table.picture.detail.as_str()), ("6 of 15", "ports for macOS"));
    assert_eq!((table.controllers.len(), table.controllers[0].title.as_str(), table.controllers[0].unused.is_none()), (1, "USB controller", true));
    let rows: Vec<_> = table.controllers[0].rows.iter().map(|row| (row.name.as_str(), row.detail.as_str(), row.seen, row.plug, row.usb3.is_some())).collect();
    assert_eq!(rows, [
        ("Port 1", "Red Stick, now", Seen::Now, Plug::UsbA, true),
        ("Port 2", "Nothing seen yet", Seen::Nothing, Plug::UsbA, true),
        ("Port 3", "Nothing seen yet", Seen::Nothing, Plug::UsbA, false),
        ("Port 4", "Camera, built in", Seen::BuiltIn, Plug::BuiltIn, false),
    ]);
    assert_eq!(page.status, "9 ports are free.");
    assert!(!table.touched && table.ask.is_none() && table.automatic.ask.is_none());
}

#[test]
fn an_untouched_table_saves_nothing() {
    let empty = || {
        let mut scan = pc(2, 1, Firmware::Socket);
        scan.controllers[0].ports[2].firmware = Firmware::Unused;
        scan
    };
    let mut watch = opened(with(empty(), &[(false, 1)]), None);
    assert!(watch.keep().is_none());
    // There and back is not touched.
    for on in [false, true] {
        assert!(watch.change(&socket(1, on)));
    }
    assert!(!table(&watch).touched && watch.keep().is_none());
    assert!(watch.change(&socket(2, false)) && watch.keep().is_some());

    // The person was trying the sockets. Then the table keeps what the check would have kept, also the unused port.
    let mut watch = Watch::start(empty()).unwrap();
    watch.look(with(empty(), &[(false, 1)]));
    let checked = watch.keep().unwrap();
    assert!(watch.change(&Change::Open));
    assert_eq!(watch.keep().unwrap(), checked);
    assert!(checked.map.controllers[0].ports.iter().any(|port| port.index == 3) && !checked.is_by_hand());
    // And if there is a choice from before, the table shows that one, and it stays.
    let mut own = opened(empty(), None);
    own.change(&socket(2, false));
    let mut watch = Watch::start(empty()).unwrap().with_kept(own.keep());
    watch.look(with(empty(), &[(false, 1)]));
    watch.change(&Change::Open);
    assert!(watch.keep().is_none() && !row(&watch, 2).on);
}

#[test]
fn a_result_from_before_the_table_still_loads() {
    let mut watch = Watch::start(pc(1, 2, Firmware::Socket)).unwrap();
    watch.look(with(pc(1, 2, Firmware::Socket), &[(true, 1)]));
    let mut old = serde_json::to_value(watch.keep().unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("by_hand");
    old["map"].as_object_mut().unwrap().remove("by_hand");
    let old: Kept = serde_json::from_value(old).unwrap();
    assert!(!old.is_by_hand() && !old.map.by_hand && old.page().title == "Your USB sockets are known");
    // It is not a choice that can be lost, and the table begins with the automatic one.
    let watch = opened(pc(1, 2, Firmware::Socket), Some(old));
    assert!(table(&watch).automatic.ask.is_none() && row(&watch, 3).on);
}

/// Names, plugs and switches are there again the next time. Names of devices are nowhere in the file.
#[test]
fn a_choice_can_be_opened_again() {
    let empty = || pc(3, 1, Firmware::Socket);
    let mut watch = opened(with(empty(), &[(false, 1)]), None);
    for change in [name(1, "  Front\n left "), name(2, "Back"), Change::Plug { place: at(2), plug: Plug::UsbC }, Change::Plug { place: at(4), plug: Plug::UsbC }, Change::Fast { place: at(3), on: false }, socket(4, false)] {
        assert!(watch.change(&change), "{change:?}");
    }
    let text = serde_json::to_string(&watch.keep().unwrap()).unwrap();
    assert!(text.contains("Front left") && !text.contains("Red") && !text.contains("Camera"), "{text}");
    let kept: Kept = serde_json::from_str(&text).unwrap();
    assert!(kept.is_by_hand() && kept.map.by_hand && kept.map.left_out == 0);

    let page = kept.clone().if_it_fits(empty()).unwrap().page();
    assert!(page.saved && page.by_hand && !page.skip && page.title == "You chose the USB ports yourself");
    let rows: Vec<_> = page.rows.iter().map(|row| (row.title.as_str(), row.detail.as_str())).collect();
    assert_eq!(rows[..3], [("Front left", "USB 3"), ("Back", "USB-C"), ("Port 3", "USB 2")]);

    let mut again = opened(empty(), Some(kept));
    let seen = |port| (row(&again, port).name, row(&again, port).plug, row(&again, port).usb2.map(|half| half.on), row(&again, port).usb3.map(|half| half.on));
    assert_eq!(seen(1), ("Front left".into(), Plug::UsbA, Some(true), Some(true)));
    assert_eq!(seen(2), ("Back".into(), Plug::UsbC, Some(true), Some(true)));
    assert_eq!(seen(3), ("Port 3".into(), Plug::UsbA, Some(true), Some(false)));
    assert_eq!(seen(4), ("Port 4".into(), Plug::UsbC, Some(false), None));
    assert_eq!(row(&again, 3).note.as_deref(), Some("Slower in macOS."));
    assert!(!table(&again).touched && again.keep().is_none() && table(&again).automatic.ask.is_some());

    // A socket that is off was used since then.
    assert!(!row(&again, 4).care);
    again.look(with(empty(), &[(false, 4)]));
    again.look(empty());
    assert!(row(&again, 4).care && row(&again, 4).detail == "Used after you turned it off");
    // Once the person has seen that and keeps it, it is no news any more.
    again.change(&name(4, "Old one"));
    let again = opened(empty(), again.keep());
    assert!(!row(&again, 4).care && row(&again, 4).name == "Old one");
}

#[test]
fn a_name_is_short_and_an_empty_one_is_the_usual_one() {
    let mut watch = opened(pc(1, 1, Firmware::Socket), None);
    watch.change(&name(1, &"long ".repeat(50)));
    assert!(row(&watch, 1).name.chars().count() <= table(&watch).longest_name && row(&watch, 1).named);
    for usual in [" ", "Port 1", "\u{7}"] {
        watch.change(&name(1, "Front"));
        watch.change(&name(1, usual));
        assert_eq!((row(&watch, 1).name.as_str(), row(&watch, 1).named), ("Port 1", false));
    }
    assert!(!watch.change(&name(99, "Nowhere")) && !table(&watch).touched);
}

#[test]
fn a_stick_lights_its_row_and_raises_the_number() {
    let empty = || pc(2, 1, Firmware::Socket);
    let mut watch = opened(empty(), None);
    assert_eq!((watch.page().live.title.as_str(), table(&watch).lit), ("Plug in a USB stick", None));
    let mut last = watch.page().number;
    let mut newer = |watch: &Watch| {
        let is_newer = watch.page().number > last;
        last = watch.page().number;
        is_newer
    };
    watch.look(empty());
    assert!(!newer(&watch), "nothing has changed");
    watch.look(with(empty(), &[(false, 2)]));
    assert!(newer(&watch) && table(&watch).lit == Some(at(2)) && row(&watch, 2).lit && !row(&watch, 1).lit);
    assert_eq!((watch.page().live.title.as_str(), row(&watch, 2).detail.as_str(), row(&watch, 2).offer), ("This is Port 2", "Red Stick, now", None));
    // The fast half comes a moment later, and the row stays lit after the stick is gone.
    watch.look(with(empty(), &[(false, 2), (true, 2)]));
    watch.look(empty());
    assert!(newer(&watch) && row(&watch, 2).lit && row(&watch, 2).detail == "Used before");

    // A socket that is off offers to turn it on.
    assert!(watch.change(&socket(3, false)) && newer(&watch));
    watch.look(with(empty(), &[(false, 3)]));
    assert_eq!((row(&watch, 3).offer, watch.page().live.detail.as_str()), (Some("Turn On"), "It is off in macOS. Nothing that you plug in here would work there."));
    assert_eq!(watch.page().status, "1 socket is off, although there is room.");
    assert!(newer(&watch));
    // What is not possible changes nothing.
    assert!(!watch.change(&Change::Fast { place: at(3), on: true }) && !newer(&watch));
    assert!(watch.change(&socket(3, true)) && row(&watch, 3).offer.is_none());
    // Pages of another check are newer too.
    assert!(newer(&watch) && Watch::start(empty()).unwrap().page().number > watch.page().number);
}

/// A hub in socket `own`, with these sticks in it.
fn with_hub(mut scan: Scan, own: u8, sticks: &[(u8, &str)]) -> Scan {
    let port = scan.controllers[0].ports.iter_mut().find(|port| port.key == key(false, own)).unwrap();
    let behind = sticks.iter().map(|(port, name)| Behind { way: vec![*port], name: Some((*name).into()), what: DeviceKind::Drive }).collect();
    port.device = Some(Plugged { name: Some("Generic Hub".into()), what: DeviceKind::Hub, often_built_in: false, behind });
    scan
}

#[test]
fn a_stick_behind_a_hub_lights_the_row_of_the_hub() {
    let empty = || pc(1, 2, Firmware::Socket);
    let mut watch = opened(with_hub(empty(), 3, &[]), None);
    assert_eq!((table(&watch).lit, row(&watch, 3).detail.as_str()), (None, "USB hub, now"));
    watch.look(with_hub(empty(), 3, &[(1, "Red Stick")]));
    assert_eq!((table(&watch).lit, row(&watch, 3).detail.as_str()), (Some(at(3)), "USB hub: Red Stick, now"));
    watch.look(with(with_hub(empty(), 3, &[(1, "Red Stick")]), &[(false, 1)]));
    watch.look(with(with_hub(empty(), 3, &[(1, "Red Stick"), (4, "Blue Stick")]), &[(false, 1)]));
    assert_eq!((table(&watch).lit, row(&watch, 3).detail.as_str()), (Some(at(3)), "USB hub: Blue Stick and 1 more, now"));

    // The page on which the person tries the sockets: the hub is news, and what comes up in it a moment later is not.
    let mut watch = Watch::start(empty()).unwrap();
    watch.look(with_hub(empty(), 3, &[]));
    watch.look(with_hub(empty(), 3, &[(1, "Red Stick")]));
    assert_eq!(watch.page().live.title, "Found socket 1");
    // A hub that is built into the PC is no socket.
    let inside = || {
        let mut scan = empty();
        scan.controllers[0].ports[2].firmware = Firmware::BuiltIn;
        scan
    };
    let mut watch = Watch::start(with_hub(inside(), 3, &[])).unwrap();
    watch.look(with_hub(inside(), 3, &[(1, "Red Stick")]));
    assert_eq!(watch.page().live.title, "This socket is behind a USB hub");
}

#[test]
fn what_is_used_and_off_is_asked_for_once() {
    let mut watch = opened(with(pc(2, 3, Firmware::Socket), &[(false, 1), (false, 3)]), None);
    for change in [socket(2, false), name(1, "Front left")] {
        watch.change(&change);
        assert!(table(&watch).ask.is_none(), "nobody misses a socket that was never used");
    }
    watch.change(&socket(1, false));
    watch.change(&socket(6, false));
    watch.change(&Change::Plug { place: at(3), plug: Plug::BuiltIn });
    let ask = table(&watch).ask.unwrap();
    let rows: Vec<_> = ask.rows.iter().map(|row| (row.title.as_str(), row.detail.as_str())).collect();
    assert_eq!(rows, [("Front left", "Red Stick is in it"), ("Port 6", "Camera, built in")]);
    assert_eq!((ask.title.as_str(), ask.yes, ask.no), ("Turn these off in macOS?", "Turn Off", "Go Back"));
    assert!(ask.notes.len() == 2 && ask.notes[0].contains("installer stick") && ask.notes[1].starts_with("Port 3 is set to Built in"), "{:?}", ask.notes);
}

#[test]
fn the_menu_says_how_many_sockets_turn_off() {
    let mut watch = opened(with(pc(2, 3, Firmware::Socket), &[(false, 1)]), None);
    let ask = |watch: &Watch| table(watch).select[1].ask.clone();
    assert_eq!(ask(&watch).unwrap().body, "4 sockets turn off. Built-in devices stay on. What you plug into the others later does nothing in macOS, also the installer stick.");
    assert!(watch.change(&Change::OnlyUsed));
    assert_eq!((table(&watch).picture.used, ask(&watch)), (3, None));
    watch.change(&Change::AllThatFit);
    assert!(!table(&watch).touched);
}

/// 8 fast sockets and a camera are 17 ports.
#[test]
fn a_switch_without_room_says_why() {
    let mut watch = opened(pc(8, 0, Firmware::Socket), None);
    assert_eq!(watch.page().status, "All 15 ports are taken. 2 sockets are slower.");
    let last = row(&watch, 8);
    assert!(last.on && !last.usb3.clone().unwrap().on);
    assert_eq!(last.usb3.unwrap().locked.unwrap().title, "All 15 ports are taken");
    // The seventh has lost its fast half too, and the stick shows it.
    watch.look(with(pc(8, 0, Firmware::Socket), &[(false, 8)]));
    assert_eq!(watch.page().live.detail, "It is on without its fast half, as there is no room left for it. If a stick does nothing here, use another socket.");
    // Everything but one: that one stays.
    for port in 1..=7 {
        assert!(watch.change(&socket(port, false)));
    }
    assert!(watch.change(&socket(9, false)) && !watch.change(&socket(8, false)));
    assert_eq!(row(&watch, 8).usb2.unwrap().locked.unwrap().title, "One port has to stay on");
}

#[test]
fn unused_ports_are_in_a_part_of_their_own() {
    let empty = || {
        let mut scan = pc(1, 4, Firmware::Socket);
        for at in [2, 3, 4] {
            scan.controllers[0].ports[at].firmware = Firmware::Unused;
        }
        scan
    };
    let mut watch = opened(empty(), None);
    let part = |watch: &Watch| table(watch).controllers[0].unused.clone().unwrap();
    assert_eq!((part(&watch).title.as_str(), part(&watch).rows.iter().any(|row| row.on)), ("3 ports that the BIOS calls unused", false));
    assert_eq!(table(&watch).controllers[0].rows.len(), 3);
    assert_eq!(watch.page().status, "11 ports are free.", "they are not called sockets that are off");
    // The firmware is wrong about this one.
    watch.look(with(empty(), &[(false, 4)]));
    assert_eq!((part(&watch).rows.len(), table(&watch).controllers[0].rows.len(), row(&watch, 4).offer), (2, 4, Some("Turn On")));
}

#[test]
fn a_changed_pc_says_that_the_choice_does_not_fit() {
    let mut watch = opened(pc(2, 2, Firmware::Socket), None);
    for change in [name(1, "Front left"), name(4, "Back"), socket(1, false)] {
        watch.change(&change);
    }
    let kept = watch.keep().unwrap();
    // The same controller has one port less now.
    let other = || pc(2, 1, Firmware::Socket);
    assert!(kept.clone().if_it_fits(other()).is_none());
    let mut watch = Watch::start(other()).unwrap().with_kept(Some(kept.clone()));
    let known = watch.known().unwrap();
    assert!(!known.skip && known.note.unwrap().title == "Your own USB choice does not fit any more");
    assert!(Watch::start(other()).unwrap().known().unwrap().skip, "without a choice, nobody has to see the page");
    assert!(watch.page().note.is_some() && watch.page().ask.unwrap().body.contains("yourself before"));
    // The table begins anew with the names of the ports that are still there.
    watch.open_table(false);
    assert!(watch.page().note.is_some() && row(&watch, 1).on && row(&watch, 1).name == "Front left" && !row(&watch, 1).care);
    assert!(watch.keep().is_none(), "the old choice stays until there is a new one");
    // Another card in the same place has other sockets.
    let mut card = pc(2, 2, Firmware::Socket);
    card.controllers[0].id = PciId { vendor: 0x1b21, device: 0x2222 };
    assert_eq!(row(&opened(card, Some(kept)), 1).name, "Port 1");
}

#[test]
fn several_controllers_have_a_table_each() {
    let mut scan = beside_a_blind_controller(4);
    let place = PciAddress { bus: 4, device: 0, ..PLACE };
    let mut second = pc(1, 1, Firmware::Socket).controllers.remove(0);
    (second.place, second.id) = (place, PciId { vendor: 0x1b21, device: 0x3333 });
    for port in &mut second.ports {
        port.key.controller = place;
        port.peer = port.peer.map(|peer| PortKey { controller: place, ..peer });
    }
    scan.controllers.insert(1, second);
    let mut watch = opened(scan.clone(), None);
    let heads = |watch: &Watch| table(watch).controllers.iter().map(|one| (one.title.clone(), one.detail.clone(), one.closed.is_some())).collect::<Vec<_>>();
    let head = |title: &str, detail: &str, closed| (title.to_owned(), detail.to_owned(), closed);
    assert_eq!(heads(&watch), [head("USB controller 1", "8 of 15 ports", false), head("USB controller 2", "4 of 15 ports", false), head("USB controller 3", "macOS decides here", true)]);
    assert_eq!((table(&watch).picture.title.as_str(), table(&watch).picture.detail.as_str(), watch.page().status.as_str()), ("8 of 15", "ports of controller 1", "Everything that you use fits."));
    // The picture belongs to the controller of the row that lights up.
    let stick = || Some(Plugged { name: Some("Red Stick".into()), what: DeviceKind::Drive, ..Plugged::default() });
    scan.controllers[1].ports[0].device = stick();
    watch.look(scan.clone());
    assert_eq!((table(&watch).picture.title.as_str(), table(&watch).picture.detail.as_str(), table(&watch).lit), ("4 of 15", "ports of controller 2", Some(Place { controller: place, port: 1 })));
    scan.controllers[2].ports[0].device = stick();
    watch.look(scan);
    assert_eq!((table(&watch).lit, watch.page().live.title.as_str()), (None, "You can't choose this socket"));
}

/// The window sends exactly this, and gets exactly these names.
#[test]
fn the_window_and_the_table_speak_the_same_language() {
    let place = r#"{"controller":"0000:00:14.0","port":2}"#;
    let read = |text: String| serde_json::from_str::<Change>(&text).unwrap();
    assert_eq!(read(r#"{"do":"open"}"#.into()), Change::Open);
    assert_eq!(read(format!(r#"{{"do":"socket","place":{place},"on":false}}"#)), socket(2, false));
    assert_eq!(read(format!(r#"{{"do":"fast","place":{place},"on":true}}"#)), Change::Fast { place: at(2), on: true });
    assert_eq!(read(format!(r#"{{"do":"plug","place":{place},"plug":"builtIn"}}"#)), Change::Plug { place: at(2), plug: Plug::BuiltIn });
    assert_eq!(read(format!(r#"{{"do":"name","place":{place},"name":"Front"}}"#)), name(2, "Front"));
    assert_eq!((read(r#"{"do":"allThatFit"}"#.into()), read(r#"{"do":"onlyUsed"}"#.into())), (Change::AllThatFit, Change::OnlyUsed));

    let page = serde_json::to_value(opened(with(pc(2, 1, Firmware::Socket), &[(false, 2)]), None).page()).unwrap();
    let row = &page["table"]["controllers"][0]["rows"][1];
    assert_eq!(row["place"].to_string(), place);
    assert_eq!((&row["seen"], &row["plug"], &row["usb2"]["on"], &row["usb2"]["locked"]), (&"now".into(), &"usbA".into(), &true.into(), &serde_json::Value::Null));
    assert_eq!((&page["table"]["select"][1]["id"], &page["table"]["plugs"][2]["id"]), (&"onlyUsed".into(), &"builtIn".into()));
}

// ---- what reviewers have found ----------------------------------------------

fn card(bus: u8) -> PciAddress {
    PciAddress { bus, device: 0, ..PLACE }
}

/// A controller with one of these sockets after the other: 1 is slow, 2 has a fast half, 3 is a USB-C socket with two.
fn controller(place: PciAddress, id: u16, halves: &[u8], firmware: Firmware) -> Controller {
    let port = |usb3: bool, own: u8, number: u8| Port {
        key: PortKey { controller: place, usb3, own },
        number: Some(number),
        speed: if usb3 { UsbSpeed::Super } else { UsbSpeed::High },
        firmware,
        peer: None,
        location: None,
        type_c: false,
        device: None,
    };
    let (mut slow, mut fast): (Vec<Port>, Vec<Port>) = (Vec::new(), Vec::new());
    for (own, halves) in (1..).zip(halves) {
        let mut first = port(false, own, own);
        for half in 1..*halves {
            let next = fast.len() as u8 + 1;
            let mut other = port(true, next, 0);
            other.location = (*halves > 2).then_some(0x8000_0000 + u32::from(own));
            first.location = other.location;
            if half == 1 {
                (other.peer, first.peer) = (Some(first.key), Some(other.key));
            }
            fast.push(other);
        }
        slow.push(first);
    }
    let count = slow.len() as u8;
    fast.iter_mut().for_each(|port| port.number = Some(count + port.key.own));
    slow.extend(fast);
    Controller { place, id: PciId { vendor: 0x1b21, device: id }, subsystem: None, acpi: None, kind: UsbHostKind::Xhci, removable: false, ports: slow, complete: true }
}

fn several(controllers: Vec<Controller>) -> Scan {
    Scan { controllers }
}

/// Something in this port of the first controller.
fn holding(mut scan: Scan, port: u8, name: &str, what: DeviceKind) -> Scan {
    scan.controllers[0].ports[usize::from(port) - 1].device = Some(Plugged { name: Some(name.into()), what, ..Plugged::default() });
    scan
}

/// As it comes from the file.
fn loaded(kept: Option<Kept>) -> Kept {
    serde_json::from_str(&serde_json::to_string(&kept.unwrap()).unwrap()).unwrap()
}

fn numbers(kept: &Kept) -> Vec<u8> {
    kept.map.controllers[0].ports.iter().map(|port| port.index).collect()
}

fn asked(watch: &Watch) -> Vec<(String, String)> {
    table(watch).ask.map(|ask| ask.rows.into_iter().map(|row| (row.title, row.detail)).collect()).unwrap_or_default()
}

fn pair(title: &str, detail: &str) -> (String, String) {
    (title.into(), detail.into())
}

/// The person presses Try Them, and then Choose Yourself. The page for trying forgets earlier days, and the table must not.
#[test]
fn the_table_knows_earlier_days_after_try_them() {
    let empty = || several(vec![controller(PLACE, 1, &[2; 9], Firmware::Socket)]);
    let mut yesterday = Watch::start(empty()).unwrap();
    yesterday.look(holding(empty(), 9, "Red Stick", DeviceKind::Drive));
    let before = yesterday.used(&Used::default());

    let mut watch = Watch::start_anew(empty(), &before).unwrap();
    assert_eq!(watch.page().found, 0, "the page asks for every socket once more");
    watch.change(&Change::Open);
    assert_eq!(row(&watch, 9).detail, "Used before");
    assert!(row(&watch, 9).usb3.unwrap().on && !row(&watch, 8).usb3.unwrap().on, "what was used is fast first");
    assert!(watch.keep().is_none());
    watch.change(&socket(9, false));
    assert_eq!(asked(&watch), [pair("Port 9", "Used before")]);
    let kept = loaded(watch.keep());
    // Nothing was plugged in since then, so there is nothing new to say.
    let mut again = Watch::start_with(empty(), &before).unwrap().with_kept(Some(kept));
    again.open_table(false);
    assert!(!row(&again, 9).care && row(&again, 9).detail == "Used before" && asked(&again).is_empty());

    let mut watch = Watch::start_anew(holding(empty(), 2, "Mouse", DeviceKind::Mouse), &before).unwrap();
    watch.change(&Change::Open);
    assert!(row(&watch, 9).usb3.unwrap().on && watch.keep().is_none(), "a mouse that was there from the start is not a try");
    watch.change(&Change::OnlyUsed);
    assert_eq!([1, 2, 9].map(|port| row(&watch, port).on), [false, true, true]);
}

/// Somebody has checked again and tried only two of nine sockets, as the page says. The table begins with that.
#[test]
fn the_table_begins_with_the_sockets_that_were_tried() {
    let empty = || several(vec![controller(PLACE, 1, &[2; 9], Firmware::Socket)]);
    let mut all = Watch::start(empty()).unwrap();
    for port in 1..=9 {
        all.look(holding(empty(), port, "Red Stick", DeviceKind::Drive));
        all.look(empty());
    }
    let before = all.used(&Used::default());
    let mut watch = Watch::start_anew(empty(), &before).unwrap();
    for port in [8, 9] {
        watch.look(holding(empty(), port, "Red Stick", DeviceKind::Drive));
        watch.look(empty());
    }
    let kept = loaded(watch.keep());
    let fast = |watch: &Watch| (1..=9).filter(|port| row(watch, *port).usb3.unwrap().on).collect::<Vec<u8>>();
    assert_eq!(numbers(&kept), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 17, 18]);
    // At once, and on a later day.
    watch.change(&Change::Open);
    assert_eq!((fast(&watch), watch.keep().as_ref()), (vec![1, 2, 3, 4, 8, 9], Some(&kept)));
    let mut later = Watch::start_with(empty(), &before).unwrap().with_kept(Some(kept.clone()));
    later.open_table(false);
    assert!(later.keep().is_none());
    assert!(table(&later).automatic.ask.unwrap().body.contains("the sockets that you have tried"), "the map would change");
    later.change(&name(1, "Front"));
    assert_eq!((fast(&later), numbers(&later.keep().unwrap())), (vec![1, 2, 3, 4, 8, 9], numbers(&kept)), "a name changes no switch");
}

/// A new card can move another one to a new bus, and two cards can change places.
#[test]
fn names_and_plugs_go_with_the_controller() {
    let pc = |first: u16, second: u16, bus: u8| several(vec![controller(PLACE, 1, &[1], Firmware::Socket), controller(card(bus), first, &[2, 2, 1], Firmware::Socket), controller(card(bus + 1), second, &[2, 2, 1], Firmware::Socket)]);
    let on_card = |bus, port| Place { controller: card(bus), port };
    let find = |watch: &Watch, place: Place| table(watch).controllers.into_iter().flat_map(|one| one.rows).find(|row| row.place == place).unwrap();
    let mut watch = opened(pc(2, 5, 3), None);
    for change in [Change::Name { place: on_card(3, 1), name: "Front left".into() }, Change::Plug { place: on_card(3, 1), plug: Plug::UsbC }, Change::Socket { place: on_card(3, 3), on: false }] {
        assert!(watch.change(&change));
    }
    let kept = loaded(watch.keep());
    for (scan, bus, other_bus) in [(pc(2, 5, 4), 4, 5), (pc(5, 2, 3), 4, 3)] {
        let mut again = opened(scan, Some(kept.clone()));
        assert!(again.page().note.is_none());
        let row = find(&again, on_card(bus, 1));
        assert_eq!((row.name.as_str(), row.plug, find(&again, on_card(bus, 3)).on), ("Front left", Plug::UsbC, false));
        let other = find(&again, on_card(other_bus, 1));
        assert_eq!((other.name.as_str(), other.plug), ("Port 1", Plug::UsbA));
        // One more change does not lose the plugs of the others.
        assert!(again.keep().is_none() && again.change(&Change::Fast { place: on_card(bus, 2), on: false }));
        let plugs = |kept: &Kept| kept.map.controllers.iter().flat_map(|one| &one.ports).filter(|port| port.index == 1).map(|port| port.plug).filter(|plug| *plug == hackbook_ports::UsbPlug::TypeCWithSwitch).count();
        assert_eq!((plugs(&kept), plugs(&again.keep().unwrap())), (1, 1));
    }
}

/// In the first look, a controller can be asleep and show no ports. The choice does not count as lost for the whole check.
#[test]
fn a_controller_that_wakes_up_brings_the_choice_back() {
    let awake = || several(vec![controller(PLACE, 1, &[2, 1], Firmware::Socket), controller(card(3), 2, &[2, 1], Firmware::Socket)]);
    let mut watch = opened(awake(), None);
    watch.change(&socket(1, false));
    let kept = loaded(watch.keep());
    let mut asleep = awake();
    asleep.controllers[1].ports.clear();
    asleep.controllers[1].complete = false;
    let start = || Watch::start(asleep.clone()).unwrap().with_kept(Some(kept.clone()));
    let off = |watch: &Watch| watch.told().sockets[0].in_macos;

    let mut watch = start();
    assert!(watch.page().note.is_some() && watch.choice_does_not_fit() && watch.kept().is_none());
    watch.look(awake());
    assert!(watch.page().note.is_none() && watch.kept().is_some() && off(&watch) == "off");
    watch.open_table(false);
    assert!(!row(&watch, 1).on);

    // The table was opened before that, and nothing was changed in it.
    let mut watch = start();
    watch.open_table(false);
    assert!(row(&watch, 1).on);
    watch.look(awake());
    assert!(!row(&watch, 1).on && !table(&watch).touched);
    // What the person has changed stays.
    let mut watch = start();
    watch.open_table(false);
    watch.change(&name(2, "Back"));
    watch.look(awake());
    assert!(row(&watch, 1).on && row(&watch, 2).name == "Back");
}

/// A choice by hand that does not fit is given up only by the person, whatever was plugged in before the table was opened.
#[test]
fn an_untouched_table_never_replaces_a_choice() {
    let mut watch = opened(pc(2, 2, Firmware::Socket), None);
    watch.change(&name(1, "Front left"));
    let kept = loaded(watch.keep());
    let other = || pc(2, 1, Firmware::Socket);
    let mut watch = Watch::start(other()).unwrap().with_kept(Some(kept));
    watch.look(with(other(), &[(false, 1)]));
    assert!(watch.keep().is_some() && watch.page().ask.unwrap().body.contains("your switches and names are gone"));
    watch.change(&Change::Open);
    assert!(watch.page().note.unwrap().detail.contains("Your choice is kept") && watch.keep().is_none());
    watch.change(&socket(2, false));
    assert!(watch.keep().unwrap().is_by_hand());
}

/// The keyboard is in a socket that was turned off before. Every place says so, and Continue asks once.
#[test]
fn a_keyboard_in_a_socket_that_is_off_is_told() {
    let empty = || several(vec![controller(PLACE, 1, &[1; 4], Firmware::Socket)]);
    let typing = || holding(empty(), 2, "Logitech Keyboard", DeviceKind::Keyboard);
    let mut watch = opened(empty(), None);
    watch.change(&socket(2, false));
    let kept = loaded(watch.keep());
    let page = kept.clone().if_it_fits(empty()).unwrap().page();
    assert_eq!((page.status.as_str(), page.rows.len(), page.found), ("Your own choice is used.", 3, 3));

    let page = kept.clone().if_it_fits(typing()).unwrap().page();
    assert_eq!((page.rows[0].title.as_str(), page.rows[0].detail.as_str(), page.rows[0].state), ("Port 2", "Logitech Keyboard is in it, but it is off in macOS.", State::Care));
    assert_eq!((page.status.as_str(), page.rows.len(), page.found), ("Something that you use is off in macOS.", 4, 3));
    assert!(page.automatic.is_some(), "Use Automatic asks here, before anything happens");

    let watch = opened(typing(), Some(kept));
    let shown = row(&watch, 2);
    assert_eq!((shown.care, shown.detail.as_str(), shown.note.as_deref()), (true, "Logitech Keyboard, now", Some("Off in macOS.")));
    assert_eq!(watch.page().live.title, "Port 2 is off in macOS");
    let ask = table(&watch).ask.unwrap();
    assert_eq!((ask.title.as_str(), ask.yes, ask.no), ("Leave these off in macOS?", "Leave Off", "Go Back"));
    // The person leaves it off. That is remembered, the map stays the same, and nobody asks again.
    let agreed = loaded(watch.keep());
    let mut again = opened(typing(), Some(agreed.clone()));
    assert!(asked(&again).is_empty() && !row(&again, 2).care && again.keep().is_none());
    again.change(&name(1, "Front"));
    assert!(asked(&again).is_empty());
    // Another one that is turned off now is asked for, and only that one. It was not off before, so it is no surprise.
    again.look(holding(typing(), 3, "Red Stick", DeviceKind::Drive));
    again.change(&socket(3, false));
    assert_eq!(asked(&again), [pair("Port 3", "Red Stick is in it")]);
    assert!(!row(&again, 3).care && table(&again).ask.unwrap().title == "Turn these off in macOS?");
    assert!(agreed.map.makes_the_same(&watch.kept().unwrap().map));
}

/// It had been used before the person turned it off, and then it is used again.
#[test]
fn a_socket_that_is_used_again_after_it_was_turned_off() {
    let empty = || several(vec![controller(PLACE, 1, &[1; 4], Firmware::Socket)]);
    let stick = || holding(empty(), 1, "Red Stick", DeviceKind::Drive);
    let mut watch = opened(stick(), None);
    watch.change(&socket(1, false));
    let kept = loaded(watch.keep());
    let mut again = opened(stick(), Some(kept.clone()));
    assert!(!row(&again, 1).care, "it is still the same stick");
    again.look(empty());
    assert!(!row(&again, 1).care);
    again.look(stick());
    assert!(row(&again, 1).care && row(&again, 1).said == "In use now, but it is off");
    again.look(empty());
    assert_eq!((row(&again, 1).care, row(&again, 1).detail.as_str()), (true, "Used after you turned it off"));
    // The table was opened after that.
    let mut watch = Watch::start(empty()).unwrap().with_kept(Some(kept));
    watch.look(stick());
    watch.look(empty());
    watch.open_table(false);
    assert!(row(&watch, 1).care);
}

/// The BIOS says nothing, and a mouse was there from the start, so it could be a chip. Then a stick goes in.
#[test]
fn only_a_plug_that_the_person_has_set_stays() {
    use hackbook_ports::UsbPlug;
    let empty = || several(vec![controller(PLACE, 1, &[1; 4], Firmware::Unknown)]);
    let mut watch = opened(holding(empty(), 1, "Mouse", DeviceKind::Mouse), None);
    assert_eq!(row(&watch, 1).plug, Plug::BuiltIn);
    watch.change(&name(2, "Back"));
    watch.change(&Change::Plug { place: at(3), plug: Plug::BuiltIn });
    let kept = loaded(watch.keep());
    let plugs = |kept: &Kept| kept.map.controllers[0].ports.iter().map(|port| port.plug).collect::<Vec<_>>();
    assert_eq!(plugs(&kept), [UsbPlug::Internal, UsbPlug::TypeAUsb2, UsbPlug::Internal, UsbPlug::TypeAUsb2]);
    let mut again = opened(empty(), Some(kept));
    for port in [1, 3] {
        again.look(holding(empty(), port, "Red Stick", DeviceKind::Drive));
        again.look(empty());
    }
    assert_eq!([1, 3].map(|port| row(&again, port).plug), [Plug::UsbA, Plug::BuiltIn]);
    // The table shows it, so Continue keeps it.
    assert_eq!(plugs(&again.keep().unwrap()), [UsbPlug::TypeAUsb2, UsbPlug::TypeAUsb2, UsbPlug::Internal, UsbPlug::TypeAUsb2]);
}

/// The system learns only later which halves belong together. Then a keyboard would be dead in a socket that looks alive.
#[test]
fn a_choice_with_only_a_fast_half_does_not_fit() {
    let whole = || several(vec![controller(PLACE, 1, &[2, 1], Firmware::Socket)]);
    let mut apart = whole();
    apart.controllers[0].ports.iter_mut().for_each(|port| port.peer = None);
    let mut watch = opened(apart, None);
    assert!(watch.change(&socket(1, false)));
    let kept = loaded(watch.keep());
    let mut watch = Watch::start(whole()).unwrap().with_kept(Some(kept));
    assert!(watch.page().note.is_some() && watch.told().sockets.iter().all(|one| one.in_macos == "works"));
    watch.open_table(false);
    assert!(row(&watch, 1).on && table(&watch).picture.used == 3);
}

#[test]
fn sockets_of_two_controllers_are_told_apart() {
    let mut scan = several(vec![controller(PLACE, 1, &[1, 1], Firmware::Socket), controller(card(3), 2, &[1, 1], Firmware::Socket)]);
    let empty = scan.clone();
    for one in &mut scan.controllers {
        one.ports[0].device = Some(Plugged { name: Some("Red Stick".into()), what: DeviceKind::Drive, ..Plugged::default() });
    }
    let mut watch = opened(empty.clone(), None);
    watch.look(scan);
    watch.look(empty.clone());
    for controller in [PLACE, card(3)] {
        watch.change(&Change::Socket { place: Place { controller, port: 1 }, on: false });
    }
    assert_eq!(asked(&watch), [pair("Port 1, controller 1", "Used before"), pair("Port 1, controller 2", "Used before")]);
    let page = loaded(watch.keep()).if_it_fits(empty).unwrap().page();
    assert_eq!(page.rows.iter().map(|row| row.title.as_str()).collect::<Vec<_>>(), ["Port 2, controller 1", "Port 2, controller 2"]);
}

/// Without numbers there is no check and no table, and still the person hears what became of the choice.
#[test]
fn a_choice_without_port_numbers_has_a_page_too() {
    let mut watch = opened(pc(1, 2, Firmware::Socket), None);
    watch.change(&socket(1, false));
    let page = loaded(watch.keep()).page_without_numbers().unwrap();
    assert!(page.fixed && page.enough && !page.skip && page.rows.is_empty());
    let note = page.note.unwrap();
    assert!(note.title == "Your own USB choice does not fit any more" && note.detail.contains("general set-up") && note.detail.contains("Your choice is kept"));
    let mut tried = Watch::start(pc(1, 2, Firmware::Socket)).unwrap();
    tried.look(with(pc(1, 2, Firmware::Socket), &[(true, 1)]));
    assert!(loaded(tried.keep()).page_without_numbers().is_none(), "nobody has chosen anything");
}
