//! Every state, step and error has its text, and nothing private is in any of them.

use std::collections::BTreeSet;

use hackbook_types::{Message, MessageKey, Severity};

use super::fake::*;
use super::rig::*;
use crate::texts::{fill, text, TEXTS};
use crate::*;

const PROBLEMS: [Problem; 20] = [
    Problem::NotYetHere,
    Problem::NoService,
    Problem::Working,
    Problem::NotConfirmed,
    Problem::UnknownStick,
    Problem::Files,
    Problem::FilesDoNotFit,
    Problem::TooSmall { needed: Room { files: 5_000_000_000, area: 0 } },
    Problem::Busy,
    Problem::Refused,
    Problem::Changed,
    Problem::Removed,
    Problem::Format,
    Problem::Write,
    Problem::Verify,
    Problem::CannotUpdate,
    Problem::NoRoom,
    Problem::Stopped,
    Problem::NewFiles,
    Problem::NoPassword,
];
const BLOCKS: [Block; 6] =
    [Block::TooSmall, Block::TooLarge, Block::ReadOnly, Block::Unsupported, Block::Encrypted, Block::Important];
const STATES: [StickState; 5] =
    [StickState::NothingChanged, StickState::Erased, StickState::MaybeErased, StickState::PartlyWritten, StickState::HalfUpdated];

#[test]
fn everything_has_its_words() {
    let mut used: BTreeSet<String> =
        ["usb.list.choose", "usb.list.none", "usb.list.chooseExternal", "usb.list.noneExternal", "usb.stick.needsReplug", "usb.stick.unsteady", "usb.error.interrupted"].map(String::from).into();
    let mut codes = BTreeSet::new();
    let blocked = BLOCKS.map(|block| Problem::NotAllowed(Verdict::Blocked(block)));
    for problem in PROBLEMS.into_iter().chain(blocked).chain([Problem::NotAllowed(Verdict::NeedsReplug)]) {
        for state in STATES {
            let user = UsbError { problem, state }.for_user();
            codes.insert(user.code.clone());
            let filled = fill(&user.message).unwrap_or_else(|| panic!("{}", user.message.key));
            assert!(!filled.next.is_empty(), "{problem:?} has no next step");
            if matches!(problem, Problem::TooSmall { .. }) {
                assert!(filled.next.contains("8 GB"), "{filled:?}");
            }
            used.insert(user.message.key.to_string());
            used.insert(state.message().to_string());
        }
    }
    assert!(codes.iter().all(|code| code.starts_with("US-") || code == "RC-TOOBIG"));
    used.extend(Step::ALL.map(|step| step.message().to_string()));
    let files = Files::new();
    for what in [MadeWhat::NewStick, MadeWhat::Updated, MadeWhat::RepairedNew, MadeWhat::RepairedOld] {
        for (released, gone) in [(true, false), (false, false), (true, true)] {
            let folder = || Some("EFI.backup-1".to_owned());
            let made = Made { released, gone, unsteady: true, kept_old: folder(), aside: folder(), incomplete: true, ..steady(what, &files) };
            used.extend(made.messages().iter().map(ToString::to_string));
        }
    }
    let hidden = [Hide::NotADisk, Hide::InUse, Hide::NotUsb, Hide::NotAStick, Hide::NoMedium, Hide::NotSure];
    used.extend(hidden.map(|why| crate::sticks::hidden_key(why).to_string()));

    let known: BTreeSet<String> = TEXTS.iter().map(|text| text.key.to_owned()).collect();
    assert_eq!(known.len(), TEXTS.len(), "a key is used twice");
    assert_eq!(used, known, "no text is missing, and none is left over");
}

#[test]
fn the_words_are_plain() {
    for text in TEXTS {
        let all = format!("{} {} {}", text.title, text.body, text.next);
        for jargon in ["\u{2014}", "\u{2013}", "FAT32", "GPT", "partition", "mount", "UDisks", "D-Bus", "volume", "verify", "EFI folder", "SHA"] {
            assert!(!all.to_lowercase().contains(&jargon.to_lowercase()), "{}: {jargon}", text.key);
        }
        assert!(text.title.len() <= 45 && !text.title.ends_with('.') && !text.body.is_empty(), "{}", text.key);
        assert!(text.body.ends_with('.') && (text.next.is_empty() || text.next.ends_with('.')), "{}", text.key);
        // Nobody has started a PC with a stick from here.
        assert!(!all.contains("tested") && !all.contains("will start"), "{}", text.key);
    }
    // Rule V8.
    assert!(text(&MessageKey::from_static("usb.done.newStick")).unwrap().body.contains("BIOS"));
}

/// No serial number, no device and no path in anything that can end in a log.
#[test]
fn debug_texts_hold_nothing_private() {
    let rig = Rig::new(stick("sdb", vec![fat(&["Letter to Anna.txt"])]));
    let files = Files::new();
    let builds = files.builds();
    let load = Load::new(&builds, &files.build, files.recovery.as_ref()).unwrap();
    let reading = rig.sticks.drives.read().unwrap();
    let id = rig.id();
    let view = rig.sticks.look(&id).unwrap();
    let mounted = Mounted { folder: path("/media/anna/STICK"), number: 1 };
    let all = format!(
        "{reading:?} {:?} {view:?} {:?} {load:?} {:?} {mounted:?} {:?}",
        reading.drives,
        rig.confirm(),
        files.recovery,
        rig.sticks.list().unwrap()
    );
    for secret in [SERIAL, "Anna", "anna", "/dev", "sdb", "by-id", "BaseSystem", rig.fake.folder.0.to_str().unwrap()] {
        assert!(!all.contains(secret), "{secret}: {all}");
    }
}

/// A name from a stick can't break the page or turn the text around.
#[test]
fn names_are_cleaned() {
    let clean = crate::drive::clean;
    assert_eq!(clean("  a\u{202e}b\nc\0  d "), "a b c d");
    assert_eq!(clean(&"x".repeat(100)).len(), 63);
    let message = Message::new(Severity::Info, MessageKey::from_static("nobody.knows"));
    assert!(fill(&message).is_none());
}
