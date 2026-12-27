//! The table in which the person chooses the USB ports. What is possible is decided in `hackbook-ports`, and here are the
//! words. The window draws exactly this and makes no texts of its own.

use super::{plural, Line, Own, Row, State, Watch};
use hackbook_ports::{Behind, Choice, ControllerMatch, DeviceKind, HandController, HandRow, Locked, Place, Plug, PortCheck, Reach, Socket, SocketKind, Switch, UsbMap, MAX_PORTS};
use hackbook_types::{PciAddress, PciId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The names have to fit into one line of the table.
const LONGEST_NAME: usize = 30;

/// One change by the person. The values say how it should be, so the same change twice does no harm.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Change {
    /// Shows the table.
    Open,
    /// The switch for USB 2, and for a socket that has only USB 2.
    Socket { place: Place, on: bool },
    /// The switch for USB 3.
    Fast { place: Place, on: bool },
    Plug { place: Place, plug: Plug },
    /// An empty name brings back the usual one.
    Name { place: Place, name: String },
    AllThatFit,
    OnlyUsed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Table {
    pub picture: Picture,
    pub controllers: Vec<ControllerTable>,
    /// The row that lights up, because something was plugged in there last.
    pub lit: Option<Place>,
    pub plugs: Vec<Entry<Plug>>,
    pub select: Vec<Entry<Select>>,
    /// The way back. `ask` is the question before it, if there is something to lose.
    pub automatic: Automatic,
    /// To ask at Continue, because something that is in use would be off.
    pub ask: Option<Sheet>,
    pub longest_name: usize,
    /// The person has changed something that is not saved yet.
    pub touched: bool,
}

/// The 15 places of one controller.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Picture {
    pub used: usize,
    pub of: usize,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ControllerTable {
    pub title: String,
    pub detail: String,
    pub rows: Vec<TableRow>,
    pub unused: Option<Unused>,
    /// Nobody can choose here, and this says why. There are no rows then.
    pub closed: Option<Line>,
}

/// The closed part at the end of a table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unused {
    pub title: String,
    pub detail: String,
    /// Only seen when the part is open.
    pub note: String,
    pub rows: Vec<TableRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TableRow {
    /// Goes back with every change of this row.
    pub place: Place,
    pub name: String,
    /// The person has given it this name.
    pub named: bool,
    pub detail: String,
    /// One more thing to know, such as that it is slower.
    pub note: Option<String>,
    pub seen: Seen,
    /// The sign in words, for a screen reader.
    pub said: String,
    /// It is off, but it was in use after the person had turned it off.
    pub care: bool,
    pub on: bool,
    pub plug: Plug,
    /// `None` if the socket has no such half.
    pub usb2: Option<TableSwitch>,
    pub usb3: Option<TableSwitch>,
    pub lit: bool,
    /// The label of a button in the row. It is the same as the switch for USB 2.
    pub offer: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Seen {
    Now,
    /// On an earlier day, or before it was pulled out.
    Before,
    Nothing,
    /// A chip in the PC.
    BuiltIn,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TableSwitch {
    pub on: bool,
    /// Why it can't be changed now.
    pub locked: Option<Line>,
}

/// One entry of a menu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry<T> {
    pub id: T,
    pub title: &'static str,
    pub detail: &'static str,
    pub ask: Option<Sheet>,
}

/// What an entry of the menu Select does: the `do` of its change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Select {
    AllThatFit,
    OnlyUsed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Automatic {
    pub title: &'static str,
    pub ask: Option<Sheet>,
}

/// A question. `no` is the safe answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Sheet {
    pub title: String,
    pub body: String,
    pub rows: Vec<Line>,
    pub notes: Vec<String>,
    pub yes: &'static str,
    pub no: &'static str,
}

/// What is kept about a socket beside the map. It names no device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocketName {
    controller: PciAddress,
    /// How the map finds the controller, because a new card can move it to another place.
    #[serde(default)]
    matcher: Option<ControllerMatch>,
    /// Another card in the same place has other sockets.
    id: PciId,
    port: u8,
    /// Only what the person has typed.
    #[serde(default)]
    name: Option<String>,
    /// Only what the person has set. The others follow what is seen.
    #[serde(default)]
    plug: Option<Plug>,
    /// What the map says, whoever has set it.
    #[serde(default)]
    pub(super) built_in: bool,
    pub(super) on: bool,
    /// It had been in use when this was kept.
    #[serde(default)]
    used: bool,
    /// Something was in it at that moment.
    #[serde(default)]
    in_use: bool,
}

impl SocketName {
    /// Where the socket is now. `None` if it is not there any more.
    fn place(&self, all: &[HandController]) -> Option<Place> {
        let same = |one: &&HandController| one.id == self.id && one.matcher.is_some() && one.matcher == self.matcher;
        let home = all.iter().find(same).or_else(|| all.iter().find(|one| one.id == self.id && one.place == self.controller))?;
        home.rows.iter().map(|row| row.place).find(|place| place.port == self.port)
    }
}

/// With what the table begins.
pub(super) enum Begin<'a> {
    /// The choice from before.
    Choice(&'a UsbMap),
    /// The sockets that the person has tried.
    Tried(&'a UsbMap),
    Automatic,
}

/// The open table.
#[derive(Clone, Debug)]
pub(super) struct Hand {
    now: Edited,
    /// How it was opened.
    start: Edited,
    /// Sockets that were off in the choice from before. True if they had been in use then: the person knows that.
    was_off: BTreeMap<Place, bool>,
    /// Where something was plugged in since the choice was kept.
    used_since: BTreeSet<Place>,
    /// It shows the choice from before.
    reopened: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Edited {
    choice: Choice,
    names: BTreeMap<Place, String>,
}

impl Hand {
    /// `old`: the sockets of the choice from before. Their names are used, also if the choice does not fit any more.
    /// `arrived`: where something was plugged in during this check.
    pub(super) fn open(check: &PortCheck, old: &[SocketName], begin: &Begin, arrived: &BTreeSet<Place>) -> Hand {
        let all = check.places(&Choice::default());
        let old: Vec<(Place, &SocketName)> = old.iter().filter_map(|one| Some((one.place(&all)?, one))).collect();
        let reopened = matches!(begin, Begin::Choice(_));
        let choice = match begin {
            Begin::Choice(map) => check.choice_from(map, old.iter().filter_map(|(place, one)| Some((*place, one.plug?)))),
            Begin::Tried(map) => check.choice_from_tried(map),
            Begin::Automatic => check.start_choice(),
        };
        let start = Edited { choice, names: old.iter().filter_map(|(place, one)| Some((*place, one.name.clone()?))).collect() };
        let in_use: BTreeSet<Place> = all.iter().flat_map(|one| &one.rows).filter(|row| row.socket.in_use).map(|row| row.place).collect();
        let is_new = |(place, one): &&(Place, &SocketName)| in_use.contains(place) && !one.in_use;
        let used_since = old.iter().filter(is_new).map(|(place, _)| *place).chain(arrived.iter().copied()).collect();
        let was_off = old.iter().filter(|(_, one)| reopened && !one.on).map(|(place, one)| (*place, one.used)).collect();
        Hand { now: start.clone(), start, was_off, used_since, reopened }
    }

    /// Something was plugged in here just now.
    pub(super) fn arrived(&mut self, place: Place) {
        self.used_since.insert(place);
    }

    pub(super) fn is_touched(&self) -> bool {
        self.now != self.start
    }

    /// A controller that was asleep gets its ports. The person has not done that, so it does not count as a change.
    pub(super) fn follow(&mut self, check: &PortCheck) {
        check.fill(&mut self.now.choice);
        check.fill(&mut self.start.choice);
    }

    /// False if it is not possible, and then nothing has changed.
    pub(super) fn change(&mut self, check: &PortCheck, change: &Change) -> bool {
        let choice = &mut self.now.choice;
        match change {
            Change::Open => true,
            Change::Socket { place, on } => check.turn_socket(choice, *place, *on),
            Change::Fast { place, on } => check.turn_fast(choice, *place, *on),
            Change::Plug { place, plug } => check.set_plug(choice, *place, *plug),
            Change::Name { place, name } => {
                let there = check.places(choice).iter().flat_map(|controller| &controller.rows).any(|row| row.place == *place);
                match clean(name).filter(|name| there && *name != usual_name(*place)) {
                    Some(name) => _ = self.now.names.insert(*place, name),
                    None => _ = self.now.names.remove(place),
                }
                there
            }
            Change::AllThatFit => {
                *choice = check.all_that_fit(choice);
                true
            }
            Change::OnlyUsed => {
                *choice = check.only_used(choice);
                true
            }
        }
    }

    pub(super) fn map(&self, check: &PortCheck) -> Option<UsbMap> {
        check.map_of(&self.now.choice)
    }

    /// The choice from before is kept again although the person has changed nothing: they have just heard of sockets that are
    /// off, or it is known better now what a port is, and the table shows that already.
    pub(super) fn has_news(&self, check: &PortCheck, kept: &UsbMap) -> bool {
        self.reopened && (check.places(&self.now.choice).iter().flat_map(|one| &one.rows).any(|row| self.is_care(row)) || self.map(check).is_some_and(|map| !map.makes_the_same(kept)))
    }

    /// The rows that have to be known the next time, and which halves the sockets that are on have.
    pub(super) fn to_keep(&self, check: &PortCheck) -> Vec<(SocketName, HandRow)> {
        let mut all = Vec::new();
        for controller in check.places(&self.now.choice) {
            for row in controller.rows {
                let one = SocketName {
                    controller: row.place.controller,
                    matcher: controller.matcher.clone(),
                    id: controller.id,
                    port: row.place.port,
                    name: self.now.names.get(&row.place).cloned(),
                    plug: self.now.choice.plug(row.place),
                    built_in: row.plug == Plug::BuiltIn,
                    on: row.is_on(),
                    used: row.socket.tried,
                    in_use: row.socket.in_use,
                };
                all.push((one, row));
            }
        }
        all
    }

    fn name(&self, row: &HandRow) -> String {
        self.now.names.get(&row.place).cloned().unwrap_or_else(|| usual_name(row.place))
    }

    /// The same, also where several controllers have a socket with this number.
    fn title(&self, row: &HandRow, all: &[HandController]) -> String {
        let several = all.iter().filter(|one| one.reach == Reach::Open).count() > 1;
        match all.iter().position(|one| one.place == row.place.controller).filter(|_| several) {
            Some(at) => format!("{}, controller {}", self.name(row), at + 1),
            None => self.name(row),
        }
    }

    /// It was off in the choice from before, and it was used after that. A chip goes away and comes back by itself.
    fn is_care(&self, row: &HandRow) -> bool {
        let news = |knew_it: bool| !knew_it || (self.used_since.contains(&row.place) && !is_chip(row));
        !row.is_on() && row.socket.tried && self.was_off.get(&row.place).is_some_and(|knew_it| news(*knew_it))
    }

    /// The person has agreed to it before, and nothing has happened since then.
    fn is_agreed(&self, row: &HandRow) -> bool {
        self.was_off.contains_key(&row.place) && !self.is_care(row)
    }
}

/// The rows of the page about a choice from before. First what is in use now and off, because nothing else says so there.
pub(super) fn rows_of_choice(check: &PortCheck, old: &[SocketName], map: &UsbMap) -> Vec<Row> {
    let hand = Hand::open(check, old, &Begin::Choice(map), &BTreeSet::new());
    let all = check.places(&hand.now.choice);
    let built_in: BTreeSet<Place> = old.iter().filter(|one| one.built_in).filter_map(|one| one.place(&all)).collect();
    let rows = || all.iter().flat_map(|one| &one.rows);
    let off = rows().filter(|row| is_dead(row)).map(|row| Row {
        title: hand.title(row, &all),
        detail: format!("{} is in it, but it is off in macOS.", device(&row.socket, None).unwrap_or_default()),
        state: State::Care,
    });
    let on = rows().filter(|row| row.is_on() && !built_in.contains(&row.place)).map(|row| Row {
        title: hand.title(row, &all),
        detail: super::kind(row.usb3.is_some_and(|half| half.on), row.plug == Plug::UsbC).into(),
        state: State::Found,
    });
    off.chain(on).collect()
}

/// Something is plugged in here that does nothing in macOS.
fn is_dead(row: &HandRow) -> bool {
    !row.is_on() && row.socket.in_use && !is_chip(row)
}

fn usual_name(place: Place) -> String {
    format!("Port {}", place.port)
}

fn clean(name: &str) -> Option<String> {
    let words: Vec<&str> = name.split(|c: char| c.is_whitespace() || c.is_control()).filter(|word| !word.is_empty()).collect();
    let short: String = words.join(" ").chars().take(LONGEST_NAME).collect();
    Some(short.trim_end().to_owned()).filter(|name| !name.is_empty())
}

fn kind(what: DeviceKind) -> &'static str {
    match what {
        DeviceKind::Hub => "USB hub",
        DeviceKind::Bluetooth => "Bluetooth",
        DeviceKind::Camera => "Camera",
        DeviceKind::Drive => "USB drive",
        DeviceKind::Keyboard => "Keyboard",
        DeviceKind::Mouse => "Mouse",
        DeviceKind::Other => "A device",
    }
}

/// What is in a socket now. `newest`: what has just come behind its hub.
fn device(socket: &Socket, newest: Option<&[u8]>) -> Option<String> {
    let what = socket.what?;
    if what != DeviceKind::Hub {
        return Some(socket.device.clone().unwrap_or_else(|| kind(what).into()));
    }
    let name = |one: &Behind| one.name.clone().unwrap_or_else(|| kind(one.what).into());
    let devices: Vec<&Behind> = socket.behind.iter().filter(|one| one.what != DeviceKind::Hub).collect();
    let first = devices.iter().find(|one| Some(one.way.as_slice()) == newest).or(devices.first());
    Some(match (first, devices.len()) {
        (None, _) => "USB hub".into(),
        (Some(one), 1) => format!("USB hub: {}", name(one)),
        (Some(one), n) => format!("USB hub: {} and {} more", name(one), n - 1),
    })
}

/// A chip in the PC, and not a mouse or a hub that was only never pulled out.
fn is_chip(row: &HandRow) -> bool {
    row.plug == Plug::BuiltIn && row.socket.kind == SocketKind::BuiltIn && matches!(row.socket.what, None | Some(DeviceKind::Bluetooth | DeviceKind::Camera | DeviceKind::Other))
}

fn seen(row: &HandRow) -> Seen {
    match (row.socket.in_use, row.socket.tried) {
        (true, _) if is_chip(row) => Seen::BuiltIn,
        (true, _) => Seen::Now,
        (false, true) => Seen::Before,
        (false, false) => Seen::Nothing,
    }
}

fn detail(row: &HandRow, care: bool, newest: Option<&[u8]>) -> String {
    let socket = &row.socket;
    match seen(row) {
        Seen::BuiltIn => match socket.what {
            Some(DeviceKind::Bluetooth) => "Bluetooth, built in".into(),
            Some(DeviceKind::Camera) => "Camera, built in".into(),
            _ => socket.device.as_ref().map_or("Built in, always there".into(), |name| format!("{name}, built in")),
        },
        Seen::Now => format!("{}, now", device(socket, newest).unwrap_or_default()),
        Seen::Before if care => "Used after you turned it off".into(),
        Seen::Before if is_chip(row) => "Built in, not there now".into(),
        Seen::Before => "Used before".into(),
        Seen::Nothing if is_chip(row) => "Built in, nothing seen yet".into(),
        Seen::Nothing => "Nothing seen yet".into(),
    }
}

fn said(seen: Seen, care: bool) -> &'static str {
    match (seen, care) {
        (Seen::Now, true) => "In use now, but it is off",
        (_, true) => "Used after you turned it off",
        (Seen::Now, _) => "In use now",
        (Seen::Before, _) => "Used before",
        (Seen::Nothing, _) => "Nothing seen yet",
        (Seen::BuiltIn, _) => "Built in",
    }
}

fn switch(half: Switch) -> TableSwitch {
    let more = "Turn off another one first. A keyboard or a mouse does not need USB 3. Behind a USB hub, everything counts as one socket.";
    let locked = half.locked.map(|why| match why {
        Locked::NoRoom { free: 0, .. } => Line { title: format!("All {MAX_PORTS} ports are taken"), detail: more.into() },
        Locked::NoRoom { needs, free } => Line { title: format!("This needs {needs} ports, and {free} {} free", if free == 1 { "is" } else { "are" }), detail: more.into() },
        Locked::LastPort => Line { title: "One port has to stay on".into(), detail: "Without any, macOS would choose by itself.".into() },
    });
    TableSwitch { on: half.on, locked }
}

fn has_drive(socket: &Socket) -> bool {
    socket.what == Some(DeviceKind::Drive) || socket.behind.iter().any(|one| one.what == DeviceKind::Drive)
}

/// What is used and would be off.
fn lost<'a>(all: &'a [HandController]) -> impl Iterator<Item = &'a HandRow> {
    all.iter().flat_map(|controller| &controller.rows).filter(|row| !row.is_on() && row.socket.tried)
}

/// The question at Continue. What the person has agreed to before is not asked again, unless it was used since then.
fn ask(hand: &Hand, all: &[HandController]) -> Option<Sheet> {
    let off: Vec<&HandRow> = lost(all).filter(|row| !hand.is_agreed(row)).collect();
    // The automatic map can leave something out too, and nobody has turned that off.
    if off.is_empty() || !(hand.is_touched() || hand.reopened) {
        return None;
    }
    let (title, yes) = if off.iter().all(|row| hand.is_care(row)) { ("Leave these off in macOS?", "Leave Off") } else { ("Turn these off in macOS?", "Turn Off") };
    let rows = off.iter().map(|row| Line {
        title: hand.title(row, all),
        detail: match (seen(row), row.socket.what) {
            (Seen::Now, Some(DeviceKind::Hub)) => "A USB hub, with everything in it".into(),
            (Seen::Now, _) => format!("{} is in it", device(&row.socket, None).unwrap_or_default()),
            _ => detail(row, hand.is_care(row), None),
        },
    }).collect();
    let mut notes = Vec::new();
    if off.iter().any(|row| has_drive(&row.socket)) {
        notes.push("Don't put the installer stick into a socket that is off. macOS would stop while it starts.".into());
    }
    let wrong = all.iter().flat_map(|controller| &controller.rows).filter(|row| row.is_on() && row.plug == Plug::BuiltIn && row.was_plugged());
    notes.extend(wrong.map(|row| format!("{} is set to Built in, but something was plugged in there. If it is a socket, choose USB-A or USB-C, or macOS takes a stick in it for an internal drive.", hand.title(row, all))));
    Some(Sheet { title: title.into(), body: "The start menu still reacts to them, but macOS does not.".into(), rows, notes, yes, no: "Go Back" })
}

/// The question before the menu turns off what was never used. `None` if nothing would turn off.
fn ask_only_used(check: &PortCheck, hand: &Hand, all: &[HandController]) -> Option<Sheet> {
    let is_on = |all: &[HandController]| -> BTreeSet<Place> { all.iter().flat_map(|one| &one.rows).filter(|row| row.is_on()).map(|row| row.place).collect() };
    let after = is_on(&check.places(&check.only_used(&hand.now.choice)));
    let off = is_on(all).difference(&after).count();
    (off > 0).then(|| Sheet {
        title: "Keep only the sockets that you have used?".into(),
        body: format!("{off} {} off. Built-in devices stay on. What you plug into the others later does nothing in macOS, also the installer stick.", if off == 1 { "socket turns" } else { "sockets turn" }),
        rows: Vec::new(),
        notes: Vec::new(),
        yes: "Turn Them Off",
        no: "Cancel",
    })
}

/// `gone`: what the person loses.
pub(super) fn automatic(gone: &str) -> Sheet {
    Sheet { title: "Go back to the automatic map?".into(), body: gone.into(), rows: Vec::new(), notes: Vec::new(), yes: "Use Automatic", no: "Cancel" }
}

/// The table and what goes with it on the page.
pub(super) struct Drawn {
    pub table: Table,
    pub live: Line,
    pub status: String,
}

impl Watch {
    /// The question before the automatic map takes the place of what the person has done.
    fn ask_automatic(&self, touched: bool) -> Option<Sheet> {
        let tried = self.own.as_ref().filter(|own| own.fits && !own.kept.is_by_hand());
        let is_other = |own: &Own| self.full.outcome(false).map.is_none_or(|map| !map.makes_the_same(&own.kept.map));
        if touched || self.has_own_choice() {
            Some(automatic("Hackbook chooses the ports again. Your switches and names are gone."))
        } else if tried.is_some_and(is_other) {
            Some(automatic("Hackbook chooses the ports again, and no longer uses the result of the sockets that you have tried."))
        } else {
            None
        }
    }

    pub(super) fn draw_table(&self, hand: &Hand) -> Drawn {
        let all = self.full.places(&hand.now.choice);
        let several = all.len() > 1;
        // Something can also be plugged into a controller on which nobody can choose.
        let lit = self.lit.as_ref().and_then(|lit| all.iter().enumerate().find_map(|(at, one)| Some((at, one.rows.iter().find(|row| Some(row.place) == lit.place)?))));
        let shown = lit.map(|(at, _)| at).or_else(|| all.iter().position(|one| one.reach == Reach::Open)).unwrap_or_default();
        let newest = self.lit.as_ref().and_then(|lit| lit.behind.as_deref());
        let controllers = all.iter().enumerate().map(|(at, one)| {
            let row = |row: &HandRow| table_row(hand, row, lit.is_some_and(|(_, lit)| lit.place == row.place), newest);
            ControllerTable {
                title: if several { format!("USB controller {}", at + 1) } else { "USB controller".into() },
                detail: if one.reach == Reach::Open { format!("{} of {MAX_PORTS} ports", one.used) } else { "macOS decides here".into() },
                rows: one.rows.iter().filter(|row| !row.unused).map(row).collect(),
                unused: unused(one.rows.iter().filter(|row| row.unused).map(row).collect()),
                closed: closed(one.reach),
            }
        }).collect();
        let used = all.get(shown).map_or(0, |one| one.used);
        let table = Table {
            picture: Picture {
                used,
                of: MAX_PORTS,
                title: format!("{used} of {MAX_PORTS}"),
                detail: if several { format!("ports of controller {}", shown + 1) } else { "ports for macOS".into() },
            },
            controllers,
            lit: lit.map(|(_, row)| row.place),
            plugs: vec![
                Entry { id: Plug::UsbA, title: "USB-A", detail: "The wide one, fits only one way", ask: None },
                Entry { id: Plug::UsbC, title: "USB-C", detail: "The small round one, fits both ways", ask: None },
                Entry { id: Plug::BuiltIn, title: "Built in", detail: "Bluetooth, camera, card reader", ask: None },
            ],
            select: vec![
                Entry { id: Select::AllThatFit, title: "All That Fit", detail: "", ask: None },
                Entry { id: Select::OnlyUsed, title: "Only Sockets That Were Used...", detail: "", ask: ask_only_used(&self.full, hand, &all) },
            ],
            automatic: Automatic { title: "Use Automatic", ask: self.ask_automatic(hand.is_touched()) },
            ask: ask(hand, &all),
            longest_name: LONGEST_NAME,
            touched: hand.is_touched(),
        };
        let first = all.iter().position(|one| one.reach == Reach::Open);
        let dead = all.iter().flat_map(|one| &one.rows).find(|row| is_dead(row) && hand.is_care(row));
        let live = match lit {
            Some((at, row)) => about_row(&hand.name(row), row, Some(at) != first),
            None if self.lit.is_some() => Line { title: "You can't choose this socket".into(), detail: "The ports of its controller can't be told apart, or it is an older one. macOS decides there.".into() },
            None => match dead {
                Some(row) => Line { title: format!("{} is off in macOS", hand.name(row)), detail: "Something is plugged in there. Turn the socket on, or use another one.".into() },
                None => Line { title: "Plug in a USB stick".into(), detail: "The row of its socket lights up.".into() },
            },
        };
        Drawn { table, live, status: status(&all) }
    }
}

fn table_row(hand: &Hand, row: &HandRow, lit: bool, newest: Option<&[u8]>) -> TableRow {
    let care = hand.is_care(row);
    let seen = seen(row);
    let has_room = row.usb2.or(row.usb3).is_some_and(|half| half.locked.is_none());
    TableRow {
        place: row.place,
        name: hand.name(row),
        named: hand.now.names.contains_key(&row.place),
        detail: detail(row, care, newest.filter(|_| lit)),
        // The words below the picture say it about the row that is lit.
        note: if row.is_slower() { Some("Slower in macOS.".into()) } else { (care && is_dead(row) && !lit).then(|| "Off in macOS.".into()) },
        seen,
        said: said(seen, care).into(),
        care,
        on: row.is_on(),
        plug: row.plug,
        usb2: row.usb2.map(switch),
        usb3: row.usb3.map(switch),
        lit,
        offer: (lit && !row.is_on() && has_room).then_some("Turn On"),
    }
}

fn unused(rows: Vec<TableRow>) -> Option<Unused> {
    let (n, on) = (rows.len(), rows.iter().filter(|row| row.on).count());
    let all = "Nothing is connected to them. A stick in one of them brings it into the list.";
    (n > 0).then(|| Unused {
        title: format!("{n} {} that the BIOS calls unused", plural(n, "port")),
        detail: match (n, on) {
            (1, 0) => "Nothing is connected to it. A stick in it brings it into the list.".into(),
            (1, _) => "Nothing is connected to it. A stick in it brings it into the list. It is on.".into(),
            (_, 0) => all.into(),
            (_, 1) => format!("{all} 1 of them is on."),
            _ => format!("{all} {on} of them are on."),
        },
        note: format!("The BIOS says that nothing is connected to {0}. The automatic map keeps {0} while there is room.", if n == 1 { "it" } else { "them" }),
        rows,
    })
}

fn closed(reach: Reach) -> Option<Line> {
    match reach {
        Reach::Open => None,
        Reach::CantTell => Some(Line { title: "Its ports can't be told apart".into(), detail: "So you can't choose here, and Hackbook changes nothing.".into() }),
        Reach::Old => Some(Line { title: "An older USB 2 controller".into(), detail: "macOS can use all of its ports.".into() }),
    }
}

/// The words below the picture. `other`: it is not on the first controller.
fn about_row(name: &str, row: &HandRow, other: bool) -> Line {
    let has_no_room = |half: Option<Switch>| half.is_some_and(|half| matches!(half.locked, Some(Locked::NoRoom { .. })));
    let detail = if !row.is_on() {
        if has_no_room(row.usb2.or(row.usb3)) { "It is off in macOS, and there is no room left for it. Turn off another one first." } else { "It is off in macOS. Nothing that you plug in here would work there." }
    } else if row.is_slower() {
        if has_no_room(row.usb3) { "It is on without its fast half, as there is no room left for it. If a stick does nothing here, use another socket." } else { "It is on without its fast half, so it is slower in macOS. If a stick does nothing here, use another socket." }
    } else if other {
        "This controller has its own 15 ports, so it takes none of the others."
    } else if row.socket.in_use {
        "Pull the stick out and plug it into the next socket. Its row lights up."
    } else {
        "Plug the stick into the next socket. Its row lights up."
    };
    Line { title: format!("This is {name}"), detail: detail.into() }
}

fn status(all: &[HandController]) -> String {
    let open: Vec<&HandController> = all.iter().filter(|one| one.reach == Reach::Open).collect();
    let is_off = |one: &&HandController| one.rows.iter().filter(|row| !row.unused && !row.is_on()).count();
    let off: usize = open.iter().filter(|one| one.used < MAX_PORTS).map(is_off).sum();
    if off > 0 {
        return format!("{off} {} off, although there is room.", if off == 1 { "socket is" } else { "sockets are" });
    }
    match open.as_slice() {
        [one] if one.used == MAX_PORTS => match one.rows.iter().filter(|row| row.is_slower()).count() {
            0 => format!("All {MAX_PORTS} ports are taken."),
            n => format!("All {MAX_PORTS} ports are taken. {n} {} slower.", if n == 1 { "socket is" } else { "sockets are" }),
        },
        [one] => {
            let free = MAX_PORTS - one.used;
            format!("{free} {} free.", if free == 1 { "port is" } else { "ports are" })
        }
        _ if lost(all).next().is_some() => "Not everything that you use fits.".into(),
        _ => "Everything that you use fits.".into(),
    }
}
