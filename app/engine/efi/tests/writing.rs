//! While startup files are being written, Hackbook must not end. In a program of its own, because everybody shares one
//! number.

use hackbook_build::{DriveKind, Host, Kind, RealHost};
use hackbook_efi::save::{Copies, Goal, SaveError};
use hackbook_efi::{find, At, Edit, Editor, Known, Spot, To, Writing};
use hackbook_types::Tri;
use std::any::Any;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use std::{fs, io};

/// Looks at every step that changes a file whether the window would know.
struct Watched {
    step: AtomicU64,
    /// These steps don't work.
    fail: std::ops::Range<u64>,
}

impl Watched {
    fn new(fail: std::ops::Range<u64>) -> Watched {
        Watched { step: AtomicU64::new(0), fail }
    }
    fn change(&self) -> io::Result<()> {
        assert!(Writing::is_going_on(), "nobody would know about step {}", self.steps());
        if self.fail.contains(&self.step.fetch_add(1, Ordering::Relaxed)) { Err(io::ErrorKind::Other.into()) } else { Ok(()) }
    }
    fn steps(&self) -> u64 {
        self.step.load(Ordering::Relaxed)
    }
}

impl Host for Watched {
    fn kind(&self, path: &Path) -> io::Result<Option<Kind>> {
        RealHost.kind(path)
    }
    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Kind)>> {
        RealHost.list(folder)
    }
    fn read(&self, path: &Path, limit: u64) -> io::Result<Vec<u8>> {
        RealHost.read(path, limit)
    }
    fn create_folder(&self, path: &Path) -> io::Result<()> {
        self.change()?;
        RealHost.create_folder(path)
    }
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.change()?;
        RealHost.write_new(path, bytes)
    }
    fn sync_folder(&self, path: &Path) -> io::Result<()> {
        self.change()?;
        RealHost.sync_folder(path)
    }
    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.change()?;
        RealHost.rename_new(from, to)
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.change()?;
        RealHost.replace(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.change()?;
        RealHost.remove_file(path)
    }
    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        self.change()?;
        RealHost.remove_folder(path)
    }
    fn lock(&self, path: &Path, new: bool) -> io::Result<Box<dyn Any + Send>> {
        RealHost.lock(path, new)
    }
    fn free_bytes(&self, _: &Path) -> Option<u64> {
        None
    }
    fn drive_kind(&self, folder: &Path) -> DriveKind {
        RealHost.drive_kind(folder)
    }
    fn volume(&self, _: &Path) -> Option<String> {
        None
    }
    fn on_volume(&self, _: &Path) -> Option<String> {
        None
    }
    fn is_drive_root(&self, folder: &Path) -> Tri {
        RealHost.is_drive_root(folder)
    }
    fn is_private(&self, folder: &Path) -> Tri {
        RealHost.is_private(folder)
    }
    fn now(&self) -> u64 {
        RealHost.now()
    }
    fn random(&self) -> u64 {
        RealHost.random()
    }
    fn pause(&self, _: Duration) {}
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const CONFIG: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n\t<key>Misc</key>\n\t<dict>\n\t\t<key>Boot</key>\n\t\t<dict>\n\t\t\t<key>Timeout</key>\n\t\t\t<integer>0</integer>\n\t\t</dict>\n\t</dict>\n</dict>\n</plist>\n";

fn files(root: &Path, table: &str) -> Spot {
    for (path, bytes) in [("OC/config.plist", CONFIG), ("OC/OpenCore.efi", "MZ OpenCore"), ("BOOT/BOOTx64.efi", "MZ"), (table, table)] {
        let file = root.join("EFI").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
    find(&RealHost, root).unwrap()
}

/// The only test here that counts.
#[test]
fn everything_that_writes_says_so_until_it_is_done() {
    let temp = Temp(std::env::temp_dir().join(format!("hackbook-writing-{}", std::process::id())));
    let [stick, drive, copies, other] = ["stick", "drive", "copies", "other"].map(|name| temp.0.join(name));
    for folder in [&copies, &other] {
        fs::create_dir_all(folder).unwrap();
    }
    let (stick, drive) = (files(&stick, "OC/ACPI/SSDT-A.aml"), files(&drive, "OC/ACPI/SSDT-B.aml"));
    assert!(!Writing::is_going_on());

    // Every way to write, first without a mistake.
    let host = Watched::new(0..0);
    let all = Copies::new(&host, &copies);
    all.over(&stick, &drive, Goal::Drive, "Before").unwrap();
    let first = all.list(&drive)[0].id.clone();
    all.restore(&drive, &first).unwrap();
    all.export(&stick, &other).unwrap();
    let mut editor = Editor::open(&RealHost, stick.clone(), Known::default()).unwrap();
    editor.edit(&Edit::Set { path: ["Misc", "Boot", "Timeout"].map(|key| At::Key(key.into())).to_vec(), to: To::Text("9".into()) }, &|| None).unwrap();
    all.save(&editor).unwrap();
    assert!(host.steps() > 20 && !Writing::is_going_on(), "{}", host.steps());

    // One step fails, and then everything is put back, also the settings that were made to fit the drive. Or nothing works
    // any more.
    let config = drive.efi.join("OC/config.plist");
    fs::write(stick.efi.join("OC/config.plist"), CONFIG).unwrap();
    let (mut back, mut broken) = (0, 0);
    for fail in 0..40 {
        for until in [fail + 1, u64::MAX] {
            fs::write(drive.efi.join("OC/OpenCore.efi"), format!("MZ {fail} {until}")).unwrap();
            fs::write(&config, CONFIG).unwrap();
            match Copies::new(&Watched::new(fail..until), &copies).over(&stick, &drive, Goal::Drive, "Before") {
                Err(SaveError::PutBack(_)) => {
                    back += 1;
                    assert_eq!(fs::read_to_string(&config).unwrap(), CONFIG);
                }
                Err(SaveError::Broken(_)) => broken += 1,
                Ok(()) => assert_eq!(fs::read_to_string(&config).unwrap(), CONFIG.replace(">0<", ">20<")),
                _ => {}
            }
            assert!(!Writing::is_going_on(), "step {fail}");
        }
    }
    assert!(back > 0 && broken > 0, "{back} {broken}");

    // Several at once, and a fault in the middle.
    let (one, two) = (Writing::begin(), Writing::begin());
    drop(one);
    assert!(Writing::is_going_on());
    drop(two);
    let fault = std::thread::spawn(|| {
        let _writing = Writing::begin();
        panic!("on purpose");
    });
    assert!(fault.join().is_err() && !Writing::is_going_on());
}
