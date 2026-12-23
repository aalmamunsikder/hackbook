//! The texts are for people who never opened a BIOS.

use std::collections::BTreeSet;

use hackbook_compat::texts::{self, TEXTS};
use hackbook_compat::why_not;
use hackbook_types::{CpuCodename, FormFactor, Message, MessageKey, Offer, Severity};

use crate::pcs::{data, Pc};

#[test]
fn the_texts_are_plain() {
    // Words that belong behind "Details".
    let jargon =
        ["kext", "smbios", "acpi", "efi partition", "dsdt", "ssdt", "pci", "vendor id", "codename", "config.plist"];
    let mut keys = BTreeSet::new();
    for text in TEXTS {
        assert!(keys.insert(text.key), "{} is there twice", text.key);
        assert!(text.key.parse::<MessageKey>().is_ok(), "{}", text.key);
        assert!(!text.title.is_empty() && !text.body.is_empty(), "{}", text.key);
        assert!(text.title.len() <= 70, "the title of {} is too long", text.key);
        let all = format!("{} {} {}", text.title, text.body, text.next);
        assert!(!all.contains('\u{2014}') && !all.contains("  "), "{}", text.key);
        assert!(all.is_ascii(), "{}", text.key);
        let lower = all.to_lowercase();
        for word in jargon {
            let hit = lower.split(|c: char| !c.is_alphanumeric()).any(|part| part == word);
            assert!(!hit && !(word.contains([' ', '.']) && lower.contains(word)), "{} says {word}", text.key);
        }
        for part in [text.body, text.next] {
            assert!(part.is_empty() || part.ends_with(['.', '?', '!']), "{}", text.key);
        }
        assert_eq!(all.matches('{').count(), all.matches('}').count(), "{}", text.key);
    }
}

#[test]
fn blockers_say_what_to_do_next() {
    for text in TEXTS.iter().filter(|text| {
        let part = text.key.strip_prefix("compat.");
        part.is_some_and(|part| part.starts_with("choice.") || part.starts_with("consent."))
    }) {
        assert!(!text.next.is_empty(), "{}", text.key);
    }
    let blockers =
        ["noGpuInReport", "noStorageInReport", "cpuTooOld", "noSupportedGpu", "intelVmd", "intelRaid", "problemDrive"];
    for key in blockers {
        let text = TEXTS.iter().find(|text| text.key.ends_with(key)).unwrap();
        assert!(!text.next.is_empty(), "{key}");
    }
}

/// Changing the drive mode can stop Windows. The text must say so and name the way back.
#[test]
fn drive_mode_texts_warn_about_windows() {
    for key in ["compat.intelVmd", "compat.intelRaid", "compat.amdRaid", "compat.driveHidden", "compat.driveModeNotKnown", "compat.consent.driveModeChange", "compat.consent.driveModeCheck", "compat.driveModeSeen", "compat.consent.driveModeSeen"] {
        let text = TEXTS.iter().find(|text| text.key == key).unwrap();
        assert!(text.body.contains("Windows may stop starting"), "{key}");
        assert!(text.next.contains("BitLocker recovery key"), "{key}");
    }
}

/// These gaps can hold one name or several: "A" or "A, B and C".
#[test]
fn texts_with_a_list_read_well_with_one_and_with_several() {
    for text in TEXTS {
        for part in [text.title, text.body, text.next] {
            for gap in ["{drives}", "{gpus}"] {
                for after in part.split(gap).skip(1) {
                    let next = after.split_whitespace().next().unwrap_or_default();
                    let singular = ["is", "are", "was", "has", "needs", "does", "works", "sits"];
                    assert!(!singular.contains(&next), "{} says '{gap} {next}'", text.key);
                }
            }
            assert!(!part.contains("{drives}") || !part.contains(" on it"), "{}", text.key);
        }
    }
    let hidden = |names: &str| texts::fill(&Message::warning("compat.driveHidden").with("drives", names)).unwrap().body;
    assert!(hidden("Example A").contains("macOS can't see Example A as long as"));
    assert!(hidden("Example A and Example B").contains("macOS can't see Example A and Example B as long as"));
}

/// Nobody saw such a setting, so no text may say that it is on.
#[test]
fn an_unknown_drive_mode_is_no_accusation() {
    for key in ["compat.driveModeNotKnown", "compat.consent.driveModeCheck"] {
        let text = TEXTS.iter().find(|text| text.key == key).unwrap();
        assert!(text.body.starts_with("The scan does not show"), "{key}");
        assert!(text.body.contains("Only if") && !text.title.contains("RAID"), "{key}");
    }
    // Here it was seen, and it must not sound like nothing.
    for key in ["compat.driveModeSeen", "compat.consent.driveModeSeen"] {
        let text = TEXTS.iter().find(|text| text.key == key).unwrap();
        assert!(text.body.starts_with("A setting called VMD or RAID is on in this PC."), "{key}");
        assert!(text.body.contains("It may hide") && !text.body.contains("means nothing"), "{key}");
    }
    let name_only = TEXTS.iter().find(|text| text.key == "compat.device.driveNameOnly").unwrap();
    assert!(!format!("{} {}", name_only.body, name_only.next).contains("setting"));
}

/// Every imported report lacks the sizes, so this must not sound like a problem.
#[test]
fn a_missing_drive_size_is_a_calm_note() {
    let text = TEXTS.iter().find(|text| text.key == "compat.driveSizeNotKnown").unwrap();
    assert!(text.body.contains("normal and no sign of a problem") && text.body.contains("60 GB"));
    let pc = Pc::desktop(CpuCodename::CoffeeLakeS, "Intel Core i5-8400").igpu("8086-3E92");
    let report = pc.edit(|p| p.drives[0].bytes = None).assess();
    let note = report.warnings.iter().find(|message| message.key.as_str() == text.key).unwrap();
    assert_eq!(note.severity, Severity::Info);
}

/// Small PCs often have no slot, and nobody knows that before they look.
#[test]
fn a_card_is_only_an_idea_for_pcs_with_a_slot() {
    for text in TEXTS.iter().filter(|text| text.next.contains("Radeon")) {
        assert!(text.next.starts_with("If your PC has a slot for a graphics card"), "{}", text.key);
        assert!(text.next.ends_with("Without such a slot, this PC can't run macOS."), "{}", text.key);
    }
    let pc = Pc::new(FormFactor::MiniPc, CpuCodename::Rembrandt, "AMD Ryzen 7 6800H").igpu("1002-1681");
    let next = texts::fill(why_not(&pc.assess()).unwrap()).unwrap().next;
    assert!(next.starts_with("If your PC has a slot for a graphics card"), "{next}");
}

/// The same report gives the same answer, however often it is made.
#[test]
fn nobody_scans_again_for_nothing() {
    for key in ["compat.cpuNotKnown", "compat.cpuNotInList"] {
        let text = TEXTS.iter().find(|text| text.key == key).unwrap();
        assert!(!text.next.contains("check this PC again"), "{key}");
    }
}

#[test]
fn gaps_are_filled_once() {
    let message = Message::blocker("compat.noSupportedGpu").with("gpus", "Example {gpus} {x");
    let filled = texts::fill(&message).unwrap();
    assert!(filled.body.contains("macOS driver for Example {gpus} {x, so"), "{}", filled.body);
    assert_eq!(texts::fill(&Message::info("other.key")), None);
}

#[test]
fn every_reason_of_the_support_list_has_a_text() {
    for row in &data().support.rows {
        if let Offer::NotYet { reason } | Offer::Never { reason } = &row.offer {
            assert!(texts::text(reason).is_some(), "{reason}");
        }
    }
}
