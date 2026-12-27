//! A real build on this computer: folders, password window, serial numbers and downloads.
//! Runs on a thread of its own, never on the one that draws the window.

use hackbook_core::advice::Advice;
use hackbook_core::ports::{choice_not_used, Kept, Told, Watch};
use hackbook_core::renew::{Gain, Old};
use hackbook_core::make::{self, Failure, FailureKind, Made, Now, Order, Tools};
use hackbook_core::{advice, pc, pc::Pc, pc::Question, versions::Release};
use hackbook_build::{BuildFolder, Host, RealHost};
use hackbook_fetch::{Cache, Catalogue, DiskSpace, FetchFailure, Fetcher, SystemClock, UreqHttp};
use hackbook_host::{drive_mark, AdminTables, Folders, FoldersError, IdentityStore, LastFiles, PcKey, SettingsChecker};
use hackbook_prepare::{AcpiTables, PcTables, PrepareError, Stop, TableFolder};
use hackbook_ports::{Scan, UsbMap, Used};
use hackbook_types::{PciAddress, Tri, UserError};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The description of this PC, so that a second try does not ask for the password again.
#[derive(Default)]
pub struct Read(Mutex<Option<PcTables>>);

/// Only one job can have the downloads. A job that was stopped may still wait for a server that
/// says nothing, for half a minute, and the next one waits for it here.
pub static TURN: Mutex<()> = Mutex::new(());

/// The free space as the system tells it.
pub struct Space;

impl DiskSpace for Space {
    fn free_bytes(&self, folder: &Path) -> Option<u64> {
        RealHost.free_bytes(folder)
    }
}

fn ours(what: &str) -> Failure {
    Failure::new(FailureKind::Other, "Something went wrong on our side", format!("The list of downloads can't be used. ({what})"))
}

/// The list of downloads, and the folder that holds them.
pub fn open_cache(folders: &Folders) -> Result<(&'static Catalogue, Cache), Failure> {
    let catalogue = pc::catalogue().ok_or_else(|| ours("CATALOGUE"))?;
    let mut cache = Cache::open(&folders.downloads).map_err(|e| Failure::known(&FetchFailure::from(e).user_error()))?;
    cache.revoke(catalogue.revoked_sha256.iter().copied());
    Ok((catalogue, cache))
}

pub fn http() -> Result<UreqHttp, Failure> {
    Ok(UreqHttp::new(env!("CARGO_PKG_VERSION").parse().map_err(|_| ours("VERSION"))?))
}

/// An error of the parts in `hackbook-host`.
pub fn host(error: UserError) -> Failure {
    match hackbook_host::texts::text(&error.message.key) {
        Some(words) => Failure::of(&error, words),
        None => Failure::known(&error),
    }
}

/// `made_up` is the folder of a made-up system in a test build. It needs no password.
fn tables(made_up: Option<&Path>, stopped: &dyn Fn() -> bool) -> Result<PcTables, Failure> {
    if let Some(root) = made_up {
        return TableFolder::live(root.join("sys/firmware/acpi/tables")).read(stopped).map_err(|e| Failure::from(&PrepareError::from(e)));
    }
    let admin = AdminTables::of_this_app().map_err(|e| host(e.user_error()))?;
    // A program that others can change must never get the rights of an administrator: see
    // "Security" in hackbook-host. Only developers run Hackbook out of such a folder.
    if admin.is_protected() != Tri::Yes && !cfg!(debug_assertions) {
        return Err(Failure::new(
            FailureKind::Other,
            "Install Hackbook first",
            "To read how this PC is built, Hackbook needs your password. That is only safe when Hackbook is installed on this PC, because no other program can change it there.",
        ));
    }
    admin.ask(stopped).map_err(|e| host(e.user_error()))
}

pub fn build(
    pc: &Pc,
    order: Order<'_>,
    made_up: Option<&Path>,
    read: &Read,
    show: impl Fn(Now) + Send + Sync + 'static,
    stop: impl FnOnce(Stop),
) -> Result<Made, Failure> {
    let folders = Folders::of_this_user().map_err(|e| host(e.user_error()))?;
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let (catalogue, cache) = open_cache(&folders)?;
    let http = http()?;
    let clock = SystemClock::default();
    let fetcher = Fetcher { catalogue, cache: &cache, http: &http, clock: &clock, space: &Space };
    let store = IdentityStore::open(&folders.identities).map_err(|e| host(e.user_error()))?;
    let tools = Tools {
        tables: &|stopped| {
            let mut kept = read.0.lock().unwrap_or_else(PoisonError::into_inner);
            if kept.is_none() {
                *kept = Some(tables(made_up, stopped)?);
            }
            kept.clone().ok_or_else(|| ours("TABLES"))
        },
        fetcher: &fetcher,
        host: &RealHost,
        validator: &|opencore| Box::new(SettingsChecker::new(opencore, &folders.temporary)),
        // No network ports: the numbers are random, and nothing of this PC is in the files.
        identity: &|profile, model| {
            let key = PcKey::of(profile).map_err(|e| host(e.user_error()))?;
            store.load_or_create(&key, model, &[]).map_err(|e| host(e.user_error()))
        },
        folder: &folders.builds,
    };
    let root = made_up.unwrap_or(Path::new("/"));
    // Here Hackbook always waits for a controller that is asleep. The files would have the wrong map for good.
    let kept = kept_ports_after(&store, pc, root, &Mutex::default());
    let (own_ports, unused) = (kept.is_some(), unused_choice(&store, pc, kept.as_ref()));
    let ports = map_with(kept, &store, pc, root);
    let order = Order { ports: ports.as_ref(), ..order };
    let mut made = make::make(pc, order, &tools, show, stop)?;
    made.advice.notes.splice(0..0, unused);
    remember(&store, pc, order.release, order.drive, &made, own_ports);
    // Old downloads that no list names any more. The files are finished, so nothing waits for this, and what can't be
    // deleted now goes the next time.
    let needed = catalogue.components.iter().map(|component| component.sha256).collect();
    let _ = cache.clean(&needed, std::time::SystemTime::now());
    Ok(made)
}

/// The files are finished. If this can't be saved, the next time only starts without it.
fn remember(store: &IdentityStore, pc: &Pc, release: Release, drive: &str, made: &Made, own_ports: bool) {
    let Ok(key) = PcKey::of(&pc.detection.profile) else { return };
    let used: Vec<_> = made.advice.tries.iter().filter(|t| t.used).map(|t| t.id.clone()).collect();
    let _ = store.remember_tries(&key, pc::mac(release), &used);
    let drive = pc.detection.profile.drives.iter().find(|d| d.key.as_str() == drive).map(drive_mark).unwrap_or_default();
    let _ = store.remember_files(&key, pc::mac(release), &LastFiles { build: made.build.clone(), drive, advice: made.advice.clone(), own_ports });
}

/// A controller that is asleep shows no ports, and the look wakes it up. So long Hackbook waits for it.
const WAKES_UP: Duration = Duration::from_secs(2);

/// The controllers for which Hackbook has waited in vain. Some never show all of their ports, and nobody should wait for them
/// at every look.
type InVain = Mutex<Vec<PciAddress>>;

/// The USB ports that the person has checked, if this PC still has the same ones.
pub fn kept_ports(store: &IdentityStore, pc: &Pc, root: &Path) -> Option<Kept> {
    static IN_VAIN: InVain = Mutex::new(Vec::new());
    kept_ports_after(store, pc, root, &IN_VAIN)
}

fn kept_ports_after(store: &IdentityStore, pc: &Pc, root: &Path, in_vain: &InVain) -> Option<Kept> {
    if pc.opened {
        return None;
    }
    fitting(&saved_ports(store, pc)?, || hackbook_ports::read(root), WAKES_UP, in_vain)
}

/// What the person has to know if their choice by hand does not fit any more. `kept`: the result that the files get.
fn unused_choice(store: &IdentityStore, pc: &Pc, kept: Option<&Kept>) -> Option<Question> {
    let is_unused = !pc.opened && kept.is_none() && saved_ports(store, pc).is_some_and(|saved| saved.is_by_hand());
    is_unused.then(choice_not_used)
}

/// The same before a build, for the question about it.
pub fn choice_without_use(pc: &Pc) -> Option<Question> {
    let (_, store) = open_store()?;
    unused_choice(&store, pc, kept_ports(&store, pc, &crate::root()).as_ref())
}

/// Looks again if a controller did not show all of its ports. Otherwise the files would get the automatic map without a word,
/// only because the PC was asleep at that moment.
fn fitting(saved: &Kept, look: impl Fn() -> Scan, longest: Duration, in_vain: &InVain) -> Option<Kept> {
    let until = Instant::now() + longest;
    loop {
        let scan = look();
        let asleep: Vec<_> = scan.controllers.iter().filter(|controller| !controller.complete).map(|controller| controller.place).collect();
        let kept = saved.clone().if_it_fits(scan);
        let mut in_vain = in_vain.lock().unwrap_or_else(PoisonError::into_inner);
        // One that has shown its ports in the meantime is worth waiting for again.
        in_vain.retain(|place| asleep.contains(place));
        if kept.is_some() || asleep.iter().all(|place| in_vain.contains(place)) {
            return kept;
        }
        if Instant::now() >= until {
            *in_vain = asleep;
            return None;
        }
        drop(in_vain);
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The same, also if the ports of this PC have changed since then.
pub fn saved_ports(store: &IdentityStore, pc: &Pc) -> Option<Kept> {
    store.ports(&PcKey::of(&pc.detection.profile).ok()?)
}

/// The map of the USB ports for the startup files: what the person has tried, and otherwise what the firmware says.
/// `None` for the report of another PC, and if the ports can't be told apart.
fn usb_map(store: &IdentityStore, pc: &Pc, root: &Path) -> Option<UsbMap> {
    map_with(kept_ports(store, pc, root), store, pc, root)
}

/// The same with the result of the person that is known already.
fn map_with(kept: Option<Kept>, store: &IdentityStore, pc: &Pc, root: &Path) -> Option<UsbMap> {
    if pc.opened {
        return None;
    }
    kept.map(|kept| kept.map).or_else(|| watch_ports(store, pc, hackbook_ports::read(root))?.map())
}

/// Begins a check that knows which sockets were in use before, and remembers the ones that are in use now.
pub fn watch_ports(store: &IdentityStore, pc: &Pc, scan: Scan) -> Option<Watch> {
    let before = used_ports(store, pc);
    let watch = Watch::start_with(scan, &before)?.with_kept(saved_ports(store, pc));
    remember_used(store, pc, &watch, &before);
    Some(watch)
}

/// Begins a check in which nothing from earlier days counts, or it would say that a socket was tried already. Only the table
/// for a choice by hand knows those too.
pub fn watch_anew(store: &IdentityStore, pc: &Pc, scan: Scan) -> Option<Watch> {
    Some(Watch::start_anew(scan, &used_ports(store, pc))?.with_kept(saved_ports(store, pc)))
}

/// The sockets of this PC, for an agent.
pub struct UsbPorts {
    pub told: Told,
    /// The person has checked them in the window, and that result is used.
    pub chosen: bool,
    /// The person has chosen the ports one by one, so a socket can be off although there is room.
    pub by_hand: bool,
    /// The person has chosen the ports, but they have changed since then, so the files get the automatic map.
    pub does_not_fit: bool,
}

/// The person has chosen the ports of this PC by hand, whether the choice is used or not.
pub fn has_choice(pc: &Pc) -> bool {
    open_store().and_then(|(_, store)| saved_ports(&store, pc)).is_some_and(|kept| kept.is_by_hand())
}

/// Looks at the sockets for some time and remembers the ones that are used. `None` if they can't be told apart.
pub fn usb_ports(pc: &Pc, root: &Path, time: Duration, stopped: &dyn Fn() -> bool, show: &dyn Fn(f64, &str)) -> Option<UsbPorts> {
    let (_, store) = open_store()?;
    look_at_ports(&store, pc, root, time, stopped, show)
}

fn look_at_ports(store: &IdentityStore, pc: &Pc, root: &Path, time: Duration, stopped: &dyn Fn() -> bool, show: &dyn Fn(f64, &str)) -> Option<UsbPorts> {
    let mut watch = watch_ports(store, pc, hackbook_ports::read(root))?;
    let start = Instant::now();
    while start.elapsed() < time && !stopped() {
        show(start.elapsed().as_secs_f64() / time.as_secs_f64(), "Watching the USB sockets");
        std::thread::sleep(Duration::from_millis(300).min(time.saturating_sub(start.elapsed())));
        watch.look(hackbook_ports::read(root));
    }
    remember_used(store, pc, &watch, &used_ports(store, pc));
    // The person can have chosen something in the window meanwhile. Everything in the answer is about the same choice.
    let watch = watch.with_kept(saved_ports(store, pc));
    Some(UsbPorts { told: watch.told(), chosen: watch.kept().is_some(), by_hand: watch.kept().is_some_and(Kept::is_by_hand), does_not_fit: watch.choice_does_not_fit() })
}

fn used_ports(store: &IdentityStore, pc: &Pc) -> Used {
    PcKey::of(&pc.detection.profile).ok().and_then(|key| store.sockets(&key)).unwrap_or_default()
}

/// If this can't be saved, the person has to show a socket again. Nothing else is lost.
fn remember_used(store: &IdentityStore, pc: &Pc, watch: &Watch, before: &Used) {
    let now = watch.used(before);
    if let Some(key) = PcKey::of(&pc.detection.profile).ok().filter(|_| now != *before) {
        let _ = store.remember_sockets(&key, &now);
    }
}

/// Everything that a check has seen, for the next time.
pub fn remember_sockets(pc: &Pc, watch: &Watch) {
    if let Some((_, store)) = open_store() {
        remember_used(&store, pc, watch, &used_ports(&store, pc));
    }
}

pub fn open_store() -> Option<(Folders, IdentityStore)> {
    let folders = Folders::of_this_user().ok()?;
    let store = IdentityStore::open(&folders.identities).ok()?;
    Some((folders, store))
}

/// The alternatives in the last finished files. Empty if there were none or nobody can read it.
pub fn tries_so_far(pc: &Pc, release: Release) -> Vec<String> {
    let read = || open_store()?.1.tries(&PcKey::of(&pc.detection.profile).ok()?, pc::mac(release)).ok();
    read().unwrap_or_default()
}

/// Finished files from before.
pub struct Last {
    /// `BuildInfo::id`
    pub id: String,
    pub folder: PathBuf,
    pub release: Release,
    /// Seconds since 1970.
    /// The person has changed them in the editor.
    pub edited: bool,
    pub made_at: u64,
    /// The id of the drive that they were made for. `None` if it is not in this PC any more.
    pub drive: Option<String>,
    pub advice: Advice,
    /// The Hackbook that made them.
    pub app: String,
    /// What new files would have for this PC.
    pub gains: Vec<Gain>,
    pub old_ports: Option<OldPorts>,
}

/// Why finished files have other USB ports than the person wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OldPorts {
    /// The person has chosen or tried the ports since then, or gone back to the automatic map.
    Chosen,
    /// The files have a choice by hand, and the ports of the PC have changed since then. New files get the automatic map until
    /// the person chooses again.
    DoesNotFit,
}

/// Which of the finished files.
#[derive(Clone, Copy, Debug)]
pub enum Which<'a> {
    Newest,
    /// Rather the files with this id, if they are the last ones of their version.
    Rather(&'a str),
    /// The last ones of this version.
    Of(Release),
}

/// The last finished files for this PC. `None` if the folder was deleted or changed.
pub fn last_files(pc: &Pc, wanted: Which<'_>) -> Option<Last> {
    let (folders, store) = open_store()?;
    find_last(&store, &folders.builds, pc, wanted, &crate::root())
}

/// The drivers with which the files of Hackbook tell macOS the USB sockets.
const SOCKETS: [&str; 2] = ["HackbookUSB.kext", "UTBMap.kext"];

/// `root`: the system whose USB sockets count.
fn find_last(store: &IdentityStore, builds: &Path, pc: &Pc, wanted: Which<'_>, root: &Path) -> Option<Last> {
    let builds = BuildFolder::open(&RealHost, builds).ok()?;
    let key = PcKey::of(&pc.detection.profile).ok()?;
    let of = |release| store.last_files_of::<Advice>(&key, pc::mac(release), &builds);
    let newest = || store.last_files::<Advice>(&key, &builds);
    let (build, last) = match wanted {
        Which::Newest => newest(),
        Which::Rather(id) => Release::PREFERRED.into_iter().filter_map(of).find(|(build, _)| build.info.id == id).or_else(newest),
        Which::Of(release) => of(release),
    }?;
    let release = Release::PREFERRED.into_iter().find(|r| pc::mac(*r) == build.info.release)?;
    let drive = pc.detection.profile.drives.iter().find(|d| drive_mark(d) == last.drive).map(|d| d.key.as_str().to_owned());
    let old = Old { app: &build.info.app_version, opencore: &build.info.opencore_version, parts: &build.info.components, tries: last.advice.tries.iter().any(|one| one.used) };
    // Files from before 1.4.0 have them only if the person had checked the sockets.
    let sockets = || SOCKETS.iter().all(|kext| !build.folder.join("EFI/OC/Kexts").join(kext).exists()) && usb_map(store, pc, root).is_some();
    Some(Last {
        old_ports: old_ports(store, pc, root, &build.folder, last.own_ports),
        gains: drive.as_deref().map(|drive| pc.gains_with_sockets(release, drive, &old, sockets())).unwrap_or_default(),
        app: build.info.app_version.clone(),
        release,
        id: build.info.id.clone(),
        folder: build.folder,
        made_at: build.info.made_at,
        edited: build.info.edited_from.is_some(),
        drive,
        // Files from before get the words of today.
        advice: Advice { next: advice::next(pc, release), ..last.advice },
    })
}

/// Whether the files in this folder have other USB ports than the person wants now. The automatic map learns something new
/// every day, so it alone is no reason to make them again. `own_ports`: see [`LastFiles`].
fn old_ports(store: &IdentityStore, pc: &Pc, root: &Path, folder: &Path, own_ports: bool) -> Option<OldPorts> {
    let info = std::fs::read(folder.join(hackbook_kexts::USB_MAP_INFO)).ok();
    let is_other = |map: &UsbMap| info.as_ref().is_some_and(|info| hackbook_kexts::is_usb_map_of(info, map) == Some(false));
    let is_by_hand = info.as_ref().is_some_and(|info| hackbook_kexts::is_usb_map_by_hand(info));
    if let Some(kept) = kept_ports(store, pc, root) {
        // Without a map, the files are from before the result. The map of Hackbook 1.3 can be from the same check.
        let is_from_1_3 = folder.join("EFI/OC/Kexts").join(SOCKETS[1]).exists();
        let is_old = if info.is_some() { is_other(&kept.map) } else { kept.is_by_hand() || !is_from_1_3 };
        return is_old.then_some(OldPorts::Chosen);
    }
    match saved_ports(store, pc) {
        Some(saved) if saved.is_by_hand() => is_by_hand.then_some(OldPorts::DoesNotFit),
        Some(_) => is_by_hand.then_some(OldPorts::Chosen),
        None => (is_by_hand || (own_ports && usb_map(store, pc, root).is_some_and(|map| is_other(&map)))).then_some(OldPorts::Chosen),
    }
}

/// Startup files can be made on this system.
pub fn can_build() -> bool {
    hackbook_host::CAN_CHECK && !matches!(Folders::of_this_user(), Err(FoldersError::NotYet))
}

/// Windows has no such links and names in a folder.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use hackbook_build::BuildInfo;
    use hackbook_core::ports::Change;
    use hackbook_types::{BuildProfile, MacRelease, Sha256Hash, TreeEntry, TreeManifest};
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::os::unix::fs::symlink;

    const PLACE: &str = "0000:00:15.0";

    struct Home(PathBuf);

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn put(file: PathBuf, text: impl AsRef<[u8]>) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    impl Home {
        /// A PC with one USB controller and three slow sockets.
        fn new(name: &str) -> Home {
            let home = Home(std::env::temp_dir().join(format!("hackbook-real-{name}-{}", std::process::id())));
            let (dir, sys) = (home.root().join("sys/devices/pci0000:00").join(PLACE), home.root().join("sys/bus"));
            for (file, text) in [("vendor", "0x1b21"), ("device", "0x1111"), ("class", "0x0c0330"), ("subsystem_vendor", "0x1849"), ("subsystem_device", "0x1234"), ("firmware_node/path", "\\_SB_.PCI0.XHC_"), ("usb1/speed", "480"), ("usb1/maxchild", "3")] {
                put(dir.join(file), format!("{text}\n"));
            }
            for port in 1..4 {
                for (file, text) in [("connect_type", "hotplug".to_owned()), ("location", "0x00000000".into()), ("firmware_node/adr", format!("0x{port:08x}"))] {
                    put(home.port(port).join(file), format!("{text}\n"));
                }
            }
            for folder in ["pci/devices", "usb/devices"] {
                fs::create_dir_all(sys.join(folder)).unwrap();
            }
            symlink(&dir, sys.join("pci/devices").join(PLACE)).unwrap();
            symlink(dir.join("usb1"), sys.join("usb/devices/usb1")).unwrap();
            home
        }

        fn root(&self) -> PathBuf {
            self.0.join("root")
        }

        fn port(&self, number: u8) -> PathBuf {
            self.root().join(format!("sys/devices/pci0000:00/{PLACE}/usb1/1-0:1.0/usb1-port{number}"))
        }

        fn plug(&self, number: u8) {
            let dir = self.root().join(format!("sys/devices/pci0000:00/{PLACE}/usb1/1-{number}"));
            put(dir.join("product"), "Stick\n");
            for (file, code) in [("bInterfaceClass", "08"), ("bInterfaceSubClass", "06"), ("bInterfaceProtocol", "50")] {
                put(dir.join(format!("1-{number}:1.0")).join(file), format!("{code}\n"));
            }
            symlink(dir, self.port(number).join("device")).unwrap();
        }

        fn store(&self) -> IdentityStore {
            let folders = Folders::below(&self.0.join("own")).unwrap();
            IdentityStore::open(&folders.identities).unwrap()
        }

        /// Finished files of an older Hackbook, with this driver in them.
        fn lay_down(&self, id: &str, kext: &str, pc: &Pc, store: &IdentityStore) {
            let at = Folders::below(&self.0.join("own")).unwrap().builds.join(format!("2026-12-01-141500-{id}"));
            let hash = |bytes: &[u8]| Sha256Hash(Sha256::digest(bytes).into());
            let entries = ["EFI/OC/config.plist".to_owned(), format!("EFI/OC/Kexts/{kext}/Contents/Info.plist")].map(|path| {
                put(at.join(&path), &path);
                TreeEntry { path: path.parse().unwrap(), size: path.len() as u64, sha256: hash(path.as_bytes()) }
            });
            let tree = TreeManifest::new(entries.to_vec()).unwrap();
            let info = BuildInfo {
                edited_from: None,
                format: 1,
                id: id.into(),
                app_version: "1.3.1".into(),
                made_at: 1_796_000_000,
                profile: BuildProfile::Install,
                release: MacRelease::Sequoia,
                untested: false,
                opencore_version: "1.0.8".into(),
                components: pc::catalogue().unwrap().components.iter().map(|part| (part.id.clone(), part.version.clone())).collect(),
                catalogue_sequence: None,
                tree_hash: hash(tree.hash_input().as_bytes()),
                tree,
            };
            put(at.join(".hackbook-build"), format!("Hackbook made this folder. Build {id}\n"));
            put(at.join("build-manifest.json"), serde_json::to_vec(&info).unwrap());
            let advice = hackbook_core::after::no_advice();
            let last = LastFiles { build: id.into(), drive: drive_mark(&pc.detection.profile.drives[0]), advice, own_ports: false };
            store.remember_files(&PcKey::of(&pc.detection.profile).unwrap(), MacRelease::Sequoia, &last).unwrap();
        }
    }

    fn desktop() -> Pc {
        pc::from_detection(serde_json::from_str(include_str!("../../core/tests/desktop.json")).unwrap()).unwrap()
    }

    /// Asked as the page asks. Files from before 1.4.0 have the sockets only if the person had checked them.
    #[test]
    fn files_without_the_sockets_are_told_about_them() {
        let (home, pc) = (Home::new("gains"), desktop());
        let store = home.store();
        let builds = Folders::below(&home.0.join("own")).unwrap().builds;
        let gains = |root: &Path| find_last(&store, &builds, &pc, Which::Newest, root).unwrap().gains.into_iter().map(|gain| gain.title).collect::<Vec<_>>();
        home.lay_down("00000000000000a1", "Lilu.kext", &pc, &store);
        assert_eq!(gains(&home.root()), ["The USB sockets are set up for this PC"]);
        let of = |release| find_last(&store, &builds, &pc, Which::Of(release), &home.root()).map(|last| last.id);
        assert!(of(Release::Sequoia).as_deref() == Some("00000000000000a1") && of(Release::Sonoma).is_none());
        // New files would not have them either, because nobody can tell the sockets of this one apart.
        assert!(gains(&home.0.join("nothing")).is_empty());
        for (id, kext) in [("00000000000000a2", SOCKETS[0]), ("00000000000000a3", SOCKETS[1])] {
            home.lay_down(id, kext, &pc, &store);
            assert!(gains(&home.root()).is_empty(), "{kext}");
        }
    }

    /// What the person has checked is used for new files, also if another socket was in use since then. The steps in
    /// macOS say so, and that the check has to be made again.
    #[test]
    fn a_check_of_the_person_stays_until_the_next_one() {
        let (home, pc) = (Home::new("map"), desktop());
        let store = home.store();
        let map = || usb_map(&store, &pc, &home.root()).unwrap();
        let by_itself = map();
        home.plug(1);
        let mut kept = watch_ports(&store, &pc, hackbook_ports::read(&home.root())).unwrap().keep().unwrap();
        kept.map.controllers[0].ports.retain(|port| port.index == 1);
        store.remember_ports(&PcKey::of(&pc.detection.profile).unwrap(), &kept).unwrap();
        assert_eq!(map().controllers[0].ports.len(), 1);
        home.plug(2);
        watch_ports(&store, &pc, hackbook_ports::read(&home.root())).unwrap();
        assert_eq!(map().controllers[0].ports.len(), 1, "the socket was seen, but the check of the person counts");
        store.forget_ports(&PcKey::of(&pc.detection.profile).unwrap()).unwrap();
        assert_eq!(map().controllers[0].ports.len(), by_itself.controllers[0].ports.len());
    }

    /// The person has turned socket 1 off by hand. Something is in it later, and it stays off. An agent hears that, and not
    /// what the automatic map would do.
    #[test]
    fn a_choice_by_hand_wins_and_is_told() {
        let (home, pc) = (Home::new("by-hand"), desktop());
        let (store, key) = (home.store(), PcKey::of(&pc.detection.profile).unwrap());
        let scan = || hackbook_ports::read(&home.root());
        let numbers = || usb_map(&store, &pc, &home.root()).unwrap().controllers[0].ports.iter().map(|port| port.index).collect::<Vec<_>>();
        let told = || look_at_ports(&store, &pc, &home.root(), Duration::ZERO, &|| false, &|_, _| {}).unwrap();
        let states = |ports: &UsbPorts| ports.told.sockets.iter().map(|one| (one.ports.clone(), one.in_macos)).collect::<Vec<_>>();
        let first = told();
        assert_eq!((numbers(), first.chosen, first.by_hand), (vec![1, 2, 3], false, false));
        assert!(states(&first).iter().all(|(_, state)| *state == "works"));

        let mut watch = watch_ports(&store, &pc, scan()).unwrap();
        watch.open_table(false);
        assert!(watch.keep().is_none(), "looking at it changes nothing");
        let place = watch.page().table.unwrap().controllers[0].rows[0].place;
        assert!(watch.change(&Change::Socket { place, on: false }));
        store.remember_ports(&key, &watch.keep().unwrap()).unwrap();
        assert_eq!(numbers(), [2, 3]);

        home.plug(1);
        let later = told();
        assert_eq!(numbers(), [2, 3], "the socket was seen, but the choice of the person counts");
        assert_eq!(states(&later), [(vec![1], "off"), (vec![2], "works"), (vec![3], "works")]);
        assert!(later.told.sockets[0].in_use && later.told.sockets[0].controller == PLACE);
        assert!(later.chosen && later.by_hand && !later.told.needs_the_person && later.told.more_room.is_none());

        // The page says it, and the choice stays, until the person goes back to the automatic map.
        let mut again = watch_ports(&store, &pc, scan()).unwrap();
        again.open_table(false);
        assert!(again.page().table.unwrap().controllers[0].rows[0].care);
        store.forget_ports(&key).unwrap();
        assert_eq!((numbers(), told().by_hand), (vec![1, 2, 3], false));
    }

    /// Socket 1 is turned off and that is kept.
    fn turn_off_the_first(store: &IdentityStore, pc: &Pc, root: &Path) {
        let mut watch = watch_ports(store, pc, hackbook_ports::read(root)).unwrap();
        watch.open_table(false);
        let place = watch.page().table.unwrap().controllers[0].rows[0].place;
        assert!(watch.change(&Change::Socket { place, on: false }));
        store.remember_ports(&PcKey::of(&pc.detection.profile).unwrap(), &watch.keep().unwrap()).unwrap();
    }

    /// Try Them forgets the sockets of earlier days, and the table that is opened from there does not.
    #[test]
    fn a_table_after_try_them_knows_earlier_days() {
        let (home, pc) = (Home::new("anew"), desktop());
        let store = home.store();
        let scan = || hackbook_ports::read(&home.root());
        home.plug(1);
        watch_ports(&store, &pc, scan()).unwrap();
        fs::remove_file(home.port(1).join("device")).unwrap();
        let mut watch = watch_anew(&store, &pc, scan()).unwrap();
        assert_eq!(watch.page().found, 0);
        watch.change(&Change::Open);
        let place = watch.page().table.unwrap().controllers[0].rows[0].place;
        watch.change(&Change::Socket { place, on: false });
        assert_eq!(watch.page().table.unwrap().ask.unwrap().rows[0].detail, "Used before");
    }

    /// The person turns a socket off in the window while an agent watches. The answer is about one and the same choice.
    #[test]
    fn a_choice_during_the_watch_of_an_agent_counts() {
        let (home, pc) = (Home::new("while"), desktop());
        let store = home.store();
        let done = std::cell::Cell::new(false);
        let show = |_: f64, _: &str| if !done.replace(true) { turn_off_the_first(&store, &pc, &home.root()) };
        let ports = look_at_ports(&store, &pc, &home.root(), Duration::from_millis(50), &|| false, &show).unwrap();
        assert!(done.get() && ports.chosen && ports.by_hand && !ports.does_not_fit);
        assert_eq!(ports.told.sockets.iter().map(|one| one.in_macos).collect::<Vec<_>>(), ["off", "works", "works"]);
    }

    /// One look in which a controller is asleep does not take the choice away. A PC that has really changed waits for nothing.
    #[test]
    fn a_controller_that_is_asleep_is_looked_at_again() {
        let (home, pc) = (Home::new("asleep"), desktop());
        let store = home.store();
        turn_off_the_first(&store, &pc, &home.root());
        let saved = saved_ports(&store, &pc).unwrap();
        let awake = hackbook_ports::read(&home.root());
        let mut asleep = awake.clone();
        asleep.controllers[0].ports.clear();
        asleep.controllers[0].complete = false;
        let looks = std::cell::Cell::new(0);
        let look = |sleeps: usize| {
            looks.set(0);
            let (looks, awake, asleep) = (&looks, &awake, &asleep);
            move || {
                looks.set(looks.get() + 1);
                if looks.get() > sleeps { awake.clone() } else { asleep.clone() }
            }
        };
        let in_vain = InVain::default();
        assert!(fitting(&saved, look(1), Duration::from_secs(5), &in_vain).is_some_and(|kept| kept.is_by_hand()));
        assert!(looks.get() == 2 && fitting(&saved, look(usize::MAX), Duration::ZERO, &in_vain).is_none());
        // It never shows them, so nobody waits for it a second time.
        assert!(fitting(&saved, look(usize::MAX), Duration::from_secs(5), &in_vain).is_none() && looks.get() == 1);
        // Until it has shown them once.
        assert!(fitting(&saved, look(0), Duration::from_secs(5), &in_vain).is_some());
        assert!(fitting(&saved, look(1), Duration::from_secs(5), &in_vain).is_some() && looks.get() == 2);
        let mut changed = awake.clone();
        changed.controllers[0].ports[1].number = Some(9);
        let began = Instant::now();
        assert!(fitting(&saved, || changed.clone(), Duration::from_secs(5), &in_vain).is_none() && began.elapsed() < Duration::from_secs(1));
    }

    /// Also after a restart, Hackbook knows that finished files have other ports than the person wants, and why.
    #[test]
    fn files_from_before_a_choice_are_old() {
        let (home, pc) = (Home::new("old"), desktop());
        let (store, key) = (home.store(), PcKey::of(&pc.detection.profile).unwrap());
        let (files, own) = (home.0.join("files"), std::cell::Cell::new(false));
        let make = || {
            let map = usb_map(&store, &pc, &home.root()).unwrap();
            own.set(kept_ports(&store, &pc, &home.root()).is_some());
            put(files.join(hackbook_kexts::USB_MAP_INFO), hackbook_kexts::usb_map_plist(&map, &"iMac19,1".parse().unwrap(), MacRelease::Sequoia).unwrap());
        };
        let why = || old_ports(&store, &pc, &home.root(), &files, own.get());
        let is_old = || why() == Some(OldPorts::Chosen);
        assert!(why().is_none(), "files without a map say nothing");
        make();
        home.plug(2);
        watch_ports(&store, &pc, hackbook_ports::read(&home.root())).unwrap();
        assert!(!is_old(), "what the automatic map learns is no reason");
        turn_off_the_first(&store, &pc, &home.root());
        assert!(is_old());
        make();
        assert!(!is_old());
        store.forget_ports(&key).unwrap();
        assert!(is_old(), "Use Automatic");

        // The ports had no numbers when these files were made, so there is no map in them.
        fs::remove_dir_all(&files).unwrap();
        turn_off_the_first(&store, &pc, &home.root());
        assert!(is_old());
        // With the other driver, these are files of Hackbook 1.3, and they can only be from before a choice by hand.
        put(files.join("EFI/OC/Kexts").join(SOCKETS[1]).join("Contents/Info.plist"), "");
        assert!(is_old());
        store.remember_ports(&key, &tried(&home, 1)).unwrap();
        assert!(why().is_none(), "they can have the same sockets");
        fs::remove_dir_all(&files).unwrap();
        assert!(is_old());

        // Check Again and then Skip forgets what was tried, and the automatic map has more sockets.
        make();
        assert!(why().is_none());
        store.forget_ports(&key).unwrap();
        assert!(is_old());
        make();
        assert!(why().is_none());
    }

    /// The person has tried only this socket, and the others get no place.
    fn tried(home: &Home, port: u8) -> Kept {
        home.plug(port);
        let mut kept = Watch::start(hackbook_ports::read(&home.root())).unwrap().keep().unwrap();
        kept.map.controllers[0].ports.retain(|one| one.index == port);
        kept
    }

    /// The ports of the PC have changed. The automatic map is used, and the choice is still there.
    #[test]
    fn a_choice_that_does_not_fit_is_kept() {
        let (home, pc) = (Home::new("changed"), desktop());
        let (store, key) = (home.store(), PcKey::of(&pc.detection.profile).unwrap());
        let mut watch = watch_ports(&store, &pc, hackbook_ports::read(&home.root())).unwrap();
        watch.open_table(false);
        let place = watch.page().table.unwrap().controllers[0].rows[0].place;
        watch.change(&Change::Socket { place, on: false });
        store.remember_ports(&key, &watch.keep().unwrap()).unwrap();
        let files = home.0.join("files");
        put(files.join(hackbook_kexts::USB_MAP_INFO), hackbook_kexts::usb_map_plist(&usb_map(&store, &pc, &home.root()).unwrap(), &"iMac19,1".parse().unwrap(), MacRelease::Sequoia).unwrap());
        let why = || old_ports(&store, &pc, &home.root(), &files, true);
        let unused = || unused_choice(&store, &pc, kept_ports(&store, &pc, &home.root()).as_ref());
        assert!(why().is_none() && unused().is_none());
        // The second port has another number now.
        put(home.port(2).join("firmware_node/adr"), "0x00000009\n");
        let map = usb_map(&store, &pc, &home.root()).unwrap();
        assert!(!map.by_hand && map.controllers[0].ports.len() == 3 && kept_ports(&store, &pc, &home.root()).is_none());
        // The files have the choice, and new ones would not. So the question about them is another one.
        assert!(why() == Some(OldPorts::DoesNotFit) && unused().is_some_and(|note| note.title.contains("does not fit any more")));
        put(files.join(hackbook_kexts::USB_MAP_INFO), hackbook_kexts::usb_map_plist(&map, &"iMac19,1".parse().unwrap(), MacRelease::Sequoia).unwrap());
        assert!(why().is_none(), "new files have the automatic map, and nobody asks about them again");
        let page = watch_ports(&store, &pc, hackbook_ports::read(&home.root())).unwrap().known().unwrap();
        assert!(page.note.is_some() && !page.skip, "the person has to see it");
        // An agent hears it too.
        let told = look_at_ports(&store, &pc, &home.root(), Duration::ZERO, &|| false, &|_, _| {}).unwrap();
        assert!(told.does_not_fit && !told.chosen && !told.by_hand && told.told.sockets.iter().all(|one| one.in_macos == "works"));
        assert!(saved_ports(&store, &pc).unwrap().is_by_hand());
    }
}
