//! A made-up plan with made-up files, a folder to build in, and a computer whose
//! every step can be made to fail.

use std::any::Any;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use hackbook_types::*;

use crate::*;

/// Not a real serial number. It must never show up outside `config.plist`.
pub const SERIAL: &str = "MADEUPSERIAL";

pub fn path(text: &str) -> RelPath {
    text.parse().unwrap()
}

/// A folder for one test. It is gone afterwards.
pub struct TestFolder(pub PathBuf);

impl TestFolder {
    pub fn new() -> Self {
        // Windows writes such names with something in front that Hackbook never uses.
        let base = fs::canonicalize(std::env::temp_dir()).unwrap();
        let base = std::path::PathBuf::from(base.to_str().unwrap().trim_start_matches(r"\\?\"));
        let folder = base.join(format!("hackbook-test-{}-{:016x}", std::process::id(), RealHost.random()));
        fs::create_dir(&folder).unwrap();
        TestFolder(folder)
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> =
            fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Every file below a folder with its content.
pub fn contents(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.extend(contents(&path));
        } else {
            all.insert(path.clone(), fs::read(&path).unwrap());
        }
    }
    all
}

// --- downloads -------------------------------------------------------------

#[derive(Default)]
pub struct Parts {
    pub parts: BTreeMap<ComponentId, (String, BTreeMap<RelPath, Vec<u8>>)>,
    /// Files that are not what the catalogue says.
    pub damaged: Option<RelPath>,
}

impl PartSource for Parts {
    fn part(&self, id: &ComponentId) -> Option<Part> {
        let (version, files) = self.parts.get(id)?;
        let entry = |(path, bytes): (&RelPath, &Vec<u8>)| TreeEntry {
            path: path.clone(),
            size: bytes.len() as u64,
            sha256: crate::layout::sha256(bytes),
        };
        Some(Part { version: version.clone(), files: TreeManifest::new(files.iter().map(entry).collect()).unwrap() })
    }

    fn read(&self, id: &ComponentId, path: &RelPath) -> Result<Vec<u8>, PartError> {
        let mut bytes = self.parts.get(id).and_then(|(_, files)| files.get(path)).cloned().ok_or(PartError::Missing)?;
        if self.damaged.as_ref() == Some(path) {
            bytes[0] ^= 1;
        }
        Ok(bytes)
    }

    fn catalogue_sequence(&self) -> Option<u64> {
        Some(42)
    }
}

pub struct Validator {
    pub version: Option<&'static str>,
    pub verdict: Verdict,
    pub on_check: Box<dyn Fn(&Path)>,
}

impl ConfigValidator for Validator {
    fn opencore_version(&self) -> Option<String> {
        self.version.map(str::to_owned)
    }

    fn check(&self, config: &Path) -> Verdict {
        (self.on_check)(config);
        self.verdict
    }
}

// --- the plan --------------------------------------------------------------

pub fn efi_program() -> Vec<u8> {
    let mut bytes = vec![0; 0x200];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[0x3c] = 0x80;
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    bytes[0x84..0x86].copy_from_slice(&0x8664_u16.to_le_bytes());
    bytes[0x98..0x9a].copy_from_slice(&0x20b_u16.to_le_bytes());
    bytes[0xdc] = 10;
    bytes
}

pub fn table() -> Vec<u8> {
    let mut bytes = vec![0; 40];
    bytes[..4].copy_from_slice(b"SSDT");
    bytes[4] = 40;
    let sum = bytes.iter().fold(0_u8, |sum, b| sum.wrapping_add(*b));
    bytes[9] = 0_u8.wrapping_sub(sum);
    bytes
}

pub fn info_plist(identifier: &str, executable: Option<&str>, needs: &[&str]) -> Vec<u8> {
    let program = executable.map(|name| format!("<key>CFBundleExecutable</key><string>{name}</string>"));
    let needs: String = needs.iter().map(|id| format!("<key>{id}</key><string>1.0</string>")).collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
         <key>CFBundleIdentifier</key><string>{identifier}</string>{}\
         <key>OSBundleLibraries</key><dict><key>com.apple.kpi.bsd</key><string>8.0</string>{needs}</dict>\
         </dict></plist>",
        program.unwrap_or_default()
    )
    .into_bytes()
}

fn kext(component: Option<&'static str>, bundle: &str, program: Option<&str>, identifier: &str) -> PlannedKext {
    PlannedKext {
        id: KextId::from_static("Example"),
        component: component.map(ComponentId::from_static),
        bundle_path: path(bundle),
        executable_path: program.map(|name| path(&format!("Contents/MacOS/{name}"))),
        plist_path: path("Contents/Info.plist"),
        identifier: Some(identifier.into()),
        kernel: KernelRange::ALL,
        tier: KextTier::Boot,
        rule: RuleId::from_static("04.SYS-1"),
        reason: MessageKey::from_static("kexts.always"),
        evidence: Evidence::Verified,
        device: None,
    }
}

fn from_part(target: &str, kind: FileKind, id: &'static str, output: &str) -> FilePlacement {
    let source = FileSource::Component { id: ComponentId::from_static(id), output: path(output) };
    FilePlacement { path: path(target), kind, source }
}

pub fn made(target: &str, kind: FileKind, bytes: &[u8]) -> FilePlacement {
    FilePlacement { path: path(target), kind, source: FileSource::Generated(bytes.into()) }
}

/// A small `config.plist` that fits the plan. The tests change it by replacing text.
pub fn config_text(plan: &BuildPlan) -> String {
    let entry = |body: String| format!("<dict><key>Enabled</key><true/>{body}</dict>");
    let named = |name: &str| entry(format!("<key>Path</key><string>{name}</string>"));
    let mut tables: String = plan.tables.iter().map(|table| named(table.file_name.as_str())).collect();
    // A table among the other files waits, switched off.
    let waiting = plan.files.iter().filter_map(|file| file.path.as_str().strip_prefix("EFI/OC/ACPI/"));
    tables.extend(waiting.map(|name| named(name).replace("<true/>", "<false/>")));
    let files = |folder: &str| -> String {
        let names = plan.files.iter().filter_map(|file| file.path.as_str().strip_prefix(folder));
        names.map(named).collect()
    };
    let kexts: String = plan
        .kexts
        .iter()
        .map(|kext| {
            entry(format!(
                "<key>BundlePath</key><string>{}</string><key>ExecutablePath</key><string>{}</string>\
                 <key>PlistPath</key><string>{}</string><key>MinKernel</key><string></string>\
                 <key>MaxKernel</key><string></string>",
                kext.bundle_path,
                kext.executable_path.as_ref().map(RelPath::as_str).unwrap_or_default(),
                kext.plist_path,
            ))
        })
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
         <key>ACPI</key><dict><key>Add</key><array>{tables}</array></dict>\
         <key>Kernel</key><dict><key>Add</key><array>{kexts}</array></dict>\
         <key>Misc</key><dict>\
         <key>Boot</key><dict><key>PickerMode</key><string>Builtin</string>\
         <key>PickerVariant</key><string>Auto</string>\
         <key>PickerAttributes</key><integer>16</integer></dict>\
         <key>Security</key><dict><key>DmgLoading</key><string>Signed</string>\
         <key>ScanPolicy</key><integer>0</integer></dict>\
         <key>Tools</key><array>{}</array></dict>\
         <key>PlatformInfo</key><dict><key>Generic</key><dict>\
         <key>SystemSerialNumber</key><string>{SERIAL}</string><key>MLB</key><string>{SERIAL}00000</string>\
         <key>SystemUUID</key><string>00000000-0000-4000-8000-000000000001</string>\
         <key>ROM</key><data>AgAAAAAB</data></dict></dict>\
         <key>UEFI</key><dict><key>Drivers</key><array>{}</array></dict>\
         </dict></plist>",
        files("EFI/OC/Tools/"),
        files("EFI/OC/Drivers/"),
    )
}

/// Everything that a build needs, and a folder for it.
pub struct World {
    pub folder: TestFolder,
    pub plan: BuildPlan,
    pub parts: Parts,
    pub validator: Validator,
}

impl World {
    pub fn new() -> Self {
        Self::at(TestFolder::new())
    }

    pub fn at(folder: TestFolder) -> Self {
        let mut parts = Parts::default();
        let mut add = |id: &'static str, version: &str, files: Vec<(&str, Vec<u8>)>| {
            let files = files.into_iter().map(|(name, bytes)| (path(name), bytes)).collect();
            parts.parts.insert(ComponentId::from_static(id), (version.into(), files));
        };
        let opencore = ["BOOTx64.efi", "OpenCore.efi", "OpenRuntime.efi", "Shell.efi", "NotUsed.efi"];
        add("opencore", "1.0.8", opencore.map(|name| (name, efi_program())).into());
        add("hfs", "2024", vec![("HfsPlus.efi", efi_program())]);
        add("amd-patches", "1", vec![("patches.plist", b"<plist/>".to_vec())]);
        add(
            "lilu",
            "1.7.1",
            vec![
                ("Lilu.kext/Contents/Info.plist", info_plist("as.vit9696.Lilu", Some("Lilu"), &[])),
                ("Lilu.kext/Contents/MacOS/Lilu", vec![1; 5000]),
                ("Lilu.kext.dSYM/Contents/Info.plist", b"not wanted".to_vec()),
            ],
        );
        add(
            "input",
            "2.3",
            vec![
                ("Input.kext/Contents/Info.plist", info_plist("org.example.input", Some("Input"), &["as.vit9696.Lilu"])),
                ("Input.kext/Contents/MacOS/Input", vec![2; 100]),
                (
                    "Input.kext/Contents/PlugIns/Mouse.kext/Contents/Info.plist",
                    info_plist("org.example.mouse", Some("Mouse"), &["org.example.input"]),
                ),
                ("Input.kext/Contents/PlugIns/Mouse.kext/Contents/MacOS/Mouse", vec![3; 100]),
                ("Input.kext/Contents/PlugIns/Unused.kext/Contents/MacOS/Unused", vec![4; 100]),
            ],
        );
        let mut plan = BuildPlan {
            profile: BuildProfile::Install,
            target: MacTarget::whole(MacRelease::Sequoia, DarwinVersion::new(24, 6, 0)),
            offer: Offer::Offered,
            untested_accepted: false,
            opencore_version: "1.0.8".into(),
            tables: vec![GeneratedTable {
                file_name: path("SSDT-EC.aml"),
                comment: "SSDT-EC".into(),
                bytes: table().into(),
            }],
            kexts: vec![
                kext(Some("lilu"), "Lilu.kext", Some("Lilu"), "as.vit9696.Lilu"),
                kext(Some("input"), "Input.kext", Some("Input"), "org.example.input"),
                kext(Some("input"), "Input.kext/Contents/PlugIns/Mouse.kext", Some("Mouse"), "org.example.mouse"),
                kext(None, "UTBMap.kext", None, "org.example.map"),
            ],
            files: vec![
                from_part("EFI/BOOT/BOOTx64.efi", FileKind::Boot, "opencore", "BOOTx64.efi"),
                from_part("EFI/OC/OpenCore.efi", FileKind::Boot, "opencore", "OpenCore.efi"),
                from_part("EFI/OC/Drivers/OpenRuntime.efi", FileKind::Driver, "opencore", "OpenRuntime.efi"),
                from_part("EFI/OC/Drivers/HfsPlus.efi", FileKind::Driver, "hfs", "HfsPlus.efi"),
                from_part("EFI/OC/Tools/Shell.efi", FileKind::Tool, "opencore", "Shell.efi"),
                made(
                    "EFI/OC/Kexts/UTBMap.kext/Contents/Info.plist",
                    FileKind::Kext,
                    &info_plist("org.example.map", None, &[]),
                ),
                made("com.apple.recovery.boot/.contentDetails", FileKind::Guide, b"Install macOS Sequoia"),
                made("START HERE.html", FileKind::Guide, b"<!doctype html><p>Start here"),
                made("Licences/OpenCore.txt", FileKind::Guide, b"BSD 3-Clause"),
            ],
            other_components: [ComponentId::from_static("amd-patches")].into(),
            config: Private::new(Vec::new()),
        };
        plan.config = Private::new(config_text(&plan).into_bytes());
        let validator =
            Validator { version: Some("1.0.8"), verdict: Verdict::NoErrors, on_check: Box::new(|_| {}) };
        World { folder, plan, parts, validator }
    }

    /// Writes the config again after the plan was changed.
    pub fn renew_config(&mut self) {
        self.plan.config = Private::new(config_text(&self.plan).into_bytes());
    }

    pub fn change_config(&mut self, from: &str, to: &str) {
        let text = String::from_utf8(self.plan.config.expose().clone()).unwrap();
        assert!(text.contains(from), "{from}");
        self.plan.config = Private::new(text.replace(from, to).into_bytes());
    }

    pub fn input(&self) -> BuildInput<'_> {
        BuildInput { plan: &self.plan, parts: &self.parts, validator: &self.validator, app_version: "0.1.0" }
    }

    pub fn build_on(&self, host: &dyn Host) -> Result<BuildResult, BuildStopped> {
        self.build_as(host, &quiet_job())
    }

    pub fn build_as(&self, host: &dyn Host, job: &Job) -> Result<BuildResult, BuildStopped> {
        BuildFolder::open(host, &self.folder.0)?.build(self.input(), job)
    }

    pub fn build(&self) -> Result<BuildResult, BuildStopped> {
        self.build_on(&RealHost)
    }

    pub fn store(&self) -> BuildFolder<'static> {
        BuildFolder::open(&RealHost, &self.folder.0).unwrap()
    }
}

pub fn quiet_job() -> Job {
    Job::new("job", |_| {})
}

// --- the computer ----------------------------------------------------------

/// The real computer, with one step that goes wrong.
#[derive(Default)]
pub struct TestHost {
    pub steps: AtomicU64,
    /// Which step fails, counted from 1.
    pub fail_at: Option<(u64, io::ErrorKind)>,
    /// All later steps fail too, as if the power went out.
    pub dead_after: bool,
    /// The whole process dies at the failing step.
    pub abort: bool,
    pub cancel_at: Option<(u64, CancelToken)>,
    /// `Some(None)`: the system does not say.
    pub free: Option<Option<u64>>,
    pub drive: Option<DriveKind>,
    pub beside_home: bool,
    pub private: Option<Tri>,
    pub now: Option<u64>,
    pub random: Mutex<VecDeque<u64>>,
    /// How often a rename finds that another program has the files.
    pub busy: AtomicU32,
    /// The same for a file that is read.
    pub busy_reads: AtomicU32,
    /// How many new lock files are removed by a clean-up of another window, in the
    /// moment before they are locked.
    pub lost_locks: AtomicU32,
    /// A file with this name gets another content than we wrote.
    pub spoil: Option<&'static str>,
    pub pauses: AtomicU32,
    /// The folders whose names were flushed, in order.
    pub synced: Mutex<Vec<PathBuf>>,
}

impl TestHost {
    pub fn failing(step: u64, kind: io::ErrorKind, dead_after: bool) -> Self {
        TestHost { fail_at: Some((step, kind)), dead_after, ..Self::default() }
    }

    fn step(&self) -> io::Result<()> {
        let now = self.steps.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some((_, token)) = self.cancel_at.as_ref().filter(|(at, _)| *at == now) {
            token.cancel();
        }
        match self.fail_at {
            Some((at, _)) if self.abort && now == at => std::process::abort(),
            Some((at, kind)) if now == at || (self.dead_after && now > at) => Err(kind.into()),
            _ => Ok(()),
        }
    }
}

/// True as often as the number says.
fn take_one(number: &AtomicU32) -> bool {
    number.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_ok()
}

impl Host for TestHost {
    fn kind(&self, path: &Path) -> io::Result<Option<Kind>> {
        self.step()?;
        RealHost.kind(path)
    }
    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Kind)>> {
        self.step()?;
        // In order, so that our marker comes first. The worst case for a clean-up.
        let mut entries = RealHost.list(folder)?;
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(entries)
    }
    fn read(&self, path: &Path, limit: u64) -> io::Result<Vec<u8>> {
        self.step()?;
        if take_one(&self.busy_reads) {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        RealHost.read(path, limit)
    }
    fn create_folder(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        RealHost.create_folder(path)
    }
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        // A write that fails leaves half a file.
        if let Err(error) = self.step() {
            if self.steps.load(Ordering::Relaxed) == self.fail_at.unwrap().0 {
                RealHost.write_new(path, &bytes[..bytes.len() / 2])?;
            }
            return Err(error);
        }
        if self.spoil.is_some_and(|name| path.ends_with(name)) {
            let mut other = bytes.to_vec();
            other[0] ^= 1;
            return RealHost.write_new(path, &other);
        }
        RealHost.write_new(path, bytes)
    }
    fn sync_folder(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        self.synced.lock().unwrap().push(path.to_owned());
        RealHost.sync_folder(path)
    }
    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step()?;
        if take_one(&self.busy) {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        RealHost.rename_new(from, to)
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step()?;
        RealHost.replace(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        RealHost.remove_file(path)
    }
    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        RealHost.remove_folder(path)
    }
    fn lock(&self, path: &Path, new: bool) -> io::Result<Box<dyn Any + Send>> {
        self.step()?;
        let lock = RealHost.lock(path, new)?;
        if new && take_one(&self.lost_locks) {
            fs::remove_file(path)?;
        }
        Ok(lock)
    }
    fn free_bytes(&self, folder: &Path) -> Option<u64> {
        self.free.unwrap_or_else(|| RealHost.free_bytes(folder))
    }
    fn drive_kind(&self, folder: &Path) -> DriveKind {
        self.drive.unwrap_or_else(|| RealHost.drive_kind(folder))
    }
    fn is_beside_home(&self, _folder: &Path) -> bool {
        self.beside_home
    }
    fn is_drive_root(&self, folder: &Path) -> Tri {
        RealHost.is_drive_root(folder)
    }
    fn is_private(&self, folder: &Path) -> Tri {
        self.private.unwrap_or_else(|| RealHost.is_private(folder))
    }
    fn now(&self) -> u64 {
        self.now.unwrap_or_else(|| RealHost.now())
    }
    fn random(&self) -> u64 {
        self.random.lock().unwrap().pop_front().unwrap_or_else(|| RealHost.random())
    }
    fn pause(&self, time: Duration) {
        self.pauses.fetch_add(1, Ordering::Relaxed);
        // The long pauses are for virus scanners, and there are none in these tests.
        std::thread::sleep(time.min(Duration::from_millis(5)));
    }
}
