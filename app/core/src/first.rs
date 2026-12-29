//! "Start without the stick", when the PC has to be told. The startup files are on the drive of macOS, and Windows or
//! Linux may start from the same one. The work is in `hackbook_usb::start_list`, and here are the words.

use crate::after::{Act, Card};
use crate::drives::{names, WINDOWS};
use crate::guide::{line, Line};
use crate::make::{Failure, FailureKind};
use hackbook_usb::start_list::{Answer, Fault, Place, Step};
use serde::{Deserialize, Serialize};

/// What Hackbook has put into the start list of this PC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    /// Never [`Step::Out`].
    pub step: Step,
    pub place: Place,
}

/// What the words depend on.
pub(crate) struct Case<'a> {
    pub listed: Option<&'a Listed>,
    /// The system that runs now: "Windows" or "Ubuntu". `None` if this PC has no list that Hackbook can change from here.
    pub here: Option<&'a str>,
    /// "F12"
    pub key: Option<&'static str>,
    /// Windows is on this PC, or nobody knows.
    pub windows: bool,
    /// Another system that is on this PC for sure.
    pub also: Option<&'static str>,
}

/// A symbol and two lines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Told {
    pub icon: &'static str,
    pub title: String,
    pub text: String,
    /// "Once"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<&'static str>,
}

/// The question before a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Question {
    pub title: &'static str,
    pub text: String,
    pub rows: Vec<Told>,
    pub yes: &'static str,
}

/// What the page has beside its cards and steps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Start {
    /// What this PC starts, in this order.
    pub order: Vec<Told>,
    pub note: Told,
    pub status: &'static str,
    /// OpenCore comes first already.
    pub settled: bool,
}

pub(crate) struct Page {
    pub title: &'static str,
    pub text: String,
    pub cards: Vec<Card>,
    pub steps: Vec<Line>,
    pub start: Option<Start>,
}

const PROGRAM: &str = "Start without the stick";

fn told(icon: &'static str, title: impl Into<String>, text: impl Into<String>) -> Told {
    Told { icon, title: title.into(), text: text.into(), when: None }
}

fn system(name: &str) -> &'static str {
    if name.contains(WINDOWS) { "window" } else { "layers" }
}

fn from(place: &Place) -> String {
    if place.drive.is_empty() { "From its own drive".into() } else { format!("From {}", place.drive) }
}

impl Case<'_> {
    fn card(&self, now: Step, icon: &'static str, title: String, text: String, button: &'static str, here: &str) -> Card {
        let rights = if here == WINDOWS { "Windows asks if Hackbook may make changes. Choose Yes." } else { "Your system asks for your password." };
        // BitLocker looks at how the PC starts.
        let recovery = self.windows.then(|| told("lock", "Have your Windows recovery key ready", "Windows may ask for it, also after an update of the startup files. See aka.ms/myrecoverykey"));
        let (question, rows, yes) = match now {
            Step::Once => ("Try macOS at the next start?", vec![
                told("power", "Only the next start is different", format!("If it goes wrong, turn the PC off and on. {here} starts.")),
                told(system(here), format!("{here} stays as it is"), "This PC gets one more entry in its start list. No file changes."),
            ], "Try Once"),
            Step::Always => ("Start with the menu every time?", vec![told("menu", "The start menu comes first", format!("You choose macOS or {here} there."))], "Every Time"),
            Step::Out => ("Take macOS out of the start list?", vec![told("undo", format!("{here} starts as before"), "macOS needs the stick again. Its startup files stay on the drive.")], "Take Out"),
        };
        let rows = rows.into_iter().chain(recovery.filter(|_| now != Step::Out)).collect();
        Card { icon, title, text, button, act: Act::StartList { step: now, ask: Question { title: question, text: rights.into(), rows, yes } } }
    }

    pub fn page(&self) -> Page {
        let Some(here) = self.here else { return self.by_hand() };
        let macos = |text: String| told("macos", "macOS", text);
        match self.listed {
            None => Page {
                title: "Let's start without the stick",
                text: {
                    let all = self.all(here);
                    format!("This PC does not know yet where macOS is. Hackbook can tell it, and {all} {}.", if self.also.is_some() { "stay" } else { "stays" })
                },
                cards: vec![self.card(Step::Once, "drive", "Here, let the PC try macOS once".into(), format!("Only the next start is different. After that, {here} starts as before."), "Try Once...", here)],
                steps: vec![line(format!("In macOS, open {PROGRAM}"), "It is on the USB stick. It copies the startup files to the drive, and says Done at the end.", None)],
                start: Some(Start {
                    order: vec![told(system(here), self.all(here), "As before"), macos("Only with the USB stick".into())],
                    note: told("shield", format!("{here} on the same drive is fine"), format!("Hackbook adds macOS beside it. It changes no file of {here}, and you can take macOS out of the list again.")),
                    status: "Hackbook changes nothing without asking you.",
                    settled: false,
                }),
            },
            Some(Listed { step: Step::Always, place }) => Page {
                title: "You don't need the stick any more",
                text: "This PC starts with the menu of OpenCore. Keep the stick in a safe place, in case something goes wrong.".into(),
                cards: vec![
                    self.card(Step::Always, "again", format!("Does {here} start without the menu?"), format!("A large update of {here} can put itself first. This puts the menu back."), "Put First...", here),
                    self.card(Step::Out, "undo", "Go back to how it was".into(), format!("This PC starts {here}, and macOS needs the stick again."), "Take Out...", here),
                ],
                steps: Vec::new(),
                start: Some(Start {
                    order: vec![Told { when: Some("First"), ..told("menu", "Start menu", "You choose here") }, macos(from(place)), told(system(here), self.others(here, place), self.way(here))],
                    note: told("clock", "Which one starts by itself?", format!("In the start menu, choose macOS or {here}, hold Control and press Return. From then on it starts if you press nothing.")),
                    status: "You can come back to this page at any time.",
                    settled: true,
                }),
            },
            Some(Listed { place, .. }) => {
                // Linux is there only if it was on another drive when the files were made.
                let menu = if here == WINDOWS {
                    "Then the start menu comes up every time, and you choose macOS or Windows.".into()
                } else {
                    let way = self.key.map_or("choose it in the start-up list of the PC".into(), |key| format!("press {key} when the PC starts"));
                    format!("Then the start menu comes first every time. If {here} is not in it, {way}.")
                };
                Page {
                    title: "Did macOS start?",
                    text: "Take out the stick and restart this PC. Then say here how it went.".into(),
                    cards: vec![
                        self.card(Step::Always, "check", "Yes, macOS started".into(), menu, "Every Time...", here),
                        self.card(Step::Once, "again", format!("No, {here} started again"), "Some PCs lose the new entry. Let it try once more before you look in the BIOS.".into(), "Try Again...", here),
                        self.card(Step::Out, "undo", "I don't want this".into(), "The PC starts as it did before.".into(), "Take Out...", here),
                    ],
                    steps: Vec::new(),
                    start: Some(Start {
                        order: vec![Told { when: Some("Once"), ..macos(from(place)) }, told(system(here), here, "Every time after that")],
                        note: told("sliders", "If it never works", "Some PCs keep only what you add in the BIOS yourself. Look there for Add Boot Option, and choose the folder EFI, then OC, then OpenCore.efi."),
                        status: "The files on the USB stick still work, whatever you choose.",
                        settled: false,
                    }),
                }
            }
        }
    }

    fn all(&self, here: &str) -> String {
        names(&[here].into_iter().chain(self.also.filter(|name| *name != here)).collect::<Vec<_>>())
    }

    /// All systems that the menu may show beside macOS.
    fn others(&self, here: &str, place: &Place) -> String {
        let more = place.systems.iter().map(String::as_str).filter(|name| *name != here);
        names(&[here].into_iter().chain(more).collect::<Vec<_>>())
    }

    fn way(&self, here: &str) -> String {
        match self.key {
            Some(key) if here != WINDOWS => format!("In the menu, or with {key}"),
            _ => "As before".into(),
        }
    }

    /// In macOS, on another PC, and on one that started in the old way.
    fn by_hand(&self) -> Page {
        let key = self.key.map_or("Tap the key for the list of drives".to_owned(), |key| format!("Tap {key}"));
        Page {
            title: "Let's start without the stick",
            text: "The startup files have to be on the drive with macOS, and the PC has to look there first.".into(),
            cards: Vec::new(),
            steps: vec![
                line("Start macOS from the stick", format!("{key} when the screen goes dark. Open the stick in macOS and double-click {PROGRAM}. It has to say Done."), None),
                line("Choose the drive once by hand", format!("Take out the stick and restart. {key}, and choose the drive with macOS."), None),
                line("Is Windows or Linux on the same drive?", "Open this page in Hackbook there. It can add macOS to the start list of the PC.", None),
                line("Or put the drive first in the BIOS", "Look for the page Boot. This helps only if nothing but macOS is on that drive.", None),
            ],
            start: None,
        }
    }
}

/// What the window says after a step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// The page says it.
    Done,
    /// What to do now.
    Ready { title: &'static str, text: &'static str, steps: Vec<Line> },
    /// The person has to choose the drive.
    Several(Vec<Place>),
}

/// The words for an answer, and what to remember: `Some(None)` is a PC without our entry.
pub fn outcome(step: Step, answer: Answer) -> Result<(Outcome, Option<Option<Listed>>), Failure> {
    let fail = |title: &str, body: &str| Err(Failure::new(FailureKind::Other, title, body));
    match answer {
        Answer::Done { place } => {
            let said = if step == Step::Always { Outcome::Done } else {
                Outcome::Ready { title: "Ready for one try", text: "The next start uses the files on your drive.", steps: vec![
                    line("Take out the USB stick", "Keep it in a safe place. It is your way back.", None),
                    line("Restart this PC", "You don't have to press any key.", None),
                    line("Choose macOS in the start menu", "Then come back here and say how it went.", None),
                ] }
            };
            Ok((said, Some(Some(Listed { step, place }))))
        }
        Answer::Gone => Ok((Outcome::Done, Some(None))),
        Answer::Several { places } => Ok((Outcome::Several(places), None)),
        Answer::Nowhere => fail(
            "The startup files are not on a drive yet",
            "Start macOS from the stick. Open the stick there and double-click Start without the stick. When it says Done, come back to this page.\n\nNothing was changed.",
        ),
        Answer::Failed { why } => match why {
            Fault::Old => fail("This PC started in the old way", "It started without UEFI, so Hackbook can't see its start list. Look in the BIOS for CSM or Legacy, and choose UEFI.\n\nNothing was changed."),
            Fault::Refused => fail("The PC did not take the change", "Some PCs protect their start list. Look in the BIOS for Add Boot Option, and choose the folder EFI, then OC, then OpenCore.efi.\n\nThe start list is as before."),
            Fault::Strange => fail("Hackbook does not know this start list", "It is not in the usual form, so Hackbook left it alone.\n\nNothing was changed."),
            Fault::Drives => fail("The drives could not be read", "Restart the PC and try again.\n\nNothing was changed."),
            Fault::Twins => fail("Two drives are exact copies", "This PC can't tell them apart, so it could start from the wrong one. Turn the PC off, take one of the two drives out and try again.\n\nNothing was changed."),
            Fault::Menu => fail("Start this system without the start menu", "It was started from the menu of OpenCore. From there, it can't reach the start list of the PC.\n\nRestart, tap the key for the list of drives, and choose this system there. Then open this page again.\n\nNothing was changed."),
            Fault::Half => fail("The start list may have changed", "The PC did not take all of the change, and Hackbook could not take it back. If the wrong system starts, open the BIOS and choose the right one on the page Boot."),
        },
    }
}

/// For a sample PC, where nothing is changed.
pub fn sample(step: Step) -> Answer {
    match step {
        Step::Out => Answer::Gone,
        _ => Answer::Done { place: Place { id: String::new(), drive: "WD Blue SN570".into(), systems: vec![WINDOWS.into()] } },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case<'a>(listed: Option<&'a Listed>, here: &'a str) -> Case<'a> {
        Case { listed, here: Some(here), key: Some("F12"), windows: here == WINDOWS, also: None }
    }

    fn steps(page: &Page) -> Vec<Step> {
        page.cards.iter().map(|card| if let Act::StartList { step, .. } = card.act { step } else { panic!("{card:?}") }).collect()
    }

    fn order(page: &Page) -> Vec<(String, Option<&'static str>)> {
        page.start.iter().flat_map(|start| &start.order).map(|told| (told.title.clone(), told.when)).collect()
    }

    #[test]
    fn it_is_tried_once_before_it_stays() {
        let page = case(None, WINDOWS).page();
        assert_eq!((steps(&page), order(&page)), (vec![Step::Once], vec![("Windows".into(), None), ("macOS".into(), None)]));
        let (said, listed) = outcome(Step::Once, sample(Step::Once)).unwrap();
        assert!(matches!(said, Outcome::Ready { steps, .. } if steps.len() == 3));
        let once = listed.unwrap().unwrap();
        let page = case(Some(&once), WINDOWS).page();
        assert_eq!((steps(&page), order(&page)), (vec![Step::Always, Step::Once, Step::Out], vec![("macOS".into(), Some("Once")), ("Windows".into(), None)]));
        let (said, listed) = outcome(Step::Always, sample(Step::Always)).unwrap();
        let always = listed.unwrap().unwrap();
        let page = case(Some(&always), WINDOWS).page();
        assert_eq!((said, steps(&page), order(&page)[0].clone()), (Outcome::Done, vec![Step::Always, Step::Out], ("Start menu".into(), Some("First"))));
        assert!(page.start.unwrap().settled);
        assert_eq!(outcome(Step::Out, sample(Step::Out)).unwrap(), (Outcome::Done, Some(None)));
        // Another PC, or one without such a list: only the way by hand.
        let page = Case { here: None, ..case(Some(&always), "") }.page();
        assert!(page.cards.is_empty() && page.start.is_none() && page.steps[1].title.contains("by hand"));
    }

    #[test]
    fn linux_and_windows_have_their_own_words() {
        let place = Place { id: String::new(), drive: String::new(), systems: vec!["Windows".into(), "Ubuntu".into()] };
        let ask = |here| match case(None, here).page().cards.remove(0).act {
            Act::StartList { ask, .. } => ask,
            act => panic!("{act:?}"),
        };
        let (windows, ubuntu) = (ask(WINDOWS), ask("Ubuntu"));
        assert!(windows.text.contains("Choose Yes") && windows.rows.len() == 3 && windows.rows[2].title.contains("recovery key"));
        assert!(ubuntu.text.contains("password") && ubuntu.rows.len() == 2 && ubuntu.rows[1].title == "Ubuntu stays as it is");
        // Three systems.
        let page = Case { also: Some(WINDOWS), ..case(None, "Ubuntu") }.page();
        assert!(page.text.ends_with("and Ubuntu and Windows stay.") && order(&page)[0].0 == "Ubuntu and Windows", "{page:?}", page = page.text);
        // Nobody knows if Windows is there.
        assert_eq!(Case { windows: true, ..case(None, "Ubuntu") }.page().cards.len(), 1);
        let once = Listed { step: Step::Once, place };
        let page = case(Some(&once), "Ubuntu").page();
        assert!(page.cards[0].text.contains("If Ubuntu is not in it, press F12") && page.start.unwrap().order[0].text == "From its own drive");
        let always = Listed { step: Step::Always, ..once };
        assert_eq!(order(&case(Some(&always), "Ubuntu").page())[2].0, "Ubuntu and Windows");
    }

    #[test]
    fn every_fault_says_how_the_pc_is_now() {
        for why in [Fault::Old, Fault::Refused, Fault::Strange, Fault::Drives, Fault::Twins, Fault::Menu] {
            let failure = outcome(Step::Once, Answer::Failed { why }).unwrap_err();
            assert!(failure.body.ends_with("Nothing was changed.") || failure.body.ends_with("The start list is as before."), "{failure:?}");
        }
        // Another start of the PC would not make them different.
        assert!(outcome(Step::Once, Answer::Failed { why: Fault::Twins }).unwrap_err().body.contains("take one"));
        assert!(outcome(Step::Once, Answer::Nowhere).unwrap_err().body.contains(PROGRAM));
        assert!(outcome(Step::Once, Answer::Failed { why: Fault::Half }).unwrap_err().title.contains("may have changed"));
    }
}
