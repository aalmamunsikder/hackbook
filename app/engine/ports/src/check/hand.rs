//! The person chooses the ports. The rules that keep the map usable are here and not in the window: never more than 15
//! ports on a controller, never none, and no socket with only its fast half.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_kexts::{ControllerMatch, UsbMap, UsbMapController, UsbMapPort, MAX_PORTS};
use hackbook_types::{PciAddress, PciId, UsbHostKind};
use serde::{Deserialize, Serialize};

use super::{numbered, Group, PortCheck, Rank, Socket, SocketKind};
use crate::read::Controller;

/// A port by its number on its controller. A socket has the number of its slow half. This stays the same when other
/// sockets come or go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Place {
    pub controller: PciAddress,
    pub port: u8,
}

/// The plug of a socket, as a person sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Plug {
    UsbA,
    UsbC,
    BuiltIn,
}

/// What the person has chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    /// Every port that is on, each half by its own number.
    on: BTreeSet<Place>,
    /// The plugs that the person has set. The others follow what was seen.
    plugs: BTreeMap<Place, Plug>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandController {
    pub place: PciAddress,
    pub id: PciId,
    /// How a map finds it. This stays the same if a new card moves the controller to another place.
    pub matcher: Option<ControllerMatch>,
    pub reach: Reach,
    /// How many of the 15 ports are taken.
    pub used: usize,
    /// Sorted by the number of the port. Empty if nobody can choose here.
    pub rows: Vec<HandRow>,
}

/// Whether the person can choose the ports of a controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Open,
    /// The ports have no numbers, or nothing names the controller for certain.
    CantTell,
    /// Older than USB 3. macOS uses all of its ports.
    Old,
}

/// One socket, or a built-in device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandRow {
    pub place: Place,
    pub socket: Socket,
    /// The firmware calls it unused, and nothing was ever seen there.
    pub unused: bool,
    pub plug: Plug,
    /// `None` if the socket has no such half.
    pub usb2: Option<Switch>,
    pub usb3: Option<Switch>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    pub on: bool,
    /// Why it can't be changed now.
    pub locked: Option<Locked>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locked {
    NoRoom { needs: usize, free: usize },
    /// A controller without any port would use all of them, as if there was no map.
    LastPort,
}

impl HandRow {
    pub fn is_on(&self) -> bool {
        self.usb2.or(self.usb3).is_some_and(|half| half.on)
    }

    /// It has a fast half, and that is off although the socket is on.
    pub fn is_slower(&self) -> bool {
        self.is_on() && self.usb3.is_some_and(|half| !half.on)
    }
}

impl Choice {
    /// The plug that the person has set. `None` if it only follows what was seen.
    pub fn plug(&self, place: Place) -> Option<Plug> {
        self.plugs.get(&place).copied()
    }

    fn used(&self, controller: PciAddress) -> usize {
        self.on.iter().filter(|port| port.controller == controller).count()
    }

    fn free(&self, controller: PciAddress) -> usize {
        MAX_PORTS.saturating_sub(self.used(controller))
    }

    /// Turns all of them on, or none if there is not enough room.
    fn add(&mut self, controller: PciAddress, ports: &[Place]) -> bool {
        let missing = self.missing(ports);
        let fits = missing.len() <= self.free(controller);
        if fits {
            self.on.extend(missing);
        }
        fits
    }

    fn missing(&self, ports: &[Place]) -> Vec<Place> {
        ports.iter().filter(|port| !self.on.contains(port)).copied().collect()
    }

    fn has_all(&self, ports: &[Place]) -> bool {
        self.missing(ports).is_empty()
    }
}

impl Group<'_> {
    fn place(&self) -> Option<Place> {
        self.places().first().copied()
    }

    /// All its ports, the slow half first.
    fn places(&self) -> Vec<Place> {
        self.ports.iter().filter_map(|port| Some(Place { controller: self.controller.place, port: port.number? })).collect()
    }

    fn has_slow(&self) -> bool {
        self.ports.first().is_some_and(|port| !port.key.usb3)
    }

    /// The fast halves, without the slow one.
    fn fast_places(&self) -> Vec<Place> {
        self.places().split_off(usize::from(self.has_slow()))
    }
}

impl PortCheck {
    fn is_open(&self, controller: &Controller) -> bool {
        numbered(controller) && self.matcher(controller).is_some()
    }

    fn open(&self) -> impl Iterator<Item = &Controller> {
        self.mine().filter(|controller| self.is_open(controller))
    }

    /// The sockets of one controller.
    fn groups_of(&self, controller: PciAddress) -> Vec<Group<'_>> {
        self.groups().into_iter().filter(|group| group.controller.place == controller).collect()
    }

    /// The socket with this number, if the person can choose it.
    fn group_at(&self, place: Place) -> Option<Group<'_>> {
        self.groups().into_iter().find(|group| self.is_open(group.controller) && group.place() == Some(place))
    }

    /// The automatic choice, without the ports that the firmware calls unused.
    pub fn start_choice(&self) -> Choice {
        let mut choice = Choice::default();
        self.fill(&mut choice);
        choice
    }

    /// Gives every controller without a port the ports of the start. A controller can come a moment later, or one that was
    /// asleep can wake up.
    pub fn fill(&self, choice: &mut Choice) {
        for controller in self.open().filter(|controller| choice.used(controller.place) == 0).collect::<Vec<_>>() {
            // If the firmware calls every port of a controller unused, it is wrong about some of them.
            let ports = self.automatic(controller, true).or_else(|| self.automatic(controller, false));
            choice.on.extend(ports.unwrap_or_default());
            if self.drop_halves(choice, controller.place) {
                let groups = self.groups_of(controller.place);
                let is_unused = |group: &&Group| self.rank(group) == Rank::Unused;
                let all_unused = groups.iter().all(|group| is_unused(&group));
                self.add_in_turn(choice, groups.iter().filter(|group| all_unused || !is_unused(group)).collect());
            }
        }
    }

    /// Half of a fast half helps nobody, and neither does a fast half without its slow one. True if a place is free now.
    fn drop_halves(&self, choice: &mut Choice, controller: PciAddress) -> bool {
        let before = choice.used(controller);
        for group in self.groups_of(controller) {
            if group.has_slow() && !choice.has_all(&group.places()) {
                group.fast_places().iter().for_each(|port| _ = choice.on.remove(port));
            }
        }
        choice.used(controller) < before
    }

    /// First each of these sockets works, and then as many as possible are fast. The ones in use come first.
    fn add_in_turn(&self, choice: &mut Choice, mut groups: Vec<&Group>) {
        groups.sort_by_key(|group| self.rank(group).turn(0));
        groups.iter().for_each(|group| _ = choice.add(group.controller.place, &group.places()[..1]));
        for group in groups {
            if group.place().is_some_and(|place| choice.on.contains(&place)) {
                choice.add(group.controller.place, &group.places());
            }
        }
    }

    fn automatic(&self, controller: &Controller, without_unused: bool) -> Option<Vec<Place>> {
        let matcher = self.matcher(controller)?;
        let own = self.outcome(without_unused).map?.controllers.into_iter().find(|one| one.matcher == matcher)?;
        Some(own.ports.iter().map(|port| Place { controller: controller.place, port: port.index }).collect())
    }

    /// What the person has chosen before, from the map and the plugs that were kept.
    pub fn choice_from(&self, map: &UsbMap, plugs: impl IntoIterator<Item = (Place, Plug)>) -> Choice {
        let mut choice = Choice::default();
        for controller in self.open() {
            let matcher = self.matcher(controller);
            let Some(old) = map.controllers.iter().find(|old| Some(&old.matcher) == matcher.as_ref()) else { continue };
            let is_there = |index: u8| controller.ports.iter().any(|port| port.number == Some(index));
            choice.on.extend(old.ports.iter().filter(|port| is_there(port.index)).take(MAX_PORTS).map(|port| Place { controller: controller.place, port: port.index }));
            self.drop_halves(&mut choice, controller.place);
        }
        choice.plugs = plugs.into_iter().filter(|(place, _)| self.group_at(*place).is_some()).collect();
        self.fill(&mut choice);
        choice
    }

    /// The start from the map of sockets that were tried. Such a map fills its free places with ports that the firmware calls
    /// unused, and nobody has chosen those.
    pub fn choice_from_tried(&self, map: &UsbMap) -> Choice {
        let mut choice = self.choice_from(map, []);
        for controller in self.open() {
            let unused: BTreeSet<Place> = self.groups_of(controller.place).iter().filter(|group| self.rank(group) == Rank::Unused).flat_map(Group::places).collect();
            let some_stay = choice.on.iter().any(|port| port.controller == controller.place && !unused.contains(port));
            choice.on.retain(|port| !some_stay || !unused.contains(port));
        }
        choice
    }

    /// Everything that the person can choose, and the controllers where nobody can.
    pub fn places(&self, choice: &Choice) -> Vec<HandController> {
        let mut all: Vec<HandController> = Vec::new();
        for controller in self.mine().filter(|controller| !controller.ports.is_empty()) {
            let reach = match controller.kind {
                _ if self.is_open(controller) => Reach::Open,
                UsbHostKind::Uhci | UsbHostKind::Ohci | UsbHostKind::Ehci => Reach::Old,
                _ => Reach::CantTell,
            };
            all.push(HandController { place: controller.place, id: controller.id, matcher: self.matcher(controller), reach, used: choice.used(controller.place), rows: Vec::new() });
        }
        for (id, group) in self.groups().iter().enumerate() {
            let home = all.iter_mut().find(|one| one.reach == Reach::Open && one.place == group.controller.place);
            if let Some((home, row)) = home.zip(self.row(choice, id, group)) {
                home.rows.push(row);
            }
        }
        all.iter_mut().for_each(|controller| controller.rows.sort_by_key(|row| row.place));
        all
    }

    fn row(&self, choice: &Choice, id: usize, group: &Group) -> Option<HandRow> {
        let (place, ports, fast) = (group.place()?, group.places(), group.fast_places());
        let is_last = choice.on.iter().filter(|port| port.controller == place.controller).all(|port| ports.contains(port));
        // `turns_all_off`: without this half, nothing of the socket is on.
        let switch = |half: &[Place], needed: &[Place], turns_all_off: bool| {
            let (needs, free) = (choice.missing(needed).len(), choice.free(place.controller));
            let on = choice.has_all(half);
            let locked = match on {
                true => (turns_all_off && is_last).then_some(Locked::LastPort),
                false => (needs > free).then_some(Locked::NoRoom { needs, free }),
            };
            Switch { on, locked }
        };
        Some(HandRow {
            place,
            socket: self.socket(id, group),
            unused: self.rank(group) == Rank::Unused,
            plug: self.plug_of(choice, group),
            usb2: group.has_slow().then(|| switch(&ports[..1], &ports[..1], true)),
            // The fast half brings the slow one with it.
            usb3: (!fast.is_empty()).then(|| switch(&fast, &ports, !group.has_slow())),
        })
    }

    fn plug_of(&self, choice: &Choice, group: &Group) -> Plug {
        let own = group.place().and_then(|place| choice.plug(place));
        own.unwrap_or_else(|| self.likely_plug(group))
    }

    /// Turns a socket on, with its fast half if there is room, or off with everything. False if that is not possible.
    pub fn turn_socket(&self, choice: &mut Choice, place: Place, on: bool) -> bool {
        let Some(group) = self.group_at(place) else { return false };
        let ports = group.places();
        if on {
            // One that is on already stays as it is.
            return choice.on.contains(&place) || choice.add(place.controller, &ports) || choice.add(place.controller, &ports[..1]);
        }
        let mut rest = choice.clone();
        ports.iter().for_each(|port| _ = rest.on.remove(port));
        let stays = rest.used(place.controller) > 0;
        if stays {
            *choice = rest;
        }
        stays
    }

    /// Turns the fast half on, and the slow one with it, or only the fast one off. False if that is not possible.
    pub fn turn_fast(&self, choice: &mut Choice, place: Place, on: bool) -> bool {
        let Some(group) = self.group_at(place).filter(|group| !group.fast_places().is_empty()) else { return false };
        if on {
            return choice.add(place.controller, &group.places());
        }
        if !group.has_slow() {
            return self.turn_socket(choice, place, false);
        }
        group.fast_places().iter().for_each(|port| _ = choice.on.remove(port));
        true
    }

    pub fn set_plug(&self, choice: &mut Choice, place: Place, plug: Plug) -> bool {
        let there = self.group_at(place).is_some();
        if there {
            choice.plugs.insert(place, plug);
        }
        there
    }

    /// The switches of the start. The plugs stay.
    pub fn all_that_fit(&self, choice: &Choice) -> Choice {
        Choice { plugs: choice.plugs.clone(), ..self.start_choice() }
    }

    /// Only the sockets that were ever in use, and the built-in devices. A controller on which nothing was ever seen stays
    /// as it is: nobody has tried it yet.
    pub fn only_used(&self, choice: &Choice) -> Choice {
        let mut next = choice.clone();
        for controller in self.open() {
            let groups = self.groups_of(controller.place);
            let was_used = |group: &Group| group.any(&self.seen) || self.known(group).is_some();
            if !groups.iter().any(was_used) {
                continue;
            }
            let wanted: Vec<&Group> = groups.iter().filter(|group| was_used(group) || self.plug_of(choice, group) == Plug::BuiltIn).collect();
            next.on.retain(|port| port.controller != controller.place);
            self.add_in_turn(&mut next, wanted);
        }
        next
    }

    /// The map for the startup files.
    pub fn map_of(&self, choice: &Choice) -> Option<UsbMap> {
        let mut map = UsbMap { apple_names: self.apple_names(), by_hand: true, ..UsbMap::default() };
        for controller in self.mine() {
            let Some(matcher) = self.matcher(controller) else { continue };
            let mut ports = Vec::new();
            for group in self.groups_of(controller.place).iter().filter(|_| self.is_open(controller)) {
                let plug = group.connector(self.plug_of(choice, group));
                let used_in_check = self.socket(0, group).tried;
                let is_on = |index: u8| choice.on.contains(&Place { controller: controller.place, port: index });
                ports.extend(group.ports.iter().filter_map(|port| Some(UsbMapPort { index: port.number.filter(|index| is_on(*index))?, speed: port.speed, plug, used_in_check })));
            }
            if ports.is_empty() {
                map.open.push(matcher);
            } else {
                ports.sort_by_key(|port| port.index);
                map.controllers.push(UsbMapController { matcher, xhci: controller.kind == UsbHostKind::Xhci, ports });
            }
        }
        Some(map).filter(|map| !map.controllers.is_empty())
    }
}

impl HandRow {
    /// Something that is plugged in is in here, or was. A chip in the PC is not plugged in by anybody.
    pub fn was_plugged(&self) -> bool {
        self.socket.tried && self.socket.kind == SocketKind::Outside
    }
}
