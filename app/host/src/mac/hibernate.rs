//! The three settings that let macOS save its memory to the drive during a sleep and turn the PC off. Together they are
//! hibernation, and a hackintosh often does not come back from it.
//!
//! Source: pmset(1) of Apple, "To disable hibernation images completely, ensure hibernatemode standby and autopoweroff are
//! all set to 0." The guide of Dortania turns `standby` and `autopoweroff` off for the same reason (OpenCore Post-Install,
//! "Fixing Sleep", Preparations).
//!
//! ```text
//! Battery Power:
//!  hibernatemode        3
//!  standby              1
//! AC Power:
//!  hibernatemode        3
//!  autopoweroff         1
//! ```

use super::{Denied, Programs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// macOS has its own settings for each of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Power {
    Battery,
    Charger,
    /// A box with a battery that a desktop is plugged into.
    Ups,
}

impl Power {
    /// The head of its lines, and what `pmset` calls it in a command.
    const ALL: [(Power, &'static str, &'static str); 3] = [(Power::Battery, "Battery Power:", "-b"), (Power::Charger, "AC Power:", "-c"), (Power::Ups, "UPS Power:", "-u")];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Setting {
    HibernateMode,
    Standby,
    AutoPowerOff,
}

impl Setting {
    pub const ALL: [Setting; 3] = [Setting::HibernateMode, Setting::Standby, Setting::AutoPowerOff];

    pub fn name(self) -> &'static str {
        match self {
            Setting::HibernateMode => "hibernatemode",
            Setting::Standby => "standby",
            Setting::AutoPowerOff => "autopoweroff",
        }
    }

    /// The only values that `pmset` takes. pmset(1): "hibernatemode supports values of 0, 3, or 25." The others are switches.
    fn takes(self, value: u8) -> bool {
        if self == Setting::HibernateMode { [0, 3, 25].contains(&value) } else { value < 2 }
    }
}

/// Only settings that this Mac lists. The others have no meaning on it.
pub type Hibernation = BTreeMap<Power, BTreeMap<Setting, u8>>;

/// What is set now. `None` if macOS does not tell, or if a value is there that nobody could set again afterwards.
pub fn hibernation(programs: &dyn Programs) -> Option<Hibernation> {
    read(&String::from_utf8_lossy(&programs.ask("/usr/bin/pmset", &["-g", "custom"])?))
}

pub(super) fn read(text: &str) -> Option<Hibernation> {
    let mut all = Hibernation::new();
    let mut now = None;
    for line in text.lines() {
        if !line.starts_with(char::is_whitespace) {
            now = Power::ALL.into_iter().find(|(_, head, _)| line.trim_end() == *head).map(|(power, ..)| power);
            continue;
        }
        let mut words = line.split_whitespace();
        let (Some(power), Some(name)) = (now, words.next()) else { continue };
        let Some(setting) = Setting::ALL.into_iter().find(|setting| setting.name() == name) else { continue };
        let value = words.next()?.parse().ok().filter(|value| setting.takes(*value))?;
        all.entry(power).or_default().insert(setting, value);
    }
    (!all.is_empty()).then_some(all)
}

/// The settings that would have to change, with the values that they have now.
pub fn turned_on(now: &Hibernation) -> Hibernation {
    let on = now.iter().map(|(power, settings)| (*power, settings.iter().filter(|(_, value)| **value != 0).map(|(setting, value)| (*setting, *value)).collect::<BTreeMap<_, _>>()));
    on.filter(|(_, settings)| !settings.is_empty()).collect()
}

/// The same settings, all of them off.
pub fn off(settings: &Hibernation) -> Hibernation {
    settings.iter().map(|(power, settings)| (*power, settings.keys().map(|setting| (*setting, 0)).collect())).collect()
}

/// macOS asks for the password in its own window. Fine if macOS has all of these values afterwards.
pub fn set_hibernation(programs: &dyn Programs, wanted: &Hibernation) -> Result<(), Denied> {
    programs.ask_password(&command(wanted).ok_or(Denied::Failed)?, "Hackbook wants to change how this PC sleeps.")?;
    let now = hibernation(programs).unwrap_or_default();
    let all = wanted.iter().all(|(power, settings)| settings.iter().all(|(setting, value)| now.get(power).and_then(|now| now.get(setting)) == Some(value)));
    if all { Ok(()) } else { Err(Denied::Failed) }
}

/// Fixed words and checked numbers, because it runs with all rights. `None` if there is nothing to set.
fn command(wanted: &Hibernation) -> Option<String> {
    let mut command = String::from("/usr/bin/pmset");
    for (power, _, flag) in Power::ALL {
        let Some(settings) = wanted.get(&power).filter(|settings| !settings.is_empty()) else { continue };
        command.push(' ');
        command.push_str(flag);
        for (setting, value) in settings {
            if !setting.takes(*value) {
                return None;
            }
            command.push_str(&format!(" {} {value}", setting.name()));
        }
    }
    command.contains(" -").then_some(command)
}
