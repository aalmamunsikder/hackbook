//! "After Installing": does every part work in macOS? The person tries one after the other there and tells Hackbook
//! how it went. [`checks`] and [`sample_checks`] are the questions, and [`fix`] is what helps after a no. The same
//! list is a page on the stick: see [`crate::paper::list`].

use crate::advice::{Advice, Try};
use crate::first::{self, Listed, Question, Start};
use crate::graphics::{Driver, Graphics};
use crate::guide::{line, Line};
use crate::pc::{mac, Pc};
use crate::report::{Part, PartKind, Report, Tone};
use crate::rows::WIFI;
use crate::versions::Release;
use hackbook_config::variants::{Extra, VariantId};
use hackbook_types::{DeviceKey, NetKind, Tri};
use hackbook_usb::start_list::Step;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Id {
    Picture,
    Sound,
    Internet,
    Usb,
    Sleep,
    Account,
    Start,
}

/// One row of the list, with the question that belongs to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    pub id: Id,
    pub icon: &'static str,
    pub title: &'static str,
    /// What it is like when it works.
    pub detail: &'static str,
    /// How to try it, for the page on the stick.
    #[serde(skip)]
    pub how: String,
    pub ask: Ask,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ask {
    pub title: &'static str,
    pub body: String,
    pub steps: Vec<Line>,
    /// "No Sound"
    pub no: &'static str,
}

/// What the person has said, for one PC and one macOS.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answers {
    /// Without an entry nobody has tried it yet, or it was changed since.
    pub works: BTreeMap<Id, bool>,
    /// Numbers of the sound settings that stayed silent.
    pub silent: Vec<u16>,
    /// The person has seen that the picture needs one more step in macOS, and has done it.
    pub patched: bool,
    /// OpenCore in the start list of this PC.
    pub listed: Option<Listed>,
    /// Seconds since 1970, of the last answer.
    pub at: u64,
}

impl Answers {
    /// `sound` is the number of the sound settings that macOS runs with now.
    pub fn tell(&mut self, id: Id, works: bool, sound: Option<u16>, now: u64) {
        self.works.insert(id, works);
        self.at = now;
        if let Some(number) = sound.filter(|_| id == Id::Sound) {
            self.silent.retain(|other| *other != number);
            if !works {
                self.silent.push(number);
            }
        }
    }

    /// Something was changed for it, so nobody knows any more.
    pub fn open_again(&mut self, id: Id) {
        self.works.remove(&id);
        // The files on the drive of macOS are the ones from before now.
        self.works.remove(&Id::Start);
    }
}

/// What a check depends on.
struct Facts {
    release: Release,
    /// Works in macOS, as far as we know.
    wifi: bool,
    /// Only with this app.
    heliport: bool,
    /// The sockets of the PC itself.
    sound: bool,
    /// The files that are on the stick have a program that sets up the graphics.
    driver: bool,
}

impl Facts {
    /// The name of the app was changed with macOS 13.
    fn settings(&self) -> &'static str {
        if self.release >= Release::Ventura { "System Settings" } else { "System Preferences" }
    }
}

const START: &str = "Start without the stick";

fn all(facts: &Facts) -> Vec<Check> {
    let settings = facts.settings();
    let step = |title: &str, detail: &str| line(title, detail, None);
    let picture = Check {
        id: Id::Picture,
        icon: "gpu",
        title: "Picture",
        detail: "The screen is sharp and videos are smooth.",
        how: if facts.driver {
            "Double-click the file Set up the graphics, beside this page. After the restart, play a video on the whole screen.".into()
        } else {
            "Play a video on the whole screen. It should be smooth.".into()
        },
        ask: Ask {
            title: "Is the picture sharp and smooth?",
            body: "Look at it in macOS.".into(),
            steps: vec![
                step("Read some small text", "It should be sharp, and the colours should look right."),
                step("Play a video on the whole screen", "It should run without jumps."),
                step("Move a window around", "It should follow the pointer at once."),
            ],
            no: "No, It Isn't",
        },
    };
    let sound = Check {
        id: Id::Sound,
        icon: "sound",
        title: "Sound",
        detail: if facts.sound { "You hear a song, and headphones work." } else { "You hear a song with a USB adapter or the screen." },
        how: format!("Open {settings}, then Sound. Choose an output and play a song."),
        ask: Ask {
            title: "Do you hear sound?",
            body: format!("In macOS, open {settings} and choose Sound."),
            steps: vec![
                step("Look under Output", if facts.sound { "Choose the speakers or the headphones that you use." } else { "Choose your USB sound adapter or your screen." }),
                step("Turn the volume up", "The slider is on the same page."),
                step("Play a song or a video", if facts.sound { "Try every socket that you use." } else { "Any one will do." }),
            ],
            no: "No Sound",
        },
    };
    let network = if facts.heliport {
        step("Open HeliPort and choose your network", "This free app works with your Intel Wi-Fi.")
    } else {
        step("Choose your network", "Click the Wi-Fi sign at the top right of the screen.")
    };
    let internet = if facts.wifi {
        Check {
            id: Id::Internet,
            icon: "wifi",
            title: "Wi-Fi and Bluetooth",
            detail: "You are online without a cable.",
            how: format!("{} and choose your network. Then connect your headphones or mouse.", if facts.heliport { "Open HeliPort" } else { "Click the Wi-Fi sign at the top right" }),
            ask: Ask {
                title: "Are you online without a cable?",
                body: "Take out the network cable first, if there is one.".into(),
                steps: vec![
                    network,
                    step("Open a web page", "It should load at once."),
                    step("Connect headphones or a mouse", &format!("In {settings}, choose Bluetooth.")),
                ],
                no: "No Wi-Fi",
            },
        }
    } else {
        Check {
            id: Id::Internet,
            icon: "cable",
            title: "Internet",
            detail: "Web pages open.",
            how: "Open a web page. Your Wi-Fi does not work in this macOS, so use the cable or a USB adapter.".into(),
            ask: Ask {
                title: "Do web pages open?",
                body: "Your Wi-Fi does not work in this macOS, so use the cable or a USB adapter.".into(),
                steps: vec![
                    step("Connect the network cable or the adapter", "macOS needs a few seconds to find it."),
                    step("Open a web page", "It should load at once."),
                ],
                no: "No Internet",
            },
        }
    };
    vec![
        picture,
        sound,
        internet,
        Check {
            id: Id::Usb,
            icon: "usb",
            title: "USB sockets",
            detail: "A stick appears in each of them.",
            how: "Plug a USB stick into every socket, one after the other.".into(),
            ask: Ask {
                title: "Does every USB socket work?",
                body: "Have a USB stick at hand, but not the one that macOS starts from.".into(),
                steps: vec![
                    step("Plug it into a socket", "It appears in the Finder, on the left."),
                    step("Eject it and try the next one", "Don't forget the ones at the front."),
                    step("Try your keyboard and mouse too", "They should work in every socket."),
                ],
                no: "One Doesn't",
            },
        },
        Check {
            id: Id::Sleep,
            icon: "moon",
            title: "Sleep",
            detail: "It sleeps, and it wakes up again.",
            how: "Choose Sleep in the Apple menu. Wait a minute, then press the power button.".into(),
            ask: Ask {
                title: "Does it sleep and wake up again?",
                body: "Save your work in macOS before you try this.".into(),
                steps: vec![
                    step("Choose Sleep in the Apple menu", "The screen turns dark, and the fans stop."),
                    step("Wait a minute", "It should not wake up by itself."),
                    step("Press the power button for a moment", "Everything is as you left it."),
                ],
                no: "No, It Doesn't",
            },
        },
        Check {
            id: Id::Account,
            icon: "account",
            title: "Apple Account",
            detail: "You are signed in, and messages arrive.",
            how: "Do this when the rest works. Sign in, then send a message to yourself.".into(),
            ask: Ask {
                title: "Can you sign in?",
                body: "Do this when the rest works.".into(),
                steps: vec![
                    step(&format!("Open {settings} and sign in"), "Use the Apple Account that you have already."),
                    step("Open Messages", "Send a message to yourself. It should arrive."),
                    step("Open the App Store", "Get any free app."),
                ],
                no: "No, I Can't",
            },
        },
        Check {
            id: Id::Start,
            icon: "drive",
            title: START,
            detail: "macOS starts from its own drive.",
            how: format!("Double-click the file {START}, beside this page."),
            ask: Ask {
                title: "Does macOS start without the stick?",
                body: "Do this last, when everything else works.".into(),
                steps: vec![
                    step("Open the stick in macOS", &format!("Double-click the file {START}, and type yes.")),
                    step("Shut down and take out the stick", "Keep it in a safe place."),
                    step("Turn on the PC", "If Windows or Linux starts instead, open Hackbook there and choose “No, It Doesn't”. It knows what helps."),
                ],
                no: "No, It Doesn't",
            },
        },
    ]
}

/// The list as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct View {
    pub release: Release,
    /// "Sequoia"
    pub name: &'static str,
    pub pc: String,
    pub checks: Vec<Row>,
    /// "2 of 7 work"
    pub works: String,
    /// "4 not tried yet"
    pub left: String,
    /// All of them work.
    pub done: bool,
    /// Under "Your PC is ready".
    pub ready: String,
    /// The graphics need something installed in macOS.
    pub graphics: Option<Graphics>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    #[serde(flatten)]
    pub check: Check,
    pub answer: Option<bool>,
}

const COUNT: [&str; 9] = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight"];

pub fn view(pc: String, release: Release, checks: Vec<Check>, answers: &Answers) -> View {
    let checks: Vec<Row> = checks.into_iter().map(|check| Row { answer: answers.works.get(&check.id).copied(), check }).collect();
    let count = |answer| checks.iter().filter(|row| row.answer == answer).count();
    let (works, fails, open) = (count(Some(true)), count(Some(false)), count(None));
    let left = match (fails, open) {
        (0, 0) => "Everything works".into(),
        (1, 0) => "One needs a look".into(),
        (_, 0) => format!("{fails} need a look"),
        _ => format!("{open} not tried yet"),
    };
    let done = works == checks.len();
    let start = if checks.iter().any(|row| row.check.id == Id::Start) { "macOS starts by itself, and" } else { "macOS runs, and" };
    let ready = format!("{start} all {} checks went well.", COUNT.get(works).copied().unwrap_or("the"));
    View { release, name: release.name(), pc, works: format!("{works} of {} work", checks.len()), left, done, ready, checks, graphics: None }
}

impl Pc {
    /// The questions for this PC with this macOS on this drive.
    pub fn checks(&self, release: Release, drive: &str) -> Vec<Check> {
        let works = |part: &Part| part.tone != Tone::Bad;
        let wifi = self.best_network(NetKind::WiFi, Some(release)).is_some();
        all(&Facts {
            release,
            wifi: wifi && works(&self.network(NetKind::WiFi, Some(release))),
            heliport: self.told(release, &WIFI).is_some_and(|told| told.detail.contains("HeliPort")),
            sound: self.sound_chip().is_some() && works(&self.sound(Some(release))),
            driver: self.graphics_driver(release, drive).is_some(),
        })
    }

    /// What the graphics need in macOS, if they need anything.
    pub(crate) fn graphics_driver(&self, release: Release, drive: &str) -> Option<Driver> {
        let drive: &DeviceKey = &self.profile().drives.iter().find(|d| d.key.as_str() == drive)?.key;
        let (plan, _) = self.plan(mac(release), drive).ok()?;
        Driver::of(&plan.needs, mac(release))
    }
}

pub fn sample_checks(report: &Report, release: Release) -> Vec<Check> {
    let row = |kind| report.parts.iter().find(|part| part.kind == kind);
    all(&Facts {
        release,
        wifi: row(PartKind::Wifi).is_some(),
        heliport: release >= Release::Sequoia,
        sound: release != Release::Tahoe,
        driver: false,
    })
}

/// What a button of [`Fix`] does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Act {
    /// Only this setting, right on the stick.
    Sound { number: u16 },
    /// New files with this try.
    Files { id: String },
    Ports,
    /// A new serial number, and new files with it.
    Serial,
    /// The start list of this PC. The words are for the question before it.
    StartList { step: Step, ask: Question },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Card {
    pub icon: &'static str,
    pub title: String,
    pub text: String,
    pub button: &'static str,
    pub act: Act,
}

/// One setting of the sound, in the order to try them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Tried {
    pub title: String,
    pub detail: &'static str,
    /// "silent", "now" or "later"
    pub state: &'static str,
}

/// What helps when something does not work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fix {
    pub id: Id,
    /// "Sound"
    pub name: &'static str,
    pub icon: &'static str,
    pub title: &'static str,
    pub text: String,
    /// The list beside it, only for the sound.
    pub tried: Vec<Tried>,
    /// "Realtek ALC897. Often one of them fits."
    pub about: String,
    /// The setting for the sound is on the stick, and nobody has said yet how it went.
    pub waiting: bool,
    /// The best one first.
    pub cards: Vec<Card>,
    pub steps: Vec<Line>,
    /// Only for the start without the stick.
    pub start: Option<Start>,
}

/// So many settings are visible at once.
const TRIED: usize = 5;

/// The checks that a try is for. The others are for a macOS that does not start.
fn is_for(id: Id, change: &str) -> bool {
    use VariantId as V;
    let Ok(change) = change.parse::<VariantId>() else { return false };
    matches!(
        (id, change),
        (Id::Picture, V::FastGraphicsMemory | V::SecondScreenA | V::SecondScreenB | V::NextPlatformId | V::HdmiSockets | V::GraphicsTiles)
            | (Id::Sound, V::Driver(Extra::SimpleHda) | V::HdmiSockets)
            | (Id::Internet, V::Driver(Extra::ForbiddenItlwm | Extra::SimpleBcm | Extra::AirPortRtw89 | Extra::Feixiao | Extra::OldAtheros))
            | (Id::Usb, V::FreshUsb | V::Driver(Extra::AmdUsb))
            | (Id::Sleep, V::StayAsleep)
    )
}

fn number(sound: u16) -> String {
    format!("Sound settings number {sound}")
}

/// The setting to try now, whether macOS has it already, and those around it. `now` is the one in the files.
fn sounds(all: &[u16], silent: &[u16], now: Option<u16>) -> (Option<u16>, bool, Vec<Tried>) {
    let tried = |number: &u16| silent.contains(number);
    let waiting = now.filter(|number| all.contains(number) && !tried(number));
    let next = waiting.or_else(|| all.iter().copied().find(|number| !tried(number)));
    let at = next.and_then(|next| all.iter().position(|number| *number == next)).unwrap_or(all.len());
    let from = at.saturating_sub(1).min(all.len().saturating_sub(TRIED));
    let shown = all.iter().skip(from).take(TRIED).map(|sound| {
        let (state, detail) = if tried(sound) { ("silent", "No sound") } else if Some(*sound) == next { ("now", if waiting.is_some() { "On the stick now" } else { "Try this one now" }) } else { ("later", "") };
        Tried { title: number(*sound), detail, state }
    });
    let shown = shown.collect();
    (next, waiting.is_some(), shown)
}

/// What only the caller knows about the PC.
pub struct Case<'a> {
    pub release: Release,
    /// The name of the sound chip.
    pub chip: Option<String>,
    /// The key for the list of drives.
    pub key: Option<&'static str>,
    /// Every number for the sound chip, the usual one first.
    pub sounds: &'a [u16],
    /// The one in the files.
    pub sound: Option<u16>,
    pub tries: &'a [Try],
    /// Which socket the screen has to be in.
    pub monitor: Vec<Line>,
    /// A check of the USB ports is possible.
    pub ports: bool,
    /// The system that runs now, if the start list of this PC can be changed from it.
    pub here: Option<&'a str>,
    pub windows: bool,
    /// Another system that is on this PC for sure.
    pub also: Option<&'static str>,
}

pub fn fix(check: &Check, answers: &Answers, case: &Case<'_>) -> Fix {
    let step = |title: &str, detail: String| line(title, detail, None);
    let key = case.key.map_or_else(|| "Tap the key for the list of drives".to_owned(), |key| format!("Tap {key}"));
    let from_the_stick = step("Start macOS from the stick", format!("{key} when the screen goes dark, and choose it."));
    let put = || step("Put the new files on the stick", "Hackbook leads you there after it has made them.".into());
    // Tahoe has no driver for the sound of a screen, so there this is only about the picture.
    let silent = |one: &Try| check.id == Id::Sound && case.release >= Release::Tahoe && one.id == VariantId::HdmiSockets.to_string();
    let mut cards: Vec<Card> = case.tries.iter().filter(|one| !one.used && is_for(check.id, &one.id) && !silent(one)).map(|one| Card {
        icon: check.icon,
        title: one.title.clone(),
        text: one.body.clone(),
        button: "Make New Files...",
        act: Act::Files { id: one.id.clone() },
    }).collect();
    let (mut tried, mut about, mut waiting, mut start) = (Vec::new(), String::new(), false, None);
    let (title, text, steps): (&'static str, String, Vec<Line>) = match check.id {
        Id::Picture => {
            let mut steps = case.monitor.clone();
            steps.push(step("Restart macOS once more", "The first starts after the installation are slower than the later ones.".into()));
            // An update would take the driver away again that the person has just installed.
            if !answers.patched {
                steps.push(step("Look for updates of this macOS", format!("Open {} and look for a small update with the same name.", if case.release >= Release::Ventura { "System Settings" } else { "System Preferences" })));
            }
            let text = if answers.patched { "An update of macOS takes the graphics driver away. If the picture is slow again, repeat the steps." } else { "macOS has a driver for your graphics, so it is often a small thing." };
            ("Let's get the picture right", text.into(), steps)
        }
        Id::Sound => {
            let next;
            (next, waiting, tried) = sounds(case.sounds, &answers.silent, case.sound);
            if !case.sounds.is_empty() {
                about = format!("{} Often one of them fits.", case.chip.as_ref().map(|chip| format!("{chip}.")).unwrap_or_default()).trim().to_owned();
            }
            if let Some(next) = next.filter(|_| waiting) {
                cards.clear();
                ("Listen in macOS", format!("Sound settings number {next} are on the stick. Start macOS from it and play a song."), vec![
                    from_the_stick,
                    step("Play a song", "Look under Output first, and turn the volume up.".into()),
                    step("Come back and say how it went", "If it is still silent, the next number is ready.".into()),
                ])
            } else if let Some(next) = next {
                cards.insert(0, Card {
                    icon: "sound",
                    title: number(next),
                    text: "Uses other settings for your sound chip. Only this changes, and the files from before are kept.".into(),
                    button: "Put on the Stick...",
                    act: Act::Sound { number: next },
                });
                let steps = vec![
                    step("Plug in the USB stick", "Hackbook puts the new files on it. That takes a few seconds.".into()),
                    from_the_stick,
                    step("Play a song, then come back", "If it is still silent, the next number is ready.".into()),
                ];
                ("Let's get the sound working", "Your sound chip is wired differently on every mainboard, so it needs the right settings.".into(), steps)
            } else {
                let text = if case.sounds.is_empty() { "Hackbook has no settings for the sound chip of this PC in this macOS." } else { "You have tried every setting that Hackbook knows for this sound chip." };
                ("There is another way to sound", text.into(), vec![
                    step("Use a USB sound adapter", "It works without any settings, and costs little.".into()),
                    step("Or use the screen", "Many screens have speakers or a headphone socket. Choose it under Output.".into()),
                ])
            }
        }
        Id::Internet if check.icon == "cable" => ("Let's get you online", "The cable needs no settings in macOS, so it is quick to check.".into(), vec![
            step("Plug the cable in firmly", "The socket of the PC should blink.".into()),
            step("Try another cable or adapter", "An adapter that is made for Mac works at once.".into()),
            step("Restart macOS", "Leave the cable plugged in.".into()),
        ]),
        Id::Internet => {
            let heliport = check.ask.steps.first().is_some_and(|first| first.title.contains("HeliPort"));
            let first = if heliport {
                step("Get HeliPort", "Connect a cable or an iPhone, open github.com/OpenIntelWireless/HeliPort and choose Releases. Move the app to Applications and open it.".into())
            } else {
                step("Look at the top right of the screen", "If the Wi-Fi sign is there, click it and turn Wi-Fi on.".into())
            };
            ("Let's get the Wi-Fi working", "Until it works, a cable or an iPhone brings macOS online. An Android phone needs an extra driver in macOS.".into(), vec![
                first,
                step("Turn the PC off, not only restart it", "Wait ten seconds, then turn it on again. Windows can leave Wi-Fi and Bluetooth in a state that macOS can't use.".into()),
                step("Start macOS from the stick", "If the Wi-Fi works then, open Start without the stick once more, so that the drive gets the same files.".into()),
            ])
        }
        Id::Usb => {
            if case.ports {
                cards.insert(0, Card {
                    icon: "usb",
                    title: "Check the USB sockets".into(),
                    text: "macOS has to know every socket of this PC. Plug a stick into each one here, or choose the ports yourself, and Hackbook makes files that fit.".into(),
                    button: "Check or Choose USB Ports...",
                    act: Act::Ports,
                });
            }
            ("Let's get every socket working", "Each mainboard has its sockets in another order, and macOS does not find them all by itself.".into(), vec![
                step("Look which socket it is", "At the back or at the front, and with a stick or only with the keyboard.".into()),
                put(),
                from_the_stick,
            ])
        }
        Id::Sleep => {
            if case.ports {
                cards.push(Card {
                    icon: "usb",
                    title: "Check the USB sockets".into(),
                    text: "A socket that macOS does not know is the usual reason for trouble with sleep.".into(),
                    button: "Check or Choose USB Ports...",
                    act: Act::Ports,
                });
            }
            ("Let's get the sleep right", "Many PCs need a little help here. Until then, turn the PC off instead.".into(), vec![
                step("Pull out what you don't need", "Then try it again. A single USB device can wake the whole PC.".into()),
                step("Look at the settings", "Turn off Wake for network access. It is under Energy or Battery.".into()),
                step("Restart macOS and try once more", "Close all apps first.".into()),
            ])
        }
        Id::Account => {
            cards.push(Card {
                icon: "account",
                title: "A new serial number".into(),
                text: "If somebody else uses the same number, Apple refuses it. You sign in again after that.".into(),
                button: "New Number...",
                act: Act::Serial,
            });
            ("Let's get you signed in", "Apple looks at the internet, the time and the serial number of a computer.".into(), vec![
                step("Look at the date and the time", "They have to be right. macOS sets them itself when it is online.".into()),
                step("Sign in on Apple's website first", "Open account.apple.com. If Apple asks you to confirm something, do that there.".into()),
                step("Wait an hour and try again", "After several tries, Apple says no for a while.".into()),
            ])
        }
        Id::Start => {
            let page = first::Case { listed: answers.listed.as_ref(), here: case.here, key: case.key, windows: case.windows, also: case.also }.page();
            (cards, start) = (page.cards, page.start);
            (page.title, page.text, page.steps)
        }
    };
    Fix { id: check.id, name: check.title, icon: check.icon, title, text, tried, about, waiting, cards, steps, start }
}

impl Pc {
    /// What helps. `advice` belongs to the finished files.
    pub fn fix(&self, release: Release, check: &Check, answers: &Answers, advice: &Advice, ports: bool, here: Option<&str>) -> Fix {
        fix(check, answers, &Case {
            release,
            chip: self.sound_chip().map(|chip| crate::words::short(&chip.name)).filter(|name| !name.is_empty()),
            key: self.list_key(),
            sounds: &advice.all_sounds(),
            sound: advice.sound(),
            tries: &advice.tries,
            monitor: self.monitor(release),
            ports,
            here,
            windows: self.windows() != Tri::No,
            also: self.other_system(),
        })
    }
}

/// For files whose advice nobody has any more.
pub fn no_advice() -> Advice {
    let bios = crate::advice::Bios { must: Vec::new(), check: Vec::new(), save: line("", "", None), open: String::new() };
    Advice { notes: Vec::new(), bios, next: Vec::new(), tries: Vec::new(), sounds: Vec::new() }
}

/// The numbers of the sample PC. They are real ones for its sound chip.
pub const SAMPLE_SOUNDS: [u16; 5] = [11, 12, 13, 21, 66];

pub fn sample_fix(report: &Report, release: Release, check: &Check, answers: &Answers, sound: u16) -> Fix {
    let chip = report.parts.iter().find(|part| part.kind == PartKind::Sound).map(|part| part.model.clone());
    fix(check, answers, &Case {
        release,
        chip,
        key: crate::guide::keys(&report.maker).map(|(_, key)| key),
        sounds: if release == Release::Tahoe { &[] } else { &SAMPLE_SOUNDS },
        sound: Some(sound),
        tries: &[],
        monitor: Vec::new(),
        ports: false,
        here: Some("Windows"),
        windows: true,
        also: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    fn one(id: Id, release: Release) -> Check {
        sample_checks(&sample::ready(), release).into_iter().find(|check| check.id == id).unwrap()
    }

    #[test]
    fn there_are_seven_questions_and_the_stick_comes_last() {
        for release in Release::PREFERRED {
            let checks = sample_checks(&sample::ready(), release);
            assert_eq!(checks.len(), 7);
            assert_eq!((checks[0].id, checks[6].id), (Id::Picture, Id::Start));
            for check in &checks {
                assert!((2..=3).contains(&check.ask.steps.len()) && check.ask.title.ends_with('?') && check.how.ends_with('.'), "{check:?}");
            }
        }
    }

    #[test]
    fn the_words_fit_the_macos() {
        assert!(one(Id::Sound, Release::Sequoia).ask.body.contains("System Settings"));
        assert!(one(Id::Sound, Release::Monterey).ask.body.contains("System Preferences"));
        assert!(one(Id::Internet, Release::Sequoia).how.contains("HeliPort") && !one(Id::Internet, Release::Sonoma).how.contains("HeliPort"));
        assert!(one(Id::Sound, Release::Tahoe).detail.contains("USB adapter"));
    }

    #[test]
    fn the_list_counts_what_works_and_what_is_left() {
        let look = |answers: &[(Id, bool)]| {
            let mut told = Answers::default();
            answers.iter().for_each(|(id, works)| told.tell(*id, *works, None, 1));
            let view = view("Home PC".into(), Release::Sequoia, sample_checks(&sample::ready(), Release::Sequoia), &told);
            (view.works, view.left, view.done)
        };
        let all = [Id::Picture, Id::Sound, Id::Internet, Id::Usb, Id::Sleep, Id::Account, Id::Start];
        assert_eq!(look(&[]), ("0 of 7 work".into(), "7 not tried yet".into(), false));
        assert_eq!(look(&[(Id::Picture, true), (Id::Sound, false), (Id::Internet, true)]), ("2 of 7 work".into(), "4 not tried yet".into(), false));
        assert_eq!(look(&all.map(|id| (id, id != Id::Sleep))), ("6 of 7 work".into(), "One needs a look".into(), false));
        assert_eq!(look(&all.map(|id| (id, true))), ("7 of 7 work".into(), "Everything works".into(), true));
    }

    #[test]
    fn the_sound_goes_from_one_number_to_the_next() {
        let check = one(Id::Sound, Release::Sequoia);
        let mut answers = Answers::default();
        let look = |answers: &Answers, sound| sample_fix(&sample::ready(), Release::Sequoia, &check, answers, sound);
        let next = |fix: &Fix| fix.cards.first().map(|card| card.act.clone());
        let states = |fix: &Fix| fix.tried.iter().map(|one| one.state).collect::<Vec<_>>();
        answers.tell(Id::Sound, false, Some(11), 1);
        let first = look(&answers, 11);
        assert_eq!((next(&first), states(&first)), (Some(Act::Sound { number: 12 }), vec!["silent", "now", "later", "later", "later"]));
        assert_eq!(first.about, "Realtek ALC897. Often one of them fits.");
        // 12 is on the stick now, and it stays silent too.
        answers.open_again(Id::Sound);
        let on_stick = look(&answers, 12);
        assert!(on_stick.waiting && on_stick.cards.is_empty() && on_stick.tried[1].detail == "On the stick now" && on_stick.text.contains("number 12"), "{on_stick:?}");
        answers.tell(Id::Sound, false, Some(12), 2);
        assert_eq!(next(&look(&answers, 12)), Some(Act::Sound { number: 13 }));
        // One that was silent counts as working once somebody says so.
        answers.tell(Id::Sound, true, Some(12), 3);
        assert_eq!(answers.silent, [11]);
        // Nothing is left.
        answers.silent = SAMPLE_SOUNDS.to_vec();
        let last = look(&answers, 66);
        assert!(last.cards.is_empty() && last.steps[0].title.contains("USB sound adapter") && states(&last) == ["silent"; 5], "{last:?}");
    }

    #[test]
    fn every_check_has_something_that_helps() {
        for release in Release::PREFERRED {
            for check in sample_checks(&sample::ready(), release) {
                let fix = sample_fix(&sample::ready(), release, &check, &Answers::default(), 11);
                assert!(!fix.steps.is_empty() && fix.title.len() < 40, "{fix:?}");
            }
        }
    }

    #[test]
    fn a_try_belongs_to_one_check_or_none() {
        let checks = [Id::Picture, Id::Sound, Id::Internet, Id::Usb, Id::Sleep, Id::Account, Id::Start];
        let count = |change: &str| checks.iter().filter(|id| is_for(**id, change)).count();
        for change in ["driver:SimpleHDA", "driver:ForbiddenItlwm", "stayAsleep", "freshUsb", "fastGraphicsMemory", "driver:GenericUSBXHCI", "graphicsTiles"] {
            assert_eq!(count(change), 1, "{change}");
        }
        // The kind of a socket decides on the picture and on the sound.
        assert!(is_for(Id::Picture, "hdmiSockets") && is_for(Id::Sound, "hdmiSockets") && count("hdmiSockets") == 2);
        for change in ["otherMemorySettings", "soundLayout:7", "pciAddresses", "nonsense"] {
            assert_eq!(count(change), 0, "{change}");
        }
    }

    /// The sound of a screen comes only through a socket that macOS takes for HDMI.
    #[test]
    fn no_sound_from_a_screen_has_its_own_change() {
        let tries = ["hdmiSockets", "graphicsTiles"].map(|id| Try {
            id: id.into(), title: id.into(), body: String::new(), purpose: String::new(), symptom: String::new(), symptom_text: String::new(), used: false,
        });
        let cards = |id, release| {
            let case = Case { release, chip: None, key: None, sounds: &[], sound: None, tries: &tries, monitor: Vec::new(), ports: false, here: None, windows: false, also: None };
            fix(&one(id, release), &Answers::default(), &case).cards.into_iter().map(|card| card.title).collect::<Vec<_>>()
        };
        assert_eq!(cards(Id::Sound, Release::Sequoia), ["hdmiSockets"]);
        assert!(cards(Id::Sound, Release::Tahoe).is_empty());
        assert_eq!(cards(Id::Picture, Release::Tahoe), ["hdmiSockets", "graphicsTiles"]);
    }

    /// An older Hackbook has saved less, and a newer one may save more.
    #[test]
    fn saved_answers_can_miss_a_part() {
        let answers: Answers = serde_json::from_str(r#"{"works":{"sound":false},"other":1}"#).unwrap();
        assert_eq!((answers.works.get(&Id::Sound), answers.silent.len(), answers.at), (Some(&false), 0, 0));
    }
}
