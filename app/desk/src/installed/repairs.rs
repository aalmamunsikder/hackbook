//! What is wrong, why, and one thing that helps. Hackbook looks for the reason in what macOS says. It never guesses that
//! something is broken, and every change is one that the person has seen.

use super::files::{offered, Change, Try, OWN_MENU, WITH_REPAIR};
use super::hibernate::{self, Named, Note};
use super::{failed, has_driver, night_words, release_of, times, woke_alone, Home, Known, NIGHT};
use hackbook_build::{Host, RealHost};
use hackbook_core::after::Id;
use hackbook_core::guide::Line;
use hackbook_core::make::Failure;
use hackbook_core::versions::Release;
use hackbook_host::mac::{self, Cause, Rest, Seen};
use hackbook_types::{Board, PciId};
use serde::{Deserialize, Serialize};
use std::sync::PoisonError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    Sound,
    Sleep,
    Internet,
    Picture,
    Usb,
    Account,
    Windows,
    Clock,
}

/// One tile of the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Tile {
    pub id: Problem,
    pub icon: &'static str,
    pub title: &'static str,
    pub detail: String,
    /// Hackbook has seen something itself.
    pub found: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Moment {
    pub at: String,
    pub title: &'static str,
    pub detail: &'static str,
    pub icon: &'static str,
    /// Orange: nobody was there, or it did not wake up.
    pub alone: bool,
}

/// What a button does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Do {
    /// A change of the startup files.
    Change { change: Change },
    /// The change that helped, from the stick to the drive.
    Drive,
    /// A page of System Settings.
    Settings { page: &'static str },
    /// The app that brings the graphics driver.
    Patcher,
    /// Settings of macOS, after a question that names them. `again`: it did not help the last time.
    Hibernation { settings: Vec<Named>, again: bool, warning: Option<&'static str> },
    /// The settings of macOS from before.
    Undo,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Card {
    pub icon: &'static str,
    pub title: String,
    pub text: String,
    pub button: &'static str,
    pub act: Do,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Repair {
    pub id: Problem,
    /// "Sleep"
    pub name: &'static str,
    pub icon: &'static str,
    pub title: String,
    pub text: String,
    /// The last long sleep, with a title and a sentence about it.
    pub night_title: &'static str,
    pub night: Vec<Moment>,
    pub slept: Option<String>,
    pub cards: Vec<Card>,
    pub steps_title: Option<&'static str>,
    pub steps: Vec<Line>,
    pub notes: Vec<Note>,
    /// The words at the bottom, if they are not the usual ones.
    pub status: Option<&'static str>,
    /// Something was changed, and the person has to say if it helped.
    pub asks: bool,
    /// It has to sleep for a night first, so there is nothing to answer yet.
    pub waits: bool,
    /// macOS has written down that it did not help, so nobody can say that it works.
    pub no_yes: bool,
    /// The person can say that the PC does not wake up.
    pub no_wake: bool,
    /// The change is one of macOS, and not of the startup files.
    pub settings: bool,
    /// The person has said that it does not work. Hackbook can't see it, so only the person can take that back.
    pub said_no: bool,
    /// The change is only on the stick, and macOS runs with it. If it works, it has to go on the drive too.
    pub drive: bool,
    /// Where a change of the startup files goes. Nothing if this page offers none.
    pub goes: Option<Goes>,
}

/// The place of a change, and the way back if macOS does not start with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Goes {
    /// "SanDisk Ultra". Nothing if macOS did not tell.
    pub name: Option<String>,
    pub stick: bool,
    pub back: &'static str,
}

const BACK_DRIVE: &str = "The drive keeps its files, so macOS starts from it whatever happens.";
const BACK_STICK: &str = "Have your USB stick ready. macOS starts from it if something goes wrong.";
/// Hackbook has never seen a start without the stick.
const BACK_NONE: &str = "Hackbook knows no other place that starts macOS. If you have not used Start without the stick yet, do that first, or save a copy of the files under Backups on another PC.";

/// Whether a change of the startup files could keep this PC asleep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CanSleep {
    /// The change waits in the files, or macOS gives out the tables for it.
    Yes,
    /// The files have it.
    Already,
    /// Hackbook has read the tables, and nothing in them could help.
    #[default]
    Never,
    /// The files are from an older Hackbook, and this macOS does not give out the tables.
    BuildAgain,
    /// The same, but macOS gave out tables that Hackbook can't read.
    NotReadable,
    /// The files are closed, so nobody knows if the change waits in them.
    Closed,
    /// Only a part of the change is in the files.
    ByHand,
}

/// What is known beside the look at macOS.
#[derive(Clone, Debug, Default)]
pub struct Around {
    /// The name of the stick with startup files that is plugged in.
    pub stick: Option<String>,
    /// Settings for this sound chip that nobody has tried: their number and what their author wrote.
    pub sounds: Vec<(u16, String)>,
    /// The sound driver finds the sockets by itself, so it has no such settings.
    pub sound_finds_itself: bool,
    pub can_sleep: CanSleep,
    /// The app for graphics drivers is installed.
    pub patcher: bool,
    /// The drive with the startup files of every day.
    pub drive: Option<String>,
    /// macOS also starts without the stick.
    pub starts_alone: bool,
    /// No drive has startup files, so nothing can be changed there.
    pub only_stick: bool,
}

pub(super) fn step(title: &str, detail: &str) -> Line {
    Line { title: title.into(), detail: detail.into(), value: None }
}

fn typed(title: &str, detail: &str, value: &str) -> Line {
    Line { value: Some(value.into()), ..step(title, detail) }
}

pub fn tiles(seen: &Seen, known: &Known, now: u64) -> Vec<Tile> {
    let said_no = |id: Id| known.told.get(&id).is_some_and(|told| !told.works);
    let restless = seen.rest.as_ref().filter(|rest| woke_alone(rest) > 0);
    let missed = hibernate::missed(seen, known).map(|missed| format!("macOS wrote down no waking {}.", night_words(&missed.day, now)));
    let asleep = match hibernate::waits(seen, known) {
        Some((question, asks)) => asks.then(|| question.into()),
        None => missed.or_else(|| restless.map(|rest| format!("It woke up by itself {}.", night_words(&rest.day, now)))),
    };
    let no_driver = !seen.graphics.is_empty() && !has_driver(seen);
    let many = seen.usb.is_some_and(|usb| usb.too_many);
    let tile = |id, icon, title, usual: &str, found: Option<String>| Tile { id, icon, title, found: found.is_some(), detail: found.unwrap_or_else(|| usual.into()) };
    vec![
        tile(Problem::Sound, "sound", "There is no sound", "Or it comes from the wrong place.", said_no(Id::Sound).then(|| "You did not hear the music.".into())),
        tile(Problem::Sleep, "moon", "It does not sleep well", "Or it does not wake up again.", asleep),
        tile(Problem::Internet, "wifi", "Wi-Fi or Bluetooth is missing", "Or it goes away after a while.", None),
        tile(Problem::Picture, "gpu", "The picture is slow", "Or a screen stays dark.", no_driver.then(|| "The graphics driver is missing.".into())),
        tile(Problem::Usb, "usb", "A USB socket does nothing", "Or a fast drive is slow there.", many.then(|| "There are more than macOS can use.".into())),
        tile(Problem::Account, "message", "Messages does not sign in", "Or FaceTime does not.", said_no(Id::Account).then(|| "You can't sign in yet.".into())),
        tile(Problem::Windows, "drive", "Windows starts by itself", "Its updates can change what starts first.", None),
        tile(Problem::Clock, "clock", "The clock is wrong in Windows", "Always after macOS was running.", None),
    ]
}

const RISK: &str = "Only this changes, and the files from before are kept.";

/// The button for a change, by where it goes.
fn put(around: &Around) -> &'static str {
    if around.stick.is_some() { "Put on the Stick..." } else { ON_DRIVE }
}
const ON_DRIVE: &str = "Change the Files...";

fn next_steps(around: &Around, how: Line) -> Vec<Line> {
    match &around.stick {
        Some(_) => vec![
            step("Start macOS from the stick", if around.starts_alone { "Your drive keeps the files that work, until you know." } else { "The files from before are kept in Backups." }),
            how,
            step("Look here again", if around.only_stick { "Hackbook asks you then if it helped." } else { "If it helped, Hackbook makes the same change on the drive." }),
        ],
        None => vec![
            step("Have your USB stick ready", "If you plug it in and open this page again, Hackbook tries the change there first. That is safer."),
            step("Restart this PC", "macOS starts with the change."),
            how,
        ],
    }
}

fn why_it_woke(cause: Cause) -> (&'static str, &'static str) {
    match cause {
        Cause::Usb => ("Something on USB", "usb"),
        Cause::Input => ("A key or the mouse", "mouse"),
        Cause::Bluetooth => ("Something with Bluetooth", "wifi"),
        Cause::Network => ("The network", "wifi"),
        Cause::Clock => ("The clock of the PC", "clock"),
        Cause::PowerButton => ("You pressed the power button", "power"),
        Cause::Lid => ("You opened the lid", "power"),
        Cause::Unknown => ("macOS does not say why", "about"),
    }
}

pub(super) fn moments(rest: &Rest) -> Vec<Moment> {
    rest.moments.iter().map(|moment| match moment.woke {
        None => Moment { at: moment.at.clone(), title: "Went to sleep", detail: "", icon: "moon", alone: false },
        Some(cause) => {
            let (detail, icon) = why_it_woke(cause);
            Moment { at: moment.at.clone(), title: "Woke up", detail, icon, alone: moment.alone }
        }
    }).collect()
}

/// `It slept 6 of 8 hours.`
pub(super) fn slept(rest: &Rest) -> String {
    if rest.long < NIGHT * 2 {
        return format!("It slept {} of {} minutes.", rest.asleep, rest.long);
    }
    let hours = |minutes: u32| (minutes + 30) / 60;
    let (asleep, long) = (hours(rest.asleep), hours(rest.long));
    if asleep >= long { format!("It slept {long} hours.") } else { format!("It slept {asleep} of {long} hours.") }
}

/// What woke it most often while nobody was there.
fn main_cause(rest: &Rest) -> Option<(Cause, usize)> {
    // A key or the mouse is on USB too, if macOS does not name Bluetooth.
    let same = |cause| if cause == Cause::Input { Cause::Usb } else { cause };
    let alone: Vec<Cause> = rest.moments.iter().filter(|moment| moment.alone).filter_map(|moment| moment.woke).map(same).collect();
    let count = |cause: Cause| alone.iter().filter(|other| **other == cause).count();
    [Cause::Usb, Cause::Bluetooth, Cause::Network, Cause::Clock, Cause::Unknown, Cause::Lid, Cause::PowerButton].into_iter().map(|cause| (cause, count(cause))).filter(|(_, count)| *count > 0)
        .fold(None, |best: Option<(Cause, usize)>, one| if best.is_none_or(|best| one.1 > best.1) { Some(one) } else { best })
}

struct Found {
    title: String,
    text: String,
    cards: Vec<Card>,
    steps: Vec<Line>,
}

fn found(title: &str, text: &str, cards: Vec<Card>, steps: Vec<Line>) -> Found {
    Found { title: title.into(), text: text.into(), cards, steps }
}

fn sleep(seen: &Seen, around: &Around, now: u64) -> Found {
    let night = step("Let it sleep for a night", "Choose Sleep in the Apple menu.");
    let Some(rest) = &seen.rest else {
        return found("It has not slept yet", "macOS writes down every sleep of the last days, and there is none. Try it once, and Hackbook reads how it went.", Vec::new(), vec![
            step("Choose Sleep in the Apple menu", "The screen turns dark, and the fans stop."),
            step("Wake it with the power button", "Press it only for a moment. If the PC restarts instead, tell an AI agent or a forum: the graphics are the usual reason."),
            step("Look here again", "A whole night tells more than a minute."),
        ]);
    };
    let settings = |title: &str, text: &str| Card { icon: "gear", title: title.into(), text: text.into(), button: "Open Settings", act: Do::Settings { page: "energy" } };
    match main_cause(rest) {
        None => found("It sleeps well", &format!("Nothing woke this PC {}.", night_words(&rest.day, now)), Vec::new(), vec![
            step("If it does not wake up", "Press the power button for a moment. The keyboard does not wake every PC."),
            step("If the screen stays dark", "Take the cable of the screen out and plug it in again. Then try another socket of the graphics card."),
        ]),
        Some((Cause::Usb, count)) => {
            let title = "Something on USB wakes this PC";
            let often = format!("Often it is the mouse. It happened {} {}.", times(count), night_words(&rest.day, now));
            let turn = || step("Turn the mouse over tonight", "If it sleeps then, the mouse is the reason. Another socket or another mouse can help.");
            let bios = || step("Look in the BIOS", "Turn off everything that is called wake on USB or wake by keyboard.");
            let steps = || vec![turn(), step("Unplug one device each night", "Start with receivers for wireless mice, hubs and card readers."), bios()];
            let by_hand = |why: &str| found(title, &format!("{often} {why}"), Vec::new(), steps());
            // For files or tables that Hackbook can't use here. New files can still help.
            let or_build = |why: &str, detail: &str| found(title, &format!("{often} {why}"), Vec::new(), [steps(), vec![step("Or build the startup files again", &format!("{detail} {OWN_MENU} Write the files to your USB stick, start macOS from it, and look here again."))]].concat());
            match around.can_sleep {
                CanSleep::Yes => found(title, &often, vec![Card {
                    icon: "power",
                    title: "Let only the power button wake it".into(),
                    text: format!("Your mouse and keyboard can no longer wake this PC. {RISK}"),
                    button: put(around),
                    act: Do::Change { change: Change::StayAsleep },
                }], next_steps(around, night)),
                CanSleep::Already => by_hand("The startup files are set to keep it asleep already. If macOS was started with other files, start it with these first."),
                CanSleep::Never => by_hand("This PC is set to stay asleep already, or its firmware has no switch for it."),
                CanSleep::ByHand => or_build("The startup files have only a part of the repair for this, something else in them does the same, or they can't be changed. So Hackbook leaves them as they are.", &format!("Files that Hackbook {WITH_REPAIR} or newer builds in Windows or Linux have the whole repair in them, switched off. Changes that you have made by hand are not in them.")),
                CanSleep::NotReadable => or_build("macOS gives out the hardware tables of this PC, but they are damaged or unusual, so Hackbook can't make the repair for this from them.", &format!("Perhaps Windows or Linux gets the tables whole. Then files that Hackbook {WITH_REPAIR} or newer builds there have the repair in them, switched off.")),
                CanSleep::BuildAgain => found(title, &format!("{often} This macOS does not give out what Hackbook needs to repair that here. Windows and Linux do."), Vec::new(), vec![
                    step("Start Windows or Linux on this PC", &format!("{OWN_MENU} Open Hackbook {WITH_REPAIR} or newer there. Files that it builds have the repair in them, switched off.")),
                    step("Build the startup files again", "Write them to your USB stick."),
                    step("Start macOS from the stick, and look here again", "Hackbook only has to switch the repair on then."),
                    step("Is it still not offered?", "Then the firmware of this PC has no switch for it. Turn the mouse over at night, and turn off wake on USB in the BIOS."),
                ]),
                CanSleep::Closed => found(title, &format!("{often} The startup files on the drive are closed, so Hackbook can't see yet if they have the repair for this."), Vec::new(), vec![
                    step("Plug in the USB stick that starts macOS", "Hackbook tries the repair there first. That is safer."),
                    step("Or open the files on the drive", "Choose Open the Editor below. macOS asks for your password."),
                    step("Look here again", "Hackbook then says if it can repair this here."),
                ]),
            }
        }
        Some((Cause::Bluetooth, count)) => found("A Bluetooth device wakes this PC", &format!("Often it is a mouse or a keyboard. It happened {} {}.", times(count), night_words(&rest.day, now)), Vec::new(), vec![
            step("Turn the mouse and the keyboard off tonight", "If it sleeps then, one of them is the reason."),
            step("Turn Bluetooth off before it sleeps", "It is in the menu bar. The power button wakes the PC as always."),
        ]),
        Some((Cause::Network, count)) => found("The network wakes this PC", &format!("Another device asks for it. It happened {} {}.", times(count), night_words(&rest.day, now)), vec![settings("Don't wake for the network", "Turn off “Wake for network access” there. Nothing in the startup files changes.")], vec![
            step("Turn the switch off", "On a laptop it is under Battery, then Options."),
            night,
        ]),
        Some((Cause::Clock, count)) => found("macOS wakes this PC itself", &format!("It looks for mail and updates while you are away. It happened {} {}.", times(count), night_words(&rest.day, now)), vec![settings("Turn off Power Nap", "Turn off “Power Nap” and “Wake for network access” there. Nothing in the startup files changes.")], vec![
            step("Turn both switches off", "If you find only one of them, that is enough."),
            night,
        ]),
        Some((_, count)) => found("Something wakes this PC", &format!("macOS does not say what. It happened {} {}.", times(count), night_words(&rest.day, now)), Vec::new(), vec![
            step("Unplug everything on USB for one night", "If it sleeps then, plug in one device after the other."),
            step("Take out the network cable for a night", "Some routers wake a PC."),
            step("Look here again", "Hackbook reads every night."),
        ]),
    }
}

fn sound(seen: &Seen, around: &Around, tried: &[Try]) -> Found {
    let own = seen.sound.as_ref().is_some_and(|sound| sound.own);
    let count = tried.len();
    if around.sound_finds_itself || (around.sounds.is_empty() && count == 0) {
        return if own {
            found("The driver runs, so look at the socket", "macOS sees the sound of this PC. Often it only goes to the wrong place.", vec![Card { icon: "sound", title: "Choose where the sound goes".into(), text: "Look at every line under Output, and play a song for each of them.".into(), button: "Open Settings", act: Do::Settings { page: "sound" } }], vec![
                step("Try every socket", "The green one at the back is the usual one."),
                step("Use the sound of the screen", "A screen with a cable for picture and sound has its own line there."),
            ])
        } else if around.sound_finds_itself {
            found("The driver has the sound chip, but makes no sound", "This driver, IOAudioHDA, looks for the sockets by itself, so there are no settings to try.", Vec::new(), vec![
                step("Plug in headphones or speakers", "Some sockets are only there while something is in them."),
                step("Shut down before you start macOS", "Windows can leave the chip in a state that macOS can't use. A restart is not enough then."),
                step("Or use a USB sound adapter", "The simple ones for a few euros need no driver."),
            ])
        } else {
            found("macOS does not see the sound chip", "Without the chip there are no other settings to try. A USB sound adapter works at once.", Vec::new(), vec![
                step("Look in the BIOS", "The sound of the board, often called HD Audio, must be on."),
                step("Shut down before you start macOS", "Windows can leave the chip in a state that macOS can't use. A restart is not enough then."),
                step("Or use a USB sound adapter", "The simple ones for a few euros need no driver."),
            ])
        };
    }
    if around.sounds.is_empty() {
        return found("You have tried all settings", "None of the settings for this sound chip made a sound. A USB sound adapter works at once.", Vec::new(), vec![
            step("Shut down before you start macOS", "Windows can leave the chip in a state that macOS can't use. A restart is not enough then."),
            step("Look under Output", "In System Settings, Sound. Choose each line once and play a song."),
        ]);
    }
    let cards = around.sounds.iter().take(3).enumerate().map(|(index, (number, about))| Card {
        icon: "sound",
        title: format!("Settings number {number}"),
        text: if about.is_empty() { "Without a note from their author.".into() } else { format!("“{about}”") },
        button: if index == 0 { put(around) } else { "Try..." },
        act: Do::Change { change: Change::Sound { number: *number } },
    }).collect();
    let title = if count == 0 { "Try other settings for the sound" } else { "Try the next settings" };
    let text = "Every board connects its sockets in another way. Only trying shows which settings fit. The notes are from their authors.";
    found(title, text, cards, next_steps(around, step("Play a song", "Try every socket, and each line under Output.")))
}

fn internet(seen: &Seen) -> Found {
    let settings = Card { icon: "wifi", title: "Look at the switch first".into(), text: "Wi-Fi or Bluetooth can simply be turned off.".into(), button: "Open Settings", act: Do::Settings { page: "network" } };
    match (seen.wifi, seen.bluetooth) {
        (Some(false), _) | (Some(true), Some(false)) => found("One of them is turned off", "macOS sees the card, but its switch is off.", vec![settings], vec![step("Turn it on and wait a moment", "It needs up to half a minute after a start.")]),
        (Some(true), _) => found("The Wi-Fi card is there", if seen.bluetooth.is_none() { "macOS sees no Bluetooth. On most cards it is connected inside the PC with USB." } else { "macOS sees Wi-Fi and Bluetooth, and both are on." }, Vec::new(), vec![
            step("Shut down for a minute", "Pull the plug too. Bluetooth often comes back after that, and a restart is not enough."),
            step("Check the USB sockets", "Bluetooth needs one of them inside the PC. Hackbook sets them up in Windows or Linux."),
            step("Move the USB 3 drives away", "They disturb Wi-Fi with 2.4 GHz when they are close to the antenna."),
        ]),
        (None, _) => found("macOS sees no Wi-Fi of its own", "That is normal for Intel cards: their driver looks like a cable to macOS.", Vec::new(), vec![
            step("Open HeliPort if you have an Intel card", "This free app shows the networks. It is the Wi-Fi sign for these cards."),
            step("After an update of macOS, update the drivers", "They are made for one version. Look under Updates."),
            step("Use the cable or an iPhone", "An iPhone can share its internet over USB. An Android phone needs an extra driver in macOS."),
        ]),
    }
}

fn picture(seen: &Seen, known: &Known, around: &Around) -> Found {
    if seen.graphics.is_empty() || has_driver(seen) {
        return found("The graphics driver is running", "So the reason is often the cable, the socket or the settings of the screen.", vec![Card { icon: "gpu", title: "Look at the settings of the screen".into(), text: "The size and the speed of the picture can be wrong after an update.".into(), button: "Open Settings", act: Do::Settings { page: "displays" } }], vec![
            step("Use the sockets of the graphics card", "The ones of the mainboard stay dark when macOS uses the card."),
            step("Try another cable", "DisplayPort works more often than HDMI."),
        ]);
    }
    let name = seen.graphics.first().map(|card| card.name.as_str()).unwrap_or_default();
    let updated = known.before.as_ref().is_some_and(|before| before.driver);
    let release = seen.macos.as_deref().and_then(release_of);
    if release >= Some(Release::Monterey) && (updated || seen.patched || around.patcher) {
        let text = if updated { "Every update of macOS takes it away, because Apple has no driver for this card any more. It takes about ten minutes to bring it back." } else { "Apple has no driver for this card any more. A free app brings the old one back." };
        let cards = if around.patcher {
            vec![Card { icon: "gpu", title: "OpenCore Legacy Patcher".into(), text: "The app that brought the driver the last time. It asks for your password.".into(), button: "Open the App", act: Do::Patcher }]
        } else {
            Vec::new()
        };
        let mut steps = vec![
            typed("Choose the root patches", "It finds the right driver for your card.", "Post-Install Root Patch"),
            typed("Start it", "macOS asks for your password.", "Start Root Patching"),
            step("Restart when it asks you to", "Then open Hackbook again. Never choose “Build and Install OpenCore”: it replaces your startup files."),
        ];
        if !around.patcher {
            steps.insert(0, step("Open “Set up the graphics” on your USB stick", "It gets the app from its makers and opens it. The file is there if your card needs it."));
        }
        return found("Bring back the graphics driver", text, cards, steps);
    }
    found("macOS has no driver for these graphics", &if name.is_empty() { "The picture works, but slowly.".to_owned() } else { format!("The picture of {name} works, but slowly.") }, Vec::new(), vec![
        step("Check this PC in Windows or Linux", "Hackbook knows there which versions of macOS have a driver for your card."),
        step("Make the startup files again", "They choose the graphics that work. You only put them on the stick, and don't have to install macOS again."),
    ])
}

/// The steps to a new check. The first two are the ways that always lead to the sockets: the page before new files is not shown
/// to everybody. The program on the stick leaves files alone that Hackbook did not put on the drive, and Backups replaces them.
fn check_sockets(plug: &str) -> [Line; 4] {
    [
        step("Open Hackbook in Windows or Linux", "If it asks whether macOS started, choose Yes, macOS is running. Then click USB sockets, and say that one doesn't work."),
        step("If it doesn't ask", "Choose Check This PC, Open Last Files, the tab If it does not start, and there A USB socket does not work."),
        step("Choose Check or Choose USB Ports", &format!("{plug} If it knows them, choose Try Them or Check Again first. Or use Choose Yourself or Use Automatic.")),
        step("Continue, and put the new files on the stick", "Start macOS from it. If it helped, open Backups here and choose Copy to the Drive. If that is not there, open Start without the stick on the stick."),
    ]
}

fn usb(seen: &Seen) -> Found {
    if seen.usb.is_some_and(|usb| usb.too_many) {
        return found("There are more sockets than macOS can use", "macOS uses 15 on each controller and leaves out the others. Fast sockets count twice.", Vec::new(),
            check_sockets("Plug your things only into the sockets that you use.").into());
    }
    let ports = seen.usb.map(|usb| format!("macOS knows {} of them and leaves none out.", usb.ports)).unwrap_or_else(|| "macOS did not say anything about them.".into());
    let mut steps = vec![step("Did you turn it off yourself?", "Look on the page USB Ports in Windows or Linux."), step("Try the socket in Windows or Linux", "If it is dead there too, its cable inside is loose.")];
    steps.extend(check_sockets("Plug something into each socket that you use."));
    found("A socket is missing in the list", &ports, Vec::new(), steps)
}

fn account(seen: &Seen) -> Found {
    let mut steps = vec![
        step("Sign in to the App Store first", "If that does not work either, wait a day. Apple blocks an account for a while after many tries."),
        step("Look at your serial number", "It must be yours alone. Hackbook makes a new one in its settings, in Windows or Linux."),
        step("Sign out everywhere and restart", "Then sign in to System Settings, and to Messages last."),
    ];
    if seen.wifi.is_some() {
        steps.push(step("Keep the network cable set up", "Apple's services look at the first network, and that should be one inside the PC."));
    }
    found("Apple does not know this PC yet", "Messages and FaceTime ask Apple for more than the App Store does. A new account or a new PC often needs a little time.", Vec::new(), steps)
}

/// Always on the drive: OpenCore puts the drive in front that it was started from.
fn windows() -> Found {
    found("Windows has put itself in front", "Its updates do that. The PC then starts Windows and never shows the start menu.", vec![Card {
        icon: "power",
        title: "Put OpenCore in front again".into(),
        text: format!("From now on OpenCore writes itself into the list of the PC at every start. {RISK}"),
        button: ON_DRIVE,
        act: Do::Change { change: Change::First },
    }], vec![
        step("Have your USB stick ready", "This change goes on the drive with macOS. If macOS does not start after it, the stick is your way back."),
        step("Start the start menu once by hand", "Tap F8, F11 or F12 when the PC turns on, and choose the drive with macOS."),
        step("From then on it comes first", "Windows is in the start menu too, so you can still choose it."),
    ])
}

fn clock() -> Found {
    found("Both read the same clock in another way", "macOS keeps the time of Greenwich in the clock of the PC, and Windows keeps your own time. One change in Windows ends that.", Vec::new(), vec![
        step("Start Windows", "Search for Terminal, and choose Run as administrator."),
        typed("Type this line and press Return", "Take a photo of it, or send it to yourself.", r"reg add HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation /v RealTimeIsUniversal /t REG_DWORD /d 1 /f"),
        step("Restart Windows", "If the time is still wrong, choose Sync now in the settings for the time."),
    ])
}

const NAMES: [(Problem, &str, &str); 8] = [
    (Problem::Sound, "Sound", "sound"),
    (Problem::Sleep, "Sleep", "moon"),
    (Problem::Internet, "Wi-Fi and Bluetooth", "wifi"),
    (Problem::Picture, "Picture", "gpu"),
    (Problem::Usb, "USB sockets", "usb"),
    (Problem::Account, "Apple Account", "message"),
    (Problem::Windows, "Windows starts first", "drive"),
    (Problem::Clock, "The clock", "clock"),
];

/// Whether the running macOS was started with the files that have the change. Nothing if OpenCore does not tell.
fn runs_with(seen: &Seen, last: &Try) -> Option<bool> {
    match (&seen.place, &seen.started) {
        (Some(place), _) if !last.place.is_empty() => Some(place.eq_ignore_ascii_case(&last.place)),
        (_, Some(drive)) => Some(drive.usb == last.stick),
        _ => None,
    }
}

/// This macOS was started before the change, or from another place. So nobody can say yet that it helped.
pub(super) fn runs_without(seen: &Seen, last: &Try) -> bool {
    !seen.booted.is_some_and(|booted| booted > last.at) || runs_with(seen, last) == Some(false)
}

/// After a change: start with it, and then say if it helped.
fn after_try(id: Problem, seen: &Seen, last: &Try, only_stick: bool) -> Found {
    let restarted = seen.booted.is_some_and(|booted| booted > last.at);
    let runs = runs_with(seen, last);
    let first = if last.stick {
        step(&format!("Restart, and start from {}", last.drive), "Tap F8, F11 or F12 when the PC turns on, and choose the stick.")
    } else if id == Problem::Windows {
        step(&format!("Restart, and start from {} once", last.drive), "Tap F8, F11 or F12 when the PC turns on, and choose the drive with macOS. OpenCore puts itself in front then.")
    } else if restarted {
        step("Take the stick out, and restart", &format!("macOS starts from {} then, with the change.", last.drive))
    } else {
        step("Restart this PC", "macOS starts with the change.")
    };
    let how = match id {
        Problem::Sleep => step("Let it sleep for a night", "Choose Sleep in the Apple menu."),
        Problem::Sound => step("Play a song", "Try every socket, and look under Output in the settings for Sound."),
        _ => step("Turn the PC on as always", "The start menu comes first now."),
    };
    if runs_without(seen, last) {
        return found("The change is ready. Start with it", &format!("It is on {} now, and this macOS still runs without it.", last.drive), Vec::new(), vec![first, how, step("Look here again", "Hackbook asks you then if it helped.")]);
    }
    let cards = if last.stick && !only_stick {
        vec![Card { icon: "drive", title: "Make the same change on the drive".into(), text: format!("Then macOS has it without the stick too. {RISK}"), button: "Change the Drive...", act: Do::Drive }]
    } else {
        Vec::new()
    };
    if runs.is_none() {
        return found("Did it help?", &format!("If you started from {}, macOS runs with the change now. OpenCore does not say where it was started from.", last.drive), cards, vec![first, how]);
    }
    let slept_well = id == Problem::Sleep && seen.rest.as_ref().is_some_and(|rest| woke_alone(rest) == 0 && rest.long >= NIGHT);
    // The night before the change says nothing about it.
    let (title, text) = if slept_well { ("It slept well", "Nothing woke this PC the last time.") } else { ("Did it help?", "This macOS runs with the change. Try it, and say how it went.") };
    found(title, text, cards, vec![how])
}

/// The row of the overview that only the person can answer.
pub(super) fn row_of(id: Problem) -> Option<Id> {
    match id {
        Problem::Sound => Some(Id::Sound),
        Problem::Account => Some(Id::Account),
        _ => None,
    }
}

pub fn repair(id: Problem, seen: &Seen, known: &Known, around: &Around, now: u64) -> Repair {
    // Numbers for the sound that were tried with another driver before don't count.
    let tried = known.tries.get(&id).filter(|_| id != Problem::Sound || !around.sound_finds_itself).map(Vec::as_slice).unwrap_or_default();
    // After a no the change stays in the files, but the question is answered.
    let again = tried.last().filter(|last| !last.failed).map(|last| after_try(id, seen, last, around.only_stick));
    let asks = again.is_some();
    if id == Problem::Sleep && !asks {
        let missed = || hibernate::missed(seen, known).map(|missed| Repair { cards: hibernate::undo_card(seen, known, now).into_iter().collect(), ..hibernate::maybe_missed(missed, seen.is_laptop(), now) });
        if let Some(view) = hibernate::after_change(seen, known, now).or_else(missed) {
            return view;
        }
    }
    let Found { title, text, mut cards, steps } = again.unwrap_or_else(|| match id {
        Problem::Sound => sound(seen, around, tried),
        Problem::Sleep => sleep(seen, around, now),
        Problem::Internet => internet(seen),
        Problem::Picture => picture(seen, known, around),
        Problem::Usb => usb(seen),
        Problem::Account => account(seen),
        Problem::Windows => windows(),
        Problem::Clock => clock(),
    });
    // The first settings for the sound are often the wrong ones, so the next ones are never far away.
    if asks && id == Problem::Sound {
        cards.extend(sound(seen, around, tried).cards.into_iter().take(1));
    }
    if id == Problem::Sleep && !asks {
        cards.extend(hibernate::undo_card(seen, known, now));
    }
    let (_, name, icon) = NAMES.into_iter().find(|(known, ..)| *known == id).unwrap_or(NAMES[0]);
    let rest = seen.rest.as_ref().filter(|_| id == Problem::Sleep);
    // The last settings can work after all, for example in another socket. They are still on the stick, and only there.
    let late = tried.last().is_some_and(|last| last.failed && last.stick && seen.booted.is_some_and(|booted| booted > last.at) && runs_with(seen, last) != Some(false));
    let drive = late && !around.only_stick || cards.iter().any(|card| card.act == Do::Drive);
    let said_no = !asks && row_of(id).and_then(|row| known.told.get(&row)).is_some_and(|told| !told.works);
    let goes = cards.iter().find_map(|card| match &card.act {
        Do::Change { change: Change::First } => Some(None),
        Do::Change { .. } => Some(around.stick.as_ref()),
        _ => None,
    }).map(|stick| match stick {
        Some(name) => Goes { name: Some(name.clone()), stick: true, back: if around.starts_alone { BACK_DRIVE } else { BACK_NONE } },
        None => Goes { name: around.drive.clone(), stick: false, back: BACK_STICK },
    });
    Repair {
        id, name, icon, title, text, night_title: "The last long sleep", night: rest.map(moments).unwrap_or_default(), slept: rest.map(slept), cards, steps_title: None, steps, notes: Vec::new(), status: None,
        asks, waits: false, no_yes: false, no_wake: id == Problem::Sleep && !asks, settings: false, said_no, drive, goes,
    }
}

/// The numbers for this sound chip, the best first, without the ones that were heard already.
fn sounds(chip: Option<(u16, u16)>, now: Option<u16>, known: &Known, laptop: bool) -> Vec<(u16, String)> {
    let Some((vendor, device)) = chip else { return Vec::new() };
    let Ok(data) = hackbook_data::HardwareData::bundled() else { return Vec::new() };
    let Some(layouts) = data.codecs.get(&PciId { vendor, device }) else { return Vec::new() };
    let tried = known.tries.get(&Problem::Sound).into_iter().flatten().filter_map(|tried| match tried.change {
        Change::Sound { number } => Some(number),
        _ => None,
    });
    let tried: Vec<u16> = tried.chain(now).collect();
    let ranked = hackbook_kexts::rank_layouts(layouts, &Board::default(), laptop);
    ranked.into_iter().filter(|one| !tried.contains(&one.id)).map(|one| {
        let about = layouts.iter().find(|layout| layout.id == one.id).map(|layout| layout.comment.trim().to_owned()).unwrap_or_default();
        (one.id, about)
    }).collect()
}

impl Home {
    pub fn tiles(&self) -> Vec<Tile> {
        tiles(&self.last(), &self.known(), RealHost.now())
    }

    pub fn repair(&self, id: Problem) -> Repair {
        if id == Problem::Sleep {
            self.last();
            self.sees_hibernation();
        }
        let (seen, known, programs) = (self.last(), self.known(), self.programs.as_ref());
        let sound_finds_itself = id == Problem::Sound && mac::sound_finds_itself(programs);
        let stick = self.stick();
        *self.offered.lock().unwrap_or_else(PoisonError::into_inner) = Some(offered(stick.as_ref()));
        let around = Around {
            stick: stick.as_ref().map(|area| area.drive.name.clone()),
            sound_finds_itself,
            sounds: if id == Problem::Sound && !sound_finds_itself { sounds(mac::sound_chip(programs), mac::sound_number(programs), &known, seen.is_laptop()) } else { Vec::new() },
            can_sleep: if id == Problem::Sleep { self.can_sleep(stick.as_ref()) } else { CanSleep::default() },
            patcher: id == Problem::Picture && mac::is_there(programs, PATCHER),
            drive: self.drive_name(),
            starts_alone: self.starts_alone(),
            only_stick: self.only_stick(),
        };
        repair(id, &seen, &known, &around, RealHost.now())
    }

    /// The person has said how it went. A change that did not help is taken back, and the list of tries begins anew. Numbers
    /// for the sound are the exception: the next one takes the place of the last one, and none is offered twice.
    pub fn solved(&self, id: Problem, works: bool) -> Result<(), Failure> {
        let taken_back = works || id == Problem::Sound || self.take_back(id)?;
        let now = RealHost.now();
        let _ = self.change_known(|known| {
            if works || id != Problem::Sound {
                known.tries.remove(&id);
            } else if let Some(last) = known.tries.get_mut(&id).and_then(|tries| tries.last_mut()) {
                last.failed = true;
            }
            if let Some(row) = row_of(id) {
                known.tell(row, works, now);
            }
        });
        // Said only after the answer is kept. Otherwise the page would ask the same question for ever.
        if taken_back { Ok(()) } else { Err(failed("The change is still in the files", "They were changed again since then, so Hackbook did not go back by itself. Open Backups and choose the files that you want to go back to.")) }
    }

    /// Opens a page of System Settings.
    pub fn settings(&self, page: &str) -> Result<(), Failure> {
        let new = self.last().macos.as_deref().and_then(release_of) >= Some(Release::Ventura);
        let place = match (page, new) {
            ("updates", true) => "com.apple.Software-Update-Settings.extension",
            ("updates", false) => "com.apple.preferences.softwareupdate",
            ("energy", true) => "com.apple.Energy-Saver-Settings.extension",
            ("energy", false) => "com.apple.preference.energysaver",
            ("sound", true) => "com.apple.Sound-Settings.extension",
            ("sound", false) => "com.apple.preference.sound",
            ("network", true) => "com.apple.Network-Settings.extension",
            ("network", false) => "com.apple.preference.network",
            ("displays", true) => "com.apple.Displays-Settings.extension",
            ("displays", false) => "com.apple.preference.displays",
            _ => return Err(failed("There is no such page", "Open System Settings yourself.")),
        };
        self.show(&format!("x-apple.systempreferences:{place}"))
    }

    pub fn open_patcher(&self) -> Result<(), Failure> {
        self.show(PATCHER)
    }

    fn show(&self, what: &str) -> Result<(), Failure> {
        self.programs.ask("/usr/bin/open", &[what]).map(drop).ok_or_else(|| failed("It could not be opened", "Open it yourself: it is in the Applications folder or in the Apple menu."))
    }
}

const PATCHER: &str = "/Applications/OpenCore-Patcher.app";

#[cfg(test)]
mod tests {
    use super::super::tests::{healthy, NOW};
    use super::*;
    use hackbook_host::mac::{Drive, Graphics, Moment, Usb};

    fn restless(cause: Cause) -> Seen {
        let mut seen = healthy();
        let woke = |at: &str| Moment { at: at.into(), woke: Some(cause), alone: true };
        seen.rest.as_mut().unwrap().moments.splice(1..1, [woke("01:42"), woke("03:15"), woke("05:20")]);
        seen.rest.as_mut().unwrap().asleep = 370;
        seen
    }

    fn stick() -> Around {
        Around { stick: Some("SanDisk Ultra".into()), drive: Some("WD Blue SN570".into()), starts_alone: true, can_sleep: CanSleep::Yes, sounds: vec![(11, "Gigabyte Z390".into()), (12, String::new())], ..Around::default() }
    }

    fn tried(change: Change, stick: bool) -> Try {
        Try { change, at: NOW, stick, drive: if stick { "SanDisk Ultra" } else { "WD Blue SN570" }.into(), place: String::new(), failed: false, plan: None }
    }

    fn look(id: Problem, seen: &Seen, known: &Known, around: &Around) -> Repair {
        repair(id, seen, known, around, NOW)
    }

    #[test]
    fn the_reason_decides_what_helps() {
        let known = Known::default();
        let usb = look(Problem::Sleep, &restless(Cause::Usb), &known, &stick());
        assert_eq!((usb.title.as_str(), usb.slept.as_deref(), usb.night.len()), ("Something on USB wakes this PC", Some("It slept 6 of 8 hours."), 5));
        assert_eq!((usb.cards[0].button, &usb.cards[0].act), ("Put on the Stick...", &Do::Change { change: Change::StayAsleep }));
        // Without the stick, and with tables that have nothing to change.
        assert_eq!(look(Problem::Sleep, &restless(Cause::Input), &known, &Around { can_sleep: CanSleep::Yes, ..Around::default() }).cards[0].button, "Change the Files...");
        assert!(look(Problem::Sleep, &restless(Cause::Usb), &known, &Around::default()).cards.is_empty());
        for cause in [Cause::Network, Cause::Clock] {
            assert_eq!(look(Problem::Sleep, &restless(cause), &known, &stick()).cards[0].act, Do::Settings { page: "energy" });
        }
        assert_eq!(look(Problem::Sleep, &healthy(), &known, &stick()).title, "It sleeps well");
        assert_eq!(look(Problem::Sleep, &Seen::default(), &known, &stick()).title, "It has not slept yet");
    }

    /// Hackbook asks if it helped only after a start with the change.
    #[test]
    fn a_change_is_judged_after_a_start_with_it() {
        let mut known = Known::default();
        let mut seen = restless(Cause::Usb);
        known.tries.insert(Problem::Sleep, vec![tried(Change::StayAsleep, true)]);
        let view = look(Problem::Sleep, &seen, &known, &stick());
        assert_eq!((view.title.as_str(), view.asks, view.cards.len()), ("The change is ready. Start with it", true, 0));
        // A new start, but from the drive.
        seen.booted = Some(NOW + 100);
        assert_eq!(look(Problem::Sleep, &seen, &known, &stick()).title, "The change is ready. Start with it");
        seen.started = Some(Drive { name: "SanDisk Ultra".into(), usb: true });
        let view = look(Problem::Sleep, &seen, &known, &stick());
        assert_eq!((view.title.as_str(), &view.cards[0].act), ("Did it help?", &Do::Drive));
        // The stick was pulled out after the start, but the name of its partition is known.
        known.tries.get_mut(&Problem::Sleep).unwrap()[0].place = "0F0F".into();
        (seen.started, seen.place) = (None, Some("0f0f".into()));
        assert_eq!(look(Problem::Sleep, &seen, &known, &stick()).text, "This macOS runs with the change. Try it, and say how it went.");
        seen.place = Some("69A8AF57".into());
        assert_eq!(look(Problem::Sleep, &seen, &known, &stick()).title, "The change is ready. Start with it");
        // OpenCore does not tell where it was started from. Then it is a question, and the way to the drive stays.
        seen.place = None;
        let view = look(Problem::Sleep, &seen, &known, &stick());
        assert_eq!((view.title.as_str(), view.asks, &view.cards[0].act), ("Did it help?", true, &Do::Drive));
        assert!(view.text.starts_with("If you started from SanDisk Ultra") && view.steps[0].title == "Restart, and start from SanDisk Ultra");
        seen.booted = Some(NOW - 100);
        assert_eq!(look(Problem::Sleep, &seen, &known, &stick()).title, "The change is ready. Start with it");
        // The change is on the drive, and macOS was started from the stick.
        known.tries.insert(Problem::Sleep, vec![tried(Change::StayAsleep, false)]);
        (seen.booted, seen.started) = (Some(NOW + 100), Some(Drive { name: "SanDisk Ultra".into(), usb: true }));
        let view = look(Problem::Sleep, &seen, &known, &stick());
        assert_eq!((view.title.as_str(), view.steps[0].title.as_str()), ("The change is ready. Start with it", "Take the stick out, and restart"));
    }

    /// OpenCore puts the drive in front that it was started from, so this change never goes on the stick.
    #[test]
    fn opencore_comes_in_front_only_from_the_drive() {
        let mut known = Known::default();
        for around in [stick(), Around::default()] {
            assert_eq!(look(Problem::Windows, &healthy(), &known, &around).cards[0].button, "Change the Files...");
        }
        known.tries.insert(Problem::Windows, vec![tried(Change::First, false)]);
        assert_eq!(look(Problem::Windows, &healthy(), &known, &stick()).steps[0].title, "Restart, and start from WD Blue SN570 once");
    }

    /// Hackbook can't see these two, so a no must not stay for ever.
    #[test]
    fn a_no_can_be_taken_back() {
        let mut known = Known::default();
        let said_no = |id, known: &Known| look(id, &healthy(), known, &stick()).said_no;
        assert!(!said_no(Problem::Account, &known) && !said_no(Problem::Sound, &known));
        known.tell(Id::Account, false, NOW);
        known.tell(Id::Sound, false, NOW);
        assert!(said_no(Problem::Account, &known) && said_no(Problem::Sound, &known) && !said_no(Problem::Sleep, &known));
        known.tries.insert(Problem::Sound, vec![tried(Change::Sound { number: 11 }, true)]);
        let view = look(Problem::Sound, &healthy(), &known, &stick());
        assert!(view.asks && !view.said_no);
        known.tell(Id::Account, true, NOW);
        assert!(!said_no(Problem::Account, &known));
    }

    /// Files that Hackbook makes anew keep the sockets that were checked before, so the steps lead to a new check.
    #[test]
    fn a_missing_socket_is_checked_again() {
        let mut seen = healthy();
        for too_many in [false, true] {
            seen.usb = Some(Usb { ports: 20, too_many });
            let steps: String = look(Problem::Usb, &seen, &Known::default(), &Around::default()).steps.iter().map(|step| format!("{}. {} ", step.title, step.detail)).collect();
            assert!(steps.contains("Check or Choose USB Ports") && steps.contains("Try Them") && steps.contains("Choose Yourself") && steps.contains("Use Automatic") && steps.contains("Yes, macOS is running") && steps.contains("Copy to the Drive"), "{steps}");
            // Only the person knows if it was a choice, so that comes before a loose cable.
            assert_eq!(steps.starts_with("Did you turn it off yourself?"), !too_many, "{steps}");
        }
    }

    #[test]
    fn one_setting_for_the_sound_after_the_other() {
        let mut known = Known::default();
        let mut seen = healthy();
        let view = look(Problem::Sound, &seen, &known, &stick());
        assert_eq!((view.cards.len(), view.cards[0].title.as_str()), (2, "Settings number 11"));
        known.tries.insert(Problem::Sound, vec![tried(Change::Sound { number: 11 }, false)]);
        seen.booted = Some(NOW + 100);
        let around = Around { sounds: vec![(12, String::new())], ..Around::default() };
        let view = look(Problem::Sound, &seen, &known, &around);
        assert_eq!((view.title.as_str(), view.cards.len(), &view.cards[0].act), ("Did it help?", 1, &Do::Change { change: Change::Sound { number: 12 } }));
        assert_eq!(look(Problem::Sound, &healthy(), &Known::default(), &Around::default()).title, "The driver runs, so look at the socket");
        seen.sound = None;
        assert_eq!(look(Problem::Sound, &seen, &Known::default(), &Around::default()).title, "macOS does not see the sound chip");
        // A driver without such numbers. Those that were tried with the driver before it say nothing.
        let itself = Around { sound_finds_itself: true, ..Around::default() };
        known.tries.get_mut(&Problem::Sound).unwrap()[0].at = 0;
        for on_stick in [false, true] {
            known.tries.get_mut(&Problem::Sound).unwrap()[0].stick = on_stick;
            for known in [&Known::default(), &known] {
                let view = look(Problem::Sound, &seen, known, &itself);
                assert_eq!((view.title.as_str(), view.asks, view.cards.len()), ("The driver has the sound chip, but makes no sound", false, 0));
                assert_eq!(look(Problem::Sound, &healthy(), known, &itself).title, "The driver runs, so look at the socket");
            }
        }
    }

    #[test]
    fn a_setting_that_did_not_help_is_not_asked_about_again() {
        let mut seen = healthy();
        seen.booted = Some(NOW + 100);
        seen.started = Some(Drive { name: "SanDisk Ultra".into(), usb: true });
        let mut known = Known::default();
        known.tries.insert(Problem::Sound, vec![Try { failed: true, ..tried(Change::Sound { number: 11 }, true) }]);
        let view = look(Problem::Sound, &seen, &known, &Around { sounds: vec![(12, String::new())], ..stick() });
        assert_eq!((view.title.as_str(), view.asks, view.cards.len(), &view.cards[0].act), ("Try the next settings", false, 1, &Do::Change { change: Change::Sound { number: 12 } }));
        let view = look(Problem::Sound, &seen, &known, &Around { sounds: Vec::new(), ..stick() });
        assert_eq!((view.title.as_str(), view.asks, view.cards.len()), ("You have tried all settings", false, 0));
        // It works after all. macOS runs with it from the stick, so it still has to go on the drive.
        assert!(view.drive);
        let without = |change: &dyn Fn(&mut Seen, &mut Try)| {
            let (mut seen, mut known) = (seen.clone(), known.clone());
            change(&mut seen, &mut known.tries.get_mut(&Problem::Sound).unwrap()[0]);
            look(Problem::Sound, &seen, &known, &stick()).drive
        };
        assert!(!without(&|_, last| last.stick = false) && !without(&|seen, _| seen.booted = Some(NOW - 100)) && !without(&|seen, _| seen.started = Some(Drive { name: "WD Blue SN570".into(), usb: false })));
        // The next one is a question again.
        known.tries.get_mut(&Problem::Sound).unwrap().push(tried(Change::Sound { number: 12 }, true));
        assert!(look(Problem::Sound, &seen, &known, &stick()).asks);
    }

    /// The real list of settings: those that were heard already are not offered again.
    #[test]
    fn the_settings_for_a_real_sound_chip() {
        let chip = Some((0x10EC, 0x0897));
        let all = sounds(chip, None, &Known::default(), false);
        assert!(all.len() > 3);
        let next = sounds(chip, Some(all[0].0), &Known::default(), false);
        assert_eq!((next.len(), &next[0]), (all.len() - 1, &all[1]));
        assert!(sounds(None, None, &Known::default(), false).is_empty() && sounds(Some((1, 1)), None, &Known::default(), false).is_empty());
    }

    #[test]
    fn a_graphics_driver_that_an_update_took_away() {
        let mut seen = healthy();
        let mut known = Known::default();
        assert_eq!(look(Problem::Picture, &seen, &known, &Around::default()).title, "The graphics driver is running");
        known.saw(&seen);
        seen.macos = Some("15.8.5".into());
        seen.graphics = vec![Graphics { name: "NVIDIA GeForce GTX 760".into(), driver: false }];
        known.saw(&seen);
        let view = look(Problem::Picture, &seen, &known, &Around { patcher: true, ..Around::default() });
        assert_eq!((view.title.as_str(), &view.cards[0].act), ("Bring back the graphics driver", &Do::Patcher));
        assert_eq!(look(Problem::Picture, &seen, &known, &Around::default()).steps.len(), 4);
        // No app can help High Sierra to Big Sur, and nobody has patched this one.
        seen.macos = Some("11.7.10".into());
        assert_eq!(look(Problem::Picture, &seen, &known, &Around::default()).title, "macOS has no driver for these graphics");
    }

    #[test]
    fn the_tiles_say_what_was_seen() {
        let found = |seen: &Seen, known: &Known| tiles(seen, known, NOW).into_iter().filter(|tile| tile.found).map(|tile| tile.id).collect::<Vec<_>>();
        assert!(found(&healthy(), &Known::default()).is_empty() && found(&Seen::default(), &Known::default()).is_empty());
        let mut known = Known::default();
        known.tell(Id::Sound, false, NOW);
        assert_eq!(found(&restless(Cause::Usb), &known), [Problem::Sound, Problem::Sleep]);
        // Every problem has a page, whatever is known.
        for tile in tiles(&Seen::default(), &known, NOW) {
            let view = look(tile.id, &Seen::default(), &known, &Around::default());
            assert!(!view.title.is_empty() && !view.steps.is_empty() && view.name != "", "{:?}", tile.id);
        }
    }
}
