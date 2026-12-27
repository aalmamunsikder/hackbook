//! How the computer slept, from the log that macOS keeps by itself (`pmset -g log`).
//!
//! ```text
//! 2026-12-20 23:10:12 +0100 Sleep     Entering Sleep state due to 'Software Sleep pid=140':... Using AC
//! 2026-12-21 01:42:07 +0100 DarkWake  DarkWake from Normal Sleep [CDN] : due to RTC/...
//! 2026-12-21 07:30:44 +0100 Wake      Wake from Normal Sleep [CDNVA] : due to PWRB/UserActivity Assertion
//! ```
//!
//! The words come from `powerd`: `logASLMessageSleep`, `logASLMessageWake` and `logASLMessagePMStart` in
//! pmconfigd/PrivateLib.c of Apple's PowerManagement. It writes "Wake from Hibernate" or "Wake from Standby" only after
//! a waking that worked, and nothing at the moment when the PC saves its memory and turns itself off. So of a night that
//! went wrong only two things are known: when the sleep began, and when macOS started anew.

/// One stretch of sleep, from the first moment to the last wake.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rest {
    /// The day when it began: `2026-12-20`
    pub day: String,
    /// When it began, in seconds since 1970.
    pub since: u64,
    /// The first one is always the beginning of the sleep.
    pub moments: Vec<Moment>,
    /// Minutes asleep, and minutes from the beginning to the end.
    pub asleep: u32,
    pub long: u32,
}

/// A sleep without a waking: macOS wrote down that it went to sleep, and the next thing is a new start. Often it did not
/// wake up. But somebody can also have turned it off, or the battery was empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missed {
    /// The day when the sleep began: `2026-12-20`
    pub day: String,
    /// `23:10` and `07:30`, on the clock of the person.
    pub slept: String,
    pub started: String,
    /// When it began, in seconds since 1970.
    pub since: u64,
    /// Minutes between the two.
    pub long: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moment {
    /// `23:10`, on the clock of the person.
    pub at: String,
    /// `None` when it went to sleep.
    pub woke: Option<Cause>,
    /// It went back to sleep soon, so nobody was there.
    pub alone: bool,
}

/// What woke it. macOS names the part of the mainboard, not the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cause {
    PowerButton,
    Lid,
    Usb,
    /// A key or the mouse, without a word about where it is connected.
    Input,
    Bluetooth,
    Network,
    Clock,
    Unknown,
}

/// Awake for longer than this means that somebody was there.
const SOON: i64 = 30 * 60;
/// Somebody closes the lid for a moment. That says nothing about the night.
const SHORT: i64 = 60 * 60;

struct Line {
    seconds: i64,
    day: String,
    at: String,
    woke: Option<Cause>,
}

/// The last long sleep that ended, or the last one if none was long. And the last one that did not end, if macOS has
/// started since then.
pub(super) fn nights(log: &str) -> (Option<Rest>, Option<Missed>) {
    let mut rests: Vec<Vec<Line>> = Vec::new();
    let mut missed = None;
    let mut dark = false;
    let mut started = false;
    for event in log.lines().filter_map(event) {
        let line = match event {
            Event::Line(line) => line,
            Event::Dark => {
                dark = true;
                continue;
            }
            // One that has not ended is no sleep: the PC was turned off, or it did not come back.
            Event::Start(start) => {
                if let Some(slept) = rests.last_mut().and_then(|rest| rest.pop_if(|last| last.woke.is_none())) {
                    missed = Some(Missed { day: slept.day, slept: slept.at, started: start.at, since: since(slept.seconds), long: minutes(start.seconds - slept.seconds) });
                }
                (dark, started) = (false, true);
                continue;
            }
        };
        let was_dark = std::mem::take(&mut dark);
        let anew = std::mem::take(&mut started);
        match (rests.last_mut(), line.woke) {
            // It was awake for a moment with a dark screen, and sleeps on.
            (Some(rest), None) if was_dark && rest.last().is_some_and(|last| last.woke.is_none()) => {}
            // Asleep again soon after it woke up: the same night. Twice asleep without a wake: the PC was off in between.
            (Some(rest), None) if !anew && rest.last().is_some_and(|last| last.woke.is_some() && line.seconds - last.seconds < SOON) => rest.push(line),
            (_, None) => rests.push(vec![line]),
            (Some(rest), Some(_)) if rest.last().is_some_and(|last| last.woke.is_none()) => rest.push(line),
            // The second line about the same wake.
            (_, Some(_)) => {}
        }
    }
    for rest in &mut rests {
        rest.pop_if(|last| last.woke.is_none());
    }
    (last_of(rests), missed)
}

fn minutes(seconds: i64) -> u32 {
    u32::try_from(seconds.max(0) / 60).unwrap_or(0)
}

fn since(seconds: i64) -> u64 {
    u64::try_from(seconds).unwrap_or(0)
}

fn last_of(mut rests: Vec<Vec<Line>>) -> Option<Rest> {
    rests.retain(|rest| rest.len() > 1);
    let long = |rest: &&Vec<Line>| rest.last().zip(rest.first()).is_some_and(|(end, start)| end.seconds - start.seconds >= SHORT);
    let rest = rests.iter().rev().find(long).or(rests.last())?;
    let (start, end) = (rest.first()?, rest.last()?);
    let asleep = rest.windows(2).filter(|two| two[0].woke.is_none()).map(|two| two[1].seconds - two[0].seconds).sum();
    let count = rest.len();
    let moments = rest.iter().enumerate().map(|(i, line)| Moment {
        at: line.at.clone(),
        woke: line.woke,
        alone: i + 1 < count && line.woke.is_some_and(|cause| !matches!(cause, Cause::PowerButton | Cause::Lid)),
    }).collect();
    Some(Rest { day: start.day.clone(), since: since(start.seconds), moments, asleep: minutes(asleep), long: minutes(end.seconds - start.seconds) })
}

enum Event {
    Line(Line),
    /// macOS also wakes without turning on the screen, to look for mail. That is right.
    Dark,
    /// macOS has started, and `powerd` with it.
    Start(Line),
}

fn event(line: &str) -> Option<Event> {
    let mut words = line.splitn(4, ' ');
    let (day, time, zone, rest) = (words.next()?, words.next()?, words.next()?, words.next()?);
    let (kind, text) = rest.trim_start().split_once(char::is_whitespace)?;
    let line = |woke| Some(Line { seconds: seconds(day, time, zone)?, day: day.to_owned(), at: time.get(..5)?.to_owned(), woke });
    let woke = match kind {
        "Sleep" if text.contains("Entering Sleep") => None,
        // `Wake Requests` comes right after it went to sleep, and only says what will wake it later.
        "Wake" if !text.trim_start().starts_with("Requests") => Some(cause(text)),
        "DarkWake" => return Some(Event::Dark),
        "Start" if text.contains("powerd process is started") => return line(None).map(Event::Start),
        _ => return None,
    };
    line(woke).map(Event::Line)
}

fn cause(text: &str) -> Cause {
    let text = text.to_ascii_lowercase();
    let Some((_, why)) = text.split_once("due to") else { return Cause::Unknown };
    // The names of the devices in the tables of mainboards.
    let has = |names: &[&str]| names.iter().any(|name| why.contains(name));
    if has(&["pwrb", "pbtn", "slpb", "power button", "pwrbtn"]) {
        Cause::PowerButton
    } else if has(&["lid"]) {
        Cause::Lid
    } else if has(&["bluetooth", "btlan"]) {
        Cause::Bluetooth
    } else if has(&["xhc", "ehc", "ohc", "uhc", "usb", "xdci"]) {
        Cause::Usb
    } else if has(&["glan", "gige", "igbe", "arpt", "wlan", "network"]) {
        Cause::Network
    } else if has(&["rtc", "alarm", "maintenance", "sleepservice"]) {
        Cause::Clock
    } else if has(&["hid activity", "useractivity", "user activity"]) {
        Cause::Input
    } else {
        Cause::Unknown
    }
}

/// Seconds since 1970. The zone changes twice a year, and that may be at night.
fn seconds(day: &str, time: &str, zone: &str) -> Option<i64> {
    let numbers = |text: &str, mark: char| -> Option<[i64; 3]> {
        let mut parts = text.split(mark).map(|part| part.parse::<i64>().ok());
        let all = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(all)
    };
    let ([year, month, date], [hour, minute, second]) = (numbers(day, '-')?, numbers(time, ':')?);
    let right = (1970..3000).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&date) && hour < 24 && minute < 60 && second < 61;
    let (sign, digits) = (zone.get(..1)?, zone.get(1..5).filter(|_| zone.len() == 5)?.parse::<i64>().ok()?);
    let ahead = (digits / 100 * 60 + digits % 100) * 60 * if sign == "-" { -1 } else { 1 };
    // The days of a year that begins in March, so that the 29th of February is the last one.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + date - 1 - 719_468;
    right.then_some(days * 86_400 + hour * 3600 + minute * 60 + second - ahead)
}
