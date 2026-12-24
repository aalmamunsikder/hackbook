//! Why a start stopped, in words for somebody who has never seen a log. The words of
//! `hackbook-startlog` are for people who know the names of the settings, and for agents.

use super::{Change, Done, Files, Setting, Tried, Work, REPAIR};
use crate::logs::Starts;
use hackbook_efi::{ChangeLine, Finding, Level, StartLogs};
use hackbook_startlog::{Cause, Stage, Sure};
use serde::Serialize;
use std::cmp::Ordering;

/// The drive and the key that its texts name.
pub(super) struct About<'a> {
    pub name: &'a str,
    pub key: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub title: String,
    pub detail: String,
}

fn step(title: impl Into<String>, detail: impl Into<String>) -> Step {
    Step { title: title.into(), detail: detail.into() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// One reason, often with a repair.
    Reason,
    /// Nothing certain, but changes that help often.
    Tries,
    /// No start is on the drive.
    NotStarted,
}

/// The button that repairs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Repair {
    pub title: String,
    pub text: String,
    /// Something is downloaded.
    pub get: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Try {
    pub id: &'static str,
    pub title: &'static str,
    pub text: String,
}

/// The time in the name of a log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Time {
    /// 2026-12-23T14:32:05
    pub at: String,
    /// The clock of this PC runs in world time. The window turns it into the time of the person.
    pub world: bool,
}

/// How far the start came: a list of six stages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Way {
    pub stages: [&'static str; 6],
    /// So many were passed.
    pub reached: usize,
    /// The words at the next one. Nothing if the log does not say where it stopped.
    pub here: Option<&'static str>,
}

/// The page "Why it stopped".
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Why {
    pub kind: Kind,
    pub drive: String,
    pub way: Way,
    pub time: Option<Time>,
    pub sure: Option<Sure>,
    pub title: String,
    pub text: String,
    /// The last start next to the one before the change.
    pub compared: Option<&'static str>,
    pub repair: Option<Repair>,
    pub tries: Vec<Try>,
    pub steps: Vec<Step>,
    /// There is something to read.
    pub log: bool,
    /// Only a new installer drive helps.
    pub make_again: bool,
    /// And it needs new startup files first.
    pub new_files: bool,
    /// The log can't show if the last try helped, so the window asks before the next one.
    pub ask: bool,
    /// The last try did not help, so the next one takes its place.
    #[serde(skip)]
    pub in_vain: bool,
    /// The person can read how to start from the drive.
    pub restart: Option<String>,
    pub status: &'static str,
}

const STAGES: [&str; 6] = ["OpenCore", "Its settings", "Start menu", "Choosing macOS", "Loading macOS", "macOS itself"];

fn way(stage: Option<Stage>, crashed: bool) -> Way {
    let reached = match stage {
        // A crash report without its log: macOS itself has run.
        None if crashed => Some(5),
        None => return Way { stages: STAGES, reached: 0, here: Some("It never started") },
        Some(Stage::Unknown) => None,
        Some(Stage::OpenCore) => Some(1),
        Some(Stage::Settings) => Some(2),
        Some(Stage::Menu) => Some(3),
        Some(Stage::Chosen | Stage::AppleStarter) => Some(4),
        Some(Stage::Kernel | Stage::HandedOver) => Some(5),
    };
    Way { stages: STAGES, reached: reached.unwrap_or(0), here: reached.map(|_| "It stopped here") }
}

fn key_step(about: &About<'_>) -> Step {
    let name = about.name;
    match about.key {
        Some(key) => step(format!("Tap {key} when the screen goes dark"), format!("Choose {name} in the list.")),
        None => step("Open the list of drives", format!("Tap F8, F9, F11, F12 or Esc when the screen goes dark. Choose {name}.")),
    }
}

fn restart(about: &About<'_>) -> String {
    let key = match about.key {
        Some(key) => format!("Tap {key} again and again as soon as the screen goes dark, until a list of drives appears. If nothing happens, restart and try Esc, F8, F9, F11 or F12."),
        None => "Tap Esc, F8, F9, F11 or F12 again and again as soon as the screen goes dark, until a list of drives appears. Which key it is depends on the maker of the PC.".into(),
    };
    format!("Save your work and leave the drive plugged in. Then restart this PC. {key} Choose {}. It may have UEFI in front of its name.", about.name)
}

/// A file that is not on the drive, by the line that says so: "OC: Driver HfsPlus.efi at 1 cannot be found!"
fn missing_file<'a>(cause: &'a Cause, finding: Option<&'a Finding>) -> Option<&'a str> {
    let line = || cause.lines.first()?.text.strip_prefix("OC: Driver ")?.split(' ').next();
    finding.and_then(|finding| finding.get.first().map(String::as_str)).or_else(line)
}

/// Title and text of a reason. Those that are missing here are plain enough already.
fn plain(cause: &Cause, finding: Option<&Finding>) -> (String, String) {
    let file = missing_file(cause, finding);
    let (title, text) = match cause.id {
        "settingsDamaged" => ("OpenCore can't read its settings", "The file with the settings is missing or damaged, so OpenCore stops at once."),
        "vault" => ("OpenCore waits for a seal", "Its settings ask for files with a seal, and these have none that fits. OpenCore then stops at once."),
        "secureBootModel" => ("Apple's secure start is set wrongly", "Two settings don't go together, so OpenCore stops. Without Apple's secure start, that can't happen."),
        "secureBoot" => ("Apple's secure start refuses this macOS", "It does not accept the signatures on the drive. macOS starts without it too."),
        "runtime" => ("Parts of OpenCore don't belong together", "Two of its files come from different versions. Make the installer drive again, and all of them fit."),
        "driverMissing" => {
            let file = file.unwrap_or("a file");
            let text = if file.to_lowercase().contains("hfsplus") {
                format!("OpenCore needs {file} to see the macOS installer. Without it, the installer is not in the start menu.")
            } else {
                format!("The settings of OpenCore name {file}, but it is not on the drive.")
            };
            return ("A file is missing on the drive".into(), text);
        }
        "driverBroken" => ("A part of OpenCore does not start", "The file is damaged, or the BIOS does not accept it. The log has its name."),
        "kextMissing" => ("A driver is missing on the drive", "The settings name a driver for macOS that is not there. macOS can't start like that."),
        "kextRefused" => ("The drivers don't fit together", "OpenCore could not give them to macOS. Often one of them comes before another that it needs."),
        "otherSettings" => ("The settings are for another OpenCore", "OpenCore does not know some of its settings, or misses some."),
        "installerDamaged" => ("The macOS installer is damaged", "Apple's signature on it does not fit. Make the installer drive again: Hackbook then checks every file of it."),
        "nothingToStart" => ("OpenCore found nothing to start", "It saw neither the installer nor macOS on any drive."),
        "noRoom" => ("There is no room in the memory for macOS", "Turn Above 4G Decoding on and CSM off in the BIOS. If that does not help, install the newest BIOS from the maker."),
        "noRoomApple" => ("There is no room in the memory for macOS", "Turn Above 4G Decoding on and CSM off in the BIOS first. If that does not help, try these changes."),
        "noSlide" => ("The memory is too divided for macOS", "OpenCore finds no free place that is large enough. Turn Above 4G Decoding on in the BIOS first. If that does not help, try these changes."),
        "wrongCore" => ("A setting does not fit this macOS", "It asks for a kind of macOS core that this version does not have."),
        "coreNotRead" => ("OpenCore could not prepare macOS", "It could not read the core of macOS. If this happens again, make the installer drive once more."),
        "handOver" => ("The BIOS did not let go of the PC", "Its memory was still changing when macOS wanted to take over. One setting helps with that."),
        "wrongMac" => ("This macOS does not run on the chosen Mac model", "Make the files again with Hackbook on this PC. It then chooses a model that fits."),
        "crashMemory" => ("The memory settings don't fit this PC", "macOS took over and crashed at once, because its memory was not as it expected. These changes help then."),
        "crashKexts" => ("The list of drivers confuses macOS", "A driver is there twice, or one comes before another that it needs."),
        "crashCores" => ("macOS can't count the cores of the processor", "This happens with an older BIOS. One setting helps with that."),
        "crashClock" => ("The graphics run at a speed that macOS does not accept", "One start option for Intel graphics helps with that."),
        "crashPowerIntel" => ("macOS and the BIOS both control the processor", "One setting stops macOS from doing that."),
        "clocks" => ("The processor's clocks don't seem to agree", "The BIOS has changed one of them. macOS then waits for ever, right after it takes over. One more driver helps with that."),
        "crashMce" => ("macOS counts more than one processor", "It needs one more driver on this PC. The log has the details for an AI agent."),
        "crashNetwork" => ("The driver for the network cable crashed", "macOS has problems with this network adapter. Turn it off in the BIOS to see if macOS goes further."),
        "crashTable" => ("macOS crashed while it read the hardware tables", "They describe the parts of this PC. The log has the details for an AI agent."),
        "crashSealed" => ("macOS did not find the chip of a Mac", "The driver VirtualSMC stands in for it, and it is missing or does not run."),
        "crash" => ("macOS has crashed", "Its reason is not in Hackbook's list. The log has it in macOS's own words."),
        "table" => ("A hardware table was not used", "OpenCore could not use one of the tables that describe this PC."),
        "corePatch" => ("A change to macOS did not work", "OpenCore could not make one of the changes that this processor needs."),
        "drive" => ("The drive with macOS could not be opened", "OpenCore did not accept the driver on it."),
        "crashDriver" => ("A driver that was added has crashed", "It was running when macOS stopped. The log has its name, and an AI agent can switch it off for one start."),
        _ => (cause.title.as_str(), cause.text.as_str()),
    };
    (title.into(), text.into())
}

/// Ends of the texts above that only make sense with a button below them.
const PROMISES: [&str; 7] = [" One more driver helps with that.", " These changes help then.", " If that does not help, try these changes.", " One setting helps with that.", " One start option for Intel graphics helps with that.", " One setting stops macOS from doing that.", " Without Apple's secure start, that can't happen."];

fn without_promise(text: &str) -> String {
    match PROMISES.iter().find_map(|end| text.strip_suffix(end)) {
        Some(rest) => format!("{rest} Hackbook has no other change that helps with this. The log can tell an AI agent more."),
        None => text.to_owned(),
    }
}

/// The reasons that [`settings`] knows.
pub(super) const BY_SETTING: [&str; 7] = ["secureBootModel", "secureBoot", "wrongCore", "handOver", "crashCores", "crashClock", "crashPowerIntel"];

pub(super) const CLOCK_DRIVER: &str = "CpuTscSync.kext";

/// A driver that solves a reason, if the files don't have it yet.
fn driver(id: &str) -> Option<(Repair, Work)> {
    if id != "clocks" {
        return None;
    }
    let text = "Hackbook downloads it from the maker and puts it on the installer drive. The macOS installer stays as it is.";
    Some((Repair { title: "Add the driver".into(), text: text.into(), get: true }, Work::Get(vec![CLOCK_DRIVER.into()])))
}

/// Settings that solve a reason, where the reason names them.
pub(super) fn settings(id: &str, amd: bool) -> Option<Vec<Setting>> {
    Some(match id {
        "secureBootModel" | "secureBoot" => vec![Setting::Text("Misc/Security/SecureBootModel", "Disabled")],
        "wrongCore" => vec![Setting::Text("Kernel/Scheme/KernelArch", "Auto")],
        "handOver" => vec![Setting::Switch("Booter/Quirks/ForceExitBootServices", true)],
        "crashCores" => vec![Setting::Switch("Booter/Quirks/AvoidRuntimeDefrag", true)],
        "crashClock" => vec![Setting::Option { word: "-igfxcdc", value: Some("") }],
        "crashPowerIntel" if amd => vec![Setting::Switch("Kernel/Emulate/DummyPowerManagement", true)],
        "crashPowerIntel" => vec![Setting::Switch("Kernel/Quirks/AppleCpuPmCfgLock", true)],
        _ => return None,
    })
}

const ON_THE_DRIVE: &str = "Hackbook changes it in the startup files on the drive. The rest stays as it is.";

fn repair_finding(finding: &Finding) -> Option<(Repair, Work)> {
    if !finding.get.is_empty() {
        let (title, them) = if finding.get.len() == 1 { ("Add the missing file", "it") } else { ("Add the missing files", "them") };
        let text = format!("Hackbook downloads {them} from the maker and puts {them} on the installer drive. The macOS installer stays as it is.");
        return Some((Repair { title: title.into(), text, get: true }, Work::Get(finding.get.clone())));
    }
    finding.fix?;
    let title = match finding.id.split(':').next().unwrap_or_default() {
        "vault" => "Turn the seal off",
        "order" => "Put the drivers in the right order",
        "double" => "Take the second one out",
        "scan" => "Let OpenCore look at every drive",
        "keys" => "Put the settings right",
        "missing" => "Go on without it",
        "smc" => "Take one of them out",
        _ => "Change the setting",
    };
    Some((Repair { title: title.into(), text: ON_THE_DRIVE.into(), get: false }, Work::Fix(finding.id.clone())))
}

fn repair_logs() -> (Repair, Work) {
    let text = "OpenCore then writes down every step of the next start. Hackbook downloads the files for that and puts them on the drive.";
    (Repair { title: "Turn the full log on".into(), text: text.into(), get: true }, Work::Logs)
}

fn tries(cause: &Cause, files: &Files, tried: Option<&Tried>) -> Vec<Try> {
    // The usual one comes first, except where the plan for a PC says something else.
    let mut wanted = files.tries.clone();
    wanted.retain(|id| cause.tries.contains(id) && !tried.is_some_and(|tried| tried.all.iter().any(|old| old == id)));
    let untouched = tried.is_none_or(|tried| tried.all.is_empty());
    wanted.into_iter().enumerate().map(|(index, id)| {
        let (title, text) = match id {
            "otherMemorySettings" => ("Other settings for the memory", "Some PCs start only with it."),
            "flipVirtualMap" => ("One more setting for the memory", "Changes a single setting."),
            "fewerMemoryChanges" => ("Fewer changes to the memory", "For some PCs with a Threadripper processor."),
            _ => ("Another place for the parts in memory", "Only if the BIOS has no Above 4G Decoding."),
        };
        let text = match (index, untouched) {
            // This one depends on the BIOS, not on the order.
            _ if id == "pciAddresses" => text.to_owned(),
            (0, true) => format!("Try this first. {text}"),
            (0, false) => format!("Try this next. {text}"),
            _ => text.to_owned(),
        };
        Try { id, title, text }
    }).collect()
}

/// The reason to show. Things that did no harm are only shown if there is nothing else.
fn main_cause(starts: &Starts) -> Option<&Cause> {
    let causes = &starts.diagnosis.causes;
    let known = causes.iter().find(|cause| cause.sure != Sure::Possible);
    let harmless = |cause: &&Cause| !matches!(cause.id, "noPictures" | "table" | "corePatch" | "coreNotRead");
    let stopped = causes.iter().find(|cause| matches!(cause.id, "stopsAtOnce" | "crash"));
    // Before Apple's starter runs, a small mistake says nothing about the stop.
    known.or(stopped).or_else(|| causes.iter().find(harmless))
}

/// No reason is in the log, so only the place where it ends helps.
fn by_stage(stage: Stage, name: &str) -> (String, String) {
    let (title, text) = match stage {
        Stage::Unknown => ("The log is too short to tell", "It has only mistakes in it, not the steps of the start.".into()),
        Stage::OpenCore => ("OpenCore stopped before its settings", format!("It began, but did not get further. Make the files on {name} again if this happens twice.")),
        Stage::Settings => ("The start menu did not appear", "Often the file that OpenCore loaded last holds it up. Its name is in the last lines of the log.".into()),
        Stage::Menu => ("Nothing was chosen in the start menu", "The menu was there, but macOS was not started from it. If Install macOS was not in it, press the space bar once. If the keyboard did not work, plug it into another USB socket.".into()),
        Stage::Chosen => ("macOS did not begin to load", "It was chosen in the start menu, but nothing came after that. The installer on the drive may be damaged.".into()),
        Stage::AppleStarter | Stage::Kernel | Stage::HandedOver => ("macOS stopped at the beginning", "The log ends there.".into()),
    };
    (title.into(), text)
}

const NOTHING_CHANGED: &str = "Nothing is changed until you say so.";

pub(super) fn explain(starts: &Starts, files: &Files, tried: Option<&Tried>, about: &About<'_>) -> (Why, Option<Work>) {
    let stage = starts.diagnosis.stage;
    let explained = starts.log.as_ref().or(starts.crash.as_ref());
    let time = explained.map(|name| Time { at: name.time.replace(' ', "T"), world: crate::logs::clock_is_world_time() });
    let mut why = Why {
        kind: Kind::Reason,
        drive: about.name.to_owned(),
        way: way(stage, starts.crash.is_some()),
        time,
        sure: None,
        title: String::new(),
        text: String::new(),
        compared: None,
        repair: None,
        tries: Vec::new(),
        steps: Vec::new(),
        log: starts.log.is_some() || starts.crash.is_some(),
        make_again: false,
        new_files: false,
        ask: false,
        in_vain: false,
        restart: None,
        status: NOTHING_CHANGED,
    };
    let logs_on = matches!(files.logs, Some(StartLogs::Full | StartLogs::Unknown));

    if let Some(tried) = tried {
        if explained.map_or(logs_on, |name| tried.seen.contains(&name.file)) {
            why.kind = Kind::NotStarted;
            why.way = Way { stages: STAGES, reached: 0, here: Some("No new start yet") };
            why.title = "There is no new start on the drive".into();
            why.text = format!("{} is changed, but OpenCore has not run from it since then. If you have tried it, the PC went past the drive.", about.name);
            not_started(&mut why, files, about);
            return (why, None);
        }
        let known = |stage: Option<Stage>| stage.filter(|stage| *stage != Stage::Unknown);
        let a_try = tried.change != REPAIR;
        if let (Some(now), Some(before)) = (known(stage), known(tried.stage)) {
            why.ask = a_try && now == before && now == Stage::HandedOver;
            why.in_vain = a_try && !why.ask && now <= before;
            why.compared = Some(match (now.cmp(&before), a_try) {
                (Ordering::Greater, _) => "It came further than before your last change. So the change helped.",
                (Ordering::Less, _) => EARLIER,
                (_, true) if why.ask => "The log ends where macOS takes over, as before. Only the screen shows if macOS came further.",
                (_, true) => SAME,
                (_, false) => "The log ends at the same place as before the repair.",
            });
        }
    }

    if let Some((id, when)) = &files.earlier {
        why.sure = Some(Sure::Certain);
        why.way = way(Some(Stage::OpenCore), false);
        why.title = "OpenCore can't read its settings".into();
        why.text = "The file with the settings is missing or damaged, so OpenCore stops at once.".into();
        let repair = Repair { title: "Go back to the files from before".into(), text: format!("Hackbook kept them on this PC {when}, before it changed something."), get: false };
        why.repair = Some(repair);
        return (why, Some(Work::Earlier { id: id.clone(), when: when.clone() }));
    }

    // A mistake in the files that always stops the start is the likely reason, if the log names none.
    let stops = files.findings.iter().find(|finding| finding.level == Level::Stop).filter(|_| stage.is_none_or(|stage| stage < Stage::HandedOver));
    let cause = main_cause(starts);
    let known = cause.filter(|cause| cause.sure != Sure::Possible);
    let mut work = None;
    if let Some(cause) = known {
        work = reason(&mut why, cause, files, tried);
    } else if let Some(finding) = stops {
        (why.sure, why.title, why.text) = (Some(Sure::Likely), finding.title.clone(), finding.text.clone());
        work = offer(&mut why, files, repair_finding(finding));
    } else if let (None, None) = (stage, &starts.crash) {
        if !files.open {
            why.title = "The startup files can't be read".into();
            why.text = format!("Something in the folder EFI on {} is missing or damaged. Make the installer drive again.", about.name);
            why.make_again = true;
        } else if logs_on {
            why.kind = Kind::NotStarted;
            why.title = "The PC did not start from the drive".into();
            why.text = "OpenCore writes a log at every start, and there is none. So the PC probably went past the drive.".into();
            not_started(&mut why, files, about);
        } else {
            why.way.here = Some("No log");
            why.title = "Nobody can see what happened yet".into();
            why.text = format!("The full log is off in the files on {}, so OpenCore wrote nothing down.", about.name);
            work = offer(&mut why, files, Some(repair_logs()));
        }
    } else if stage == Some(Stage::Unknown) {
        (why.title, why.text) = by_stage(Stage::Unknown, about.name);
        work = offer(&mut why, files, (!logs_on).then(repair_logs));
    } else if let Some(cause) = cause {
        why.sure = Some(Sure::Possible);
        if cause.id == "stopsAtOnce" {
            why.kind = Kind::Tries;
            why.tries = if files.can_change { tries(cause, files, tried) } else { Vec::new() };
            why.title = "macOS stopped at the beginning".into();
            why.text = if why.tries.is_empty() {
                "The log ends there. Hackbook has no other change that helps with this. A photo of the screen can show more.".into()
            } else {
                "The log ends there. Most often the memory settings don't fit this PC's BIOS. These changes help then.".into()
            };
        } else {
            work = reason(&mut why, cause, files, tried);
        }
    } else if let Some(stage) = stage {
        why.sure = Some(Sure::Possible);
        (why.title, why.text) = by_stage(stage, about.name);
    }
    if !why.tries.is_empty() && why.in_vain {
        why.compared = Some(if why.compared == Some(EARLIER) { "It stopped earlier than before. The next change takes the place of the last one." } else { "It stopped at the same place as before. So the last change did not help, and the next one takes its place." });
    }
    // Only another try can take the place of the last one.
    why.ask &= !why.tries.is_empty();
    (why, work)
}

const SAME: &str = "It stopped at the same place as before your last change.";
const EARLIER: &str = "It stopped earlier than before your last change.";

fn offer(why: &mut Why, files: &Files, found: Option<(Repair, Work)>) -> Option<Work> {
    let (repair, work) = found.filter(|_| files.can_change).unzip();
    why.repair = repair;
    work
}

fn reason(why: &mut Why, cause: &Cause, files: &Files, tried: Option<&Tried>) -> Option<Work> {
    let finding = cause.fixes.iter().find_map(|name| files.finding(name));
    (why.title, why.text) = plain(cause, finding);
    why.sure = Some(cause.sure);
    why.make_again = matches!(cause.id, "runtime" | "installerDamaged" | "wrongMac");
    why.new_files = cause.id == "wrongMac";
    let by_setting = || settings(cause.id, files.amd).filter(|_| !files.settled.contains(&cause.id)).map(|all| (Repair { title: "Change the setting".into(), text: ON_THE_DRIVE.into(), get: false }, Work::Set(all)));
    let work = offer(why, files, finding.and_then(repair_finding).or_else(by_setting).or_else(|| driver(cause.id).filter(|_| !files.has_clock_driver && !files.amd)));
    // There is no version from before, or it would have been offered already.
    why.make_again |= cause.id == "settingsDamaged" && work.is_none();
    // One thing at a time: the repair first.
    if work.is_none() && files.can_change {
        why.tries = tries(cause, files, tried);
        if !why.tries.is_empty() {
            why.kind = Kind::Tries;
        }
    }
    if work.is_none() && why.tries.is_empty() && !why.make_again {
        why.text = without_promise(&why.text);
    }
    work
}

fn not_started(why: &mut Why, files: &Files, about: &About<'_>) {
    let first = match about.key {
        Some(key) => format!("Tap {key} when the screen goes dark. Choose {} with UEFI in front of it.", about.name),
        None => format!("Tap F8, F9, F11, F12 or Esc when the screen goes dark. Choose {} with UEFI in front of it.", about.name),
    };
    why.steps = vec![
        step("Choose the drive yourself", first),
        step("Turn Secure Boot off", "It is in the BIOS, often under Boot or Security."),
        step("Turn CSM off", "It is also called Legacy mode. Many newer PCs don't have it."),
    ];
    why.restart = Some(restart(about));
    if files.in_order() {
        why.status = "The files on the drive are in order.";
    }
}

/// "Off → On", or only what is new.
pub(super) fn change(line: ChangeLine) -> Change {
    let ChangeLine { title, before, after, .. } = line;
    let detail = match (before.is_empty(), after.is_empty()) {
        (false, false) => format!("{before} \u{2192} {after}"),
        (_, true) => "Removed".into(),
        _ => after,
    };
    Change { title, detail }
}

/// After an update of OpenCore on a stick, or on the drive that macOS starts from.
/// `copies`: the program that copies the files to the drive is on the stick. Only Hackbook puts it there.
pub(super) fn try_update(about: &About<'_>, stick: bool, copies: bool) -> (Vec<Step>, String) {
    if stick {
        let key = match about.key {
            Some(key) => format!("Tap {key} when the screen goes dark, and choose {}.", about.name),
            None => format!("Tap F8, F9, F11, F12 or Esc when the screen goes dark, and choose {}.", about.name),
        };
        return (vec![
            step("Start macOS from the stick", key),
            if copies {
                step("If all is well, copy the files to the drive", "Open the stick in macOS and double-click Start without the stick.")
            } else {
                step("If all is well, update the drive too", "Open the startup files on the drive with Hackbook, and update them in the same way.")
            },
            step("If it stops, start without the stick", "Everything is as before. Then come back, and Hackbook finds out why."),
        ], restart(about));
    }
    (vec![
        step("Have your USB stick ready", "It still has the old files, so macOS starts from it whatever happens."),
        step("Restart this PC", "If macOS starts as always, you are done."),
        step("If it stops, start from the stick", "Then open these files here again and go back to the version from before."),
    ], "Save your work and restart this PC. If macOS does not start, plug in your USB stick and start from it.".into())
}

pub(super) fn sound_done(name: &str, number: u16) -> Done {
    let body = format!("Sound settings number {number} are on {name} now. Start macOS from it and play a song.");
    Done { drive: name.to_owned(), title: "The new settings are on the stick".into(), body, steps: Vec::new(), restart: String::new(), undo: false }
}

pub(super) fn done(about: &About<'_>, change: &str, repair: Option<&Work>, undo: bool) -> Done {
    let name = about.name;
    let work = repair.filter(|_| change == REPAIR);
    let (title, body) = match work {
        Some(Work::Get(files)) => ("Repaired. Try again", format!("{} {} on the drive now.", files.join(" and "), if files.len() == 1 { "is" } else { "are" })),
        Some(Work::Earlier { .. }) => ("Repaired. Try again", "The files from before are back on the drive.".into()),
        Some(Work::Logs) => ("The log is on. Try again", "OpenCore writes down every step of the next start.".into()),
        Some(Work::Fix(_) | Work::Set(_)) => ("Repaired. Try again", "The change is on the drive now.".into()),
        None => ("Changed. Try again", "The change is on the drive now.".into()),
    };
    let installer = matches!(work, Some(Work::Get(files)) if files.iter().any(|file| file.to_lowercase().contains("hfsplus")));
    let last = step(
        "Choose the macOS installer",
        if installer { "This time it should be in the start menu." } else { "It is in the start menu. Press the space bar once if you don't see it." },
    );
    let steps = vec![step("Leave the drive plugged in", "Save your work and restart the PC."), key_step(about), last];
    Done { drive: name.to_owned(), title: title.into(), body, steps, restart: restart(about), undo }
}
