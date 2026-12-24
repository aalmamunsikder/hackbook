//! What can be updated, and what better waits. macOS installs its own updates: Hackbook only says what fits, and gets this PC
//! ready for it.

use super::{has_driver, release_of, Home, Known};
use crate::editor::{newest_opencore, Desk};
use hackbook_core::versions::Release;
use hackbook_host::mac::{self, Offer, Seen};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Act {
    /// "Update...", for OpenCore and its drivers.
    OpenCore,
    /// "Update...", for drivers alone.
    Drivers,
    /// "Get Ready..."
    Ready,
    /// A sheet that says more.
    More,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Item {
    /// The picture of a version of macOS, or else a sign.
    pub release: Option<Release>,
    pub icon: &'static str,
    pub title: String,
    pub text: String,
    /// "Up to date", and its colour: good, care or soft.
    pub state: Option<(&'static str, &'static str)>,
    pub act: Option<Act>,
    /// For the sheet that says more: paragraphs.
    pub more: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Updates {
    pub title: String,
    pub text: String,
    pub ready: Vec<Item>,
    pub newer: Vec<Item>,
}

/// One line of "Before you update macOS". Without an answer only the person can say it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ready {
    pub title: &'static str,
    pub text: String,
    pub done: Option<bool>,
    /// Seconds since 1970. The window writes the day after the text.
    pub at: Option<u64>,
}

/// What the startup files say when they are open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drivers {
    pub newer: usize,
    pub open: bool,
}

fn number(version: &str) -> Vec<u32> {
    version.split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

const COUNT: [&str; 7] = ["no", "one driver", "two drivers", "three drivers", "four drivers", "five drivers", "six drivers"];

fn drivers(count: usize) -> String {
    COUNT.get(count).map_or_else(|| format!("{count} drivers"), |word| (*word).to_owned())
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn opencore(seen: &Seen, newest: &str, files: Drivers) -> Item {
    let item = |title: String, text: String, state, act| Item { release: None, icon: "download", title, text, state, act, more: Vec::new() };
    let good = Some(("Up to date", "good"));
    match &seen.opencore {
        Some(now) if number(now) < number(newest) => {
            let title = if files.newer > 0 { format!("OpenCore {newest} and {}", drivers(files.newer)) } else { format!("OpenCore {newest}") };
            item(title, format!("You have {now}. Do this one first. Your settings stay, and you can go back."), None, Some(Act::OpenCore))
        }
        Some(now) if files.newer > 0 => item(capital(&drivers(files.newer)), format!("OpenCore {now} is up to date. The drivers are from other makers, and have newer versions."), None, Some(Act::Drivers)),
        Some(now) if files.open => item(format!("OpenCore {now} and its drivers"), "You have the newest versions that Hackbook knows.".into(), good, None),
        Some(now) => item(format!("OpenCore {now}"), "It is the newest version that Hackbook knows. Its drivers are in the startup files.".into(), good, Some(Act::Drivers)),
        None => item("OpenCore and its drivers".into(), "OpenCore did not tell its version. Hackbook finds it in the startup files.".into(), None, Some(Act::OpenCore)),
    }
}

/// `offers`: what Apple says. Nothing without the internet.
pub fn updates(seen: &Seen, offers: Option<&[Offer]>, newest: &str, files: Drivers) -> Updates {
    let release = seen.macos.as_deref().and_then(release_of);
    let version = seen.macos.clone().unwrap_or_default();
    let name = release.map_or("macOS".to_owned(), |release| format!("macOS {}", release.name()));
    let mut ready = vec![opencore(seen, newest, files)];
    let same = offers.into_iter().flatten().find(|offer| release_of(&offer.version) == release && number(&offer.version) > number(&version));
    let own = |title: String, text: String, state, act| Item { release, icon: "layers", title, text, state, act, more: Vec::new() };
    ready.push(match (same, offers) {
        (Some(offer), _) => {
            let text = if seen.patched {
                format!("You have {version}. It closes security holes. Afterwards the graphics need their driver again.")
            } else {
                format!("You have {version}. It closes security holes, and it is the same macOS for your drivers.")
            };
            own(offer.title.clone(), text, None, Some(Act::Ready))
        }
        (None, Some(_)) => own(format!("{name} {version}"), "Apple has nothing newer for this macOS.".into(), Some(("Up to date", "good")), None),
        (None, None) => own(format!("{name} {version}"), "Apple did not answer. Check the internet, and look again.".into(), Some(("Not sure", "soft")), None),
    });
    let mut newer = Vec::new();
    if release.is_some_and(|release| release < Release::Sequoia) {
        newer.push(Item {
            release: Some(Release::Sequoia),
            icon: "layers",
            title: "macOS Sequoia 15".into(),
            text: "It can be possible, but some drivers are made for one version only.".into(),
            state: Some(("Prepare it first", "soft")),
            act: Some(Act::More),
            more: vec![
                "Don't install it from System Settings alone. Your startup files are made for the macOS that you have now, and Wi-Fi or the picture could be gone afterwards.".into(),
                "Open Hackbook in Windows or Linux instead. It checks if this PC can run Sequoia, and makes the files and the stick for it. Then install it over your macOS. Your own files stay, but make a backup first.".into(),
            ],
        });
    }
    if release.is_some_and(|release| release < Release::Tahoe) {
        let tail = if release == Some(Release::Sequoia) { " Sequoia still gets security updates." } else { "" };
        newer.push(Item {
            release: Some(Release::Tahoe),
            icon: "layers",
            title: "macOS Tahoe 26".into(),
            text: format!("The sound of the PC itself needs extra work there.{tail}"),
            state: Some(("Better wait", "care")),
            act: Some(Act::More),
            more: vec![
                "Apple took the old driver for built-in sound out of Tahoe. Sockets and speakers of a PC stay silent until somebody puts it back, and every update takes it away again. USB sound works.".into(),
                "Graphics cards that need a driver from OpenCore Legacy Patcher are not safe there yet either.".into(),
                "If you want it all the same, make new startup files for Tahoe in Windows or Linux, and try it on another drive first.".into(),
            ],
        });
    }
    newer.push(Item {
        release: None,
        icon: "layers",
        title: "macOS Golden Gate 27".into(),
        text: "It needs a Mac with an Apple chip. Tahoe is the last version for PCs.".into(),
        state: Some(("Not for PCs", "soft")),
        act: None,
        more: Vec::new(),
    });
    let count = ready.iter().filter(|item| item.state.is_none()).count();
    let title = match count {
        0 => "Everything is up to date",
        1 => "One update fits this PC",
        _ => "Two updates fit this PC",
    };
    Updates { title: title.into(), text: "Hackbook compares every update with the parts and the drivers of this PC.".into(), ready, newer }
}

pub fn ready(seen: &Seen, known: &Known, newest: &str) -> Vec<Ready> {
    let current = seen.opencore.as_deref().is_some_and(|now| number(now) >= number(newest));
    let line = |title, text: String, done, at| Ready { title, text, done, at };
    let mut all = vec![
        match &seen.opencore {
            Some(now) if current => line("OpenCore is up to date", format!("{now}, and macOS has started with it."), Some(true), None),
            Some(now) => line("OpenCore is up to date", format!("Not yet: you have {now}. Update it first."), Some(false), None),
            None => line("OpenCore is up to date", "Hackbook could not find that out.".into(), Some(false), None),
        },
        match known.copied {
            Some(at) => line("The startup files are copied", "Hackbook keeps them on this PC. Copied".into(), Some(true), Some(at)),
            None => line("The startup files are copied", "Not yet. Open Backups once, and Hackbook makes a copy.".into(), Some(false), None),
        },
        match &known.rescue {
            Some(stick) => line("The USB stick starts this PC", format!("You started from {}", stick.drive), Some(true), Some(stick.at)),
            None => line("The USB stick starts this PC", "Hackbook has not seen it yet. Start from it once, and open Hackbook.".into(), Some(false), None),
        },
        line("I have a backup of my own files", "Hackbook can't see that. Time Machine makes one.".into(), None, None),
    ];
    if seen.patched && has_driver(seen) {
        all.push(line("I know that the picture gets slow", "The update takes the graphics driver away. Hackbook helps you to bring it back.".into(), None, None));
    }
    all
}

impl Home {
    /// Asks Apple too, so it can take a minute.
    pub fn updates(&self, desk: &Desk) -> Updates {
        let seen = self.last();
        let offers = mac::offers(self.programs.as_ref());
        updates(&seen, offers.as_deref(), &newest_opencore(), Drivers { newer: desk.newer_drivers().unwrap_or(0), open: desk.is_open() })
    }

    pub fn ready(&self) -> Vec<Ready> {
        ready(&self.last(), &self.known(), &newest_opencore())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{healthy, NOW};
    use super::*;
    use crate::installed::Rescue;

    fn offer(version: &str) -> Offer {
        Offer { title: format!("macOS Sequoia {version}"), version: version.into() }
    }

    fn titles(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.title.as_str()).collect()
    }

    #[test]
    fn opencore_comes_before_macos() {
        let offers = [offer("26.7.5"), offer("15.8.5")];
        let view = updates(&healthy(), Some(&offers), "1.0.8", Drivers { newer: 3, open: true });
        assert_eq!(view.title, "Two updates fit this PC");
        assert_eq!(titles(&view.ready), ["OpenCore 1.0.8 and three drivers", "macOS Sequoia 15.8.5"]);
        assert_eq!((view.ready[0].act, view.ready[1].act), (Some(Act::OpenCore), Some(Act::Ready)));
        assert_eq!(titles(&view.newer), ["macOS Tahoe 26", "macOS Golden Gate 27"]);
        assert_eq!((view.newer[0].state, view.newer[1].act), (Some(("Better wait", "care")), None));
    }

    /// Without the internet nobody knows, so nothing is called up to date.
    #[test]
    fn no_answer_is_not_up_to_date() {
        let mut seen = healthy();
        seen.opencore = Some("1.0.8".into());
        let view = updates(&seen, None, "1.0.8", Drivers::default());
        assert_eq!((view.ready[0].state, view.ready[1].state), (Some(("Up to date", "good")), Some(("Not sure", "soft"))));
        let view = updates(&seen, Some(&[]), "1.0.8", Drivers { newer: 1, open: true });
        assert_eq!((view.title.as_str(), titles(&view.ready)), ("One update fits this PC", vec!["One driver", "macOS Sequoia 15.8.4"]));
        // An offer that is older than what runs here, as after a beta.
        assert_eq!(updates(&seen, Some(&[offer("15.8.3")]), "1.0.8", Drivers::default()).ready[1].act, None);
        // 1.0.10 is newer than 1.0.8.
        seen.opencore = Some("1.0.10".into());
        assert_eq!(updates(&seen, Some(&[]), "1.0.8", Drivers::default()).title, "Everything is up to date");
    }

    #[test]
    fn older_and_newer_macos() {
        let mut seen = healthy();
        seen.macos = Some("12.7.6".into());
        let view = updates(&seen, Some(&[]), "1.0.8", Drivers::default());
        assert_eq!(titles(&view.newer), ["macOS Sequoia 15", "macOS Tahoe 26", "macOS Golden Gate 27"]);
        assert!(!view.newer[1].text.contains("still gets"));
        seen.macos = Some("26.7.5".into());
        assert_eq!(titles(&updates(&seen, Some(&[]), "1.0.8", Drivers::default()).newer), ["macOS Golden Gate 27"]);
        // Not even the version is known.
        assert_eq!(updates(&Seen::default(), None, "1.0.8", Drivers::default()).ready[0].act, Some(Act::OpenCore));
    }

    #[test]
    fn before_an_update_of_macos() {
        let mut seen = healthy();
        let done = |seen: &Seen, known: &Known| ready(seen, known, "1.0.8").into_iter().map(|line| line.done).collect::<Vec<_>>();
        assert_eq!(done(&seen, &Known::default()), [Some(false), Some(false), Some(false), None]);
        seen.opencore = Some("1.0.8".into());
        seen.patched = true;
        let known = Known { copied: Some(NOW), rescue: Some(Rescue { drive: "SanDisk Ultra".into(), at: NOW }), ..Known::default() };
        assert_eq!(done(&seen, &known), [Some(true), Some(true), Some(true), None, None]);
    }
}
