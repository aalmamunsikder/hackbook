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

/// Whether OpenCore can save the crash reports of macOS with the settings on the drive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reports {
    /// Nobody has looked.
    #[default]
    Unknown,
    Saved,
    /// They are switched off, or the text of a crash has no list of drivers. OpenCore 1.0.8 throws a report away without
    /// the words "loaded kext" in it.
    Lost,
}

pub(crate) const MEMORY: [&str; 3] = ["otherMemorySettings", "flipVirtualMap", "pciAddresses"];
/// Only for Threadripper, where it comes first. Other PCs don't have the setting on, or need it.
pub const THREADRIPPER: &str = "fewerMemoryChanges";
/// Only for Arrow Lake, which macOS does not know. They come after the others.
const ARROW_LAKE: [&str; 2] = ["noProcessorInfo", "noIsolationTable"];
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
        id: "startRefused", sure: Sure::Certain, any: &[&["OCB: LoadImage failed - Security Violation"]],
        title: "Apple's secure start refuses this system", text: "What was chosen in the menu is not signed for the Mac model in the files. Set Misc/Security/SecureBootModel to Disabled. If it was Windows or Linux, look if Secure Boot is on in the BIOS.",
        settings: &["Misc/Security/SecureBootModel"], fixes: &[], tries: &[],
    },
    Rule {
        id: "startsItself", sure: Sure::Likely, any: &[&["OCB: StartImage failed - Already started"]],
        title: "The entry starts OpenCore again", text: "The start file of this entry is OpenCore's own, and not the one of the system. Choose the entry with the name of the system. If Windows is meant, its file EFI/Microsoft/Boot/bootmgfw.efi was replaced and needs a repair from a Windows stick. Misc/BlessOverride should be empty.",
        settings: &["Misc/BlessOverride"], fixes: &[], tries: &[],
    },
    Rule {
        id: "oldMemoryDriver", sure: Sure::Certain, any: &[&["OCABC: Found legacy AptioMemoryFix driver!"]],
        title: "An old driver from Clover is in the files", text: "AptioMemoryFix.efi does the same work as OpenRuntime.efi, and both together stop the start. Take AptioMemoryFix.efi out of EFI/OC/Drivers and out of the settings.",
        settings: &["UEFI/Drivers"], fixes: &[], tries: &[],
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
        title: "A driver of OpenCore does not start", text: "The file is damaged, or the BIOS does not accept it. Get it again from the same version of OpenCore. HfsPlus.efi needs a processor with the command RDRAND. AMD FX and A-series, and Intel up to the 3rd generation, can be without it: HfsPlusLegacy.efi runs on all of them.",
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

/// Reasons in a crash report.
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
        id: "crashClock", sure: Sure::Certain, any: &[&["Wrong CD clock frequency"], &["Wrong CD Clock Frequency"], &["Unsupported CD clock decimal frequency"]],
        title: "The graphics unit runs with another clock than macOS wants", text: "Add the start option -igfxcdc. It belongs to the driver WhateverGreen.",
        settings: &["NVRAM/Add/7C436110-AB2A-4BBB-A880-FE41995C9F82/boot-args"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashGraphicsMemory", sure: Sure::Certain, any: &[&["Unsupported ICL SKU"]],
        title: "The BIOS keeps an unusual amount of memory for the graphics", text: "Apple's driver for Ice Lake counts 60 MB wrongly. Set DVMT to 64 MB in the BIOS, or add the start option -igfxdvmt. It belongs to the driver WhateverGreen.",
        settings: &["NVRAM/Add/7C436110-AB2A-4BBB-A880-FE41995C9F82/boot-args"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashThreads", sure: Sure::Likely, any: &[&["x86_validate_topology"]],
        title: "macOS counts another number of cores than the PC has", text: "On an AMD processor the number of cores in Kernel/Patch has to be the real one, and ProvideCurrentCpuInfo has to be on. Build the files again on this very PC.",
        settings: &["Kernel/Patch", "Kernel/Quirks/ProvideCurrentCpuInfo"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashTime", sure: Sure::Likely, any: &[&["Non-monotonic time"]],
        title: "The clocks of the processor don't agree", text: "Each core of the processor counts the time by itself, and the BIOS did not set them alike. The driver CpuTscSync.kext does that on Intel processors.",
        settings: &["Kernel/Add"], fixes: &[], tries: &["clockDriver"],
    },
    Rule {
        id: "crashSystem", sure: Sure::Possible, any: &[&["initproc failed to start"], &["initproc exited"]],
        title: "macOS itself could not start", text: "The core of macOS runs, but its first program does not. Processors without AVX2 need the driver CryptexFixup from macOS 13 on. On others the installed macOS is often damaged: install it again over the old one, which keeps the files.",
        settings: &["Kernel/Add"], fixes: &[], tries: &[],
    },
    // The word in quotes is what macOS waits for.
    Rule {
        id: "waitsForSmc", sure: Sure::Likely, any: &[&["stall[", "AppleACPICPU"], &["busy timeout[", "AppleACPICPU"]],
        title: "macOS waits for a chip that only a Mac has", text: "The driver VirtualSMC plays this chip. Lilu has to be first in Kernel/Add and VirtualSMC second, both on and both new enough for this macOS. FakeSMC must not be there.",
        settings: &["Kernel/Add"], fixes: &["needs", "order"], tries: &[],
    },
];

/// Drivers in a crash report. They only count if they ran when it happened, see [`ran`]: further down
/// macOS also lists every driver that was loaded.
const CRASH_DRIVERS: &[Rule] = &[
    Rule {
        id: "crashPowerIntel", sure: Sure::Likely, any: &[&["AppleIntelCPUPowerManagement"]],
        title: "macOS and the BIOS disagree about the speed of the processor", text: "Turn AppleCpuPmCfgLock on, or CFG Lock off in the BIOS. On an AMD processor turn DummyPowerManagement on instead.",
        settings: &["Kernel/Quirks/AppleCpuPmCfgLock", "Kernel/Quirks/AppleXcpmCfgLock", "Kernel/Emulate/DummyPowerManagement"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashMce", sure: Sure::Likely, any: &[&["AppleIntelMCEReporter"]],
        title: "macOS's driver for processor errors has crashed", text: "The driver AppleIntelMCEReporter of macOS doesn't fit this processor. AppleMCEReporterDisabler.kext turns it off.",
        settings: &["Kernel/Add"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashNetwork", sure: Sure::Likely, any: &[&["AppleIntelI210Ethernet"]],
        title: "Apple's driver for the Intel network adapter crashed", text: "Known with the adapter I225-V, when its entry in DeviceProperties has the wrong place.",
        settings: &["DeviceProperties/Add"], fixes: &[], tries: &[],
    },
    Rule {
        id: "crashTable", sure: Sure::Possible, any: &[&["com.apple.driver.AppleACPIPlatform"]],
        title: "macOS crashed while it read the hardware tables", text: "Check the tables in ACPI/Add. In macOS High Sierra the setting NormalizeHeaders can help. In files that Hackbook made it can switch off changes to the tables, so look at them again after that.",
        settings: &["ACPI/Add", "ACPI/Quirks/NormalizeHeaders"], fixes: &[], tries: &[],
    },
];

/// The words of OpenCore that this crate looks for. A test finds them in the real program, so
/// a new version with other words can't go unnoticed.
pub fn known_texts() -> Vec<&'static str> {
    let stages = crate::STAGES.iter().filter(|(stage, _)| *stage != Stage::HandedOver).flat_map(|(_, texts)| texts.iter().copied());
    let more = [REFUSED.0, REFUSED.1, SKIPS, DRIVER, LOADING, SKIPPED, AFTER_DRIVERS, GOES_ON, "OC: OpenCore ", " is loading in "];
    RULES.iter().flat_map(|rule| rule.any.iter().flat_map(|parts| parts.iter().copied())).chain(stages).chain(more).collect()
}

/// OpenCore writes it at every start, with the number of ticks.
const CLOCK: &str = "OCCPU: TSC Adjust ";
/// "OC: Prelinked injection Lilu.kext (Lilu) - Success"
const REFUSED: (&str, &str) = ("OC: ", " injection ");
/// "OC: Prelinked injection skips Lilu.kext (Lilu) kext at 0 due to version ...": the driver is for another macOS.
const SKIPS: &str = "skips ";
/// "OC: Driver HfsPlus.efi at 1 () is being loaded..."
const DRIVER: &str = "OC: Driver ";
const LOADING: &str = "being loaded...";
const SKIPPED: &str = "skipped!";
/// The step after the drivers of OpenCore.
const AFTER_DRIVERS: &str = "OC: OcLoadAcpiSupport...";
/// The end of a line that begins like a mistake, but the start menu follows.
const GOES_ON: &str = ", showing picker with auxiliary";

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
        let found: Vec<Line> = lines.iter().filter(|line| rule.any.iter().any(|parts| has(&line.text, parts)) && !line.text.contains(GOES_ON)).take(5).cloned().collect();
        (!found.is_empty()).then(|| cause(rule, found))
    })
}

/// A line from the list of drivers at the end of a crash: `com.apple.driver.AppleACPIPlatform 6.1`, or shortened as in
/// `>!AACPIPlatform 6.1` and `|IOPCI!F 2.9`. On the screen it stands below the reason, and often only the list is left
/// there. It says that macOS has crashed, but not why. `line` has single spaces.
pub(crate) fn from_the_list(line: &str) -> bool {
    let small = line.to_lowercase();
    const AROUND: [&str; 6] = ["last started kext at", "last loaded kext at", "last stopped kext at", "loaded kexts:", "panic stackshot", "waiting for remote debugger"];
    if AROUND.iter().any(|words| small.contains(words)) {
        return true;
    }
    let parts: Vec<&str> = line.split(' ').collect();
    let [name, version] = parts[..] else { return false };
    let shortened = name.starts_with(['>', '|', '@', '$', '*', '&', '!']) && name.len() > 2;
    let whole = name.matches('.').count() >= 2 && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte));
    (shortened || whole) && version.starts_with(|first: char| first.is_ascii_digit())
}

/// The reason in one line that a person has read on the screen, in small or large letters. `crashed`: macOS has written
/// it because it crashed. Otherwise the name of a driver in it says nothing.
pub(crate) fn crash_of_line(line: &str, crashed: bool) -> Option<Cause> {
    let small = line.to_lowercase();
    let names = |rule: &&Rule| rule.any.iter().any(|parts| parts.iter().all(|part| small.contains(&part.to_lowercase())));
    let rule = CRASH.iter().find(names).or_else(|| CRASH_DRIVERS.iter().filter(|_| crashed && !from_the_list(line)).find(names))?;
    Some(cause(rule, vec![Line { number: 1, at: None, text: line.to_owned() }]))
}

/// The drivers that OpenCore could not add.
fn refused(lines: &[Line]) -> Option<Cause> {
    // A comment can contain " - " too, so what OpenCore skips on purpose is told by its place.
    let tried = |line: &Line| line.text.split_once(REFUSED.1).is_some_and(|(_, driver)| !driver.starts_with(SKIPS));
    let failed = |line: &&Line| line.text.starts_with(REFUSED.0) && tried(line) && line.text.rsplit_once(" - ").is_some_and(|(_, end)| end != "Success");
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

/// OpenCore writes down the model of the processor: `Model C6 Family 6`.
fn arrow_lake(log: &Log) -> bool {
    let models = [" Model B5 Family 6 ", " Model C5 Family 6 ", " Model C6 Family 6 "];
    log.lines.iter().any(|line| line.text.starts_with("OCCPU: Signature ") && models.iter().any(|model| line.text.contains(model)))
}

/// "OCCPU: Found AMD Ryzen Threadripper 3970X 32-Core Processor"
fn threadripper(log: &Log) -> bool {
    log.lines.iter().any(|line| line.text.starts_with("OCCPU:") && line.text.contains("Threadripper"))
}

/// OpenCore has begun with its drivers, or was past them.
fn drivers_begun(log: &Log) -> bool {
    log.lines.iter().any(|line| line.text.starts_with(AFTER_DRIVERS) || line.text.starts_with(DRIVER) && !line.text.ends_with(SKIPPED))
}

/// The log ends before OpenCore has loaded anything more from the drive. Seen on one laptop, whose drive loses its
/// connection again and again. A BIOS could also hang there, but nothing in the files can be to blame yet.
fn ends_early(log: &Log) -> Option<Cause> {
    (matches!(log.stage, Stage::OpenCore | Stage::Settings) && !drivers_begun(log)).then(|| Cause {
        id: "endsEarly", sure: Sure::Likely, title: "The drive may have lost its connection".into(),
        text: "The log ends before OpenCore loaded its first driver. Often a USB drive has lost its connection then. Try another USB socket directly on the PC, without a hub, and another cable if it has one. If it stops there again, try another drive.".into(),
        lines: last_lines(log), settings: Vec::new(), fixes: Vec::new(), tries: Vec::new(),
    })
}

/// The log ends while Apple's driver begins. On a processor without the command RDRAND it stops the PC right there, and
/// up to version 1.4.0 Hackbook gave it to some of them. The drive can also be gone at this moment, so nobody is sure.
fn held_by_hfs(log: &Log) -> Option<Cause> {
    let held = |line: &&Line| line.text.starts_with(DRIVER) && line.text.ends_with(LOADING) && line.text[DRIVER.len()..].starts_with("HfsPlus.efi ");
    log.lines.last().filter(held).map(|line| Cause {
        id: "oldProcessor", sure: Sure::Possible, title: "OpenCore stopped at the driver HfsPlus.efi".into(),
        text: "The log ends while this file was loaded. It needs a processor with the command RDRAND. AMD FX and A-series, and Intel up to the 3rd generation, can be without it. HfsPlusLegacy.efi does the same and runs on every processor, so exchange them.".into(),
        lines: vec![line.clone()], settings: vec!["UEFI/Drivers"], fixes: Vec::new(), tries: Vec::new(),
    })
}

fn last_lines(log: &Log) -> Vec<Line> {
    log.lines.iter().rev().take(3).rev().cloned().collect()
}

/// The reason of the crash, and the drivers that ran when it happened. Not the ones that they need.
fn ran(crash: &Crash) -> Vec<Line> {
    let named = |text: &str| crash.drivers.iter().any(|name| text.strip_prefix(name.as_str()).is_some_and(|rest| rest.starts_with('(')));
    crash.lines.iter().filter(|line| line.text.contains("panic(") || named(line.text.trim_start())).cloned().collect()
}

/// Drivers from others in the crash report. Those of macOS itself are often only the victims.
fn foreign(crash: &Crash, ran: &[Line]) -> Option<Cause> {
    let foreign: Vec<&str> = crash.drivers.iter().map(String::as_str).filter(|name| !name.starts_with("com.apple.")).collect();
    (!foreign.is_empty()).then(|| Cause {
        id: "crashDriver", sure: Sure::Likely, title: "A driver that was added has crashed".into(),
        text: format!("These were running when macOS stopped: {}. Get their newest version, or switch them off for one start to see if macOS goes further.", foreign.join(", ")),
        lines: ran.iter().filter(|line| foreign.iter().any(|name| line.text.contains(name))).take(5).cloned().collect(),
        settings: vec!["Kernel/Add"], fixes: Vec::new(), tries: Vec::new(),
    })
}

/// How an agent gets the reason of a crash into a file.
fn get_report(reports: Reports) -> &'static str {
    match reports {
        Reports::Saved => "If macOS crashed, start the PC from the same drive once more and only wait for the start menu. OpenCore then saves the crash report as a file panic-….txt.",
        Reports::Lost => "If macOS crashed: these files don't let OpenCore save crash reports. Set Kernel/Quirks/PanicNoKextDump to false and Misc/Debug/ApplePanic to true, and let macOS crash once more. Then start from the same drive again and only wait for the start menu. OpenCore saves the crash report as a file panic-….txt.",
        Reports::Unknown => "If macOS crashed, start the PC from the same drive once more and only wait for the start menu. OpenCore then saves the crash report as a file panic-….txt. This needs Misc/Debug/ApplePanic on and Kernel/Quirks/PanicNoKextDump off since before the crash.",
    }
}

/// What a log and the crash report after it say. Both can be missing: then OpenCore did not start, or keeps no log.
pub fn diagnose(log: Option<&Log>, crash: Option<&Crash>) -> Diagnosis {
    diagnose_with(log, crash, Reports::Unknown)
}

/// The same, if the settings on the drive are known.
pub fn diagnose_with(log: Option<&Log>, crash: Option<&Crash>, reports: Reports) -> Diagnosis {
    let mut causes = Vec::new();
    let mut next = Vec::new();
    if let Some(crash) = crash {
        causes.extend(search(CRASH, &crash.lines));
        let ran = ran(crash);
        causes.extend(search(CRASH_DRIVERS, &ran));
        causes.extend(foreign(crash, &ran));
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
        causes.sort_by_key(|cause| cause.sure);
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
        // The menu can come back, and only then the drive is gone.
        "nothingToStart" => log.stage >= Stage::Chosen,
        "secureBoot" | "installerDamaged" | "driverMissing" | "driverBroken" => log.stage >= Stage::AppleStarter,
        "wrongMac" | "noRoomApple" | "noRoom" | "handOver" => log.stage >= Stage::HandedOver,
        _ => false,
    };
    for cause in &mut causes {
        if stopped_later(cause) {
            cause.sure = Sure::Possible;
        }
    }
    causes.extend(held_by_hfs(log).filter(|_| crash.is_none()));
    let mut known = causes.iter().any(|cause| cause.sure < Sure::Possible);
    if let Some(cause) = ends_early(log).filter(|_| !known && crash.is_none()) {
        causes.push(cause);
        known = true;
    }
    if !known && log.stage >= Stage::AppleStarter && crash.is_none() {
        // From here on a good start and a stopped one leave the same log.
        let (title, text) = if log.stage.can_be_good() {
            ("If macOS stopped right at the beginning", "This file can't show if macOS stopped at all. Only if the text on the screen ended at once or the PC restarted: then the memory settings usually don't fit to the BIOS. If it went on for a while, the last lines on the screen say more than this file.")
        } else {
            ("macOS stops right at the beginning", "If the text on the screen ends at once or the PC restarts, the memory settings usually don't fit to the BIOS. If it goes on for a while, the last lines on the screen say more than this file.")
        };
        causes.push(Cause {
            id: "stopsAtOnce", sure: Sure::Possible, title: title.into(), text: text.into(),
            lines: last_lines(log), settings: MEMORY_SETTINGS.to_vec(), fixes: Vec::new(), tries: MEMORY.to_vec(),
        });
    }
    if arrow_lake(log) {
        for cause in causes.iter_mut().filter(|cause| cause.tries == MEMORY) {
            cause.tries.extend(ARROW_LAKE);
        }
    }
    if threadripper(log) {
        for cause in causes.iter_mut().filter(|cause| cause.tries.starts_with(&MEMORY)) {
            cause.tries.insert(0, THREADRIPPER);
        }
    }
    if log.stage >= Stage::AppleStarter && crash.is_none() {
        if log.stage.can_be_good() {
            next.push("Ask the person first: did the list of languages, the installer or macOS appear? Then this start was good. Change nothing.".into());
        }
        next.push(get_report(reports).into());
        next.push("Ask for a photo of the last lines on the screen. This file ends where macOS takes over.".into());
    }
    if log.stage == Stage::Unknown {
        next.push("Only mistakes are in this file. Turn the full start logs on, start once more and come back with the drive.".into());
    }
    let driver = log.lines.iter().rev().filter(|line| line.text.ends_with(LOADING)).find_map(|line| line.text.strip_prefix(DRIVER)?.split(" at ").next());
    if let Some(driver) = driver.filter(|_| log.stage == Stage::Settings) {
        next.push(format!("The driver that OpenCore loaded last often is the one that stops it. Here it was {driver}."));
    }
    if log.another_system() {
        next.push("This start says nothing about macOS. Look at an older one, or ask the person to choose macOS or its installer in the start menu and to come back with the drive.".into());
    }
    if log.stage == Stage::Menu {
        next.push("Ask what happened in the start menu. If the keyboard did not work, look at UEFI/Input/KeySupport. If the installer was not in the list, look for the lines with \"OCB: Adding\" and \"OCB: Registering\".".into());
    }
    if log.cut {
        next.push("OpenCore ran out of room, so the end of the start is not in this file. The setting Misc/Debug/LogModules can leave parts out.".into());
    }
    causes.sort_by_key(|cause| cause.sure);
    let summary = match &log.chosen {
        Some(chosen) if log.another_system() => format!("{chosen} was chosen in the start menu, and not macOS."),
        _ => log.stage.words().into(),
    };
    Diagnosis { stage: Some(log.stage), summary, causes, next }
}
