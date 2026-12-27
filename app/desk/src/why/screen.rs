//! What to say after the question "What did the screen show last?". The order of the changes and their sources are in
//! `hackbook_startlog::seen`. Here are the words for somebody who has never opened a BIOS.

use super::words::{About, Step, Why, FEWER_CHANGES, KEYS, NO_PROCESSOR, NO_TABLE, ONE_SETTING, OTHER_PLACE, OTHER_SETTINGS};
use super::{BACK, CRASH_REPORT, SAVE_REPORT};
use hackbook_startlog::seen::{self, belongs, By, Seen, Stop, MISSING};
use serde::Serialize;

/// What the button of the card does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Act {
    /// Hackbook changes the files, after a question.
    Change,
    /// The PC restarts into its BIOS.
    Bios,
    /// Back to the question, to type a line.
    Line,
}

/// The one change that is next.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Card {
    pub id: &'static str,
    pub glyph: &'static str,
    pub title: String,
    pub text: String,
    /// Nothing if there is nothing to press.
    pub act: Option<Act>,
    /// Something is downloaded.
    pub get: bool,
}

/// What comes after the change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Next {
    /// "ran", "halted", or nothing for a step with a number.
    pub glyph: Option<&'static str>,
    #[serde(flatten)]
    pub step: Step,
    /// It has a button to the question about the screen.
    pub ask: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub seen: Seen,
    /// The typed line, without serial numbers.
    pub line: String,
    pub title: String,
    pub text: String,
    /// What did not help.
    pub again: Option<String>,
    /// Nothing if there is nothing left to try.
    pub card: Option<Card>,
    pub next: Vec<Next>,
    /// The button for a BIOS that does not have the setting.
    pub missing: Option<&'static str>,
    /// The person can also type a line, if one can be read.
    pub type_line: bool,
    /// How to start from the drive, for the button. Only if the change is made by hand.
    pub restart: Option<String>,
    /// What did not help so far, in words, for a report.
    pub tried: Vec<&'static str>,
    pub log: bool,
    /// The person has to say first if macOS came further. Then nothing else here counts.
    pub ask: bool,
    /// The typed line names a reason that has its own page.
    pub why: Option<Box<Why>>,
}

/// The drive and the PC, as far as the words need them.
pub(super) struct Drive {
    /// It surely is a USB stick.
    pub stick: bool,
    pub laptop: Option<bool>,
    /// macOS starts from a drive inside the PC.
    pub inside: bool,
    /// No change of the files is on the drive.
    pub untouched: bool,
    /// The person has chosen the USB ports of the files on it.
    pub usb_by_hand: bool,
    /// The system that is running needs CSM.
    pub old_way: bool,
}

impl Drive {
    fn name(&self) -> &'static str {
        if self.stick { "USB stick" } else { "drive" }
    }
}

fn blank(seen: Seen, line: &str) -> Answer {
    Answer {
        seen, line: line.to_owned(), title: String::new(), text: String::new(), again: None, card: None, next: Vec::new(), missing: None, type_line: false, restart: None,
        tried: Vec::new(), log: false, ask: false, why: None,
    }
}

/// Only the person knows if macOS came further than before.
pub(super) fn ask(seen: Seen, line: &str) -> Answer {
    Answer { ask: true, ..blank(seen, line) }
}

/// The typed line names the reason.
pub(super) fn reason(found: &seen::Answer, why: Why, vain: &[String]) -> Answer {
    Answer { title: why.title.clone(), text: why.text.clone(), log: why.log, tried: names(vain), why: Some(Box::new(why)), ..blank(found.seen, &found.line) }
}

/// The page for one place: its title, what is known, and the usual reason.
fn place(stop: Stop, by_files: bool, drive: &Drive) -> (String, String) {
    let name = drive.name();
    let same = if drive.untouched { "Nothing is broken, and your files are as before." } else { "Nothing is broken." };
    let (title, text) = match stop {
        Stop::HandOver if by_files => ("macOS stopped while it took over", "Nothing is broken. Most often the startup files don't fit this PC yet.".into()),
        Stop::HandOver => ("macOS stopped while it took over", "Nothing is broken. A setting in the BIOS can stop macOS here too.".into()),
        Stop::Parts => ("macOS stopped at the parts of this PC", "Nothing is broken. Often the BIOS gives them too little room.".into()),
        Stop::Sealing => ("macOS may still be working", "At this line it seals its own files, and the text stands still for a long time.".into()),
        Stop::Running => ("macOS stopped while it started", "The last line often names the part.".into()),
        Stop::Drive if drive.inside => ("macOS can't see its drive", format!("{same} Often the drive mode in the BIOS is the reason.")),
        Stop::Drive => return (format!("macOS can't see the {name}"), format!("{same} Most often the USB socket is the reason.")),
        Stop::Bar => ("The picture hides the reason", "macOS may still be working. Wait 10 minutes first.".into()),
        Stop::Black => ("macOS may run without a picture", "Wait 5 minutes first.".into()),
        Stop::Restarted => ("macOS stopped and restarted", "The reason was gone too fast to read.".into()),
        Stop::Panic => ("macOS stopped and wrote why", "If you see a long list of drivers, none of them is to blame.".into()),
    };
    (title.into(), text)
}

/// The name of a change in "... did not help."
fn name(id: &str) -> Option<&'static str> {
    Some(match id {
        "clockDriver" => "The driver for the clocks",
        "otherMemorySettings" => OTHER_SETTINGS,
        "flipVirtualMap" => ONE_SETTING,
        "fewerMemoryChanges" => FEWER_CHANGES,
        "noProcessorInfo" => "Letting macOS read the processor by itself",
        "noIsolationTable" => "Hiding the VT-d table",
        "pciAddresses" => OTHER_PLACE,
        "nextPlatformId" => "Other settings for the Intel graphics",
        "noStartText" => "Starting without the white text",
        "above4g" => "Above 4G Decoding",
        "csmOff" => "Turning CSM off",
        "wait" => "Waiting",
        "unplug" => "Unplugging other things",
        "usbSocket" => "Another USB socket",
        "automaticUsb" => "The automatic USB map",
        "xhciHandoff" => "XHCI Hand-off",
        "driveMode" => "The drive mode AHCI",
        "otherOutput" => "Another socket for the screen",
        "filmScreen" => "A film of the screen",
        _ => return None,
    })
}

fn names(vain: &[String]) -> Vec<&'static str> {
    vain.iter().filter_map(|id| name(id)).collect()
}

fn card(id: &'static str, drive: &Drive) -> Card {
    let stick = drive.name();
    let only = format!("only on the {stick}. Your PC and its BIOS stay as they are.");
    let pc = if drive.laptop == Some(true) { "laptop" } else { "PC" };
    use Act::{Bios, Change, Line};
    let (glyph, title, text, act) = match id {
        "clockDriver" => ("cpu", "Add the driver for the clocks", format!("The BIOS has changed the clock of the processor. One more driver makes its cores agree. Hackbook downloads it and puts it on the {stick}."), Some(Change)),
        "otherMemorySettings" => ("sliders", OTHER_SETTINGS, format!("Hackbook changes how macOS gets its memory, {only}"), Some(Change)),
        "flipVirtualMap" => ("sliders", ONE_SETTING, format!("Hackbook changes a single setting for the memory, {only}"), Some(Change)),
        "fewerMemoryChanges" => ("sliders", FEWER_CHANGES, format!("Hackbook leaves out one setting that some Threadripper boards don't accept, {only}"), Some(Change)),
        "noProcessorInfo" => ("cpu", NO_PROCESSOR, format!("Hackbook changes one setting for this processor, {only}"), Some(Change)),
        "noIsolationTable" => ("layers", NO_TABLE, format!("Hackbook hides a table of the BIOS that macOS does not need here, {only}"), Some(Change)),
        "pciAddresses" => ("place", OTHER_PLACE, "Does the work of Above 4G Decoding. If a new BIOS brings that setting one day, leave it off.".into(), Some(Change)),
        "showStartText" => ("eye", "Show text while starting", format!("Then you see where macOS stops. Hackbook turns the text on, {only}"), Some(Change)),
        "nextPlatformId" => ("sliders", "Other settings for the Intel graphics", format!("Tells macOS in another way which sockets for screens your {pc} has, {only}"), Some(Change)),
        "noStartText" => ("eye", "No white text", format!("Some Radeon cards stay black with it. Hackbook turns the text off, {only}"), Some(Change)),
        SAVE_REPORT => ("log", "Let OpenCore save the reason", format!("It can't do that yet. Hackbook changes it, {only}"), Some(Change)),
        CRASH_REPORT => ("log", "Get the reason onto the drive", format!("Start from the {stick} once more. OpenCore then saves the reason on it, and Hackbook reads it here."), None),
        BACK => ("undo", "Take the last change back", "It did not help. Hackbook puts the setting from before back, so that you try one change at a time.".into(), Some(Change)),
        "above4g" => ("sliders", "Turn on Above 4G Decoding", "A setting in the BIOS. It gives the parts of this PC more room.".into(), Some(Bios)),
        "csmOff" => ("sliders", "Turn CSM off", format!("A setting in the BIOS, if you see it. It is also called Legacy mode. {} Nothing is lost.", if drive.old_way {
            "The system you use now needs CSM, so turn it on again to go back to it."
        } else {
            "If Windows does not start afterwards, turn CSM on again."
        }), Some(Bios)),
        "xhciHandoff" => ("sliders", "Turn on XHCI Hand-off", "A setting in the BIOS, if you see it. macOS can then take over the USB sockets.".into(), Some(Bios)),
        "driveMode" => ("drive", "Set the drive mode to AHCI", "A setting in the BIOS, often called SATA mode. With RAID or VMD, macOS can't see the drive. If Windows is on this PC, it may not start until you change it back.".into(), Some(Bios)),
        "wait" => ("clock", "Wait, and don't restart", "Leave the PC on for 45 minutes. If the same line is still there then, restart.".into(), None),
        "unplug" => ("usb", "Unplug what macOS doesn't need", format!("Leave only the {stick}, the screen, the keyboard and the mouse."), None),
        "usbSocket" if drive.usb_by_hand => ("usb", "Use another USB socket", "You chose the USB ports yourself. Use a socket that you left on.".into(), None),
        "automaticUsb" => ("usb", "Use the automatic USB map", "You chose the USB ports yourself, so the socket may be off in macOS. With the automatic map, Hackbook chooses them again.".into(), None),
        "usbSocket" if drive.laptop == Some(true) => ("usb", "Use another USB socket", "Use one directly on the laptop, best for USB 2. Those are often black inside. Don't use a hub.".into(), None),
        "usbSocket" => ("usb", "Use another USB socket", "Use one directly on the PC, best at the back and for USB 2. Those are often black inside. Don't use a hub.".into(), None),
        "otherOutput" => ("window", "Use another socket for the screen", "Turn the PC off and plug the cable of the screen into the socket next to it. Sometimes only one of them has a picture in macOS.".into(), None),
        "filmScreen" => ("camera", "Film the screen with your phone", "Then go through the film slowly, and type the last line here.".into(), Some(Line)),
        _ => ("log", "Type the line with panic", "Type the words after it, or a line below Kernel Extensions in backtrace. Hackbook then looks if it knows the reason.".into(), Some(Line)),
    };
    Card { id, glyph, title: title.into(), text, act, get: id == "clockDriver" }
}

fn step(title: impl Into<String>, detail: impl Into<String>) -> Next {
    Next { glyph: None, step: Step { title: title.into(), detail: detail.into() }, ask: false }
}

/// What follows after the change, with the signs for how it can go on.
fn next(card: &Card, seen: Seen, about: &About<'_>, drive: &Drive) -> Vec<Next> {
    let stick = drive.name();
    let keys = about.key.unwrap_or(KEYS);
    let choose = format!("Tap {keys} when the screen goes dark. Choose {}.", about.name);
    let from = format!("Restart from the {stick}");
    let marked = |glyph, title: &str, detail: &str| Next { glyph: Some(glyph), ..step(title, detail) };
    let again = if matches!(seen, Seen::Exitbs | Seen::Stopped | Seen::Root | Seen::Panic) { "The same line again?" } else { "The same picture again?" };
    // These two can keep the usual system from starting, and without it nobody gets back to this page.
    let same = marked("halted", again, if matches!(card.id, "csmOff" | "driveMode") {
        "If your usual system does not start, change the setting back first.\nThen open Hackbook, and choose It Did Not Help."
    } else {
        "Start your usual system and open Hackbook.\nChoose It Did Not Help."
    });
    let other = Next { ask: true, ..marked("ran", "It shows something else now?", "Then it helped. Choose what you see.") };
    match card.id {
        BACK => vec![step("Then comes the next change", "Hackbook shows it right after this one.")],
        "typeLine" => Vec::new(),
        SAVE_REPORT => vec![
            step(from, format!("{choose} Let macOS crash once more.")),
            step(format!("Start from the {stick} again, and only wait"), "When the start menu appears, turn the PC off."),
            step("Start your usual system and open Hackbook", "It reads the reason from the drive."),
        ],
        CRASH_REPORT => vec![
            step(from, choose),
            step("Wait for the start menu, and choose nothing", "The reason is saved now. Turn the PC off."),
            step("Start your usual system and open Hackbook", format!("With the {stick} plugged in, it shows the reason.")),
        ],
        "filmScreen" => vec![
            step(from, format!("{choose} Film until the PC restarts or stands still.")),
            step("Start your usual system and open Hackbook", "Choose Type the Line, and type what the film shows last."),
        ],
        "wait" => vec![marked("ran", "It goes on?", "Then all is well. macOS can restart a few times by itself."), marked("halted", "The same line after 45 minutes?", "Start your usual system and open Hackbook.\nChoose It Did Not Help.")],
        _ if card.act == Some(Act::Change) => vec![
            step(from, format!("Tap {keys} when the screen goes dark, and choose {}. Take a photo of the last lines if it stops.", about.name)),
            marked("ran", "It comes further?", "The change stays, and Hackbook looks at the new place."),
            marked("halted", "It stops at the same line?", if card.id == "showStartText" {
                "Start your usual system and open Hackbook. Type the last line of the text there."
            } else {
                "Start your usual system and open Hackbook. It takes the change back and offers the next one."
            }),
        ],
        _ if card.act == Some(Act::Bios) => vec![step(format!("Save and exit, and start from the {stick}"), choose), other, same],
        "usbSocket" => vec![step(format!("Move the {stick} to another socket"), "Nothing in the startup files changes."), step(from, choose), other, same],
        "automaticUsb" => vec![
            step("Make the startup files again", "Choose Open Last Files, the tab If it does not start, and Check or Choose USB Ports. There, choose Use Automatic."),
            step(format!("Put the new files on the {stick}, and start from it"), choose),
            other,
            same,
        ],
        "unplug" => vec![step("Unplug the rest", "Nothing in the startup files changes. Plug it in again when macOS runs."), step(from, choose), other, same],
        _ => vec![step("Move the cable to another socket", "Nothing in the startup files changes."), step(from, choose), other, same],
    }
}

/// The page after the question. `back`: a change that did not help is still in the files.
pub(super) fn answer(found: &seen::Answer, about: &About<'_>, drive: &Drive, vain: &[String], back: bool, log: bool) -> Answer {
    let first = found.steps.first();
    let by_files = first.is_none_or(|step| step.by == By::Hackbook);
    let (title, mut text) = place(found.stop, by_files, drive);
    // Hackbook makes the next change together with the way back. A person can't do that by hand.
    // Reading a crash report changes nothing, so it can come before that.
    let asks = first.is_some_and(|step| step.id == CRASH_REPORT);
    let id = if back && !asks && !(first.is_some() && by_files) { Some(BACK) } else { first.map(|step| step.id) };
    let card = id.map(|id| card(id, drive));
    let follows = if card.is_some() { " So here is the next change." } else { "" };
    let no_report = vain.last().is_some_and(|last| last == CRASH_REPORT);
    let again = vain.last().filter(|_| id != Some(BACK)).and_then(|last| match last.strip_suffix(MISSING) {
        Some(setting) if belongs(found.stop, setting) => Some(format!("Your BIOS doesn't have {}.{follows}", name(setting)?)),
        None if belongs(found.stop, last) => Some(format!("{} did not help.{follows}", name(last)?)),
        _ => None,
    });
    let again = match found.stop {
        Stop::Panic if card.is_some() && !found.line.is_empty() => Some("Hackbook finds no reason in this line.".to_owned()),
        Stop::Panic if no_report && id != Some(BACK) => Some(format!("There is no crash report on the {}.", drive.name())),
        _ => again,
    };
    if again.is_some() && found.stop == Stop::Drive {
        text = place(found.stop, by_files, drive).1.split_inclusive('.').next().unwrap_or_default().to_owned();
    }
    if card.is_none() {
        text = match found.stop {
            Stop::Panic => "Hackbook does not know the reason in this line. Show a photo of the text to Claude, ChatGPT or another agent.".into(),
            _ => "Hackbook has no other change that helps with this. Show a photo of the screen to Claude, ChatGPT or another agent.".into(),
        };
    }
    let by_hand = card.as_ref().is_some_and(|card| card.act != Some(Act::Change) && !matches!(card.id, "typeLine" | "wait"));
    Answer {
        title,
        text,
        again,
        next: card.as_ref().map(|card| next(card, found.seen, about, drive)).unwrap_or_default(),
        type_line: matches!(id, Some(SAVE_REPORT | CRASH_REPORT)),
        missing: (id == Some("above4g")).then_some("My BIOS Doesn't Have It"),
        restart: by_hand.then(|| super::words::restart(about)),
        tried: names(vain),
        log,
        card,
        ..blank(found.seen, &found.line)
    }
}
