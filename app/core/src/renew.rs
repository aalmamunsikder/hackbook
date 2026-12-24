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
    /// Empty if they are from this version, or if new files would be the same.
    pub fn gains(&self, release: Release, drive: &str, old: &Old<'_>) -> Vec<Gain> {
        if !older(old.app, env!("CARGO_PKG_VERSION")) {
            return Vec::new();
        }
        self.what_is_new(release, drive, old).unwrap_or_default()
    }

    fn what_is_new(&self, release: Release, drive: &str, old: &Old<'_>) -> Option<Vec<Gain>> {
        let catalogue = catalogue()?;
        let gain = |icon, title: String, text: &str| Gain { icon, title, text: text.to_owned() };
        let mut gains = Vec::new();
        let now = catalogue.components.iter().find(|part| part.id.to_string().starts_with("opencore"))?.version.as_str();
        if older(old.opencore, now) {
            gains.push(gain("download", format!("OpenCore {now}"), &format!("Your files have {}.", old.opencore)));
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

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(older("1.9.0", "1.10.0") && older("1.0.7", "1.0.8"));
        for (old, new) in [("1.2.0", "1.2.0"), ("1.3.0", "1.2.0"), ("", "1.2.0"), ("1.0.8-DEBUG", "1.0.9")] {
            assert!(!older(old, new), "{old} {new}");
        }
    }
}
