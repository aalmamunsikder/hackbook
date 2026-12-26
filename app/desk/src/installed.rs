//! "Your Hackintosh": the page Overview while macOS runs. [`hackbook_host::mac`] looks, the person answers what nobody can
//! see from the inside, and [`overview`] puts both together. [`Home`] keeps the answers and asks macOS.
//!
//! What macOS does not say is never called broken. It is a question then.

mod files;
mod repairs;
mod startup;
mod updates;

pub use files::{Backups, Change, Kept, Opened, Stick, Try};
pub use repairs::{Card, Do, Problem, Repair, Tile};
pub use startup::{set, startup, Look, Set, Startup};
pub use updates::{Item, Ready, Updates};

use hackbook_core::after::Id;
use hackbook_core::versions::Release;
use hackbook_build::{Host, RealHost};
use hackbook_core::make::{Failure, FailureKind};
use hackbook_host::mac::{self, Programs, Rest, Seen};
use hackbook_host::Folders;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

/// The area while macOS runs. Everywhere else there is none.
pub struct Home {
    file: PathBuf,
    temporary: PathBuf,
    /// Copies of the startup files.
    backups: PathBuf,
    programs: Box<dyn Programs + Send + Sync>,
    /// The last look, so that an answer of the person needs no new one.
    seen: Mutex<Option<Seen>>,
    /// Partitions that were opened with the password and have no startup files. Nobody has to type it twice for them.
    empty: Mutex<Vec<String>>,
    /// The music that plays now.
    #[cfg(unix)]
    playing: Mutex<Option<std::process::Child>>,
}

/// Test builds can read the answers of macOS from a file: `{"sw_vers -productVersion": "15.8.4"}`.
/// It is read anew each time, because a test changes it.
struct Written(PathBuf);

impl Programs for Written {
    fn ask(&self, program: &str, arguments: &[&str]) -> Option<Vec<u8>> {
        let name = format!("{} {}", program.rsplit('/').next()?, arguments.join(" "));
        let answers: BTreeMap<String, String> = serde_json::from_slice(&fs::read(&self.0).ok()?).ok()?;
        // After the password a partition is open, and other answers count: "open diskutil list -plist".
        let open = self.0.with_extension("open");
        let answer = Some(()).filter(|()| open.exists()).and_then(|()| answers.get(&format!("open {name}"))).or_else(|| answers.get(&name))?;
        if name.starts_with("osascript ") {
            fs::write(open, "").ok()?;
        }
        Some(answer.clone().into_bytes())
    }
}

fn programs() -> Option<Box<dyn Programs + Send + Sync>> {
    if cfg!(debug_assertions) {
        if let Some(file) = std::env::var_os("HACKBOOK_MAC") {
            return Some(Box::new(Written(file.into())));
        }
    }
    #[cfg(target_os = "macos")]
    return Some(Box::new(mac::ThisMac));
    #[cfg(not(target_os = "macos"))]
    None
}

fn failed(title: &str, body: &str) -> Failure {
    Failure::new(FailureKind::Other, title, body)
}

impl Home {
    /// `None` if macOS does not run here.
    pub fn open() -> Option<Home> {
        let programs = programs()?;
        let folders = Folders::of_this_user().ok()?;
        Some(Home {
            file: folders.builds.parent()?.join("installed.json"),
            temporary: folders.temporary,
            backups: folders.backups,
            programs,
            seen: Mutex::default(),
            empty: Mutex::default(),
            #[cfg(unix)]
            playing: Mutex::default(),
        })
    }

    /// Nothing is lost if the file is broken: the questions are asked again.
    fn known(&self) -> Known {
        fs::read(&self.file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn keep(&self, known: &Known) -> std::io::Result<()> {
        let new = self.file.with_extension("new");
        fs::write(&new, serde_json::to_vec(known)?)?;
        fs::rename(new, &self.file)
    }

    /// What macOS said the last time.
    fn last(&self) -> Seen {
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner).clone();
        seen.unwrap_or_else(|| {
            self.look();
            self.seen.lock().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_default()
        })
    }

    /// Takes a few seconds.
    pub fn look(&self) -> Overview {
        self.empty.lock().unwrap_or_else(PoisonError::into_inner).clear();
        let seen = mac::look(self.programs.as_ref());
        let mut known = self.known();
        known.saw(&seen);
        known.woke_up(&seen);
        // Without the file the page is right all the same. Only the next one knows less.
        let _ = self.keep(&known);
        let view = overview(&seen, &known, RealHost.now());
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(seen);
        view
    }

    /// The person has answered.
    pub fn tell(&self, id: Id, works: bool) -> Result<Overview, Failure> {
        let mut known = self.known();
        known.tell(id, works, RealHost.now());
        self.keep(&known).map_err(|_| failed("This could not be saved", "Check that your drive has free space, and try again."))?;
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_default();
        Ok(overview(&seen, &known, RealHost.now()))
    }

    /// The person has seen the first page.
    pub fn greeted(&self) {
        self.change_known(|known| known.greeted = true);
    }

    /// Where the sound goes: `Headphones`. The music starts from the beginning if it plays already.
    pub fn play(&self) -> Result<Option<String>, Failure> {
        self.quiet();
        #[cfg(target_os = "macos")]
        {
            let no = |_| failed("The music could not be played", "Play any song instead, and tell Hackbook if you hear it.");
            let file = self.temporary.join("music.wav");
            fs::write(&file, crate::tune::wav()).map_err(no)?;
            let child = std::process::Command::new("/usr/bin/afplay").arg(&file).spawn().map_err(no)?;
            *self.playing.lock().unwrap_or_else(PoisonError::into_inner) = Some(child);
        }
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(seen.as_ref().and_then(|seen| seen.sound.as_ref()?.output.clone()))
    }

    /// The question was answered or closed.
    pub fn quiet(&self) {
        #[cfg(unix)]
        if let Some(mut child) = self.playing.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_file(self.temporary.join("music.wav"));
    }
}

/// What Hackbook keeps between two looks. No serial number and no name of a person.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    /// What the person said, and when, in seconds since 1970.
    pub told: BTreeMap<Id, Told>,
    /// The macOS of the last look.
    pub macos: Option<String>,
    /// The version before the last update, and whether the graphics had a driver there.
    pub before: Option<Before>,
    pub driver: bool,
    /// The first page was closed.
    pub greeted: bool,
    /// The files that Hackbook opened last, and when their newest copy was made.
    pub opened: Option<Opened>,
    pub copied: Option<u64>,
    /// The last starts of macOS, oldest first.
    pub boots: Vec<Boot>,
    /// The last start from a USB stick.
    pub rescue: Option<Rescue>,
    /// Changes of a repair that nobody has judged yet, oldest first.
    pub tries: BTreeMap<Problem, Vec<Try>>,
}

/// One start of macOS.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Boot {
    pub at: u64,
    /// The name of the partition with the startup files.
    pub place: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rescue {
    pub drive: String,
    pub at: u64,
}

const BOOTS: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub works: bool,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    pub macos: String,
    pub driver: bool,
}

impl Known {
    pub fn tell(&mut self, id: Id, works: bool, now: u64) {
        self.told.insert(id, Told { works, at: now });
    }

    /// Remembers this start of macOS, once.
    pub fn woke_up(&mut self, seen: &Seen) {
        let Some(at) = seen.booted else { return };
        if let Some(drive) = seen.started.as_ref().filter(|drive| drive.usb) {
            self.rescue = Some(Rescue { drive: drive.name.clone(), at });
        }
        // A clock that is set right moves the start by a few seconds.
        if self.boots.iter().any(|boot| boot.at.abs_diff(at) < 90) {
            return;
        }
        self.boots.push(Boot { at, place: seen.place.clone() });
        let extra = self.boots.len().saturating_sub(BOOTS);
        self.boots.drain(..extra);
    }

    /// Remembers this look. After an update of macOS the sound has to be heard again only if something else changed too, but
    /// a driver for the graphics that is gone now belongs to the update.
    pub fn saw(&mut self, seen: &Seen) {
        let driver = has_driver(seen);
        if let Some(now) = &seen.macos {
            if let Some(last) = self.macos.take().filter(|last| last != now) {
                self.before = Some(Before { macos: last, driver: self.driver });
            }
            self.macos = Some(now.clone());
        }
        // Without an answer about the graphics the last one stays.
        if !seen.graphics.is_empty() {
            self.driver = driver;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Good,
    Bad,
    /// Nobody knows yet.
    Open,
}

/// The button of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Act {
    /// "Play a Sound"
    Play,
    /// "Look...", to the page with what helps.
    Look,
    /// "Bring Back..."
    Driver,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub id: Id,
    pub icon: &'static str,
    pub title: &'static str,
    pub detail: String,
    pub state: State,
    pub act: Option<Act>,
    /// The person has said so, and can say something else.
    pub told: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    /// `macOS Sequoia 15.8.4`
    pub macos: String,
    /// For the picture of the version, with its name.
    pub release: Option<Release>,
    pub name: Option<&'static str>,
    pub laptop: bool,
    /// `Core i5-10400, Radeon RX 6600`
    pub specs: String,
    /// "Started by", "Started from" and "Graphics", as far as they are known.
    pub facts: Vec<(&'static str, String)>,
    /// `One thing needs a look`
    pub title: String,
    pub text: String,
    pub rows: Vec<Row>,
    /// `4 of 7 work`
    pub works: String,
    /// The bottom bar after an update of macOS.
    pub news: Option<String>,
    /// Hackbook is new here, so it says first what it wants to do.
    pub first: bool,
}

fn has_driver(seen: &Seen) -> bool {
    seen.graphics.iter().any(|card| card.driver)
}

/// `Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz` is `Core i5-10400`.
fn short_cpu(name: &str) -> String {
    let name = name.replace("(R)", " ").replace("(TM)", " ");
    let name = name.split(" @ ").next().unwrap_or_default();
    let drop = ["Intel", "AMD", "CPU", "Processor"];
    name.split_whitespace().filter(|word| !drop.contains(word) && !word.ends_with("-Core")).collect::<Vec<_>>().join(" ")
}

fn short_card(name: &str) -> String {
    ["AMD ", "NVIDIA ", "Intel "].iter().find_map(|maker| name.strip_prefix(maker)).unwrap_or(name).to_owned()
}

/// 10.13 to 10.15 have their second number in the name, all others only the first.
pub fn release_of(version: &str) -> Option<Release> {
    let mut parts = version.split('.');
    let (major, minor) = (parts.next()?, parts.next().unwrap_or("0"));
    Some(match (major, minor) {
        ("10", "13") => Release::HighSierra,
        ("10", "14") => Release::Mojave,
        ("10", "15") => Release::Catalina,
        ("11", _) => Release::BigSur,
        ("12", _) => Release::Monterey,
        ("13", _) => Release::Ventura,
        ("14", _) => Release::Sonoma,
        ("15", _) => Release::Sequoia,
        ("26", _) => Release::Tahoe,
        _ => return None,
    })
}

const DAY: u64 = 86_400;
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Days since 1970 to year, month and day.
fn date(days: u64) -> (u64, usize, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let of_era = shifted % 146_097;
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let (year, month) = (year + era * 400, if month < 10 { month + 3 } else { month - 9 });
    (if month <= 2 { year + 1 } else { year }, month as usize, day)
}

/// "today", or "on 20 December"
fn day_words(at: u64, now: u64) -> String {
    if now / DAY == at / DAY {
        return "today".into();
    }
    let (_, month, day) = date(at / DAY);
    format!("on {day} {}", MONTHS[month - 1])
}

/// The log has the day of the person, and `now` counts for Greenwich. So one day more or less is still last night.
fn night_words(rest: &Rest, now: u64) -> String {
    let near = (0..=2).any(|back| {
        let (year, month, day) = date((now / DAY + 1).saturating_sub(back));
        rest.day == format!("{year}-{month:02}-{day:02}")
    });
    if near {
        return "last night".into();
    }
    let mut parts = rest.day.split('-').skip(1).filter_map(|part| part.parse::<usize>().ok());
    match (parts.next().and_then(|month| MONTHS.get(month.wrapping_sub(1))), parts.next()) {
        (Some(month), Some(day)) => format!("on {day} {month}"),
        _ => "the last time".into(),
    }
}

/// How often it woke up although nobody was there.
pub fn woke_alone(rest: &Rest) -> usize {
    rest.moments.iter().filter(|moment| moment.alone).count()
}

fn times(count: usize) -> String {
    match count {
        1 => "once".into(),
        2 => "twice".into(),
        3 => "three times".into(),
        4 => "four times".into(),
        5 => "five times".into(),
        _ => format!("{count} times"),
    }
}

/// An hour. After less than that nobody knows how the night will be.
const NIGHT: u32 = 60;

type Finding = (String, State, Option<Act>);

fn picture(seen: &Seen, known: &Known) -> Finding {
    if seen.graphics.is_empty() {
        return ("macOS did not say anything about it.".into(), State::Open, None);
    }
    if has_driver(seen) {
        return ("The graphics driver is running.".into(), State::Good, None);
    }
    let updated = known.before.as_ref().is_some_and(|before| before.driver);
    if updated {
        ("The update took the graphics driver away.".into(), State::Bad, Some(Act::Driver))
    } else {
        ("The graphics driver is missing.".into(), State::Bad, Some(Act::Look))
    }
}

fn sound(seen: &Seen, known: &Known, now: u64) -> Finding {
    let told = known.told.get(&Id::Sound);
    let Some(sound) = &seen.sound else { return ("macOS did not say anything about it.".into(), State::Open, Some(Act::Play)) };
    match told {
        Some(Told { works: true, at }) if sound.own || sound.output.is_some() => (format!("You heard it {}.", day_words(*at, now)), State::Good, None),
        Some(Told { works: false, .. }) => ("You did not hear it.".into(), State::Bad, Some(Act::Look)),
        _ if sound.own => ("The driver is running. Do you hear it?".into(), State::Open, Some(Act::Play)),
        _ => match &sound.output {
            Some(output) => (format!("It goes to {output}. Do you hear it?"), State::Open, Some(Act::Play)),
            None => ("macOS found no sockets for sound.".into(), State::Bad, Some(Act::Look)),
        },
    }
}

fn internet(seen: &Seen) -> Finding {
    let look = Some(Act::Look);
    let (text, state, act) = match (seen.wifi, seen.bluetooth) {
        (Some(true), Some(true)) => ("Both are on.", State::Good, None),
        (Some(true), Some(false)) => ("Wi-Fi is on, Bluetooth is turned off.", State::Open, None),
        (Some(true), None) => ("Wi-Fi is on. macOS sees no Bluetooth.", State::Open, look),
        (Some(false), _) => ("Wi-Fi is turned off.", State::Open, None),
        // An Intel card with HeliPort looks like a cable, and a PC without Wi-Fi is not broken.
        (None, _) => ("macOS sees no Wi-Fi of its own.", State::Open, look),
    };
    (text.into(), state, act)
}

fn usb(seen: &Seen) -> Finding {
    match seen.usb {
        Some(usb) if usb.too_many => ("There are more than macOS can use.".into(), State::Bad, Some(Act::Look)),
        Some(_) => ("macOS leaves none of them out.".into(), State::Good, None),
        None => ("macOS did not say anything about them.".into(), State::Open, None),
    }
}

fn sleep(seen: &Seen, now: u64) -> Finding {
    let Some(rest) = &seen.rest else { return ("It has not slept in the last days.".into(), State::Open, None) };
    match woke_alone(rest) {
        0 if rest.long >= NIGHT => (format!("It slept well {}.", night_words(rest, now)), State::Good, None),
        0 => ("It slept and woke up again.".into(), State::Good, None),
        count => (format!("It woke up by itself {} {}.", times(count), night_words(rest, now)), State::Bad, Some(Act::Look)),
    }
}

fn account(known: &Known, now: u64) -> Finding {
    match known.told.get(&Id::Account) {
        Some(Told { works: true, at }) => (format!("You said {} that messages arrive.", day_words(*at, now)), State::Good, None),
        Some(Told { works: false, .. }) => ("You can't sign in yet.".into(), State::Bad, Some(Act::Look)),
        None => ("Only you can see if messages arrive.".into(), State::Open, None),
    }
}

fn start(seen: &Seen, known: &Known) -> Finding {
    match (&seen.started, known.told.get(&Id::Start)) {
        (Some(drive), _) if drive.usb => (format!("This time it started from {}.", drive.name), State::Open, Some(Act::Look)),
        (Some(drive), _) => (format!("macOS started from {}.", drive.name), State::Good, None),
        (None, Some(Told { works: true, .. })) => ("You said that it does.".into(), State::Good, None),
        (None, Some(Told { works: false, .. })) => ("It still needs the stick.".into(), State::Bad, Some(Act::Look)),
        (None, None) => ("Take the stick out and restart to try it.".into(), State::Open, None),
    }
}

/// Everything that the page shows.
pub fn overview(seen: &Seen, known: &Known, now: u64) -> Overview {
    let row = |id, icon, title, (detail, state, act): Finding| Row { id, icon, title, detail, state, act, told: known.told.contains_key(&id) };
    let rows = vec![
        row(Id::Picture, "gpu", "Picture", picture(seen, known)),
        row(Id::Sound, "sound", "Sound", sound(seen, known, now)),
        row(Id::Internet, "wifi", "Wi-Fi and Bluetooth", internet(seen)),
        row(Id::Usb, "usb", "USB sockets", usb(seen)),
        row(Id::Sleep, "moon", "Sleep", sleep(seen, now)),
        row(Id::Account, "account", "Apple Account", account(known, now)),
        row(Id::Start, "drive", "Start without the stick", start(seen, known)),
    ];
    let count = |state| rows.iter().filter(|row| row.state == state).count();
    let (good, bad, open) = (count(State::Good), count(State::Bad), count(State::Open));
    let gone = rows[0].act == Some(Act::Driver);
    let (title, text) = match (bad, open) {
        _ if gone => ("The picture needs its driver again".to_owned(), "This happens after every update of macOS. It takes about ten minutes."),
        (0, 0) => ("Everything works".into(), "Hackbook checked this PC by itself, and you did the rest."),
        (0, _) => ("It looks good so far".into(), "Hackbook checked this PC by itself. It asks only about what it can't see."),
        (1, _) => ("One thing needs a look".into(), "Hackbook checked this PC by itself. It asks only about what it can't see."),
        (more, _) => (format!("{more} things need a look"), "Hackbook checked this PC by itself. It asks only about what it can't see."),
    };
    let release = seen.macos.as_deref().and_then(release_of);
    let macos = match (&seen.macos, release) {
        (Some(version), Some(release)) => format!("macOS {} {version}", release.name()),
        (Some(version), None) => format!("macOS {version}"),
        _ => "macOS".into(),
    };
    let cards = seen.graphics.iter().find(|card| card.driver).or(seen.graphics.first());
    let specs = [seen.cpu.as_deref().map(short_cpu), cards.map(|card| short_card(&card.name))];
    let facts = [
        ("Started by", seen.opencore.as_ref().map(|version| format!("OpenCore {version}"))),
        ("Started from", seen.started.as_ref().map(|drive| drive.name.clone())),
        ("Graphics", cards.map(|card| match &card.vram {
            Some(vram) => format!("{} ({vram})", card.name),
            None => card.name.clone(),
        })),
        ("AppleVTD", seen.vtd.map(|v| format!("Active ({} DRHD)", v.drhd_units))),
        ("Thunderbolt / USB4", seen.thunderbolt.as_ref().map(|tb| format!("Active ({})", tb.driver))),
        ("NVMe TRIM", seen.nvme_trim.map(|on| if on { "Enabled".into() } else { "Disabled".into() })),
        ("Thermals", seen.thermal_limit.map(|pct| if pct >= 100 { "100% (No throttling)".into() } else { format!("{pct}% (Throttled)") })),
    ];
    Overview {
        macos,
        release,
        name: release.map(Release::name),
        laptop: seen.is_laptop(),
        specs: specs.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", "),
        facts: facts.into_iter().filter_map(|(name, value)| Some((name, value?))).collect(),
        title,
        text: text.into(),
        works: format!("{good} of {} work", rows.len()),
        rows,
        news: known.before.as_ref().filter(|_| gone).map(|before| format!("macOS was updated from {}.", before.macos)),
        first: !known.greeted && known.copied.is_none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hackbook_host::mac::{Cause, Drive, Graphics, Moment, Sound, Usb};

    pub(super) const NOW: u64 = 1_798_113_600; // 2026-12-24 12:00

    pub(super) fn healthy() -> Seen {
        let woke = |at: &str, cause, alone| Moment { at: at.into(), woke: Some(cause), alone };
        Seen {
            macos: Some("15.8.4".into()),
            opencore: Some("1.0.7".into()),
            cpu: Some("Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz".into()),
            model: Some("iMac20,1".into()),
            graphics: vec![Graphics { name: "AMD Radeon RX 6600".into(), driver: true, vram: None }],
            sound: Some(Sound { own: true, output: Some("Headphones".into()) }),
            wifi: Some(true),
            bluetooth: Some(true),
            usb: Some(Usb { ports: 11, too_many: false }),
            rest: Some(Rest {
                day: "2026-12-23".into(),
                moments: vec![Moment { at: "23:10".into(), woke: None, alone: false }, woke("07:30", Cause::PowerButton, false)],
                asleep: 500,
                long: 500,
            }),
            home: Some(Drive { name: "WD Blue SN570".into(), usb: false }),
            started: Some(Drive { name: "WD Blue SN570".into(), usb: false }),
            place: Some("69A8AF57".into()),
            booted: Some(NOW - 3600),
            patched: false,
            vtd: None,
            thermal_limit: None,
            nvme_trim: None,
            thunderbolt: None,
        }
    }

    fn states(view: &Overview) -> Vec<State> {
        view.rows.iter().map(|row| row.state).collect()
    }

    fn row(view: &Overview, id: Id) -> &Row {
        view.rows.iter().find(|row| row.id == id).unwrap()
    }

    #[test]
    fn it_asks_only_about_what_nobody_can_see() {
        use State::*;
        let mut known = Known::default();
        let view = overview(&healthy(), &known, NOW);
        assert_eq!(states(&view), [Good, Open, Good, Good, Good, Open, Good]);
        assert_eq!((view.works.as_str(), view.title.as_str(), view.macos.as_str()), ("5 of 7 work", "It looks good so far", "macOS Sequoia 15.8.4"));
        assert_eq!((view.specs.as_str(), view.laptop), ("Core i5-10400, Radeon RX 6600", false));
        assert_eq!(view.facts[0], ("Started by", "OpenCore 1.0.7".into()));
        assert_eq!(row(&view, Id::Sleep).detail, "It slept well last night.");
        known.tell(Id::Sound, true, NOW - 4 * DAY);
        known.tell(Id::Account, true, NOW);
        let view = overview(&healthy(), &known, NOW);
        assert_eq!((view.works.as_str(), view.title.as_str()), ("7 of 7 work", "Everything works"));
        assert_eq!(row(&view, Id::Sound).detail, "You heard it on 20 December.");
        assert_eq!(row(&view, Id::Account).detail, "You said today that messages arrive.");
    }

    /// macOS that says nothing is not a broken macOS.
    #[test]
    fn unknown_is_never_broken() {
        let view = overview(&Seen::default(), &Known::default(), NOW);
        assert_eq!(states(&view), [State::Open; 7]);
        assert_eq!((view.macos.as_str(), view.specs.as_str(), view.facts.len()), ("macOS", "", 0));
    }

    #[test]
    fn a_restless_night() {
        let mut seen = healthy();
        let rest = seen.rest.as_mut().unwrap();
        let wake = |at: &str| Moment { at: at.into(), woke: Some(Cause::Usb), alone: true };
        rest.moments.splice(1..1, [wake("01:42"), wake("03:15"), wake("05:20")]);
        let view = overview(&seen, &Known::default(), NOW);
        let sleep = row(&view, Id::Sleep);
        assert_eq!((sleep.detail.as_str(), sleep.state, sleep.act), ("It woke up by itself three times last night.", State::Bad, Some(Act::Look)));
        assert_eq!(view.title, "One thing needs a look");
        seen.rest.as_mut().unwrap().day = "2026-12-05".into();
        assert_eq!(row(&overview(&seen, &Known::default(), NOW), Id::Sleep).detail, "It woke up by itself three times on 5 December.");
    }

    #[test]
    fn an_update_of_macos_takes_the_driver_away() {
        let mut known = Known::default();
        let mut seen = healthy();
        known.saw(&seen);
        seen.macos = Some("15.8.5".into());
        seen.graphics[0].driver = false;
        known.saw(&seen);
        // A second look at the same macOS changes nothing.
        known.saw(&seen);
        let view = overview(&seen, &known, NOW);
        assert_eq!((view.title.as_str(), view.rows[0].act), ("The picture needs its driver again", Some(Act::Driver)));
        assert_eq!(view.news.as_deref(), Some("macOS was updated from 15.8.4."));
        // It is back.
        seen.graphics[0].driver = true;
        known.saw(&seen);
        let view = overview(&seen, &known, NOW);
        assert_eq!((view.rows[0].state, view.news), (State::Good, None));
        // It was never there: that is no fault of an update.
        let mut known = Known::default();
        seen.graphics[0].driver = false;
        known.saw(&seen);
        assert_eq!(overview(&seen, &known, NOW).rows[0].act, Some(Act::Look));
    }

    #[test]
    fn from_the_stick_and_without_wifi() {
        let mut seen = healthy();
        seen.started = Some(Drive { name: "SanDisk Ultra".into(), usb: true });
        seen.wifi = None;
        seen.usb = Some(Usb { ports: 26, too_many: true });
        let view = overview(&seen, &Known::default(), NOW);
        assert_eq!(row(&view, Id::Start).detail, "This time it started from SanDisk Ultra.");
        assert_eq!((row(&view, Id::Internet).state, row(&view, Id::Usb).state), (State::Open, State::Bad));
    }

    #[test]
    fn names_versions_and_days() {
        assert_eq!(short_cpu("AMD Ryzen 5 5600X 6-Core Processor"), "Ryzen 5 5600X");
        assert_eq!(release_of("10.15.8"), Some(Release::Catalina));
        assert_eq!(release_of("26.7.5"), Some(Release::Tahoe));
        assert_eq!((release_of("27.3.1"), release_of("10.12")), (None, None));
        assert_eq!((date(0), date(NOW / DAY), date(11_016)), ((1970, 1, 1), (2026, 12, 24), (2000, 2, 29)));
    }

    #[test]
    fn every_start_counts_once() {
        let mut known = Known::default();
        let mut seen = healthy();
        known.woke_up(&seen);
        // The clock was set right in between.
        seen.booted = seen.booted.map(|at| at + 20);
        known.woke_up(&seen);
        assert_eq!((known.boots.len(), &known.rescue), (1, &None));
        seen.started = Some(Drive { name: "SanDisk Ultra".into(), usb: true });
        for start in 1..100 {
            seen.booted = Some(NOW + start * 3600);
            known.woke_up(&seen);
        }
        assert_eq!((known.boots.len(), known.boots[BOOTS - 1].at), (BOOTS, NOW + 99 * 3600));
        assert_eq!(known.rescue.unwrap().drive, "SanDisk Ultra");
    }

    /// An older Hackbook has saved less.
    #[test]
    fn saved_answers_can_miss_a_part() {
        assert_eq!(serde_json::from_str::<Known>("{}").unwrap(), Known::default());
        let mut known = Known::default();
        known.tell(Id::Sound, false, 5);
        assert_eq!(serde_json::from_str::<Known>(&serde_json::to_string(&known).unwrap()).unwrap(), known);
    }
}
