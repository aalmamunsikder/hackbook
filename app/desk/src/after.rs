//! "After Installing": what the person has said about each part of macOS, and what helps. The questions and the words
//! are in `hackbook_core::after`. This keeps the answers and changes the files.

use crate::editor::Desk;
use crate::real::{kept_ports, open_store};
use crate::why::{self, Done, Visit, SOUND};
use hackbook_build::{Host, RealHost};
use hackbook_core::advice::Advice;
use hackbook_core::after::{self, Answers, Check, Fix, Id, View};
use hackbook_core::first::{self, Outcome};
use hackbook_core::graphics::Graphics;
use hackbook_core::make::{Failure, FailureKind};
use hackbook_core::pc::{self, Pc};
use hackbook_core::versions::Release;
use hackbook_efi::Edit;
use hackbook_host::{Folders, IdentityStore, PcKey};
use hackbook_usb::start_list::Step;
use std::path::PathBuf;

/// One PC with one macOS on one of its drives.
pub struct After<'a> {
    pub pc: &'a Pc,
    pub release: Release,
    pub drive: &'a str,
}

fn not_saved() -> Failure {
    Failure::new(FailureKind::Other, "This could not be saved", "Check that your drive has free space, and try again.")
}

/// To take OpenCore out again, the helper has to know which drive is meant. The page does not name one, and with two
/// drives of Hackbook nobody could tell.
fn known_place(step: Step, answers: &Answers) -> Option<String> {
    let listed = answers.listed.as_ref().filter(|_| step == Step::Out)?;
    Some(listed.place.id.clone()).filter(|id| !id.is_empty())
}

impl After<'_> {
    fn store(&self) -> Option<(Folders, IdentityStore, PcKey)> {
        // A report can come from another PC of the same kind.
        let (folders, store) = open_store().filter(|_| !self.pc.opened)?;
        Some((folders, store, PcKey::of(&self.pc.detection.profile).ok()?))
    }

    fn answers(&self) -> Answers {
        self.store().and_then(|(_, store, key)| store.after(&key, pc::mac(self.release))).unwrap_or_default()
    }

    fn keep(&self, answers: &Answers) -> Result<(), Failure> {
        let (_, store, key) = self.store().ok_or_else(not_saved)?;
        store.remember_after(&key, pc::mac(self.release), answers).map_err(|_| not_saved())
    }

    /// Of the last finished files, also if the person has deleted them.
    fn advice(&self) -> Option<Advice> {
        let (_, store, key) = self.store()?;
        Some(store.about_last_files::<Advice>(&key, pc::mac(self.release))?.advice)
    }

    fn checks(&self) -> Vec<Check> {
        self.pc.checks(self.release, self.drive)
    }

    fn view_of(&self, answers: &Answers) -> View {
        let mut view = after::view(self.pc.name(), self.release, self.checks(), answers);
        view.graphics = self.pc.graphics(self.release, self.drive).map(|pages| Graphics { done: answers.patched, ..pages });
        view
    }

    pub fn view(&self) -> View {
        self.view_of(&self.answers())
    }

    /// The person has tried it in macOS.
    pub fn tell(&self, id: Id, works: bool) -> Result<View, Failure> {
        let mut answers = self.answers();
        answers.tell(id, works, self.advice().and_then(|advice| advice.sound()), RealHost.now());
        self.keep(&answers)?;
        Ok(self.view_of(&answers))
    }

    /// The person has done the steps for the graphics in macOS.
    pub fn patched(&self) -> Result<View, Failure> {
        let mut answers = self.answers();
        answers.patched = true;
        answers.works.remove(&Id::Picture);
        self.keep(&answers)?;
        Ok(self.view_of(&answers))
    }

    /// Something was changed for it, so it has to be tried again.
    pub fn open_again(&self, id: Id) -> Result<View, Failure> {
        let mut answers = self.answers();
        answers.open_again(id);
        // New files come on the stick, and the ones for the graphics have to be changed in macOS again.
        answers.patched = false;
        self.keep(&answers)?;
        Ok(self.view_of(&answers))
    }

    /// What helps when this part does not work.
    pub fn fix(&self, id: Id) -> Result<Fix, Failure> {
        let check = self.checks().into_iter().find(|check| check.id == id).ok_or_else(not_saved)?;
        let advice = self.advice().unwrap_or_else(after::no_advice);
        let ports = !self.pc.opened && open_store().is_some_and(|(_, store)| {
            kept_ports(&store, self.pc, &crate::root()).is_some() || crate::real::watch_ports(&store, self.pc, hackbook_ports::read(&crate::root())).is_some()
        });
        Ok(self.pc.fix(self.release, &check, &self.answers(), &advice, ports, crate::first::here().filter(|_| !self.pc.opened).as_deref()))
    }

    /// Changes the start list of this PC. Nothing is lost if that can't be remembered: the page then begins again.
    pub fn start_list(&self, step: Step, place: Option<&str>) -> Result<Outcome, Failure> {
        let place = place.map(str::to_owned).or_else(|| known_place(step, &self.answers()));
        let (outcome, listed) = first::outcome(step, crate::first::change(step, place.as_deref())?)?;
        if let Some(listed) = listed {
            let mut answers = self.answers();
            answers.listed = listed;
            answers.works.remove(&Id::Start);
            let _ = self.keep(&answers);
        }
        Ok(outcome)
    }

    /// Changes the number on the drive that `visit` has planned, and then in the finished files on this computer, so that
    /// a stick made from them later has it too. Also gives their new folder.
    pub fn put_sound(&self, visit: &Visit, number: u16) -> Result<(Done, Option<PathBuf>), Failure> {
        let done = visit.apply()?;
        let folder = self.keep_sound(number);
        let mut answers = self.answers();
        answers.open_again(Id::Sound);
        answers.silent.retain(|other| *other != number);
        self.keep(&answers)?;
        Ok((done, folder))
    }

    /// The person can have deleted the finished files. Then only the number is kept, for the next ones.
    fn keep_sound(&self, number: u16) -> Option<PathBuf> {
        let (_, store, key) = self.store()?;
        let release = pc::mac(self.release);
        let old = store.about_last_files::<Advice>(&key, release)?.build;
        let folder = change_own(&old, number);
        let mut last = store.about_last_files::<Advice>(&key, release)?;
        if last.build != old {
            why::follow(&old, &last.build);
        }
        last.advice.use_sound(number);
        let used: Vec<String> = last.advice.tries.iter().filter(|one| one.used).map(|one| one.id.clone()).collect();
        store.remember_files(&key, release, &last).ok()?;
        store.remember_tries(&key, release, &used).ok()?;
        folder
    }
}

fn change_own(build: &str, number: u16) -> Option<PathBuf> {
    let desk = Desk::default();
    desk.open_own(build).ok()?;
    desk.edit(&Edit::Sound { number }).ok()?;
    let (_, mark) = desk.changes().ok()?;
    desk.save(&mark).ok()?.1
}

/// The change of [`Visit::plan`] for this number.
pub fn sound(number: u16) -> String {
    format!("{SOUND}{number}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use hackbook_core::first::Listed;
    use hackbook_usb::start_list::Place;

    #[test]
    fn the_drive_is_known_when_opencore_is_taken_out_again() {
        let listed = |id: &str| Answers { listed: Some(Listed { step: Step::Always, place: Place { id: id.into(), drive: "WD Blue".into(), systems: Vec::new() } }), ..Answers::default() };
        assert_eq!(known_place(Step::Out, &listed("c12a7328")).as_deref(), Some("c12a7328"));
        // The other steps can have several to choose from, and the person says which.
        assert_eq!(known_place(Step::Once, &listed("c12a7328")), None);
        assert!(known_place(Step::Out, &listed("")).is_none() && known_place(Step::Out, &Answers::default()).is_none());
    }
}
