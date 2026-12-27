//! The same question for an AI agent: what the person saw, and what to try next. Only reads, and remembers nothing.

use super::*;
use hackbook_efi::OPENCORE_FILE;
use hackbook_startlog::seen::By;
use serde_json::{json, Value};

/// One thing to try.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Proposed {
    pub id: &'static str,
    /// "hackbook" changes the files, "person" does it at the PC or in its BIOS.
    pub by: By,
    pub about: String,
    /// Where the advice is from. Empty if the log or the line itself says it.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub source: &'static str,
    /// For `change_files`, with the drive as `files`.
    pub changes: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Proposal {
    pub drive: String,
    /// The files that `changes` are for.
    pub files: String,
    /// What the log or the typed line says for certain, or what is known about this place.
    pub reason: String,
    pub text: String,
    /// The log or the line names the reason, so the picture does not count.
    pub reason_is_known: bool,
    /// The last line, without serial numbers.
    pub last_line: String,
    /// One at a time, in this order.
    pub steps: Vec<Proposed>,
    /// Changes of Hackbook's window that are in the files.
    pub in_the_files_now: Vec<String>,
    /// The window has changed something since the last start but one, and nobody has said if that helped.
    pub ask_if_the_last_change_helped: bool,
}

fn set(path: &str, to: Value) -> Value {
    json!({ "do": "set", "path": path, "to": to })
}

fn change(setting: Setting) -> Option<Value> {
    Some(match setting {
        Setting::Switch(path, on) => set(path, on.into()),
        Setting::Text(path, text) => set(path, text.into()),
        Setting::Data(path, bytes) => set(path, bytes.into()),
        Setting::Option { word, value: Some(value) } => json!({ "do": "option", "word": word, "value": value }),
        Setting::Option { word, value: None } => json!({ "do": "option", "word": word }),
        // Several steps in one list. The id works in `build_files`.
        Setting::HiddenTable(_) => return None,
    })
}

/// The repair that the window has a button for. Nothing if it is no change of the files.
pub(super) fn repair(work: &Work) -> Option<Proposed> {
    let (about, changes) = match work {
        Work::Get(files) if files.iter().any(|file| file == OPENCORE_FILE) => ("Turn the full start logs on.".to_owned(), vec![json!({ "do": "startLogs", "on": true })]),
        Work::Logs => ("Turn the full start logs on.".to_owned(), vec![json!({ "do": "startLogs", "on": true })]),
        Work::Get(files) => (format!("Add {}. Hackbook downloads what is missing.", files.join(" and ")), vec![json!({ "do": "addDrivers", "files": files })]),
        Work::Fix(id) => ("Repair the mistake in the files.".to_owned(), vec![json!({ "do": "fix", "id": id })]),
        Work::Set(settings) => ("Change the setting.".to_owned(), settings.iter().cloned().filter_map(change).collect()),
        // `restore_files` does that.
        Work::Earlier { .. } => return None,
    };
    Some(Proposed { id: REPAIR, by: By::Hackbook, about, source: "", changes })
}

/// How an agent makes the change.
fn changes(desk: &Desk, id: &str, laptop: bool) -> Vec<Value> {
    match id {
        CLOCKS => vec![json!({ "do": "addDrivers", "files": [words::CLOCK_DRIVER] })],
        NEXT_PLATFORM => platform(desk).and_then(|now| next_platform(&now, laptop)).map(|next| set(PLATFORM, next.into())).into_iter().collect(),
        _ => settings_of(desk, id, false).into_iter().filter_map(change).collect(),
    }
}

/// What to try after a start from this drive. `seen` is one of [`SEEN`], `vain` the steps that did not help.
pub fn try_next(folder: &Path, seen: &str, line: &str, vain: Vec<String>) -> Result<Proposal, Failure> {
    let folder = logs::place_of(folder).ok_or_else(|| failure("There is nothing from OpenCore here", "Take the drive that the PC was started from. It has a folder EFI on it."))?;
    let good = seen == INSTALLER;
    let seen = if good { None } else { Some(Seen::of(seen).ok_or_else(nothing_to_do)?) };
    let visit = Visit::default();
    let why = visit.why_in(&folder, place(&folder), memory())?;
    let line = seen::clean(line, &visit.desk.secrets());
    visit.here(|here| {
        let mut said = Proposal {
            drive: here.place.name.clone(), files: folder.display().to_string(), reason: why.title.clone(), text: why.text.clone(), reason_is_known: true,
            last_line: line.clone(), steps: Vec::new(), in_the_files_now: here.all.clone(), ask_if_the_last_change_helped: why.ask,
        };
        let Some(seen) = seen else {
            said.reason = "This start was good".into();
            said.text = "The installer or macOS appeared, so the startup files work. Change nothing. macOS restarts by itself a few times while it installs.".into();
            said.ask_if_the_last_change_helped = false;
            return Ok(said);
        };
        let laptop = here.screen.facts.laptop == Some(true);
        // The steps for a known reason, and its text. A change that did not help is no next one: the same id would switch it back.
        let named = |here: &Here, tries: &[words::Try], text: &str| -> (Vec<Proposed>, String) {
            let failed = |id: &str| vain.iter().any(|old| old == id);
            let mut first = here.repair.as_ref().and_then(repair);
            // Every reason has its repair under the same id, so the one that failed can be another.
            if let Some(first) = first.as_mut().filter(|_| failed(REPAIR)) {
                first.about.push_str(" If the PC was started with exactly this change and stopped at the same place, don't make it again.");
            }
            let more = tries.iter().filter(|one| !failed(one.id)).map(|one| Proposed { id: one.id, by: By::Hackbook, about: format!("{}. {}", one.title, one.text), source: "", changes: changes(&visit.desk, one.id, laptop) });
            let steps: Vec<_> = first.into_iter().chain(more).collect();
            let text = if steps.is_empty() && !tries.is_empty() { words::without_promise(text) } else { text.to_owned() };
            (steps, text)
        };
        if !why.question {
            // The log names the reason, so its repair is the next step.
            (said.steps, said.text) = named(here, &why.tries, &why.text);
            if why.compared == Some(words::LATER) {
                said.text = format!("{} {}", said.text, words::LATER);
            }
            return Ok(said);
        }
        here.screen.sight = Some(Sight { seen, line });
        here.screen.vain.extend(vain.iter().cloned());
        let found = here.found().ok_or_else(nothing_to_do)?;
        let answer = here.answer().ok_or_else(nothing_to_do)?;
        (said.reason, said.text, said.reason_is_known) = (answer.title, answer.text, found.reason.is_some());
        if let Some(why) = &answer.why {
            (said.steps, said.text) = named(here, &why.tries, &why.text);
            return Ok(said);
        }
        said.steps = found.steps.iter().map(|step| Proposed { id: step.id, by: step.by, about: step.about.to_owned(), source: step.source, changes: changes(&visit.desk, step.id, laptop) }).collect();
        Ok(said)
    })
}
