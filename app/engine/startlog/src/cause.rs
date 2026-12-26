//! What stopped a start. Every rule looks for words that OpenCore, or macOS in a crash report,
//! really writes. What the words mean comes from OpenCore's manual and source, and from the
//! OpenCore guide of Dortania.

use crate::{Crash, Line, Log, Stage};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Sure {
    /// The line says it, and it stops the start.
    Certain,
    Likely,
    /// Worth a try, or good to know.
    Possible,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cause {
    pub id: &'static str,
    pub sure: Sure,
    pub title: String,
    /// What it means and what to do about it.
    pub text: String,
    /// The lines that show it, at most five.
    pub lines: Vec<Line>,
    /// Settings to look at.
    pub settings: Vec<&'static str>,
    /// Findings of the editor that repair it, if they are in its list.
    pub fixes: Vec<&'static str>,
    /// Changes that Hackbook can make when it builds the files again, in the order to try.
    pub tries: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Diagnosis {
    pub stage: Option<Stage>,
    /// In words, how far the start came.
    pub summary: String,
    /// The most certain one first.
    pub causes: Vec<Cause>,
    /// What to do to learn more.
    pub next: Vec<String>,
}

const MEMORY: [&str; 4] = ["fewerMemoryChanges", "otherMemorySettings", "flipVirtualMap", "pciAddresses"];
const MEMORY_SETTINGS: [&str; 6] = [
    "Booter/Quirks/DevirtualiseMmio", "Booter/Quirks/SetupVirtualMap", "Booter/Quirks/EnableWriteUnprotector",
    "Booter/Quirks/RebuildAppleMemoryMap", "Booter/Quirks/SyncRuntimePermissions", "Booter/Quirks/ProvideCustomSlide",
];

struct Rule {
    id: &'static str,
    sure: Sure,
    /// All pieces of one entry have to be in a line, in this order.
    any: &'static [&'static [&'static str]],
    title: &'static str,
    text: &'static str,
    settings: &'static [&'static str],
    fixes: &'static [&'static str],
    tries: &'static [&'static str],
}

/// Lines of OpenCore.
const RULES: &[Rule] = &[
    Rule {
        id: "settingsDamaged", sure: Sure::Certain, any: &[&["OC: Failed to parse configuration!"], &["OC: Failed to load configuration!"]],
        title: "OpenCore can't read its settings", text: "The file config.plist is missing or damaged. Go back to an earlier version of the files, or build them again.",
        settings: &[], fixes: &[], tries: &[],
    },
    Rule {
        id: "vault", sure: Sure::Certain,
        any: &[&["OC: Configuration requires vault but no vault provided!"], &["OC: Configuration requires signed vault but no public key provided!"], &["OC: Invalid Vault mode: "], &["OCST: Invalid vault signature"], &["OCST: Aborting corrupted "], &["file access not present in vault"]],
        title: "OpenCore asks for a seal that does not fit", text: "The setting Vault wants sealed files, and these are not sealed or were changed after sealing. Set Misc/Security/Vault to Optional.",
        settings: &["Misc/Security/Vault"], fixes: &["vault"], tries: &[],
    },
    Rule {
        id: "secureBootModel", sure: Sure::Certain, any: &[&["OC: Failed to find SB model "], &["OC: Cannot use Secure Boot with Any DmgLoading!"]],
        title: "Apple's secure start is set wrongly", text: "OpenCore stops because SecureBootModel has an unknown value or does not go with DmgLoading. Disabled is the safe value.",
        settings: &["Misc/Security/SecureBootModel", "Misc/Security/DmgLoading"], fixes: &[], tries: &[],
    },
    Rule {
        id: "secureBoot", sure: Sure::Certain, any: &[&["OCB: Apple Secure Boot prohibits this boot entry, enforcing!"], &["OCSB: No suitable signature - "]],
        title: "Apple's secure start refuses this macOS", text: "The signatures on the drive are missing or don't fit to the chosen Mac model. Set Misc/Security/SecureBootModel to Disabled.",
        settings: &["Misc/Security/SecureBootModel"], fixes: &[], tries: &[],
    },
    Rule {
        id: "runtime", sure: Sure::Certain, any: &[&["OCABC: Incompatible OpenRuntime r"]],
        title: "Parts of OpenCore come from different versions", text: "OpenRuntime.efi is from another version than OpenCore.efi. All files of OpenCore have to come from the same download.",
        settings: &["UEFI/Drivers"], fixes: &[], tries: &[],
    },
    Rule {
        id: "driverMissing", sure: Sure::Certain, any: &[&["OC: Driver ", " cannot be found!"]],
        title: "A driver of OpenCore is not in its folder", text: "The settings name a driver that is not in EFI/OC/Drivers. OpenCore usually stops there. If it goes on, it may not see the installer. Add the file, or switch the entry off.",
        settings: &["UEFI/Drivers"], fixes: &["missing:Drivers"], tries: &[],
    },
    Rule {
        id: "driverBroken", sure: Sure::Likely, any: &[&["OC: Driver ", " cannot be loaded - "], &["OC: Driver ", " cannot be started - "]],
        title: "A driver of OpenCore does not start", text: "The file is damaged, or the BIOS does not accept it. Get it again from the same version of OpenCore. HfsPlus.efi needs a processor from 2012 or later; older ones need HfsPlusLegacy.efi.",
        settings: &["UEFI/Drivers"], fixes: &[], tries: &[],
    },
    Rule {
        id: "kextMissing", sure: Sure::Certain, any: &[&["OC: Image ", " is missing for "], &["OC: Plist ", " is missing for "]],
        title: "A driver for macOS is not in its folder", text: "The settings name a driver that is not in EFI/OC/Kexts, or a wrong file inside it. Add the driver, or switch the entry off.",
        settings: &["Kernel/Add"], fixes: &["missing:Kexts"], tries: &[],
    },
    Rule {
        id: "kextRefused", sure: Sure::Likely, any: &[&["Prelink inject prepare error - "], &["OC: ", " insertion error - "], &["OCAK: Plist-only kext has "], &["OCK: Plist-only kext has "]],
        title: "The drivers could not be added to macOS", text: "The list Kernel/Add does not fit to the files. The usual reasons are a wrong ExecutablePath, or a driver above the one that it needs.",
        settings: &["Kernel/Add"], fixes: &["order"], tries: &[],
    },
    Rule {
        id: "otherSettings", sure: Sure::Likely, any: &[&["OCS: No schema for "], &["OCS: Missing key "], &["OCS: No type match for "], &["OCS: Failed to parse "]],
        title: "The settings are from another version of OpenCore", text: "OpenCore does not know some settings, or misses some. Names and kinds have to fit to the version of OpenCore.efi.",
        settings: &[], fixes: &["keys:missing", "keys:type", "keys:unknown"], tries: &[],
    },
    Rule {
        id: "installerDamaged", sure: Sure::Certain, any: &[&["OCB: Missing DMG signature, aborting"], &["OCB: DMG is not trusted, aborting"], &["OCB: DMG has been altered"]],
        title: "The macOS installer is damaged or incomplete", text: "OpenCore checks Apple's signature of the installer, and it does not fit. Make the installer drive again, so that macOS is downloaded and checked once more.",
        settings: &["Misc/Security/DmgLoading"], fixes: &[], tries: &[],
    },
    Rule {
        id: "nothingToStart", sure: Sure::Certain, any: &[&["OCB: System has no boot entries"]],
        title: "OpenCore finds nothing to start", text: "It sees neither the installer nor macOS. Check that a driver for the installer (OpenHfsPlus.efi or HfsPlus.efi) is on, that ScanPolicy is 0, that the BIOS runs the drives as AHCI, and that the installer drive was finished.",
        settings: &["UEFI/Drivers", "Misc/Security/ScanPolicy", "UEFI/APFS/EnableJumpstart"], fixes: &["scan", "hfs"], tries: &[],
    },
    Rule {
        id: "noRoom", sure: Sure::Likely, any: &[&["OCABC: Memory pool allocation failure - "]],
        title: "There is no room in the memory for macOS", text: "Settings of the BIOS are the usual reason: turn Above 4G Decoding on and CSM off, and install the newest BIOS of the maker.",
        settings: &[], fixes: &[], tries: &["pciAddresses"],
    },
    Rule {
        id: "noSlide", sure: Sure::Likely, any: &[&["OCABC: No slide values are usable!"]],
        title: "The memory is too divided for macOS", text: "OpenCore finds no free place that is large enough. Turn Above 4G Decoding on in the BIOS, take out cards that are not needed, or try the other memory settings.",
        settings: &MEMORY_SETTINGS, fixes: &[], tries: &MEMORY,
    },
    Rule {
        id: "wrongCore", sure: Sure::Certain, any: &[&[" kernel architecture is not available, aborting."]],
        title: "This macOS can't use the chosen kind of core", text: "KernelArch asks for something that this version of macOS does not have. Auto is the usual value.",
        settings: &["Kernel/Scheme/KernelArch"], fixes: &[], tries: &[],
    },
    Rule {
        id: "coreNotRead", sure: Sure::Possible, any: &[&["OC: Failed to virtualise kernel file ("], &["OCAK: Failed to determine kernel version"]],
        title: "OpenCore could not work on the core of macOS", text: "Without that, macOS starts without its drivers and usually stops at once. Make the installer drive again if this line is there at every start.",
        settings: &["Kernel/Scheme"], fixes: &[], tries: &[],
    },
    Rule {
        id: "table", sure: Sure::Possible, any: &[&["OC: Failed to find ACPI "], &["OC: Failed to add ACPI "], &["OCA: Inserted ACPI table "], &["OC: ACPI patcher failed ("], &["OC: ACPI patch (", " is borked"]],
        title: "A hardware table was not used", text: "A table in EFI/OC/ACPI is missing or damaged, or a patch found nothing to change. Tables are made for one PC: build the files on the PC that shall start with them.",
        settings: &["ACPI/Add", "ACPI/Patch"], fixes: &["missing:ACPI"], tries: &[],
    },
    Rule {
        id: "corePatch", sure: Sure::Possible, any: &[&["OCAK: [FAIL] "], &["OC: Kernel patch ", " is borked"], &["OC: Kernel patcher kernel init failure - "]],
        title: "A change to the core of macOS did not work", text: "On an AMD processor macOS needs all of its patches, and they have to know this version of macOS. On Intel it often does no harm.",
        settings: &["Kernel/Patch", "Kernel/Quirks", "Kernel/Emulate"], fixes: &[], tries: &[],
    },
    Rule {
        id: "drive", sure: Sure::Possible, any: &[&["OCJS: Failed to verify signature "], &["OCJS: Failed to load "], &["OCJS: Failed to start "], &["OCJS: ", " is blacklisted for "]],
        title: "The driver on an Apple drive was not started", text: "OpenCore refuses an APFS driver that is too old or has no valid signature, and then the drive is not in the menu. MinDate and MinVersion say how old it may be.",
        settings: &["UEFI/APFS/MinDate", "UEFI/APFS/MinVersion"], fixes: &[], tries: &["driveDriver"],
    },
    Rule {
        id: "noPictures", sure: Sure::Possible, any: &[&["OC: External interface failure, fallback to builtin - "], &["OC: Missing external GUI protocol - "], &["OCB: External interface ShowMenu failure, fallback to builtin - "]],
        title: "The start menu shows words instead of pictures", text: "The driver OpenCanopy.efi or its pictures are missing. That does no harm to the start.",
        settings: &["Misc/Boot/PickerMode", "UEFI/Drivers"], fixes: &["menu"], tries: &[],
    },
    Rule {
        id: "handOver", sure: Sure::Likely, any: &[&["OCABC: ExitBootServices failed twice - "], &["OCABC: Failed to get MapKey for ExitBootServices - "]],
        title: "The BIOS did not let go of the PC", text: "The memory was changing while macOS wanted to take over. Try ForceExitBootServices, and install the newest BIOS of the maker.",
        settings: &["Booter/Quirks/ForceExitBootServices"], fixes: &[], tries: &MEMORY,
    },
];

/// Lines of Apple's starter, which OpenCore only passes on.
const APPLE: &[Rule] = &[
    Rule {
        id: "wrongMac", sure: Sure::Certain, any: &[&["AAPL: ", "is not supported"]],
        title: "This macOS does not run on the chosen Mac model", text: "The Mac model in the settings is too old or too new for this version of macOS. Choose another version, or build the files for this one.",
        settings: &["PlatformInfo/Generic/SystemProductName"], fixes: &[], tries: &[],
    },
    Rule {
        id: "noRoomApple", sure: Sure::Likely, any: &[&["AAPL: ", "allocate runtime area"], &["AAPL: ", "Buffer Too Small"]],
        title: "There is no room in the memory for macOS", text: "Turn Above 4G Decoding on and CSM off in the BIOS, then try the other memory settings.",
        settings: &MEMORY_SETTINGS, fixes: &[], tries: &MEMORY,
    },
];

/// Reasons and drivers in a crash report.
const CRASH: &[Rule] = &[
    Rule {
        id: "crashMemory", sure: Sure::Likely, any: &[&["Invalid frame pointer"]],
        title: "The memory settings don't fit to this BIOS", text: "macOS was handed over wrongly. Try the other memory settings, one after the other.",
        settings: &MEMORY_SETTINGS, fixes: &[], tries: &MEMORY,
    },
    Rule {
        id: "crashKexts", sure: Sure::Likely, any: &[&["annot perform kext summary"]],
        title: "The list of drivers confuses macOS", text: "Check Kernel/Add: every driver below the one that it needs, none twice, and an ExecutablePath only for those that have a program.",
        settings: &["Kernel/Add"], fixes: &["order", "double"], tries: &MEMORY,
    },
    Rule {
        id: "crashCores", sure: Sure::Likely, any: &[&["max_cpus_from_firmware not yet initialized"]],
        title: "macOS can't count the cores of the processor", text: "This happens with older BIOS versions from macOS Big Sur on. The setting AvoidRuntimeDefrag has to be on.",
        settings: &["Booter/Quirks/AvoidRuntimeDefrag"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashSealed", sure: Sure::Likely, any: &[&["cckprng_int_gen"]],
        title: "The driver VirtualSMC is missing, or a table is wrong", text: "macOS needs VirtualSMC. The table SSDT-CPUR belongs only to PCs with the AMD chipsets B550 and A520.",
        settings: &["Kernel/Add", "ACPI/Add"], fixes: &["needs"], tries: &[],
    },
    Rule {
        id: "crashClock", sure: Sure::Certain, any: &[&["Wrong CD clock frequency"], &["Wrong CD Clock Frequency"]],
        title: "The graphics unit runs with another clock than macOS wants", text: "Add the start option -igfxcdc. It belongs to the driver WhateverGreen.",
        settings: &["NVRAM/Add/7C436110-AB2A-4BBB-A880-FE41995C9F82/boot-args"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashPowerIntel", sure: Sure::Likely, any: &[&["AppleIntelCPUPowerManagement"]],
        title: "macOS and the BIOS disagree about the speed of the processor", text: "Turn AppleCpuPmCfgLock on, or CFG Lock off in the BIOS. On an AMD processor turn DummyPowerManagement on instead.",
        settings: &["Kernel/Quirks/AppleCpuPmCfgLock", "Kernel/Quirks/AppleXcpmCfgLock", "Kernel/Emulate/DummyPowerManagement"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashMce", sure: Sure::Likely, any: &[&["AppleIntelMCEReporter"]],
        title: "macOS counts more than one processor", text: "The driver AppleMCEReporterDisabler helps on AMD processors and with some Mac models.",
        settings: &["Kernel/Add"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashNetwork", sure: Sure::Likely, any: &[&["AppleIntelI210Ethernet"]],
        title: "Apple's driver for the Intel network adapter crashed", text: "Known with the adapter I225-V, when its entry in DeviceProperties has the wrong place.",
        settings: &["DeviceProperties/Add"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashTable", sure: Sure::Possible, any: &[&["com.apple.driver.AppleACPIPlatform"]],
        title: "macOS crashed while it read the hardware tables", text: "Check the tables in ACPI/Add. In macOS High Sierra the setting NormalizeHeaders helps.",
        settings: &["ACPI/Add", "ACPI/Quirks/NormalizeHeaders"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashVtd", sure: Sure::Likely, any: &[&["AppleVTD"], &["IOMMU"], &["DMAR fault"]],
        title: "Intel VT-d (AppleVTD) caused a DMA fault or panic",
        text: "When VT-d is on with an Intel iGPU, enable DisableIoMapperMapping and preserve the iGPU RMRR (00:02.0) in SSDT-DMAR.aml, or turn DisableIoMapper on to disable VT-d.",
        settings: &["Kernel/Quirks/DisableIoMapperMapping", "Kernel/Quirks/DisableIoMapper", "ACPI/Add"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashCodesign", sure: Sure::Likely, any: &[&["CODESIGNING: Invalid Page"], &["bluetoothd", "Invalid Page"]],
        title: "A background service crashed with a codesigning page fault",
        text: "On macOS Tahoe 26, older SharedCacheWire builds wire non-shared-cache binaries like bluetoothd. Update SharedCacheWire so wireChunk() filters to dyld_shared_cache only.",
        settings: &["Kernel/Add"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashTahoeAudio", sure: Sure::Possible, any: &[&["AppleHDA", "not found"], &["AppleALC", "failed to route"]],
        title: "Legacy AppleHDA audio is unavailable on macOS Tahoe",
        text: "macOS Tahoe 26 removed AppleHDA. Use IOAudioHDA instead of AppleALC for onboard HD Audio.",
        settings: &["Kernel/Add"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashOpenUsb4", sure: Sure::Likely, any: &[&["OpenUSB4"], &["TBReportNodes"]],
        title: "OpenUSB4 conflicted with Thunderbolt or USB4 initialization",
        text: "OpenUSB4 is for Intel 11th Gen–Core Ultra integrated USB4 controllers and must not run alongside Apple's IOThunderboltFamily. Add -openusb4_off to boot-args to bypass it.",
        settings: &["NVRAM/Add/7C436110-AB2A-4BBB-A880-FE41995C9F82/boot-args", "Kernel/Add"], fixes: &[], tries: &[],
    },
];

/// The words of OpenCore that this crate looks for. A test finds them in the real program, so
/// a new version with other words can't go unnoticed.
pub fn known_texts() -> Vec<&'static str> {
    let stages = crate::STAGES.iter().filter(|(stage, _)| *stage != Stage::HandedOver).flat_map(|(_, texts)| texts.iter().copied());
    let more = [REFUSED.0, REFUSED.1, "OC: OpenCore ", " is loading in "];
    RULES.iter().flat_map(|rule| rule.any.iter().flat_map(|parts| parts.iter().copied())).chain(stages).chain(more).collect()
}

/// "OC: Prelinked injection Lilu.kext (Lilu) - Success"
/// OpenCore writes it at every start, with the number of ticks.
const CLOCK: &str = "OCCPU: TSC Adjust ";
const REFUSED: (&str, &str) = ("OC: ", " injection ");

fn has(text: &str, parts: &[&str]) -> bool {
    let mut rest = text;
    parts.iter().all(|part| rest.find(part).map(|at| rest = &rest[at + part.len()..]).is_some())
}

fn cause(rule: &Rule, lines: Vec<Line>) -> Cause {
    let (title, text) = (rule.title.to_owned(), rule.text.to_owned());
    Cause { id: rule.id, sure: rule.sure, title, text, lines, settings: rule.settings.to_vec(), fixes: rule.fixes.to_vec(), tries: rule.tries.to_vec() }
}

fn search<'a>(rules: &'a [Rule], lines: &'a [Line]) -> impl Iterator<Item = Cause> + 'a {
    rules.iter().filter_map(|rule| {
        let found: Vec<Line> = lines.iter().filter(|line| rule.any.iter().any(|parts| has(&line.text, parts))).take(5).cloned().collect();
        (!found.is_empty()).then(|| cause(rule, found))
    })
}

/// The drivers that OpenCore could not add.
fn refused(lines: &[Line]) -> Option<Cause> {
    let failed = |line: &&Line| {
        line.text.starts_with(REFUSED.0) && line.text.contains(REFUSED.1) && line.text.rsplit_once(" - ").is_some_and(|(_, end)| end != "Success")
    };
    let found: Vec<Line> = lines.iter().filter(failed).take(5).cloned().collect();
    let names: Vec<&str> = found.iter().filter_map(|line| line.text.split_once(REFUSED.1)?.1.split_once(" (").map(|(name, _)| name)).collect();
    (!found.is_empty()).then(|| Cause {
        id: "kextNotAdded", sure: Sure::Likely, title: "A driver was not added to macOS".into(),
        text: format!("OpenCore could not add {}. Often another driver that it needs is missing, comes after it, or is too old.", names.join(", ")),
        lines: found.clone(), settings: vec!["Kernel/Add"], fixes: vec!["order", "needs", "missing:Kexts"], tries: Vec::new(),
    })
}

/// The BIOS has set the clock of a core to another time. If the cores then don't agree, macOS waits for them for
/// ever, right after it took over. Seen on one laptop, where the driver has helped. A log that names the driver
/// already has it.
fn clocks(log: &Log) -> Option<Cause> {
    let set = |line: &&Line| line.text.split_once(CLOCK).is_some_and(|(_, by)| by.trim().parse::<u64>().is_ok_and(|by| by != 0));
    let lines: Vec<Line> = log.lines.iter().filter(set).take(1).cloned().collect();
    // The driver is only for Intel.
    if log.lines.iter().any(|line| line.text.starts_with("OCCPU:") && line.text.contains("AMD")) {
        return None;
    }
    let has_driver = log.lines.iter().any(|line| line.text.contains("CpuTscSync"));
    (log.stage >= Stage::HandedOver && !lines.is_empty() && !has_driver).then(|| Cause {
        id: "clocks", sure: Sure::Likely, title: "The clocks of the processor may not agree".into(),
        text: "The BIOS has changed the clock of a core (TSC Adjust is not 0). If the cores differ, macOS stops right after it takes over. The driver CpuTscSync.kext makes them equal.".into(),
        lines, settings: vec!["Kernel/Add"], fixes: Vec::new(), tries: Vec::new(),
    })
}

/// Drivers from others in the crash report. Those of macOS itself are often only the victims.
fn foreign(crash: &Crash) -> Option<Cause> {
    let foreign: Vec<&str> = crash.drivers.iter().map(String::as_str).filter(|name| !name.starts_with("com.apple.")).collect();
    (!foreign.is_empty()).then(|| Cause {
        id: "crashDriver", sure: Sure::Likely, title: "A driver that was added has crashed".into(),
        text: format!("These were running when macOS stopped: {}. Get their newest version, or switch them off for one start to see if macOS goes further.", foreign.join(", ")),
        lines: crash.lines.iter().filter(|line| foreign.iter().any(|name| line.text.contains(name))).take(5).cloned().collect(),
        settings: vec!["Kernel/Add"], fixes: Vec::new(), tries: Vec::new(),
    })
}

/// What a log and the crash report after it say. Both can be missing: then OpenCore did not start, or keeps no log.
pub fn diagnose(log: Option<&Log>, crash: Option<&Crash>) -> Diagnosis {
    let mut causes = Vec::new();
    let mut next = Vec::new();
    if let Some(crash) = crash {
        causes.extend(search(CRASH, &crash.lines));
        causes.extend(foreign(crash));
        if causes.is_empty() {
            causes.push(Cause {
                id: "crash", sure: Sure::Possible, title: "macOS has crashed".into(),
                text: match &crash.reason {
                    Some(reason) => format!("Its own words: {reason}"),
                    None => "The crash report has no reason that Hackbook knows.".into(),
                },
                lines: crash.lines.iter().take(5).cloned().collect(), settings: Vec::new(), fixes: Vec::new(), tries: Vec::new(),
            });
        }
    }
    let Some(log) = log else {
        if crash.is_none() {
            next.push("There is no log. If the full start logs are on in these files, OpenCore did not start at all: choose the drive in the boot menu of the PC, and turn Secure Boot and CSM off in the BIOS. Otherwise turn the start logs on, start once more and come back with the drive.".into());
        }
        let summary = if crash.is_some() { "macOS has crashed after it took over from OpenCore." } else { "Nothing is known about a start." };
        return Diagnosis { stage: None, summary: summary.into(), causes, next };
    };

    causes.extend(search(RULES, &log.lines));
    causes.extend(search(APPLE, &log.lines));
    causes.extend(refused(&log.lines));
    if crash.is_none() {
        causes.extend(clocks(log));
    }
    // Mistakes that did not hold it up are not why it stopped.
    let stopped_later = |cause: &Cause| match cause.id {
        "settingsDamaged" | "vault" | "secureBootModel" => log.stage >= Stage::Menu,
        // Only remarks: OpenCore uses its own values and goes on.
        "otherSettings" => log.stage >= Stage::Menu,
        "nothingToStart" | "secureBoot" | "installerDamaged" | "driverMissing" | "driverBroken" => log.stage >= Stage::AppleStarter,
        "wrongMac" | "noRoomApple" | "noRoom" | "handOver" => log.stage >= Stage::HandedOver,
        _ => false,
    };
    for cause in &mut causes {
        if stopped_later(cause) {
            cause.sure = Sure::Possible;
        }
    }
    let known = causes.iter().any(|cause| cause.sure < Sure::Possible);
    if !known && log.stage >= Stage::AppleStarter && crash.is_none() {
        causes.push(Cause {
            id: "stopsAtOnce", sure: Sure::Possible, title: "macOS stops right at the beginning".into(),
            text: "If the text on the screen ends at once or the PC restarts, the memory settings usually don't fit to the BIOS. If it goes on for a while, the last lines on the screen say more than this file.".into(),
            lines: log.lines.iter().rev().take(3).rev().cloned().collect(), settings: MEMORY_SETTINGS.to_vec(), fixes: Vec::new(), tries: MEMORY.to_vec(),
        });
    }
    if log.stage >= Stage::AppleStarter && crash.is_none() {
        next.push("If macOS crashed, start the PC from the same drive once more and only wait for the start menu. OpenCore then saves the crash report as a file panic-….txt.".into());
        next.push("Ask for a photo of the last lines on the screen. This file ends where macOS takes over.".into());
    }
    if log.stage == Stage::Unknown {
        next.push("Only mistakes are in this file. Turn the full start logs on, start once more and come back with the drive.".into());
    }
    if log.stage == Stage::Settings {
        next.push("Look at the last lines: the driver that OpenCore loaded last often is the one that stops it.".into());
    }
    if log.stage == Stage::Menu {
        next.push("Ask what happened in the start menu. If the keyboard did not work, look at UEFI/Input/KeySupport. If the installer was not in the list, look for the lines with \"OCB: Adding\" and \"OCB: Registering\".".into());
    }
    if log.cut {
        next.push("OpenCore ran out of room, so the end of the start is not in this file. The setting Misc/Debug/LogModules can leave parts out.".into());
    }
    causes.sort_by_key(|cause| cause.sure);
    Diagnosis { stage: Some(log.stage), summary: log.stage.words().into(), causes, next }
}
