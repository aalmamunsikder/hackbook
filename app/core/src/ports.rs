//! The check of the USB ports: what the page shows while the person tries one socket after the
//! other. The rules are in `hackbook-ports`. Names of devices are only for the screen and are
//! never saved.

use crate::words::Question;
use hackbook_ports::{PortCheck, Scan, Socket, SocketKind, UsbMap, MAX_PORTS};
use serde::{Deserialize, Serialize};

/// The page, whole after every change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Page {
    pub title: &'static str,
    pub body: String,
    /// The result of a check from before. Nothing is watched.
    pub saved: bool,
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct KeptSocket {
    usb3: bool,
    type_c: bool,
}

/// One running check.
#[derive(Clone, Debug)]
pub struct Watch {
    check: PortCheck,
    /// Sockets in the order in which they were found. Socket 1 is the first of them.
    found: Vec<usize>,
    /// How many were there before the person did anything.
    at_start: usize,
    /// The firmware tells which ports are sockets, so the page can say when all were found.
    counted: bool,
    last: Option<Last>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Last {
    New(usize),
    Again(usize),
}

impl Watch {
    /// `None` if the ports of this PC can't be told apart. The usual set-up stays then.
    pub fn start(scan: Scan) -> Option<Watch> {
        let check = PortCheck::start(scan);
        if !check.can_map() {
            return None;
        }
        let mut watch = Watch { check, found: Vec::new(), at_start: 0, counted: false, last: None };
        watch.collect();
        watch.counted = watch.check.sockets().iter().any(|s| s.kind == SocketKind::Outside && !s.tried);
        watch.at_start = watch.found.len();
        Some(watch)
    }

    /// Takes a new look at the ports.
    pub fn look(&mut self, scan: Scan) {
        let in_use: Vec<usize> = self.check.sockets().iter().filter(|s| s.in_use).map(|s| s.id).collect();
        let fresh = self.check.update(scan);
        let before = self.found.len();
        self.collect();
        if self.found.len() > before {
            self.last = Some(Last::New(self.found.len()));
            return;
        }
        // The fast half of a device can come a moment after the slow one. That is nothing new.
        let again = fresh.iter().filter(|id| !in_use.contains(id)).find_map(|id| self.found.iter().position(|f| f == id));
        if let Some(at) = again {
            self.last = Some(Last::Again(at + 1));
        }
    }

    fn collect(&mut self) {
        for socket in self.check.sockets() {
            if socket.kind == SocketKind::Outside && socket.tried && !self.found.contains(&socket.id) {
                self.found.push(socket.id);
            }
        }
    }

    pub fn page(&self) -> Page {
        let (sockets, outcome) = (self.check.sockets(), self.check.outcome(false));
        let of_kind = |kind| sockets.iter().filter(move |s: &&Socket| s.kind == kind);
        let (found, expected) = (self.found.len(), of_kind(SocketKind::Outside).count());
        let waiting = expected - found;
        let mut rows: Vec<Row> = self.found.iter().enumerate().map(|(at, id)| {
            let socket = &sockets[*id];
            let name = socket.device.as_deref().filter(|_| socket.in_use);
            let what = kind(socket.usb3, socket.type_c);
            let (detail, state) = if outcome.only_slow.contains(id) {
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
        rows.extend(built_in(of_kind(SocketKind::BuiltIn).filter(|s| s.in_use).count()));

        let lost_found = self.found.iter().any(|id| outcome.left_out.contains(id));
        let used: usize = sockets.iter().filter(|s| s.kind != SocketKind::Unclear).map(|s| s.ports).sum();
        let status = if lost_found {
            "There is no room for all. Check again and try only the sockets that you use.".into()
        } else if !outcome.left_out.is_empty() {
            "There is no room for all. The sockets that you try come first.".into()
        } else if used <= MAX_PORTS {
            format!("{used} of {MAX_PORTS} ports are used. Everything fits.")
        } else {
            "Everything fits.".into()
        };
        Page {
            title: "Try your USB sockets",
            body: self.why(),
            saved: false,
            rows,
            found,
            expected,
            live: self.live(waiting),
            status,
            enough: found > 0 && outcome.map.is_some(),
            ask: (waiting > 0).then(|| Question {
                title: "Did you try every socket?".into(),
                body: format!(
                    "This PC should have {waiting} more. Some can be inside, where you can't reach them. If you can't find {}, go on. {}",
                    if waiting == 1 { "it" } else { "them" },
                    if outcome.left_out.is_empty() { "macOS can use them too." } else { "macOS may not be able to use all of them." },
                ),
            }),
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
            Some(Last::Again(at)) => line(format!("This is socket {at}"), "You have tried it already. Try another one."),
            Some(Last::New(_)) if waiting == 0 && self.counted && n > 1 => line(format!("All {n} sockets found"), next),
            Some(Last::New(at)) => line(format!("Found socket {at}"), next),
            None if self.at_start > 0 => line(
                format!("{n} {} in use", plural(n, "socket")),
                "Now plug a stick into the ones that are free.",
            ),
            None => line("Waiting for the first socket".into(), "Plug in a USB stick now."),
        }
    }

    /// The map for the startup files. `None` if there is nothing to keep.
    pub fn keep(&self) -> Option<Kept> {
        let sockets = self.check.sockets();
        Some(Kept {
            // Ports that the firmware calls unused only fill the places that nobody else wants.
            map: self.check.outcome(false).map.filter(|_| !self.found.is_empty())?,
            sockets: self.found.iter().map(|id| KeptSocket { usb3: sockets[*id].usb3, type_c: sockets[*id].type_c }).collect(),
            built_in: sockets.iter().filter(|s| s.kind == SocketKind::BuiltIn && s.in_use).count(),
        })
    }
}

impl Kept {
    /// This PC still has the same ports.
    pub fn still_fits(&self, scan: Scan) -> bool {
        PortCheck::start(scan).still_fits(&self.map)
    }

    pub fn page(&self) -> Page {
        let n = self.sockets.len();
        let mut rows: Vec<Row> = self.sockets.iter().enumerate()
            .map(|(at, s)| Row { title: format!("Socket {}", at + 1), detail: kind(s.usb3, s.type_c).into(), state: State::Found })
            .collect();
        rows.extend(built_in(self.built_in));
        Page {
            title: "Your USB sockets are known",
            body: "You have checked them on this PC before. Check again if a card or a BIOS setting has changed since then.".into(),
            saved: true,
            rows,
            found: n,
            expected: n,
            live: Line { title: format!("{n} {} found", plural(n, "socket")), detail: "They go into the startup files.".into() },
            status: match self.map.left_out {
                0 => "Everything fits.".into(),
                _ => "There is no room for all. Check again and try only the sockets that you use.".into(),
            },
            enough: true,
            ask: None,
        }
    }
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
