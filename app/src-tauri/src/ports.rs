//! The check of the USB ports: what the interface can ask for. The rules are in `hackbook-ports`,
//! and the words in `hackbook-core`. Everything is only read, except for the result, which is
//! kept beside the other things that Hackbook remembers about this PC.

use crate::commands::{open, root, Pcs, Source};
use crate::real::{kept_ports, open_store, remember_sockets, saved_ports, watch_anew, watch_ports};
use hackbook_core::pc::{Pc, Question};
use hackbook_core::ports::{Change, Page, Watch};
use hackbook_host::PcKey;
use hackbook_ports::Scan;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, State};

/// The check that has begun. It ends when its result is kept.
#[derive(Default)]
pub struct Checking {
    watch: Mutex<Option<Arc<Mutex<Watch>>>>,
    /// Only one look at a time, so that an older one never counts after a newer one.
    turn: Mutex<()>,
}

type Shared<'a> = State<'a, Arc<Checking>>;

const NOT_SAVED: &str = "Hackbook could not save what it has found. Check that your drive has free space, and try again.";

impl Checking {
    /// `again`: the person wants to try the sockets, whatever the firmware says.
    fn begin(&self, root: &Path, start: impl FnOnce(Scan) -> Option<Watch>, again: bool) -> Option<Page> {
        let watch = start(hackbook_ports::read(root))?;
        if let Some(page) = watch.known().filter(|_| !again) {
            return Some(page);
        }
        let page = watch.page();
        *open(&self.watch) = Some(Arc::new(Mutex::new(watch)));
        Some(page)
    }

    fn now(&self) -> Option<Arc<Mutex<Watch>>> {
        open(&self.watch).clone()
    }

    fn close(&self) {
        *open(&self.watch) = None;
    }

    /// Looks at the ports, and then tells the check. A device that does not answer can hold up the look for long, and
    /// meanwhile the person has to be able to use the table.
    fn take_a_look<'a>(&self, root: &Path, watch: &'a Mutex<Watch>) -> MutexGuard<'a, Watch> {
        let _turn = open(&self.turn);
        let scan = hackbook_ports::read(root);
        let mut watch = open(watch);
        watch.look(scan);
        watch
    }

    /// A change in the table. The first one opens it, also if no check has begun. `None` if there is no table any more.
    fn change(&self, root: &Path, start: impl FnOnce(Scan) -> Option<Watch>, change: &Change) -> Option<Page> {
        if let Some(watch) = self.now() {
            let mut watch = open(&watch);
            watch.change(change);
            return Some(watch.page());
        }
        if *change != Change::Open {
            return None;
        }
        let mut watch = start(hackbook_ports::read(root))?;
        watch.open_table(false);
        let page = watch.page();
        *open(&self.watch) = Some(Arc::new(Mutex::new(watch)));
        Some(page)
    }

    fn has_table(&self) -> bool {
        self.now().is_some_and(|watch| open(&watch).has_table())
    }

    /// The person skips the check. It stays, in case they come back. But if the firmware names the sockets, nobody
    /// has to try them, and the next visit shows that again. An open table is closed: only Use Automatic leads here then.
    fn skip(&self) {
        if self.has_table() || self.now().is_some_and(|watch| open(&watch).known().is_some()) {
            self.close();
        }
    }

    /// One look for the check that has begun, also while nobody waits for it. What is new goes to the next one who asks.
    fn look(&self, root: &Path) -> Option<Arc<Mutex<Watch>>> {
        let watch = self.now()?;
        drop(self.take_a_look(root, &watch));
        Some(watch)
    }

    /// Keeps the sockets that the check has seen for later days.
    fn remember(&self, pc: &Pc) {
        if let Some(watch) = self.now() {
            remember_sockets(pc, &open(&watch));
        }
    }

    /// Looks again and again until the page is another one than `seen`, or `longest` is over. `None` if there is no check
    /// any more. `seen` is the number of the page that the window has. What has changed before this call is told at once.
    fn wait(&self, root: &Path, seen: Option<u64>, pause: Duration, longest: Duration) -> Option<Page> {
        let mine = self.now()?;
        let until = Instant::now() + longest;
        let seen = seen.unwrap_or_else(|| open(&mine).page().number);
        loop {
            let after = self.take_a_look(root, &mine).page();
            self.now().filter(|now| Arc::ptr_eq(now, &mine))?;
            if after.number != seen || Instant::now() >= until {
                return Some(after);
            }
            std::thread::sleep(pause);
        }
    }
}

/// How often Hackbook looks which sockets are in use. In Windows, a look can wake up a hub that is asleep.
const PAUSE: Duration = Duration::from_secs(if cfg!(windows) { 30 } else { 10 });

/// While the window is open, Hackbook remembers which sockets are in use. Then most people never have to show them, and
/// the ones that they use get a place in the map first. It only reads, and keeps the numbers of the ports, no names.
pub fn remember_in_background(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last = Scan::default();
        let mut watch: Option<Watch> = None;
        loop {
            std::thread::sleep(PAUSE);
            let Some(source) = app.state::<Pcs>().newest() else { continue };
            let Some(real) = mine(&source) else { continue };
            // The person can have left the page of a check that has begun. Then nobody else looks.
            if let Some(watch) = app.state::<Arc<Checking>>().look(&root()) {
                remember_sockets(real, &open(&watch));
                continue;
            }
            let now = hackbook_ports::read(&root());
            if now == last {
                continue;
            }
            // The same check goes on, because it sees what is pulled out: that was not built in.
            match &mut watch {
                Some(watch) => watch.look(now.clone()),
                None => watch = Watch::start(now.clone()),
            }
            if let Some(watch) = &watch {
                remember_sockets(real, watch);
            }
            last = now;
        }
    });
}

/// The ports of a report or a made-up PC are not in this computer.
fn mine(source: &Source) -> Option<&Pc> {
    match source {
        Source::Real(pc) if !pc.opened => Some(pc),
        _ => None,
    }
}

/// The page about the USB ports. `null` if there is nothing to check on this PC, and the general
/// set-up stays. It goes on with a check that has begun. `again`: look anew, also if there is a
/// result from before.
#[tauri::command(async)]
pub fn ports(checking: Shared<'_>, pcs: State<Pcs>, pc: usize, again: bool) -> Result<Option<Page>, String> {
    let source = pcs.get(pc)?;
    let Some(real) = mine(&source) else { return Ok(None) };
    if !again {
        if let Some(watch) = checking.now() {
            return Ok(Some(open(&watch).page()));
        }
        if let Some(kept) = open_store().and_then(|(_, store)| kept_ports(&store, real, &root())) {
            return Ok(Some(kept.page()));
        }
    }
    let page = checking.begin(&root(), |scan| start(real, scan, again), again);
    // The person hears it too if the ports have no numbers any more.
    Ok(page.or_else(|| saved_ports(&open_store()?.1, real)?.page_without_numbers()))
}

/// `again`: without the sockets from earlier days.
fn start(pc: &Pc, scan: Scan, again: bool) -> Option<Watch> {
    match open_store() {
        Some((_, store)) if again => watch_anew(&store, pc, scan),
        Some((_, store)) => watch_ports(&store, pc, scan),
        None => Watch::start(scan),
    }
}

/// The person chooses the ports in the table. Gives the page after the change. A change that is not possible changes
/// nothing, and the page says why at the switch. `null` if there is no table.
#[tauri::command(async)]
pub fn choose_ports(checking: Shared<'_>, pcs: State<Pcs>, pc: usize, change: Change) -> Result<Option<Page>, String> {
    let source = pcs.get(pc)?;
    let Some(real) = mine(&source) else { return Ok(None) };
    Ok(checking.change(&root(), |scan| start(real, scan, false), &change))
}

/// The same page as soon as something is plugged in or pulled out, and otherwise after a few
/// seconds. `null` if there is no check any more. `seen`: the number of the page that the window has.
#[tauri::command]
pub async fn wait_for_ports(checking: Shared<'_>, seen: Option<u64>) -> Result<Option<Page>, String> {
    let checking = checking.inner().clone();
    let wait = move || checking.wait(&root(), seen, Duration::from_millis(300), Duration::from_secs(10));
    tauri::async_runtime::spawn_blocking(wait).await.map_err(|_| "Something went wrong on our side.".into())
}

/// The person goes on with what was found, or with what they have chosen in the table. The next startup files use it.
/// True if they can get another map than the finished files have. A table in which nothing was changed saves nothing.
#[tauri::command(async)]
pub fn keep_ports(checking: Shared<'_>, pcs: State<Pcs>, pc: usize) -> Result<bool, String> {
    let source = pcs.get(pc)?;
    let Some((real, watch)) = mine(&source).zip(checking.now()) else { return Err(NOTHING.into()) };
    let (kept, has_table) = {
        let watch = open(&watch);
        (watch.keep(), watch.has_table())
    };
    let changed = match kept {
        Some(kept) => {
            let key = PcKey::of(&real.detection.profile).map_err(|_| NOT_SAVED)?;
            let (_, store) = open_store().ok_or(NOT_SAVED)?;
            // Only a kept result says what the finished files have. The automatic map of now knows the stick that has just
            // gone in, and the files don't.
            let before = kept_ports(&store, real, &root());
            store.remember_ports(&key, &kept).map_err(|_| NOT_SAVED)?;
            before.is_none_or(|before| !before.map.makes_the_same(&kept.map))
        }
        None if has_table => false,
        None => return Err(NOTHING.into()),
    };
    checking.remember(real);
    checking.close();
    Ok(changed)
}

/// The person has chosen the ports by hand, but the ports of the PC have changed, so new files don't get the choice. For the
/// question before the build. `null` if there is nothing to say.
#[tauri::command(async)]
pub fn choice_without_use(pcs: State<Pcs>, pc: usize) -> Result<Option<Question>, String> {
    let source = pcs.get(pc)?;
    Ok(mine(&source).and_then(crate::real::choice_without_use))
}

const NOTHING: &str = "There are no USB sockets to keep yet.";

/// The person does not want to try the sockets, so a result from before is not used any more either. True if there
/// was one. What the firmware says goes into the files. `automatic`: this is Use Automatic, the only way to forget a choice
/// by hand, and the window has asked before. Skip leaves such a choice as it is.
#[tauri::command(async)]
pub fn skip_ports(checking: Shared<'_>, pcs: State<Pcs>, pc: usize, automatic: bool) -> Result<bool, String> {
    let source = pcs.get(pc)?;
    if let Some(real) = mine(&source) {
        checking.remember(real);
    }
    checking.skip();
    let Some(real) = mine(&source) else { return Ok(false) };
    let key = PcKey::of(&real.detection.profile).map_err(|_| NOT_SAVED)?;
    let (_, store) = open_store().ok_or(NOT_SAVED)?;
    if !automatic && saved_ports(&store, real).is_some_and(|kept| kept.is_by_hand()) {
        return Ok(false);
    }
    store.forget_ports(&key).map_err(|_| NOT_SAVED.into())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use hackbook_ports::Used;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::thread::JoinHandle;

    const PCI: &str = "sys/devices/pci0000:00/0000:00:14.0";
    const HUB: &str = "sys/devices/pci0000:00/0000:00:14.0/usb1";

    /// A made-up system with one USB controller and two slow sockets.
    struct System(PathBuf);

    impl Drop for System {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl System {
        fn new(name: &str) -> System {
            let system = System(std::env::temp_dir().join(format!("hackbook-ports-{name}-{}", std::process::id())));
            let _ = fs::remove_dir_all(&system.0);
            for (name, text) in [("class", "0x0c0330"), ("vendor", "0x8086"), ("device", "0xa36d")] {
                system.write(&format!("{PCI}/{name}"), text);
            }
            for (name, text) in [("speed", "480"), ("maxchild", "2"), ("busnum", "1")] {
                system.write(&format!("{HUB}/{name}"), text);
            }
            for n in 1..=2 {
                system.write(&format!("{HUB}/1-0:1.0/usb1-port{n}/connect_type"), "hotplug");
                system.write(&format!("{HUB}/1-0:1.0/usb1-port{n}/firmware_node/adr"), &format!("0x{n:08x}"));
            }
            for (link, to) in [("sys/bus/pci/devices/0000:00:14.0", PCI), ("sys/bus/usb/devices/usb1", HUB)] {
                let link = system.0.join(link);
                fs::create_dir_all(link.parent().unwrap()).unwrap();
                symlink(system.0.join(to), link).unwrap();
            }
            system
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn plug(&self, port: u8) {
            self.write(&format!("{HUB}/1-{port}/product"), "Red Stick");
            symlink(self.0.join(HUB).join(format!("1-{port}")), self.0.join(HUB).join(format!("1-0:1.0/usb1-port{port}/device"))).unwrap();
        }

        /// The window waits, for five seconds at most.
        fn waits(&self, checking: &Arc<Checking>, seen: Option<u64>) -> JoinHandle<Option<Page>> {
            let (checking, root) = (checking.clone(), self.0.clone());
            std::thread::spawn(move || checking.wait(&root, seen, Duration::from_millis(20), Duration::from_secs(5)))
        }
    }

    fn socket(page: &Page, at: usize, on: bool) -> Change {
        Change::Socket { place: page.table.as_ref().unwrap().controllers[0].rows[at].place, on }
    }

    fn is_on(page: &Page, at: usize) -> bool {
        page.table.as_ref().unwrap().controllers[0].rows[at].on
    }

    /// The person leaves the page and comes back. The call of the first visit still goes on, and it sees the stick first.
    #[test]
    fn a_stick_is_told_to_every_page_that_waits() {
        let system = System::new("every");
        let checking = Arc::new(Checking::default());
        // Two sockets that the firmware names: nothing begins until the person wants to try them.
        assert!(checking.begin(&system.0, Watch::start, false).is_some_and(|page| page.by_itself) && checking.now().is_none());
        assert!(checking.begin(&system.0, Watch::start, true).is_some() && checking.now().is_some());
        checking.skip();
        assert!(checking.now().is_none());
        assert_eq!(checking.begin(&system.0, Watch::start, true).expect("the ports can be told apart").found, 0);
        let (first, second) = (system.waits(&checking, None), system.waits(&checking, None));
        std::thread::sleep(Duration::from_millis(200));
        system.plug(1);
        let began = Instant::now();
        assert_eq!([first, second].map(|wait| wait.join().unwrap().map(|page| page.found)), [Some(1); 2]);
        assert!(began.elapsed() < Duration::from_secs(3), "one of them waited to the end");
    }

    /// The window waits for a stick while the person turns a socket off. The answer has the switch as it is now, and not
    /// as it was when the wait began.
    #[test]
    fn a_change_during_a_wait_is_not_undone() {
        let system = System::new("edit");
        let checking = Arc::new(Checking::default());
        assert!(checking.change(&system.0, Watch::start, &Change::OnlyUsed).is_none() && checking.now().is_none(), "there is no table yet");
        let first = checking.change(&system.0, Watch::start, &Change::Open).unwrap();
        assert!(is_on(&first, 0) && checking.has_table());
        let wait = system.waits(&checking, Some(first.number));
        std::thread::sleep(Duration::from_millis(100));
        let began = Instant::now();
        let after = checking.change(&system.0, Watch::start, &socket(&first, 0, false)).unwrap();
        assert!(!is_on(&after, 0) && after.number > first.number);
        let told = wait.join().unwrap().unwrap();
        assert!(told.number >= after.number && !is_on(&told, 0));
        // One who still has the page from before the change hears it at once.
        let late = system.waits(&checking, Some(first.number)).join().unwrap().unwrap();
        assert!(late.number == after.number && began.elapsed() < Duration::from_secs(3));
        // The table is still there when the person comes back to the page.
        assert_eq!(checking.now().map(|watch| open(&watch).page()), Some(late));
    }

    /// A device does not answer, so the look at the ports hangs. The switches of the table work all the same, or the window
    /// could not be closed either.
    #[test]
    fn a_look_that_hangs_does_not_stop_the_table() {
        let system = System::new("hangs");
        let checking = Arc::new(Checking::default());
        let first = checking.change(&system.0, Watch::start, &Change::Open).unwrap();
        system.plug(2);
        let silent = system.0.join(HUB).join("1-2/product");
        fs::remove_file(&silent).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&silent).status().unwrap().success());
        let wait = system.waits(&checking, Some(first.number));
        std::thread::sleep(Duration::from_millis(200));
        let (send, answer) = std::sync::mpsc::channel();
        let (theirs, root, change) = (checking.clone(), system.0.clone(), socket(&first, 0, false));
        std::thread::spawn(move || send.send(theirs.change(&root, Watch::start, &change)));
        let after = answer.recv_timeout(Duration::from_secs(3));
        // It answers now, so that nothing waits after this test.
        fs::write(&silent, "Slow Stick").unwrap();
        assert!(after.is_ok_and(|page| !is_on(&page.unwrap(), 0)), "the switch waited for the device");
        let told = wait.join().unwrap().unwrap();
        assert!(!is_on(&told, 0), "the look that began before the change does not undo it");
    }

    /// The person has left the page. The background goes on looking, and the next one who asks hears about it.
    #[test]
    fn the_background_looks_for_a_check_that_nobody_waits_for() {
        let system = System::new("background");
        let checking = Arc::new(Checking::default());
        assert!(checking.look(&system.0).is_none());
        let page = checking.change(&system.0, Watch::start, &Change::Open).unwrap();
        let used = |watch: &Arc<Mutex<Watch>>| open(watch).used(&Used::default());
        assert_eq!(used(&checking.now().unwrap()), Used::default());
        system.plug(2);
        let watch = checking.look(&system.0).unwrap();
        assert_ne!(used(&watch), Used::default(), "this is what is kept for later days");
        let began = Instant::now();
        let told = system.waits(&checking, Some(page.number)).join().unwrap().unwrap();
        assert!(told.table.unwrap().lit.is_some() && began.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn use_automatic_closes_the_table() {
        let system = System::new("automatic");
        let checking = Arc::new(Checking::default());
        let page = checking.change(&system.0, Watch::start, &Change::Open).unwrap();
        checking.change(&system.0, Watch::start, &socket(&page, 0, false)).unwrap();
        let wait = system.waits(&checking, None);
        std::thread::sleep(Duration::from_millis(100));
        checking.skip();
        assert!(checking.now().is_none() && wait.join().unwrap().is_none());
        // The next visit begins with what Hackbook has found, and the next table with its choice.
        let page = checking.begin(&system.0, Watch::start, false).unwrap();
        assert!(page.by_itself && page.table.is_none());
        assert!(is_on(&checking.change(&system.0, Watch::start, &Change::Open).unwrap(), 0));
        // Also if the table was opened while the person was trying the sockets.
        checking.begin(&system.0, Watch::start, true).unwrap();
        checking.change(&system.0, Watch::start, &Change::Open).unwrap();
        checking.skip();
        assert!(checking.now().is_none());
    }
}
