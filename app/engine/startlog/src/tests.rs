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
const CHOSEN: &str = "05:000 04:900 OCB: Should boot from 2. Install macOS Sequoia (T:32|F:0|G:0|E:1|DEF:0)\n";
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
    assert_eq!(late.causes[1].tries[0], "fewerMemoryChanges");
    assert!(late.next.iter().any(|next| next.contains("panic-")));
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

/// `HACKBOOK_OPENCORE=…/OpenCore.efi`, the full variant.
#[test]
#[ignore = "needs a file of OpenCore"]
fn opencore_really_writes_these_words() {
    let program = std::fs::read(std::env::var("HACKBOOK_OPENCORE").unwrap()).unwrap();
    let missing: Vec<_> = known_texts().into_iter().filter(|text| !program.windows(text.len()).any(|part| part == text.as_bytes())).collect();
    assert!(missing.is_empty(), "{missing:#?}");
}
