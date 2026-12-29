//! macOS from Apple and the USB stick: what the interface can ask for. The rules are in
//! `hackbook-usb`, and the words and steps in `hackbook-core`.
//!
//! The way of the pages: `about_macos` and `get_macos` first, so that nothing is ever erased for a
//! download that does not end. Then `sticks`, `look_at_stick` and `write`. The files, macOS and
//! the names of the drives stay here. The interface sends back only a number of a stick.

use crate::commands::{open, told, Finished, JobEvent, Jobs, Pcs, Running, Source};
use crate::system::System;
use hackbook_build::{BuildFolder, FinishedBuild, Host, RealHost};
use hackbook_core::macos::{self, Macos};
use hackbook_core::make::{Failure, FailureKind};
use hackbook_core::pc::{self, Pc, Question};
use hackbook_core::stick::{self, Desk, Files, How, Look, Order, Page};
use hackbook_core::{job, sample, usb, versions::Release};
use hackbook_desk::why::{self, Installer};
use hackbook_fetch::recovery::LicenceNoticeAccepted;
use hackbook_fetch::Cancel;
use hackbook_host::StickNote;
use serde::Serialize;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::State;

/// What the pages about macOS and the stick have to keep.
#[derive(Default)]
pub struct Bench {
    /// The person has read the notice about Apple's licence. Asked once in each run.
    agreed: AtomicBool,
    /// The setting for external hard drives and SSDs. The window sends it with the page.
    external: AtomicBool,
    /// macOS as the last job has checked it.
    macos: Mutex<Option<(Release, Arc<Macos>)>>,
    /// Only while the page that asks for a stick is open.
    place: Mutex<Option<Arc<Place>>>,
}

/// The page that asks for a stick, for one PC, macOS and drive.
struct Place {
    of: (usize, Release, String),
    desk: Desk,
    build: FinishedBuild,
    macos: Arc<Macos>,
    /// The name of the PC and its key for the list of drives, for the question after a restart.
    pc: (String, Option<&'static str>, bool),
}

/// The end of the download, for the page.
#[derive(Clone, Debug, Serialize)]
pub struct GotMacos {
    title: String,
    body: String,
    /// Apple has another image than the one that we know.
    note: Option<Question>,
}

#[derive(Serialize)]
pub struct AboutMacos {
    #[serde(flatten)]
    notice: macos::Notice,
    /// The person has said yes in this run already.
    agreed: bool,
}

type Shared<'a> = State<'a, Arc<Bench>>;

fn real(source: &Source) -> Result<&Pc, String> {
    match source {
        Source::Real(pc) => Ok(pc),
        Source::Sample(_) => Err("This is a sample PC, so nothing is downloaded for it.".into()),
    }
}

impl Bench {
    fn about(&self, system: Option<&System>, pc: Option<&Pc>, release: Release) -> Result<AboutMacos, String> {
        let catalogue = pc::catalogue().ok_or("Hackbook's own list of downloads can't be read.")?;
        let (here, whole) = system.map(|system| system.macos_here(release)).unwrap_or_default();
        let [no_network, offline] = pc.map(|pc| [pc.needs_adapter(release), pc.better_offline(release)]).unwrap_or_default();
        Ok(AboutMacos { notice: macos::notice(release, catalogue, here, whole, no_network, offline), agreed: self.agreed.load(Ordering::SeqCst) })
    }

    /// Checks macOS on this PC or downloads it, and keeps it for the stick.
    fn get_macos(&self, system: &System, release: Release, whole: bool, show: impl Fn(hackbook_core::make::Now) + Sync, cancel: &Cancel) -> Result<GotMacos, Failure> {
        let yes = self.agreed.load(Ordering::SeqCst).then(LicenceNoticeAccepted::by_the_user);
        let found = system.with_apple(|fetcher| macos::get(release, whole, fetcher, yes, show, cancel))?;
        let note = found.note.clone();
        *open(&self.macos) = Some((release, Arc::new(found)));
        // An open page has another image.
        *open(&self.place) = None;
        Ok(GotMacos {
            title: "macOS is ready for the stick".into(),
            body: match whole {
                true => format!("All of macOS {} is here and checked. The PC needs no internet for the installation.", release.name()),
                false => format!("We asked Apple for macOS {}. Apple's signature on the download is right.", release.name()),
            },
            note,
        })
    }

    fn place(&self) -> Option<Arc<Place>> {
        open(&self.place).clone()
    }

    /// The page for this PC, macOS and drive. The first call begins to watch: only a stick that is
    /// plugged in after it can be used.
    fn page(&self, system: &System, pc: &Pc, of: (usize, Release, String), working: bool) -> Page {
        let external = self.external.load(Ordering::SeqCst);
        let place = match self.place().filter(|place| place.of == of) {
            Some(place) => Ok(place),
            // A second desk would look into the stick that the first one is writing.
            None if working => return stick::no_page(stick::failure(hackbook_usb::Problem::Working.into())),
            None => {
                self.close();
                self.open_place(system, pc, of)
            }
        };
        self.show(place.and_then(|place| {
            // Not in the middle of a job, which checks the rules again.
            if !working {
                place.desk.allow_external(external);
            }
            place.desk.page()
        }))
    }

    fn show(&self, page: Result<Page, Failure>) -> Page {
        page.unwrap_or_else(|failure| {
            // The next look begins again with a service that is back. Only then, because the person
            // would have to plug the stick in once more.
            if failure.kind == FailureKind::ByHand {
                self.close();
            }
            stick::no_page(failure)
        })
    }

    fn open_place(&self, system: &System, pc: &Pc, of: (usize, Release, String)) -> Result<Arc<Place>, Failure> {
        let ready = system.ready(pc, of.1, &of.2)?;
        let macos = open(&self.macos).clone().filter(|(release, _)| *release == of.1).map(|(_, macos)| macos);
        let macos = macos.ok_or_else(|| Failure::new(FailureKind::NoMacos, "macOS is not ready yet", "Hackbook gets it from Apple before it asks for a stick. No stick was touched."))?;
        let builds = builds(system)?;
        let needed = Files { builds: &builds, build: &ready.build, macos: &macos }.needed()?;
        let desk = Desk::open(system.drives()?, needed, of.1, self.external.load(Ordering::SeqCst))?;
        let place = Arc::new(Place { of, desk, build: ready.build, macos, pc: (pc.view().report.pc, pc.list_key(), pc.is_laptop()) });
        *open(&self.place) = Some(place.clone());
        Ok(place)
    }

    /// The download is deleted, so the pages have to ask for it again.
    pub fn forget_macos(&self) {
        *open(&self.macos) = None;
        self.close();
    }

    /// The person left the page, or the startup files are made again. A stick that is plugged in
    /// now does not count.
    pub fn close(&self) {
        *open(&self.place) = None;
    }
}

fn builds(system: &System) -> Result<BuildFolder<'static>, Failure> {
    static HOST: RealHost = RealHost;
    BuildFolder::open(&HOST, &system.folders.builds).map_err(|error| Failure::from(&hackbook_prepare::PrepareError::from(error)))
}

/// The whole job, on a thread of its own. `is_heard`: the person can read how it ends.
fn work(place: &Place, system: &System, order: Order<'_>, show: &dyn Fn(hackbook_core::make::Now), stop: &hackbook_usb::Stop, is_heard: &dyn Fn() -> bool) -> Result<stick::Done, Failure> {
    let builds = builds(system)?;
    let files = Files { builds: &builds, build: &place.build, macos: &place.macos };
    let note = RefCell::new(None);
    let before = RefCell::new(None);
    let began = || {
        *note.borrow_mut() = StickNote::begin(&system.folders.temporary);
        *before.borrow_mut() = Some(why::forget_installer(&system.folders));
    };
    let (drive, size) = place.desk.page().ok().and_then(|page| page.list.into_iter().find(|entry| entry.id == order.id)).map(|entry| (entry.name, entry.size)).unwrap_or_default();
    let result = stick::write(&place.desk, order, &files, show, stop, &began);
    // The old files can be on it after a repair, and then it is no installer for this choice.
    let new = result.as_ref().ok().filter(|done| done.older.is_none());
    let is_new = new.is_some();
    if let Some(done) = new {
        // Also after an update of a stick for a macOS that runs already: nobody knows yet if it starts with the new files.
        remember(system, &place.build, place.of.1, &place.pc, (drive, size), done.whole);
    }
    // The last checks come after `began`, and they can refuse without a change.
    let untouched = matches!(&result, Err(failure) if failure.stick == Some(hackbook_usb::StickState::NothingChanged));
    let is_older = result.is_ok() && !is_new;
    if let Some(before) = before.take().filter(|_| untouched || is_older) {
        why::put_back(&system.folders, before);
    }
    // If nobody learns now that the stick is not ready, the next start has to say it.
    if let Some(note) = note.take().filter(|_| result.is_ok() || is_heard()) {
        note.end();
    }
    result
}

/// For the question after a restart: "Did macOS start?"
fn remember(system: &System, build: &FinishedBuild, release: Release, (pc, key, laptop): &(String, Option<&'static str>, bool), (drive, size): (String, String), whole: bool) {
    why::made_installer(&system.folders, Installer { build: build.info.id.clone(), release, pc: pc.clone(), drive, size, key: key.map(str::to_owned), laptop: *laptop, made_at: RealHost.now(), runs: false, whole });
}

/// How the job ended, for the page. With older files on the stick it does not go on to the guide.
fn ending(result: Result<stick::Done, Failure>) -> JobEvent {
    match result {
        Ok(stick::Done { older: Some(why), .. }) | Err(why) => JobEvent::Failed(why),
        Ok(done) => JobEvent::Finished(Finished::Stick(done)),
    }
}

fn system() -> Result<System, String> {
    System::of_this_computer().map_err(|failure| format!("{}. {}", failure.title, failure.body))
}

/// What to say before the download: where macOS comes from, its size and Apple's licence.
#[tauri::command(async)]
pub fn about_macos(bench: Shared<'_>, pcs: State<Pcs>, pc: usize, release: Release) -> Result<AboutMacos, String> {
    let source = pcs.get(pc)?;
    let pc = real(&source).ok();
    let system = pc.and_then(|_| system().ok());
    bench.about(system.as_ref(), pc, release)
}

/// Gets macOS from Apple, or checks the one on this PC. `agreed` is the button "I understand,
/// download from Apple", and nothing else. `whole`: all of macOS, for an installation without internet.
#[tauri::command]
pub fn get_macos(jobs: State<Jobs>, bench: Shared<'_>, pcs: State<Pcs>, pc: usize, release: Release, whole: bool, agreed: bool, events: Channel<JobEvent>) -> Result<(), String> {
    let source = pcs.get(pc)?;
    let pc = real(&source)?;
    if pc.opened {
        return Err("This report comes from another PC. Make the stick on that PC.".into());
    }
    if agreed {
        bench.agreed.store(true, Ordering::SeqCst);
    }
    let cancel = Cancel::new();
    let mine = jobs.start(Running::Macos(cancel.clone()))?;
    let bench = bench.inner().clone();
    std::thread::spawn(move || {
        let show = |event| if mine.is_mine() { let _ = events.send(event); };
        show(JobEvent::tasks(macos::tasks(whole)));
        // All of macOS can take hours, and nobody touches the PC meanwhile.
        let _awake = hackbook_usb::keep_awake();
        let result = told("macOS was not finished, and nothing else was changed. Close Hackbook, open it again and try once more.", || {
            System::of_this_computer().and_then(|system| bench.get_macos(&system, release, whole, |now| show(JobEvent::Now(now)), &cancel))
        });
        show(match result {
            Ok(done) => JobEvent::Finished(Finished::Macos(done)),
            Err(failure) => JobEvent::Failed(failure),
        });
    });
    Ok(())
}

/// The page that asks for a stick. Without a PC, or for a sample PC, the made-up sticks.
#[tauri::command(async)]
pub fn sticks(jobs: State<Jobs>, bench: Shared<'_>, pcs: State<Pcs>, pc: Option<usize>, release: Option<Release>, drive: Option<String>, external: bool) -> Result<Page, String> {
    let source = pc.map(|pc| pcs.get(pc)).transpose()?;
    let Some(Source::Real(real)) = source.as_deref() else { return Ok(usb::page(&sample::sticks())) };
    let (Some(pc), Some(release), Some(drive)) = (pc, release, drive) else { return Err("Choose a macOS version and a drive first.".into()) };
    bench.external.store(external, Ordering::SeqCst);
    Ok(match System::of_this_computer() {
        Ok(system) => bench.page(&system, real, (pc, release, drive), jobs.makes_stick()),
        Err(failure) => stick::no_page(failure),
    })
}

/// So long one question waits. The page asks again as long as it is open.
const WAIT: Duration = Duration::from_secs(10);

/// The same page again as soon as a drive has come or gone, and otherwise after a few seconds.
/// `null` if the page was closed.
#[tauri::command]
pub async fn wait_for_sticks(bench: Shared<'_>) -> Result<Option<Page>, String> {
    let bench = bench.inner().clone();
    let wait = move || {
        let place = bench.place()?;
        place.desk.wait(WAIT);
        // Closed in the meantime, or opened for something else.
        bench.place().filter(|now| Arc::ptr_eq(now, &place))?;
        Some(bench.show(place.desk.page()))
    };
    tauri::async_runtime::spawn_blocking(wait).await.map_err(|_| "Something went wrong on our side.".into())
}

#[tauri::command]
pub fn close_sticks(bench: Shared<'_>) {
    bench.close();
}

/// The person has made the stick without Hackbook and says that it is ready. The next start asks how it went, as always.
#[tauri::command(async)]
pub fn made_by_hand(pcs: State<Pcs>, pc: usize, release: Release, drive: &str) -> Result<(), Failure> {
    let of_ours = |words: String| Failure::new(FailureKind::Other, "Something went wrong on our side", words);
    let source = pcs.get(pc).map_err(of_ours)?;
    let pc = real(&source).map_err(of_ours)?;
    let system = System::of_this_computer()?;
    let ready = system.ready(pc, release, drive)?;
    remember(&system, &ready.build, release, &(pc.view().report.pc, pc.list_key(), pc.is_laptop()), ("a USB stick".into(), String::new()), false);
    Ok(())
}

/// The numbers of real sticks are digits. The made-up ones have names.
fn made_up(id: &str) -> Option<usb::Stick> {
    sample::sticks().into_iter().find(|stick| stick.id == id)
}

fn not_open() -> Failure {
    Failure::new(FailureKind::Stick, "Choose your stick again", "The page with the sticks was closed. No stick was touched.")
}

/// What is on one stick, right before the person decides.
#[tauri::command(async)]
pub fn look_at_stick(bench: Shared<'_>, id: &str) -> Result<Look, Failure> {
    match made_up(id) {
        Some(stick) => Ok(usb::look(&stick)),
        None => bench.place().ok_or_else(not_open)?.desk.look(id),
    }
}

/// Whether the button may be pressed. `write` checks everything again.
#[tauri::command]
pub fn may_erase(bench: Shared<'_>, id: &str, typed: &str, saved: Option<bool>) -> Result<bool, String> {
    if let Some(stick) = made_up(id) {
        return Ok(stick.may_erase(typed));
    }
    let answer = bench.place().ok_or_else(not_open).and_then(|place| place.desk.may_erase(id, saved == Some(true), typed));
    answer.map_err(|failure| format!("{}. {}", failure.title, failure.body))
}

/// Makes the stick. `saved` and `typed` are the tick and the word, and `how` is one of the offers.
/// They count for this one job: the next one asks again.
#[tauri::command]
pub fn write(jobs: State<Jobs>, bench: Shared<'_>, id: String, typed: String, saved: Option<bool>, how: Option<How>, events: Channel<JobEvent>) -> Result<(), String> {
    if let Some(stick) = made_up(&id) {
        if !stick.may_erase(&typed) {
            return Err("This stick has files on it. Type ERASE to confirm.".into());
        }
        return jobs.play(job::write(), events);
    }
    let place = bench.place().ok_or_else(|| format!("{}. {}", not_open().title, not_open().body))?;
    let stop = hackbook_usb::Stop::default();
    let how = how.unwrap_or(How::Erase);
    let talk = jobs.start_stick(stop.clone(), JobEvent::tasks(stick::tasks(how)), events)?;
    std::thread::spawn(move || {
        let order = Order { id: &id, how, saved: saved == Some(true), typed: &typed };
        let result = System::of_this_computer().and_then(|system| work(&place, &system, order, &|now| talk.send(JobEvent::Now(now)), &stop, &|| talk.is_heard()));
        talk.end(ending(result));
    });
    Ok(())
}

/// After the window had to be drawn again: goes on with the events of the stick that is being
/// made, or repeats how it ended. `false` if there was none.
#[tauri::command]
pub fn watch_stick(jobs: State<Jobs>, events: Channel<JobEvent>) -> bool {
    jobs.watch(events)
}

/// Whether Hackbook ended while it made a stick, the last time. It says so only once.
#[tauri::command(async)]
pub fn last_stick() -> Option<Question> {
    let system = System::of_this_computer().ok()?;
    StickNote::left(&system.folders.temporary).then(stick::interrupted)
}

/// Opens the folder with the two files from Apple, for people who make the stick by hand.
#[tauri::command]
pub fn show_macos(bench: Shared<'_>) -> Result<(), String> {
    let macos = open(&bench.macos).clone();
    let folder = macos.as_ref().and_then(|(_, macos)| macos.files.dmg.parent()).filter(|folder| folder.is_dir());
    crate::show::open_folder(folder.ok_or("macOS is not on this PC any more.")?)
}

#[cfg(test)]
mod tests;
