use crate::seen::*;
use crate::{diagnose, Diagnosis, Log};

const OVER: &str = "00:000 00:000 OC: Starting OpenCore...\n05:000 04:900 OCB: Should boot from 1. Install macOS Sequoia (T:2|F:0|G:0|E:1|DEF:0)\n08:000 01:000 AAPL: [EB|#LOG:EXITBS:START] 2026-12-23T10:15:08\n";
const CHANGES: [&str; 6] = ["otherMemorySettings", "flipVirtualMap", "noProcessorInfo", "noIsolationTable", "pciAddresses", "clockDriver"];

fn log(more: &str) -> Diagnosis {
    diagnose(Some(&Log::read([more, OVER].concat().as_bytes(), &[]).unwrap()), None)
}

fn facts(vain: &[&str]) -> Facts {
    Facts { changes: CHANGES.to_vec(), vain: vain.iter().map(|&id| id.to_owned()).collect(), ..Facts::default() }
}

fn ids(answer: &Answer) -> Vec<&'static str> {
    answer.steps.iter().map(|step| step.id).collect()
}

fn steps(seen: Seen, line: &str, facts: &Facts) -> Vec<&'static str> {
    ids(&answer(seen, line, &[], &log(""), facts))
}

#[test]
fn every_picture_has_a_name_and_something_to_try() {
    for (seen, name) in Seen::ALL.into_iter().zip(Seen::NAMES) {
        assert_eq!((seen.name(), Seen::of(name)), (name, Some(seen)));
        let found = answer(seen, "", &[], &log(""), &facts(&[]));
        assert!(!found.steps.is_empty() && found.reason.is_none(), "{name}");
        assert!(found.steps.iter().all(|step| step.source.starts_with("https://") && step.about.ends_with('.')), "{name}");
    }
    assert_eq!(Seen::of("nothing"), None);
}

#[test]
fn the_end_of_boot_services_is_about_the_memory() {
    assert_eq!(steps(Seen::Exitbs, "", &facts(&[])), ["otherMemorySettings", "flipVirtualMap", "above4g", "csmOff"]);
    assert_eq!(steps(Seen::Exitbs, "", &facts(&["otherMemorySettings"]))[0], "flipVirtualMap");
    // The driver for the clocks comes first, if the log shows them and the files don't have it.
    let clocks = log("00:002 00:001 OCCPU: TSC Adjust 18446744073533302235\n");
    assert_eq!(answer(Seen::Exitbs, "", &[], &clocks, &facts(&[])).steps[0].id, "clockDriver");
    let there = Facts { changes: vec!["otherMemorySettings"], ..Facts::default() };
    assert_eq!(answer(Seen::Exitbs, "", &[], &clocks, &there).steps[0].id, "otherMemorySettings");
    // Only Arrow Lake gets its two.
    let arrow = log("00:012 00:001 OCCPU: Signature C0662 Stepping 2 Model C6 Family 6 Type 0 ExtModel C ExtFamily 0 uCode 118 CPUID MAX (23/80000008)\n");
    assert_eq!(ids(&answer(Seen::Exitbs, "", &[], &arrow, &facts(&[])))[2..4], ["noProcessorInfo", "noIsolationTable"]);
}

/// `npci` and Above 4G Decoding must never be on together.
#[test]
fn the_setting_and_the_start_option_never_meet() {
    let line = "[ PCI configuration begin ]";
    assert_eq!(steps(Seen::Stopped, line, &facts(&[]))[0], "above4g");
    for vain in [&[][..], &["above4g"], &["above4g", "csmOff", "unplug"], &["above4g:missing"], &["above4g:missing", "above4g"]] {
        let found = steps(Seen::Stopped, line, &facts(vain));
        assert_eq!(found.contains(&"pciAddresses"), vain.contains(&"above4g:missing"), "{vain:?}");
        assert!(!(found.contains(&"pciAddresses") && found.contains(&"above4g")), "{vain:?}");
    }
    let there = Facts { npci: true, changes: Vec::new(), ..Facts::default() };
    for seen in Seen::ALL {
        assert!(!steps(seen, line, &there).contains(&"above4g"), "{seen:?}");
    }
}

#[test]
fn only_what_fits_the_pc() {
    assert_eq!(steps(Seen::Root, "", &facts(&[])), ["usbSocket", "xhciHandoff"]);
    assert_eq!(steps(Seen::Circle, "", &facts(&["usbSocket"])), ["xhciHandoff"]);
    assert_eq!(steps(Seen::Circle, "", &Facts { inside: true, ..facts(&[]) }), ["driveMode"]);
    // Ports that the person has chosen can be the reason, but not for a drive inside the PC.
    let chosen = Facts { usb_by_hand: true, ..facts(&[]) };
    assert_eq!(steps(Seen::Root, "", &chosen), ["usbSocket", "automaticUsb", "xhciHandoff"]);
    assert_eq!(steps(Seen::Root, "", &Facts { inside: true, ..chosen }), ["driveMode"]);
    assert_eq!(steps(Seen::Black, "", &facts(&[])), ["otherOutput"]);
    let intel = Facts { laptop: Some(true), changes: vec!["nextPlatformId"], ..Facts::default() };
    assert_eq!(steps(Seen::Black, "", &intel), ["nextPlatformId"]);
    // The text is on already, so only a film helps.
    assert_eq!(steps(Seen::Bar, "", &facts(&[])), ["filmScreen"]);
    assert_eq!(steps(Seen::Bar, "", &Facts { changes: vec!["showStartText"], ..Facts::default() })[0], "showStartText");
    // Files that nobody can change leave what the person can do.
    assert_eq!(steps(Seen::Exitbs, "", &Facts::default()), ["above4g", "csmOff"]);
}

#[test]
fn the_typed_line_counts_more_than_the_picture() {
    let to = |seen, line: &str| answer(seen, line, &[], &log(""), &facts(&[])).stop;
    assert_eq!(to(Seen::Stopped, "Still waiting for root device"), Stop::Drive);
    assert_eq!(to(Seen::Restarted, "[EB|#LOG:EXITBS:START] 2026"), Stop::HandOver);
    assert_eq!(to(Seen::Stopped, "PCI Start Configuration"), Stop::Parts);
    assert_eq!(to(Seen::Stopped, "IOConsoleUsers: gIOScreenLockState 3"), Stop::Black);
    assert_eq!(to(Seen::Stopped, "something else"), Stop::Running);
    assert_eq!(steps(Seen::Stopped, "Forcing CS_RUNTIME for entitlement: com.apple.x", &facts(&[])), ["wait"]);
    // The words after panic are not where it stopped.
    assert_eq!(to(Seen::Panic, "panic(cpu 0 caller 0x1): waiting for root device"), Stop::Panic);
    assert_eq!(to(Seen::Stopped, "panic(cpu 0 caller 0x1): something new"), Stop::Panic);
}

#[test]
fn a_typed_crash_goes_through_the_rules_for_crashes() {
    let of = |seen, line: &str| answer(seen, line, &[], &log(""), &facts(&[]));
    let memory = of(Seen::Panic, "PANIC(cpu 0 caller 0x1): invalid FRAME pointer");
    assert_eq!((memory.reason.as_ref().unwrap().id, ids(&memory)), ("crashMemory", vec!["otherMemorySettings", "flipVirtualMap"]));
    assert_eq!(of(Seen::Panic, "panic: Wrong CD Clock Frequency").reason.unwrap().id, "crashClock");
    assert_eq!(of(Seen::Stopped, "max_cpus_from_firmware not yet initialized").reason.unwrap().id, "crashCores");
    // The name of a driver only counts in the text of a crash.
    let named = "AppleIntelMCEReporter: started";
    assert!(of(Seen::Stopped, named).reason.is_none() && of(Seen::Panic, named).reason.is_some());
    // Lines that name the reason without a crash.
    for (line, id) in [
        ("kextd stall[0], (60s): 'AppleACPICPU'", "waitsForSmc"),
        ("IOKit Daemon (kernelmanagerd) stall[0], (60s): 'AppleACPICPU'", "waitsForSmc"),
        ("busy timeout[0], (60s): 'AppleACPICPU'", "waitsForSmc"),
        ("x86_validate_topology() 16 threads but 12 registered from MADT", "crashThreads"),
        ("initproc exited -- exit reason namespace 6 subcode 0x1", "crashSystem"),
        ("Non-monotonic time: invoke at 0x1", "crashTime"),
        ("Unsupported ICL SKU", "crashGraphicsMemory"),
        ("Unsupported CD clock decimal frequency 0x137", "crashClock"),
    ] {
        assert_eq!(of(Seen::Stopped, line).reason.map(|cause| cause.id), Some(id), "{line}");
    }
    assert!(of(Seen::Stopped, "busy timeout[0], (60s): 'IOSCSIPeripheral'").reason.is_none());
    // Without a known reason nothing more is guessed.
    let other = of(Seen::Panic, "panic(cpu 0 caller 0x1): something new");
    assert!(other.reason.is_none() && other.steps.is_empty());
    assert_eq!(steps(Seen::Panic, " ", &facts(&[])), ["typeLine"]);
    // The one change for Threadripper comes first, if the files have it.
    let amd = Facts { changes: vec!["fewerMemoryChanges", "otherMemorySettings"], ..Facts::default() };
    assert_eq!(steps(Seen::Panic, "panic(cpu 0 caller 0x1): Invalid frame pointer", &amd), ["fewerMemoryChanges", "otherMemorySettings"]);
}

/// The line with the reason has often left the screen, so the file comes first.
#[test]
fn the_crash_report_comes_before_typing() {
    let saved = Facts { reports: true, ..facts(&[]) };
    assert_eq!(steps(Seen::Panic, "", &saved), ["crashReport", "typeLine"]);
    // A line without a known reason still leads to the file.
    assert_eq!(steps(Seen::Panic, "panic(cpu 0 caller 0x1): something new", &saved), ["crashReport"]);
    // Files that lose the report have to be changed first.
    let lost = Facts { changes: vec!["saveReport"], ..Facts::default() };
    assert_eq!(steps(Seen::Panic, "", &lost), ["saveReport", "typeLine"]);
    // There was none on the drive.
    assert_eq!(steps(Seen::Panic, "", &Facts { vain: vec!["crashReport".into()], ..saved }), ["typeLine"]);
}

/// The screen is full of the names of all drivers after a crash. None of them is to blame for that.
#[test]
fn a_line_from_the_list_of_drivers_is_no_reason() {
    for line in [">!AACPIPlatform 6.1", "|IOPCI!F 2.9", "@kec.Libm 1", "com.apple.driver.AppleIntelMCEReporter\t115", "as.vit9696.WhateverGreen 1.6.7", "last started kext at 3453645123: com.apple.driver.AppleIntelMCEReporter 115", "** In Memory Panic Stackshot Succeeded ** Bytes Traced 12", "Waiting for remote debugger connection."] {
        let found = answer(Seen::Stopped, line, &[], &log(""), &Facts { reports: true, ..facts(&[]) });
        assert_eq!((found.stop, found.reason.is_none(), ids(&found)[0]), (Stop::Panic, true, "crashReport"), "{line}");
    }
    // Below the backtrace it stands with its place, and there it counts.
    let ran = "com.apple.driver.AppleIntelMCEReporter(115.0)[01234567-89AB-CDEF-0123-456789ABCDEF]@0xffffff80->0xffffff81";
    assert_eq!(answer(Seen::Panic, ran, &[], &log(""), &facts(&[])).reason.unwrap().id, "crashMce");
    for other in ["using 16384 buffer", "[ PCI configuration begin ]", "IOAPIC: Version"] {
        assert_ne!(answer(Seen::Stopped, other, &[], &log(""), &facts(&[])).stop, Stop::Panic, "{other}");
    }
}

#[test]
fn a_typed_line_is_short_and_has_no_serial_numbers() {
    assert_eq!(clean("  Still \u{1b}[2J waiting\n for\troot ", &[]), "Still [2J waiting for root");
    assert_eq!(clean("SSN C02UNKNOWN77 here", &["C02Unknown77".into()]), "SSN [hidden] here");
    assert_eq!(clean(&"\u{e9}".repeat(5000), &[]).chars().count(), 300);
}

#[test]
fn two_pictures_can_say_if_macos_came_further() {
    use Seen::{Black, Exitbs, Panic, Root, Stopped};
    assert_eq!(further((Exitbs, ""), (Exitbs, "[EB|#LOG:EXITBS:START]")), Some(false));
    assert_eq!(further((Exitbs, ""), (Root, "")), Some(true));
    assert_eq!(further((Root, ""), (Exitbs, "")), Some(false));
    assert_eq!(further((Root, ""), (Seen::Circle, "")), Some(false));
    // Nobody but the person knows.
    for (before, now) in [((Stopped, ""), (Stopped, "")), ((Stopped, "one"), (Stopped, "two")), ((Exitbs, ""), (Black, "")), ((Panic, ""), (Root, ""))] {
        assert_eq!(further(before, now), None, "{before:?} {now:?}");
    }
    assert_eq!(further((Stopped, "one"), (Stopped, "one")), Some(false));
}
