//! Next steps that send the person to another macOS. For some PCs Hackbook can make no such
//! macOS, and then the advice leads nowhere, so the text has a next step without it.

use hackbook_types::{MacRelease, Message};
use MacRelease::{Monterey, Sequoia, Ventura};

/// Which macOS the next step speaks of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Another,
    Older,
    Newer,
    UpTo(MacRelease),
    Only(MacRelease),
}

impl Way {
    fn leads_to(self, now: Option<MacRelease>, other: MacRelease) -> bool {
        now != Some(other)
            && match self {
                Way::Another => true,
                Way::Older => now.is_none_or(|now| other < now),
                Way::Newer => now.is_none_or(|now| other > now),
                Way::UpTo(last) => other <= last,
                Way::Only(only) => other == only,
            }
    }
}

const LATER: &str = "Look for a newer version of Hackbook later.";
const APP_LATER: &str = "Look for a newer version of this app later.";
const REPORT: &str = "If macOS does not start, please send us the report.";
const DRIVERS: &str = "Go back and undo your changes to the drivers.";

const TRY_BROADCOM: &str = "While installing, use a USB network adapter made for Mac, or a network cable if your socket for it works in macOS. Once macOS runs, you can try the driver: look under What do you see? in your startup files.";
const CABLE_OR_ADAPTER: &str = "Use a USB network adapter made for Mac, or a network cable if your socket for it works in macOS.";

/// The key, where its next step leads to, and the next step if there is no such macOS.
const STEPS: &[(&str, Way, &str)] = &[
    ("compat.device.some", Way::Another, ""),
    ("compat.device.processorFew", Way::Another, ""),
    ("compat.device.graphicsHard", Way::Another, ""),
    ("compat.release.noGraphics", Way::Another, ""),
    ("compat.noMacModel", Way::Another, ""),
    ("compat.release.cardNeedsNewer", Way::Newer, APP_LATER),
    ("compat.release.rootPatch", Way::Older, ""),
    ("compat.release.communityGraphics", Way::Another, ""),
    ("compat.release.slowGraphics", Way::Another, ""),
    ("compat.release.graphicsUntried", Way::Another, ""),
    ("compat.release.tahoeAmd", Way::Only(Sequoia), ""),
    ("compat.release.tahoeProcessor", Way::Only(Sequoia), ""),
    ("compat.release.oldProcessor", Way::UpTo(Monterey), ""),
    ("compat.release.tahoe", Way::Another, "Don't use it for important work."),
    ("compat.release.tahoeSound", Way::Only(Sequoia), "Have a USB headset or speakers ready."),
    ("compat.release.tahoeSoundPatched", Way::Only(Sequoia), "Have a USB headset or speakers ready."),
    ("compat.release.wifiRemoved", Way::UpTo(Ventura), CABLE_OR_ADAPTER),
    ("compat.consent.rootPatching", Way::Older, "Say no if you don't want that."),
    ("compat.choice.notAvailable", Way::Another, "Solve the problem on the result page first."),
    ("support.tahoeExperimental", Way::Another, APP_LATER),
    ("smbios.noModel.macosTooNew", Way::Older, ""),
    ("smbios.noModel.macosTooOld", Way::Newer, ""),
    ("prepare.notOffered", Way::Another, "Go back and confirm that you want to try it."),
    ("prepare.neverOffered", Way::Another, LATER),
    ("prepare.noGraphicsSettings", Way::Another, LATER),
    ("prepare.graphicsNotReady", Way::Another, LATER),
    ("prepare.driverNotThere", Way::Another, LATER),
    ("prepare.driverCannotLoad", Way::Another, DRIVERS),
    ("prepare.amdPatchesNotForThis", Way::Another, LATER),
    ("kexts.missing.processor", Way::Another, LATER),
    ("kexts.missing.drive", Way::Another, LATER),
    ("kexts.notForRelease", Way::Another, DRIVERS),
    ("kexts.gpuDriverNotYet", Way::Another, LATER),
    ("kexts.wifiRemovedByApple", Way::Only(Ventura), CABLE_OR_ADAPTER),
    ("kexts.wifiRemovedTry", Way::Only(Ventura), TRY_BROADCOM),
    ("kexts.audioTahoe", Way::Only(Sequoia), ""),
    ("kexts.tahoeAmdGraphics", Way::Only(Sequoia), ""),
    ("config.processorNotProven", Way::Another, REPORT),
    ("config.naviOnTahoe", Way::Only(Sequoia), ""),
];

/// The next step of a message for this PC. `now` is the macOS that the message is about, and
/// `can_make` holds every macOS that can be chosen for this PC.
///
/// If the usual next step names another macOS and none of `can_make` is such a one, the answer
/// leaves that part out. It can be empty then. `now` counts as no other macOS. Without `now`,
/// "older" and "newer" mean any of them.
///
/// Knows the texts of this crate, `hackbook-compat` and `hackbook-smbios`. `None` for a key
/// without a text there.
pub fn next_step(message: &Message, now: Option<MacRelease>, can_make: &[MacRelease]) -> Option<String> {
    let step = STEPS.iter().find(|(key, ..)| *key == message.key.as_str());
    match step {
        Some((_, way, alone)) if !can_make.iter().any(|other| way.leads_to(now, *other)) => Some((*alone).to_owned()),
        _ => usual(message),
    }
}

fn usual(message: &Message) -> Option<String> {
    let own = || crate::texts::fill(message).map(|text| text.next);
    let compat = || hackbook_compat::texts::fill(message).map(|text| text.next);
    let smbios = || hackbook_smbios::texts::fill(message).map(|text| text.next);
    own().or_else(compat).or_else(smbios)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_next_step() -> Vec<(&'static str, &'static str)> {
        let own = crate::texts::TEXTS.iter().map(|text| (text.key, text.next));
        let compat = hackbook_compat::texts::TEXTS.iter().map(|text| (text.key, text.next));
        let smbios = hackbook_smbios::texts::TEXTS.iter().map(|text| (text.key, text.next));
        own.chain(compat).chain(smbios).collect()
    }

    fn names_another_macos(text: &str) -> bool {
        let words = [
            "another macOS", "older macOS", "newer macOS", "another version", "older version", "version without",
            "these versions", "hoose macOS", "macOS Sequoia", "macOS Ventura", "list of versions",
        ];
        words.iter().any(|word| text.contains(word))
    }

    /// A new text that sends people to another macOS has to say what else they can do.
    #[test]
    fn every_way_to_another_macos_is_known() {
        let texts = every_next_step();
        for (key, next) in &texts {
            assert_eq!(names_another_macos(next), STEPS.iter().any(|(known, ..)| known == key), "{key}: {next}");
        }
        for (key, _, alone) in STEPS {
            assert_eq!(STEPS.iter().filter(|(other, ..)| other == key).count(), 1, "{key}");
            assert!(texts.iter().any(|(known, _)| known == key), "{key}");
            assert!(!names_another_macos(alone) && !alone.contains('{'), "{key}: {alone}");
        }
    }

    #[test]
    fn advice_that_leads_nowhere_is_left_out() {
        let next = |key: &'static str, now, can_make: &[MacRelease]| next_step(&Message::blocker(key), now, can_make).unwrap();
        let graphics = "prepare.graphicsNotReady";
        assert!(next(graphics, Some(Sequoia), &[Ventura]).starts_with("Choose another macOS"));
        // The one that can't be made is no other one.
        assert_eq!(next(graphics, Some(Sequoia), &[Sequoia]), LATER);
        assert_eq!(next(graphics, Some(Sequoia), &[]), LATER);
        // Only a newer one is left, and the text says "older".
        let system = "smbios.noModel.macosTooNew";
        assert_eq!(next(system, Some(Monterey), &[Ventura]), "");
        assert!(next(system, Some(Ventura), &[Monterey]).contains("older"));
        let wifi = "compat.release.wifiRemoved";
        assert!(!next(wifi, Some(Sequoia), &[MacRelease::Sonoma]).contains("Ventura"));
        assert!(next(wifi, Some(Sequoia), &[Monterey]).contains("Ventura or older"));
        // The way to the driver that a person can try stays, whichever macOS is left.
        for can_make in [&[Ventura][..], &[MacRelease::Sonoma], &[]] {
            assert!(next("kexts.wifiRemovedTry", Some(Sequoia), can_make).contains("What do you see?"));
        }
        assert!(!next("kexts.wifiRemovedTry", Some(Sequoia), &[]).contains("Ventura"));
        // No other macOS in the text: always the same.
        assert_eq!(next("prepare.diskFull", None, &[]), "Free some space and try again.");
        assert_eq!(next_step(&Message::info("no.such.key"), None, &[]), None);
    }
}
