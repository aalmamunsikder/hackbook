//! The whole way after a start that stopped: the question about the screen, a change, the way back and the next one, with
//! Hackbook closed in between. A folder stands in for the drive. One test, because it sets the folders of the process.
#![cfg(target_os = "linux")]

use hackbook_core::versions::Release;
use hackbook_desk::why::{made_installer, Answer, Installer, Visit, BACK};
use hackbook_host::Folders;
use std::fs;
use std::path::Path;

const LOG: &str = "00:000 00:000 OC: Starting OpenCore...\n00:010 00:010 OC: Loaded configuration of 39184 bytes\n00:012 00:002 OC: OpenCore DBG-108-2025-12-01 is loading in Optional mode (0/0)...\n\
00:100 00:040 OCB: Showing menu...\n05:000 04:900 OCB: Should boot from 1. Install macOS Sequoia (T:2|F:0|G:0|E:1|DEF:0)\n05:500 00:500 AAPL: #[EB|LOG:INIT] 2026-12-23T10:15:05\n\
07:000 01:500 OC: Prelinked status - Success\n08:000 01:000 AAPL: [EB|#LOG:EXITBS:START] 2026-12-23T10:15:08\n";
const CONFIG: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Booter</key><dict><key>Quirks</key><dict>
<key>EnableWriteUnprotector</key><false/><key>RebuildAppleMemoryMap</key><true/><key>SetupVirtualMap</key><true/><key>SyncRuntimePermissions</key><true/>
</dict></dict>
<key>NVRAM</key><dict><key>Add</key><dict><key>7C436110-AB2A-4BBB-A880-FE41995C9F82</key><dict><key>boot-args</key><string>-v debug=0x100 keepsyms=1</string></dict></dict></dict>
</dict></plist>"#;

fn card(answer: &Answer) -> &'static str {
    answer.card.as_ref().map_or("", |card| card.id)
}

fn config(drive: &Path) -> String {
    fs::read_to_string(drive.join("EFI/OC/config.plist")).unwrap().split_whitespace().collect()
}

#[test]
fn from_the_question_to_the_next_change() {
    let root = std::env::temp_dir().join(format!("hackbook-screen-{}", std::process::id()));
    let drive = root.join("SanDisk Ultra");
    fs::create_dir_all(drive.join("EFI/OC")).unwrap();
    for (name, folder) in [("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state"), ("HOME", "home")] {
        fs::create_dir_all(root.join(folder)).unwrap();
        std::env::set_var(name, root.join(folder));
    }
    std::env::set_var("HACKBOOK_DRIVES", &drive);
    fs::write(drive.join("EFI/OC/OpenCore.efi"), "MZ").unwrap();
    fs::write(drive.join("EFI/OC/config.plist"), CONFIG).unwrap();
    let start = |minute: u32| fs::write(drive.join(format!("opencore-2026-12-23-10{minute:02}00.txt")), LOG).unwrap();
    start(1);
    let installer = Installer { build: "0123".into(), release: Release::Sequoia, pc: "Home PC".into(), drive: "SanDisk Ultra".into(), size: "32 GB".into(), key: Some("F11".into()), laptop: false, made_at: 5, runs: false, whole: false };
    made_installer(&Folders::of_this_user().unwrap(), installer);
    let id = Visit::drives().one.unwrap();
    // Hackbook is closed and opened again.
    let open = || {
        let visit = Visit::default();
        let why = visit.why(&id).unwrap();
        (visit, why)
    };

    let (visit, why) = open();
    assert!(why.question && why.answer.is_none() && visit.saw("nothing", "", None).is_err());
    let first = visit.saw("exitbs", "", None).unwrap();
    assert_eq!((card(&first), first.ask), ("otherMemorySettings", false));
    // Another change than the one on the page is refused, and nothing is on the drive without a yes.
    assert!(visit.plan("nextPlatformId", false).is_err() && visit.did_not_help("otherMemorySettings", false).is_err());
    visit.plan("otherMemorySettings", false).unwrap();
    assert!(config(&drive).contains("<key>EnableWriteUnprotector</key><false/>"));
    visit.apply().unwrap();
    assert!(config(&drive).contains("<key>EnableWriteUnprotector</key><true/>"));

    // The same picture after the next start: nobody has to say that it did not help.
    start(2);
    let (visit, why) = open();
    assert!(why.ask && why.question && why.answer.is_none());
    let second = visit.saw("exitbs", "", None).unwrap();
    assert_eq!((card(&second), second.ask, second.tried.clone()), ("flipVirtualMap", false, vec!["Other startup settings"]));
    // A picture that can come from both asks, and then the change goes away before something is done by hand.
    assert!(visit.saw("circle", "", None).is_ok_and(|answer| !answer.ask && card(&answer) == "usbSocket"));
    assert!(visit.saw("black", "", None).unwrap().ask);
    let hand = visit.saw("root", "Still waiting for root device", Some(false)).unwrap();
    assert_eq!(card(&hand), BACK);
    visit.plan(BACK, false).unwrap();
    visit.apply().unwrap();
    assert!(config(&drive).contains("<key>EnableWriteUnprotector</key><false/>"));
    assert_eq!(card(&visit.answer().unwrap()), "usbSocket");

    // It goes on there as long as nothing was started from the drive.
    let kept = open().1.answer.unwrap();
    assert_eq!((card(&kept), kept.line.as_str()), ("usbSocket", "Still waiting for root device"));
    // The log is newer than the answer, so the screen can have shown something else. What was tried stays known.
    start(3);
    let (visit, why) = open();
    assert!(why.question && why.answer.is_none() && !why.ask);
    assert!(visit.did_not_help("usbSocket", false).is_err(), "nobody has answered the question yet");
    assert_eq!(card(&visit.saw("root", "Still waiting for root device", None).unwrap()), "usbSocket");
    let next = visit.did_not_help("usbSocket", false).unwrap();
    assert_eq!((card(&next), next.tried.clone()), ("xhciHandoff", vec!["Other startup settings", "Another USB socket"]));
    // A second press on the same button is about the card from before, so it does not count for the new one.
    let twice = visit.did_not_help("usbSocket", false).unwrap();
    assert_eq!((card(&twice), twice.tried.len()), ("xhciHandoff", 2));
    assert_eq!(open().1.answer.map(|answer| card(&answer)), Some("xhciHandoff"));
    // The change that was tried is not offered again.
    assert_eq!(card(&open().0.saw("exitbs", "", None).unwrap()), "flipVirtualMap");

    // The two sides of Above 4G Decoding.
    let (visit, _) = open();
    assert_eq!(card(&visit.saw("stopped", "PCI Start Configuration", None).unwrap()), "above4g");
    assert_eq!(card(&visit.did_not_help("above4g", true).unwrap()), "pciAddresses");
    visit.plan("pciAddresses", false).unwrap();
    visit.apply().unwrap();
    assert!(config(&drive).contains("npci=0x2000"));
    // Undo brings back what was remembered, too.
    visit.undo().unwrap();
    assert!(!config(&drive).contains("npci") && open().1.answer.is_some_and(|answer| card(&answer) == "pciAddresses"));

    // A step by hand after which the screen shows something else has helped, so it is not offered again.
    let (visit, _) = open();
    visit.saw("root", "", None).unwrap();
    visit.helped("xhciHandoff", "black", "").unwrap();
    visit.saw("black", "", None).unwrap();
    assert_eq!(open().1.answer.unwrap().tried, ["Other startup settings", "Another USB socket"], "it is not among those that did not help");
    assert!(visit.saw("root", "", None).unwrap().card.is_none());
    // The same place again is no help, and neither is a step that the page did not show.
    let step = card(&visit.saw("stopped", "AppleKeyStore: starting", None).unwrap());
    visit.helped(step, "stopped", "AppleKeyStore: starting").unwrap();
    visit.helped("driveMode", "black", "").unwrap();
    assert_eq!(card(&visit.saw("stopped", "AppleKeyStore: starting", None).unwrap()), step);
    fs::remove_dir_all(root).unwrap();
}
