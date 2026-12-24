//! How this PC starts: the few settings of the start menu that people really change. All others are in the editor.

use super::failed;
use crate::editor::Desk;
use hackbook_core::make::Failure;
use hackbook_efi::{Edit, StartLogs, To, PICTURE_MENU};
use serde::{Deserialize, Serialize};

/// The look of the start menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    Pictures,
    Words,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Startup {
    /// Nothing if the menu does not come up.
    pub wait: Option<i64>,
    pub look: Look,
    /// `BsxM1`
    pub theme: Option<String>,
    /// Text instead of the Apple logo.
    pub text: bool,
    pub logs: bool,
    pub changes: usize,
    pub read_only: bool,
}

/// One of them. Only the one that the person has touched.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Set {
    /// Seconds. 0 waits for the person, and nothing means no menu.
    Wait(Option<u32>),
    Look(Look),
    Text(bool),
    Logs(bool),
}

pub fn startup(desk: &Desk) -> Result<Startup, Failure> {
    desk.see(|editor| {
        let shown = editor.is_switched_on("Misc/Boot/ShowPicker") != Some(false);
        let pictures = editor.text("Misc/Boot/PickerMode").as_deref() == Some("External") && editor.can_show_pictures();
        let theme = editor.text("Misc/Boot/PickerVariant").and_then(|name| name.rsplit(['\\', '/']).next().map(str::to_owned)).filter(|name| !name.is_empty() && name != "Auto");
        Startup {
            wait: shown.then(|| editor.number("Misc/Boot/Timeout").unwrap_or(0)),
            look: if pictures { Look::Pictures } else { Look::Words },
            theme: theme.filter(|_| pictures),
            text: editor.has_option("-v"),
            logs: editor.status().logs == StartLogs::Full,
            changes: editor.changes().len(),
            read_only: !editor.can_change(),
        }
    })
}

pub fn set(desk: &Desk, what: Set) -> Result<(), Failure> {
    let put = |place: &str, to: To| desk.edit(&Edit::Set { path: desk.way_to(place)?, to });
    match what {
        Set::Wait(None) => put("Misc/Boot/ShowPicker", To::On(false)),
        Set::Wait(Some(seconds)) if seconds <= 300 => {
            put("Misc/Boot/ShowPicker", To::On(true))?;
            put("Misc/Boot/Timeout", To::Text(seconds.to_string()))
        }
        Set::Wait(Some(_)) => Err(failed("That is too long", "Choose at most five minutes.")),
        Set::Look(Look::Words) => put("Misc/Boot/PickerMode", To::Text("Builtin".into())),
        // It brings the pictures too if they are missing.
        Set::Look(Look::Pictures) if desk.see(|editor| editor.can_show_pictures())? => put("Misc/Boot/PickerMode", To::Text("External".into())),
        Set::Look(Look::Pictures) => desk.get_drivers(&[PICTURE_MENU.to_owned()]),
        Set::Text(on) => desk.edit(&Edit::Option { word: "-v".into(), value: on.then(String::new) }),
        Set::Logs(on) => desk.start_logs(on),
    }
}
