//! The check of the USB ports: what the page shows while the person tries one socket after the
//! other. The rules are in `hackbook-ports`. Names of devices are only for the screen and are
//! never saved. `table` is the page for a choice by hand.

mod table;

use crate::words::Question;
use hackbook_ports::{InMap, Place, Plug, PortCheck, Scan, Socket, SocketKind, UsbMap, Used, MAX_PORTS};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

use table::{Begin, Drawn, Hand};

pub use table::{Automatic, Change, ControllerTable, Entry, Picture, Seen, Select, Sheet, SocketName, Table, TableRow, TableSwitch, Unused};

/// The page, whole after every change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Page {
    /// A later page has a higher number. The window leaves out a page with a lower one than it has already.
    pub number: u64,
    pub title: &'static str,
    pub body: String,
    /// The result of a check from before, or what the firmware says. Nothing is watched.
    pub saved: bool,
    /// Hackbook has found everything without the person.
    pub by_itself: bool,
    /// There is nothing to choose either, so nobody has to see this page.
    pub skip: bool,
    /// What helps if there is not enough room.
    pub tip: Option<Line>,
    pub rows: Vec<Row>,
    pub found: usize,
    pub expected: usize,
    /// What has just happened.
    pub live: Line,
    pub status: String,
    /// There is something to go on with.
    pub enough: bool,
    /// To ask before the person goes on, because sockets are missing.
    pub ask: Option<Question>,
    /// The choice of the person does not fit this PC any more.
    pub note: Option<Line>,
    /// This is the result of a choice by hand.
    pub by_hand: bool,
    /// The question before Use Automatic on that page. The table has its own.
    pub automatic: Option<Sheet>,
    /// Nobody can choose or try anything here.
    pub fixed: bool,
    /// The person is choosing the ports. `rows` is empty then.
    pub table: Option<Table>,
}

/// It goes on for as long as the program runs, also from one check to the next.
fn next_number() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub title: String,
    pub detail: String,
    pub state: State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Found,
    /// Something is plugged in here now.
    Now,
    /// Found, but macOS has no room for all of it.
    Care,
    Waiting,
    BuiltIn,
}

/// The result, for the next time. It names no device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub map: UsbMap,
    sockets: Vec<KeptSocket>,
    built_in: usize,
    /// The ports of a controller that has too many and gets no map.
    #[serde(default)]
    unmapped: Option<usize>,
    /// The person has chosen the ports in the table. Without it, they come from the check of the sockets.
    #[serde(default)]
    by_hand: Option<Vec<SocketName>>,
    /// The page of a choice by hand also says what is plugged in now, so `if_it_fits` makes its rows.
    #[serde(skip)]
    rows: Vec<Row>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct KeptSocket {
    usb3: bool,
    type_c: bool,
}

/// What an agent gets to know about the sockets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Told {
    pub sockets: Vec<ToldSocket>,
    pub most_ports_of_a_controller: usize,
    pub limit: usize,
    /// The firmware does not say which ports are sockets, or not each of them works.
    pub needs_the_person: bool,
    pub more_room: Option<Line>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToldSocket {
    /// The place of its controller, and the numbers of its ports there, the slow half first.
    pub controller: String,
    pub ports: Vec<u8>,
    pub place: &'static str,
    pub kind: &'static str,
    pub in_use: bool,
    pub was_used: bool,
    pub in_macos: &'static str,
}

/// One running check.
#[derive(Clone, Debug)]
pub struct Watch {
    check: PortCheck,
    /// The same, and it always knows the sockets from earlier days. The table asks this one: there the person turns
    /// sockets off, and has to hear which of them were used.
    full: PortCheck,
    /// The person has asked for a new check, without the sockets from earlier days.
    anew: bool,
    /// Sockets in the order in which they were found. Socket 1 is the first of them.
    found: Vec<usize>,
    /// How many were there before the person did anything.
    at_start: usize,
    /// The firmware tells which ports are sockets, so the page can say when all were found.
    counted: bool,
    last: Option<Last>,
    /// Where something was plugged in last.
    lit: Option<Lit>,
    /// The result from before, and whether it still fits this PC.
    own: Option<Own>,
    /// The table is open.
    hand: Option<Hand>,
    /// The table was opened from the page on which the person tries the sockets, and this is what Continue would have kept
    /// there. It counts until something is changed in the table.
    tried: Option<Kept>,
    /// Where something was plugged in during this check.
    arrived: BTreeSet<Place>,
    /// The page as it was drawn last, with its number.
    shown: Option<Page>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Last {
    New(usize),
    Again(usize),
    /// Behind a hub that is built into the PC.
    BehindHub,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Lit {
    /// `None` if the ports of the controller have no numbers.
    place: Option<Place>,
    /// The way to it, if it is behind a hub.
    behind: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
struct Own {
    kept: Kept,
    fits: bool,
}

impl Watch {
    /// `None` if the ports of this PC can't be told apart. The usual set-up stays then.
    pub fn start(scan: Scan) -> Option<Watch> {
        Watch::start_with(scan, &Used::default())
    }

    /// The same, with the sockets that were in use on an earlier day.
    pub fn start_with(scan: Scan, before: &Used) -> Option<Watch> {
        let check = PortCheck::start_with(scan, before);
        Watch::begin(check.clone(), check, false)
    }

    /// The person tries the sockets once more, so the page does not count the ones from earlier days. Only the table knows them.
    pub fn start_anew(scan: Scan, before: &Used) -> Option<Watch> {
        Watch::begin(PortCheck::start(scan.clone()), PortCheck::start_with(scan, before), true)
    }

    fn begin(check: PortCheck, full: PortCheck, anew: bool) -> Option<Watch> {
        if !check.can_map() {
            return None;
        }
        let mut watch = Watch { check, full, anew, found: Vec::new(), at_start: 0, counted: false, last: None, lit: None, own: None, hand: None, tried: None, arrived: BTreeSet::new(), shown: None };
        watch.collect();
        watch.counted = watch.check.sockets().iter().any(|s| s.kind == SocketKind::Outside && !s.tried);
        watch.at_start = watch.found.len();
        watch.renew();
        Some(watch)
    }

    /// The result from before. It is used as long as it fits, and otherwise the page says that it does not.
    #[must_use]
    pub fn with_kept(mut self, kept: Option<Kept>) -> Watch {
        self.own = kept.map(|kept| Own { fits: self.full.still_fits(&kept.map), kept });
        self.renew();
        self
    }

    /// Takes a new look at the ports.
    pub fn look(&mut self, scan: Scan) {
        self.full.update(scan.clone());
        self.take(scan);
        if let Some(hand) = &mut self.hand {
            hand.follow(&self.full);
        }
        self.ask_again_if_it_fits();
        self.renew();
    }

    /// A controller that was asleep in the first look has no ports there, so the result from before did not fit.
    fn ask_again_if_it_fits(&mut self) {
        let Some(own) = &mut self.own else { return };
        let before = std::mem::replace(&mut own.fits, self.full.still_fits(&own.kept.map));
        if own.fits && !before && self.hand.as_ref().is_some_and(|hand| !hand.is_touched()) {
            self.hand = None;
            self.open_table(false);
        }
    }

    fn take(&mut self, scan: Scan) {
        let old = self.check.sockets();
        let fresh = self.check.update(scan);
        let before = self.found.len();
        self.collect();
        let now = self.check.sockets();
        let was_empty = |id: usize| old.get(id).is_none_or(|old| !old.in_use);
        let behind = |id: usize| Some(now.get(id)?.new_behind(old.get(id)?)?.way.clone());
        // The fast half of a device can come a moment after the slow one. That is nothing new.
        let Some(id) = fresh.into_iter().find(|id| was_empty(*id) || behind(*id).is_some()) else { return };
        let place = now[id].numbers.first().map(|port| Place { controller: now[id].controller, port: *port });
        self.lit = Some(Lit { place, behind: behind(id) });
        self.arrived.extend(place);
        if let Some((hand, place)) = self.hand.as_mut().zip(place) {
            hand.arrived(place);
        }
        let at = self.found.iter().position(|found| *found == id).map(|at| at + 1);
        self.last = match (at, self.last) {
            _ if self.found.len() > before => Some(Last::New(self.found.len())),
            // What is in a hub shows up a moment after the hub.
            (Some(at), Some(Last::New(last) | Last::Again(last))) if at == last && !was_empty(id) => self.last,
            (Some(at), _) => Some(Last::Again(at)),
            (None, _) if !was_empty(id) => Some(Last::BehindHub),
            (None, last) => last,
        };
    }

    /// Draws the page again. Only another page gets another number.
    fn renew(&mut self) {
        let mut page = self.draw();
        if let Some(shown) = &self.shown {
            page.number = shown.number;
            if page == *shown {
                return;
            }
        }
        page.number = next_number();
        self.shown = Some(page);
    }

    pub fn page(&self) -> Page {
        self.shown.clone().unwrap_or_else(|| self.draw())
    }

    fn draw(&self) -> Page {
        match &self.hand {
            Some(hand) => self.by_hand(hand),
            None => self.tried(),
        }
    }

    /// Shows the table. `trying`: the person comes from the page on which they try the sockets. It begins with what the next
    /// files would get without it.
    pub fn open_table(&mut self, trying: bool) {
        if self.hand.is_some() {
            return;
        }
        // Only the person gives up a choice by hand, also if it does not fit now.
        self.tried = if trying && !self.has_own_choice() && self.has_tried() { self.keep_tried() } else { None };
        let own = self.own.as_ref();
        let names = own.and_then(|own| own.kept.by_hand.as_deref()).unwrap_or_default();
        let begin = match (&self.tried, own.filter(|own| own.fits)) {
            (Some(tried), _) => Begin::Tried(&tried.map),
            (None, Some(own)) if own.kept.is_by_hand() => Begin::Choice(&own.kept.map),
            (None, Some(own)) => Begin::Tried(&own.kept.map),
            (None, None) => Begin::Automatic,
        };
        self.hand = Some(Hand::open(&self.full, names, &begin, &self.arrived));
        self.renew();
    }

    /// The person has shown a socket. After Check Again, the mouse that was there from the start says nothing.
    fn has_tried(&self) -> bool {
        self.found.len() > if self.anew { self.at_start } else { 0 }
    }

    /// False if the change is not possible, or if there is no table. Then nothing has changed.
    pub fn change(&mut self, change: &Change) -> bool {
        if *change == Change::Open {
            self.open_table(true);
            return true;
        }
        let done = self.hand.as_mut().is_some_and(|hand| hand.change(&self.full, change));
        self.renew();
        done
    }

    pub fn has_table(&self) -> bool {
        self.hand.is_some()
    }

    /// The person has chosen the ports before, and it is not forgotten yet.
    fn has_own_choice(&self) -> bool {
        self.own.as_ref().is_some_and(|own| own.kept.is_by_hand())
    }

    /// Says that the choice from before is not used.
    fn note(&self) -> Option<Line> {
        self.own.as_ref().filter(|own| !own.fits && own.kept.is_by_hand()).map(|_| Line {
            title: DOES_NOT_FIT.into(),
            detail: "The ports of this PC have changed, for example by a new card or a BIOS setting. Hackbook uses the automatic map now. Your choice is kept.".into(),
        })
    }

    fn by_hand(&self, hand: &Hand) -> Page {
        let Drawn { table, live, status } = self.draw_table(hand);
        Page {
            number: 0,
            title: "Choose your USB ports",
            body: "Click a name to change it. A socket without its USB 3 half is slower. If a stick does nothing there, use another one.".into(),
            saved: false,
            by_itself: false,
            skip: false,
            tip: None,
            rows: Vec::new(),
            found: 0,
            expected: 0,
            live,
            status,
            enough: true,
            ask: None,
            note: self.note().filter(|_| !table.touched),
            by_hand: false,
            automatic: None,
            fixed: false,
            table: Some(table),
        }
    }

    fn collect(&mut self) {
        for socket in self.check.sockets() {
            if socket.kind == SocketKind::Outside && socket.tried && !self.found.contains(&socket.id) {
                self.found.push(socket.id);
            }
        }
    }

    /// The page if the person does not have to try anything.
    pub fn known(&self) -> Option<Page> {
        if !self.check.sure() {
            return None;
        }
        let (sockets, map) = (self.check.sockets(), self.map()?);
        let (outcome, unmapped) = (self.check.outcome(false), self.check.unmapped());
        let slower = outcome.only_slow;
        let mut kinds: Vec<(&'static str, bool, usize)> = Vec::new();
        for socket in sockets.iter().filter(|s| s.kind == SocketKind::Outside && !outcome.unsure.contains(&s.id)) {
            let (what, slow) = (kind(socket.usb3, socket.type_c), slower.contains(&socket.id));
            match kinds.iter_mut().find(|(name, other, _)| (*name, *other) == (what, slow)) {
                Some((_, _, n)) => *n += 1,
                None => kinds.push((what, slow, 1)),
            }
        }
        kinds.sort_by_key(|(name, slow, _)| (["USB 3", "USB-C", "USB 2"].iter().position(|known| known == name), *slow));
        let count = |slow: Option<bool>| kinds.iter().filter(|(_, other, _)| slow.is_none_or(|slow| slow == *other)).map(|(_, _, n)| n).sum::<usize>();
        let (n, slow) = (count(None), count(Some(true)));
        let mut rows: Vec<Row> = kinds.iter().map(|(what, slow, n)| Row {
            title: format!("{n} {}", plural(*n, "socket")),
            detail: if *slow { format!("{what}. No room for the fast half, so {} slower in macOS.", if *n == 1 { "it is" } else { "they are" }) } else { (*what).into() },
            state: if *slow { State::Care } else { State::Found },
        }).collect();
        rows.extend(unmapped.map(no_map));
        rows.extend(built_in(sockets.iter().filter(|s| s.kind == SocketKind::BuiltIn && s.in_use).count()));
        let live = if n > 0 {
            Line { title: format!("{n} {} found", plural(n, "socket")), detail: goes(n) }
        } else if unmapped.is_some() {
            Line { title: "Not every port is known".into(), detail: "Hackbook keeps the ones that it can tell apart.".into() }
        } else {
            Line { title: "All ports fit".into(), detail: "They all go into the startup files.".into() }
        };
        let used = map.controllers.iter().map(|controller| controller.ports.len()).max().unwrap_or_default();
        let note = self.note();
        Some(Page {
            number: next_number(),
            title: if unmapped.is_some() { "Some USB sockets are not known" } else { "Your USB sockets are known" },
            body: if unmapped.is_some() {
                format!("macOS has only {MAX_PORTS} ports for each USB controller, and one in this PC has more. Its ports can't be told apart, so Hackbook can't choose the right ones. Trying the sockets does not change that. If one does not work in macOS, use another.")
            } else if slow > 0 {
                format!("Every socket works, but macOS has only {MAX_PORTS} ports for each USB controller. The ones that you use get the fast places first. You can also choose them yourself.")
            } else if n > 0 {
                "The BIOS of this PC names them, so Hackbook has found them by itself. You don't have to try anything.".into()
            } else {
                format!("This PC has no more than {MAX_PORTS} ports on a USB controller, so macOS can use them all. You don't have to try anything.")
            },
            saved: true,
            by_itself: true,
            skip: slow == 0 && unmapped.is_none() && note.is_none(),
            tip: (slow > 0 || unmapped.is_some()).then(more_room),
            rows,
            found: n,
            expected: n,
            live,
            status: if unmapped.is_some() { UNSURE.into() } else if slow > 0 { format!("{slow} {} slower in macOS. You can go on.", if slow == 1 { "socket is" } else { "sockets are" }) } else if map.controllers.len() == 1 { format!("{used} of {MAX_PORTS} ports are used. Everything fits.") } else { "Everything fits.".into() },
            enough: true,
            ask: None,
            note,
            by_hand: false,
            automatic: None,
            fixed: false,
            table: None,
        })
    }

    /// The best map without the help of the person. Sockets that don't fit have at least their slow half where possible.
    pub fn map(&self) -> Option<UsbMap> {
        self.check.outcome(false).map
    }

    /// Every socket and what the map does with it, for an agent. It is the map that the next files get: the one of the
    /// person, if there is one. It names no device.
    pub fn told(&self) -> Told {
        let own = self.own.as_ref().filter(|own| own.fits).map(|own| &own.kept.map);
        let map = own.cloned().or_else(|| self.map()).unwrap_or_default();
        let (all, in_map) = (self.check.sockets(), self.check.in_map(&map));
        let is_short = |(socket, state): (&Socket, &InMap)| (socket.tried || socket.kind == SocketKind::Outside) && matches!(state, InMap::Off | InMap::OnlySlow);
        // If the person left places free, another card is not what helps.
        let is_full = map.controllers.iter().any(|controller| controller.ports.len() >= MAX_PORTS);
        let no_room = is_full && all.iter().zip(&in_map).any(is_short);
        let sockets = all.iter().zip(&in_map).map(|(socket, state)| ToldSocket {
            controller: socket.controller.to_string(),
            ports: socket.numbers.clone(),
            place: match socket.kind {
                SocketKind::BuiltIn => "built in",
                SocketKind::Outside => "socket",
                SocketKind::Unclear => "not known",
            },
            kind: kind(socket.usb3, socket.type_c),
            in_use: socket.in_use,
            was_used: socket.tried,
            in_macos: match state {
                InMap::NotKnown => "not known",
                InMap::Whole => "works",
                InMap::OnlySlow => "works, but slower",
                InMap::Off => "off",
            },
        }).collect();
        Told {
            sockets,
            most_ports_of_a_controller: self.check.most_ports(),
            limit: MAX_PORTS,
            needs_the_person: own.is_none() && !self.check.sure(),
            more_room: (no_room || in_map.contains(&InMap::NotKnown)).then(more_room),
        }
    }

    /// The ports in use, for the next time.
    pub fn used(&self, before: &Used) -> Used {
        self.check.used(before)
    }

    /// The page on which the person tries one socket after the other.
    fn tried(&self) -> Page {
        let (sockets, outcome) = (self.check.sockets(), self.check.outcome(false));
        let of_kind = |kind| sockets.iter().filter(move |s: &&Socket| s.kind == kind);
        let (found, expected) = (self.found.len(), of_kind(SocketKind::Outside).count());
        let waiting = expected - found;
        let mut rows: Vec<Row> = self.found.iter().enumerate().map(|(at, id)| {
            let socket = &sockets[*id];
            let name = socket.device.as_deref().filter(|_| socket.in_use);
            let what = kind(socket.usb3, socket.type_c);
            let (detail, state) = if outcome.unsure.contains(id) {
                (format!("{what}. Hackbook can't tell whether it works in macOS."), State::Care)
            } else if outcome.only_slow.contains(id) {
                (format!("{what}. No room for the fast half, so it is slower in macOS."), State::Care)
            } else if outcome.left_out.contains(id) {
                (format!("{what}. No room left, so it stays off in macOS."), State::Care)
            } else if socket.in_use {
                (format!("{what}, {} is plugged in", name.unwrap_or("something")), State::Now)
            } else {
                (what.to_owned(), State::Found)
            };
            Row { title: format!("Socket {}", at + 1), detail, state }
        }).collect();
        if waiting > 0 {
            rows.push(Row { title: format!("{waiting} more {}", plural(waiting, "socket")), detail: "At the back, at the front or inside the PC.".into(), state: State::Waiting });
        }
        let unmapped = self.check.unmapped();
        rows.extend(unmapped.map(no_map));
        rows.extend(built_in(of_kind(SocketKind::BuiltIn).filter(|s| s.in_use).count()));

        let lost_found = self.found.iter().any(|id| outcome.left_out.contains(id));
        let used: usize = sockets.iter().filter(|s| s.kind != SocketKind::Unclear).map(|s| s.ports).sum();
        let status = if lost_found {
            "There is no room for all. Check again and try only the sockets that you use.".into()
        } else if !outcome.missed.is_empty() {
            "There is no room for all. The sockets that you try come first.".into()
        } else if unmapped.is_some() {
            UNSURE.into()
        } else if used <= MAX_PORTS {
            format!("{used} of {MAX_PORTS} ports are used. Everything fits.")
        } else {
            "Everything fits.".into()
        };
        let missing = (waiting > 0).then(|| Question {
            title: "Did you try every socket?".into(),
            body: format!(
                "This PC should have {waiting} more. Some can be inside, where you can't reach them. If you can't find {}, go on. {}",
                if waiting == 1 { "it" } else { "them" },
                if outcome.missed.is_empty() && unmapped.is_none() { "macOS can use them too." } else { "macOS may not be able to use all of them." },
            ),
        });
        Page {
            number: 0,
            title: "Try your USB sockets",
            body: self.why(),
            saved: false,
            by_itself: false,
            skip: false,
            tip: (lost_found || unmapped.is_some()).then(more_room),
            rows,
            found,
            expected,
            live: self.live(waiting),
            status,
            enough: found > 0 && outcome.map.is_some(),
            ask: if self.has_own_choice() { Some(replaces(missing)) } else { missing },
            note: self.note(),
            by_hand: false,
            automatic: None,
            fixed: false,
            table: None,
        }
    }

    fn why(&self) -> String {
        let most = self.check.most_ports();
        let why = if self.check.too_many() {
            format!("macOS can use {MAX_PORTS} ports of a USB controller, and this PC has one with {most}.")
        } else {
            "macOS wants a list of the USB ports in this PC.".into()
        };
        format!("{why} Plug a USB stick into one socket after the other, so that Hackbook keeps the right ones.")
    }

    fn live(&self, waiting: usize) -> Line {
        let line = |title: String, detail: &str| Line { title, detail: detail.into() };
        let n = self.found.len();
        let next = if waiting > 0 { "Pull it out and plug it into the next socket." } else { "Is there another one? Try it too before you go on." };
        match self.last {
            Some(Last::BehindHub) => line("This socket is behind a USB hub".into(), "The hub is built into the PC, and everything behind it counts as one port. Try the next socket."),
            Some(Last::Again(at)) => line(format!("This is socket {at}"), "You have tried it already. Try another one."),
            Some(Last::New(_)) if waiting == 0 && self.counted && n > 1 => line(format!("All {n} sockets found"), next),
            Some(Last::New(at)) => line(format!("Found socket {at}"), next),
            None if self.at_start > 0 => line(
                format!("{n} {} known already", plural(n, "socket")),
                "Now plug a stick into the ones that are free.",
            ),
            None => line("Waiting for the first socket".into(), "Plug in a USB stick now."),
        }
    }

    /// The map for the startup files. `None` if there is nothing to keep. A table in which nothing was changed is only
    /// looked at: it leaves out ports that the automatic map keeps, and nobody has asked for that.
    pub fn keep(&self) -> Option<Kept> {
        match &self.hand {
            Some(hand) if hand.is_touched() || self.own.as_ref().is_some_and(|own| hand.has_news(&self.full, &own.kept.map)) => self.keep_choice(hand),
            Some(_) => self.tried.clone(),
            None => self.keep_tried(),
        }
    }

    /// The result from before that the next files get.
    pub fn kept(&self) -> Option<&Kept> {
        self.own.as_ref().filter(|own| own.fits).map(|own| &own.kept)
    }

    /// The person has chosen the ports by hand, and the files can't get that, because the ports of the PC have changed.
    pub fn choice_does_not_fit(&self) -> bool {
        self.note().is_some()
    }

    fn keep_choice(&self, hand: &Hand) -> Option<Kept> {
        let map = hand.map(&self.full)?;
        let all = hand.to_keep(&self.full);
        let on = || all.iter().filter(|(one, _)| one.on);
        Some(Kept {
            map,
            sockets: on().filter(|(one, _)| !one.built_in).map(|(_, row)| KeptSocket { usb3: row.usb3.is_some_and(|half| half.on), type_c: row.plug == Plug::UsbC }).collect(),
            built_in: on().filter(|(one, row)| one.built_in && row.socket.in_use).count(),
            unmapped: self.check.unmapped(),
            by_hand: Some(all.into_iter().map(|(one, _)| one).collect()),
            rows: Vec::new(),
        })
    }

    fn keep_tried(&self) -> Option<Kept> {
        let sockets = self.check.sockets();
        Some(Kept {
            // Ports that the firmware calls unused only fill the places that nobody else wants.
            map: self.check.outcome(false).map.filter(|_| !self.found.is_empty())?,
            sockets: self.found.iter().map(|id| KeptSocket { usb3: sockets[*id].usb3, type_c: sockets[*id].type_c }).collect(),
            built_in: sockets.iter().filter(|s| s.kind == SocketKind::BuiltIn && s.in_use).count(),
            unmapped: self.check.unmapped(),
            by_hand: None,
            rows: Vec::new(),
        })
    }
}

/// The question before the result of the check takes the place of a choice by hand.
fn replaces(missing: Option<Question>) -> Question {
    let gone = "You have chosen the USB ports yourself before. If you go on, Hackbook uses what it has found here, and your switches and names are gone.";
    match missing {
        Some(ask) => Question { title: ask.title, body: format!("{}\n\n{gone}", ask.body) },
        None => Question { title: "Replace your own choice?".into(), body: gone.into() },
    }
}

impl Kept {
    /// The result, if this PC still has the same ports.
    pub fn if_it_fits(mut self, scan: Scan) -> Option<Kept> {
        let check = PortCheck::start(scan);
        // A result from an older Hackbook does not tell it.
        self.map.apple_names = check.apple_names();
        self.unmapped = check.unmapped();
        if !check.still_fits(&self.map) {
            return None;
        }
        // It also counted places that nobody can miss.
        self.map.left_out = self.map.left_out.min(check.missed_in(&self.map, self.sockets.len() + self.built_in));
        self.rows = self.by_hand.iter().flat_map(|names| table::rows_of_choice(&check, names, &self.map)).collect();
        Some(self)
    }

    /// The person has chosen the ports in the table.
    pub fn is_by_hand(&self) -> bool {
        self.by_hand.is_some()
    }

    pub fn page(&self) -> Page {
        if self.is_by_hand() { self.page_by_hand() } else { self.page_of_check() }
    }

    /// The page if the ports of this PC have no numbers any more, so that there is no check and no table. `None` if the
    /// person has not chosen anything that could be missed.
    pub fn page_without_numbers(&self) -> Option<Page> {
        self.is_by_hand().then(|| Page {
            number: next_number(),
            title: "Your USB ports can't be told apart",
            body: "The BIOS of this PC does not say which port is which. If a socket does not work in macOS, use another.".into(),
            saved: true,
            by_itself: false,
            skip: false,
            tip: None,
            rows: Vec::new(),
            found: 0,
            expected: 0,
            live: Line { title: "Nothing to choose here".into(), detail: "macOS decides which ports it uses.".into() },
            status: UNSURE.into(),
            enough: true,
            ask: None,
            note: Some(Line { title: DOES_NOT_FIT.into(), detail: "The ports of this PC have changed, for example by a BIOS setting. Hackbook uses the general set-up for USB now. Your choice is kept.".into() }),
            by_hand: false,
            automatic: None,
            fixed: true,
            table: None,
        })
    }

    fn page_by_hand(&self) -> Page {
        let n = self.sockets.len();
        let mut rows = self.rows.clone();
        let is_missed = rows.iter().any(|row| row.state == State::Care);
        rows.extend(self.unmapped.map(no_map));
        rows.extend(built_in(self.built_in));
        Page {
            number: next_number(),
            title: "You chose the USB ports yourself",
            body: "The startup files get exactly these. All other sockets stay off in macOS. Open your choice again to change it.".into(),
            saved: true,
            by_itself: false,
            skip: false,
            tip: self.unmapped.map(|_| more_room()),
            rows,
            found: n,
            expected: n,
            live: Line { title: format!("{n} {} chosen", plural(n, "socket")), detail: goes(n) },
            status: if is_missed { "Something that you use is off in macOS.".into() } else if self.unmapped.is_some() { UNSURE.into() } else { "Your own choice is used.".into() },
            enough: true,
            ask: None,
            note: None,
            by_hand: true,
            automatic: Some(table::automatic("Hackbook chooses the ports again. Your switches and names are gone.")),
            fixed: false,
            table: None,
        }
    }

    fn page_of_check(&self) -> Page {
        let n = self.sockets.len();
        let mut rows: Vec<Row> = self.sockets.iter().enumerate()
            .map(|(at, s)| Row { title: format!("Socket {}", at + 1), detail: kind(s.usb3, s.type_c).into(), state: State::Found })
            .collect();
        rows.extend(self.unmapped.map(no_map));
        rows.extend(built_in(self.built_in));
        Page {
            number: next_number(),
            title: if self.unmapped.is_some() { "Some USB sockets are not known" } else { "Your USB sockets are known" },
            body: "You have checked them on this PC before. Check again if a card or a BIOS setting has changed since then.".into(),
            saved: true,
            by_itself: false,
            skip: false,
            tip: (self.map.left_out > 0 || self.unmapped.is_some()).then(more_room),
            rows,
            found: n,
            expected: n,
            live: Line { title: format!("{n} {} found", plural(n, "socket")), detail: goes(n) },
            status: match self.map.left_out {
                0 if self.unmapped.is_some() => UNSURE.into(),
                0 => "Everything fits.".into(),
                _ => "There is no room for all. Check again and try only the sockets that you use.".into(),
            },
            enough: true,
            ask: None,
            note: None,
            by_hand: false,
            automatic: None,
            fixed: false,
            table: None,
        }
    }
}

fn goes(n: usize) -> String {
    format!("{} into the startup files.", if n == 1 { "It goes" } else { "They go" })
}

/// The limit is one of macOS, and nothing lifts it safely. But it counts for each controller on its own.
fn more_room() -> Line {
    Line { title: "Do you need more fast sockets?".into(), detail: "Plug a USB hub into a fast one: everything in it counts as one socket. Or add a USB card that works in macOS. It has its own 15 ports.".into() }
}

/// For the question before a build and for the finished files, if the person has chosen the ports by hand and the choice
/// does not fit any more.
pub fn choice_not_used() -> Question {
    Question::new(DOES_NOT_FIT, "The USB ports of this PC have changed, for example by a new card or a BIOS setting. So Hackbook chooses them by itself in these files. Your choice is kept. To choose again, open the page USB Ports.")
}

const DOES_NOT_FIT: &str = "Your own USB choice does not fit any more";
const UNSURE: &str = "Some sockets may stay off in macOS. You can go on.";

fn no_map(ports: usize) -> Row {
    Row { title: format!("A USB controller with {ports} ports"), detail: format!("Its ports can't be told apart. macOS uses only {MAX_PORTS} of them, so some sockets may stay off."), state: State::Care }
}

fn built_in(n: usize) -> Option<Row> {
    (n > 0).then(|| Row { title: format!("{n} built-in {}", plural(n, "device")), detail: "Such as a camera or Bluetooth. Hackbook keeps them too.".into(), state: State::BuiltIn })
}

fn kind(usb3: bool, type_c: bool) -> &'static str {
    match (usb3, type_c) {
        (_, true) => "USB-C",
        (true, _) => "USB 3",
        _ => "USB 2",
    }
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 { word.into() } else { format!("{word}s") }
}
