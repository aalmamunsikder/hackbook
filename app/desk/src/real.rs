//! A real build on this computer: folders, password window, serial numbers and downloads.
//! Runs on a thread of its own, never on the one that draws the window.

use hackbook_core::advice::Advice;
use hackbook_core::ports::{Kept, Told, Watch};
use hackbook_core::renew::{Gain, Old};
use hackbook_core::make::{self, Failure, FailureKind, Made, Now, Order, Tools};
use hackbook_core::{advice, pc, pc::Pc, versions::Release};
use hackbook_build::{BuildFolder, Host, RealHost};
use hackbook_fetch::{Cache, Catalogue, DiskSpace, FetchFailure, Fetcher, SystemClock, UreqHttp};
use hackbook_host::{drive_mark, AdminTables, Folders, FoldersError, IdentityStore, LastFiles, PcKey, SettingsChecker};
use hackbook_prepare::{AcpiTables, PcTables, PrepareError, Stop, TableFolder};
use hackbook_ports::{Scan, UsbMap, Used};
use hackbook_types::{Tri, UserError};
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
    let ports = usb_map(&store, pc, made_up.unwrap_or(Path::new("/")));
    let order = Order { ports: ports.as_ref(), ..order };
    let made = make::make(pc, order, &tools, show, stop)?;
    remember(&store, pc, order.release, order.drive, &made);
    // Old downloads that no list names any more. The files are finished, so nothing waits for this, and what can't be
    // deleted now goes the next time.
    let needed = catalogue.components.iter().map(|component| component.sha256).collect();
    let _ = cache.clean(&needed, std::time::SystemTime::now());
    Ok(made)
}

/// The files are finished. If this can't be saved, the next time only starts without it.
fn remember(store: &IdentityStore, pc: &Pc, release: Release, drive: &str, made: &Made) {
    let Ok(key) = PcKey::of(&pc.detection.profile) else { return };
    let used: Vec<_> = made.advice.tries.iter().filter(|t| t.used).map(|t| t.id.clone()).collect();
    let _ = store.remember_tries(&key, pc::mac(release), &used);
    let drive = pc.detection.profile.drives.iter().find(|d| d.key.as_str() == drive).map(drive_mark).unwrap_or_default();
    let _ = store.remember_files(&key, pc::mac(release), &LastFiles { build: made.build.clone(), drive, advice: made.advice.clone() });
}

/// The USB ports that the person has checked, if this PC still has the same ones.
pub fn kept_ports(store: &IdentityStore, pc: &Pc, root: &Path) -> Option<Kept> {
    let kept: Kept = store.ports(&PcKey::of(&pc.detection.profile).ok()?)?;
    kept.if_it_fits(hackbook_ports::read(root))
}

/// The map of the USB ports for the startup files: what the person has tried, and otherwise what the firmware says.
/// `None` for the report of another PC, and if the ports can't be told apart.
fn usb_map(store: &IdentityStore, pc: &Pc, root: &Path) -> Option<UsbMap> {
    if pc.opened {
        return None;
    }
    kept_ports(store, pc, root).map(|kept| kept.map).or_else(|| watch_ports(store, pc, hackbook_ports::read(root))?.map())
}

/// Begins a check that knows which sockets were in use before, and remembers the ones that are in use now.
pub fn watch_ports(store: &IdentityStore, pc: &Pc, scan: Scan) -> Option<Watch> {
    let before = used_ports(store, pc);
    let watch = Watch::start_with(scan, &before)?;
    remember_used(store, pc, &watch, &before);
    Some(watch)
}

/// The sockets of this PC, for an agent.
pub struct UsbPorts {
    pub told: Told,
    /// The person has checked them in the window, and that result is used.
    pub chosen: bool,
}

/// Looks at the sockets for some time and remembers the ones that are used. `None` if they can't be told apart.
pub fn usb_ports(pc: &Pc, root: &Path, time: Duration, stopped: &dyn Fn() -> bool, show: &dyn Fn(f64, &str)) -> Option<UsbPorts> {
    let (_, store) = open_store()?;
    let mut watch = watch_ports(&store, pc, hackbook_ports::read(root))?;
    let start = Instant::now();
    while start.elapsed() < time && !stopped() {
        show(start.elapsed().as_secs_f64() / time.as_secs_f64(), "Watching the USB sockets");
        std::thread::sleep(Duration::from_millis(300).min(time.saturating_sub(start.elapsed())));
        watch.look(hackbook_ports::read(root));
    }
    remember_used(&store, pc, &watch, &used_ports(&store, pc));
    Some(UsbPorts { told: watch.told(), chosen: kept_ports(&store, pc, root).is_some() })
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
}

/// The newest finished files for this PC. `None` if the folder was deleted or changed.
/// `wanted`: rather the files with this id, if they are the last ones of their version.
pub fn last_files(pc: &Pc, wanted: Option<&str>) -> Option<Last> {
    let (folders, store) = open_store()?;
    find_last(&store, &folders.builds, pc, wanted)
}

fn find_last(store: &IdentityStore, builds: &Path, pc: &Pc, wanted: Option<&str>) -> Option<Last> {
    let builds = BuildFolder::open(&RealHost, builds).ok()?;
    let key = PcKey::of(&pc.detection.profile).ok()?;
    let of_wanted = |id: &str| Release::PREFERRED.into_iter().filter_map(|release| store.last_files_of::<Advice>(&key, pc::mac(release), &builds)).find(|(build, _)| build.info.id == id);
    let (build, last) = wanted.and_then(of_wanted).or_else(|| store.last_files::<Advice>(&key, &builds))?;
    let release = Release::PREFERRED.into_iter().find(|r| pc::mac(*r) == build.info.release)?;
    let drive = pc.detection.profile.drives.iter().find(|d| drive_mark(d) == last.drive).map(|d| d.key.as_str().to_owned());
    let old = Old { app: &build.info.app_version, opencore: &build.info.opencore_version, parts: &build.info.components, tries: last.advice.tries.iter().any(|one| one.used) };
    Some(Last {
        gains: drive.as_deref().map(|drive| pc.gains(release, drive, &old)).unwrap_or_default(),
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

/// Startup files can be made on this system.
pub fn can_build() -> bool {
    hackbook_host::CAN_CHECK && !matches!(Folders::of_this_user(), Err(FoldersError::NotYet))
}
