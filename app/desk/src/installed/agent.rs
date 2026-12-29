//! The same as the buttons of the pages, for an AI agent. A page can only show what is possible. An agent can ask for
//! anything, so [`Home::plan`] looks first if a button for it would be there now. It changes nothing. Its code belongs to
//! exactly what the person was shown: another start of macOS, another stick or other files give another one. It works once.

use super::files::{has_it, no_drive, no_stick, spot, Change};
use super::hibernate::Answer;
use super::repairs::{row_of, runs_without, Do, Problem, Repair};
use super::startup::{startup, Startup};
use super::{day_words, failed, not_kept, overview, Home, Known, Overview};
use crate::editor::Desk;
use hackbook_build::{Host, RealHost};
use hackbook_core::after::Id;
use hackbook_core::make::Failure;
use hackbook_efi::{ChangeLine, Editor, StartLogs};
use hackbook_host::mac::Socket;
use hackbook_types::Sha256Hash;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

/// What only the person can say something about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum About {
    Sound,
    Account,
    Start,
    Sleep,
    Windows,
}

/// One thing that changes something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// `what` is the [`Do::id`] of a card on the page about this problem.
    Repair { problem: Problem, what: String },
    /// How it went, or if something works that Hackbook can't see.
    Tell { about: About, works: bool },
    /// "Update the Stick..."
    Stick,
    /// "Copy to the Drive..."
    Drive,
}

#[derive(Debug)]
enum Step {
    Change(Problem, Change),
    OnDrive(Problem),
    Sleep(Answer),
    Solved(Problem, bool),
    Told(Id, bool),
    Stick,
    Drive,
}

/// What would happen. Nothing has happened yet.
pub struct Plan {
    pub title: String,
    pub text: String,
    /// What the person has to know or to answer beside the yes.
    pub know: Vec<String>,
    /// "SanDisk Ultra", if startup files change.
    pub place: Option<String>,
    pub changes: Vec<ChangeLine>,
    /// Whether these are on the stick or on the drive. Nothing if no files change.
    pub stick: Option<bool>,
    /// macOS asks for the password when it is done.
    pub password: bool,
    pub code: String,
    step: Step,
    /// How much was done before. After anything else was done, this plan is an old one.
    deeds: u64,
}

impl Plan {
    /// It changes settings of macOS and not the startup files, so nothing has to restart.
    pub fn is_about_settings(&self) -> bool {
        matches!(self.step, Step::Sleep(_))
    }

    /// The change that helped goes on the drive, and with that the problem is solved.
    pub fn ends_the_repair(&self) -> bool {
        matches!(self.step, Step::OnDrive(_))
    }
}

/// A change that is still in the files, or did not help.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Tried {
    pub what: String,
    /// "today"
    pub when: String,
    /// Nothing for settings of macOS.
    pub place: Option<String>,
    /// Nothing if nobody has said it yet.
    pub helped: Option<bool>,
}

const ON_DRIVE: &str = "onTheDrive";
const NO_HIBERNATION: &str = "noHibernation";

impl Change {
    fn id(&self) -> String {
        match self {
            Change::Sound { number } => format!("sound:{number}"),
            Change::StayAsleep => "stayAsleep".into(),
            Change::First => "openCoreFirst".into(),
        }
    }
}

impl Do {
    /// The name of a repair. Nothing for what the person does.
    pub fn id(&self) -> Option<String> {
        Some(match self {
            Do::Change { change } => change.id(),
            Do::Drive => ON_DRIVE.into(),
            Do::Hibernation { .. } => NO_HIBERNATION.into(),
            Do::Undo => "undoNoHibernation".into(),
            Do::Settings { .. } | Do::Patcher => return None,
        })
    }
}

fn drive_first() -> Failure {
    failed("The change is only on the stick", &format!("If it helps, it has to go on the drive too. That is the repair {ON_DRIVE}, and it is the answer as well."))
}

/// The person can't have seen that it helped.
fn too_early(place: &str) -> Failure {
    failed("macOS does not run with the change yet", &format!("It is on {place}. Restart, start from there, and see if it helped. Nothing was saved."))
}

impl Home {
    /// The overview for somebody who is not the person. A device beside the PC can have the name of its owner.
    pub fn look_without_names(&self) -> Overview {
        self.look();
        let mut seen = self.last();
        if let Some(sound) = &mut seen.sound {
            let kind = match sound.socket {
                Socket::Own => None,
                Socket::Screen => Some("a screen"),
                Socket::Bluetooth => Some("a Bluetooth device"),
                Socket::Other => Some("another device"),
            };
            if let Some((name, kind)) = sound.output.as_mut().zip(kind) {
                *name = kind.to_owned();
            }
        }
        overview(&seen, &self.known(), RealHost.now())
    }

    /// The page about a problem. `no_wake`: the person says that the PC does not wake up after a sleep.
    pub fn repair_page(&self, problem: Problem, no_wake: bool) -> Repair {
        let view = self.repair(problem);
        // While a change waits for its answer, that one comes first.
        if no_wake && view.no_wake { self.no_wake() } else { view }
    }

    /// "today", or "on 20 December".
    pub fn day(&self, at: u64) -> String {
        day_words(at, RealHost.now(), self.last().offset)
    }

    /// What was tried and is not solved yet, oldest first.
    pub fn tried(&self, problem: Problem) -> Vec<Tried> {
        let known = self.known();
        let mut all: Vec<Tried> = known.tries.get(&problem).into_iter().flatten().map(|tried| Tried {
            what: tried.change.id(),
            when: self.day(tried.at),
            place: Some(tried.drive.clone()),
            helped: tried.failed.then_some(false),
        }).collect();
        all.extend(known.no_hibernation.filter(|_| problem == Problem::Sleep).map(|change| Tried { what: NO_HIBERNATION.into(), when: self.day(change.at), place: None, helped: change.helped }));
        all
    }

    /// What this would do. macOS can ask for the password, because nobody can see the files on the drive before that.
    pub fn plan(&self, wish: &Wish) -> Result<Plan, Failure> {
        match wish {
            Wish::Repair { problem, what } => self.plan_repair(*problem, what),
            Wish::Tell { about, works } => self.plan_answer(*about, *works),
            Wish::Stick => self.plan_stick(),
            Wish::Drive => self.plan_drive(),
        }
    }

    /// Does it, after the person has seen exactly this plan and has said yes. A plan is good for one time, whatever comes of
    /// it: otherwise the same change could be made again after the person has taken it back.
    pub fn act(&self, plan: &Plan) -> Result<(), Failure> {
        let mut first = false;
        self.change_known(|known| {
            first = known.deeds == plan.deeds;
            known.deeds += u64::from(first);
        }).map_err(not_kept)?;
        if !first {
            return Err(failed("Something else was done in between", "Another agent was faster. Nothing was changed by this one. Look at the hackintosh again."));
        }
        match &plan.step {
            Step::Change(problem, change) => self.change(*problem, change.clone()).map(drop),
            Step::OnDrive(problem) => self.change_drive(*problem).and_then(|_| self.solved(*problem, true)),
            Step::Sleep(answer) => self.hibernation(*answer),
            Step::Solved(problem, works) => self.solved(*problem, *works),
            Step::Told(id, works) => self.tell(*id, *works).map(drop),
            Step::Stick => {
                let desk = Desk::default();
                self.open_files(&desk)?;
                self.update_stick(&desk)
            }
            Step::Drive => self.update_drive(),
        }
    }

    /// `state`: everything that must still be the same after the yes. A start of macOS always is a part of it.
    fn planned(&self, step: Step, title: &str, text: &str, state: &Value) -> Plan {
        let (seen, known) = (self.last(), self.known());
        let all = json!([format!("{step:?}"), title, text, state, seen.macos, seen.place, known.boots.last().map(|boot| boot.at), known.deeds]);
        let code = Sha256Hash(Sha256::digest(all.to_string()).into()).to_string()[..12].to_owned();
        Plan { title: title.into(), text: text.into(), know: Vec::new(), place: None, changes: Vec::new(), stick: None, password: false, code, step, deeds: known.deeds }
    }

    fn plan_repair(&self, problem: Problem, what: &str) -> Result<Plan, Failure> {
        let view = self.repair(problem);
        let mut cards: Vec<_> = view.cards.iter().map(|card| (card.act.clone(), card.title.clone(), card.text.clone())).collect();
        // The page offers this one behind its answer "It Works Now".
        if view.drive && !cards.iter().any(|(act, ..)| *act == Do::Drive) {
            cards.push((Do::Drive, "Make the same change on the drive".into(), "Then macOS has it without the stick too.".into()));
        }
        if view.no_wake {
            cards.extend(self.no_wake().cards.into_iter().filter(|card| !view.cards.contains(card)).map(|card| (card.act, card.title, card.text)));
        }
        let Some((act, title, text)) = cards.iter().find(|(act, ..)| act.id().as_deref() == Some(what)) else {
            let names: Vec<_> = cards.iter().filter_map(|(act, ..)| act.id()).collect();
            let now = if names.is_empty() { "Nothing is offered for this now.".to_owned() } else { format!("Offered now: {}.", names.join(", ")) };
            // The reason is on the page. For sleep it can be that the files have to be built again.
            let why = if what == Change::StayAsleep.id() && problem == Problem::Sleep && !view.asks { format!(" The page about it says: {}. {} find_repair has the steps for the person.", view.title, view.text) } else { String::new() };
            return Err(failed("This repair is not offered now", &format!("Something has changed, or it does not fit this problem. {now} Nothing was changed.{why}")));
        };
        let known = self.known();
        let tries = json!(known.tries.get(&problem));
        match act {
            Do::Change { change } => {
                let (area, folder, plan) = self.place_for(change)?;
                let state = json!([tries, area.uuid, area.drive.name, print(&folder)?]);
                let changes = self.with_change(&folder, &area.drive.name, change, plan.as_ref())?.changes()?.0;
                if changes.is_empty() {
                    return Err(has_it(&area.drive.name));
                }
                let back = view.goes.as_ref().map(|goes| goes.back).unwrap_or_default();
                let know = format!("It goes on {}. {back}", area.drive.name);
                Ok(Plan { know: vec![know], place: Some(area.drive.name), stick: Some(area.drive.usb), changes, ..self.planned(Step::Change(problem, change.clone()), title, text, &state) })
            }
            // Nobody could know it before the password. The answer counts all the same.
            Do::Drive if self.used()?.0.drive.usb => {
                let know = vec!["The drive has no startup files yet, so nothing is changed there. The person opens the file Start without the stick on the stick later, and the change comes with it.".into()];
                Ok(Plan { know, ..self.planned(Step::Solved(problem, true), "The change helped", "Hackbook remembers it.", &tries) })
            }
            Do::Drive => {
                let (area, folder, change, plan) = self.last_for_drive(problem)?;
                let state = json!([tries, area.uuid, area.drive.name, print(&folder)?]);
                let changes = self.with_change(&folder, &area.drive.name, &change, plan.as_ref())?.changes()?.0;
                let know = vec!["Do this only if the change helped. It is the answer to that question too.".into(), "Take the stick out and restart afterwards. Keep it in a safe place.".into()];
                Ok(Plan { know, place: Some(area.drive.name), stick: Some(false), changes, ..self.planned(Step::OnDrive(problem), title, text, &state) })
            }
            Do::Hibernation { settings, warning, .. } => {
                let state = json!([format!("{:?}", self.sees_hibernation()), known.no_hibernation]);
                let names = settings.iter().map(|one| one.name).collect::<Vec<_>>().join(", ");
                let mut know = vec!["Only if the person says that this PC does not wake up after a sleep. macOS can't see that.".to_owned(), format!("In macOS: {names}. The settings from before are kept, and undoNoHibernation brings them back.")];
                know.extend(warning.map(str::to_owned));
                Ok(Plan { know, password: true, ..self.planned(Step::Sleep(Answer::TurnOff), title, text, &state) })
            }
            Do::Undo => {
                let state = json!([format!("{:?}", self.sees_hibernation()), known.no_hibernation]);
                Ok(Plan { password: true, ..self.planned(Step::Sleep(Answer::Undo), "Bring back the settings from before", "macOS can then hibernate again during a long sleep. Your files and the startup files stay as they are.", &state) })
            }
            // They have no name, so nobody can ask for them.
            Do::Settings { .. } | Do::Patcher => Err(failed("Only the person can do this", text)),
        }
    }

    fn plan_answer(&self, about: About, works: bool) -> Result<Plan, Failure> {
        let (problem, row) = match about {
            About::Sound => (Some(Problem::Sound), Some(Id::Sound)),
            About::Account => (Some(Problem::Account), Some(Id::Account)),
            About::Start => (None, Some(Id::Start)),
            About::Sleep => (Some(Problem::Sleep), None),
            About::Windows => (Some(Problem::Windows), None),
        };
        if let Some(problem) = problem {
            let view = self.repair(problem);
            if view.waits {
                return Err(failed("Nobody can say it yet", "The PC has to sleep for a night first. To take the change back before that, use the repair undoNoHibernation."));
            }
            if view.asks || view.said_no && works {
                return self.plan_judged(problem, &view, works);
            }
        }
        let Some(row) = row else {
            return Err(failed("There is no question about this now", "Hackbook has made no change for it that waits for an answer. find_repair says what it sees."));
        };
        let known = self.known();
        let name = match row {
            Id::Sound => "The sound",
            Id::Account => "Messages",
            _ => "The start without the stick",
        };
        // What Hackbook sees by itself needs no answer.
        if row == Id::Start && self.last().started.is_some() {
            return Err(failed("Hackbook knows this already", "OpenCore says where this macOS was started from. check_hackintosh has it."));
        }
        let title = if works { format!("{name} works") } else { format!("{name} does not work") };
        Ok(self.planned(Step::Told(row, works), &title, "Hackbook remembers the answer. Nothing on this PC changes.", &json!(known.told.get(&row))))
    }

    /// Something was changed, and the person says how it went.
    fn plan_judged(&self, problem: Problem, view: &Repair, works: bool) -> Result<Plan, Failure> {
        let known = self.known();
        if works && view.no_yes {
            return Err(failed("It can't have helped", "macOS wrote down no waking after the last sleep. Ask the person again."));
        }
        if view.settings {
            let state = json!([format!("{:?}", self.sees_hibernation()), known.no_hibernation]);
            return Ok(if works {
                // After any restart there is a question, because macOS can miss a sleep that ended badly.
                let know = view.night.is_empty().then(|| "macOS has not written down a long sleep since the change. Say yes only if the PC slept for a night after it and woke up.".to_owned());
                Plan { know: know.into_iter().collect(), ..self.planned(Step::Sleep(Answer::Helped), "The change helped", "Hackbook keeps the settings, and the way back too.", &state) }
            } else {
                Plan { password: true, ..self.planned(Step::Sleep(Answer::DidNotHelp), "The change did not help", "Hackbook brings the settings from before back. find_repair says what to try next.", &state) }
            });
        }
        let last = known.tries.get(&problem).and_then(|tries| tries.last());
        if works {
            if let Some(last) = last.filter(|last| view.asks && runs_without(&self.last(), last)) {
                return Err(too_early(&last.drive));
            }
            if view.drive {
                return Err(drive_first());
            }
        }
        let told = row_of(problem).and_then(|row| known.told.get(&row).copied());
        // Numbers for the sound stay in the files until the next one takes their place.
        let back = last.filter(|_| !works && problem != Problem::Sound);
        let files = back.map(|last| print(&self.place_of(last)?)).transpose()?;
        let state = json!([known.tries.get(&problem), told, files]);
        let (title, text) = match (works, back) {
            (true, _) => ("It works now", "Hackbook remembers it."),
            (false, Some(_)) => ("The change did not help", "The startup files from before the change come back. If they were changed again since then, they stay as they are."),
            (false, None) => ("The change did not help", "Hackbook remembers it and offers the next settings. These take the place of the ones that did not help."),
        };
        Ok(Plan { place: back.map(|last| last.drive.clone()), ..self.planned(Step::Solved(problem, works), title, text, &state) })
    }

    /// The files on the drive and on the stick, a state that belongs to exactly these, and those of the drive opened.
    fn both(&self) -> Result<(super::Backups, super::Stick, Value, Desk), Failure> {
        let desk = Desk::default();
        self.open_files(&desk)?;
        let now = self.backups(&desk)?;
        if now.on_stick {
            return Err(no_drive());
        }
        let stick = now.stick.clone().ok_or_else(no_stick)?;
        if stick.same {
            return Err(failed("Both have the same files", &format!("There is nothing to copy between {} and {}.", now.drive, stick.name)));
        }
        let there = self.stick().ok_or_else(no_stick)?;
        let place = |known: Known| known.opened.map(|opened| opened.place);
        let state = json!([place(self.known()), there.uuid, print(&desk.folder()?)?, print(there.folder.as_deref().ok_or_else(no_stick)?)?]);
        Ok((now, stick, state, desk))
    }

    fn plan_stick(&self) -> Result<Plan, Failure> {
        let (now, stick, state, desk) = self.both()?;
        let mut know = Vec::new();
        match now.list.first().and_then(|one| one.started) {
            Some(true) => {}
            Some(false) => know.push(format!("macOS has not started with the files of {} yet. If they don't work, the stick is your way back, so it is better to restart first.", now.drive)),
            None => know.push(format!("OpenCore does not tell if macOS has started with the files of {}. If they don't work, the stick is your way back, so copy them only if you know that they do.", now.drive)),
        }
        if stick.started == Some(true) {
            know.push("macOS was started from the stick this time, with other files than those on the drive. The ones on the stick are replaced.".into());
        }
        know.push(in_an_emergency(&startup(&desk)?, desk.see(Editor::start_logs_on_stick)?));
        know.push("Only the startup files on the stick change. The installer and everything else on it stay, and the files from before are kept on this PC.".into());
        let title = format!("Put the files of {} on {}", now.drive, stick.name);
        Ok(Plan { know, place: Some(stick.name), stick: Some(true), ..self.planned(Step::Stick, &title, "Do this only if macOS starts well from the drive. The stick is your way back, so it should always have files that work.", &state) })
    }

    fn plan_drive(&self) -> Result<Plan, Failure> {
        let (now, stick, state, _) = self.both()?;
        if stick.started != Some(true) {
            return Err(failed("Start macOS from the stick first", "Then you know that its files work. Nothing was changed."));
        }
        let know = vec!["OpenCore, its drivers and the settings change, all of them together. Windows, Linux and your own files stay, and the files from before are kept on this PC.".into(),
            "If the start menu of the stick waits for ever, the one of the drive waits 20 seconds and then starts macOS. The log that the stick writes at every start is off on the drive. Other values that you chose stay.".into(), "Take the stick out and restart afterwards. Keep it in a safe place: it is your way back.".into()];
        let title = format!("Put the files of {} on {}", stick.name, now.drive);
        Ok(Plan { know, place: Some(now.drive), stick: Some(false), ..self.planned(Step::Drive, &title, "macOS was started from the stick this time. With the same files on the drive, it starts like that without the stick too. Do this only if everything works well now.", &state) })
    }
}

/// What the menu and the log of the stick are like with the files of the drive. Both help if something goes wrong, so the
/// person has to know if one of them is missing.
fn in_an_emergency(drive: &Startup, logs: StartLogs) -> String {
    if drive.read_only {
        return "Hackbook can't change these settings, so the stick gets them exactly as they are, with the same wait in the start menu and the same start log.".into();
    }
    let menu = if drive.wait.is_some() {
        "If the start menu of the drive waits 20 seconds, the one of the stick waits for ever. That helps if something goes wrong."
    } else {
        "The start menu is off in the files of the drive, so the stick shows none either. It helps if something goes wrong. If you want it on the stick, turn it on under Startup first."
    };
    let log = match logs {
        StartLogs::Full => "The stick writes a log of every start.",
        StartLogs::Unknown => "The stick writes a start log. How much is in it depends on its OpenCore, and Hackbook does not know this one.",
        StartLogs::Mistakes => "The full start log is off in the files of the drive, so the stick writes down only mistakes and may save no crash report. If you want full logs on the stick, turn them on under Startup first.",
        StartLogs::Off => "The stick writes no start log, because of the settings that you chose for the drive.",
    };
    format!("{menu} {log} Other values that you chose stay.")
}

fn print(folder: &Path) -> Result<String, Failure> {
    spot(folder)?.print(&RealHost).ok_or_else(|| failed("The startup files can't be read", "Nothing was changed. Try it again."))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files of a made-up PC have an OpenCore that nobody knows, so the other words are looked at here.
    #[test]
    fn the_person_hears_which_log_the_stick_writes() {
        let drive = Startup { wait: Some(20), look: None, looks: Vec::new(), text: false, logs: false, changes: 0, read_only: false };
        let full = in_an_emergency(&drive, StartLogs::Full);
        assert!(full.contains("waits for ever") && full.contains("a log of every start"), "{full}");
        let short = in_an_emergency(&drive, StartLogs::Mistakes);
        assert!(short.contains("only mistakes") && !short.contains("every start"), "{short}");
    }
}
