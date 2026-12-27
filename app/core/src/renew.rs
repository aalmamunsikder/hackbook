//! Is it worth it to build the startup files again with this version of Hackbook? Only what this PC gains is told.

use crate::pc::{catalogue, data, mac, Pc};
use crate::versions::Release;
use crate::words::{listed, short};
use hackbook_prepare::{new_drivers, select, Run, Selection};
use hackbook_types::ComponentId;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Gain {
    pub icon: &'static str,
    pub title: String,
    pub text: String,
}

/// The files that the person has.
pub struct Old<'a> {
    pub app: &'a str,
    pub opencore: &'a str,
    /// Every download with its version.
    pub parts: &'a BTreeMap<ComponentId, String>,
    /// With a try, another driver can stand for the usual one.
    pub tries: bool,
}

/// "1.10.0" is newer than "1.9.0".
fn number(version: &str) -> Option<Vec<u32>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

fn older(old: &str, new: &str) -> bool {
    matches!((number(old), number(new)), (Some(old), Some(new)) if old < new)
}

/// Rows in one question.
const MOST: usize = 4;

impl Pc {
    /// Empty if they are from this version, or if this PC would gain nothing. New files can be different all the same: the
    /// start menu can have another look, for example.
    pub fn gains(&self, release: Release, drive: &str, old: &Old<'_>) -> Vec<Gain> {
        self.gains_with_sockets(release, drive, old, false)
    }

    /// The same. `sockets`: the files have no list of the USB sockets, and new ones would have one for this PC.
    pub fn gains_with_sockets(&self, release: Release, drive: &str, old: &Old<'_>, sockets: bool) -> Vec<Gain> {
        if !older(old.app, env!("CARGO_PKG_VERSION")) {
            return Vec::new();
        }
        self.what_is_new(release, drive, old, sockets).unwrap_or_default()
    }

    fn what_is_new(&self, release: Release, drive: &str, old: &Old<'_>, sockets: bool) -> Option<Vec<Gain>> {
        let catalogue = catalogue()?;
        let gain = |icon, title: String, text: &str| Gain { icon, title, text: text.to_owned() };
        let mut gains = Vec::new();
        let now = catalogue.components.iter().find(|part| part.id.to_string().starts_with("opencore"))?.version.as_str();
        if older(old.opencore, now) {
            gains.push(gain("download", format!("OpenCore {now}"), &format!("Your files have {}.", old.opencore)));
        }
        if sockets {
            gains.push(gain("usb", "The USB sockets are set up for this PC".into(), "Your files have the general set-up."));
        }
        if !old.tries {
            let choices = self.choices_for(release, drive).ok()?;
            let selection = Selection { profile: self.profile(), report: &self.compat, choices: &choices, data: data().ok()?, model: None };
            let selected = select(&selection, &Run::quiet()).ok()?;
            debug_assert_eq!(selected.resolved.target.release, mac(release));
            for driver in new_drivers(&selection, &selected, catalogue, old.parts).ok()? {
                let text = driver.device.map_or_else(|| "It is for this PC.".into(), |name| format!("It is for your {}.", short(&name)));
                gains.push(gain("cpu", format!("A new driver, {}", driver.file.trim_end_matches(".kext")), &text));
            }
        }
        let newer: Vec<String> = catalogue.components.iter().filter(|part| !part.payload.kexts().is_empty() && old.parts.get(&part.id).is_some_and(|version| *version != part.version)).map(|part| part.display_name.clone()).collect();
        if let [one] = newer.as_slice() {
            gains.push(gain("again", format!("A newer version of {one}"), "It is one of your drivers."));
        } else if !newer.is_empty() {
            let names = if newer.len() > 3 { format!("{} and more", newer[..3].join(", ")) } else { listed(&newer) };
            gains.push(gain("again", format!("{} drivers are newer", newer.len()), &format!("{names}.")));
        }
        gains.truncate(MOST);
        Some(gains)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Files from 1.3.1 with every download in the version of today. Only the USB sockets can be new for them.
    #[test]
    fn the_sockets_are_told_only_if_the_files_have_none() {
        let pc = crate::pc::from_detection(serde_json::from_str(include_str!("../tests/desktop.json")).unwrap()).unwrap();
        let parts: BTreeMap<_, _> = catalogue().unwrap().components.iter().map(|part| (part.id.clone(), part.version.clone())).collect();
        let drive = pc.view().report.drives[0].id.clone();
        let titles = |app, opencore, sockets| pc.gains_with_sockets(Release::Sequoia, &drive, &Old { app, opencore, parts: &parts, tries: false }, sockets).into_iter().map(|gain| gain.title).collect::<Vec<_>>();
        let now = catalogue().unwrap().components.iter().find(|part| part.id.to_string().starts_with("opencore")).unwrap().version.as_str();
        assert!(titles("1.0.0", now, false).is_empty());
        assert_eq!(titles("1.0.0", now, true), ["The USB sockets are set up for this PC"]);
        assert_eq!(titles("1.0.0", "1.0.0", true)[1], "The USB sockets are set up for this PC");
        assert!(titles(env!("CARGO_PKG_VERSION"), now, true).is_empty());
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(older("1.9.0", "1.10.0") && older("1.0.7", "1.0.8"));
        for (old, new) in [("1.2.0", "1.2.0"), ("1.3.0", "1.2.0"), ("", "1.2.0"), ("1.0.8-DEBUG", "1.0.9")] {
            assert!(!older(old, new), "{old} {new}");
        }
    }
}
