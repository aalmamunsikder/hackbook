//! What each version of macOS means for this PC.

use crate::pc::{mac, Pc};
use crate::report::Tone;
use crate::rows::{NO_INTERNET, OLD_SOUND, UNSTABLE};
use crate::versions::{Choice, Fact, Release};
use crate::words::{short, words_of, Question};
use hackbook_types::{FeatureState, Message, NetKind, ReleaseStatus, ReleaseVerdict};
use std::collections::BTreeSet;

/// What a person has to know before choosing a version. What a question asks later is not here.
const TO_KNOW: [&str; 31] = [
    "compat.release.cableMove",
    "compat.release.plugMonitor",
    "compat.release.panelNotSure",
    "compat.release.secondScreenDark",
    "compat.release.vgaOnly",
    "compat.release.driverPackage",
    "compat.release.graphicsUntried",
    "compat.release.slowGraphics",
    "compat.release.communityGraphics",
    "compat.release.radeonTest",
    "compat.release.tahoeAmd",
    "compat.release.tahoeProcessor",
    "compat.release.oldProcessor",
    "compat.release.processorUntried",
    "compat.release.processorNotSure",
    "compat.release.boardMayStop",
    "compat.release.driveMayNotShow",
    "compat.release.driveUntried",
    "compat.release.noInternet",
    "compat.release.noInternetInInstaller",
    "compat.release.internetNotSure",
    "compat.release.cableUnstable",
    "compat.release.wifiRemoved",
    "compat.release.wifiPatched",
    "compat.release.intelWifiAfterwards",
    "compat.release.intelWifiInstallerOpen",
    "compat.release.intelWifiOpen",
    "compat.release.intelWifi",
    "compat.release.tahoeSound",
    "compat.release.tahoeSoundPatched",
    "compat.release.oldLaptopSound",
];

impl Pc {
    /// The best version that Hackbook can make files for. `None` if the scan itself is in doubt.
    pub(crate) fn best(&self) -> Option<Release> {
        self.compat.suggested?;
        let made = Release::PREFERRED.into_iter().filter_map(|r| Some((r, self.can_make(r)?.score?)));
        made.max_by_key(|(_, score)| *score).map(|(r, _)| r)
    }

    pub(crate) fn choices(&self) -> Vec<Choice> {
        let best = self.best();
        let choice = |r: Release| {
            let verdict = self.possible(r);
            let not_yet = verdict.and_then(|_| self.not_yet.get(&mac(r))).map(|reason| self.held_back_by(reason, Some(r)));
            let (label, tone) = match verdict.map(|v| v.status) {
                None | Some(ReleaseStatus::NotPossible) => ("Not for this PC", Tone::Plain),
                Some(_) if not_yet.is_some() => ("Not in Hackbook yet", Tone::Plain),
                Some(ReleaseStatus::Experimental) => ("Experimental", Tone::Care),
                Some(ReleaseStatus::ExtraSteps) => ("Needs extra steps", Tone::Care),
                Some(ReleaseStatus::Works) if verdict.is_some_and(|v| !v.gets_security_updates) => ("No security updates", Tone::Care),
                Some(ReleaseStatus::Works) if Some(r) == best => ("Recommended", Tone::Good),
                Some(ReleaseStatus::Works) => ("Should work", Tone::Plain),
            };
            Choice {
                id: r,
                name: r.name(),
                number: r.number(),
                possible: verdict.is_some(),
                recommended: Some(r) == best && verdict.is_some_and(|v| v.status != ReleaseStatus::Experimental),
                label: label.into(),
                tone,
                facts: verdict.map(|v| self.facts(v, r)).unwrap_or_default(),
                notes: if not_yet.is_none() { self.notes_of(r, best) } else { Vec::new() },
                drives: self.can_make(r).map(|_| self.drive_notes(r)).unwrap_or_default(),
                not_yet,
            }
        };
        let mut list: Vec<_> = Release::PREFERRED.into_iter().map(choice).collect();
        list.sort_by_key(|c| !c.recommended);
        list
    }

    fn notes_of(&self, release: Release, best: Option<Release>) -> Vec<Question> {
        let problems = self.possible(release).map(|v| v.problems.as_slice()).unwrap_or_default();
        let mut notes: Vec<_> = TO_KNOW.iter().filter_map(|key| problems.iter().find(|p| p.key.as_str() == *key)).map(|p| self.says(p, Some(release))).collect();
        // Why the newest one is not the recommended one.
        let newer = |best: &Release| {
            let newest = Release::PREFERRED.into_iter().filter(|r| !r.experimental() && self.can_make(*r).is_some()).max();
            newest == Some(release) && release > *best
        };
        if let Some(best) = best.filter(newer) {
            // Without its next step, which leads to these very notes.
            let words = words_of(&Message::info("compat.newerPossible").with("release", mac(release)).with("suggested", mac(best)));
            notes.extend(words.map(|t| Question::new(t.title, t.body)));
        }
        notes
    }

    pub(crate) fn older(&self, choices: &[Choice]) -> Option<Question> {
        choices.iter().find(|c| !c.possible)?;
        let missing = self.compat.releases.iter().filter(|r| r.status == ReleaseStatus::NotPossible);
        let reasons: BTreeSet<_> = missing.filter_map(|r| r.problems.first()).map(|p| p.key.as_str()).collect();
        let why = match reasons.into_iter().collect::<Vec<_>>().as_slice() {
            ["compat.release.noProcessor"] => "They do not run on this processor.",
            ["compat.release.noGraphics"] => "They have no working driver for the graphics of this PC.",
            ["compat.noMacModel"] => "No Mac that ran them is close enough to this PC.",
            _ => "Your parts do not fit these versions.",
        };
        Some(Question { title: "Not possible on this PC".into(), body: why.into() })
    }

    /// The person has chosen the graphics, and this version can't use them.
    fn other_display(&self, verdict: &ReleaseVerdict) -> Option<String> {
        let chosen = self.profile().chosen_display.as_ref()?;
        let shows = &verdict.gpu_plan.as_ref()?.display;
        let gpu = self.profile().gpus.iter().find(|gpu| gpu.key == *shows && shows != chosen)?;
        Some(format!("Uses the {}", short(&gpu.name)))
    }

    fn facts(&self, verdict: &ReleaseVerdict, release: Release) -> Vec<Fact> {
        let f = &verdict.features;
        let has = |key: &str| verdict.problems.iter().any(|p| p.key.as_str() == key);
        let internet = match verdict.problems.iter().map(|p| p.key.as_str()).find(|key| NO_INTERNET.contains(key)) {
            None if has("compat.release.cableUnstable") => UNSTABLE,
            None => "Should work",
            Some("compat.release.internetNotSure") => "Not known",
            Some(_) => "You need a USB network adapter",
        };
        let fact = |title, answer: &str| Fact { title, answer: answer.into() };
        let says = |state| match state {
            FeatureState::Good => "Should work",
            FeatureState::ExtraSteps => "Needs extra steps",
            FeatureState::Experimental => "Experimental",
            FeatureState::No => "Will not work",
            FeatureState::Absent => "Not found",
            FeatureState::Unknown => "Not known",
        };
        // The same answer as in the list of parts. It knows the installer and the finished macOS apart.
        let wifi = match self.best_network(NetKind::WiFi, Some(release)) {
            Some((_, (answer, _))) => answer,
            None if self.unknown_network().is_some() => "Not known".into(),
            None => says(f.wifi).into(),
        };
        vec![
            fact("Graphics", &self.other_display(verdict).unwrap_or_else(|| says(f.graphics).into())),
            // A USB headset does not say anything about the speakers.
            fact("Sound", if self.sound_chip().is_none() { "Not known" } else if has(OLD_SOUND) { "Not sure" } else { says(f.audio) }),
            fact("Wi-Fi", &wifi),
            fact("Internet while installing", internet),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new text of the engine about a version has to reach the page, or stand here with the reason.
    #[test]
    fn every_text_about_a_version_is_shown_or_left_out_on_purpose() {
        const LEFT_OUT: [(&str, &str); 9] = [
            ("compat.release.noProcessor", "The version is not possible, and `older` says why."),
            ("compat.release.noGraphics", "The same."),
            ("compat.release.graphicsNotKnown", "The same."),
            ("compat.release.noDrive", "The same."),
            ("compat.release.cardNeedsNewer", "The same."),
            ("compat.release.rootPatch", "A question asks for a yes before the build."),
            ("compat.release.tahoe", "A question asks for a yes before the build."),
            ("compat.release.noUpdates", "The label of the version says it, and a question asks."),
            ("compat.release.needsVersion", "It is about the first months of a version, and the installer takes the newest one."),
        ];
        let sent = hackbook_compat::texts::TEXTS.iter().map(|text| text.key).filter(|key| key.starts_with("compat.release."));
        for key in sent.clone() {
            let left_out = LEFT_OUT.iter().any(|(known, _)| *known == key);
            assert!(TO_KNOW.contains(&key) != left_out, "{key}");
        }
        for key in TO_KNOW.iter().chain(LEFT_OUT.iter().map(|(key, _)| key)) {
            assert!(sent.clone().any(|known| known == *key), "{key} is not a text of the engine");
        }
    }
}
