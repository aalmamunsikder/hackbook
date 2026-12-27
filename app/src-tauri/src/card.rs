//! "Tell Others How It Went": what the sheet shows, what is copied, and the form that opens in the browser. The lines
//! come from `hackbook_core::card`. The window gets them to show, and gives back only what the person has typed.

use crate::commands::{open, root, Pcs, Source};
use crate::installed::Area;
use crate::show;
use hackbook_core::card::{Answer, Card, HowFar, Row};
use hackbook_core::make::{Failure, FailureKind};
use hackbook_core::versions::Release;
use hackbook_desk::after::After;
use hackbook_desk::card::{in_macos, last_pc};
use hackbook_desk::why::{self, Installer};
use serde::Deserialize;
use std::sync::Mutex;
use tauri::State;

/// The card that the sheet shows now.
#[derive(Default)]
pub struct Prepared(Mutex<Option<Card>>);

/// The page that the person comes from.
#[derive(Debug, Deserialize)]
#[serde(tag = "at", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum From {
    /// "Your Hackintosh", in macOS.
    Home,
    /// Everything works after installing.
    Finish { pc: usize, release: Release, drive: String },
    /// A start that stopped. `reached`: how many stages it passed, if the log says so. `last`: the line that the person
    /// has typed. `tried`: names of changes that did not help, if somebody has asked for them.
    Stop { reached: Option<usize>, #[serde(default)] last: String, #[serde(default)] tried: Option<Vec<String>> },
    /// "Get Help" on any other page.
    Help,
}

/// What the person can change in the sheet.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Typed {
    pc: Option<String>,
    last: Option<String>,
    how_far: Option<HowFar>,
}

fn sample() -> Failure {
    Failure::new(FailureKind::Other, "This is a sample PC", "It is made up, so there is nothing to tell. With your own PC, Hackbook shows here which lines would become public.")
}

fn last_checked(pc: Option<&Source>, installer: Option<&Installer>) -> Result<Card, Failure> {
    match pc {
        Some(Source::Sample(_)) => Err(sample()),
        Some(Source::Real(pc)) => Ok(last_pc(Some(pc), installer)),
        // After a restart nobody has checked this PC yet. A look takes a moment and changes nothing.
        None => Ok(last_pc(hackbook_core::pc::check(&root()).ok().as_ref(), installer)),
    }
}

/// The lines for the sheet. Takes a few seconds in macOS, because Hackbook looks once more.
#[tauri::command(async)]
pub fn prepare_card(area: State<Area>, pcs: State<Pcs>, prepared: State<Prepared>, from: From) -> Result<Vec<Row>, Failure> {
    let gone = |error: String| Failure::new(FailureKind::Other, "Check this PC again", error);
    let card = match (from, &area.0) {
        (From::Home | From::Help, Some(home)) => in_macos(&home.look()),
        (From::Home, None) => return Err(Failure::new(FailureKind::Other, "This needs macOS", "Open Hackbook in the macOS of your hackintosh.")),
        (From::Finish { pc, release, drive }, _) => match &*pcs.get(pc).map_err(gone)? {
            Source::Sample(_) => return Err(sample()),
            Source::Real(pc) => {
                let view = After { pc, release, drive: &drive }.view();
                Card::of(pc, Some(release)).with_answers(view.checks.iter().map(|row| Answer::told(row.check.title, row.answer)).collect())
            }
        },
        (From::Stop { reached, last, tried }, _) => last_checked(pcs.newest().as_deref(), why::installer().as_ref())?.stopped(reached.map(HowFar::passed), &last, tried.as_deref()),
        (From::Help, None) => {
            let installer = why::installer();
            let card = last_checked(pcs.newest().as_deref(), installer.as_ref())?;
            card.with(None, None, installer.filter(|last| last.runs).map(|_| HowFar::Runs))
        }
    };
    let rows = card.rows();
    *open(&prepared.0) = Some(card);
    Ok(rows)
}

fn finished(prepared: &Prepared, typed: &Typed) -> Result<Card, Failure> {
    let card = open(&prepared.0).clone().ok_or_else(|| Failure::new(FailureKind::Other, "Open this once more", "Close it, and choose Tell Others How It Went again."))?;
    Ok(card.with(typed.pc.as_deref(), typed.last.as_deref(), typed.how_far))
}

/// To copy. The same lines as in the form.
#[tauri::command]
pub fn card_text(prepared: State<Prepared>, typed: Typed) -> Result<String, Failure> {
    Ok(finished(&prepared, &typed)?.text())
}

/// Opens the form in the browser of the person. Nothing is public until they send it there.
#[tauri::command(async)]
pub fn open_card(prepared: State<Prepared>, typed: Typed) -> Result<(), Failure> {
    show::open_form(&finished(&prepared, &typed)?.address()).map_err(|body| Failure::new(FailureKind::Other, "The browser could not be opened", body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_made_up_pc_is_not_told_to_anybody() {
        assert_eq!(last_checked(Some(&Source::Sample(hackbook_core::sample::ready())), None).unwrap_err().title, "This is a sample PC");
    }

    #[test]
    fn a_test_opens_no_browser() {
        assert_eq!(show::open_form(&Card::default().address()).is_err(), std::env::var_os("HACKBOOK_BROWSER").is_none());
    }

    #[test]
    fn what_the_window_sends_is_understood() {
        let from = |text: &str| serde_json::from_str::<From>(text);
        assert!(matches!(from(r#"{"at":"stop","reached":4,"last":"x","tried":["Another USB socket"]}"#), Ok(From::Stop { reached: Some(4), .. })));
        assert!(matches!(from(r#"{"at":"stop","reached":null}"#), Ok(From::Stop { reached: None, .. })));
        assert!(matches!(from(r#"{"at":"finish","pc":0,"release":"sequoia","drive":"x"}"#), Ok(From::Finish { .. })));
        assert!(from(r#"{"at":"home"}"#).is_ok() && from(r#"{"at":"help"}"#).is_ok());
        let typed: Typed = serde_json::from_str(r#"{"pc":"x","howFar":"no_menu"}"#).unwrap();
        assert_eq!((typed.pc.as_deref(), typed.last, typed.how_far), (Some("x"), None, Some(HowFar::NoMenu)));
    }
}
