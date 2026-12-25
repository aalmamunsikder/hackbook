//! The check of the USB ports: what the interface can ask for. The rules are in `hackbook-ports`,
//! and the words in `hackbook-core`. Everything is only read, except for the result, which is
//! kept beside the other things that Hackbook remembers about this PC.

use crate::commands::{open, root, Pcs, Source};
use crate::real::{kept_ports, open_store, remember_sockets, watch_ports};
use hackbook_core::pc::Pc;
use hackbook_core::ports::{Page, Watch};
use hackbook_host::PcKey;
use hackbook_ports::Scan;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, State};

/// The check that has begun. It ends when its result is kept.
#[derive(Default)]
pub struct Checking(Mutex<Option<Arc<Mutex<Watch>>>>);

type Shared<'a> = State<'a, Arc<Checking>>;

const NOT_SAVED: &str = "Hackbook could not save what it has found. Check that your drive has free space, and try again.";

impl Checking {
    /// `again`: the person wants to try the sockets, whatever the firmware says. Nothing from earlier days counts then,
    /// or it would say that a socket was tried already.
    fn begin(&self, root: &Path, known: impl FnOnce(Scan) -> Option<Watch>, again: bool) -> Option<Page> {
        let scan = hackbook_ports::read(root);
        let watch = if again { Watch::start(scan) } else { known(scan) }?;
        if let Some(page) = watch.known().filter(|_| !again) {
            return Some(page);
        }
        let page = watch.page();
        *open(&self.0) = Some(Arc::new(Mutex::new(watch)));
        Some(page)
    }

    fn now(&self) -> Option<Arc<Mutex<Watch>>> {
        open(&self.0).clone()
    }

    fn close(&self) {
        *open(&self.0) = None;
    }

    /// The person skips the check. It stays, in case they come back. But if the firmware names the sockets, nobody
    /// has to try them, and the next visit shows that again.
    fn skip(&self) {
        if self.now().is_some_and(|watch| open(&watch).known().is_some()) {
            self.close();
        }
    }

    /// Keeps the sockets that the check has seen for later days.
    fn remember(&self, pc: &Pc) {
        if let Some(watch) = self.now() {
            remember_sockets(pc, &open(&watch));
        }
    }

    /// Looks again and again until something changes or `longest` is over. `None` if there is no check any more.
    fn wait(&self, root: &Path, pause: Duration, longest: Duration) -> Option<Page> {
        let mine = self.now()?;
        let until = Instant::now() + longest;
        // An earlier call can still go on after the person has left the page. What it sees must not be lost for this one.
        let before = open(&mine).page();
        loop {
            let after = {
                let mut watch = open(&mine);
                watch.look(hackbook_ports::read(root));
                watch.page()
            };
            self.now().filter(|now| Arc::ptr_eq(now, &mine))?;
            if before != after || Instant::now() >= until {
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
            let checking = app.state::<Arc<Checking>>();
            if checking.now().is_some() {
                checking.remember(real);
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
    let known = |scan: Scan| match open_store() {
        Some((_, store)) => watch_ports(&store, real, scan),
        None => Watch::start(scan),
    };
    Ok(checking.begin(&root(), known, again))
}

/// The same page as soon as something is plugged in or pulled out, and otherwise after a few
/// seconds. `null` if there is no check any more.
#[tauri::command]
pub async fn wait_for_ports(checking: Shared<'_>) -> Result<Option<Page>, String> {
    let checking = checking.inner().clone();
    let wait = move || checking.wait(&root(), Duration::from_millis(300), Duration::from_secs(10));
    tauri::async_runtime::spawn_blocking(wait).await.map_err(|_| "Something went wrong on our side.".into())
}

/// The person goes on with what was found. The next startup files use it.
#[tauri::command(async)]
pub fn keep_ports(checking: Shared<'_>, pcs: State<Pcs>, pc: usize) -> Result<(), String> {
    let source = pcs.get(pc)?;
    let kept = checking.now().and_then(|watch| open(&watch).keep());
    let (Some(real), Some(kept)) = (mine(&source), kept) else { return Err("There are no USB sockets to keep yet.".into()) };
    let key = PcKey::of(&real.detection.profile).map_err(|_| NOT_SAVED)?;
    let (_, store) = open_store().ok_or(NOT_SAVED)?;
    store.remember_ports(&key, &kept).map_err(|_| NOT_SAVED)?;
    checking.remember(real);
    checking.close();
    Ok(())
}

/// The person does not want to try the sockets, so a result from before is not used any more either. True if there
/// was one. What the firmware says goes into the files.
#[tauri::command(async)]
pub fn skip_ports(checking: Shared<'_>, pcs: State<Pcs>, pc: usize) -> Result<bool, String> {
    let source = pcs.get(pc)?;
    if let Some(real) = mine(&source) {
        checking.remember(real);
    }
    checking.skip();
    let Some(real) = mine(&source) else { return Ok(false) };
    let key = PcKey::of(&real.detection.profile).map_err(|_| NOT_SAVED)?;
    let (_, store) = open_store().ok_or(NOT_SAVED)?;
    store.forget_ports(&key).map_err(|_| NOT_SAVED.into())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;

    /// The person leaves the page and comes back. The call of the first visit still goes on, and it sees the stick first.
    #[test]
    fn a_stick_is_told_to_every_page_that_waits() {
        let root = std::env::temp_dir().join(format!("hackbook-ports-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let hub = "sys/devices/pci0000:00/0000:00:14.0/usb1";
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let pci = "sys/devices/pci0000:00/0000:00:14.0";
        for (name, text) in [("class", "0x0c0330"), ("vendor", "0x8086"), ("device", "0xa36d")] {
            write(&format!("{pci}/{name}"), text);
        }
        for (name, text) in [("speed", "480"), ("maxchild", "2"), ("busnum", "1")] {
            write(&format!("{hub}/{name}"), text);
        }
        for n in 1..=2 {
            write(&format!("{hub}/1-0:1.0/usb1-port{n}/connect_type"), "hotplug");
            write(&format!("{hub}/1-0:1.0/usb1-port{n}/firmware_node/adr"), &format!("0x{n:08x}"));
        }
        for (link, to) in [("sys/bus/pci/devices/0000:00:14.0", pci), ("sys/bus/usb/devices/usb1", hub)] {
            let link = root.join(link);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(root.join(to), link).unwrap();
        }
        let checking = Arc::new(Checking::default());
        // Two sockets that the firmware names: nothing begins until the person wants to try them.
        assert!(checking.begin(&root, Watch::start, false).is_some_and(|page| page.by_itself) && checking.now().is_none());
        assert!(checking.begin(&root, Watch::start, true).is_some() && checking.now().is_some());
        checking.skip();
        assert!(checking.now().is_none());
        assert_eq!(checking.begin(&root, Watch::start, true).expect("the ports can be told apart").found, 0);
        let waits = |checking: &Arc<Checking>| {
            let (checking, root) = (checking.clone(), root.clone());
            std::thread::spawn(move || checking.wait(&root, Duration::from_millis(20), Duration::from_secs(5)).map(|page| page.found))
        };
        let (first, second) = (waits(&checking), waits(&checking));
        std::thread::sleep(Duration::from_millis(200));
        write(&format!("{hub}/1-1/product"), "Red Stick");
        std::os::unix::fs::symlink(root.join(hub).join("1-1"), root.join(hub).join("1-0:1.0/usb1-port1/device")).unwrap();
        let began = Instant::now();
        assert_eq!([first.join().unwrap(), second.join().unwrap()], [Some(1); 2]);
        assert!(began.elapsed() < Duration::from_secs(3), "one of them waited to the end");
        let _ = fs::remove_dir_all(&root);
    }
}
