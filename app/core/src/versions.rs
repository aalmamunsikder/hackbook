use crate::report::{Note, Report, Tone};
use crate::words::Question;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Every macOS version the app covers, oldest first. Apple made macOS 27 only for its own chips.
/// Volunteers have started it on a few PCs, and Hackbook does not support it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Release {
    HighSierra,
    Mojave,
    Catalina,
    BigSur,
    Monterey,
    Ventura,
    Sonoma,
    Sequoia,
    Tahoe,
}

impl Release {
    /// In the order we suggest them. Tahoe is last because it is experimental.
    pub const PREFERRED: [Release; 9] = [
        Release::Sequoia,
        Release::Sonoma,
        Release::Ventura,
        Release::Monterey,
        Release::BigSur,
        Release::Catalina,
        Release::Mojave,
        Release::HighSierra,
        Release::Tahoe,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Release::HighSierra => "High Sierra",
            Release::Mojave => "Mojave",
            Release::Catalina => "Catalina",
            Release::BigSur => "Big Sur",
            Release::Monterey => "Monterey",
            Release::Ventura => "Ventura",
            Release::Sonoma => "Sonoma",
            Release::Sequoia => "Sequoia",
            Release::Tahoe => "Tahoe",
        }
    }

    pub fn number(self) -> &'static str {
        match self {
            Release::HighSierra => "10.13",
            Release::Mojave => "10.14",
            Release::Catalina => "10.15",
            Release::BigSur => "11",
            Release::Monterey => "12",
            Release::Ventura => "13",
            Release::Sonoma => "14",
            Release::Sequoia => "15",
            Release::Tahoe => "26",
        }
    }

    /// Does Apple still publish security updates? As of December 2026.
    pub fn gets_updates(self) -> bool {
        self >= Release::Sonoma
    }

    pub fn experimental(self) -> bool {
        self == Release::Tahoe
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fact {
    pub title: &'static str,
    pub answer: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub id: Release,
    pub name: &'static str,
    pub number: &'static str,
    pub possible: bool,
    pub recommended: bool,
    pub label: String,
    pub tone: Tone,
    /// What works on this PC with this version.
    pub facts: Vec<Fact>,
    /// macOS could run, but Hackbook can't make the files for this version. It can't be chosen.
    pub not_yet: Option<Question>,
    /// What to know before choosing this version, the most important first.
    pub notes: Vec<Question>,
    /// What to know about a drive before this version goes on it, by the id of the drive.
    pub drives: BTreeMap<String, Note>,
}

/// All versions for this PC, the suggested ones first.
pub fn choices(report: &Report) -> Vec<Choice> {
    let possible = |r: Release| report.graphics.oldest.is_some_and(|oldest| r >= oldest);
    let recommended = Release::PREFERRED
        .into_iter()
        .find(|r| possible(*r) && !r.experimental());
    Release::PREFERRED
        .into_iter()
        .map(|r| {
            let (label, tone) = if !possible(r) {
                ("Not for this PC", Tone::Plain)
            } else if r.experimental() {
                ("Experimental\nNo built-in sound", Tone::Care)
            } else if !r.gets_updates() {
                ("No security updates", Tone::Care)
            } else if Some(r) == recommended {
                ("Recommended", Tone::Good)
            } else {
                ("Works on this PC", Tone::Plain)
            };
            Choice {
                id: r,
                name: r.name(),
                number: r.number(),
                possible: possible(r),
                recommended: Some(r) == recommended,
                label: label.into(),
                tone,
                facts: if possible(r) { facts(r) } else { Vec::new() },
                not_yet: None,
                notes: Vec::new(),
                drives: BTreeMap::new(),
            }
        })
        .collect()
}

/// For the sample PCs: a supported Radeon card, Realtek sound and Intel Wi-Fi.
fn facts(r: Release) -> Vec<Fact> {
    let fact = |title, answer: &str| Fact { title, answer: answer.into() };
    vec![
        fact("Graphics", if r.experimental() { "May need extra steps" } else { "Works fully" }),
        fact("Sound", if r.experimental() { "Not built-in, use USB sound" } else { "Works" }),
        fact("Wi-Fi", if r >= Release::Sequoia { "After installing, with HeliPort" } else { "Works" }),
        fact("AirDrop", "Not with the usual driver"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    #[test]
    fn every_version_is_listed_once() {
        for report in [sample::ready(), sample::one_change(), sample::blocked()] {
            let mut ids: Vec<_> = choices(&report).iter().map(|c| c.id).collect();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), 9);
        }
    }

    #[test]
    fn versions_older_than_the_card_are_not_possible() {
        let list = choices(&sample::ready());
        let possible: Vec<_> = list.iter().filter(|c| c.possible).map(|c| c.id).collect();
        assert_eq!(
            possible,
            [Release::Sequoia, Release::Sonoma, Release::Ventura, Release::Monterey, Release::Tahoe]
        );
    }

    #[test]
    fn one_recommendation_and_never_an_experimental_one() {
        let list = choices(&sample::ready());
        let picks: Vec<_> = list.iter().filter(|c| c.recommended).collect();
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].id, Release::Sequoia);
        assert!(!picks[0].id.experimental());
    }

    #[test]
    fn a_card_without_a_driver_can_run_nothing() {
        assert!(choices(&sample::blocked()).iter().all(|c| !c.possible && !c.recommended));
    }

    #[test]
    fn versions_without_updates_say_so() {
        for c in choices(&sample::ready()).iter().filter(|c| c.possible) {
            assert_eq!(c.label == "No security updates", !c.id.gets_updates());
        }
    }
}
