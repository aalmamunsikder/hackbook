//! What to try after the log has ended. The file stops where macOS takes over, so the rest comes from the person:
//! what the screen showed last, and the last line if it can be read. Together with the log and the files, one
//! table gives the changes in their order. Nobody has tried this order on many PCs: every row names where it is from.

use crate::cause::{crash_of_line, from_the_list, Cause, Diagnosis, MEMORY, THREADRIPPER};
use crate::hide::Hide;
use serde::{Deserialize, Serialize};

/// The pictures that the person chooses from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Seen {
    /// The text ends at `EXITBS`.
    Exitbs,
    /// Text that has stopped later.
    Stopped,
    /// The sign that macOS shows if it can't open its drive.
    Circle,
    /// "Still waiting for root device"
    Root,
    /// The bar below the logo does not move.
    Bar,
    Black,
    Restarted,
    /// The text of a crash.
    Panic,
}

impl Seen {
    pub const ALL: [Seen; 8] = [Seen::Exitbs, Seen::Stopped, Seen::Circle, Seen::Root, Seen::Bar, Seen::Black, Seen::Restarted, Seen::Panic];
    pub const NAMES: [&'static str; 8] = ["exitbs", "stopped", "circle", "root", "bar", "black", "restarted", "panic"];

    pub fn name(self) -> &'static str {
        Seen::NAMES[self as usize]
    }

    pub fn of(name: &str) -> Option<Seen> {
        Seen::ALL.into_iter().find(|seen| seen.name() == name)
    }
}

/// Where macOS stopped, as far as the picture and the line tell it. The line counts more than the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stop {
    /// While it took over from OpenCore.
    HandOver,
    /// While it looked at the parts of the PC.
    Parts,
    /// It works on its own files, and that takes long.
    Sealing,
    /// Somewhere else in the text.
    Running,
    /// It does not see the drive that it starts from.
    Drive,
    Bar,
    Black,
    Restarted,
    Panic,
}

/// Dortania, OpenCore Install Guide, "Kernel Issues".
macro_rules! kernel {
    ($part:literal) => {
        concat!("https://dortania.github.io/OpenCore-Install-Guide/troubleshooting/extended/kernel-issues.html#", $part)
    };
}

/// Words that macOS writes, in small letters, and what it means if they are the last ones.
const LINES: &[(&str, Stop, &str)] = &[
    ("exitbs", Stop::HandOver, kernel!("stuck-on-eb-log-exitbs-start")),
    ("endrandomseed", Stop::HandOver, kernel!("stuck-on-endrandomseed")),
    ("waiting for root device", Stop::Drive, kernel!("waiting-for-root-device-or-prohibited-sign-error")),
    ("cs_runtime", Stop::Sealing, kernel!("stuck-at-forcing-cs-runtime-for-entitlement-in-big-sur")),
    // "[ PCI configuration begin ]" and "PCI Start Configuration", by the version of macOS.
    ("pci configuration", Stop::Parts, PARTS),
    ("start configuration", Stop::Parts, PARTS),
    ("previous shutdown", Stop::Parts, PARTS),
    ("hid: legacy", Stop::Parts, PARTS),
    ("apfs_module_start", Stop::Parts, PARTS),
    ("ioresources", Stop::Parts, PARTS),
    ("hpet", Stop::Parts, PARTS),
    // "This is right before the GPU is properly initialized"
    ("ioconsoleusers", Stop::Black, GRAPHICS),
    ("gioscreenlock", Stop::Black, GRAPHICS),
    ("giolockstate", Stop::Black, GRAPHICS),
];
const PARTS: &str = kernel!("stuck-on-rtc-pci-configuration-begins-previous-shutdown-hpet-hid-legacy");
const GRAPHICS: &str = kernel!("stuck-on-or-near-ioconsoleusers-gioscreenlock-giolockstate-3");
const MANUAL: &str = "https://github.com/acidanthera/OpenCorePkg/blob/master/Docs/Configuration.tex";
const SOCKETS: &str = kernel!("waiting-for-root-device-or-prohibited-sign-error");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum By {
    /// Hackbook changes the startup files.
    Hackbook,
    /// The person does it, at the PC or in its BIOS.
    Person,
}

/// One thing to try.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub id: &'static str,
    pub by: By,
    pub about: &'static str,
    /// Where the advice is from.
    pub source: &'static str,
}

const fn files(id: &'static str, about: &'static str, source: &'static str) -> Step {
    Step { id, by: By::Hackbook, about, source }
}

const fn person(id: &'static str, about: &'static str, source: &'static str) -> Step {
    Step { id, by: By::Person, about, source }
}

const STEPS: &[Step] = &[
    files("clockDriver", "Add the driver CpuTscSync.kext. The log shows that the BIOS has changed the clock of a core.", kernel!("macos-frozen-right-before-login")),
    // The memory exceptions of TRX40: "For TRx40 users, enable this quirk", and some boards refuse its list.
    files("fewerMemoryChanges", "Turn DevirtualiseMmio off. Only for Threadripper.", kernel!("booter-issues")),
    files("otherMemorySettings", "Swap EnableWriteUnprotector with RebuildAppleMemoryMap and SyncRuntimePermissions.", kernel!("booter-issues")),
    files("flipVirtualMap", "Turn SetupVirtualMap to its other value.", kernel!("booter-issues")),
    // The two for Arrow Lake.
    files("noProcessorInfo", "Turn ProvideCurrentCpuInfo off. Only for Arrow Lake.", MANUAL),
    files("noIsolationTable", "Hide the table DMAR. Only for Arrow Lake.", MANUAL),
    person("above4g", "Turn Above 4G Decoding on in the BIOS. Never together with the start option npci.", PARTS),
    files("pciAddresses", "Add npci=0x2000, or npci=0x3000 on AMD. Only if the BIOS has no Above 4G Decoding, and never together with it.", PARTS),
    person("csmOff", "Turn CSM or Legacy mode off in the BIOS. A Windows or Linux that was installed the old way does not start until it is on again, so tell the person first. Nothing on the drives is lost.", PARTS),
    person("wait", "Don't restart. macOS seals its files at this line, and that takes long.", kernel!("stuck-at-forcing-cs-runtime-for-entitlement-in-big-sur")),
    person("unplug", "Unplug everything that macOS does not need: only the installer drive, the screen, the keyboard and the mouse stay.", "https://support.apple.com/en-us/102623"),
    person("usbSocket", "Plug the installer drive into another USB socket directly on the PC. A 2.0 socket can work where a 3.x one does not, and the other way round.", SOCKETS),
    person("automaticUsb", "Make new files with the automatic USB map: the button Use Automatic on the page USB Ports in the Hackbook window. The person has chosen the ports of these files, so a socket that they need can be off.", SOCKETS),
    person("xhciHandoff", "Turn XHCI Hand-off on in the BIOS, so that it gives the USB sockets to macOS.", SOCKETS),
    person("driveMode", "Set the SATA mode to AHCI in the BIOS. macOS can't use RAID. If Windows was installed with RAID, it needs a change before that, or it does not start any more.", kernel!("sata-issues")),
    files("showStartText", "Add -v, debug=0x100 and keepsyms=1, so that the screen shows text and the text of a crash stays on it.", "https://dortania.github.io/OpenCore-Install-Guide/troubleshooting/kernel-debugging.html"),
    person("otherOutput", "Plug the cable of the screen into another socket of the graphics card.", kernel!("black-screen-after-ioconsoleusers-gioscreenlock-on-navi")),
    files("nextPlatformId", "Use the next platform id for the Intel graphics.", GRAPHICS),
    files("noStartText", "Take -v, debug=0x100 and keepsyms=1 away. Some Radeon cards of the series RX 6000 stay black with them.", "https://github.com/lzhoang2801/OpCore-Simplify/blob/main/Scripts/kext_maestro.py"),
    person("filmScreen", "Film the screen with a phone, and give the last line that the film shows.", "https://dortania.github.io/OpenCore-Install-Guide/troubleshooting/kernel-debugging.html"),
    files("saveReport", "Set Kernel/Quirks/PanicNoKextDump to false and Misc/Debug/ApplePanic to true. With the settings of now, OpenCore can't save crash reports. Then let macOS crash once more.", MANUAL),
    person("crashReport", "Start from the same drive once more and only wait for the start menu. Then turn the PC off and come back with the drive. OpenCore has saved the reason on it, in a file panic-….txt.", MANUAL),
    person("typeLine", "Give the line that begins with panic, or a line below Kernel Extensions in backtrace. Lines that are only the name of a driver and a number are the list below the reason.", kernel!("kernel-panic-on-invalid-frame-pointer")),
];

/// The order for each place. What does not fit this PC is left out, see [`fits`].
fn order(stop: Stop) -> &'static [&'static str] {
    match stop {
        Stop::HandOver => &["clockDriver", "fewerMemoryChanges", "otherMemorySettings", "flipVirtualMap", "noProcessorInfo", "noIsolationTable", "above4g", "pciAddresses", "csmOff"],
        Stop::Parts => &["above4g", "pciAddresses", "csmOff", "unplug"],
        Stop::Sealing => &["wait"],
        Stop::Running => &["unplug", "above4g", "pciAddresses"],
        Stop::Drive => &["usbSocket", "automaticUsb", "xhciHandoff", "driveMode"],
        Stop::Bar => &["showStartText", "filmScreen"],
        Stop::Black => &["otherOutput", "nextPlatformId", "noStartText"],
        // The PC also restarts if the settings for the memory don't fit: "it's very common to kernel panic here".
        Stop::Restarted => &["showStartText", "filmScreen", "clockDriver", "fewerMemoryChanges", "otherMemorySettings", "flipVirtualMap"],
        // The list of drivers is long, so the reason has often left the screen.
        Stop::Panic => &["saveReport", "crashReport", "typeLine"],
    }
}

/// The step is one for this place.
pub fn belongs(stop: Stop, id: &str) -> bool {
    order(stop).contains(&id)
}

/// What the answer needs to know about the files and the PC.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// Changes that do something in these files and fit this PC. Without any, only what the person can do is left.
    pub changes: Vec<&'static str>,
    /// Nothing if nobody knows.
    pub laptop: Option<bool>,
    /// macOS starts from a drive inside the PC, and not from the installer drive.
    pub inside: bool,
    /// The start option `npci` is in the files.
    pub npci: bool,
    /// The person has chosen the USB ports of these files.
    pub usb_by_hand: bool,
    /// OpenCore can save crash reports with the settings on the drive.
    pub reports: bool,
    /// The names of steps that did not help, and of changes that are in the files already. A setting that the BIOS
    /// does not have is `above4g:missing`. Steps by hand that did help stand here too: they are done.
    pub vain: Vec<String>,
}

/// What did not help because the BIOS does not have it.
pub const MISSING: &str = ":missing";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub seen: Seen,
    /// The typed line without serial numbers. Empty if there is none.
    pub line: String,
    pub stop: Stop,
    /// The line itself names the reason. It counts more than the picture.
    pub reason: Option<Cause>,
    /// What to try, one thing at a time. The first one is next.
    pub steps: Vec<Step>,
}

/// No line of macOS is longer, and it is kept in a small file.
const LINE_MOST: usize = 300;

/// The typed line, as it can be shown and kept.
pub fn clean(line: &str, private: &[String]) -> String {
    let short: String = line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LINE_MOST).collect();
    Hide::new(private).line(&short).trim().to_owned()
}

fn stop(seen: Seen, line: &str) -> Stop {
    let small = line.to_lowercase();
    if from_the_list(line) {
        return Stop::Panic;
    }
    // The words after panic can name anything.
    let by_line = LINES.iter().find(|(words, ..)| small.contains(words)).filter(|_| seen != Seen::Panic && !small.contains("panic("));
    match by_line {
        Some((_, stop, _)) => *stop,
        None if small.contains("panic(") => Stop::Panic,
        None => match seen {
            Seen::Exitbs => Stop::HandOver,
            Seen::Stopped => Stop::Running,
            Seen::Circle | Seen::Root => Stop::Drive,
            Seen::Bar => Stop::Bar,
            Seen::Black => Stop::Black,
            Seen::Restarted => Stop::Restarted,
            Seen::Panic => Stop::Panic,
        },
    }
}

/// The person has seen that macOS crashed, on the picture or in the line.
pub fn crashed(seen: Seen, line: &str) -> bool {
    stop(seen, line) == Stop::Panic
}

/// Whether a step can help on this PC.
fn fits(id: &str, line: &str, log: &Diagnosis, facts: &Facts) -> bool {
    let has = |id: &str| facts.changes.contains(&id);
    let in_vain = |id: &str| facts.vain.iter().any(|old| old == id);
    // The BIOS has no such setting, and the person has said so.
    let not_there = in_vain(&format!("above4g{MISSING}"));
    match id {
        "clockDriver" => has(id) && log.causes.iter().any(|cause| cause.id == "clocks"),
        // The log knows the processor.
        "noProcessorInfo" | "noIsolationTable" => has(id) && log.causes.iter().any(|cause| cause.tries.contains(&id)),
        // Both together stop macOS.
        "above4g" => !facts.npci && !not_there,
        "pciAddresses" => has(id) && not_there,
        "usbSocket" | "xhciHandoff" => !facts.inside,
        "automaticUsb" => facts.usb_by_hand && !facts.inside,
        "driveMode" => facts.inside,
        // A laptop has one screen, and its cable is inside.
        "otherOutput" => facts.laptop != Some(true),
        "filmScreen" | "typeLine" => line.is_empty(),
        "crashReport" => facts.reports,
        _ => STEPS.iter().any(|step| step.id == id && step.by == By::Person) || has(id),
    }
}

/// What the person has seen gives the changes to try. `log` stays first: only ask if it has no certain cause.
pub fn answer(seen: Seen, line: &str, private: &[String], log: &Diagnosis, facts: &Facts) -> Answer {
    let line = clean(line, private);
    let stop = stop(seen, &line);
    let reason = crash_of_line(&line, stop == Stop::Panic);
    // A crash because of the memory has the same changes as a stop at the hand-over.
    let mut tries = reason.as_ref().map(|cause| cause.tries.clone());
    if let Some(tries) = tries.as_mut().filter(|tries| tries.starts_with(&MEMORY)) {
        tries.insert(0, THREADRIPPER);
    }
    let wanted = match &tries {
        Some(tries) => tries.as_slice(),
        None => order(stop),
    };
    let left = |id: &&&str| fits(id, &line, log, facts) && !facts.vain.iter().any(|old| old == **id);
    let steps = wanted.iter().filter(left).filter_map(|id| STEPS.iter().find(|step| step.id == *id).copied()).collect();
    Answer { seen, line, stop, reason, steps }
}

/// Whether macOS came further than at the start before. Nothing if only the person can say it.
pub fn further(before: (Seen, &str), now: (Seen, &str)) -> Option<bool> {
    let later = |stop: Stop| matches!(stop, Stop::Parts | Stop::Running | Stop::Drive | Stop::Sealing);
    let (old, new) = (stop(before.0, before.1), stop(now.0, now.1));
    match (old, new) {
        (Stop::HandOver, Stop::HandOver) => Some(false),
        (Stop::HandOver, new) if later(new) => Some(true),
        (old, Stop::HandOver) if later(old) => Some(false),
        (Stop::Parts, Stop::Drive) => Some(true),
        (Stop::Drive, Stop::Parts) => Some(false),
        // The same picture can be the end of different texts.
        (Stop::Running | Stop::Parts | Stop::Panic, _) if old == new && !(before.1 == now.1 && !now.1.is_empty()) => None,
        _ => (old == new).then_some(false),
    }
}
