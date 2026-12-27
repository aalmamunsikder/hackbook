use super::*;

const START: &str = "\
00:000 00:000 OC: Starting OpenCore...
00:004 00:004 OC: Booter path - \\EFI\\OC\\OpenCore.efi
00:010 00:006 OC: Loaded configuration of 39184 bytes
00:012 00:002 OC: OpenCore DBG-108-2025-12-01 is loading in Optional mode (0/0)...
00:050 00:038 OC: Got 3 drivers
00:060 00:010 OC: Driver OpenRuntime.efi at 0 is successfully loaded!
00:070 00:010 OC: Setting SSN C02TEST12345
00:071 00:001 OC: Setting MLB C02TESTBOARD67890
00:072 00:001 OC: Setting ROM 11:22:33:44:55:66
00:073 00:001 OC: Setting system-id 01234567-89AB-CDEF-0123-456789ABCDEF
00:080 00:007 OCB: Registering entry EFI [Internal] (T:8|F:0|G:0|E:0|B:0) - PciRoot(0x0)/Pci(0x1D,0x0)/HD(1,GPT,AAAAAAAA-1111-2222-3333-BBBBBBBBBBBB,0x800)
00:081 00:001 OCB: Again AAAAAAAA-1111-2222-3333-BBBBBBBBBBBB and MAC(00aabbccddee,0x1) and 00-AA-BB-CC-DD-EE
00:090 00:009 OC: Setting NVRAM 4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102:ROM - ignored, exists
00:100 00:010 OCB: Showing menu...
";
const CHOSEN: &str = "05:000 04:900 OCB: Should boot from 2. Install macOS Sequoia (T:2|F:0|G:0|E:1|DEF:0)\n";
const WINDOWS: &str = "05:000 04:900 OCB: Should boot from 1. Windows (T:32|F:0|G:0|E:0|DEF:0)\n";
const STARTER: &str = "05:500 00:500 AAPL: #[EB|LOG:INIT] 2026-12-23T10:15:05\n";
const KERNEL: &str = "07:000 01:500 OC: Prelinked status - Success\n07:010 00:010 OC: Prelinked injection Lilu.kext (Lilu) - Success\n";
const OVER: &str = "08:000 01:000 AAPL: [EB|#LOG:EXITBS:START] 2026-12-23T10:15:08\n";

fn log(parts: &[&str]) -> Log {
    // OpenCore writes the whole buffer, so zeros follow.
    let mut bytes = parts.concat().into_bytes();
    bytes.resize(256 << 10, 0);
    Log::read(&bytes, &[]).unwrap()
}

fn ids(diagnosis: &Diagnosis) -> Vec<&'static str> {
    diagnosis.causes.iter().map(|cause| cause.id).collect()
}

#[test]
fn only_files_of_opencore_have_a_kind() {
    assert_eq!(file_kind("opencore-2026-12-23-101500.txt"), Some((FileKind::Start, "2026-12-23 10:15:00".into())));
    assert_eq!(file_kind("PANIC-2026-12-23-101500.TXT"), Some((FileKind::Crash, "2026-12-23 10:15:00".into())));
    for other in ["opencore.txt", "opencore-2026-12-23.txt", "opencore-2026-12-23-10150é.txt", "opencore-2026-12-23-101500.txt.bak", "notes.txt", "panic--.txt", ""] {
        assert_eq!(file_kind(other), None, "{other}");
    }
}

#[test]
fn how_far_a_start_came() {
    let begin = START.split_inclusive('\n').next().unwrap();
    let settings = START.replace("00:100 00:010 OCB: Showing menu...\n", "");
    let again = "06:000 01:000 OCB: Showing menu...\n";
    for (parts, stage) in [
        (vec![begin], Stage::OpenCore),
        (vec![settings.as_str()], Stage::Settings),
        (vec![START], Stage::Menu),
        (vec![START, CHOSEN], Stage::Chosen),
        (vec![START, CHOSEN, STARTER], Stage::AppleStarter),
        (vec![START, CHOSEN, STARTER, KERNEL], Stage::Kernel),
        (vec![START, CHOSEN, STARTER, KERNEL, OVER], Stage::HandedOver),
        (vec![START, CHOSEN, STARTER, again], Stage::Menu),
        (vec!["00:010 00:010 OCS: Missing key Foo, context <Bar>!\n"], Stage::Unknown),
    ] {
        assert_eq!(log(&parts).stage, stage);
    }
    let whole = log(&[START, CHOSEN, STARTER]);
    assert_eq!((whole.opencore.as_deref(), whole.chosen.as_deref(), whole.cut), (Some("1.0.8"), Some("Install macOS Sequoia"), false));
    assert_eq!((whole.lines[2].number, whole.lines[2].at), (3, Some(10)));
    let long = START.repeat((256 << 10) / START.len() + 1);
    assert!(Log::read(&long.as_bytes()[..256 << 10], &[]).unwrap().cut);
}

#[test]
fn nothing_personal_is_left() {
    let all = |log: &Log| log.lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>().join("\n");
    let text = all(&log(&[START]));
    for private in ["C02TEST", "C02TESTBOARD", "11:22:33", "01234567-89AB", "AAAAAAAA-1111", "00aabbccddee", "00-AA-BB"] {
        assert!(!text.contains(private), "{private} in {text}");
    }
    // The same drive keeps the same name, and names of settings stay.
    assert_eq!(text.matches("GUID-1").count(), 2);
    assert!(text.contains("4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102:ROM"));
    // What is known as private goes away wherever it is, in large and small letters.
    let bytes = b"00:001 00:001 XX: a c02unknown77 b C02UNKNOWN77\n";
    let found = Log::read(bytes, &["C02Unknown77".into(), String::new(), "a".into()]).unwrap();
    assert_eq!(all(&found), "XX: a [hidden] b [hidden]");
    let crash = Crash::read(b"panic(cpu 0 caller 0x1): \"x c02unknown77\"\n", &["C02Unknown77".into()]).unwrap();
    assert!(!format!("{crash:?}").to_lowercase().contains("unknown77"));
    // Numbers from the PC's own memory are in no settings file, and can have spaces in them.
    for (before, number) in [("MLB from NVRAM took precedence: ", "C02OLDBOARD1234XX"), ("SSN from NVRAM took precedence: ", "C02OLDNUMBER1"), ("Failed to copy SMBIOS product serial ", "To be 77 filled"), ("Failed to copy SMBIOS board serial ", "ABC 123")] {
        let line = format!("00:001 00:001 OCSMB: {before}{number}\n");
        assert_eq!(all(&Log::read(line.as_bytes(), &[]).unwrap()), format!("OCSMB: {before}[hidden]"));
    }
    // Nothing that changes a terminal.
    assert_eq!(all(&Log::read(b"00:001 00:001 XX: \x1b[2Jred\x07\n", &[]).unwrap()), "XX: [2Jred");
}

#[test]
fn strange_files_do_no_harm() {
    assert_eq!(Log::read(b"", &[]), None);
    assert_eq!(Log::read(b"Hello\nWorld", &[]), None);
    assert_eq!(Log::read(&[0; 1000], &[]), None);
    assert_eq!(Crash::read(b"Hello", &[]), None);
    for bytes in ["99999999999999999999:000 00:000 XX: a", "00:0é0 00:000 a", "00:001 00:001", "é00:001 00:001 é", "00:001 00:001 Setting SSN é", "00:001 00:001 MAC("] {
        let _ = Log::read(bytes.as_bytes(), &["éééééé".into()]);
    }
    let _ = Log::read(&[b"00:001 00:001 ".as_slice(), &[0xff, 0xfe, 0xc3]].concat(), &[]);
}

#[test]
fn every_mistake_that_opencore_writes_is_explained() {
    let line = |text: &str| format!("00:200 00:100 {text}\n");
    for (text, id) in [
        ("OC: Failed to parse configuration!", "settingsDamaged"),
        ("OC: Configuration requires vault but no vault provided!", "vault"),
        ("OCB: Apple Secure Boot prohibits this boot entry, enforcing!", "secureBoot"),
        ("OCABC: Incompatible OpenRuntime r17, require r18", "runtime"),
        ("OC: Driver HfsPlus.efi at 1 cannot be found!", "driverMissing"),
        ("OC: Driver HfsPlus.efi at 1 cannot be loaded - Unsupported!", "driverBroken"),
        ("OC: Image Contents\\MacOS\\Lilu is missing for kext Lilu.kext (Lilu)", "kextMissing"),
        ("OC: Prelinked injection WhateverGreen.kext (WhateverGreen) - Not Found", "kextNotAdded"),
        ("OCS: No schema for OldThing at 2 index, context <Quirks>!", "otherSettings"),
        ("OCB: DMG is not trusted, aborting", "installerDamaged"),
        ("OCB: System has no boot entries", "nothingToStart"),
        ("OCABC: No slide values are usable! Use custom slide!", "noSlide"),
        ("OCABC: ExitBootServices failed twice - Invalid Parameter", "handOver"),
    ] {
        let found = diagnose(Some(&log(&["00:000 00:000 OC: Starting OpenCore...\n", &line(text)])), None);
        assert_eq!(ids(&found), [id], "{text}");
        let cause = &found.causes[0];
        assert_eq!(cause.lines.len(), 1);
        assert!(cause.sure < Sure::Possible, "{id}");
    }
    // A comment with a line in it.
    let commented = diagnose(Some(&log(&[START, &line("OC: Prelinked injection Foo.kext (Foo - for Big Sur) - Not Found")])), None);
    assert_eq!(ids(&commented), ["kextNotAdded"]);
    assert!(commented.causes[0].text.contains("could not add Foo.kext."));
    // Success is not a mistake.
    assert!(ids(&diagnose(Some(&log(&[START, KERNEL])), None)).iter().all(|id| *id == "stopsAtOnce"));
}

/// A driver that is missing is not why macOS stopped, if macOS was started.
#[test]
fn what_did_not_stop_it_comes_later() {
    let missing = "00:065 00:001 OC: Driver Old.efi at 1 cannot be found!\n";
    let early = diagnose(Some(&log(&[START, missing])), None);
    assert_eq!(early.causes[0].sure, Sure::Certain);
    let late = diagnose(Some(&log(&[missing, START, CHOSEN, STARTER, KERNEL, OVER])), None);
    assert_eq!(ids(&late), ["driverMissing", "stopsAtOnce"]);
    assert!(late.causes.iter().all(|cause| cause.sure == Sure::Possible));
    assert_eq!(late.causes[1].tries, ["otherMemorySettings", "flipVirtualMap", "pciAddresses"]);
    assert!(late.next.iter().any(|next| next.contains("panic-")));
}

/// Two changes are only for Arrow Lake. The log names the model of the processor.
#[test]
fn arrow_lake_has_two_more_tries() {
    let tries = |model: &str, line: &str| {
        let processor = format!("00:012 00:001 OCCPU: Signature C0662 Stepping 2 Model {model} Family 6 Type 0 ExtModel C ExtFamily 0 uCode 118 CPUID MAX (23/80000008)\n");
        diagnose(Some(&log(&[START, &processor, CHOSEN, STARTER, KERNEL, line])), None).causes[0].tries.clone()
    };
    for line in ["", "00:200 00:100 OCABC: ExitBootServices failed twice - Invalid Parameter\n"] {
        assert_eq!(tries("C6", line)[3..], ["noProcessorInfo", "noIsolationTable"]);
        assert_eq!(tries("BF", line).len(), 3);
    }
}

/// On every other PC this change does nothing, or stops the start.
#[test]
fn only_threadripper_gets_fewer_changes_to_the_memory() {
    let tries = |processor: &str| diagnose(Some(&log(&[START, &format!("00:012 00:001 OCCPU: Found {processor}\n"), CHOSEN, STARTER, KERNEL, OVER])), None).causes[0].tries.clone();
    assert_eq!(tries("AMD Ryzen Threadripper 3970X 32-Core Processor")[..2], ["fewerMemoryChanges", "otherMemorySettings"]);
    for other in ["AMD Ryzen 7 5800X 8-Core Processor", "Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz"] {
        assert_eq!(tries(other)[0], "otherMemorySettings", "{other}");
    }
}

/// The log of a good start ends at the same line, so nobody may be told that macOS stopped.
#[test]
fn a_good_start_is_not_called_a_stop() {
    let over = diagnose(Some(&log(&[START, CHOSEN, STARTER, KERNEL, OVER])), None);
    assert!(over.next[0].contains("installer or macOS appear?") && over.next[0].contains("Change nothing."), "{:?}", over.next);
    assert!(over.summary.contains("can have gone well") && over.causes[0].title.starts_with("If macOS stopped"), "{over:?}");
    let clocks = diagnose(Some(&log(&[START, "00:002 00:001 OCCPU: TSC Adjust 18446744073533302235\n", CHOSEN, STARTER, KERNEL, OVER])), None);
    assert!(clocks.next[0].contains("Change nothing."));
    // Apple's starter alone never shows an installer.
    let early = diagnose(Some(&log(&[START, CHOSEN, STARTER])), None);
    assert!(early.causes[0].title == "macOS stops right at the beginning" && !early.next[0].contains("Change nothing."), "{early:?}");
}

/// OpenCore saves nothing with the settings that Hackbook had until version 1.4.0.
#[test]
fn the_way_to_a_crash_report_fits_the_files() {
    let start = log(&[START, CHOSEN, STARTER, KERNEL, OVER]);
    let way = |reports| diagnose_with(Some(&start), None, reports).next.into_iter().find(|next| next.contains("panic-")).unwrap();
    assert!(!way(Reports::Saved).contains("PanicNoKextDump"));
    assert!(way(Reports::Lost).contains("Set Kernel/Quirks/PanicNoKextDump to false and Misc/Debug/ApplePanic to true, and let macOS crash once more"));
    assert!(way(Reports::Unknown).contains("PanicNoKextDump off since before the crash"));
}

/// A driver for another macOS is left out, and the menu comes with its hidden entries. Nothing is wrong with that.
#[test]
fn what_opencore_does_on_purpose_is_no_mistake() {
    for kind in ["", " force"] {
        let skips = format!("00:090 00:001 OC: Prelinked{kind} injection skips Foo.kext (Foo - for Big Sur) kext at 3 due to version 200000 <= 240000 <= 209999\n");
        assert_eq!(ids(&diagnose(Some(&log(&[START, &skips])), None)), [""; 0]);
    }
    let menu = "00:100 00:010 OCB: Showing menu...\n";
    let before = START.replace(menu, "");
    assert_eq!(ids(&diagnose(Some(&log(&[&before, "00:095 00:001 OCB: System has no boot entries, showing picker with auxiliary\n", menu])), None)), [""; 0]);
    // The drive can also go while the menu is there.
    let nothing = "00:200 00:100 OCB: System has no boot entries\n";
    let gone = diagnose(Some(&log(&[START, nothing])), None);
    assert_eq!((gone.causes[0].id, gone.causes[0].sure), ("nothingToStart", Sure::Certain));
    let later = diagnose(Some(&log(&[START, nothing, CHOSEN])), None);
    assert_eq!((later.causes[0].id, later.causes[0].sure), ("nothingToStart", Sure::Possible));
}

/// The USB drive has lost its connection. Nothing else was loaded from it, so no driver is to blame.
#[test]
fn a_log_that_ends_before_the_first_driver_is_about_the_drive() {
    const SHORT: &str = "\
00:000 00:000 OC: Starting OpenCore...
00:000 00:000 OC: OcMiscEarlyInit...
00:020 00:020 OC: Loaded configuration of 39184 bytes
00:021 00:001 OC: Got 4 drivers
00:065 00:044 OCCPU: MP services Pkg 1 Cores 4 Threads 8 - Success
";
    let found = diagnose(Some(&log(&[SHORT])), None);
    assert_eq!((found.stage, ids(&found), found.causes[0].sure), (Some(Stage::Settings), vec!["endsEarly"], Sure::Likely));
    assert!(["cable", "hub", "another drive"].iter().all(|word| found.causes[0].text.contains(word)), "{}", found.causes[0].text);
    assert!(found.causes[0].lines.last().unwrap().text.contains("MP services") && found.next.is_empty(), "{:?}", found.next);
    let begin = diagnose(Some(&log(&["00:000 00:000 OC: Starting OpenCore...\n"])), None);
    assert_eq!(ids(&begin), ["endsEarly"]);
    // A driver that is switched off was not loaded either.
    let off = "00:300 00:001 OC: Driver Old.efi at 0 (x) is skipped!\n";
    assert_eq!(ids(&diagnose(Some(&log(&[SHORT, off])), None)), ["endsEarly"]);
    // What the log names is the reason, and not the drive.
    let vault = "00:066 00:001 OC: Configuration requires vault but no vault provided!\n";
    assert_eq!(ids(&diagnose(Some(&log(&[SHORT, vault])), None)), ["vault"]);
    // From here on it can be a driver, and it has a name.
    let driver = "00:400 00:100 OC: Driver HfsPlus.efi at 1 () is being loaded...\n";
    let held = diagnose(Some(&log(&[SHORT, off, driver])), None);
    assert!(held.next.len() == 1 && held.next[0].contains("HfsPlus.efi"), "{held:?}");
    // Processors without RDRAND stop exactly there. With another driver, or if it went on, nobody can say that.
    assert!(ids(&held) == ["oldProcessor"] && held.causes[0].sure == Sure::Possible && held.causes[0].text.contains("HfsPlusLegacy.efi"));
    for other in [driver.replace("HfsPlus.efi", "HfsPlusLegacy.efi"), driver.replace("HfsPlus.efi", "OpenHfsPlus.efi"), format!("{driver}00:500 00:100 OC: Driver Other.efi at 2 () is being loaded...\n")] {
        assert!(diagnose(Some(&log(&[SHORT, &other])), None).causes.is_empty(), "{other}");
    }
    // Somebody can use OpenCore without drivers.
    let none = diagnose(Some(&log(&[SHORT, "00:500 00:001 OC: OcLoadAcpiSupport...\n"])), None);
    assert!(none.causes.is_empty() && none.next.is_empty(), "{none:?}");
}

#[test]
fn a_start_of_windows_says_nothing_about_macos() {
    let windows = log(&[START, WINDOWS]);
    assert!(windows.another_system() && windows.chosen.as_deref() == Some("Windows"));
    let found = diagnose(Some(&windows), None);
    assert!(found.summary.starts_with("Windows was chosen") && found.causes.is_empty() && found.next.len() == 1, "{found:?}");
    let other = |kind: u32| log(&[START, &WINDOWS.replace("T:32", &format!("T:{kind}"))]).another_system();
    assert!([64, 128, 256].into_iter().all(other));
    // OpenCore can't tell what the first and the last one are.
    assert!(![1, 2, 4, 8, 16, 512].into_iter().any(other));
    // Only the last choice counts, and Apple's starter runs for macOS alone.
    assert!(!log(&[START, WINDOWS, START, CHOSEN]).another_system() && log(&[START, CHOSEN, START, WINDOWS]).another_system());
    assert!(!log(&[START, WINDOWS, STARTER]).another_system() && !log(&[START, WINDOWS, START]).another_system());
}

/// OpenCore remarks on settings that it does not know, and goes on. That is not why macOS stops later.
#[test]
fn remarks_about_settings_are_not_the_reason() {
    let remark = "00:010 00:001 OCS: No schema for Old at 1 index, context <Misc>!\n";
    let early = diagnose(Some(&log(&["00:000 00:000 OC: Starting OpenCore...\n", remark])), None);
    assert_eq!((early.causes[0].id, early.causes[0].sure), ("otherSettings", Sure::Likely));
    let late = diagnose(Some(&log(&[START, remark, CHOSEN, STARTER, KERNEL, OVER])), None);
    assert_eq!(ids(&late), ["otherSettings", "stopsAtOnce"]);
    assert!(late.causes.iter().all(|cause| cause.sure == Sure::Possible));
}

/// The BIOS has changed the clock of a core, and nothing in the files makes them equal.
#[test]
fn clocks_that_do_not_agree() {
    let seen = |lines: &[&str]| diagnose(Some(&log(&[&[START], lines, &[CHOSEN, STARTER, KERNEL, OVER]].concat())), None);
    let clock = |by: &str| format!("00:012 00:001 OCCPU: TSC Adjust {by}\n");
    let changed = clock("18446744073533302235");
    let found = seen(&[&changed]);
    assert_eq!((found.causes[0].id, found.causes[0].sure), ("clocks", Sure::Likely));
    assert_eq!(found.causes[0].lines.len(), 1);
    let none = |lines: &[&str]| assert!(seen(lines).causes.iter().all(|cause| cause.id != "clocks"), "{lines:?}");
    none(&[&clock("0")]);
    none(&[&clock("?")]);
    none(&[&changed, "00:013 00:001 OC: Prelinked injection CpuTscSync.kext (CpuTscSync) - Success\n"]);
    none(&["00:011 00:001 OCCPU: Found AMD Ryzen 5 5600X 6-Core Processor\n", &changed]);
    // It stopped before macOS had anything to do with clocks.
    let early = diagnose(Some(&log(&[START, &changed])), None);
    assert!(early.causes.iter().all(|cause| cause.id != "clocks"));
}

const PANIC: &str = "\
panic(cpu 2 caller 0xffffff8012345678): \"Invalid frame pointer\"@/x/y.c:12
Backtrace (CPU 2), Frame : Return Address
0xffffffa0 : 0xffffff80
      Kernel Extensions in backtrace:
         com.example.driver.Broken(1.2)[01234567-89AB-CDEF-0123-456789ABCDEF]@0xffffff7f->0xffffff7f
            dependency: com.apple.iokit.IOPCIFamily(2.9)[01234567-89AB-CDEF-0123-456789ABCDEE]@0x1
         com.apple.iokit.IOPCIFamily(2.9)[01234567-89AB-CDEF-0123-456789ABCDEE]@0x1

BSD process name corresponding to current thread: kernel_task
";

#[test]
fn a_crash_report_says_why() {
    let crash = Crash::read(PANIC.as_bytes(), &[]).unwrap();
    assert_eq!(crash.reason.as_deref(), Some("Invalid frame pointer\"@/x/y.c:12"));
    assert_eq!(crash.drivers, ["com.example.driver.Broken", "com.apple.iokit.IOPCIFamily"]);
    let found = diagnose(None, Some(&crash));
    assert_eq!(ids(&found), ["crashMemory", "crashDriver"]);
    assert!(found.causes[1].text.contains("com.example.driver.Broken") && !found.causes[1].text.contains("IOPCIFamily"));
    let other = Crash::read(b"panic(cpu 0 caller 0x1): \"something new\"\n", &[]).unwrap();
    assert_eq!(ids(&diagnose(None, Some(&other))), ["crash"]);
}

/// macOS writes down every driver that was loaded, also those that had nothing to do with the crash.
#[test]
fn only_what_ran_can_be_the_reason_of_a_crash() {
    const LOADED: &str = "\
last started kext at 3453645123: com.apple.driver.AppleIntelMCEReporter\t115 (addr 0xffffff7f8, size 49152)
loaded kexts:
com.apple.driver.AppleIntelCPUPowerManagementClient\t222.0.0
com.apple.driver.AppleIntelI210Ethernet\t2.3.1
com.apple.driver.AppleACPIPlatform\t6.1
as.vit9696.WhateverGreen\t1.6.7
";
    let report = |ran: &str| Crash::read(format!("panic(cpu 0 caller 0x1): \"something new\"\n{ran}{LOADED}").as_bytes(), &[]).unwrap();
    let found = |ran: &str| diagnose(None, Some(&report(ran)));
    let backtrace = |driver: &str| format!("Kernel Extensions in backtrace:\n   {driver}(1.6.7)[01234567-89AB-CDEF-0123-456789ABCDEF]@0x1->0x2\n      dependency: com.apple.driver.AppleACPIPlatform(6.1)[01234567-89AB-CDEF-0123-456789ABCDEE]@0x3\n");
    assert_eq!(ids(&found("")), ["crash"]);
    let green = found(&backtrace("as.vit9696.WhateverGreen"));
    assert_eq!((ids(&green), green.causes[0].lines.len()), (vec!["crashDriver"], 1));
    assert_eq!(ids(&found(&backtrace("com.apple.driver.AppleIntelCPUPowerManagement"))), ["crashPowerIntel"]);
    assert_eq!(ids(&found(&backtrace("com.apple.driver.AppleIntelCPUPowerManagementClient"))), ["crashPowerIntel"]);
    // The most certain one comes first, without a log too.
    let both = backtrace("com.apple.driver.AppleACPIPlatform") + "   as.lvs1974.Other(1.0)[x]@0x1\n";
    assert_eq!(ids(&found(&both)), ["crashDriver", "crashTable"]);
    // The reason itself can name the driver.
    let named = Crash::read(format!("panic(cpu 0 caller 0x1): \"AppleIntelMCEReporter: too many\"\n{LOADED}").as_bytes(), &[]).unwrap();
    assert_eq!(ids(&diagnose(None, Some(&named))), ["crashMce"]);
}

#[test]
fn no_log_has_an_answer_too() {
    let nothing = diagnose(None, None);
    assert!(nothing.causes.is_empty() && nothing.stage.is_none() && nothing.next[0].contains("Secure Boot"));
}

#[test]
fn searching_in_a_log() {
    let log = log(&[START]);
    assert_eq!(pick(&log.lines, "DRIVER", 1)[0].text, "OC: Got 3 drivers");
    assert_eq!(pick(&log.lines, " ", 2).last().unwrap().text, "OCB: Showing menu...");
    assert!(pick(&log.lines, "no such words", 9).is_empty());
}

/// The end of a crash report is a long list of names, and the reason stands above it.
#[test]
fn a_crash_report_is_shown_from_its_reason_on() {
    let report = format!("Something before it\n{PANIC}loaded kexts:\n{}", "com.apple.driver.AppleACPIPlatform\t6.1\n".repeat(200));
    let lines = Crash::read(report.as_bytes(), &[]).unwrap().lines;
    let first = pick_crash(&lines, "", 5);
    assert!(first.len() == 5 && first[0].text.starts_with("panic(cpu 2"), "{first:?}");
    assert_eq!(pick_crash(&lines, "acpiplatform", 3).len(), 3);
    // The short text of a crash has lost its first line.
    let short = Crash::read(b"Kernel Extensions in backtrace:\n com.apple.driver.AppleIntelMCEReporter(115.0)[x]@0x1\n", &[]).unwrap();
    assert_eq!(pick_crash(&short.lines, "", 1)[0].number, 1);
}

/// `HACKBOOK_OPENCORE=…/OpenCore.efi`, the full variant.
#[test]
#[ignore = "needs a file of OpenCore"]
fn opencore_really_writes_these_words() {
    let program = std::fs::read(std::env::var("HACKBOOK_OPENCORE").unwrap()).unwrap();
    let missing: Vec<_> = known_texts().into_iter().filter(|text| !program.windows(text.len()).any(|part| part == text.as_bytes())).collect();
    assert!(missing.is_empty(), "{missing:#?}");
}
