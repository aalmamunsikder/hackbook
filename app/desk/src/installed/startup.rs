//! How this PC starts: the few settings of the start menu that people really change. All others are in the editor.

use super::failed;
use crate::editor::Desk;
use hackbook_core::make::Failure;
use hackbook_config::MENU_THEME;
use hackbook_efi::{Edit, Editor, StartLogs, To, PICTURE_MENU};
use serde::{Deserialize, Serialize};

/// A look of the start menu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Look {
    /// The value of `PickerVariant`: `Blackosx\\BsxM1`
    pub id: String,
    /// `BsxM1`
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Startup {
    /// Nothing if the menu does not come up.
    pub wait: Option<i64>,
    /// The `id` of one of `looks`. Nothing if it is OpenCore's list of words.
    pub look: Option<String>,
    /// Hackbook's own one is always there, then those that are in the files.
    pub looks: Vec<Look>,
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
    Look(Option<String>),
    Text(bool),
    Logs(bool),
}

/// The look that is in use, if it has pictures.
fn look(editor: &Editor) -> Option<String> {
    let pictures = editor.text("Misc/Boot/PickerMode").as_deref() == Some("External") && editor.can_show_pictures();
    pictures.then(|| editor.text("Misc/Boot/PickerVariant").unwrap_or_default())
}

fn same(one: &str, other: &str) -> bool {
    one.replace('/', "\\").eq_ignore_ascii_case(&other.replace('/', "\\"))
}

fn looks(editor: &Editor, now: Option<&str>) -> Vec<Look> {
    let mut all = vec![now.filter(|now| same(now, MENU_THEME)).unwrap_or(MENU_THEME).to_owned()];
    for look in now.map(str::to_owned).into_iter().chain(editor.looks()) {
        if !all.iter().any(|known| same(known, &look)) {
            all.push(look);
        }
    }
    all.into_iter().map(|id| {
        // With these OpenCore chooses one of its own looks.
        let own = matches!(id.as_str(), "" | "Auto" | "Default");
        let name = if own { "OpenCore's pictures" } else { id.rsplit(['\\', '/']).next().unwrap_or(&id) }.to_owned();
        Look { id, name }
    }).collect()
}

pub fn startup(desk: &Desk) -> Result<Startup, Failure> {
    desk.see(|editor| {
        let shown = editor.is_switched_on("Misc/Boot/ShowPicker") != Some(false);
        let look = look(editor);
        Startup {
            wait: shown.then(|| editor.number("Misc/Boot/Timeout").unwrap_or(0)),
            looks: looks(editor, look.as_deref()),
            look,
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
        Set::Look(None) => put("Misc/Boot/PickerMode", To::Text("Builtin".into())),
        Set::Look(Some(id)) => {
            let (known, driver) = desk.see(|editor| (looks(editor, look(editor).as_deref()), editor.has_picture_menu()))?;
            if !known.iter().any(|look| look.id == id) {
                return Err(failed("This look is not in the files", "Open the page again."));
            }
            if !driver {
                desk.get_drivers(&[PICTURE_MENU.to_owned()])?;
            }
            desk.use_look(&id)
        }
        Set::Text(on) => desk.edit(&Edit::Option { word: "-v".into(), value: on.then(String::new) }),
        Set::Logs(on) => desk.start_logs(on),
    }
}
