//! What the person has tried, and which ports go into the map. `hand` has the rules for a choice by hand.

mod hand;

use std::collections::{BTreeMap, BTreeSet};

use hackbook_kexts::{is_name_of_apple, ControllerMatch, UsbMap, UsbMapController, UsbMapPort, UsbPlug, MAX_PORTS};
use hackbook_types::{PciAddress, PciId, UsbHostKind};
use serde::{Deserialize, Serialize};

use crate::read::{Behind, Controller, DeviceKind, Firmware, Plugged, Port, PortKey, Scan};

pub use hand::{Choice, HandController, HandRow, Locked, Place, Plug, Reach, Switch};

/// One check, from the first look at the ports to the map.
#[derive(Clone, Debug)]
pub struct PortCheck {
    now: Scan,
    /// Ports that had a device at the start and still have it.
    since_start: BTreeSet<PortKey>,
    /// Ports that had a device at any time.
    seen: BTreeSet<PortKey>,
    /// Ports that had a device on an earlier day.
    before: BTreeMap<PortKey, Spot>,
    /// Ports with a Bluetooth chip or a camera that the firmware calls built in. Such a chip goes away for a moment, with
    /// the key for airplane mode or while the PC wakes up, and nobody has plugged it in when it is back.
    chips: BTreeSet<PortKey>,
}

/// Ports that ever had something in them, so that nobody has to show them again. It names no device.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Used(Vec<UsedPort>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct UsedPort {
    controller: PciAddress,
    id: PciId,
    number: u8,
    spot: Spot,
}

/// Where a port is, as far as its use shows. If two looks do not agree, the smaller one is right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Spot {
    /// Somebody has plugged something in or pulled it out, or the firmware calls it a socket.
    Outside,
    /// Something was in it all the time. It can be a chip, or a mouse that nobody has touched.
    Unclear,
    BuiltIn,
}

/// A place where something can be plugged in, or a built-in device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Socket {
    /// Stays the same during one check.
    pub id: usize,
    pub kind: SocketKind,
    pub type_c: bool,
    /// Something was plugged in here, now or earlier.
    pub tried: bool,
    /// It has a fast half.
    pub usb3: bool,
    /// A fast device was seen here. If not, a slow stick was used, or the socket is slow.
    pub usb3_seen: bool,
    /// What is plugged in now. Only for the screen.
    pub device: Option<String>,
    /// What kind of device it is, if something is plugged in.
    pub what: Option<DeviceKind>,
    /// If it is a hub: everything behind it.
    pub behind: Vec<Behind>,
    pub in_use: bool,
    /// How many of the 15 ports it takes.
    pub ports: usize,
    pub controller: PciAddress,
    /// The numbers of these ports on the controller, the slow half first. Empty if they are not known.
    pub numbers: Vec<u8>,
}

impl Socket {
    /// What is behind the hub in here and was not there `before`. A device rather than another hub.
    pub fn new_behind(&self, before: &Socket) -> Option<&Behind> {
        let is_new = |one: &&Behind| before.behind.iter().all(|old| old.way != one.way);
        self.behind.iter().filter(is_new).max_by_key(|one| one.what != DeviceKind::Hub)
    }
}

/// What a map does with a socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InMap {
    Whole,
    OnlySlow,
    Off,
    /// macOS takes 15 ports of this controller, and nobody knows which.
    NotKnown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SocketKind {
    BuiltIn,
    Outside,
    /// The firmware calls it unused, or says nothing, and nothing was ever seen there.
    Unclear,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// `None` if no controller can get a map. The general set-up then stays.
    pub map: Option<UsbMap>,
    /// Sockets and built-in devices that lose a port because there are more than 15.
    pub left_out: Vec<usize>,
    /// Those of them that keep their slow half, so they still work.
    pub only_slow: Vec<usize>,
    /// Those of them that somebody can miss: in use now or before, or a socket by its name. Not an empty built-in place,
    /// and not a port that nobody knows anything about.
    pub missed: Vec<usize>,
    /// Places on a controller that has too many ports and gets no map. macOS takes 15 of them, and nobody knows which.
    pub unsure: Vec<usize>,
}

/// The ports of one place on one controller, the slow half first.
struct Group<'a> {
    controller: &'a Controller,
    ports: Vec<&'a Port>,
}

impl PortCheck {
    pub fn start(scan: Scan) -> Self {
        PortCheck::start_with(scan, &Used::default())
    }

    /// A check that knows which ports were in use on an earlier day.
    pub fn start_with(scan: Scan, before: &Used) -> Self {
        let used: BTreeSet<PortKey> = used(&scan).map(|port| port.key).collect();
        let known = scan.controllers.iter().flat_map(|controller| {
            let same = |old: &&UsedPort| old.controller == controller.place && old.id == controller.id;
            let old: BTreeMap<u8, Spot> = before.0.iter().filter(same).map(|old| (old.number, old.spot)).collect();
            controller.ports.iter().filter_map(move |port| Some((port.key, *old.get(&port.number?)?)))
        });
        let mut check = PortCheck { before: known.collect(), since_start: used.clone(), seen: used, chips: BTreeSet::new(), now: scan };
        check.find_chips();
        check
    }

    /// Something else in the same port shows that the firmware is wrong about it.
    fn find_chips(&mut self) {
        let mut chips = std::mem::take(&mut self.chips);
        for group in self.groups() {
            let built_in = group.says(Firmware::BuiltIn) && !group.says(Firmware::Socket);
            for port in &group.ports {
                let Some(device) = &port.device else { continue };
                if device.often_built_in && built_in {
                    chips.insert(port.key);
                } else {
                    chips.remove(&port.key);
                }
            }
        }
        self.chips = chips;
    }

    /// What is known now about the ports in use, together with what was known before. A port that somebody has used from
    /// the outside once is never built in again, except for a chip that an older Hackbook has taken for a stick. Controllers that are not there now are kept: a card can come back.
    pub fn used(&self, before: &Used) -> Used {
        let mut all: BTreeMap<_, UsedPort> = before.0.iter().map(|old| ((old.controller, old.id, old.number), *old)).collect();
        for group in self.groups() {
            let chip = group.any(&self.chips);
            let sure = chip || self.often_built_in(&group) || group.says(Firmware::BuiltIn);
            let spot = match self.rank(&group) {
                Rank::BuiltIn if sure => Spot::BuiltIn,
                Rank::BuiltIn => Spot::Unclear,
                _ => Spot::Outside,
            };
            for port in group.ports.iter().filter(|port| self.seen.contains(&port.key)) {
                let Some(number) = port.number else { continue };
                let new = UsedPort { controller: group.controller.place, id: group.controller.id, number, spot };
                all.entry((new.controller, new.id, number)).and_modify(|old| old.spot = if chip { spot } else { old.spot.min(spot) }).or_insert(new);
            }
        }
        Used(all.into_values().collect())
    }

    /// Takes a new look at the ports. Gives the sockets in which something is new, also behind a hub that was there already.
    pub fn update(&mut self, scan: Scan) -> Vec<usize> {
        let before: BTreeSet<PortKey> = used(&self.now).map(|port| port.key).collect();
        let hubs = behind_hubs(&self.now);
        for new in scan.controllers {
            match self.now.controllers.iter_mut().find(|old| old.place == new.place) {
                // A controller that is asleep or was reset shows fewer ports for a moment.
                Some(old) if new.ports.len() >= old.ports.len() => *old = new,
                Some(_) => {}
                None => self.now.controllers.push(new),
            }
        }
        let after: BTreeSet<PortKey> = used(&self.now).map(|port| port.key).collect();
        self.since_start.retain(|key| after.contains(key));
        self.seen.extend(&after);
        self.find_chips();
        let mut fresh: BTreeSet<PortKey> = after.difference(&before).copied().collect();
        fresh.extend(behind_hubs(&self.now).difference(&hubs).map(|(port, _)| *port));
        self.groups().iter().enumerate().filter(|(_, group)| group.any(&fresh)).map(|(id, _)| id).collect()
    }

    pub fn sockets(&self) -> Vec<Socket> {
        self.groups().iter().enumerate().map(|(id, group)| self.socket(id, group)).collect()
    }

    /// A controller has more ports than macOS uses, so the check is worth the time.
    pub fn too_many(&self) -> bool {
        self.mine().any(|controller| controller.kind == UsbHostKind::Xhci && controller.ports.len() > MAX_PORTS)
    }

    /// The most ports on one controller.
    pub fn most_ports(&self) -> usize {
        self.mine().map(|controller| controller.ports.len()).max().unwrap_or_default()
    }

    /// The most ports on a controller that has too many and gets no map. Trying its sockets does not help.
    pub fn unmapped(&self) -> Option<usize> {
        self.mine().filter(|controller| self.is_unmapped(controller)).map(|controller| controller.ports.len()).max()
    }

    fn is_unmapped(&self, controller: &Controller) -> bool {
        controller.kind == UsbHostKind::Xhci && controller.ports.len() > MAX_PORTS && !(numbered(controller) && self.matcher(controller).is_some())
    }

    /// False if the firmware doesn't number the ports, so that no map can be made.
    pub fn can_map(&self) -> bool {
        self.mine().any(numbered)
    }

    /// The firmware names the sockets and each of them works, so nobody has to try anything. Some may have lost their fast
    /// half: see `Outcome::only_slow`. A controller whose ports all fit needs no names: it keeps every port. For one that gets
    /// no map, see `unmapped`.
    pub fn sure(&self) -> bool {
        let names = |controller: &Controller| controller.ports.iter().any(|port| port.firmware == Firmware::Socket);
        self.can_map()
            && self.mine().filter(|controller| numbered(controller) && !self.is_unmapped(controller)).all(|controller| controller.ports.len() <= MAX_PORTS || names(controller))
            && {
                let (sockets, outcome) = (self.sockets(), self.outcome(false));
                outcome.left_out.iter().all(|id| outcome.only_slow.contains(id) || (sockets[*id].kind == SocketKind::BuiltIn && !sockets[*id].in_use))
            }
    }

    /// macOS has a map of its own for a controller with such a name.
    pub fn apple_names(&self) -> bool {
        self.mine().filter_map(|controller| controller.acpi.as_ref()).any(is_name_of_apple)
    }

    /// `all_tried`: the person says that every socket was tried. Only then are ports left out
    /// that the firmware calls unused.
    pub fn outcome(&self, all_tried: bool) -> Outcome {
        let mut map = UsbMap::default();
        let (mut left_out, mut only_slow, mut missed) = (Vec::new(), Vec::new(), Vec::new());
        let groups = self.groups();
        for controller in self.mine() {
            let Some(matcher) = self.matcher(controller) else { continue };
            if !numbered(controller) {
                map.open.push(matcher);
                continue;
            }
            let mut wanted: Vec<(Turn, Rank, usize, &Port, &Group)> = groups
                .iter()
                .enumerate()
                .filter(|(_, group)| group.controller.place == controller.place)
                .flat_map(|(id, group)| {
                    let rank = self.rank(group);
                    // The slow half comes first, so it is the one that stays.
                    group.ports.iter().enumerate().map(move |(half, port)| (rank.turn(half), rank, id, *port, group))
                })
                .filter(|(_, rank, ..)| !(all_tried && *rank == Rank::Unused))
                .collect();
            wanted.sort_by_key(|(turn, _, id, ..)| (*turn, *id));
            let mut ports = Vec::new();
            for (at, (_, rank, id, port, group)) in wanted.into_iter().enumerate() {
                if let Some(index) = port.number.filter(|_| at < MAX_PORTS) {
                    ports.push(UsbMapPort { index, speed: port.speed, plug: self.plug(group), used_in_check: group.any(&self.seen) || self.known(group).is_some() });
                } else if rank != Rank::Unused && !left_out.contains(&id) {
                    left_out.push(id);
                    if rank.is_missed() {
                        missed.push(id);
                    }
                    // Its slow half has come before, so it is in the map if this port is not that half.
                    if !group.ports[0].key.usb3 && group.ports[0].key != port.key {
                        only_slow.push(id);
                    }
                }
            }
            if ports.is_empty() {
                map.open.push(matcher);
            } else {
                ports.sort_by_key(|port| port.index);
                map.controllers.push(UsbMapController { matcher, xhci: controller.kind == UsbHostKind::Xhci, ports });
            }
        }
        left_out.sort_unstable();
        only_slow.sort_unstable();
        missed.sort_unstable();
        let unsure = groups.iter().enumerate().filter(|(_, group)| self.is_unmapped(group.controller)).map(|(id, _)| id).collect();
        map.left_out = missed.len();
        map.apple_names = self.apple_names();
        Outcome { map: Some(map).filter(|map| !map.controllers.is_empty()), left_out, only_slow, missed, unsure }
    }

    /// `Outcome::missed` for a map from before, which `tried` sockets and built-in devices were found for. An older Hackbook
    /// counted places that nobody can miss.
    pub fn missed_in(&self, map: &UsbMap, tried: usize) -> usize {
        let (mut known, mut missed) = (0, 0);
        for group in self.groups() {
            let Some(old) = self.matcher(group.controller).and_then(|own| map.controllers.iter().find(|old| old.matcher == own)) else { continue };
            let kept: Vec<&UsbMapPort> = group.ports.iter().filter_map(|port| old.ports.iter().find(|kept| port.number == Some(kept.index))).collect();
            let used = kept.iter().any(|port| port.used_in_check);
            known += usize::from(used);
            missed += usize::from((used || group.says(Firmware::Socket)) && kept.len() < group.ports.len());
        }
        // One that was tried and has no port at all leaves no other trace.
        missed + tried.saturating_sub(known)
    }

    /// What this map does with each socket, in the order of `sockets`.
    pub fn in_map(&self, map: &UsbMap) -> Vec<InMap> {
        self.groups().iter().map(|group| {
            let own = self.matcher(group.controller).and_then(|own| map.controllers.iter().find(|one| one.matcher == own));
            let Some(own) = own else {
                return if self.is_unmapped(group.controller) { InMap::NotKnown } else { InMap::Whole };
            };
            let on = |port: &&&Port| own.ports.iter().any(|kept| port.number == Some(kept.index));
            match group.ports.iter().filter(on).count() {
                0 => InMap::Off,
                n if n == group.ports.len() => InMap::Whole,
                _ => InMap::OnlySlow,
            }
        }).collect()
    }

    /// A map from before still belongs to this PC: its controllers and ports are all there. New
    /// firmware settings or a new card can change them. If the system knows only now which halves belong together, a map can
    /// have a socket with nothing but its fast half, and a keyboard would be dead there.
    pub fn still_fits(&self, map: &UsbMap) -> bool {
        let mine: Vec<(ControllerMatch, &Controller)> = self.mine().filter_map(|c| Some((self.matcher(c)?, c))).collect();
        let named = map.controllers.iter().map(|controller| &controller.matcher).chain(&map.open);
        !map.controllers.is_empty()
            && named.count() == mine.len()
            && map.open.iter().all(|matcher| mine.iter().any(|(own, _)| own == matcher))
            && map.controllers.iter().all(|old| {
                let Some((_, now)) = mine.iter().find(|(own, _)| *own == old.matcher) else { return false };
                let has = |port: &Port| old.ports.iter().any(|kept| port.number == Some(kept.index));
                numbered(now)
                    && old.ports.iter().all(|port| now.ports.iter().any(|p| p.number == Some(port.index) && p.speed == port.speed))
                    && groups(now).iter().all(|group| group.ports[0].key.usb3 || has(group.ports[0]) || !group.fast().any(has))
            })
    }

    /// Controllers in docks come and go, and are not part of this PC.
    fn mine(&self) -> impl Iterator<Item = &Controller> {
        self.now.controllers.iter().filter(|controller| !controller.removable)
    }

    fn groups(&self) -> Vec<Group<'_>> {
        self.mine().flat_map(groups).collect()
    }

    fn socket(&self, id: usize, group: &Group) -> Socket {
        let devices: Vec<&Plugged> = group.ports.iter().filter_map(|port| port.device.as_ref()).collect();
        let fast = |port: &&&Port| port.key.usb3;
        Socket {
            id,
            kind: match self.rank(group) {
                Rank::BuiltIn | Rank::EmptyBuiltIn => SocketKind::BuiltIn,
                Rank::Tried | Rank::Before | Rank::Socket => SocketKind::Outside,
                Rank::Unknown | Rank::Unused => SocketKind::Unclear,
            },
            type_c: group.type_c(),
            tried: group.any(&self.seen) || self.known(group).is_some(),
            usb3: group.ports.iter().any(|port| port.key.usb3),
            usb3_seen: group.ports.iter().filter(fast).any(|port| self.seen.contains(&port.key)),
            device: devices.iter().find_map(|device| device.name.clone()),
            what: devices.iter().map(|device| device.what).min(),
            behind: devices.iter().flat_map(|device| device.behind.clone()).collect(),
            in_use: !devices.is_empty(),
            ports: group.ports.len(),
            controller: group.controller.place,
            numbers: group.ports.iter().filter_map(|port| port.number).collect(),
        }
    }

    fn rank(&self, group: &Group) -> Rank {
        let says = |firmware| group.says(firmware);
        if group.any(&self.chips) {
            return Rank::BuiltIn;
        }
        if group.any(&self.seen) {
            let stayed = group.any(&self.since_start);
            // A device that arrived during the check was plugged in, whatever the firmware says.
            let fixed = !says(Firmware::Socket) || self.often_built_in(group);
            return if stayed && fixed && self.known(group) != Some(Spot::Outside) { Rank::BuiltIn } else { Rank::Tried };
        }
        if let Some(spot) = self.known(group) {
            return if spot == Spot::BuiltIn { Rank::BuiltIn } else { Rank::Before };
        }
        if says(Firmware::Socket) {
            Rank::Socket
        } else if says(Firmware::BuiltIn) {
            Rank::EmptyBuiltIn
        } else if says(Firmware::Unknown) {
            Rank::Unknown
        } else {
            Rank::Unused
        }
    }

    /// Something was in here on an earlier day.
    fn known(&self, group: &Group) -> Option<Spot> {
        group.ports.iter().filter_map(|port| self.before.get(&port.key)).copied().min()
    }

    /// A Bluetooth chip or a camera that was there from the start and never went away.
    fn often_built_in(&self, group: &Group) -> bool {
        group.ports.iter().any(|port| self.since_start.contains(&port.key) && port.device.as_ref().is_some_and(|d| d.often_built_in))
    }

    fn plug(&self, group: &Group) -> UsbPlug {
        group.connector(self.likely_plug(group))
    }

    fn likely_plug(&self, group: &Group) -> Plug {
        match self.rank(group) {
            Rank::BuiltIn | Rank::EmptyBuiltIn => Plug::BuiltIn,
            _ if group.type_c() => Plug::UsbC,
            _ => Plug::UsbA,
        }
    }

    /// How macOS finds the controller again.
    fn matcher(&self, controller: &Controller) -> Option<ControllerMatch> {
        let place = controller.place;
        // Everything on bus 0 has the same place in every system.
        if place.segment == 0 && place.bus == 0 {
            return Some(ControllerMatch::Place(place.bus, place.device, place.function));
        }
        let name = |c: &Controller| c.acpi.as_ref().and_then(|path| path.as_str().rsplit(['.', '\\']).next()).map(str::to_owned);
        let others = || self.now.controllers.iter().filter(|other| other.place != place);
        if let (Some(path), Some(own)) = (&controller.acpi, name(controller)) {
            if others().all(|other| name(other).as_ref() != Some(&own)) {
                return Some(ControllerMatch::AcpiName(path.clone()));
            }
        }
        others().all(|other| other.id != controller.id).then_some(ControllerMatch::PciId { id: controller.id, subsystem: controller.subsystem })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rank {
    BuiltIn,
    /// In use now, or tried in this check.
    Tried,
    /// In use on an earlier day.
    Before,
    Socket,
    EmptyBuiltIn,
    Unknown,
    Unused,
}

/// The order in which ports get a place among the 15.
type Turn = (u8, usize);

impl Rank {
    const fn is_missed(self) -> bool {
        matches!(self, Rank::BuiltIn | Rank::Tried | Rank::Before | Rank::Socket)
    }

    /// What is in use comes first, with all its halves. The slow halves of all other sockets come before their fast ones:
    /// then each of them works at least. The fast ones begin with the sockets that were in use before.
    fn turn(self, half: usize) -> Turn {
        match (self, half) {
            (Rank::BuiltIn, _) => (0, 0),
            (Rank::Tried, _) => (1, 0),
            (Rank::Before, 0) => (2, 0),
            (Rank::Socket, 0) => (3, 0),
            (Rank::Before, half) => (4, half),
            (Rank::Socket, half) => (5, half),
            (Rank::EmptyBuiltIn, half) => (6, half),
            (Rank::Unknown, half) => (7, half),
            (Rank::Unused, half) => (8, half),
        }
    }
}

fn used(scan: &Scan) -> impl Iterator<Item = &Port> {
    scan.controllers.iter().flat_map(|controller| &controller.ports).filter(|port| port.device.is_some())
}

/// The ways to everything behind a hub, with the port of the hub.
fn behind_hubs(scan: &Scan) -> BTreeSet<(PortKey, Vec<u8>)> {
    used(scan).flat_map(|port| port.device.iter().flat_map(|device| &device.behind).map(|one| (port.key, one.way.clone()))).collect()
}

/// Every port has a number of its own. Without that, a map would switch off the wrong ones.
fn numbered(controller: &Controller) -> bool {
    let numbers: BTreeSet<u8> = controller.ports.iter().filter_map(|port| port.number).collect();
    controller.kind == UsbHostKind::Xhci && controller.complete && !numbers.is_empty() && numbers.len() == controller.ports.len()
}

impl Group<'_> {
    fn any(&self, keys: &BTreeSet<PortKey>) -> bool {
        self.ports.iter().any(|port| keys.contains(&port.key))
    }

    fn says(&self, firmware: Firmware) -> bool {
        self.ports.iter().any(|port| port.firmware == firmware)
    }

    fn fast(&self) -> impl Iterator<Item = &Port> {
        self.ports.iter().copied().filter(|port| port.key.usb3)
    }

    /// Apple's number for the plug. The person can't choose it whole, because the halves of the socket decide the rest.
    fn connector(&self, plug: Plug) -> UsbPlug {
        match (plug, self.fast().count()) {
            (Plug::BuiltIn, _) => UsbPlug::Internal,
            (Plug::UsbC, 0) => UsbPlug::TypeCUsb2,
            (Plug::UsbC, 1) => UsbPlug::TypeCWithSwitch,
            (Plug::UsbC, _) => UsbPlug::TypeCWithoutSwitch,
            (Plug::UsbA, 0) => UsbPlug::TypeAUsb2,
            (Plug::UsbA, _) => UsbPlug::TypeAUsb3,
        }
    }

    /// Two fast halves are the two sides of a plug that can be turned around.
    fn type_c(&self) -> bool {
        self.ports.iter().any(|port| port.type_c) || self.ports.iter().filter(|port| port.key.usb3).count() > 1
    }
}

/// Puts the ports of one socket together.
fn groups(controller: &Controller) -> Vec<Group<'_>> {
    let mut groups: Vec<Group> = Vec::new();
    // `usb3: false` sorts first, so the slow half opens the group.
    for port in &controller.ports {
        let partner = groups.iter_mut().find(|group| {
            let [first] = group.ports.as_slice() else { return false };
            // Both sides have to agree, as the kernel always writes it.
            port.key.usb3 && !first.key.usb3 && port.peer == Some(first.key) && first.peer == Some(port.key)
        });
        match partner {
            Some(group) => group.ports.push(port),
            None => groups.push(Group { controller, ports: vec![port] }),
        }
    }
    // A Type-C socket without a switch has a second fast port, and only the place shows it.
    let mut places: BTreeMap<u32, usize> = BTreeMap::new();
    for port in &controller.ports {
        if let Some(location) = port.location {
            *places.entry(location).or_default() += 1;
        }
    }
    let lone = |group: &Group| match group.ports.as_slice() {
        [port] if port.key.usb3 && port.firmware == Firmware::Socket => {
            port.location.filter(|location| places.get(location) == Some(&3))
        }
        _ => None,
    };
    let (mut whole, seconds): (Vec<Group>, Vec<Group>) = groups.into_iter().partition(|group| lone(group).is_none());
    for second in seconds {
        let location = lone(&second);
        let home = whole.iter_mut().find(|group| {
            group.ports.len() == 2 && group.ports.iter().all(|port| port.location == location && port.firmware == Firmware::Socket)
        });
        match home {
            Some(group) => group.ports.extend(second.ports),
            None => whole.push(second),
        }
    }
    whole
}
