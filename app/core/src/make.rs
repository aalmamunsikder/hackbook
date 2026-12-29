//! The real build: from the chosen version and drive to a finished EFI folder. The engine does
//! the work in `hackbook-prepare`. This file asks for it and turns its steps into words.
//!
//! The downloads happen here, as a part of the build. Nothing has to be fetched before.

use crate::advice::{advice, notes, same_thing, Advice};
use crate::graphics::Driver;
use crate::guide::Line;
use crate::pc::{mac, Pc, Question};
use crate::versions::Release;
use crate::words::says;
use hackbook_build::{BuildResult, KeptBuild, Unit};
use hackbook_config::variants::{Variant, VariantId};
use hackbook_config::{ConfigSettings, StartLogs, StartMenu};
use hackbook_data::HardwareData;
use hackbook_fetch::{FetchError, FetchFailure, Fetcher};
use hackbook_prepare::{
    build, fetch_for_plan, finish_kept, plan, select, Extras, MakeValidator, Papers, PcTables, PlanInput, PrepareError, Run, Selection, Step,
    StepEvent, StepState, Stopped, Workshop,
};
use hackbook_smbios::identity::MacIdentity;
use hackbook_types::{BuildProfile, ComponentId, HardwareProfile, MacModelId, Message, Offer, UserError};
use hackbook_usb::StickState;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// What a build needs from this computer.
pub struct Tools<'a> {
    /// Reads how this PC is built. It may show a password window, and it may wait for the
    /// person. The argument tells if the build was stopped.
    pub tables: &'a dyn Fn(&dyn Fn() -> bool) -> Result<PcTables, Failure>,
    pub fetcher: &'a Fetcher<'a>,
    pub host: &'a dyn hackbook_build::Host,
    pub validator: &'a MakeValidator<'a>,
    /// Loads or makes the serial numbers for this Mac model.
    pub identity: &'a dyn Fn(&HardwareProfile, &MacModelId) -> Result<MacIdentity, Failure>,
    /// Where the finished folder goes.
    pub folder: &'a Path,
}

/// What the person said yes to, right before the build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct Agreed {
    /// They know that nobody has tested macOS on a PC like this one.
    pub untested: bool,
    /// The PC was started from its own boot menu. If OpenCore had started it, we would read a
    /// description that is already changed. A Linux system can't tell us.
    pub direct_start: bool,
}

/// A finished folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub folder: PathBuf,
    /// The name of this build in its own list of files.
    pub build: String,
    /// Downloads in it, for the summary.
    pub downloads: usize,
    /// What the person has to know and do with it.
    pub advice: Advice,
}

/// What to do about a failure does not depend on its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    /// The person pressed Stop.
    Stopped,
    /// One of the chosen changes is not for this PC. Without it, the files can still be made.
    DoesNotFit,
    /// The person has to say how the PC was started.
    StartNotKnown,
    /// They gave no password, or a wrong one.
    NoPassword,
    /// There is no connection, or it broke. Another try can help.
    NoInternet,
    NoSpace,
    /// The person has not read the notice about Apple's licence yet.
    NotAgreed,
    /// macOS is not on this PC yet, or its files are gone.
    NoMacos,
    /// The startup files are not there any more, or somebody has changed them. Make them again.
    NoFiles,
    /// Look at the stick, and choose and confirm again.
    Stick,
    /// Hackbook can't make sticks on this system. [`Failure::by_hand`] says what is still possible.
    ByHand,
    Other,
}

/// Why there is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub kind: FailureKind,
    pub title: String,
    pub body: String,
    /// The person pressed Stop, so there is nothing to explain.
    pub stopped: bool,
    /// Only for the job that makes a stick: what the stick is good for now. The text says it too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stick: Option<StickState>,
    /// How to make the stick without us. Only with [`FailureKind::ByHand`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub by_hand: Vec<Line>,
}

const NOTHING: &str = "Nothing on this PC was changed.";

impl Failure {
    pub fn new(kind: FailureKind, title: impl Into<String>, body: impl Into<String>) -> Failure {
        Failure { kind, title: title.into(), body: body.into(), stopped: kind == FailureKind::Stopped, stick: None, by_hand: Vec::new() }
    }

    fn plain(body: String) -> Failure {
        Failure::new(FailureKind::Other, "The startup files could not be made", body)
    }

    /// An error of a part that brings its own words.
    pub fn of(error: &UserError, words: &hackbook_prepare::texts::Text) -> Failure {
        Failure::with(error, Question::new(words.title, format!("{} {}", words.body, words.next)))
    }

    /// An error whose words are in the engine.
    pub fn known(error: &UserError) -> Failure {
        // The engine counts in bytes.
        let bytes = error.message.args.get("bytes").and_then(|bytes| bytes.parse::<u64>().ok());
        if let Some(bytes) = bytes.filter(|_| kind(error) == FailureKind::NoSpace) {
            let mb = bytes.div_ceil(1_000_000);
            return Failure::with(error, Question::new("There is not enough free space", format!("Hackbook needs about {mb} MB more on the drive that holds your personal files. Free some space and try again.")));
        }
        Failure::with(error, says(&error.message))
    }

    /// The code helps when somebody asks for help. It says nothing about the person or the PC.
    fn with(error: &UserError, words: Question) -> Failure {
        Failure::new(kind(error), words.title, format!("{} {NOTHING} (Code {})", words.body.trim_end(), error.code))
    }

    /// A no that comes before the work.
    fn before(kind: FailureKind, key: &'static str) -> Failure {
        let Question { title, body } = says(&Message::blocker(key));
        Failure::new(kind, title, format!("{body} {NOTHING}"))
    }
}

fn kind(error: &UserError) -> FailureKind {
    match (error.code.as_str(), error.message.key.as_str()) {
        ("PR-CANCELLED" | "DL-CANCELLED" | "BD-CANCELLED", _) => FailureKind::Stopped,
        (_, "prepare.variantDoesNotFit") => FailureKind::DoesNotFit,
        (_, "acpi.confirmDirectStart") => FailureKind::StartNotKnown,
        ("HO-DECLINED" | "HO-REFUSED", _) => FailureKind::NoPassword,
        ("DL-OFFLINE" | "DL-PORTAL" | "DL-INTERRUPTED" | "DL-BUSY", _) => FailureKind::NoInternet,
        // The code of the second one also stands for a folder that can't be used.
        ("DL-SPACE", _) | (_, "prepare.diskFull") => FailureKind::NoSpace,
        _ => FailureKind::Other,
    }
}

impl From<&PrepareError> for Failure {
    fn from(error: &PrepareError) -> Failure {
        Failure::known(&error.user_error())
    }
}

/// The list on the Build page.
pub const TASKS: [&str; 5] = [
    "Read how this PC is built",
    "Choose drivers and settings",
    "Download OpenCore and drivers",
    "Put the files together",
    "Check every file",
];
/// How much of the whole bar each task takes. The download takes most of the time.
const SHARE: [f64; 5] = [0.08, 0.12, 0.55, 0.15, 0.10];

/// Where the build stands.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Now {
    pub task: usize,
    /// From 0 to 1 over the whole build. It never goes back.
    pub part: f64,
    pub title: String,
    pub detail: String,
    /// For example "12 of 19 MB". Empty if nobody can count it.
    pub amount: String,
    /// For example "About 3 minutes left". Empty as long as nobody can know it.
    pub left: String,
    /// `false` while a stop could do harm, for example while a stick is being erased.
    pub can_stop: bool,
    /// The part of the PC that the picture points at: cpu, gpu, drive, sound, cable or wifi.
    pub about: Option<&'static str>,
}

/// Drivers and tables by the part of the PC that they are for. The beginning of the name is enough.
const FOR: [(&str, &[&str]); 6] = [
    ("sound", &["AppleALC", "VoodooHDA", "SimpleHDA"]),
    ("gpu", &["WhateverGreen", "WhateverXe", "NootedRed", "HackbookRadeon", "SSDT-PNLF", "SSDT-GPU"]),
    ("cable", &["IntelMausi", "RealtekRTL", "LucyRTL", "RTL812xLucy", "AppleIGB", "AppleIGC", "AtherosE2200", "AtherosL1c", "NullEthernet", "IntelLucy", "CatalinaBCM5701", "HoRNDIS", "aquantia", "SSDT-NETWORK"]),
    ("wifi", &["AirportItlwm", "itlwm", "AirportBrcm", "IntelBluetooth", "IntelBTPatcher", "BlueToolFixup", "BrcmPatchRAM", "BrcmFirmware", "BrcmBluetooth", "AMFIPass", "IOSkywalk", "IO80211", "LegacyWiFi", "corecapture", "AirPort", "ForbiddenItlwm", "BTLEAdvFixup", "SimpleBCM", "Ath3kBT", "RealtekBluetooth", "RealtekBTPatcher", "rtw88", "Feixiao"]),
    ("drive", &["NVMeFix", "HfsPlus", "OpenHfsPlus", "SATA-unsupported", "CtlnaAHCI", "PC711Probe"]),
    ("cpu", &["VirtualSMC", "SMCProcessor", "SMCSuperIO", "SMCAMD", "CpuT", "CPUFriend", "RestrictEvents", "AppleMCEReporter", "CpuTscSync", "ForgedInvariant", "AppleIntelCPUPowerManagement", "ASPP-Override", "SSDT-PLUG", "SSDT-CPU", "patches.plist", "amd-vanilla"]),
];

/// More files that somebody can name without knowing them. They have no place in the picture.
const ALSO: [(&str, &[&str]); 8] = [
    ("For the keyboard and touchpad", &["VoodooPS2", "VoodooI2C", "VoodooRMI", "VoodooSMBus", "BrightnessKeys", "AlpsHID", "AsusSMC", "YogaSMC", "BigSurface"]),
    ("For the battery", &["ECEnabler", "SMCBatteryManager"]),
    ("For the USB sockets", &["HackbookUSB", "USBToolBox", "UTBMap", "UTBDefault", "USBMap", "XHCI-unsupported", "GenericUSBXHCI"]),
    ("For the card reader", &["RealtekCardReader", "Sinetek"]),
    ("For sensors", &["SMCDellSensors", "SMCLightSensor", "SMCRadeonSensors"]),
    ("For the fingerprint reader", &["NativeTouchID"]),
    ("For the start menu", &["Resources", "OpenCanopy"]),
    ("OpenCore itself", &["opencore", "BOOTx64"]),
];

/// The first entry of a list that a file or a download belongs to.
fn listed<T: Copy>(list: &[(T, &[&str])], item: &str) -> Option<T> {
    let names = item.split(['/', '\\']).map(str::to_lowercase).collect::<Vec<_>>();
    list.iter().find(|(_, known)| known.iter().any(|k| names.iter().any(|n| n.starts_with(&k.to_lowercase())))).map(|(t, _)| *t)
}

/// What a step works on, if it is one part.
fn about(step: Step, item: Option<&str>) -> Option<&'static str> {
    item.and_then(|item| listed(&FOR, item)).or(match step {
        Step::MacModel | Step::Acpi | Step::AmdPatches => Some("cpu"),
        Step::Folder => Some("drive"),
        _ => None,
    })
}

/// What a file is for, in plain words. Its name says nothing to most people.
fn purpose(item: &str) -> Option<&'static str> {
    listed(&FOR, item).map(|part| match part {
        "cpu" => "For the processor",
        "gpu" => "For the graphics",
        "drive" => "For the drives",
        "sound" => "For the sound",
        "cable" => "For the network cable",
        _ => "For Wi-Fi and Bluetooth",
    }).or_else(|| listed(&ALSO, item))
}

/// The task of a step, and the place of the step in it.
fn place(step: Step, planning: bool) -> (usize, f64) {
    use Step::*;
    let steps: [&[Step]; 5] = [
        &[Choices, MacModel, PcTables],
        &[Acpi, Kexts, AmdPatches, Config, PlanCheck, Folder],
        &[Download, Unpack, CheckDownloads],
        &[BuildStart, BuildFiles, BuildConfig],
        &[BuildCheck, BuildFinish],
    ];
    // On AMD processors one small file comes before the plan.
    if step == Download && planning {
        return (0, 0.5);
    }
    let found = steps.iter().enumerate().find_map(|(task, all)| Some((task, all.iter().position(|s| *s == step)?, all.len())));
    // `Step` is complete above; the test below checks it.
    found.map_or((0, 0.0), |(task, at, of)| (task, at as f64 / of as f64))
}

fn width(step: Step) -> f64 {
    match step {
        Step::Choices | Step::MacModel | Step::PcTables | Step::Download | Step::Unpack | Step::CheckDownloads => 1.0 / 3.0,
        Step::BuildStart | Step::BuildFiles | Step::BuildConfig => 1.0 / 3.0,
        Step::BuildCheck | Step::BuildFinish => 0.5,
        _ => 1.0 / 6.0,
    }
}

pub(crate) fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1e6)
}

/// "120.5 of 884.0 MB", and for very large ones "3.1 of 15.7 GB"
pub(crate) fn amount(done: u64, total: u64) -> String {
    match total {
        5_000_000_000.. => format!("{:.1} of {:.1} GB", done as f64 / 1e9, total as f64 / 1e9),
        _ => format!("{} of {} MB", megabytes(done), megabytes(total)),
    }
}

/// Turns the events of the engine into the picture on the page.
struct Picture {
    planning: AtomicBool,
    last: Mutex<(usize, f64)>,
}

impl Picture {
    /// Right before the download, so that nobody is surprised by its size.
    fn size(&self, bytes: u64) -> Now {
        let event = StepEvent {
            step: Step::Download, state: StepState::Running, item: None, done: 0, total: Some(bytes), unit: Unit::Bytes, can_cancel: true,
            message: Step::Download.message(),
        };
        let now = self.now(&event);
        match bytes {
            0 => Now { detail: "Everything is here from the last time.".into(), amount: String::new(), ..now },
            _ => Now { detail: format!("{} MB to download.", megabytes(bytes)), ..now },
        }
    }

    fn now(&self, event: &StepEvent) -> Now {
        let planning = self.planning.load(Ordering::SeqCst);
        let (task, start) = place(event.step, planning);
        let inside = event.total.filter(|t| *t > 0).map_or(0.0, |t| event.done as f64 / t as f64).min(1.0);
        let within = (start + inside * width(event.step)).min(1.0);
        let part = SHARE[..task].iter().sum::<f64>() + SHARE[task] * within;
        let (task, part) = {
            let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
            // The plan looks at the choices a second time. The page must not jump back.
            *last = (last.0.max(task), last.1.max(part));
            *last
        };
        let text = hackbook_prepare::texts::text(&event.message);
        let amount = match (event.step, event.total) {
            (Step::Download, Some(total)) if !planning => format!("{} of {} MB", megabytes(event.done), megabytes(total)),
            _ => String::new(),
        };
        Now {
            task,
            part,
            title: text.map_or_else(String::new, |t| t.title.into()),
            detail: event.item.as_deref().and_then(purpose).or(text.map(|t| t.body)).unwrap_or_default().into(),
            amount,
            left: String::new(),
            can_stop: event.can_cancel,
            about: about(event.step, event.item.as_deref()),
        }
    }
}

/// What a build is for.
#[derive(Clone, Copy, Debug)]
pub struct Order<'a> {
    pub release: Release,
    pub drive: &'a str,
    pub agreed: Agreed,
    /// The ids of [`Advice::tries`] that the files should use. Empty the first time.
    pub tries: &'a [String],
    /// What the check of the USB ports has found. Without it macOS gets the general set-up.
    pub ports: Option<&'a hackbook_ports::UsbMap>,
    /// The start menu has pictures. Otherwise it is OpenCore's list of words.
    pub pictures: bool,
    /// OpenCore writes a file about every start to the stick.
    pub logs: bool,
}

/// Runs a whole build. `stop` gets the handle for the Stop button before the work begins.
pub fn make(
    pc: &Pc,
    order: Order<'_>,
    tools: &Tools<'_>,
    show: impl Fn(Now) + Send + Sync + 'static,
    stop: impl FnOnce(hackbook_prepare::Stop),
) -> Result<Made, Failure> {
    let Order { release, drive, agreed, .. } = order;
    let picture = Arc::new(Picture { planning: AtomicBool::new(true), last: Mutex::new((0, 0.0)) });
    let (watched, show) = (Arc::clone(&picture), Arc::new(show));
    let shown = Arc::clone(&show);
    let run = Run::new("build", move |event| shown(watched.now(event)));
    let stopper = run.stopper();
    stop(stopper.clone());

    let other = Failure::plain;
    let data = HardwareData::bundled().map_err(|e| other(format!("Hackbook's own data can't be read. {e}")))?;
    let profile = &pc.detection.profile;
    let choices = pc.choices_for(release, drive).map_err(other)?;
    let told = told(pc, release, drive).map_err(other)?;
    let selection = Selection { profile, report: &pc.compat, choices: &choices, data, model: None };

    let failed = |error: PrepareError| Failure::from(&error);
    let selected = select(&selection, &run).map_err(failed)?;
    // Every no that does not need the description of the PC comes before it, because reading that
    // can take a password.
    let offer = &selected.resolved.offer;
    if matches!(offer, Offer::Never { .. }) || (matches!(offer, Offer::NotYet { .. }) && !agreed.untested) {
        return Err(failed(PrepareError::NotOffered { release: mac(release), offer: offer.clone() }));
    }
    if !agreed.direct_start && profile.started_through_opencore.is_unknown() {
        return Err(Failure::before(FailureKind::StartNotKnown, "acpi.confirmDirectStart"));
    }
    let wanted = order.tries.iter().map(|id| id.parse().map_err(|_| does_not_fit())).collect::<Result<Vec<VariantId>, _>>()?;
    fetch_for_plan(&selected.resolved, tools.fetcher, &run).map_err(failed)?;
    let identity = (tools.identity)(profile, &selected.mac.model)?;
    // The password window opens here, so the page has to say why.
    show(picture.now(&StepEvent {
        step: Step::PcTables, state: StepState::Running, item: None, done: 0, total: None, unit: Unit::Steps, can_cancel: true,
        message: Step::PcTables.message(),
    }));
    let tables = (tools.tables)(&|| stopper.is_stopped())?;
    let plan_with = |variants: &[VariantId], papers: &Papers, run: &Run| {
        let input = PlanInput {
            selection,
            identity: &identity,
            tables: &tables,
            direct_start_confirmed: agreed.direct_start,
            untested_accepted: agreed.untested,
            files: tools.fetcher,
            extras: &Extras {
                variants: variants.to_vec(),
                usb_map: order.ports.cloned(),
                settings: ConfigSettings {
                    menu: if order.pictures { StartMenu::Pictures } else { StartMenu::Text },
                    logs: if order.logs { StartLogs::On } else { StartLogs::Off },
                    ..ConfigSettings::default()
                },
                ..Extras::default()
            },
            build: BuildProfile::Install,
            papers,
        };
        plan(&input, run).map_err(failed)
    };
    // The page in the folder tells what the plan has decided, so there is a plan before it. Only
    // the first one is shown. Planning writes nothing and is quick.
    let driver = Driver::of(&selected.resolved.needs, selected.resolved.target.release);
    let program = driver.map(|driver| driver.program(&tools.fetcher.catalogue).ok_or_else(does_not_fit)).transpose()?;
    let draft = Papers { guide: Some(Vec::new()), ..papers(release, String::new(), String::new(), program.clone()) };
    let usual = plan_with(&[], &draft, &run)?;
    let fitting = &usual.summary().variants;
    let used = chosen(&wanted, fitting)?;
    let summary = if used.is_empty() { usual.summary().clone() } else { plan_with(&used, &draft, &Run::quiet())?.summary().clone() };
    let mut advice = advice(pc, release, &told, &summary, fitting, &used);
    let page = Advice { notes: [vec![untested(release)], advice.notes.clone()].concat(), ..advice.clone() };
    let guide = pc.guide(release, drive, &page, false).map_err(other)?;
    let prepared = plan_with(&used, &papers(release, crate::paper::page(&pc.name(), release, &page, &guide), crate::paper::list_page(&pc.name(), release, &pc.checks(release, drive)), program), &Run::quiet())?;

    picture.planning.store(false, Ordering::SeqCst);
    let bytes = download(&prepared.components(), tools).map_err(|e| Failure::known(&e.user_error()))?;
    show(picture.size(bytes));
    let workshop = Workshop {
        fetcher: tools.fetcher,
        host: tools.host,
        folder: tools.folder,
        validator: tools.validator,
        app_version: env!("CARGO_PKG_VERSION"),
    };
    let result = finished(build(&prepared, &workshop, &run), tools.host, |kept| {
        // Most programs need only a moment, for example one that looks for viruses.
        tools.host.pause(WAIT);
        if stopper.is_stopped() {
            kept.discard(tools.host);
            return Err(PrepareError::Cancelled.into());
        }
        finish_kept(kept, tools.host, tools.folder, &Run::quiet())
    })?;
    // `build.untested` is one of these.
    advice.notes = [notes(pc, release, &told, &result.notices), advice.notes].concat();
    let info = result.build.info;
    Ok(Made { folder: result.build.folder, build: info.id, downloads: info.components.len(), advice })
}

/// The files of a download take up to twice its size: the measured ones stay below 1.2 times.
const UNPACKED: u64 = 2;

/// How many bytes are still to download. An error if they do not fit with everything that is unpacked.
fn download(ids: &BTreeSet<ComponentId>, tools: &Tools<'_>) -> Result<u64, FetchFailure> {
    let sum = |sizes: &mut dyn Iterator<Item = u64>| sizes.fold(0_u64, u64::saturating_add);
    let missing = sum(&mut tools.fetcher.missing(ids)?.iter().map(|item| item.size));
    let all = sum(&mut ids.iter().filter_map(|id| tools.fetcher.catalogue.component(id)).map(|item| item.size));
    let needed = all.saturating_mul(UNPACKED).saturating_add(missing);
    match tools.host.free_bytes(tools.fetcher.cache.root()) {
        Some(free) if free < needed => Err(FetchError::NoSpace { needed: Some(needed - free) }.into()),
        _ => Ok(missing),
    }
}

/// How long to wait for another program that holds the finished folder.
const WAIT: Duration = Duration::from_secs(3);

/// Everything was made, but another program held the folder: tries once more, and then removes it.
/// It holds serial numbers, so it must not stay.
fn finished(
    result: Result<BuildResult, Stopped>,
    host: &dyn hackbook_build::Host,
    again: impl FnOnce(KeptBuild) -> Result<BuildResult, Stopped>,
) -> Result<BuildResult, Failure> {
    let result = match result {
        Err(Stopped { kept: Some(kept), .. }) => again(*kept),
        other => other,
    };
    result.map_err(|Stopped { error, kept }| {
        if let Some(kept) = kept {
            kept.discard(host);
        }
        Failure::from(&error)
    })
}

fn does_not_fit() -> Failure {
    Failure::before(FailureKind::DoesNotFit, "prepare.variantDoesNotFit")
}

/// One that does not fit comes from another PC, version or Hackbook. If two change the same
/// thing, the later one counts.
fn chosen(wanted: &[VariantId], fitting: &[Variant]) -> Result<Vec<VariantId>, Failure> {
    let mut chosen: Vec<VariantId> = Vec::new();
    for own in wanted {
        if !fitting.iter().any(|v| v.id == *own) {
            return Err(does_not_fit());
        }
        chosen.retain(|old| !same_thing(*old, *own));
        chosen.push(*own);
    }
    Ok(chosen)
}

/// What the person has read before the build.
fn told(pc: &Pc, release: Release, drive: &str) -> Result<Vec<Question>, String> {
    let view = pc.view();
    let mut told = pc.questions(release, drive)?;
    told.extend(view.report.parts.into_iter().map(|p| Question { title: p.note.title, body: p.note.body }));
    told.extend(view.choices.into_iter().filter(|c| c.id == release).flat_map(|c| c.notes));
    told.extend(view.notes);
    told.extend(view.missing.map(|m| Question { title: m.title, body: m.body }));
    Ok(told)
}

/// The finished folder says this too, but the page is written before.
fn untested(release: Release) -> Question {
    says(&Message::warning("build.untested").with("release", mac(release)))
}

/// Runs in macOS, where Hackbook does not. Many PCs have no other system left.
const WITHOUT_STICK: &str = include_str!("without_stick.sh");
const OPEN_HACKBOOK: &str = include_str!("open_hackbook.sh");

/// The pages in the folder, and the licences of the data that Hackbook itself brings.
fn papers(release: Release, page: String, list: String, graphics: Option<Vec<u8>>) -> Papers {
    let licences = hackbook_data::LICENCES.iter().filter_map(|l| Some((format!("{}.txt", l.0).parse().ok()?, l.1.as_bytes().to_vec())));
    Papers { guide: Some(page.into_bytes()), copy: Some(WITHOUT_STICK.into()), graphics, list: Some(list.into_bytes()), app: crate::paper::runs_hackbook(release).then(|| OPEN_HACKBOOK.into()), licences: licences.collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(step: Step, done: u64, total: Option<u64>) -> StepEvent {
        let unit = if step == Step::Download { Unit::Bytes } else { Unit::Steps };
        StepEvent { step, state: StepState::Running, item: None, done, total, unit, can_cancel: true, message: step.message() }
    }

    /// The page offers another try only for these kinds, and the words ask for one.
    #[test]
    fn a_failure_that_another_try_can_end_says_so() {
        use hackbook_fetch::FetchError;
        use std::io::ErrorKind;
        let of = |error: PrepareError| Failure::from(&error);
        let full = of(PrepareError::TemporaryFolder(ErrorKind::StorageFull));
        assert!(full.kind == FailureKind::NoSpace && full.title.contains("full") && full.body.contains("try again"), "{full:?}");
        assert_eq!(of(PrepareError::TemporaryFolder(ErrorKind::PermissionDenied)).kind, FailureKind::Other);
        let busy = FetchError::Busy { retry_after_seconds: None };
        for (error, kind) in [
            (FetchError::Interrupted, FailureKind::NoInternet), (busy, FailureKind::NoInternet), (FetchError::Offline, FailureKind::NoInternet),
            (FetchError::WrongHash, FailureKind::Other), (FetchError::Tls, FailureKind::Other), (FetchError::Gone, FailureKind::Other),
        ] {
            assert_eq!(of(PrepareError::Download(error.clone().into())).kind, kind, "{error:?}");
        }
    }

    #[test]
    fn the_picture_points_at_the_part_that_a_file_is_for() {
        let of = |item| about(Step::BuildFiles, Some(item));
        assert_eq!([of("EFI/OC/Kexts/AppleALC.kext"), of("whatevergreen"), of("IntelMausi.kext"), of("AirportItlwm"), of("HfsPlus.efi")], [Some("sound"), Some("gpu"), Some("cable"), Some("wifi"), Some("drive")]);
        assert_eq!((of("OpenCore.efi"), about(Step::Download, None), about(Step::MacModel, None)), (None, None, Some("cpu")));
    }

    #[test]
    fn a_file_is_named_by_what_it_is_for() {
        let of = |item| purpose(item).unwrap_or("nothing");
        assert_eq!([of("voodoops2"), of("OpenCanopy.efi"), of("opencore-debug"), of("EFI/OC/OpenCore.efi"), of("lilu")], ["For the keyboard and touchpad", "For the start menu", "OpenCore itself", "OpenCore itself", "nothing"]);
        assert_eq!([of("EFI/OC/Resources/Image/Apple.icns"), of("airportitlwm-ventura"), of("rtl812xlucy")], ["For the start menu", "For Wi-Fi and Bluetooth", "For the network cable"]);
        let shown = Picture { planning: AtomicBool::new(false), last: Mutex::new((0, 0.0)) }.now(&StepEvent { item: Some("lilu".into()), ..event(Step::Download, 0, Some(1)) });
        assert!(!shown.detail.is_empty() && !shown.detail.contains("lilu"), "{}", shown.detail);
    }

    #[test]
    fn progress_only_moves_forward_and_every_step_has_a_place() {
        let picture = Picture { planning: AtomicBool::new(true), last: Mutex::new((0, 0.0)) };
        let mut last = (0, 0.0);
        let mut see = |now: Now| {
            assert!(now.task >= last.0 && now.part >= last.1 && now.part <= 1.0 && !now.title.is_empty() && !now.detail.is_empty());
            last = (now.task, now.part);
        };
        // The real order on an AMD PC: choices, one small download, and then the choices again.
        for step in [Step::Choices, Step::MacModel, Step::Download, Step::Choices] {
            see(picture.now(&event(step, 0, None)));
        }
        for step in Step::ALL {
            if step == Step::Folder {
                picture.planning.store(false, Ordering::SeqCst);
            }
            for done in 0..=4 {
                see(picture.now(&event(step, done * 1_000_000, Some(4_000_000))));
            }
        }
        assert_eq!(last.0, TASKS.len() - 1);
        assert!(last.1 > 0.99);
        assert!((SHARE.iter().sum::<f64>() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_download_says_how_much_is_left() {
        let picture = Picture { planning: AtomicBool::new(false), last: Mutex::new((0, 0.0)) };
        let now = picture.now(&event(Step::Download, 4_200_000, Some(19_230_000)));
        assert_eq!((now.task, now.amount.as_str()), (2, "4.2 of 19.2 MB"));
    }
}
