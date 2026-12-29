//! A PC that does not wake up after a long sleep. Often macOS has saved its memory to the drive and turned the PC off, and
//! a hackintosh does not come back from that. No log of macOS says so afterwards (see `hackbook_host::mac::Missed`), so
//! the page about it opens only when the person says that the PC does not wake up, and its title promises nothing.
//!
//! The change is one of macOS and not of the startup files. The values from before are kept with the other answers.

use super::repairs::{moments, slept, step, Card, Do, Moment, Problem, Repair};
use super::{day_words, failed, night_words, Home, Known, DAY, NIGHT};
use hackbook_build::{Host, RealHost};
use hackbook_core::guide::Line;
use hackbook_core::make::{Failure, FailureKind};
use hackbook_host::mac::{self, Denied, Hibernation, Missed, Power, Rest, Seen, Setting};
use serde::{Deserialize, Serialize};
use std::sync::PoisonError;

/// Hackbook has turned hibernation off in macOS.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoHibernation {
    /// Seconds since 1970.
    pub at: u64,
    /// Only what was changed, with the values from before, for each power source.
    pub before: Hibernation,
    /// Whether it helped, once the person has said so. After a no the values from before are back.
    #[serde(default)]
    pub helped: Option<bool>,
}

/// What a button of these pages does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    /// "Change Settings"
    TurnOff,
    /// "Undo"
    Undo,
    Helped,
    DidNotHelp,
}

/// A gray field with a sign.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Note {
    pub icon: &'static str,
    pub title: &'static str,
    pub text: &'static str,
}

/// One row of the question before the change: what it is, and its name in macOS.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Named {
    pub title: &'static str,
    pub name: &'static str,
}

const EMPTY: &str = "If the battery runs empty, unsaved work is lost.";
const TIMES: &str = "The times come from macOS.";

fn is_on(now: &Hibernation, power: Power, setting: Setting) -> bool {
    now.get(&power).and_then(|now| now.get(&setting)).is_some_and(|value| *value != 0)
}

/// The change, as long as macOS still has a part of it, and whether it has all of it. An update of macOS or the person can
/// have set the values anew.
pub(super) fn left<'a>(seen: &Seen, known: &'a Known) -> Option<(&'a NoHibernation, bool)> {
    let change = known.no_hibernation.as_ref().filter(|change| change.helped != Some(false))?;
    let Some(now) = &seen.hibernation else { return Some((change, true)) };
    let on: Vec<bool> = change.before.iter().flat_map(|(power, settings)| settings.keys().map(|setting| is_on(now, *power, *setting))).collect();
    on.contains(&false).then(|| (change, !on.contains(&true)))
}

/// The change, if macOS has all of it. Only then a night says something about it.
fn in_use<'a>(seen: &Seen, known: &'a Known) -> Option<&'a NoHibernation> {
    left(seen, known).filter(|(_, whole)| *whole).map(|(change, _)| change)
}

/// A night without a waking, if nothing newer is known and nobody has changed anything against it since then.
pub(super) fn missed<'a>(seen: &'a Seen, known: &Known) -> Option<&'a Missed> {
    let changed = in_use(seen, known).map_or(0, |change| change.at);
    seen.missed.as_ref().filter(|missed| missed.since > changed && seen.rest.as_ref().is_none_or(|rest| missed.since > rest.since))
}

/// What has happened since the change.
#[derive(Debug, PartialEq, Eq)]
enum Since<'a> {
    Nothing,
    Slept(&'a Rest),
    Missed(&'a Missed),
    /// The log has no sleep since then. But it can miss the last lines before a PC that does not come back.
    Restarted,
}

fn since<'a>(seen: &'a Seen, at: u64) -> Since<'a> {
    let rest = seen.rest.as_ref().filter(|rest| rest.since > at && rest.long >= NIGHT);
    match (rest, seen.missed.as_ref().filter(|missed| missed.since > at)) {
        (rest, Some(missed)) if rest.is_none_or(|rest| missed.since > rest.since) => Since::Missed(missed),
        (Some(rest), _) => Since::Slept(rest),
        _ if seen.booted.is_some_and(|booted| booted > at) => Since::Restarted,
        _ => Since::Nothing,
    }
}

/// The row of the overview and the tile, while nobody has said if the change helped: what to say, and whether it is a question.
pub(super) fn waits(seen: &Seen, known: &Known) -> Option<(&'static str, bool)> {
    let change = in_use(seen, known).filter(|change| change.helped.is_none())?;
    Some(if since(seen, change.at) == Since::Nothing { ("Let it sleep for a night to try the change.", false) } else { ("Did the change for sleep help?", true) })
}

fn is_laptop(seen: &Seen) -> bool {
    seen.is_laptop() || seen.hibernation.as_ref().is_some_and(|now| now.contains_key(&Power::Battery))
}

/// "today at 14:20", "yesterday" or "on 20 December"
fn changed_words(at: u64, now: u64, offset: Option<i64>) -> String {
    let here = |time: u64| time.saturating_add_signed(offset.unwrap_or(0));
    match (here(now) / DAY).checked_sub(here(at) / DAY) {
        Some(0) if offset.is_some() => format!("today at {:02}:{:02}", here(at) % DAY / 3600, here(at) % 3600 / 60),
        Some(1) => "yesterday".into(),
        _ => day_words(at, now, offset),
    }
}

/// The night without a waking. Nothing is written down between its two moments.
fn missed_moments(missed: &Missed) -> Vec<Moment> {
    vec![
        Moment { at: missed.slept.clone(), title: "Went to sleep", detail: "", icon: "moon", alone: false },
        Moment { at: missed.started.clone(), title: "Did not wake up", detail: "It started from the beginning", icon: "again", alone: true },
    ]
}
const NO_WAKING: &str = "macOS wrote down no waking in between.";

fn page(title: &str, text: String) -> Repair {
    Repair {
        id: Problem::Sleep,
        name: "Sleep",
        icon: "moon",
        title: title.into(),
        text,
        night_title: "",
        night: Vec::new(),
        slept: None,
        cards: Vec::new(),
        steps_title: None,
        steps: Vec::new(),
        notes: Vec::new(),
        status: None,
        asks: false,
        waits: false,
        no_yes: false,
        no_wake: false,
        settings: false,
        said_no: false,
        drive: false,
        goes: None,
    }
}

impl Repair {
    fn with_missed(mut self, missed: &Missed, title: &'static str) -> Repair {
        (self.night, self.night_title, self.slept) = (missed_moments(missed), title, Some(NO_WAKING.into()));
        self
    }

    fn with_rest(mut self, rest: &Rest, title: &'static str) -> Repair {
        (self.night, self.night_title, self.slept) = (moments(rest), title, Some(slept(rest)));
        self
    }

    /// The last night of all, whether it ended well or not.
    fn with_last(self, seen: &Seen, title: &'static str) -> Repair {
        match (&seen.missed, &seen.rest) {
            (Some(missed), rest) if rest.as_ref().is_none_or(|rest| missed.since > rest.since) => self.with_missed(missed, title),
            (_, Some(rest)) => self.with_rest(rest, title),
            _ => self,
        }
    }
}

/// What helps beside the settings.
fn other_ways(laptop: bool) -> Vec<Line> {
    vec![
        step("Press the power button for a moment", "The keyboard does not wake every PC."),
        if laptop {
            step("Shut it down instead of closing the lid", "Then nothing gets lost until you know the reason.")
        } else {
            step("If only the screen stays dark", "Take its cable out and plug it in again. Then try another socket of the graphics card.")
        },
        step("Ask an AI agent or a forum", "Say that the PC does not wake up. The graphics are a usual reason."),
    ]
}

/// The person has said that the PC does not wake up.
pub fn no_wake(seen: &Seen, known: &Known, now: u64) -> Repair {
    let laptop = is_laptop(seen);
    let on = seen.hibernation.as_ref().map(mac::turned_on);
    let last = known.no_hibernation.as_ref().filter(|change| change.helped == Some(false));
    let settings: Vec<Named> = Setting::ALL.into_iter().filter(|setting| on.iter().flat_map(|on| on.values()).any(|on| on.contains_key(setting))).map(|setting| Named {
        name: setting.name(),
        title: match setting {
            Setting::HibernateMode => "Copy of the memory on the drive",
            Setting::Standby => "Hibernation after a long sleep",
            // On a desktop too, so there is no word about a charger. pmset(1): "a lower power chipset sleep", for a law about energy.
            Setting::AutoPowerOff => "Hibernation to save energy",
        },
    }).collect();
    let number = match settings.len() {
        1 => "one setting",
        2 => "two settings",
        _ => "three settings",
    };
    let card = |text: String| Card { icon: "moon", title: "Sleep without hibernating".into(), text, button: "Change Sleep Settings...", act: Do::Hibernation { settings: settings.clone(), again: last.is_some(), warning: laptop.then_some(EMPTY) } };
    let mut view = match (&on, last) {
        (None, _) => Repair { steps: other_ways(laptop), ..page("macOS does not say how it sleeps", "So Hackbook has no settings to offer here. These ways can help.".into()) },
        (Some(on), _) if on.is_empty() => Repair { steps: other_ways(laptop), ..page("This PC does not hibernate", "macOS keeps its memory running and does not turn the PC off, so something else keeps it from waking up.".into()) },
        (Some(_), Some(last)) => Repair {
            cards: vec![card(format!("You tried this {}, and it did not help. You can try it once more.", day_words(last.at, now, seen.offset)))],
            steps_title: Some("Try these first"),
            steps: other_ways(laptop),
            ..page("Something else keeps it from waking up", "The settings from before are back. Try these ways one after the other.".into())
        },
        (Some(_), None) => Repair {
            cards: vec![card(format!("macOS then stays asleep until you wake it. This changes {number} of macOS, not the startup files."))],
            steps_title: Some("After the change"),
            steps: vec![
                step("Let it sleep for a night", "Choose Sleep in the Apple menu. Save your work first."),
                step("Look here again", "If it did not help, Undo brings the settings from before back."),
            ],
            ..page("Hibernation can be the reason", "During a long sleep, macOS can save its memory to the drive and turn the PC off. This is called hibernation, and many hackintoshes don't wake up from it.".into())
        },
    };
    // A part of an earlier change is still there, and with it the way back.
    if !view.cards.is_empty() {
        view.cards.extend(undo_card(seen, known, now));
    }
    view = view.with_last(seen, "The last sleep");
    view.status = Some(match (view.night.is_empty(), view.cards.is_empty()) {
        (false, false) => "The times come from macOS. Nothing is changed until you say so.",
        (false, true) => TIMES,
        _ => "Nothing is changed until you say so.",
    });
    view
}

/// The change with its way back, as long as one of the settings is off because of Hackbook.
pub(super) fn undo_card(seen: &Seen, known: &Known, now: u64) -> Option<Card> {
    let (change, whole) = left(seen, known)?;
    let when = changed_words(change.at, now, seen.offset);
    let (title, text) = if whole {
        ("macOS sleeps without hibernating", format!("Changed {when}. Hackbook kept the settings from before."))
    } else {
        ("Only a part of the change is left", format!("Changed {when}. Some settings are on again. Undo brings all of them back as they were."))
    };
    Some(Card { icon: "moon", title: title.into(), text, button: "Undo...", act: Do::Undo })
}

/// The page while nobody has said if the change helped.
pub(super) fn after_change(seen: &Seen, known: &Known, now: u64) -> Option<Repair> {
    let change = in_use(seen, known).filter(|change| change.helped.is_none())?;
    let cards = undo_card(seen, known, now).into_iter().collect();
    let what = since(seen, change.at);
    if what == Since::Nothing {
        let mut notes = Vec::new();
        if is_laptop(seen) {
            notes.push(Note { icon: "caution", title: "Save your work before you close the lid", text: "If the battery runs empty, unsaved work is lost. At home, leave the charger plugged in overnight." });
        }
        notes.push(Note { icon: "about", title: "If it does not wake up", text: "Press the power button for a moment. If the screen stays dark, hold the button for about 10 seconds until the PC is off. Turn it on again and open Hackbook. It then asks if the change helped." });
        let view = Repair { cards, notes, waits: true, settings: true, status: Some("After the next long sleep, Hackbook asks if it helped."), ..page("Let it sleep for a night", "Choose Sleep in the Apple menu. Then look here again.".into()) };
        return Some(view.with_last(seen, "Before the change"));
    }
    let hours = |rest: &Rest| (rest.asleep + 30) / 60;
    let text = match &what {
        Since::Slept(rest) if hours(rest) > 1 => format!("This PC slept for {} hours after the change. Did it wake up as it should?", hours(rest)),
        Since::Slept(_) => "This PC slept for an hour after the change. Did it wake up as it should?".into(),
        Since::Missed(_) => "This PC went to sleep after the change, and macOS wrote down no waking.".into(),
        _ => "Did this PC wake up as it should?".into(),
    };
    let notes = vec![Note { icon: "about", title: "If it did not help", text: "Choose It Did Not Help. Hackbook then brings the settings from before back and shows what to try next." }];
    let view = Repair { cards, notes, asks: true, settings: true, no_yes: matches!(what, Since::Missed(_)), status: Some(TIMES), ..page("Did it help?", text) };
    Some(match what {
        Since::Slept(rest) => view.with_rest(rest, "After the change"),
        Since::Missed(missed) => view.with_missed(missed, "After the change"),
        _ => Repair { status: Some("Undo brings the settings from before back."), ..view },
    })
}

/// The page about a night without a waking, before the person has said anything about it.
pub(super) fn maybe_missed(missed: &Missed, laptop: bool, now: u64) -> Repair {
    let empty = if laptop { "Then nothing is wrong. An empty battery looks the same." } else { "Then nothing is wrong. A cut in the power looks the same." };
    let steps = vec![
        step("Does it not wake up?", "Choose It Does Not Wake Up. Hackbook then shows what can help."),
        step("Was it turned off while it slept?", empty),
    ];
    let text = format!("It went to sleep {} at {}, and at {} it started from the beginning.", night_words(&missed.day, now), missed.slept, missed.started);
    Repair { steps, no_wake: true, ..page("macOS wrote down no waking", text) }.with_missed(missed, "The last sleep")
}

impl Home {
    /// What macOS has set now. The person can have changed it since the last look.
    pub(super) fn sees_hibernation(&self) -> Option<Hibernation> {
        let now = mac::hibernation(self.programs.as_ref());
        if let Some(seen) = self.seen.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
            seen.hibernation.clone_from(&now);
        }
        now
    }

    /// The person has said that the PC does not wake up.
    pub fn no_wake(&self) -> Repair {
        self.last();
        self.sees_hibernation();
        no_wake(&self.last(), &self.known(), RealHost.now())
    }

    /// Changes the settings of macOS, or takes that back.
    pub fn hibernation(&self, answer: Answer) -> Result<(), Failure> {
        // The window for the password can stay open for minutes. Until then nobody else changes these settings.
        let _window = self.only_window()?;
        match (answer, self.known().no_hibernation) {
            (Answer::TurnOff, last) => self.turn_off(last),
            (_, None) => Err(failed("There is nothing to undo", "Hackbook has not changed how macOS sleeps.")),
            (Answer::Helped, Some(change)) => self.keep_change(Some(NoHibernation { helped: Some(true), ..change })),
            (Answer::Undo, Some(change)) => {
                self.bring_back(&change)?;
                self.keep_change(None)
            }
            (Answer::DidNotHelp, Some(change)) => {
                self.bring_back(&change)?;
                self.keep_change(Some(NoHibernation { helped: Some(false), ..change }))
            }
        }
    }

    /// The values from before are safe on the drive before anything changes.
    fn turn_off(&self, last: Option<NoHibernation>) -> Result<(), Failure> {
        let on = self.sees_hibernation().map(|now| mac::turned_on(&now)).filter(|on| !on.is_empty()).ok_or_else(|| failed("There is nothing to change", "macOS does not hibernate on this PC, or does not tell. Nothing was changed."))?;
        let before = with_earlier(&on, last.as_ref());
        self.keep_change(Some(NoHibernation { at: RealHost.now(), before, helped: None }))?;
        let done = mac::set_hibernation(self.programs.as_ref(), &mac::off(&on));
        let now = self.sees_hibernation().map(|now| mac::turned_on(&now));
        match done {
            Ok(()) => Ok(()),
            Err(denied) if now.as_ref() == Some(&on) => {
                self.keep_change(last)?;
                Err(not_done(denied))
            }
            // The way back stays.
            Err(_) => Err(half_done(now.is_some())),
        }
    }

    fn bring_back(&self, change: &NoHibernation) -> Result<(), Failure> {
        let mut before = change.before.clone();
        // A newer macOS can have one setting less.
        let now = self.sees_hibernation();
        if let Some(now) = &now {
            before.iter_mut().for_each(|(power, settings)| settings.retain(|setting, _| now.get(power).is_some_and(|now| now.contains_key(setting))));
            before.retain(|_, settings| !settings.is_empty());
            let same = before.iter().all(|(power, settings)| settings.iter().all(|(setting, value)| now[power][setting] == *value));
            if same {
                return Ok(());
            }
        }
        let done = mac::set_hibernation(self.programs.as_ref(), &before);
        let after = self.sees_hibernation();
        match done {
            Ok(()) => Ok(()),
            Err(denied) if after == now => Err(not_done(denied)),
            Err(_) => Err(half_done(after.is_some())),
        }
    }

    /// Everything else that Hackbook remembers stays as it is now, and not as it was before the password.
    fn keep_change(&self, change: Option<NoHibernation>) -> Result<(), Failure> {
        self.change_known(|known| known.no_hibernation = change).map(drop).map_err(|_| failed("This could not be saved", "Check that your drive has free space, and try again. Hackbook changes nothing without the way back."))
    }
}

/// What to remember before the settings that are on go off. A setting that an earlier change has turned off, and that nobody
/// has turned on since then, keeps its value from before that change. Otherwise only the last change could be undone.
fn with_earlier(on: &Hibernation, earlier: Option<&NoHibernation>) -> Hibernation {
    let mut before = on.clone();
    for (power, settings) in earlier.filter(|change| change.helped != Some(false)).iter().flat_map(|change| &change.before) {
        for (setting, value) in settings.iter().filter(|(setting, _)| !is_on(on, *power, **setting)) {
            before.entry(*power).or_default().insert(*setting, *value);
        }
    }
    before
}

/// `seen`: macOS says what is set now.
fn half_done(seen: bool) -> Failure {
    if seen {
        Failure::new(FailureKind::Stopped, "Only a part of the sleep settings was changed", "macOS did not take all of them. Nothing is lost: Hackbook kept the settings from before, and Undo brings them back.")
    } else {
        Failure::new(FailureKind::Stopped, "macOS does not say if the settings were changed", "Nothing is lost: Hackbook kept the settings from before, and Undo brings them back.")
    }
}

fn not_done(denied: Denied) -> Failure {
    let title = "The sleep settings were not changed";
    match denied {
        Denied::NoPassword => Failure::new(FailureKind::NoPassword, title, "macOS did not do it. Nothing is lost, and you can try it again at any time."),
        Denied::Failed => failed(title, "The password was right, but macOS did not take the change. Nothing is lost. A new try asks for the password again and most likely ends in the same way."),
    }
}

#[cfg(test)]
mod tests {
    use super::super::repairs::{repair, tiles, Around};
    use super::super::tests::{healthy, NOW};
    use super::super::{overview, State};
    use super::*;
    use hackbook_core::after::Id;

    /// After a password that was right, nobody is told that it was missing.
    #[test]
    fn a_failure_is_not_a_missing_password() {
        assert_eq!([Denied::NoPassword, Denied::Failed].map(|denied| not_done(denied).kind), [FailureKind::NoPassword, FailureKind::Other]);
        assert!(not_done(Denied::Failed).body.contains("password was right"));
    }

    fn settings(values: &str) -> Hibernation {
        serde_json::from_str(values).unwrap()
    }

    fn on() -> Hibernation {
        settings(r#"{"battery":{"hibernatemode":3,"standby":1,"autopoweroff":1},"charger":{"hibernatemode":3,"standby":0,"autopoweroff":1}}"#)
    }

    /// The last night has no waking, and before the change it had hibernation.
    fn laptop() -> Seen {
        let mut seen = healthy();
        seen.rest = None;
        (seen.model, seen.hibernation, seen.missed) = (Some("MacBookPro16,3".into()), Some(on()), Some(night(NOW - 13 * 3600)));
        seen
    }

    fn night(since: u64) -> Missed {
        Missed { day: "2026-12-23".into(), slept: "23:00".into(), started: "07:30".into(), since, long: 510 }
    }

    /// As macOS and Hackbook know it after the change.
    fn changed(seen: &mut Seen, at: u64) -> Known {
        let before = mac::turned_on(&on());
        seen.hibernation = Some(on().into_iter().map(|(power, settings)| (power, settings.into_keys().map(|setting| (setting, 0)).collect())).collect());
        Known { no_hibernation: Some(NoHibernation { at, before, helped: None }), ..Known::default() }
    }

    fn look(seen: &Seen, known: &Known) -> Repair {
        repair(Problem::Sleep, seen, known, &Around::default(), NOW)
    }

    fn names(view: &Repair) -> Vec<&'static str> {
        view.cards.iter().flat_map(|card| match &card.act {
            Do::Hibernation { settings, .. } => settings.iter().map(|one| one.name).collect(),
            _ => Vec::new(),
        }).collect()
    }

    /// The log can't tell why a sleep did not end, so the settings come only after the word of the person.
    #[test]
    fn the_settings_are_offered_only_to_a_person_who_says_so() {
        let (seen, known) = (laptop(), Known::default());
        let view = look(&seen, &known);
        assert_eq!((view.title.as_str(), view.no_wake, view.cards.len()), ("macOS wrote down no waking", true, 0));
        assert_eq!(view.text, "It went to sleep last night at 23:00, and at 07:30 it started from the beginning.");
        assert_eq!(view.night.iter().map(|moment| moment.title).collect::<Vec<_>>(), ["Went to sleep", "Did not wake up"]);
        let sleep = |known: &Known| overview(&seen, known, NOW).rows.into_iter().find(|row| row.id == Id::Sleep).unwrap();
        assert_eq!((sleep(&known).detail.as_str(), sleep(&known).state), ("macOS wrote down no waking last night.", State::Open));
        assert!(tiles(&seen, &known, NOW)[1].found);
        // After a good night there is no word about it, but the person can still say it.
        let good = Seen { hibernation: Some(on()), ..healthy() };
        assert!(look(&good, &known).no_wake && look(&good, &known).title == "It sleeps well");
        let view = no_wake(&seen, &known, NOW);
        assert_eq!((view.title.as_str(), view.night.len(), names(&view)), ("Hibernation can be the reason", 2, vec!["hibernatemode", "standby", "autopoweroff"]));
        assert!(view.cards[0].text.contains("three settings of macOS, not the startup files"));
    }

    #[test]
    fn only_settings_that_exist_and_change_are_named() {
        let mut seen = laptop();
        seen.hibernation = Some(settings(r#"{"charger":{"hibernatemode":0,"standby":1}}"#));
        let view = no_wake(&seen, &Known::default(), NOW);
        assert_eq!(names(&view), ["standby"]);
        assert!(view.cards[0].text.contains("one setting of macOS"));
        let warning = |seen: &Seen| match &no_wake(seen, &Known::default(), NOW).cards[0].act {
            Do::Hibernation { warning, .. } => *warning,
            _ => None,
        };
        assert_eq!(warning(&seen), Some(EMPTY));
        // A desktop has no battery that could run empty.
        seen.model = Some("iMac20,1".into());
        assert_eq!(warning(&seen), None);
        for (now, title) in [(None, "macOS does not say how it sleeps"), (Some(settings(r#"{"charger":{"standby":0}}"#)), "This PC does not hibernate")] {
            seen.hibernation = now;
            let view = no_wake(&seen, &Known::default(), NOW);
            assert_eq!((view.title.as_str(), view.cards.len(), view.steps.len()), (title, 0, 3));
        }
    }

    #[test]
    fn it_waits_for_a_night_and_then_asks() {
        let mut seen = laptop();
        let known = changed(&mut seen, NOW - 1200);
        let view = look(&seen, &known);
        assert_eq!((view.title.as_str(), view.waits, view.asks, view.night_title, view.notes.len()), ("Let it sleep for a night", true, false, "Before the change", 2));
        assert_eq!((view.cards[0].text.as_str(), &view.cards[0].act), ("Changed today at 11:40. Hackbook kept the settings from before.", &Do::Undo));
        assert_eq!(waits(&seen, &known), Some(("Let it sleep for a night to try the change.", false)));
        seen.model = Some("iMac20,1".into());
        seen.hibernation.as_mut().unwrap().remove(&Power::Battery);
        assert_eq!(look(&seen, &known).notes.len(), 1);

        // The day after, with a night in the log.
        let known = changed(&mut seen, NOW - 14 * 3600);
        seen.missed = None;
        seen.rest = Some(Rest { since: NOW - 13 * 3600, asleep: 485, long: 485, ..healthy().rest.unwrap() });
        let view = look(&seen, &known);
        assert_eq!((view.title.as_str(), view.waits, view.asks, view.no_yes, view.night_title), ("Did it help?", false, true, false, "After the change"));
        assert_eq!(view.text, "This PC slept for 8 hours after the change. Did it wake up as it should?");
        assert!(view.cards[0].text.starts_with("Changed yesterday."));
        assert!(tiles(&seen, &known, NOW)[1].found);
        // A nap says nothing about a night.
        seen.rest.as_mut().unwrap().long = NIGHT - 1;
        seen.booted = Some(NOW - 20 * 3600);
        assert!(look(&seen, &known).waits);
        // It did not wake up again, so nobody can say that it works now.
        seen.missed = Some(night(NOW - 10 * 3600));
        let view = look(&seen, &known);
        assert_eq!((view.asks, view.no_yes, view.night[1].title), (true, true, "Did not wake up"));
        // The PC was started again, and the log has no sleep since the change.
        (seen.missed, seen.rest, seen.booted) = (None, None, Some(NOW - 60));
        let view = look(&seen, &known);
        assert_eq!((view.asks, view.no_yes, view.text.as_str(), view.night.len()), (true, false, "Did this PC wake up as it should?", 0));
    }

    #[test]
    fn after_the_answer() {
        let mut seen = laptop();
        let mut known = changed(&mut seen, NOW - 3600);
        known.no_hibernation.as_mut().unwrap().helped = Some(true);
        // The night before the change counts no more, and the way back stays.
        let view = look(&seen, &known);
        assert!(!view.asks && view.cards.iter().any(|card| card.act == Do::Undo) && view.title != "macOS wrote down no waking", "{}", view.title);
        assert_eq!(waits(&seen, &known), None);
        // An update of macOS has set the values anew, so nothing says that macOS sleeps without hibernating.
        seen.hibernation = Some(on());
        assert!(look(&seen, &known).cards.is_empty() && look(&seen, &known).title == "macOS wrote down no waking");
        known.no_hibernation.as_mut().unwrap().helped = Some(false);
        let view = no_wake(&seen, &known, NOW);
        assert_eq!((view.title.as_str(), view.steps.len()), ("Something else keeps it from waking up", 3));
        assert!(matches!(view.cards[0].act, Do::Hibernation { again: true, .. }));
    }

    /// One setting is on again, so nothing says that macOS does not hibernate, but the way back is still there.
    #[test]
    fn a_part_of_the_change_can_still_be_undone() {
        let mut seen = laptop();
        let known = changed(&mut seen, NOW - DAY);
        seen.hibernation.as_mut().unwrap().get_mut(&Power::Battery).unwrap().insert(Setting::Standby, 1);
        assert_eq!((waits(&seen, &known), left(&seen, &known).map(|(_, whole)| whole)), (None, Some(false)));
        let undo = |view: &Repair| view.cards.iter().filter(|card| card.act == Do::Undo).map(|card| card.title.clone()).collect::<Vec<_>>();
        let page = look(&seen, &known);
        assert_eq!((undo(&page), page.asks, page.no_wake), (vec!["Only a part of the change is left".to_owned()], false, true));
        let view = no_wake(&seen, &known, NOW);
        assert_eq!((names(&view), undo(&view).len()), (vec!["standby"], 1));
        // The next change remembers both, each with its own value from before.
        let on = mac::turned_on(seen.hibernation.as_ref().unwrap());
        assert_eq!(with_earlier(&on, known.no_hibernation.as_ref()), mac::turned_on(&super::tests::on()));
        // After a no, the values from before are back, so they don't count any more.
        let back = NoHibernation { helped: Some(false), ..known.no_hibernation.unwrap() };
        assert_eq!(with_earlier(&on, Some(&back)), on);
    }

    #[test]
    fn the_day_of_the_change() {
        let words = |at, offset| changed_words(at, NOW, offset);
        assert_eq!((words(NOW - 600, Some(0)), words(NOW - 600, None), words(NOW - 600, Some(6 * 3600))), ("today at 11:50".into(), "today".into(), "today at 17:50".into()));
        assert_eq!((words(NOW - DAY, Some(0)), words(NOW - 3 * DAY, Some(0))), ("yesterday".into(), "on 21 December".into()));
    }
}
