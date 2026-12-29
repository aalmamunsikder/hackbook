use crate::save::{Copies, Goal, SaveError};
use crate::view::Control;
use crate::*;
use hackbook_build::{DriveKind, Host, Kind as FileKind, RealHost};
use hackbook_config::plist::{write, Value as Base};
use hackbook_smbios::identity::{MacIdentity, RANDOM_LEN};
use hackbook_types::{AcpiPatch, AcpiPlan, GeneratedTable, Tri};
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use std::{fs, io};

struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let name = format!("hackbook-efi-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        Temp(folder)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Fails at one step that writes, and at every one after it if the drive is gone for good.
struct Bad {
    step: AtomicU64,
    fail: u64,
    for_good: bool,
    kind: io::ErrorKind,
    free: Option<u64>,
    /// The name of the stick. "" means that the system does not say.
    stick: Option<&'static str>,
    /// Kept files of another program. Each one arrives right after somebody has looked for it here.
    other: Option<PathBuf>,
    /// What was removed.
    gone: Mutex<Vec<PathBuf>>,
}

impl Bad {
    fn never() -> Bad {
        Bad { step: AtomicU64::new(0), fail: u64::MAX, for_good: false, kind: io::ErrorKind::Other, free: None, stick: None, other: None, gone: Mutex::default() }
    }
    fn at(fail: u64, for_good: bool) -> Bad {
        Bad { fail, for_good, ..Bad::never() }
    }
    fn write(&self) -> io::Result<()> {
        let step = self.step.fetch_add(1, Ordering::Relaxed);
        if step == self.fail || (self.for_good && step > self.fail) { Err(self.kind.into()) } else { Ok(()) }
    }
}

impl Host for Bad {
    fn kind(&self, path: &Path) -> io::Result<Option<FileKind>> {
        RealHost.kind(path)
    }
    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, FileKind)>> {
        RealHost.list(folder)
    }
    fn read(&self, path: &Path, limit: u64) -> io::Result<Vec<u8>> {
        let bytes = RealHost.read(path, limit);
        if let (Err(_), Some(from)) = (&bytes, self.other.as_ref().and_then(|other| Some(other.join(path.file_name()?))).filter(|from| from.exists())) {
            fs::copy(from, path)?;
        }
        bytes
    }
    fn create_folder(&self, path: &Path) -> io::Result<()> {
        self.write()?;
        RealHost.create_folder(path)
    }
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if let Err(error) = self.write() {
            // Half a file, as after a power cut.
            let _ = RealHost.write_new(path, &bytes[..bytes.len() / 2]);
            return Err(error);
        }
        RealHost.write_new(path, bytes)
    }
    fn sync_folder(&self, path: &Path) -> io::Result<()> {
        self.write()?;
        RealHost.sync_folder(path)
    }
    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.write()?;
        RealHost.rename_new(from, to)
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.write()?;
        RealHost.replace(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.write()?;
        self.gone.lock().unwrap().push(path.to_owned());
        RealHost.remove_file(path)
    }
    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        self.write()?;
        RealHost.remove_folder(path)
    }
    fn lock(&self, path: &Path, new: bool) -> io::Result<Box<dyn Any + Send>> {
        RealHost.lock(path, new)
    }
    fn free_bytes(&self, _: &Path) -> Option<u64> {
        self.free.or(Some(u64::MAX))
    }
    fn drive_kind(&self, folder: &Path) -> DriveKind {
        RealHost.drive_kind(folder)
    }
    fn volume(&self, folder: &Path) -> Option<String> {
        match self.stick {
            Some(name) => Some(name.to_owned()).filter(|name| !name.is_empty()),
            None => RealHost.volume(folder),
        }
    }
    fn on_volume(&self, folder: &Path) -> Option<String> {
        // In these tests, each stick is a folder of its own.
        self.stick.map_or_else(|| RealHost.on_volume(folder), |_| Some(format!("/{}", folder.file_name()?.to_str()?)))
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

/// Made up for these tests, for the model iMac20,1.
fn identity() -> MacIdentity {
    MacIdentity::create(&"iMac20,1".parse().unwrap(), &std::array::from_fn(|index| (index * 53 + 7) as u8), &[]).unwrap()
}

fn serial() -> String {
    identity().serial().to_owned()
}

fn info(id: &str, version: &str, program: Option<&str>, libraries: &[&str]) -> Vec<u8> {
    let mut dict = BTreeMap::from([
        ("CFBundleIdentifier".to_owned(), Base::Text(id.into())),
        ("CFBundleVersion".to_owned(), Base::Text(version.into())),
        ("OSBundleLibraries".to_owned(), Base::Dict(libraries.iter().map(|id| ((*id).to_owned(), Base::Text("1.0".into()))).collect())),
    ]);
    if let Some(program) = program {
        dict.insert("CFBundleExecutable".into(), Base::Text(program.into()));
    }
    write(&Base::Dict(dict)).unwrap()
}

/// The files of a made-up driver, from its folder on.
fn kext(name: &str, id: &str, version: &str, libraries: &[&str]) -> Vec<NewFile> {
    let file = |path: &str, bytes: Vec<u8>| NewFile { path: format!("{name}.kext/Contents/{path}"), bytes };
    vec![file("Info.plist", info(id, version, Some(name), libraries)), file(&format!("MacOS/{name}"), format!("{name} {version}").into_bytes())]
}

fn dict(value: &mut Base) -> &mut BTreeMap<String, Base> {
    match value {
        Base::Dict(dict) => dict,
        _ => panic!("no dictionary"),
    }
}

fn set(config: &mut Base, place: &str, value: Base) {
    let (above, key) = place.rsplit_once('/').unwrap_or(("", place));
    let above = above.split('/').filter(|part| !part.is_empty()).fold(config, |value, key| dict(value).entry(key.to_owned()).or_insert_with(|| Base::Dict(BTreeMap::new())));
    dict(above).insert(key.to_owned(), value);
}

fn entry(place: &str, values: &[(&str, Base)]) -> Base {
    let mut entry = edit::base(&below(&way(place), 0)).unwrap().clone();
    for (key, value) in values {
        assert!(dict(&mut entry).insert((*key).to_owned(), value.clone()).is_some());
    }
    entry
}

fn listed(name: &str, on: bool) -> Base {
    entry("Kernel/Add", &[
        ("BundlePath", Base::Text(format!("{name}.kext"))),
        ("ExecutablePath", Base::Text(format!("Contents/MacOS/{name}"))),
        ("PlistPath", Base::Text("Contents/Info.plist".into())),
        ("Enabled", Base::Bool(on)),
    ])
}

fn efi_driver(file: &str) -> Base {
    entry("UEFI/Drivers", &[("Path", Base::Text(file.into())), ("Enabled", Base::Bool(true))])
}

const LILU: &str = "as.vit9696.Lilu";

/// Settings without anything to complain about, with Lilu, WhateverGreen and a table.
fn good_config() -> Base {
    let mut config = edit::template().clone();
    for place in ["ACPI/Add", "ACPI/Delete", "ACPI/Patch", "Booter/MmioWhitelist", "Booter/Patch", "Kernel/Add", "Kernel/Block", "Kernel/Force", "Kernel/Patch", "Misc/Entries", "Misc/Tools", "UEFI/Drivers", "UEFI/ReservedMemory"] {
        set(&mut config, place, Base::Array(Vec::new()));
    }
    set(&mut config, "ACPI/Add", Base::Array(vec![entry("ACPI/Add", &[("Path", Base::Text("SSDT-EC.aml".into())), ("Enabled", Base::Bool(true))])]));
    set(&mut config, "Kernel/Add", Base::Array(vec![listed("Lilu", true), listed("WhateverGreen", true)]));
    set(&mut config, "UEFI/Drivers", Base::Array(vec![efi_driver("OpenRuntime.efi"), efi_driver("OpenHfsPlus.efi")]));
    set(&mut config, "Misc/Debug/Target", Base::Integer(67));
    set(&mut config, "PlatformInfo/Generic/SystemProductName", Base::Text("iMac20,1".into()));
    set(&mut config, "PlatformInfo/Generic/SystemSerialNumber", Base::Text(serial()));
    set(&mut config, "PlatformInfo/Generic/MLB", Base::Text(identity().board_serial().into()));
    set(&mut config, "PlatformInfo/Generic/SystemUUID", Base::Text(identity().uuid().into()));
    set(&mut config, &format!("NVRAM/Add/{APPLE_NVRAM}/boot-args"), Base::Text("-v alcid=11 foo=2".into()));
    set(&mut config, &format!("NVRAM/Delete/{APPLE_NVRAM}"), Base::Array(vec![Base::Text("boot-args".into())]));
    config
}

/// A start program that looks for this file.
fn start_of(name: &str) -> Vec<u8> {
    [b"MZ".to_vec(), name.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat()
}

fn put(root: &Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, bytes).unwrap();
}

struct World {
    temp: Temp,
}

impl World {
    fn with(config: &[u8]) -> World {
        let temp = Temp::new();
        let root = temp.0.join("stick");
        put(&root, "EFI/OC/config.plist", config);
        put(&root, "EFI/OC/OpenCore.efi", b"MZ OpenCore");
        put(&root, "EFI/BOOT/BOOTx64.efi", &start_of(OPENCORE_FILE));
        put(&root, "EFI/BOOT/other.txt", b"not ours");
        put(&root, "EFI/Microsoft/Boot/bootmgfw.efi", b"MZ Windows");
        put(&root, "EFI/OC/ACPI/SSDT-EC.aml", &[b"SSDT".as_slice(), &[7; 60]].concat());
        put(&root, "EFI/OC/Drivers/OpenRuntime.efi", b"MZ runtime");
        put(&root, "EFI/OC/Drivers/OpenHfsPlus.efi", b"MZ hfs");
        for file in kext("Lilu", LILU, "1.6.0", &["com.apple.kpi.bsd"]).into_iter().chain(kext("WhateverGreen", "as.vit9696.WhateverGreen", "1.6.0", &[LILU])) {
            put(&root, &format!("EFI/OC/Kexts/{}", file.path), &file.bytes);
        }
        World { temp }
    }

    fn new(config: &Base) -> World {
        World::with(&write(config).unwrap())
    }

    fn root(&self) -> PathBuf {
        self.temp.0.join("stick")
    }

    fn copies(&self) -> PathBuf {
        let folder = self.temp.0.join("copies");
        let _ = fs::create_dir(&folder);
        folder
    }

    fn known(&self) -> Known {
        let driver = KnownDriver { list: List::Kexts, file: "Lilu.kext".into(), name: "Lilu".into(), version: "1.7.3".into(), note: String::new(), component: "Lilu".into(), min: String::new(), max: String::new() };
        let main = |bytes: &[u8], logs| KnownOpenCore { hash: place::file_hash(OPENCORE_FILE, bytes), version: "1.0.8".into(), logs };
        Known { opencore: vec![main(b"MZ OpenCore", true), main(b"MZ without logs", false)], drivers: vec![driver], no_rdrand: false }
    }

    fn open(&self) -> Editor {
        Editor::open(&RealHost, find(&RealHost, &self.root()).unwrap(), self.known()).unwrap()
    }

    /// Every file with its content.
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        fn walk(root: &Path, folder: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
            let name = |path: &Path| path.strip_prefix(root).unwrap().iter().map(|part| part.to_str().unwrap()).collect::<Vec<_>>().join("/");
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    // Folders count too: an empty one must not stay behind.
                    found.insert(format!("{}/", name(&path)), Vec::new());
                    walk(root, &path, found);
                } else {
                    found.insert(name(&path), fs::read(&path).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(&self.root(), &self.root(), &mut found);
        found
    }
}

fn good() -> World {
    World::new(&good_config())
}

fn at(place: &str) -> Vec<At> {
    if place.is_empty() {
        return Vec::new();
    }
    place.split('/').map(|part| part.parse().map_or_else(|_| At::Key(part.into()), At::Index)).collect()
}

fn word(editor: &Editor, place: &str) -> Option<String> {
    text(editor.get(&steps(&at(place)))?)
}

fn random() -> Option<[u8; RANDOM_LEN]> {
    Some(std::array::from_fn(|index| (index * 37 + 11) as u8))
}

fn change(editor: &mut Editor, edit: Edit) {
    editor.edit(&edit, &random).unwrap();
}

fn to(editor: &mut Editor, place: &str, text: &str) -> Result<(), EditError> {
    editor.edit(&Edit::Set { path: at(place), to: To::Text(text.into()) }, &random)
}

fn on(editor: &mut Editor, place: &str, on: bool) {
    change(editor, Edit::Set { path: at(place), to: To::On(on) });
}

fn ids(editor: &Editor) -> Vec<String> {
    editor.findings().into_iter().map(|finding| finding.id).collect()
}

fn row(page: &Page, title: &str) -> Row {
    page.groups.iter().flat_map(|group| &group.rows).find(|row| row.title == title).unwrap_or_else(|| panic!("no row {title}")).clone()
}

#[test]
fn every_setting_has_words() {
    fn walk(base: &Base, place: &str, missing: &mut Vec<String>) {
        let below = |key: &str| if place.is_empty() { key.to_owned() } else { format!("{place}/{key}") };
        if !place.is_empty() && !place.ends_with('*') && words::of(place).is_none() {
            missing.push(place.to_owned());
        }
        match base {
            Base::Dict(dict) if !["DeviceProperties/Add", "DeviceProperties/Delete", "NVRAM/Add", "NVRAM/Delete", "NVRAM/LegacySchema"].contains(&place) => {
                dict.iter().for_each(|(key, value)| walk(value, &below(key), missing));
            }
            Base::Array(items) => items.first().into_iter().for_each(|item| walk(item, &below("*"), missing)),
            _ => {}
        }
    }
    let mut missing = Vec::new();
    walk(edit::template(), "", &mut missing);
    assert_eq!(missing, Vec::<String>::new());
}

#[test]
fn the_words_belong_to_real_settings_and_are_plain() {
    let extra = ["PlatformInfo/DataHub", "PlatformInfo/Memory", "PlatformInfo/PlatformNVRAM", "PlatformInfo/SMBIOS"];
    let path = |place: &str| -> Vec<Step> { place.split('/').map(|part| if part == "*" { Step::Index(0) } else { Step::from(part) }).collect() };
    let places: Vec<&str> = words::WORDS.iter().map(|(place, ..)| *place).chain(words::CHOICES.iter().map(|(place, _)| *place)).chain(words::BITS.iter().map(|(place, _)| *place)).collect();
    for place in places {
        assert!(extra.contains(&place) || edit::base(&path(place)).is_some(), "{place}");
    }
    let three = [words::WORDS, words::NVRAM, words::DEVICE, words::OPTIONS];
    let mut seen = std::collections::BTreeSet::new();
    for (list, (name, title, text)) in three.iter().enumerate().flat_map(|(at, list)| list.iter().map(move |words| (at, words))) {
        assert!(seen.insert((list, name)), "{name} twice");
        assert!(!title.is_empty() && !title.ends_with('.') && title.chars().count() < 60, "{name}: {title}");
        assert!(text.ends_with('.') && !text.contains("...") && !text.contains('\u{2014}') && !title.contains('\u{2014}'), "{name}: {text}");
    }
    for (name, text) in words::DRIVERS.iter().chain(words::TABLES) {
        assert!(text.ends_with('.') && !text.contains('\u{2014}'), "{name}: {text}");
    }
    // Every standard word is one of the choices.
    for (place, choices) in words::CHOICES {
        let Some(Base::Text(word)) = edit::base(&path(place)) else { panic!("{place}") };
        assert!(choices.contains(&word.as_str()), "{place}: {word}");
    }
}

#[test]
fn finds_the_files_from_every_likely_folder() {
    let world = good();
    let efi = world.root().join("EFI");
    for picked in [world.root(), efi.clone(), efi.join("OC"), world.temp.0.clone()] {
        assert_eq!(find(&RealHost, &picked).unwrap().efi, efi, "{picked:?}");
    }
    let spot = find(&RealHost, &efi).unwrap();
    assert!(spot.files.contains("BOOT/BOOTx64.efi") && !spot.files.iter().any(|file| file.contains("other.txt") || file.contains("Microsoft")));
    assert_eq!(find(&RealHost, &efi.join("Microsoft")), Err(OpenError::NotFound));
    assert_eq!(find(&RealHost, &world.temp.0.join("nothing")), Err(OpenError::Disk(io::ErrorKind::NotFound)));

    let second = world.temp.0.join("second/EFI/OC");
    fs::create_dir_all(&second).unwrap();
    fs::write(second.join("config.plist"), "").unwrap();
    assert_eq!(find(&RealHost, &world.temp.0), Err(OpenError::Several));
    fs::remove_file(second.join("config.plist")).unwrap();
    assert_eq!(find(&RealHost, &world.temp.0.join("second")), Err(OpenError::NoConfig));
    fs::rename(&second, world.temp.0.join("second/EFI/CLOVER")).unwrap();
    assert_eq!(find(&RealHost, &world.temp.0.join("second")), Err(OpenError::Clover));
}

#[test]
fn large_and_small_letters_are_the_same() {
    let world = good();
    let efi = world.root().join("EFI");
    fs::rename(efi.join("OC/Kexts"), efi.join("OC/kexts")).unwrap();
    fs::rename(efi.join("OC/config.plist"), efi.join("OC/Config.plist")).unwrap();
    fs::rename(efi.join("OC"), efi.join("oc")).unwrap();
    let mut editor = world.open();
    assert_eq!(ids(&editor), Vec::<String>::new());
    on(&mut editor, "Misc/Boot/ShowPicker", false);
    editor.add(List::Kexts, kext("NVMeFix", "as.vit9696.NVMeFix", "1", &[LILU]), None).unwrap();
    Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
    assert!(efi.join("oc/kexts/NVMeFix.kext/Contents/Info.plist").is_file());
    // Windows finds a folder by any spelling, so look at the names themselves.
    assert!(fs::read_dir(&efi).unwrap().all(|entry| entry.unwrap().file_name() != "OC"));
}

#[test]
fn good_files_have_no_findings_and_looking_changes_nothing() {
    let world = good();
    let before = world.files();
    let editor = world.open();
    assert_eq!(ids(&editor), Vec::<String>::new());
    let status = editor.status();
    assert_eq!((status.changes, status.can_undo, status.model.as_deref(), status.version.as_deref(), status.drivers), (0, false, Some("iMac20,1"), Some("1.0.8"), 2));
    for section in [Section::Options, Section::Drivers, Section::Tables, Section::Devices, Section::Mac, Section::Menu, Section::All] {
        assert!(!editor.section(section, false).groups.is_empty());
    }
    editor.search("usb");
    assert_eq!(world.files(), before);
    assert!(!format!("{editor:?}{:?}", editor.section(Section::Mac, true)).contains(&serial()));
}

#[test]
fn a_change_touches_only_its_own_bytes() {
    let mut config = good_config();
    set(&mut config, "Misc/Boot/FromTheFuture", Base::Text("keep me".into()));
    let text = String::from_utf8(write(&config).unwrap()).unwrap().replace("<key>Booter</key>", "<!-- my note -->\n\t<key>Booter</key>");
    let world = World::with(text.as_bytes());
    let mut editor = world.open();
    to(&mut editor, "Misc/Boot/Timeout", "12").unwrap();
    let new = String::from_utf8(editor.config().to_vec()).unwrap();
    let different: Vec<_> = text.lines().zip(new.lines()).filter(|(a, b)| a != b).collect();
    assert_eq!((different.len(), text.lines().count()), (1, new.lines().count()));
    assert!(different[0].1.contains("<integer>12</integer>"));
    assert_eq!(ids(&editor), ["keys:unknown"]);
    // Back is really back.
    assert!(editor.undo() && !editor.undo());
    assert_eq!(editor.config(), text.as_bytes());
    assert!(editor.redo() && !editor.redo());
    assert_eq!(editor.config(), new.as_bytes());
}

#[test]
fn values_are_read_as_people_write_them() {
    let mut editor = good().open();
    to(&mut editor, "Misc/Security/ScanPolicy", "0x10F03").unwrap();
    assert_eq!(editor.at("Misc/Security/ScanPolicy").unwrap().value(), Value::Integer(0x10F03));
    to(&mut editor, "Misc/Debug/DisplayLevel", " 2147483650 ").unwrap();
    to(&mut editor, "Kernel/Emulate/Cpuid1Data", "55 06 0a00").unwrap();
    assert_eq!(editor.at("Kernel/Emulate/Cpuid1Data").unwrap().value(), Value::Data(vec![0x55, 6, 10, 0]));
    to(&mut editor, "UEFI/Output/Resolution", "Max & <more>").unwrap();
    assert_eq!(editor.text("UEFI/Output/Resolution").as_deref(), Some("Max & <more>"));
    let before = editor.config().to_vec();
    assert_eq!(to(&mut editor, "Misc/Boot/Timeout", "five"), Err(EditError::NotNumber));
    assert_eq!(to(&mut editor, "Misc/Boot/Timeout", ""), Err(EditError::NotNumber));
    assert_eq!(to(&mut editor, "Kernel/Emulate/Cpuid1Data", "5"), Err(EditError::NotBytes));
    assert_eq!(to(&mut editor, "Kernel/Emulate/Cpuid1Data", "xy"), Err(EditError::NotBytes));
    assert_eq!(to(&mut editor, "UEFI/Output/Resolution", "a\nb"), Err(EditError::NotText));
    assert_eq!(to(&mut editor, "UEFI/Output/Nothing", "a"), Err(EditError::NotThere));
    assert_eq!(to(&mut editor, "Misc/Boot/ShowPicker", "yes"), Err(EditError::Other));
    assert_eq!(editor.config(), before);
}

#[test]
fn unknown_bits_stay() {
    let mut editor = good().open();
    to(&mut editor, "Misc/Security/ScanPolicy", "0x40000101").unwrap();
    change(&mut editor, Edit::Bit { path: at("Misc/Security/ScanPolicy"), bit: 0x100, on: false });
    change(&mut editor, Edit::Bit { path: at("Misc/Security/ScanPolicy"), bit: 0x200, on: true });
    assert_eq!(editor.changes()[0].before, "0, looks everywhere");
    let Control::Bits { bits, rest, .. } = editor.row(&way("Misc/Security/ScanPolicy"), false).control else { panic!() };
    assert_eq!(rest.as_deref(), Some("0x40000000"));
    assert_eq!(bits.iter().filter(|bit| bit.on).map(|bit| bit.bit).collect::<Vec<_>>(), [1, 0x200]);
}

/// The number is at the device, in the start options, or nowhere yet.
#[test]
fn the_sound_gets_another_number_where_it_has_one() {
    const DEVICE: &str = "PciRoot(0x0)/Pci(0x1f,0x3)";
    let line = |editor: &Editor| editor.get(&edit::boot_args()).and_then(text).unwrap();
    let layout = |editor: &Editor| editor.get(&[Step::from("DeviceProperties"), Step::from("Add"), Step::from(DEVICE), Step::from("layout-id")]).map(Entry::value);
    let mut config = good_config();
    set(&mut config, "DeviceProperties/Add", Base::Dict([(DEVICE.to_owned(), Base::Dict([("layout-id".to_owned(), Base::Data(vec![11, 0, 0, 0].into()))].into()))].into()));
    set(&mut config, &format!("NVRAM/Add/{APPLE_NVRAM}/boot-args"), Base::Text("-v".into()));
    let mut editor = World::new(&config).open();
    let before = line(&editor);
    change(&mut editor, Edit::Sound { number: 0x1234 });
    assert_eq!((layout(&editor), line(&editor)), (Some(Value::Data(vec![0x34, 0x12, 0, 0])), before));
    // An option from before does not win over it.
    change(&mut editor, Edit::Option { word: "alcid=".into(), value: Some("7".into()) });
    change(&mut editor, Edit::Sound { number: 12 });
    assert!(layout(&editor) == Some(Value::Data(vec![12, 0, 0, 0])) && line(&editor).ends_with("alcid=12") && line(&editor).matches("alcid").count() == 1);

    let mut only_option = good().open();
    change(&mut only_option, Edit::Sound { number: 13 });
    assert_eq!(line(&only_option), "-v foo=2 alcid=13");
    // Nothing in these files is about sound.
    dict(dict(dict(&mut config).get_mut("DeviceProperties").unwrap()).get_mut("Add").unwrap()).clear();
    assert_eq!(World::new(&config).open().edit(&Edit::Sound { number: 12 }, &random), Err(EditError::NotThere));
}

/// The place of a screen socket has a number in its name, and all of them have the same words.
#[test]
fn every_screen_socket_has_its_words() {
    const DEVICE: &str = "PciRoot(0x0)/Pci(0x2,0x0)";
    let keys = ["framebuffer-con0-type", "framebuffer-con5-enable", "framebuffer-con6-type"];
    let mut config = good_config();
    let values = keys.map(|key| (key.to_owned(), Base::Data(vec![0, 8, 0, 0].into())));
    set(&mut config, "DeviceProperties/Add", Base::Dict([(DEVICE.to_owned(), Base::Dict(values.into()))].into()));
    let editor = World::new(&config).open();
    let title = |key: &str| editor.row(&[Step::from("DeviceProperties"), Step::from("Add"), Step::from(DEVICE), Step::from(key)], false).title;
    assert_eq!(keys.map(title), ["Kind of screen socket", "Use the changes for this screen socket", "framebuffer-con6-type"]);
}

#[test]
fn start_options_keep_the_others() {
    let mut editor = good().open();
    let line = |editor: &Editor| editor.get(&edit::boot_args()).and_then(text).unwrap();
    let option = |editor: &mut Editor, word: &str, value: Option<&str>| editor.edit(&Edit::Option { word: word.into(), value: value.map(str::to_owned) }, &random);
    option(&mut editor, "alcid=", Some("7")).unwrap();
    option(&mut editor, "keepsyms=1", Some("")).unwrap();
    option(&mut editor, "-v", None).unwrap();
    assert_eq!(line(&editor), "alcid=7 foo=2 keepsyms=1");
    option(&mut editor, "alcid=", Some("")).unwrap();
    option(&mut editor, "foo=2", None).unwrap();
    assert_eq!(line(&editor), "keepsyms=1");
    assert_eq!(option(&mut editor, "-a b", Some("")), Err(EditError::NotText));
    let page = editor.section(Section::Options, false);
    assert_eq!(row(&page, "Names in crash texts").control, Control::Switch { on: true });
    // An option from before can be switched on again.
    assert_eq!(row(&page, "foo=2").control, Control::Switch { on: false });

    // Files without start options get a place for them.
    let mut config = good_config();
    dict(&mut config).insert("NVRAM".into(), Base::Dict(BTreeMap::new()));
    let mut editor = World::new(&config).open();
    option(&mut editor, "-v", Some("")).unwrap();
    assert_eq!(line(&editor), "-v");
}

#[test]
fn drivers_come_with_files_and_in_the_right_order() {
    let world = good();
    let mut editor = world.open();
    // WhateverGreen first is wrong.
    change(&mut editor, Edit::Move { path: at("Kernel/Add/1"), to: 0 });
    assert_eq!(ids(&editor), ["order"]);
    change(&mut editor, Edit::Fix { id: "order".into() });
    assert_eq!(edit::entries(&editor.now.doc, List::Kexts), ["Lilu.kext", "WhateverGreen.kext"]);

    let mut files = kext("VoodooPS2", "org.voodoo.PS2", "2.3", &[]);
    files.push(NewFile { path: "VoodooPS2.kext/Contents/PlugIns/VoodooInput.kext/Contents/Info.plist".into(), bytes: info("me.kishorprins.VoodooInput", "1", Some("VoodooInput"), &[]) });
    files.push(NewFile { path: "VoodooPS2.kext/Contents/PlugIns/VoodooInput.kext/Contents/MacOS/VoodooInput".into(), bytes: b"input".to_vec() });
    editor.add(List::Kexts, files, None).unwrap();
    let inner = "VoodooPS2.kext/Contents/PlugIns/VoodooInput.kext";
    assert_eq!(edit::entries(&editor.now.doc, List::Kexts), ["Lilu.kext", "WhateverGreen.kext", "VoodooPS2.kext", inner]);
    assert_eq!(ids(&editor), Vec::<String>::new());
    let page = editor.section(Section::Drivers, false);
    assert!(row(&page, "VoodooInput").inner && !row(&page, "VoodooPS2").inner && row(&page, "VoodooPS2").changed);
    assert_eq!(row(&page, "Lilu").update.as_deref(), Some("1.7.3"));

    // The driver takes its plug-ins along, and undo brings the files back.
    change(&mut editor, Edit::Remove { path: at("Kernel/Add/2") });
    assert_eq!(edit::entries(&editor.now.doc, List::Kexts), ["Lilu.kext", "WhateverGreen.kext"]);
    assert!(!editor.has_folder("OC/Kexts/VoodooPS2.kext") && editor.changes().is_empty());
    editor.undo();
    assert!(editor.has_folder("OC/Kexts/VoodooPS2.kext"));

    // Without Lilu, WhateverGreen can't work.
    change(&mut editor, Edit::Remove { path: at("Kernel/Add/0") });
    assert_eq!(ids(&editor), ["needs:as.vit9696.Lilu"]);
}

#[test]
fn a_newer_driver_replaces_all_files_and_keeps_the_entry() {
    let world = good();
    put(&world.root(), "EFI/OC/Kexts/Lilu.kext/Contents/Resources/old.txt", b"old");
    let mut editor = world.open();
    to(&mut editor, "Kernel/Add/0/MinKernel", "18.0.0").unwrap();
    let driver = world.known().drivers[0].clone();
    editor.add_known(&driver, kext("Lilu", LILU, "1.7.3", &[])).unwrap();
    assert_eq!(word(&editor, "Kernel/Add/0/MinKernel").as_deref(), Some("18.0.0"));
    assert_eq!(editor.items("Kernel/Add").len(), 2);
    assert!(row(&editor.section(Section::Drivers, false), "Lilu").update.is_none());
    let lines = editor.changes();
    assert!(lines.iter().any(|line| line.title == "Lilu" && line.before == "Version 1.6.0" && line.after == "Version 1.7.3"), "{lines:?}");
    Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
    let files = world.files();
    assert_eq!(files["EFI/OC/Kexts/Lilu.kext/Contents/MacOS/Lilu"], b"Lilu 1.7.3");
    assert!(!files.keys().any(|file| file.contains("Resources") || file.contains("hackbook")));
}

#[test]
fn wrong_files_are_refused() {
    let mut editor = good().open();
    let file = |path: &str, bytes: &[u8]| vec![NewFile { path: path.into(), bytes: bytes.to_vec() }];
    let evil = |path: &str| [kext("A", "a.A", "1", &[]), file(path, b"x")].concat();
    for (list, files) in [
        (List::Kexts, Vec::new()),
        (List::Kexts, file("A.kext/readme.txt", b"x")),
        (List::Kexts, evil("A.kext/../../config.plist")),
        (List::Kexts, evil("B.kext/file")),
        (List::Kexts, evil("A.kext//file")),
        (List::Tables, file("a.aml", b"SSDT")),
        (List::Tables, file("a.dsl", &[b'S'; 99])),
        (List::Drivers, file("a.efi", b"ELF")),
        (List::Tools, file("sub/a.efi", b"MZ")),
    ] {
        assert_eq!(editor.add(list, files, None), Err(EditError::WrongFile));
    }
    editor.add(List::Tools, file("OpenShell.efi", b"MZ"), None).unwrap();
    editor.add(List::Tables, file("SSDT-PLUG.aml", &[b"SSDT".as_slice(), &[1; 40]].concat()), None).unwrap();
    editor.add(List::Drivers, file("OpenCanopy.efi", b"MZ"), None).unwrap();
    assert_eq!(ids(&editor), Vec::<String>::new());
    assert_eq!(word(&editor, "Misc/Tools/0/Name").as_deref(), Some("OpenShell"));
}

/// A map with one port, as USBToolBox (no model) or Hackbook makes it.
fn port_map(class: &str, model: Option<&str>, new: bool) -> Vec<u8> {
    let data = || Base::Data(vec![3, 0, 0, 0].into());
    let mut port = BTreeMap::from([("UsbConnector".to_owned(), Base::Integer(3)), ("port".to_owned(), data())]);
    if new {
        port.extend([("usb-port-type".to_owned(), Base::Integer(3)), ("usb-port-number".to_owned(), data())]);
    }
    let one = |key: &str, value: Base| Base::Dict(BTreeMap::from([(key.to_owned(), value)]));
    let mut controller = BTreeMap::from([
        ("IOClass".to_owned(), Base::Text(class.into())),
        ("IOProviderMergeProperties".to_owned(), one("ports", one("HS03", Base::Dict(port)))),
    ]);
    if let Some(model) = model {
        controller.insert("model".into(), Base::Text(model.into()));
    }
    write(&Base::Dict(BTreeMap::from([
        ("CFBundleIdentifier".to_owned(), Base::Text("org.example.map".into())),
        ("CFBundleVersion".to_owned(), Base::Text("1.0".into())),
        ("IOKitPersonalities".to_owned(), one("XHC", Base::Dict(controller))),
    ]))).unwrap()
}

fn with_map(config: &mut Base, root: &Path, map: &[u8]) {
    put(root, "EFI/OC/Kexts/PortMap.kext/Contents/Info.plist", map);
    let mut entry = listed("PortMap", true);
    dict(&mut entry).insert("ExecutablePath".into(), Base::Text(String::new()));
    set(config, "Kernel/Add", Base::Array(vec![listed("Lilu", true), listed("WhateverGreen", true), entry]));
}

/// Another Mac model in the settings must not switch the map off.
#[test]
fn the_usb_map_follows_the_mac_model() {
    const FILE: &str = "EFI/OC/Kexts/PortMap.kext/Contents/Info.plist";
    const MODEL: &str = "PlatformInfo/Generic/SystemProductName";
    let mut config = good_config();
    let world = good();
    with_map(&mut config, &world.root(), &port_map("AppleUSBHostMergeProperties", Some("iMac20,1"), true));
    put(&world.root(), "EFI/OC/config.plist", &write(&config).unwrap());
    let before = fs::read(world.root().join(FILE)).unwrap();
    let mut editor = world.open();
    let in_map = |editor: &Editor| editor.now.files.iter().find(|(file, _)| file.ends_with("PortMap.kext/Contents/Info.plist")).and_then(|(_, bytes)| bytes.clone()).map(|bytes| String::from_utf8(bytes.to_vec()).unwrap());
    assert_eq!((ids(&editor), in_map(&editor)), (vec![], None));
    to(&mut editor, MODEL, "iMac19,1").unwrap();
    assert!(!ids(&editor).iter().any(|id| id.starts_with("usb")));
    assert!(in_map(&editor).unwrap().contains("<string>iMac19,1</string>"));
    editor.undo();
    assert_eq!(in_map(&editor), None);
    editor.redo();
    // Typed back by hand: the file on the drive is right again, so it is not written.
    to(&mut editor, MODEL, "iMac20,1").unwrap();
    assert_eq!((in_map(&editor), editor.changes().len()), (None, 0));

    to(&mut editor, MODEL, "MacPro7,1").unwrap();
    Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
    let after = fs::read_to_string(world.root().join(FILE)).unwrap();
    assert_eq!(after, String::from_utf8(before).unwrap().replace("iMac20,1", "MacPro7,1"));
}

#[test]
fn every_problem_is_found_and_its_repair_works() {
    type Break = fn(&mut Base, &Path);
    let cases: [(&str, Break); 21] = [
        ("missing:Kexts", |_, root| fs::remove_dir_all(root.join("EFI/OC/Kexts/WhateverGreen.kext")).unwrap()),
        ("missing:ACPI", |_, root| fs::remove_file(root.join("EFI/OC/ACPI/SSDT-EC.aml")).unwrap()),
        ("extra:Drivers", |_, root| put(root, "EFI/OC/Drivers/OpenCanopy.efi", b"MZ")),
        ("extra:Kexts", |_, root| kext("NVMeFix", "as.vit9696.NVMeFix", "1", &[LILU]).iter().for_each(|file| put(root, &format!("EFI/OC/Kexts/{}", file.path), &file.bytes))),
        ("double", |config, _| set(config, "Kernel/Add", Base::Array(vec![listed("Lilu", true), listed("WhateverGreen", true), listed("Lilu", true)]))),
        ("order", |config, _| set(config, "Kernel/Add", Base::Array(vec![listed("WhateverGreen", true), listed("Lilu", true)]))),
        ("smc", |config, root| {
            for (name, id) in [("VirtualSMC", "as.vit9696.VirtualSMC"), ("FakeSMC", "org.netkas.FakeSMC")] {
                kext(name, id, "1", &[]).iter().for_each(|file| put(root, &format!("EFI/OC/Kexts/{}", file.path), &file.bytes));
            }
            set(config, "Kernel/Add", Base::Array(["Lilu", "WhateverGreen", "VirtualSMC", "FakeSMC"].map(|name| listed(name, true)).to_vec()));
        }),
        ("bluetooth", |config, root| {
            for (name, id) in [("IntelBTPatcher", "com.zxystd.IntelBTPatcher"), ("RealtekBTPatcher", "com.realtek.RealtekBTPatcher")] {
                kext(name, id, "1", &[LILU]).iter().for_each(|file| put(root, &format!("EFI/OC/Kexts/{}", file.path), &file.bytes));
            }
            set(config, "Kernel/Add", Base::Array(["Lilu", "WhateverGreen", "IntelBTPatcher", "RealtekBTPatcher"].map(|name| listed(name, true)).to_vec()));
        }),
        ("graphics", |config, root| {
            kext("NootedRed", "org.ChefKiss.NootedRed", "1", &[LILU]).iter().for_each(|file| put(root, &format!("EFI/OC/Kexts/{}", file.path), &file.bytes));
            set(config, "Kernel/Add", Base::Array(["Lilu", "WhateverGreen", "NootedRed"].map(|name| listed(name, true)).to_vec()));
        }),
        // The one for the graphics has to come first, although nothing in the files says so.
        ("sound", |config, root| {
            for (name, id) in [("NootedRed", "org.ChefKiss.NootedRed"), ("AppleALC", "as.vit9696.AppleALC")] {
                kext(name, id, "1", &[LILU]).iter().for_each(|file| put(root, &format!("EFI/OC/Kexts/{}", file.path), &file.bytes));
            }
            let mut list = ["Lilu", "AppleALC", "NootedRed"].map(|name| listed(name, true)).to_vec();
            list.push(listed("WhateverGreen", false));
            set(config, "Kernel/Add", Base::Array(list));
        }),
        ("blank", |config, _| {
            let mut lilu = listed("Lilu", true);
            ["ExecutablePath", "PlistPath"].iter().for_each(|key| set(&mut lilu, key, Base::Text(String::new())));
            set(config, "Kernel/Add", Base::Array(vec![lilu, listed("WhateverGreen", true)]));
        }),
        ("keys:missing", |config, _| {
            dict(dict(config).get_mut("Misc").unwrap()).remove("Serial");
            dict(dict(dict(config).get_mut("Kernel").unwrap()).get_mut("Quirks").unwrap()).remove("PanicNoKextDump");
        }),
        ("keys:type", |config, _| {
            set(config, "Misc/Boot/Timeout", Base::Text("5".into()));
            set(config, "Kernel/Block", Base::Bool(true));
            // As older versions of OpenCore had them.
            set(config, "UEFI/Drivers", Base::Array(vec![Base::Text("OpenRuntime.efi".into()), Base::Text("OpenHfsPlus.efi".into()), Base::Text("#Old.efi".into())]));
        }),
        ("keys:unknown", |config, _| {
            set(config, "Kernel/Quirks/OldOne", Base::Bool(true));
            set(config, "Old", Base::Bool(true));
        }),
        ("vault", |config, _| set(config, "Misc/Security/Vault", Base::Text("Secure".into()))),
        ("scan", |config, _| set(config, "Misc/Security/ScanPolicy", Base::Integer(17_760_515))),
        ("serial", |config, _| set(config, "PlatformInfo/Generic/SystemSerialNumber", Base::Text("W00000000001".into()))),
        ("bootargs", |config, _| set(config, "NVRAM/Delete", Base::Dict(BTreeMap::new()))),
        ("reports", |config, _| ["Misc/Debug/ApplePanic", SHORT_CRASH].iter().for_each(|place| set(config, place, Base::Bool(true)))),
        ("usb:old", |config, root| with_map(config, root, &port_map("USBToolBox", None, false))),
        ("usb:model", |config, root| with_map(config, root, &port_map("AppleUSBHostMergeProperties", Some("iMac19,1"), true))),
    ];
    for (id, damage) in cases {
        let mut config = good_config();
        let world = good();
        damage(&mut config, &world.root());
        put(&world.root(), "EFI/OC/config.plist", &write(&config).unwrap());
        let mut editor = world.open();
        let found = editor.findings();
        assert_eq!(found.iter().map(|finding| finding.id.as_str()).collect::<Vec<_>>(), [id]);
        let finding = &found[0];
        assert!(finding.fix.is_some() && finding.text.ends_with('.') && !finding.title.ends_with('.') && !format!("{finding:?}").contains('\u{2014}'));
        // The place can be opened.
        editor.page(&finding.open, false);
        change(&mut editor, Edit::Fix { id: id.into() });
        assert_eq!(ids(&editor), Vec::<String>::new(), "{id}");
        assert!(!editor.changes().is_empty(), "{id}");
    }
}

#[test]
fn problems_without_a_button_are_found_too() {
    let mut config = good_config();
    set(&mut config, "UEFI/Drivers", Base::Array(Vec::new()));
    set(&mut config, "Booter/Quirks/RebuildAppleMemoryMap", Base::Bool(true));
    set(&mut config, "PlatformInfo/Generic/SystemProductName", Base::Text(String::new()));
    let mut found = ids(&World::new(&config).open());
    found.sort();
    assert_eq!(found, ["extra:Drivers", "hfs", "model", "runtime"]);

    // Hackbook can download only what is in its list, and only if it is not there.
    let world = good();
    fs::remove_dir_all(world.root().join("EFI/OC/Kexts/Lilu.kext")).unwrap();
    let editor = world.open();
    let get = |id: &str| editor.findings().into_iter().find(|finding| finding.id == id).map(|finding| finding.get);
    assert_eq!(get("missing:Kexts").as_deref(), Some(["Lilu.kext".to_owned()].as_slice()));
    let mut editor = world.open();
    editor.add_known(&world.known().drivers[0], kext("Lilu", LILU, "1.7.3", &[])).unwrap();
    assert_eq!(ids(&editor), Vec::<String>::new());

    // Without its setting, OpenCore waits for a seal and hides drives.
    let mut config_without = good_config();
    dict(dict(&mut config_without).get_mut("Misc").unwrap()).remove("Security");
    let mut editor = World::new(&config_without).open();
    let findings = editor.findings();
    assert_eq!(findings.iter().map(|finding| finding.id.as_str()).collect::<Vec<_>>(), ["vault", "keys:missing", "scan"]);
    assert!(findings[0].level == Level::Stop && findings[0].text.contains("missing"));
    assert!(findings[2].level == Level::Problem && findings[2].text.contains("USB drives and Apple's older format"));
    change(&mut editor, Edit::Fix { id: "vault".into() });
    change(&mut editor, Edit::Fix { id: "keys:missing".into() });
    assert_eq!(ids(&editor), Vec::<String>::new());

    // Another OpenCore: the settings are not judged.
    let world = good();
    put(&world.root(), "EFI/OC/OpenCore.efi", b"MZ another");
    set(&mut config, "Old", Base::Bool(true));
    assert_eq!(ids(&world.open()), ["version"]);
    assert_eq!(world.open().status().version, None);
}

#[test]
fn sealed_and_strange_files_can_only_be_looked_at() {
    let refused = |world: &World| {
        let mut editor = world.open();
        assert!(editor.status().read_only.is_some());
        assert_eq!(editor.edit(&Edit::NewNumbers, &random), Err(EditError::ReadOnly));
        assert_eq!(editor.add(List::Drivers, vec![NewFile { path: "a.efi".into(), bytes: b"MZ".to_vec() }], None), Err(EditError::ReadOnly));
    };
    let world = good();
    put(&world.root(), "EFI/OC/vault.plist", b"x");
    refused(&world);
    let text = String::from_utf8(write(&good_config()).unwrap()).unwrap();
    refused(&World::with(text.replacen("<key>Kernel</key>", "<key>Misc</key>", 1).as_bytes()));
    #[cfg(unix)]
    {
        let world = good();
        std::os::unix::fs::symlink("/etc", world.root().join("EFI/OC/Resources")).unwrap();
        refused(&world);
    }
    assert!(matches!(Editor::open(&RealHost, find(&RealHost, &World::with(b"nonsense").root()).unwrap(), Known::default()), Err(OpenError::Damaged(_))));
    assert!(matches!(Editor::open(&RealHost, find(&RealHost, &World::with(b"<plist><array/></plist>").root()).unwrap(), Known::default()), Err(OpenError::NoConfig)));
}

#[test]
fn private_values_are_in_no_list_of_changes() {
    let world = good();
    let mut editor = world.open();
    let page = editor.section(Section::Mac, false);
    assert_eq!(row(&page, "Serial number").control, Control::Private { text: None, empty: false });
    assert_eq!(row(&editor.section(Section::Mac, true), "Serial number").control, Control::Private { text: Some(serial()), empty: false });
    change(&mut editor, Edit::NewNumbers);
    let new = editor.text("PlatformInfo/Generic/SystemSerialNumber").unwrap();
    assert!(new != serial() && editor.findings().is_empty());
    let lines = serde_json::to_string(&editor.changes()).unwrap();
    assert!(lines.contains("New value") && !lines.contains(&serial()) && !lines.contains(&new), "{lines}");
    assert!(serde_json::to_string(&editor.search(&serial())).unwrap().contains("Nothing found"));
    let secrets = editor.secrets();
    assert!(secrets.contains(&serial()) && secrets.contains(&new));
    // A wrong number is told, but not repeated.
    to(&mut editor, "PlatformInfo/Generic/SystemSerialNumber", "TOOSHORT").unwrap();
    assert!(ids(&editor).contains(&"serial".to_owned()) && !format!("{:?}", editor.findings()).contains("TOOSHORT"));
}

#[test]
fn the_search_knows_everyday_words() {
    let editor = good().open();
    let titles = |words: &str| editor.search(words).groups[0].rows.iter().map(|row| row.title.clone()).collect::<Vec<_>>();
    assert!(titles("sound").contains(&"Sound layout".to_owned()));
    assert!(titles("XhciPortLimit")[0].contains("USB"));
    assert_eq!(titles("whatevergreen")[0], "WhateverGreen");
    assert!(titles("scanpolicy").contains(&"Where to look for systems".to_owned()));
    assert!(titles("  ").is_empty() && titles("qqqqq").is_empty());
}

#[test]
fn free_names_can_be_added_renamed_and_removed() {
    let mut editor = good().open();
    let device = "PciRoot(0x0)/Pci(0x2,0x0)";
    let path = vec![At::Key("DeviceProperties".into()), At::Key("Add".into())];
    change(&mut editor, Edit::AddKey { path: path.clone(), key: device.into(), kind: edit::KeyKind::Group });
    let inside = [path.clone(), vec![At::Key(device.into())]].concat();
    change(&mut editor, Edit::AddKey { path: inside.clone(), key: "AAPL,ig-platform-id".into(), kind: edit::KeyKind::Data });
    assert_eq!(editor.edit(&Edit::AddKey { path: inside.clone(), key: "AAPL,ig-platform-id".into(), kind: edit::KeyKind::Text }, &random), Err(EditError::ThereAlready));
    assert_eq!(editor.edit(&Edit::AddKey { path: inside.clone(), key: " ".into(), kind: edit::KeyKind::Text }, &random), Err(EditError::NoName));
    let page = editor.section(Section::Devices, false);
    assert_eq!((page.groups[0].title.as_str(), page.groups[0].note.as_str()), ("Built-in graphics", device));
    assert_eq!(row(&page, "Kind of built-in graphics").key, "AAPL,ig-platform-id");
    change(&mut editor, Edit::Rename { path: [inside.clone(), vec![At::Key("AAPL,ig-platform-id".into())]].concat(), key: "model".into() });
    change(&mut editor, Edit::Remove { path: inside });
    change(&mut editor, Edit::AddEntry { path: at("Kernel/Patch") });
    assert!(!editor.is_on(&way("Kernel/Patch").into_iter().chain([Step::Index(0)]).collect::<Vec<_>>()));
    assert_eq!(ids(&editor), Vec::<String>::new());
}

#[test]
fn versions_of_macos_have_names() {
    for (min, max, text) in [
        ("", "", ""),
        ("23.0.0", "", "macOS Sonoma and newer"),
        ("", "20.99.99", "macOS Big Sur and older"),
        ("23.0.0", "23.99.99", "only macOS Sonoma"),
        ("21.0.0", "24.99.99", "macOS Monterey to Sequoia"),
        ("23.4.0", "", "macOS a later Sonoma and newer"),
        ("8.0.0", "12.99.99", "System core 8.0.0 to 12.99.99"),
        ("99.0.0", "", "System core 99.0.0"),
    ] {
        assert_eq!(view::versions(min, max), text);
    }
}

/// Settings, a new driver, a removed table and a newer driver at the same time.
fn edited(world: &World) -> Editor {
    let mut editor = world.open();
    on(&mut editor, "Misc/Boot/ShowPicker", false);
    change(&mut editor, Edit::Remove { path: at("ACPI/Add/0") });
    editor.add(List::Kexts, kext("NVMeFix", "as.vit9696.NVMeFix", "1.1", &[LILU]), None).unwrap();
    editor.add(List::Kexts, kext("Lilu", LILU, "1.7.3", &[]), None).unwrap();
    editor
}

#[test]
fn saving_changes_only_what_it_should_and_the_way_back_is_complete() {
    let world = good();
    let before = world.files();
    let mut editor = edited(&world);
    let copies = world.copies();
    let copies = Copies::new(&RealHost, &copies);
    copies.save(&editor).unwrap();
    let after = world.files();
    assert_eq!(after["EFI/OC/config.plist"], editor.config());
    let changed: Vec<&String> = after.iter().filter(|(file, bytes)| before.get(*file) != Some(*bytes)).map(|(file, _)| file).collect();
    assert_eq!(changed, [
        "EFI/OC/Kexts/Lilu.kext/Contents/Info.plist", "EFI/OC/Kexts/Lilu.kext/Contents/MacOS/Lilu", "EFI/OC/Kexts/NVMeFix.kext/",
        "EFI/OC/Kexts/NVMeFix.kext/Contents/", "EFI/OC/Kexts/NVMeFix.kext/Contents/Info.plist", "EFI/OC/Kexts/NVMeFix.kext/Contents/MacOS/",
        "EFI/OC/Kexts/NVMeFix.kext/Contents/MacOS/NVMeFix", "EFI/OC/config.plist",
    ]);
    assert_eq!(before.keys().filter(|file| !after.contains_key(*file)).collect::<Vec<_>>(), ["EFI/OC/ACPI/SSDT-EC.aml"]);

    // It goes on from there.
    editor.saved();
    assert!(!editor.is_changed() && editor.changes().is_empty() && !editor.status().can_undo);
    on(&mut editor, "Misc/Boot/ShowPicker", true);
    copies.save(&editor).unwrap();
    let second = world.files();
    let list = copies.list(&editor.spot);
    assert_eq!(list.iter().map(|copy| copy.first).collect::<Vec<_>>(), [false, true]);
    // Equal files are kept once.
    let kept = fs::read_dir(world.copies().join("files")).unwrap().count();
    assert_eq!(kept, before.iter().filter(|(file, _)| !file.ends_with('/') && !file.contains("other") && !file.contains("Microsoft")).count() + 5);

    copies.restore(&editor.spot, &list[1].id).unwrap();
    let mut back = world.files();
    assert_eq!(back.remove("EFI/OC/ACPI/"), Some(Vec::new()));
    assert_eq!(back, { let mut before = before.clone(); before.remove("EFI/OC/ACPI/"); before });
    // And forward again: the state before the way back is a copy too.
    copies.restore(&editor.spot, &copies.list(&editor.spot)[0].id).unwrap();
    assert_eq!(world.files(), second);
    assert_eq!(copies.restore(&editor.spot, "../x"), Err(SaveError::Damaged));
}

#[test]
fn broken_files_can_be_put_back() {
    let world = good();
    let before = world.files();
    let editor = edited(&world);
    let folder = world.copies();
    let copies = Copies::new(&RealHost, &folder);
    copies.save(&editor).unwrap();
    fs::remove_file(world.root().join("EFI/OC/config.plist")).unwrap();
    fs::remove_file(world.root().join("EFI/OC/OpenCore.efi")).unwrap();
    let copy = copies.list(&editor.spot).pop().unwrap();
    copies.restore(&editor.spot, &copy.id).unwrap();
    assert_eq!(world.files()["EFI/OC/config.plist"], before["EFI/OC/config.plist"]);
    assert_eq!(world.files()["EFI/OC/OpenCore.efi"], before["EFI/OC/OpenCore.efi"]);
    // A damaged copy is never used.
    let object = fs::read_dir(folder.join("files")).unwrap().map(|entry| entry.unwrap().path());
    object.for_each(|file| fs::write(file, b"rot").unwrap());
    let now = world.files();
    assert_eq!(copies.restore(&editor.spot, &copy.id), Err(SaveError::Damaged));
    assert_eq!(world.files(), now);
}

/// The settings are gone, but the other files are there. Whatever happens, none of them may get lost.
#[test]
fn files_beside_lost_settings_are_safe() {
    let damaged = || {
        let world = good();
        let whole = world.files();
        let editor = edited(&world);
        Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
        fs::remove_file(world.root().join("EFI/OC/config.plist")).unwrap();
        put(&world.root(), "EFI/OC/OpenCore.efi", b"MZ another one");
        (world, editor.spot, whole)
    };
    let (world, spot, whole) = damaged();
    let folder = world.copies();
    let copies = Copies::new(&RealHost, &folder);
    let list = copies.list(&spot);
    let host = Bad::never();
    Copies::new(&host, &folder).restore(&spot, &list[0].id).unwrap();
    // What was there without settings is no version that anybody could go back to.
    assert_eq!(copies.list(&spot).len(), list.len());
    assert_eq!(world.files(), whole);
    let mut back = 0;
    for step in 0..host.step.load(Ordering::Relaxed) {
        let (world, spot, _) = damaged();
        let before = world.files();
        let folder = world.copies();
        let id = Copies::new(&RealHost, &folder).list(&spot)[0].id.clone();
        if let Err(SaveError::PutBack(_)) = Copies::new(&Bad::at(step, false), &folder).restore(&spot, &id) {
            back += 1;
            assert_eq!(world.files(), before, "{step}");
        }
    }
    assert!(back > 3, "{back}");
}

#[test]
fn an_error_at_any_step_leaves_whole_files() {
    let steps = {
        let world = good();
        let host = Bad::never();
        Copies::new(&host, &world.copies()).save(&edited(&world)).unwrap();
        host.step.load(Ordering::Relaxed)
    };
    assert!(steps > 40, "{steps}");
    let (mut back, mut copy) = (0, 0);
    for step in 0..steps {
        let world = good();
        let before = world.files();
        let editor = edited(&world);
        let host = Bad::at(step, false);
        match Copies::new(&host, &world.copies()).save(&editor) {
            Err(SaveError::Copy(_)) => copy += 1,
            Err(SaveError::PutBack(_)) => back += 1,
            other => panic!("{step}: {other:?}"),
        }
        assert_eq!(world.files(), before, "step {step}");
        // The next try works, also with what is left over.
        Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
        assert_eq!(world.files()["EFI/OC/config.plist"], editor.config());
    }
    assert!(back > 20 && copy > 10, "{back} {copy}");
}

#[test]
fn a_drive_that_is_gone_can_be_repaired_from_the_copy() {
    let steps = {
        let world = good();
        let host = Bad::never();
        Copies::new(&host, &world.copies()).save(&edited(&world)).unwrap();
        host.step.load(Ordering::Relaxed)
    };
    let mut broken = 0;
    for step in 0..steps {
        let world = good();
        let before = world.files();
        let editor = edited(&world);
        let error = Copies::new(&Bad::at(step, true), &world.copies()).save(&editor).unwrap_err();
        // The settings are always whole, the old ones or the new ones.
        let config = &world.files()["EFI/OC/config.plist"];
        assert!(*config == before["EFI/OC/config.plist"] || *config == editor.config(), "step {step}");
        if matches!(error, SaveError::Broken(_)) {
            broken += 1;
            // Plugged in again, in a new run of the app.
            let folder = world.copies();
            let copies = Copies::new(&RealHost, &folder);
            let spot = find(&RealHost, &world.root()).unwrap();
            let first = copies.list(&spot).pop().unwrap();
            copies.restore(&spot, &first.id).unwrap();
            let clean = |files: BTreeMap<String, Vec<u8>>| files.into_iter().filter(|(file, _)| !file.ends_with('/')).collect::<BTreeMap<_, _>>();
            assert_eq!(clean(world.files()), clean(before), "step {step}");
        }
    }
    assert!(broken > 10, "{broken}");
}

#[test]
fn nothing_is_written_over_the_work_of_others_or_without_room() {
    let world = good();
    let editor = edited(&world);
    let folder = world.copies();
    let full = Bad { free: Some(10), ..Bad::never() };
    assert!(matches!(Copies::new(&full, &folder).save(&editor), Err(SaveError::NoSpace { needed }) if needed > 1000));
    // Nobody knew it before: the copy does not fit. Also where each person may use only a part of the drive.
    for kind in [io::ErrorKind::StorageFull, io::ErrorKind::QuotaExceeded] {
        let full = Bad { kind, ..Bad::at(3, true) };
        let before = world.files();
        assert_eq!(Copies::new(&full, &folder).save(&editor), Err(SaveError::NoSpaceForCopy), "{kind:?}");
        assert_eq!(world.files(), before);
        // All files into a folder that the person has chosen: that drive is the full one, and not this computer's.
        let out = world.temp.0.join(format!("{kind:?}"));
        fs::create_dir(&out).unwrap();
        assert_eq!(Copies::new(&full, &folder).export(&editor.spot, &out), Err(SaveError::NoSpaceThere), "{kind:?}");
    }
    put(&world.root(), "EFI/OC/config.plist", b"other");
    let before = world.files();
    let copies = Copies::new(&RealHost, &folder);
    assert_eq!(copies.save(&editor), Err(SaveError::Changed));
    assert_eq!(world.files(), before);
    fs::remove_dir_all(world.root()).unwrap();
    assert_eq!(copies.save(&editor), Err(SaveError::Gone));
    assert!(copies.list(&editor.spot).is_empty());
}

/// The window and an agent are two programs. The second one is refused, and nothing of it is done.
#[test]
fn only_one_program_changes_the_files_of_a_place() {
    let (world, other) = (good(), good());
    put(&other.root(), "EFI/OC/Drivers/Other.efi", b"MZ other");
    let folder = world.copies();
    let copies = Copies::new(&RealHost, &folder);
    let spots = [&world, &other].map(|world| find(&RealHost, &world.root()).unwrap());
    let mut editor = world.open();
    on(&mut editor, "Misc/Boot/ShowPicker", false);
    copies.save(&editor).unwrap();
    editor.saved();
    on(&mut editor, "Misc/Boot/ShowPicker", true);
    let first = copies.list(&spots[0])[0].id.clone();
    // What another program has while it works.
    let locks: Vec<_> = fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.extension().is_some_and(|end| end == "lock")).collect();
    assert_eq!(locks.len(), 1);
    let held = RealHost.lock(&locks[0], false).unwrap();
    let (before, out) = (world.files(), world.temp.0.join("out"));
    fs::create_dir(&out).unwrap();
    let all = || [copies.save(&editor), copies.over(&spots[1], &spots[0], Goal::Drive, "Before"), copies.over(&spots[0], &spots[1], Goal::Stick, "Before"), copies.restore(&spots[0], &first), copies.export(&spots[0], &out)];
    assert_eq!(all(), [Err(SaveError::Busy); 5]);
    assert_eq!((world.files(), copies.list(&spots[0]).len(), out.join("EFI").exists()), (before, 1, false));
    // There is a copy already, so nobody has to wait.
    assert_eq!(copies.first(&spots[0], "The first files"), Ok(()));
    drop(held);
    assert_eq!(copies.save(&editor), Ok(()));
}

/// Two at the same moment: each one is done as a whole or not at all, and says so.
#[test]
fn two_programs_at_the_same_moment_leave_whole_files() {
    let worlds = [good(), good(), good()];
    for (world, name) in worlds.iter().zip(["a", "b", "stick"]) {
        for number in 0..40 {
            put(&world.root(), &format!("EFI/OC/Kexts/Many.kext/{number}"), format!("{name} {number}").as_bytes());
        }
    }
    let folder = worlds[2].copies();
    let spots = worlds.each_ref().map(|world| find(&RealHost, &world.root()).unwrap());
    let tag = |world: &World| world.files().iter().filter(|(file, _)| file.contains("Many.kext/") && !file.ends_with('/')).map(|(_, bytes)| bytes[0]).collect::<BTreeSet<u8>>();
    let done = std::thread::scope(|scope| {
        let work = |from: usize| {
            let (spots, folder) = (&spots, &folder);
            scope.spawn(move || (0..12).map(|_| Copies::new(&RealHost, folder).over(&spots[from], &spots[2], Goal::Stick, "Before")).collect::<Vec<_>>())
        };
        let both = [work(0), work(1)];
        both.map(|one| one.join().unwrap()).concat()
    });
    assert!(done.iter().all(|one| matches!(one, Ok(()) | Err(SaveError::Busy))) && done.contains(&Ok(())), "{done:?}");
    assert_eq!(tag(&worlds[2]).len(), 1);
    assert!(!worlds[2].files().keys().any(|file| file.contains(".hackbook-new-")));
}

/// Two places at the same moment don't wait for each other, and both keep the same files only once.
#[test]
fn two_places_are_changed_at_the_same_moment() {
    for _ in 0..12 {
        let worlds = [good(), good(), good()];
        for world in &worlds[1..] {
            for number in 0..12 {
                put(&world.root(), &format!("EFI/OC/Kexts/Many.kext/{number}"), &[number; 9]);
            }
        }
        let folder = worlds[0].copies();
        let spots = worlds.each_ref().map(|world| find(&RealHost, &world.root()).unwrap());
        let ready = std::sync::Barrier::new(2);
        let done = std::thread::scope(|scope| {
            [&spots[1], &spots[2]].map(|to| {
                let (folder, from, ready) = (&folder, &spots[0], &ready);
                scope.spawn(move || {
                    ready.wait();
                    Copies::new(&RealHost, folder).first(to, "The first files").and_then(|()| match Copies::new(&RealHost, folder).over(from, to, Goal::Drive, "Before") {
                        // Both read from the same place.
                        Err(SaveError::Busy) => Ok(()),
                        other => other,
                    })
                })
            }).map(|one| one.join().unwrap())
        });
        assert_eq!(done, [Ok(()), Ok(())]);
    }
}

/// Another program keeps the same file right after this one has looked for it. Nobody may take it away again, because the
/// other program counts on it from then on.
#[test]
fn a_file_that_another_program_has_just_kept_stays() {
    let world = good();
    let spot = find(&RealHost, &world.root()).unwrap();
    let theirs = world.temp.0.join("theirs");
    fs::create_dir(&theirs).unwrap();
    Copies::new(&RealHost, &theirs).first(&spot, "The first files").unwrap();
    let host = Bad { other: Some(theirs.join("files")), ..Bad::never() };
    let folder = world.copies();
    assert_eq!(Copies::new(&host, &folder).first(&spot, "The first files"), Ok(()));
    let gone = host.gone.into_inner().unwrap();
    assert!(!gone.is_empty() && gone.iter().all(|path| path.to_string_lossy().contains(".hackbook-new-")), "{gone:?}");
    let names = |folder: &Path| fs::read_dir(folder.join("files")).unwrap().map(|entry| entry.unwrap().file_name()).collect::<BTreeSet<_>>();
    assert_eq!(names(&folder), names(&theirs));
}

/// A damaged file is replaced by a good one, and is never gone in between.
#[test]
fn a_damaged_kept_file_is_replaced_in_one_step() {
    let world = good();
    let (folder, editor) = (world.copies(), edited(&world));
    Copies::new(&RealHost, &folder).first(&editor.spot, "The first files").unwrap();
    let objects = || fs::read_dir(folder.join("files")).unwrap().map(|entry| entry.unwrap().path()).collect::<BTreeSet<_>>();
    let before = objects();
    before.iter().for_each(|file| fs::write(file, b"rot").unwrap());
    let host = Bad::never();
    assert_eq!(Copies::new(&host, &folder).save(&editor), Ok(()));
    assert!(host.gone.into_inner().unwrap().iter().all(|path| !path.starts_with(&folder)));
    assert_eq!(objects(), before);
    let copies = Copies::new(&RealHost, &folder);
    let copy = copies.list(&editor.spot).pop().unwrap();
    assert_eq!(copies.restore(&editor.spot, &copy.id), Ok(()));
}

/// The rest of a crash is no file of anybody: it is in no copy, and the next change takes it away.
#[test]
fn what_a_crash_has_left_goes_with_the_next_change() {
    let world = good();
    let clean = world.files();
    put(&world.root(), "EFI/OC/Drivers/.hackbook-new-3", b"half");
    put(&world.root(), "EFI/BOOT/.hackbook-new-0123456789abcdef-1", b"half");
    let (folder, mut editor) = (world.copies(), world.open());
    assert!(!ids(&editor).iter().any(|id| id.contains("hackbook-new")));
    on(&mut editor, "Misc/Boot/ShowPicker", false);
    let copies = Copies::new(&RealHost, &folder);
    copies.save(&editor).unwrap();
    assert_eq!(world.files().keys().collect::<Vec<_>>(), clean.keys().collect::<Vec<_>>());
    copies.restore(&editor.spot, &copies.list(&editor.spot)[0].id).unwrap();
    assert_eq!(world.files(), clean);
}

/// Half files of a save that was cut short don't keep the next one from fitting.
#[test]
fn what_a_crash_has_left_counts_as_free() {
    let world = good();
    let (folder, tight) = (world.copies(), Bad { free: Some(10), ..Bad::never() });
    let mut editor = world.open();
    on(&mut editor, "Misc/Boot/ShowPicker", false);
    assert!(matches!(Copies::new(&tight, &folder).save(&editor), Err(SaveError::NoSpace { .. })));
    put(&world.root(), "EFI/OC/Drivers/.hackbook-new-0123456789abcdef-1", &vec![0; 4 << 20]);
    let mut editor = world.open();
    on(&mut editor, "Misc/Boot/ShowPicker", false);
    Copies::new(&tight, &folder).save(&editor).unwrap();
    assert!(!world.files().keys().any(|name| name.contains("hackbook-new")));
}

/// The official sample: `HACKBOOK_OC_SAMPLE=<Sample.plist>`.
#[test]
#[ignore = "needs a file of OpenCore"]
fn the_official_sample_opens() {
    let world = World::with(&fs::read(std::env::var("HACKBOOK_OC_SAMPLE").unwrap()).unwrap());
    let mut editor = world.open();
    for finding in editor.findings() {
        println!("{:?} {} | {} | {}", finding.level, finding.id, finding.title, finding.text);
        if finding.fix.is_some() {
            change(&mut editor, Edit::Fix { id: finding.id });
        }
    }
    println!("after: {:?}", ids(&editor));
    println!("{:#?}", editor.changes().iter().take(30).collect::<Vec<_>>());
}

/// Real files: `HACKBOOK_EFI=<folder>`. Only looks.
#[test]
#[ignore = "needs a folder"]
fn real_files_open() {
    let spot = find(&RealHost, Path::new(&std::env::var("HACKBOOK_EFI").unwrap())).unwrap();
    let editor = Editor::open(&RealHost, spot, Known::default()).unwrap();
    println!("{:?}", editor.findings());
    for section in [Section::Options, Section::Drivers, Section::Tables, Section::Devices, Section::Menu] {
        let page = editor.section(section, false);
        println!("== {}", page.title);
        for group in page.groups {
            println!("-- {} | {}", group.title, group.note);
            for row in group.rows.iter().take(14) {
                println!("{} [{}] {} | {} | {:?}", row.title, row.key, row.note, row.detail, row.control);
            }
        }
    }
    println!("misfits: {}", editor.misfits().len());
}

/// A file that is only added is a change too, and nothing may be lost without a question.
#[test]
fn a_missing_file_that_comes_back_is_in_the_list_of_changes() {
    let world = good();
    fs::remove_dir_all(world.root().join("EFI/OC/Kexts/Lilu.kext")).unwrap();
    fs::remove_file(world.root().join("EFI/OC/ACPI/SSDT-EC.aml")).unwrap();
    let mut editor = world.open();
    editor.add(List::Kexts, kext("Lilu", LILU, "1.7.3", &[]), None).unwrap();
    editor.add(List::Tables, vec![NewFile { path: "SSDT-EC.aml".into(), bytes: [b"SSDT".as_slice(), &[1; 40]].concat() }], None).unwrap();
    let lines = editor.changes();
    assert_eq!(lines.iter().map(|line| (line.title.as_str(), line.after.as_str())).collect::<Vec<_>>(), [("SSDT-EC.aml", "File added"), ("Lilu", "File added")]);
    assert_eq!(editor.status().changes, 2);
    Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
    assert_eq!(world.files()["EFI/OC/Kexts/Lilu.kext/Contents/MacOS/Lilu"], b"Lilu 1.7.3");

    // "Changed" and an empty list never come together, and going back by hand is no change.
    let mut editor = good().open();
    let before = editor.at("Misc/Boot/Timeout").unwrap().raw().to_owned();
    change(&mut editor, Edit::Remove { path: at("Misc/Boot/Timeout") });
    assert!(editor.is_changed() && !editor.changes().is_empty());
    change(&mut editor, Edit::AddUsual { path: at("Misc/Boot/Timeout") });
    to(&mut editor, "Misc/Boot/Timeout", &before).unwrap();
    assert_eq!(editor.is_changed(), !editor.changes().is_empty());
}

#[test]
fn every_change_has_another_mark() {
    let mut editor = good().open();
    let mut seen = vec![editor.mark()];
    on(&mut editor, "Misc/Boot/ShowPicker", false);
    seen.push(editor.mark());
    editor.undo();
    seen.push(editor.mark());
    editor.redo();
    seen.push(editor.mark());
    editor.saved();
    seen.push(editor.mark());
    let count = seen.len();
    seen.dedup();
    assert_eq!(seen.len(), count);
    // Looking and a change to the same value are none.
    let mark = editor.mark();
    editor.section(Section::All, true);
    on(&mut editor, "Misc/Boot/ShowPicker", false);
    assert_eq!(editor.mark(), mark);
}

#[test]
fn two_sticks_with_the_same_path_have_their_own_copies() {
    let world = good();
    let folder = world.copies();
    let stick = |name| Bad { stick: Some(name), ..Bad::never() };
    let (a, b, unknown) = (stick("AAAA-0001"), stick("BBBB-0002"), stick(""));
    let mut editor = world.open();
    on(&mut editor, "Misc/Boot/ShowPicker", false);
    Copies::new(&a, &folder).save(&editor).unwrap();
    let list = Copies::new(&a, &folder).list(&editor.spot);
    assert_eq!((list.len(), list[0].model.as_deref(), list[0].unsure), (1, Some("iMac20,1"), false));

    // Another stick at the same place: nothing of the first one is offered or used.
    let before = world.files();
    assert!(Copies::new(&b, &folder).list(&editor.spot).is_empty());
    assert_eq!(Copies::new(&b, &folder).restore(&editor.spot, &list[0].id), Err(SaveError::Damaged));
    assert_eq!(world.files(), before);
    assert!(Copies::new(&unknown, &folder).list(&editor.spot).is_empty());

    // The same stick with another letter or path keeps its copies, and they go back to it.
    let elsewhere = world.temp.0.join("stick 2");
    fs::rename(world.root(), &elsewhere).unwrap();
    let moved = find(&RealHost, &elsewhere).unwrap();
    let list = Copies::new(&a, &folder).list(&moved);
    assert_eq!(list.len(), 1);
    assert_eq!(Copies::new(&a, &folder).restore(&moved, &list[0].id), Ok(()));
}

/// Hackbook 1.1 named the copies after the path. They must not disappear with an update.
#[test]
fn copies_of_older_versions_are_still_found() {
    let world = good();
    let folder = world.copies();
    let stick = Bad { stick: Some("AAAA-0001"), ..Bad::never() };
    let mut editor = world.open();
    on(&mut editor, "Misc/Boot/ShowPicker", false);
    Copies::new(&stick, &folder).save(&editor).unwrap();
    let efi = &editor.spot.efi;
    let old = hackbook_types::Sha256Hash(<sha2::Sha256 as sha2::Digest>::digest([efi.as_os_str().as_encoded_bytes(), b"\0AAAA-0001"].concat()).into()).to_string();
    let new = fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().path()).find(|path| !path.ends_with("objects")).unwrap();
    assert_ne!(new, folder.join(&old[..16]));
    fs::rename(&new, folder.join(&old[..16])).unwrap();
    assert_eq!(Copies::new(&stick, &folder).list(&editor.spot).len(), 1);
}

#[test]
fn private_values_are_hidden_everywhere() {
    let mut config = good_config();
    let places = ["PlatformInfo/SMBIOS/SystemSerialNumber", "PlatformInfo/SMBIOS/BoardSerialNumber", "PlatformInfo/DataHub/SystemUUID", "PlatformInfo/PlatformNVRAM/MLB", "NVRAM/Add/4D1EDE05-38C7-4A6A-9CC6-4BCCA8B38C14/MLB", "NVRAM/Add/4D1EDE05-38C7-4A6A-9CC6-4BCCA8B38C14/HW_SSN"];
    for place in places {
        set(&mut config, place, Base::Text("C02SECRET123".into()));
    }
    let mut editor = World::new(&config).open();
    for place in places {
        assert_eq!(editor.row(&way(place), false).control, Control::Private { text: None, empty: false }, "{place}");
        assert_eq!(editor.row(&way(place), true).control, Control::Private { text: Some("C02SECRET123".into()), empty: false }, "{place}");
        to(&mut editor, place, "C02NEWNEW123").unwrap();
    }
    let lines = serde_json::to_string(&editor.changes()).unwrap();
    assert!(lines.contains("New value") && !lines.contains("C02SECRET123") && !lines.contains("C02NEWNEW123"), "{lines}");
    assert!(serde_json::to_string(&editor.search("C02NEWNEW123")).unwrap().contains("Nothing found"));
    let all = serde_json::to_string(&(editor.search("serial"), editor.page(&at("PlatformInfo/SMBIOS"), false))).unwrap();
    assert!(!all.contains("C02NEWNEW123"));
    assert!(["C02SECRET123", "C02NEWNEW123"].iter().all(|text| editor.secrets().contains(&(*text).to_owned())));
}

#[test]
fn lists_of_names_get_names() {
    let mut editor = good().open();
    let id = "4D1EDE05-38C7-4A6A-9CC6-4BCCA8B38C1A";
    for place in ["NVRAM/Delete", "NVRAM/LegacySchema", "DeviceProperties/Delete"] {
        change(&mut editor, Edit::AddKey { path: at(place), key: id.into(), kind: edit::KeyKind::Group });
        let path = [at(place), vec![At::Key(id.into())]].concat();
        assert_eq!(editor.get(&steps(&path)).unwrap().kind(), Kind::Array, "{place}");
        assert!(matches!(editor.page(&path, false).groups[0].add, Some(Add::Word { .. })));
        change(&mut editor, Edit::AddWord { path: path.clone(), text: " boot-args ".into() });
        assert_eq!(text(editor.get(&below(&steps(&path), 0)).unwrap()).as_deref(), Some("boot-args"));
    }
    for place in ["Misc/BlessOverride", "UEFI/Unload"] {
        change(&mut editor, Edit::AddWord { path: at(place), text: "a".into() });
    }
    assert_eq!(editor.edit(&Edit::AddWord { path: at("Kernel/Add"), text: "a".into() }, &random), Err(EditError::Other));
    assert_eq!(editor.edit(&Edit::AddWord { path: at("UEFI/Unload"), text: " ".into() }, &random), Err(EditError::NoName));
    assert_eq!(ids(&editor), Vec::<String>::new());
}

#[test]
fn a_setting_that_is_not_there_shows_no_value() {
    let mut config = good_config();
    for (above, key) in [("Security", "ScanPolicy"), ("Boot", "PickerMode"), ("Boot", "ShowPicker")] {
        dict(dict(dict(&mut config).get_mut("Misc").unwrap()).get_mut(above).unwrap()).remove(key);
    }
    let mut editor = World::new(&config).open();
    for place in ["Misc/Security/ScanPolicy", "Misc/Boot/PickerMode", "Misc/Boot/ShowPicker"] {
        assert_eq!(editor.row(&way(place), false).control, Control::Unset, "{place}");
        change(&mut editor, Edit::AddUsual { path: at(place) });
        assert_ne!(editor.row(&way(place), false).control, Control::Unset, "{place}");
        assert_eq!(editor.edit(&Edit::AddUsual { path: at(place) }, &random), Err(EditError::ThereAlready));
    }
}

#[test]
fn start_options_are_never_lost() {
    let place = format!("NVRAM/Add/{APPLE_NVRAM}/boot-args");
    let option = |editor: &mut Editor, word: &str, on: bool| editor.edit(&Edit::Option { word: word.into(), value: on.then(String::new) }, &random);
    // Some programs write them as bytes.
    let mut config = good_config();
    set(&mut config, &place, Base::Data(b"-v alcid=11 keepsyms=1\0".to_vec().into()));
    let mut editor = World::new(&config).open();
    assert_eq!(row(&editor.section(Section::Options, false), "Names in crash texts").control, Control::Switch { on: true });
    option(&mut editor, "-x", true).unwrap();
    assert_eq!(word(&editor, &place).as_deref(), Some("-v alcid=11 keepsyms=1 -x"));
    // What nobody can read is not replaced.
    set(&mut config, &place, Base::Data(vec![0xff, 0xfe, 1].into()));
    let mut editor = World::new(&config).open();
    assert_eq!(option(&mut editor, "-x", true), Err(EditError::Other));
    assert!(!editor.is_changed());

    // Only one value for one name.
    let mut editor = good().open();
    option(&mut editor, "debug=0x144", true).unwrap();
    option(&mut editor, "-x", true).unwrap();
    option(&mut editor, "debug=0x100", true).unwrap();
    assert_eq!(word(&editor, &place).as_deref(), Some("-v alcid=11 foo=2 debug=0x100 -x"));
    option(&mut editor, "debug=0x144", false).unwrap();
    assert!(word(&editor, &place).unwrap().contains("debug=0x100"), "the other one is not meant");
}

#[test]
fn drivers_that_are_off_can_stand_anywhere() {
    let mut config = good_config();
    set(&mut config, "Kernel/Add", Base::Array(vec![listed("WhateverGreen", false), listed("Lilu", true)]));
    let mut editor = World::new(&config).open();
    assert_eq!(ids(&editor), Vec::<String>::new());
    on(&mut editor, "Kernel/Add/0/Enabled", true);
    assert_eq!(ids(&editor), ["order"]);
}

/// Before OpenCore 0.7.3 the list of drivers had only names.
#[test]
fn the_older_list_of_drivers_is_understood() {
    let mut config = good_config();
    set(&mut config, "UEFI/Drivers", Base::Array(["OpenRuntime.efi", "OpenHfsPlus.efi", "#OpenCanopy.efi"].map(|name| Base::Text(name.into())).to_vec()));
    let world = World::new(&config);
    put(&world.root(), "EFI/OC/OpenCore.efi", b"MZ older");
    put(&world.root(), "EFI/OC/Drivers/OpenCanopy.efi", b"MZ canopy");
    put(&world.root(), "EFI/OC/Drivers/Ext4Dxe.efi", b"MZ ext4");
    let mut editor = world.open();
    assert_eq!(ids(&editor), ["version", "extra:Drivers"]);
    let page = editor.section(Section::Menu, false);
    assert!(!row(&page, "OpenRuntime.efi").missing && !row(&page, "OpenRuntime.efi").note.is_empty());
    change(&mut editor, Edit::Fix { id: "extra:Drivers".into() });
    assert_eq!(word(&editor, "UEFI/Drivers/3").as_deref(), Some("#Ext4Dxe.efi"), "the same form as the others, and off");
    change(&mut editor, Edit::Remove { path: at("UEFI/Drivers/3") });
    assert_eq!(editor.file("OC/Drivers/Ext4Dxe.efi"), None);

    fs::remove_file(world.root().join("EFI/OC/Drivers/OpenHfsPlus.efi")).unwrap();
    let mut editor = world.open();
    let get = |editor: &Editor| editor.findings().into_iter().find(|finding| finding.id == "missing:Drivers").unwrap().get;
    assert!(get(&editor).is_empty(), "nobody has it");
    // OpenCore's own has to be from the same version, and this one is older. Apple's fits every version.
    let known = |version: &str| KnownDriver { list: List::Drivers, file: "OpenHfsPlus.efi".into(), name: String::new(), version: version.into(), note: String::new(), component: "x".into(), min: String::new(), max: String::new() };
    editor.known.drivers.push(known("1.0.8"));
    assert!(get(&editor).is_empty());
    *editor.known.drivers.last_mut().unwrap() = known("");
    assert_eq!(get(&editor), ["OpenHfsPlus.efi"]);
    change(&mut editor, Edit::Fix { id: "missing:Drivers".into() });
    assert_eq!(word(&editor, "UEFI/Drivers/1").as_deref(), Some("#OpenHfsPlus.efi"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_newer_driver_gets_the_letters_that_are_there() {
    let mut config = good_config();
    let mut small = listed("lilu", true);
    set(&mut small, "ExecutablePath", Base::Text("Contents/MacOS/Lilu".into()));
    set(&mut config, "Kernel/Add", Base::Array(vec![small, listed("WhateverGreen", true)]));
    let world = World::new(&config);
    fs::rename(world.root().join("EFI/OC/Kexts/Lilu.kext"), world.root().join("EFI/OC/Kexts/lilu.kext")).unwrap();
    let mut editor = world.open();
    let driver = world.known().drivers[0].clone();
    assert_eq!(editor.updates(), [driver.clone()]);
    editor.add_known(&driver, kext("Lilu", LILU, "1.7.3", &[])).unwrap();
    assert!(editor.updates().is_empty());
    Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
    let files = world.files();
    assert_eq!(files["EFI/OC/Kexts/lilu.kext/Contents/MacOS/Lilu"], b"Lilu 1.7.3");
    assert!(!files.keys().any(|file| file.starts_with("EFI/OC/Kexts/Lilu.kext")));
    assert_eq!(world.open().version_of(&driver).as_deref(), Some("1.7.3"));
}

#[test]
fn files_that_can_not_be_opened_have_a_way_back() {
    let world = good();
    let copies = world.copies();
    let mut editor = world.open();
    on(&mut editor, "Misc/Boot/ShowPicker", false);
    Copies::new(&RealHost, &copies).save(&editor).unwrap();
    let config = world.root().join("EFI/OC/config.plist");
    for damage in [Some(b"nonsense".as_slice()), None] {
        match damage {
            Some(bytes) => fs::write(&config, bytes).unwrap(),
            None => fs::remove_file(&config).unwrap(),
        }
        for picked in ["", "EFI", "EFI/OC"] {
            let spot = broken(&RealHost, &world.root().join(picked)).unwrap();
            let list = Copies::new(&RealHost, &copies).list(&spot);
            assert!(!list.is_empty(), "{picked}");
        }
        let spot = broken(&RealHost, &world.root()).unwrap();
        let first = Copies::new(&RealHost, &copies).list(&spot).last().unwrap().id.clone();
        Copies::new(&RealHost, &copies).restore(&spot, &first).unwrap();
        assert_eq!(fs::read(&config).unwrap(), write(&good_config()).unwrap());
        world.open();
    }
    assert!(broken(&RealHost, &world.temp.0.join("copies")).is_none());
}

fn picture_menu() -> (KnownDriver, Vec<NewFile>) {
    let driver = KnownDriver { list: List::Drivers, file: PICTURE_MENU.into(), name: PICTURE_MENU.into(), version: "1.0.8".into(), note: String::new(), component: "opencore".into(), min: String::new(), max: String::new() };
    let icons = hackbook_build::MENU_PICTURES.iter().map(|name| format!("Resources/Image/Hackbook/{name}.icns"));
    let fonts = ["1x.bin", "1x.png", "2x.bin", "2x.png"].map(|name| format!("Resources/Font/Font_{name}"));
    let files = std::iter::once(PICTURE_MENU.to_owned()).chain(icons).chain(fonts);
    (driver, files.map(|path| NewFile { path, bytes: b"MZ".to_vec() }).collect())
}

#[test]
fn the_menu_with_pictures_brings_what_it_needs() {
    let mut world = World::new(&good_config());
    let mut editor = world.open();
    let (driver, files) = picture_menu();
    editor.known.drivers.push(driver.clone());
    let boot = |editor: &Editor, key: &str| editor.at(&format!("Misc/Boot/{key}")).unwrap().raw().trim().to_owned();
    editor.add_known(&driver, files.clone()).unwrap();
    assert_eq!([boot(&editor, "PickerMode"), boot(&editor, "PickerVariant"), boot(&editor, "PickerAttributes")], ["External", "Hackbook", "144"]);
    assert_eq!(ids(&editor), Vec::<String>::new());
    let lines = editor.changes();
    assert_eq!(lines.iter().filter(|line| line.place == "Files").map(|line| (line.title.as_str(), line.after.as_str())).collect::<Vec<_>>(), [("Pictures of the start menu", "19 files added")]);
    // One step back takes all of it away.
    assert!(editor.undo() && !editor.is_changed() && editor.redo());
    Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
    editor = world.open();
    assert!(editor.file("OC/Resources/Font/Font_2x.png").is_some() && editor.version_of(&driver).is_some());

    // The person chooses words, and pictures again.
    change(&mut editor, Edit::Set { path: at("Misc/Boot/PickerMode"), to: To::Text("Builtin".into()) });
    assert_eq!(ids(&editor), ["menu:show"]);
    change(&mut editor, Edit::Fix { id: "menu:show".into() });
    assert_eq!(ids(&editor), Vec::<String>::new());

    // A picture is gone. OpenCore would show words, and Hackbook can bring it back.
    std::fs::remove_file(world.root().join("EFI/OC/Resources/Image/Hackbook/Lock.icns")).unwrap();
    editor = world.open();
    editor.known.drivers.push(driver.clone());
    let finding = editor.findings().remove(0);
    assert_eq!((finding.id.as_str(), finding.get.as_slice()), ("menu", [PICTURE_MENU.to_owned()].as_slice()));
    editor.add_known(&driver, files.clone()).unwrap();
    assert_eq!(ids(&editor), Vec::<String>::new());
    editor.undo();
    change(&mut editor, Edit::Fix { id: "menu".into() });
    assert_eq!((boot(&editor, "PickerMode").as_str(), ids(&editor)), ("Builtin", Vec::new()));
    // Adding it again switches the driver on.
    editor.add_known(&driver, files.clone()).unwrap();
    assert_eq!((boot(&editor, "PickerMode").as_str(), ids(&editor)), ("External", Vec::new()));

    // Another complete look stays.
    let mut config = good_config();
    set(&mut config, "Misc/Boot/PickerVariant", Base::Text("Mine\\Dark".into()));
    world = World::new(&config);
    for file in files.iter().filter(|file| file.path != PICTURE_MENU) {
        put(&world.root(), &format!("EFI/OC/{}", file.path.replace("Image/Hackbook", "Image/Mine/Dark")), b"mine");
    }
    editor = world.open();
    editor.add_known(&driver, files.clone()).unwrap();
    assert_eq!([boot(&editor, "PickerMode"), boot(&editor, "PickerVariant")], ["External", "Mine\\Dark"]);
    assert_eq!((editor.looks(), editor.has_picture_menu()), (vec!["Mine\\Dark".to_owned()], true));

    // Until the person takes Hackbook's own one. The way back is open.
    let own: Vec<NewFile> = files.into_iter().filter(|file| file.path != PICTURE_MENU).collect();
    editor.use_look("Hackbook", own).unwrap();
    assert_eq!([boot(&editor, "PickerMode"), boot(&editor, "PickerVariant"), boot(&editor, "PickerAttributes")], ["External", "Hackbook", "144"]);
    assert_eq!((editor.looks(), editor.can_show_pictures(), ids(&editor)), (vec!["Hackbook".to_owned(), "Mine\\Dark".to_owned()], true, Vec::new()));
    editor.use_look("Mine\\Dark", Vec::new()).unwrap();
    assert!(boot(&editor, "PickerVariant") == "Mine\\Dark" && editor.can_show_pictures());
    assert!(editor.undo() && boot(&editor, "PickerVariant") == "Hackbook" && editor.undo());
    assert!(editor.file("OC/Resources/Image/Hackbook/Lock.icns").is_none());
}

#[test]
fn the_start_logs_go_on_and_off_again() {
    let world = good();
    let mut editor = world.open();
    let file = |path: &str, bytes: &[u8]| NewFile { path: path.into(), bytes: bytes.to_vec() };
    assert_eq!(editor.start_logs(), StartLogs::Full);
    editor.use_logs(false, vec![file(OPENCORE_FILE, b"MZ without logs")]).unwrap();
    assert_eq!(editor.start_logs(), StartLogs::Off);
    let finding = |editor: &Editor| editor.findings().into_iter().find(|found| found.id == "logs");
    let found = finding(&editor).unwrap();
    assert_eq!((found.level, found.fix, found.get), (Level::Advice, None, vec![OPENCORE_FILE.to_owned()]));

    // The settings alone give a file with mistakes only.
    change(&mut editor, Edit::Fix { id: "logs".into() });
    assert_eq!((editor.start_logs(), finding(&editor).unwrap().title.as_str()), (StartLogs::Mistakes, "Start logs are short"));
    let full = vec![file(OPENCORE_FILE, b"MZ OpenCore"), file("OpenRuntime.efi", b"MZ runtime with logs"), file("OpenCanopy.efi", b"MZ not there before")];
    editor.use_logs(true, full).unwrap();
    assert_eq!((editor.start_logs(), finding(&editor)), (StartLogs::Full, None));
    // The list of drivers has to be in the text of a crash, or OpenCore saves nothing.
    let reports = |editor: &Editor| (editor.is_switched_on("Misc/Debug/ApplePanic"), editor.is_switched_on(SHORT_CRASH));
    assert_eq!((reports(&editor), editor.loses_reports()), ((Some(true), Some(false)), false));
    assert_eq!(editor.version(), Some("1.0.8"));
    // Only what was there is exchanged.
    assert!(editor.now.files.keys().all(|file| !file.contains("OpenCanopy")));
    let lines: Vec<String> = editor.changes().into_iter().map(|line| format!("{} {}", line.title, line.after)).collect();
    assert!(lines.contains(&"OpenCore.efi Replaced".to_owned()), "{lines:?}");

    editor.use_logs(false, vec![file(OPENCORE_FILE, b"MZ without logs")]).unwrap();
    assert_eq!(editor.start_logs(), StartLogs::Off);
    assert_eq!(reports(&editor), (Some(false), Some(true)));
    assert_eq!(editor.use_logs(true, vec![file(OPENCORE_FILE, b"a web page")]), Err(EditError::WrongFile));
    assert_eq!(editor.start_logs(), StartLogs::Off);
}

#[test]
fn a_way_can_be_written_as_text() {
    let mut config = good_config();
    set(&mut config, "DeviceProperties/Add", Base::Dict([("PciRoot(0x0)/Pci(0x2,0x0)".to_owned(), Base::Dict([("a/b".to_owned(), Base::Text("x".into()))].into()))].into()));
    let world = World::new(&config);
    let editor = world.open();
    let key = |text: &str| At::Key(text.into());
    for (text, way) in [
        ("Kernel/Quirks/XhciPortLimit", vec![key("Kernel"), key("Quirks"), key("XhciPortLimit")]),
        ("/Kernel/Add/1/Enabled/", vec![key("Kernel"), key("Add"), At::Index(1), key("Enabled")]),
        ("Kernel/Add/whatevergreen.kext/Enabled", vec![key("Kernel"), key("Add"), At::Index(1), key("Enabled")]),
        ("DeviceProperties/Add/PciRoot(0x0)/Pci(0x2,0x0)/a/b", vec![key("DeviceProperties"), key("Add"), key("PciRoot(0x0)/Pci(0x2,0x0)"), key("a/b")]),
        // Nothing is there, so an edit says so.
        ("Kernel/Add/Nothing.kext/Enabled", vec![key("Kernel"), key("Add"), key("Nothing.kext"), key("Enabled")]),
        ("Old/é", vec![key("Old"), key("é")]),
        ("", vec![]),
    ] {
        assert_eq!(editor.way_to(text), way, "{text}");
    }
    assert!(Editor::is_private(&editor.way_to("PlatformInfo/Generic/MLB")) && !Editor::is_private(&editor.way_to("PlatformInfo/Generic/SystemProductName")));
}

#[test]
fn an_older_opencore_is_updated() {
    use crate::opencore::tests::program;
    let world = good();
    put(&world.root(), "EFI/OC/OpenCore.efi", &program(b"DBG", [0, 7, 1]));
    put(&world.root(), "EFI/BOOT/BOOTx64.efi", &start_of("\\EFI\\OC\\OpenCore.efi"));
    put(&world.root(), "EFI/OC/Drivers/AudioDxe.efi", b"MZ audio");
    // The drivers are only names, a setting is missing, one has the wrong form, and one is not known any more.
    let mut editor = world.open();
    while !editor.items("UEFI/Drivers").is_empty() {
        change(&mut editor, Edit::Remove { path: at("UEFI/Drivers/0") });
    }
    for name in ["OpenRuntime.efi", "#OpenHfsPlus.efi", "AudioDxe.efi"] {
        editor.now.doc.apply(&[hackbook_plist::Change::Push { path: way("UEFI/Drivers"), at: editor.items("UEFI/Drivers").len(), value: hackbook_plist::NewValue::Text(name.into()) }]).unwrap();
    }
    change(&mut editor, Edit::Remove { path: at("Booter/Quirks/ResizeAppleGpuBars") });
    change(&mut editor, Edit::AddKey { path: at("UEFI/Quirks"), key: "DeduplicateBootOrder".into(), kind: edit::KeyKind::Switch });
    to(&mut editor, "NVRAM/Add/7C436110-AB2A-4BBB-A880-FE41995C9F82/boot-args", "-v keepsyms=1").unwrap();
    let config = editor.config().to_vec();
    put(&world.root(), "EFI/OC/config.plist", &config);

    let mut editor = world.open();
    assert_eq!(editor.version(), None);
    assert_eq!(editor.newer(), Some(Newer { from: "0.7.1".into(), to: "1.0.8".into(), logs: true, left: vec!["AudioDxe.efi".into()] }));
    assert!(!ids(&editor).contains(&"version".to_owned()));
    let files = || [("OpenCore.efi", b"MZ OpenCore".as_slice()), ("OpenRuntime.efi", b"MZ new runtime"), ("OpenCanopy.efi", b"MZ new canopy"), (START_FILE, b"MZ new start")].map(|(path, bytes)| NewFile { path: path.into(), bytes: bytes.to_vec() }).to_vec();
    assert_eq!(editor.update_opencore(vec![NewFile { path: "OpenCore.efi".into(), bytes: b"MZ another one".to_vec() }]), Err(EditError::WrongFile));
    assert!(!editor.is_changed());
    editor.update_opencore(files()).unwrap();
    assert_eq!((editor.version(), editor.newer()), (Some("1.0.8"), None));
    assert!(!ids(&editor).iter().any(|id| id.starts_with("keys:")), "{:?}", ids(&editor));
    let drivers = [0, 1, 2].map(|index| {
        let on = matches!(editor.get(&steps(&at(&format!("UEFI/Drivers/{index}/Enabled")))).map(Entry::value), Some(Value::Bool(true)));
        (word(&editor, &format!("UEFI/Drivers/{index}/Path")).unwrap(), on)
    });
    assert_eq!(drivers, [("OpenRuntime.efi", true), ("OpenHfsPlus.efi", false), ("AudioDxe.efi", true)].map(|(name, on)| (name.to_owned(), on)));
    assert_eq!(word(&editor, "NVRAM/Add/7C436110-AB2A-4BBB-A880-FE41995C9F82/boot-args").as_deref(), Some("-v keepsyms=1"));
    let puts: Vec<_> = editor.changed_files().puts.into_iter().map(|(name, _)| name).collect();
    assert!(puts.iter().any(|name| name.ends_with("BOOT/BOOTx64.efi")) && puts.iter().any(|name| name.ends_with("OpenRuntime.efi")) && !puts.iter().any(|name| name.ends_with("OpenCanopy.efi")), "{puts:?}");
    // One step back, and everything is as before.
    assert!(editor.undo() && !editor.is_changed() && editor.newer().is_some());
    assert!(editor.redo() && editor.version() == Some("1.0.8"));
    Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
    editor.saved();
    assert_eq!((editor.version(), world.open().version()), (Some("1.0.8"), Some("1.0.8")));

    // The start program of Windows stays, and nothing is offered for what is not certain.
    put(&world.root(), "EFI/OC/OpenCore.efi", &program(b"REL", [1, 0, 7]));
    put(&world.root(), "EFI/BOOT/BOOTx64.efi", &start_of("bootmgfw.efi"));
    let mut editor = world.open();
    editor.update_opencore(files()).unwrap();
    assert!(!editor.changed_files().puts.iter().any(|(name, _)| name.ends_with("BOOT/BOOTx64.efi")));
    for version in [[1, 0, 8], [1, 1, 0], [0, 5, 9]] {
        put(&world.root(), "EFI/OC/OpenCore.efi", &program(b"REL", version));
        let editor = world.open();
        assert!(editor.newer().is_none() && ids(&editor).contains(&"version".to_owned()), "{version:?}");
    }
}

/// Real files of older versions, unpacked by hand: `HACKBOOK_OLD` is a folder with one folder for each.
/// Leaves the new settings beside them for the check program of OpenCore.
#[test]
#[ignore = "needs downloads of older versions"]
fn settings_of_real_older_versions_fit_the_new_one() {
    let known = Known { opencore: vec![KnownOpenCore { hash: place::file_hash(OPENCORE_FILE, b"MZ new"), version: "1.0.8".into(), logs: false }], ..Known::default() };
    for folder in fs::read_dir(std::env::var("HACKBOOK_OLD").unwrap()).unwrap() {
        let folder = folder.unwrap().path();
        let mut editor = Editor::open(&RealHost, find(&RealHost, &folder).unwrap(), known.clone()).unwrap();
        let newer = editor.newer().unwrap_or_else(|| panic!("no version in {folder:?}"));
        editor.update_opencore(vec![NewFile { path: OPENCORE_FILE.into(), bytes: b"MZ new".to_vec() }]).unwrap();
        println!("{} is {} {}: {} changes, left {:?}", folder.display(), newer.from, if newer.logs { "with logs" } else { "" }, editor.changes().len(), newer.left);
        fs::write(folder.join("new.plist"), editor.config()).unwrap();
    }
}

#[test]
fn copies_say_what_came_after_them() {
    let world = good();
    let folder = world.copies();
    let copies = Copies::new(&RealHost, &folder);
    let mut editor = edited(&world);
    copies.first(&editor.spot, "The first files").unwrap();
    copies.first(&editor.spot, "The first files").unwrap();
    copies.save_as(&editor, Some("Before the change for sleep")).unwrap();
    editor.saved();
    on(&mut editor, "Misc/Boot/ShowPicker", true);
    copies.save(&editor).unwrap();
    let reasons: Vec<_> = copies.list(&editor.spot).into_iter().map(|copy| copy.reason).collect();
    assert_eq!(reasons, [None, Some("Before the change for sleep".into()), Some("The first files".into())]);
}

/// The stick gets the files of the drive. What belongs to other systems stays on it.
#[test]
fn the_files_of_one_place_go_to_another() {
    let (drive, stick) = (good(), good());
    let folder = stick.copies();
    let copies = Copies::new(&RealHost, &folder);
    let before = stick.files();
    let editor = edited(&drive);
    copies.save(&editor).unwrap();
    let (from, to) = (&editor.spot, stick.open().spot);
    assert!(!copies.same(from, &to));
    copies.over(from, &to, Goal::Stick, "Before the files of the drive").unwrap();
    assert!(copies.same(from, &to));
    let after = stick.files();
    assert_eq!(after["EFI/OC/config.plist"], drive.files()["EFI/OC/config.plist"]);
    assert!(before.iter().filter(|(file, _)| file.contains("Microsoft") || file.contains("other")).all(|(file, bytes)| after.get(file) == Some(bytes)));
    assert!(!after.contains_key("EFI/OC/ACPI/SSDT-EC.aml"));
    let back = &copies.list(&to)[0];
    assert_eq!(back.reason.as_deref(), Some("Before the files of the drive"));
    copies.restore(&to, &back.id).unwrap();
    assert_eq!(stick.files()["EFI/OC/config.plist"], before["EFI/OC/config.plist"]);

    // Only a drive puts OpenCore in front of Windows, and it goes on with that. The stick never begins with it.
    let first = |spot: &Spot| {
        let editor = Editor::open(&RealHost, spot.clone(), Known::default()).unwrap();
        (editor.text("Misc/Boot/LauncherOption").unwrap(), editor.is_switched_on("UEFI/Quirks/RequestBootVarRouting"))
    };
    let mut editor = Editor::open(&RealHost, to.clone(), Known::default()).unwrap();
    on(&mut editor, "UEFI/Quirks/RequestBootVarRouting", false);
    copies.save(&editor).unwrap();
    let mut editor = Editor::open(&RealHost, from.clone(), Known::default()).unwrap();
    change(&mut editor, Edit::Set { path: at("Misc/Boot/LauncherOption"), to: To::Text("Full".into()) });
    on(&mut editor, "UEFI/Quirks/RequestBootVarRouting", true);
    copies.save(&editor).unwrap();
    assert!(first(from) == ("Full".into(), Some(true)) && first(&to) != first(from));
    copies.over(from, &to, Goal::Stick, "Before the files of the drive").unwrap();
    assert!(copies.same(from, &to) && copies.same(&to, from) && first(&to) == ("Disabled".into(), Some(false)));
    copies.over(&to, from, Goal::Drive, "Before the files of the stick").unwrap();
    assert_eq!(first(from), ("Full".into(), Some(true)));

    // The settings of the stick are damaged and can't say what they had. It still never puts itself in front.
    fs::write(to.efi.join(&to.config), "damaged").unwrap();
    copies.over(from, &to, Goal::Stick, "Before the files of the drive").unwrap();
    assert!(first(&to).0 == "Disabled" && copies.same(from, &to));

    // And all of them into a new folder.
    let out = stick.root().join("out");
    fs::create_dir(&out).unwrap();
    copies.export(from, &out).unwrap();
    assert!(copies.same(from, &find(&RealHost, &out).unwrap()));
    assert!(copies.export(from, &out).is_err(), "nothing is replaced");
}

/// The settings as macOS writes them after a change of one number: names in the order of the alphabet, other spaces and line
/// ends, no comments, and only the short form of an empty text.
fn as_macos_writes(config: &[u8]) -> Vec<u8> {
    fn write(entry: Entry<'_>, deep: usize, out: &mut String) {
        let line = |out: &mut String, deep: usize| {
            out.push_str("\r\n");
            out.push_str(&"  ".repeat(deep));
        };
        match entry.kind() {
            Kind::Dict => {
                out.push_str("<dict>");
                for (key, item) in entry.keys().zip(entry.items()).collect::<BTreeMap<_, _>>() {
                    line(out, deep + 1);
                    out.push_str(&format!("<key>{}</key>", key.replace('&', "&amp;").replace('<', "&lt;")));
                    line(out, deep + 1);
                    write(item, deep + 1, out);
                }
                line(out, deep);
                out.push_str("</dict>");
            }
            Kind::Array => {
                out.push_str("<array>");
                for item in entry.items() {
                    line(out, deep + 1);
                    write(item, deep + 1, out);
                }
                line(out, deep);
                out.push_str("</array>");
            }
            Kind::Bool => out.push_str(&format!("<{}/>", entry.raw())),
            Kind::Data => out.push_str(&format!("<data>\r\n{}\r\n</data>", entry.raw())),
            Kind::Integer => out.push_str(&format!("<integer>{}</integer>", entry.raw())),
            Kind::Text if entry.raw().is_empty() => out.push_str("<string/>"),
            _ => out.push_str(&format!("<string>{}</string>", entry.raw())),
        }
    }
    let mut out = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<plist version=\"1.0\">\r\n".to_owned();
    write(Document::read(config.to_vec()).unwrap().root(), 0, &mut out);
    (out + "\r\n</plist>").into_bytes()
}

/// Startup files with this wait in the start menu and this place for the log.
fn waiting(wait: i64, target: i64) -> World {
    let mut config = good_config();
    set(&mut config, "Misc/Boot/Timeout", Base::Integer(wait));
    set(&mut config, "Misc/Debug/Target", Base::Integer(target));
    World::new(&config)
}

fn wait_and_log(world: &World) -> (Option<i64>, Option<i64>) {
    let editor = world.open();
    (editor.number("Misc/Boot/Timeout"), editor.number("Misc/Debug/Target"))
}

const CONFIG: &str = "EFI/OC/config.plist";

/// The menu of a stick waits for ever and it keeps a log. On a drive both would be wrong.
#[test]
fn the_wait_and_the_log_fit_the_place() {
    let numbers = |(wait, target)| (Some(wait), Some(target));
    for (goal, from, then) in [
        (Goal::Drive, (0, 67), (20, 3)), (Goal::Stick, (20, 3), (0, 67)),
        // Each one for itself, and what the person has chosen stays.
        (Goal::Drive, (5, 67), (5, 3)), (Goal::Drive, (0, 65), (20, 65)), (Goal::Stick, (5, 3), (5, 67)), (Goal::Stick, (20, 0), (0, 0)),
        (Goal::Drive, (20, 3), (20, 3)), (Goal::Stick, (0, 67), (0, 67)), (Goal::Drive, (5, 65), (5, 65)),
    ] {
        let (source, there) = (waiting(from.0, from.1), waiting(7, 1));
        put(&source.root(), "EFI/OC/Drivers/New.efi", b"MZ new");
        let folder = there.copies();
        let copies = Copies::new(&RealHost, &folder);
        let (one, other, before) = (source.open().spot, there.open().spot, there.files());
        assert!(!copies.same(&one, &other));
        copies.over(&one, &other, goal, "Before").unwrap();
        assert_eq!((wait_and_log(&there), wait_and_log(&source)), (numbers(then), numbers(from)), "{goal:?} {from:?}");
        assert!(copies.same(&one, &other) && copies.same(&other, &one));
        // Nothing else is another one.
        let lines = |world: &World| String::from_utf8(world.files()[CONFIG].clone()).unwrap().lines().map(str::to_owned).collect::<Vec<_>>();
        let changed = lines(&source).iter().zip(lines(&there)).filter(|(old, new)| *old != new).count();
        assert_eq!((lines(&source).len(), changed), (lines(&there).len(), usize::from(from.0 != then.0) + usize::from(from.1 != then.1)));

        // An earlier version comes back as it was, with its own numbers, and a copy elsewhere is exact too.
        let adjusted = there.files();
        let first = copies.list(&other)[0].id.clone();
        copies.restore(&other, &first).unwrap();
        assert_eq!(there.files(), before);
        let last = copies.list(&other)[0].id.clone();
        copies.restore(&other, &last).unwrap();
        assert_eq!(there.files(), adjusted);
        let out = there.temp.0.join("out");
        fs::create_dir(&out).unwrap();
        copies.export(&one, &out).unwrap();
        assert_eq!(fs::read(out.join(CONFIG)).unwrap(), source.files()[CONFIG]);
    }
}

/// The file on the stick copies with macOS, which writes the settings anew.
#[test]
fn only_the_two_numbers_of_the_place_make_no_difference() {
    let (stick, drive) = (waiting(0, 67), waiting(20, 3));
    let folder = stick.copies();
    let copies = Copies::new(&RealHost, &folder);
    let (one, other) = (stick.open().spot, drive.open().spot);
    let same = || {
        assert_eq!(copies.same(&one, &other), copies.same(&other, &one));
        copies.same(&one, &other)
    };
    assert!(same());
    let mine = drive.files()[CONFIG].clone();
    let anew = as_macos_writes(&mine);
    assert!(anew != mine);
    put(&drive.root(), CONFIG, &anew);
    assert!(same());
    // From there back to the stick.
    copies.over(&other, &one, Goal::Stick, "Before").unwrap();
    assert!(same() && wait_and_log(&stick) == (Some(0), Some(67)));

    // Everything else counts, also after macOS has written it.
    let config = |change: &dyn Fn(&mut Base)| {
        let mut config = good_config();
        set(&mut config, "Misc/Boot/Timeout", Base::Integer(20));
        set(&mut config, "Misc/Debug/Target", Base::Integer(3));
        change(&mut config);
        as_macos_writes(&write(&config).unwrap())
    };
    let others: [&dyn Fn(&mut Base); 8] = [
        &|config| set(config, "Misc/Boot/Timeout", Base::Integer(5)),
        &|config| set(config, "Misc/Debug/Target", Base::Integer(65)),
        &|config| set(config, "Misc/Boot/Timeout", Base::Text("20".into())),
        &|config| set(config, "Misc/Debug/DisplayLevel", Base::Integer(1)),
        &|config| set(config, "Misc/Boot/NewName", Base::Bool(true)),
        &|config| set(config, "UEFI/Drivers", Base::Array(vec![efi_driver("OpenHfsPlus.efi"), efi_driver("OpenRuntime.efi")])),
        &|config| set(config, "Kernel/Add", Base::Array(vec![listed("Lilu", true)])),
        &|config| set(config, &format!("NVRAM/Add/{APPLE_NVRAM}/boot-args"), Base::Text("-v".into())),
    ];
    put(&drive.root(), CONFIG, &config(&|_| {}));
    assert!(same());
    for (index, change) in others.iter().enumerate() {
        put(&drive.root(), CONFIG, &config(change));
        assert!(!same(), "{index}");
    }
    // Other files count byte for byte, also if they are lists like the settings.
    put(&drive.root(), CONFIG, &anew);
    let list = "EFI/OC/Kexts/Lilu.kext/Contents/Info.plist";
    let spaces = [drive.files()[list].as_slice(), b"\n"].concat();
    put(&drive.root(), list, &spaces);
    assert!(!same());
}

/// The Finder leaves its own files where somebody has looked. They start nothing.
#[test]
fn files_of_the_finder_make_no_difference() {
    let (stick, drive) = (waiting(0, 67), waiting(20, 3));
    let folder = stick.copies();
    let copies = Copies::new(&RealHost, &folder);
    let [one, other] = [&stick, &drive].map(|world| world.open().spot);
    for file in [".DS_Store", "._config.plist", "Kexts/._Lilu.kext", "Kexts/Lilu.kext/.DS_Store"] {
        put(&drive.root(), &format!("EFI/OC/{file}"), b"of macOS");
        assert!(copies.same(&one, &other) && copies.same(&other, &one), "{file}");
    }
    // Any other file counts.
    put(&drive.root(), "EFI/OC/Kexts/.DS_Store.kext", b"else");
    assert!(!copies.same(&one, &other) && !copies.same(&other, &one));
}

/// OpenCore without logs goes to the stick too, and it writes only mistakes, whatever the settings say.
#[test]
fn it_is_known_before_which_log_the_stick_gets() {
    let without = |editor: &mut Editor| editor.use_logs(false, vec![NewFile { path: OPENCORE_FILE.into(), bytes: b"MZ without logs".to_vec() }]).unwrap();
    let target = |editor: &mut Editor, to: &str| change(editor, Edit::Set { path: at("Misc/Debug/Target"), to: To::Text(to.into()) });
    let cases: [(&dyn Fn(&mut Editor), StartLogs); 5] = [
        (&|_| {}, StartLogs::Full),
        (&|editor| target(editor, "3"), StartLogs::Full),
        (&|editor| without(editor), StartLogs::Mistakes),
        // Chosen in the editor, so it stays.
        (&|editor| target(editor, "0"), StartLogs::Off),
        (&|editor| target(editor, "65"), StartLogs::Full),
    ];
    for (index, (choose, logs)) in cases.into_iter().enumerate() {
        let (drive, stick) = (good(), good());
        let folder = drive.copies();
        let copies = Copies::new(&RealHost, &folder);
        let mut editor = drive.open();
        choose(&mut editor);
        copies.save(&editor).unwrap();
        assert_eq!(drive.open().start_logs_on_stick(), logs, "{index}");
        copies.over(&editor.spot, &stick.open().spot, Goal::Stick, "Before").unwrap();
        assert_eq!(stick.open().start_logs(), logs, "{index}");
    }
    // Nothing is changed below a seal.
    let (drive, stick) = (waiting(20, 3), good());
    put(&drive.root(), "EFI/OC/vault.plist", b"seal");
    let folder = drive.copies();
    let editor = Editor::open(&RealHost, find(&RealHost, &drive.root()).unwrap(), Known::default()).unwrap();
    Copies::new(&RealHost, &folder).over(&editor.spot, &stick.open().spot, Goal::Stick, "Before").unwrap();
    assert_eq!((editor.start_logs_on_stick(), wait_and_log(&stick)), (StartLogs::Off, (Some(20), Some(3))));
}

/// Settings that Hackbook can't read or change go to the other place as they are.
#[test]
fn settings_that_nobody_can_adjust_are_copied_as_they_are() {
    let text = String::from_utf8(waiting(0, 67).files()[CONFIG].clone()).unwrap();
    let twice = text.replacen("<key>Timeout</key>", "<key>Timeout</key>\n<integer>0</integer>\n<key>Timeout</key>", 1);
    let no_number = text.replacen("<key>Timeout</key>", "<key>TimeOut</key>", 1).replacen("<integer>67</integer>", "<integer>6 7</integer>", 1);
    for config in [b"damaged".to_vec(), Vec::new(), text.as_bytes()[..text.len() / 2].to_vec(), twice.into_bytes(), no_number.into_bytes()] {
        for goal in [Goal::Drive, Goal::Stick] {
            let (stick, drive) = (waiting(0, 67), waiting(20, 3));
            let folder = drive.copies();
            let copies = Copies::new(&RealHost, &folder);
            put(&stick.root(), CONFIG, &config);
            let [one, other] = [&stick, &drive].map(|world| find(&RealHost, &world.root()).unwrap());
            assert!(!copies.same(&one, &other) && !copies.same(&other, &one));
            copies.over(&one, &other, goal, "Before").unwrap();
            assert_eq!(drive.files()[CONFIG], config);
            assert!(copies.same(&one, &other));
        }
    }
    // Damaged ones at the goal, or none, don't keep the new ones from being right.
    for damaged in [Some("damaged"), None] {
        let (stick, drive) = (waiting(0, 67), waiting(20, 3));
        let folder = drive.copies();
        let other = drive.open().spot;
        match damaged {
            Some(text) => put(&drive.root(), CONFIG, text.as_bytes()),
            None => fs::remove_file(drive.root().join(CONFIG)).unwrap(),
        }
        Copies::new(&RealHost, &folder).over(&stick.open().spot, &other, Goal::Drive, "Before").unwrap();
        assert_eq!(wait_and_log(&drive), (Some(20), Some(3)));
    }
    // OpenCore stops if the settings don't fit their seal.
    let (stick, drive) = (waiting(0, 67), waiting(20, 3));
    put(&stick.root(), "EFI/OC/vault.plist", b"seal");
    let folder = drive.copies();
    let copies = Copies::new(&RealHost, &folder);
    let one = find(&RealHost, &stick.root()).unwrap();
    copies.over(&one, &drive.open().spot, Goal::Drive, "Before").unwrap();
    assert_eq!(drive.files()[CONFIG], stick.files()[CONFIG]);
    // So such numbers do not count as the same either, and Hackbook offers to copy the files once more.
    let there = find(&RealHost, &drive.root()).unwrap();
    assert!(copies.same(&one, &there));
    put(&drive.root(), CONFIG, &waiting(20, 3).files()[CONFIG]);
    assert!(!copies.same(&one, &there) && !copies.same(&there, &one));
}

/// The plug-in with `name` inside the driver `parent`.
fn plug_in(parent: &str, name: &str) -> NewFile {
    NewFile { path: format!("{parent}.kext/Contents/PlugIns/{name}.kext/Contents/Info.plist"), bytes: info(&format!("test.{name}"), "1", None, &[]) }
}

/// The rows of the drivers: file, whether it is on, first and last system core.
fn rows(editor: &Editor) -> Vec<(String, bool, String, String)> {
    let word = |path: &[Step], key: &str| editor.text_in(path, key).rsplit('/').next().unwrap_or_default().to_owned();
    editor.items("Kernel/Add").iter().map(|(path, _)| (word(path, "BundlePath"), editor.is_on(path), word(path, "MinKernel"), word(path, "MaxKernel"))).collect()
}

fn known_kext(name: &str, min: &str, max: &str) -> KnownDriver {
    KnownDriver { list: List::Kexts, file: format!("{name}.kext"), name: name.into(), version: "1".into(), note: String::new(), component: name.into(), min: min.into(), max: max.into() }
}

/// One of them blocks Apple's own Wi-Fi driver from macOS Big Sur on.
#[test]
fn plug_ins_that_do_harm_are_listed_but_off() {
    let row = |name: &str, on: bool, max: &str| (format!("{name}.kext"), on, String::new(), max.to_owned());
    let files = || [kext("AirportBrcmFixup", "as.lvs1974.AirportBrcmFixup", "1", &[LILU]), vec![plug_in("AirportBrcmFixup", "AirPortBrcm4360_Injector"), plug_in("AirportBrcmFixup", "AirPortBrcmNIC_Injector")]].concat();
    let mut editor = good().open();
    editor.add_known(&known_kext("AirportBrcmFixup", "", "24.99.99"), files()).unwrap();
    assert_eq!(rows(&editor)[2..], [row("AirportBrcmFixup", true, "24.99.99"), row("AirPortBrcm4360_Injector", false, "19.99.99"), row("AirPortBrcmNIC_Injector", true, "24.99.99")]);
    // The same from a folder of this computer.
    let mut editor = good().open();
    editor.add(List::Kexts, files(), None).unwrap();
    assert_eq!(rows(&editor)[2..], [row("AirportBrcmFixup", true, ""), row("AirPortBrcm4360_Injector", false, "19.99.99"), row("AirPortBrcmNIC_Injector", true, "")]);
}

/// The table of the drivers and the editor have to name the same plug-ins.
#[test]
fn the_plug_ins_that_do_harm_are_those_of_our_table() {
    let table: serde_json::Value = serde_json::from_str(include_str!("../../kexts/data/kexts.json")).unwrap();
    let list = |value: &serde_json::Value, key: &str| value[key].as_array().unwrap().clone();
    let bundles = list(&table, "kexts").iter().flat_map(|row| list(row, "builds")).flat_map(|build| list(&build, "bundles")).collect::<Vec<_>>();
    let mut never: Vec<&str> = bundles.iter().filter(|bundle| bundle["use"] == "never").map(|bundle| bundle["path"].as_str().unwrap()).filter(|path| !path.ends_with("/VoodooInput.kext")).collect();
    never.sort_unstable();
    never.dedup();
    let mut here = edit::LEFT_OUT.map(|(path, _)| path);
    here.sort_unstable();
    assert_eq!(never, here);
}

/// Nobody knows why a file was not in the list. A table of another PC or a driver for the saved settings can stop the start.
#[test]
fn files_that_were_not_listed_are_added_switched_off() {
    let world = good();
    put(&world.root(), "EFI/OC/Drivers/OpenVariableRuntimeDxe.efi", b"MZ variables");
    put(&world.root(), "EFI/OC/ACPI/DSDT.aml", &[b"DSDT".as_slice(), &[7; 60]].concat());
    let injector = [("IntelBluetoothInjector", "test.intel"), ("Several", "test.several"), ("Unknown", "test.unknown")];
    injector.iter().flat_map(|(name, id)| kext(name, id, "1", &[])).for_each(|file| put(&world.root(), &format!("EFI/OC/Kexts/{}", file.path), &file.bytes));
    let mut editor = world.open();
    // Two versions of one driver for different systems: which one is in the folder is not clear.
    editor.known.drivers.extend([known_kext("IntelBluetoothInjector", "", "20.99.99"), known_kext("Several", "", "20.99.99"), known_kext("Several", "21.0.0", "")]);
    assert_eq!(ids(&editor), ["extra:Kexts", "extra:ACPI", "extra:Drivers"]);
    assert!(editor.findings().iter().all(|finding| finding.text.contains("switched off")));
    for folder in ["Kexts", "ACPI", "Drivers"] {
        change(&mut editor, Edit::Fix { id: format!("extra:{folder}") });
    }
    assert_eq!(ids(&editor), Vec::<String>::new());
    assert_eq!(word(&editor, "ACPI/Add/1/Path").as_deref(), Some("DSDT.aml"));
    let off = |place: &str| !editor.is_on(&steps(&at(place)));
    assert!(off("ACPI/Add/1") && word(&editor, "UEFI/Drivers/2/Path").as_deref() == Some("OpenVariableRuntimeDxe.efi") && off("UEFI/Drivers/2"));
    let row = |name: &str, max: &str| (format!("{name}.kext"), false, String::new(), max.to_owned());
    assert_eq!(rows(&editor)[2..], [row("IntelBluetoothInjector", "20.99.99"), row("Several", ""), row("Unknown", "")]);
}

/// OpenCore does not use an entry without its switch.
#[test]
fn an_entry_without_a_switch_stays_off() {
    const PLACES: [&str; 3] = ["ACPI/Add", "Kernel/Add", "UEFI/Drivers"];
    let with = |switch: Option<&str>| {
        let mut config = good_config();
        for (place, mut entry) in PLACES.into_iter().zip([entry("ACPI/Add", &[("Path", Base::Text("SSDT-EC.aml".into()))]), listed("Lilu", true), efi_driver("OpenRuntime.efi")]) {
            match switch {
                Some(text) => set(&mut entry, "Enabled", Base::Text(text.into())),
                None => { dict(&mut entry).remove("Enabled"); }
            }
            set(&mut config, place, Base::Array(vec![entry]));
        }
        World::new(&config)
    };
    let switches = |editor: &Editor| PLACES.map(|place| editor.get(&steps(&at(&format!("{place}/0/Enabled")))).map(Entry::value));
    for (switch, id, on) in [(None, "keys:missing", false), (Some("maybe"), "keys:type", false), (Some("true"), "keys:type", true)] {
        let mut editor = with(switch).open();
        change(&mut editor, Edit::Fix { id: id.into() });
        assert_eq!(switches(&editor), PLACES.map(|_| Some(Value::Bool(on))), "{switch:?}");
    }
    let mut editor = with(None).open();
    change(&mut editor, Edit::AddUsual { path: at("Kernel/Add/0/Enabled") });
    assert_eq!(switches(&editor)[1], Some(Value::Bool(false)));

    // An update of OpenCore does the same by itself.
    let world = with(None);
    put(&world.root(), "EFI/OC/OpenCore.efi", &crate::opencore::tests::program(b"REL", [1, 0, 7]));
    let mut editor = world.open();
    editor.update_opencore(vec![NewFile { path: OPENCORE_FILE.into(), bytes: b"MZ OpenCore".to_vec() }]).unwrap();
    assert_eq!(switches(&editor), PLACES.map(|_| Some(Value::Bool(false))));

    // Something else in the place of a whole entry.
    let mut config = good_config();
    set(&mut config, "Kernel/Add", Base::Array(vec![Base::Bool(true)]));
    let mut editor = World::new(&config).open();
    change(&mut editor, Edit::Fix { id: "keys:type".into() });
    assert_eq!(switches(&editor)[1], Some(Value::Bool(false)));
}

/// Without "Fill in from the Mac model", OpenCore reads the model from another group.
#[test]
fn the_mac_model_is_read_where_opencore_reads_it() {
    let with = |automatic: bool, generic: &str, own: &str| {
        let mut config = good_config();
        set(&mut config, "PlatformInfo/Automatic", Base::Bool(automatic));
        set(&mut config, "PlatformInfo/Generic", edit::base(&way("PlatformInfo/Generic")).unwrap().clone());
        set(&mut config, "PlatformInfo/Generic/SystemProductName", Base::Text(generic.into()));
        set(&mut config, "PlatformInfo/SMBIOS/SystemProductName", Base::Text(own.into()));
        config
    };
    for (automatic, generic, own, found, model) in [
        (false, "", "iMac20,1", vec![], Some("iMac20,1")),
        (false, "iMac19,1", "iMac20,1", vec![], Some("iMac20,1")),
        (false, "iMac19,1", "", vec!["model"], None),
        (true, "", "iMac20,1", vec!["model"], None),
        (true, "iMac19,1", "iMac20,1", vec!["serial"], Some("iMac19,1")),
    ] {
        let editor = World::new(&with(automatic, generic, own)).open();
        assert_eq!((ids(&editor), editor.status().model.as_deref()), (found.into_iter().map(str::to_owned).collect(), model), "{automatic} {generic} {own}");
        editor.findings().iter().for_each(|finding| drop(editor.page(&finding.open, false)));
    }

    // The map of the USB ports follows the model that counts.
    let mut config = with(false, "iMac19,1", "iMac20,1");
    let world = good();
    with_map(&mut config, &world.root(), &port_map("AppleUSBHostMergeProperties", Some("iMac19,1"), true));
    put(&world.root(), "EFI/OC/config.plist", &write(&config).unwrap());
    let mut editor = world.open();
    assert_eq!(ids(&editor), ["usb:model"]);
    change(&mut editor, Edit::Fix { id: "usb:model".into() });
    assert_eq!(ids(&editor), Vec::<String>::new());
    to(&mut editor, "PlatformInfo/SMBIOS/SystemProductName", "MacPro7,1").unwrap();
    assert_eq!(ids(&editor), Vec::<String>::new());
}

/// Only the sound depends on it, so nobody may read that the PC will not start.
#[test]
fn the_order_for_the_sound_is_only_a_tip() {
    let world = good();
    for (name, id) in [("NootedRed", "org.ChefKiss.NootedRed"), ("AppleALC", "as.vit9696.AppleALC")] {
        kext(name, id, "1", &[LILU]).iter().for_each(|file| put(&world.root(), &format!("EFI/OC/Kexts/{}", file.path), &file.bytes));
    }
    for (order, id, level) in [(["Lilu", "AppleALC", "NootedRed"], "sound", Level::Advice), (["AppleALC", "Lilu", "NootedRed"], "order", Level::Stop)] {
        let mut config = good_config();
        set(&mut config, "Kernel/Add", Base::Array(order.map(|name| listed(name, true)).into_iter().chain([listed("WhateverGreen", false)]).collect()));
        put(&world.root(), "EFI/OC/config.plist", &write(&config).unwrap());
        let mut editor = world.open();
        assert_eq!(editor.findings().iter().map(|finding| (finding.id.as_str(), finding.level)).collect::<Vec<_>>(), [(id, level)]);
        // Both repairs give the whole order.
        change(&mut editor, Edit::Fix { id: id.into() });
        assert_eq!(edit::entries(&editor.now.doc, List::Kexts)[..3], ["Lilu.kext", "NootedRed.kext", "AppleALC.kext"]);
    }
}

/// OpenCore skips an entry without the path of `Info.plist`. Many drivers have no program, and that is fine.
#[test]
fn empty_paths_of_a_driver_are_filled_in() {
    let world = good();
    let mut config = good_config();
    put(&world.root(), "EFI/OC/Kexts/Plain.kext/Contents/Info.plist", &info("test.plain", "1", None, &[]));
    let entry = |name: &str, program: &str, plist: &str| {
        let mut entry = listed(name, true);
        set(&mut entry, "ExecutablePath", Base::Text(program.into()));
        set(&mut entry, "PlistPath", Base::Text(plist.into()));
        entry
    };
    set(&mut config, "Kernel/Add", Base::Array(vec![entry("Lilu", "", ""), entry("WhateverGreen", "", "Contents/Info.plist"), entry("Plain", "", "Contents/Info.plist")]));
    put(&world.root(), "EFI/OC/config.plist", &write(&config).unwrap());
    let mut editor = world.open();
    let found = editor.findings();
    assert_eq!((found.len(), found[0].id.as_str(), found[0].level, found[0].title.as_str()), (1, "blank", Level::Problem, "Lilu and WhateverGreen are not used"));
    change(&mut editor, Edit::Fix { id: "blank".into() });
    assert_eq!(ids(&editor), Vec::<String>::new());
    let paths = |index: usize| ["ExecutablePath", "PlistPath"].map(|key| word(&editor, &format!("Kernel/Add/{index}/{key}")).unwrap());
    assert_eq!((paths(0), paths(1), paths(2)), (["Contents/MacOS/Lilu", "Contents/Info.plist"].map(str::to_owned), ["Contents/MacOS/WhateverGreen", "Contents/Info.plist"].map(str::to_owned), ["", "Contents/Info.plist"].map(str::to_owned)));
}

/// The repair for a PC that wakes up by itself. `mark` tells one table from another.
fn sleep_repair(mark: u8) -> AcpiPlan {
    let code = [&b"GPRW XPRW UPRW YPRW"[..], &[mark]].concat();
    let bytes = [b"SSDT", &(36 + code.len() as u32).to_le_bytes()[..], &[0; 28], &code].concat();
    let table = GeneratedTable { file_name: "SSDT-PRW.aml".parse().unwrap(), comment: "Sleep".into(), bytes: bytes.into() };
    let patch = |find: &[u8], replace: &[u8]| AcpiPatch { comment: "Sleep".into(), find: find.to_vec().into(), replace: replace.to_vec().into(), count: 1, base: Some("\\_SB".parse().unwrap()), ..AcpiPatch::default() };
    AcpiPlan { tables: vec![table], patches: vec![patch(b"GPRW\x02", b"XPRW\x02"), patch(b"UPRW\x02", b"YPRW\x02")], ..AcpiPlan::default() }
}

const PRW: &str = "EFI/OC/ACPI/SSDT-PRW.aml";

/// Files as Hackbook builds them: another patch that is on, and the repair, whose entries are on or off as in `on`.
fn with_sleep_repair(on: [bool; 3]) -> World {
    let plan = sleep_repair(1);
    let mut config = good_config();
    let table = |name: &str, on: bool| entry("ACPI/Add", &[("Path", Base::Text(name.into())), ("Enabled", Base::Bool(on))]);
    let patch = |find: &[u8], replace: &[u8], on: bool| entry("ACPI/Patch", &[("Find", Base::Data(find.to_vec().into())), ("Replace", Base::Data(replace.to_vec().into())), ("Enabled", Base::Bool(on)), ("Base", Base::Text("\\_SB".into())), ("Count", Base::Integer(1)), ("Limit", Base::Integer(0)), ("Skip", Base::Integer(0)),
        ("Mask", Base::Data(vec![].into())), ("ReplaceMask", Base::Data(vec![].into())), ("OemTableId", Base::Data(vec![0; 8].into())), ("TableSignature", Base::Data(vec![0; 4].into())), ("TableLength", Base::Integer(0)), ("BaseSkip", Base::Integer(0)), ("Comment", Base::Text("Another comment".into()))]);
    set(&mut config, "ACPI/Add", Base::Array(vec![table("SSDT-EC.aml", true), table("SSDT-PRW.aml", on[0])]));
    let own = plan.patches.iter().zip(&on[1..]).map(|(one, on)| patch(&one.find.0, &one.replace.0, *on));
    set(&mut config, "ACPI/Patch", Base::Array([patch(b"_OSI", b"XOSI", true)].into_iter().chain(own).collect()));
    let world = World::new(&config);
    put(&world.root(), PRW, &plan.tables[0].bytes.0);
    world
}

fn switches(editor: &Editor) -> (Vec<bool>, Vec<bool>) {
    let on = |place: &str| editor.items(place).iter().map(|(entry, _)| editor.is_on(entry)).collect();
    (on("ACPI/Add"), on("ACPI/Patch"))
}

/// Nothing about it is a mistake, and no repair of something else switches it on.
#[test]
fn a_waiting_sleep_repair_alarms_nobody_and_stays_off() {
    let world = with_sleep_repair([false; 3]);
    let mut editor = world.open();
    assert!(matches!(editor.asleep(&RealHost), Asleep::Waiting(plan) if plan.tables[0].bytes == sleep_repair(1).tables[0].bytes && plan.patches.len() == 2));
    assert_eq!(ids(&editor), Vec::<String>::new());
    // A file that really is not in the list is still found, and only that one gets into it.
    put(&world.root(), "EFI/OC/ACPI/SSDT-NEW.aml", &sleep_repair(9).tables[0].bytes.0);
    editor = world.open();
    assert_eq!(ids(&editor), ["extra:ACPI"]);
    change(&mut editor, Edit::Fix { id: "extra:ACPI".into() });
    assert_eq!(switches(&editor), (vec![true, false, false], vec![true, false, false]));
    // An update of OpenCore repairs many settings, and the settings of a newer version are added. Neither touches this.
    put(&world.root(), "EFI/OC/OpenCore.efi", &crate::opencore::tests::program(b"REL", [1, 0, 7]));
    editor = world.open();
    change(&mut editor, Edit::Remove { path: at("ACPI/Quirks/ResetHwSig") });
    editor.update_opencore(vec![NewFile { path: OPENCORE_FILE.into(), bytes: b"MZ OpenCore".to_vec() }]).unwrap();
    assert!(editor.version() == Some("1.0.8") && editor.at("ACPI/Quirks/ResetHwSig").is_some());
    assert_eq!(switches(&editor), (vec![true, false], vec![true, false, false]));
    put(&world.root(), "EFI/OC/OpenCore.efi", b"MZ OpenCore");
    // Without its file there is nothing to complain about, but nothing to switch on either.
    fs::remove_file(world.root().join("EFI/OC/ACPI/SSDT-NEW.aml")).unwrap();
    fs::remove_file(world.root().join(PRW)).unwrap();
    let editor = world.open();
    assert_eq!((ids(&editor), editor.asleep(&RealHost)), (Vec::new(), Asleep::Unclear));
}

#[test]
fn a_waiting_sleep_repair_is_only_switched_on() {
    let world = with_sleep_repair([false; 3]);
    let before = world.files();
    let mut editor = world.open();
    editor.keep_asleep(&RealHost, &sleep_repair(1)).unwrap();
    assert_eq!(switches(&editor), (vec![true, true], vec![true, true, true]));
    assert!(matches!(editor.asleep(&RealHost), Asleep::InUse(_)));
    assert_eq!(ids(&editor), Vec::<String>::new());
    let folder = world.copies();
    let copies = Copies::new(&RealHost, &folder);
    copies.save(&editor).unwrap();
    // Three words are other ones, and nothing else.
    let mut after = world.files();
    let config = |files: &BTreeMap<String, Vec<u8>>| String::from_utf8(files["EFI/OC/config.plist"].clone()).unwrap();
    let (old, new) = (config(&before), config(&after));
    let other: Vec<_> = old.lines().zip(new.lines()).filter(|(old, new)| old != new).map(|(old, new)| (old.trim(), new.trim())).collect();
    assert_eq!((old.lines().count(), other), (new.lines().count(), vec![("<false/>", "<true/>"); 3]));
    after.insert("EFI/OC/config.plist".into(), before["EFI/OC/config.plist"].clone());
    assert_eq!(after, before);
    // Once more there is nothing to do, and the way back is exact.
    let mut again = world.open();
    again.keep_asleep(&RealHost, &sleep_repair(1)).unwrap();
    assert!(!again.is_changed());
    copies.restore(&editor.spot, &copies.list(&editor.spot)[0].id).unwrap();
    assert_eq!(world.files(), before);
}

/// Files from before version 1.5.0 have nothing of it. Others have one that was made from other tables.
#[test]
fn a_sleep_repair_comes_whole_and_only_once() {
    for (world, patches) in [(good(), 2), (with_sleep_repair([false; 3]), 3)] {
        let plan = sleep_repair(7);
        let mut editor = world.open();
        editor.keep_asleep(&RealHost, &plan).unwrap();
        editor.keep_asleep(&RealHost, &plan).unwrap();
        assert_eq!(switches(&editor), (vec![true; 2], vec![true; patches]));
        let Asleep::InUse(there) = editor.asleep(&RealHost) else { panic!() };
        assert!(there.tables[0].bytes == plan.tables[0].bytes && there.patches == plan.patches);
        assert!(editor.findings().iter().all(|finding| finding.level != Level::Stop));
        Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
        assert_eq!(world.files()[PRW], plan.tables[0].bytes.0);
    }
}

/// Table and patches do harm without each other. Hackbook only says so, and the repair of it switches all of them off.
#[test]
fn a_part_of_the_sleep_repair_is_not_touched() {
    for number in 1..7 {
        let world = with_sleep_repair([number & 1 != 0, number & 2 != 0, number & 4 != 0]);
        let mut editor = world.open();
        assert_eq!((editor.asleep(&RealHost), ids(&editor)), (Asleep::Unclear, vec!["sleep".to_owned()]), "{number}");
        assert!(editor.keep_asleep(&RealHost, &sleep_repair(1)).is_err() && !editor.is_changed());
        change(&mut editor, Edit::Fix { id: "sleep".into() });
        assert_eq!((switches(&editor), ids(&editor)), ((vec![true, false], vec![true, false, false]), Vec::new()));
        assert!(matches!(editor.asleep(&RealHost), Asleep::Waiting(_)));
    }
    // A patch is gone, is there twice, or belongs to the table of somebody else.
    for on in [true, false] {
        let world = with_sleep_repair([on; 3]);
        let mut editor = world.open();
        change(&mut editor, Edit::Remove { path: at("ACPI/Patch/2") });
        assert_eq!(editor.asleep(&RealHost), Asleep::Unclear);
        let world = with_sleep_repair([on; 3]);
        put(&world.root(), PRW, &[&b"SSDT"[..], &[0; 40], b"XPRW"].concat());
        assert_eq!(world.open().asleep(&RealHost), Asleep::Unclear);
        let world = with_sleep_repair([on; 3]);
        let mut editor = world.open();
        change(&mut editor, Edit::Set { path: at("ACPI/Add/1/Path"), to: To::Text("SSDT-GPRW.aml".into()) });
        assert_eq!(editor.asleep(&RealHost), Asleep::Unclear);
        assert!(editor.keep_asleep(&RealHost, &sleep_repair(1)).is_err());
    }
    // Files that can only be looked at.
    let world = with_sleep_repair([false; 3]);
    put(&world.root(), "EFI/OC/vault.plist", b"x");
    put(&world.root(), "EFI/OC/vault.sig", b"x");
    let mut editor = world.open();
    assert!(!editor.can_change() && editor.asleep(&RealHost) == Asleep::Unclear);
    assert_eq!(editor.keep_asleep(&RealHost, &sleep_repair(1)), Err(EditError::ReadOnly));
}

/// The names of the tables that the patches of the repair want.
fn wanted_tables(editor: &Editor) -> Vec<Vec<u8>> {
    let data = |path: &[Step], key: &str| match editor.get(&below(path, key)).unwrap().value() {
        Value::Data(bytes) => bytes.to_vec(),
        _ => panic!("no data"),
    };
    editor.items("ACPI/Patch").into_iter().filter(|(path, _)| data(path, "Find").windows(3).any(|part| part == b"PRW")).map(|(path, _)| data(&path, "OemTableId")).collect()
}

/// With `NormalizeHeaders`, OpenCore changes the names of the tables first. The table must never be in use while its patches
/// find nothing, so they get the new names in the same step.
#[test]
fn a_sleep_repair_finds_its_tables_after_the_names_were_cleaned() {
    const NAME: [u8; 8] = *b"CBX3   \0";
    let named = |name: [u8; 8]| {
        let mut plan = sleep_repair(1);
        plan.patches.iter_mut().for_each(|patch| patch.table.oem_table_id = name);
        plan
    };
    let world = |waits: bool, cleans: bool| {
        let world = if waits { with_sleep_repair([false; 3]) } else { good() };
        let mut editor = world.open();
        let index = |number: usize| at(&format!("ACPI/Patch/{number}/OemTableId"));
        if waits {
            // The other patch has the same name, but it is on, so its own finding is about it.
            (0..3).for_each(|number| change(&mut editor, Edit::Set { path: index(number), to: To::Text("43 42 58 33 20 20 20 00".into()) }));
        }
        change(&mut editor, Edit::Set { path: at("ACPI/Quirks/NormalizeHeaders"), to: To::On(cleans) });
        if waits && cleans {
            assert_eq!(ids(&editor), ["headers"]);
            change(&mut editor, Edit::Fix { id: "headers".into() });
        }
        Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
        world
    };
    for waits in [true, false] {
        for cleans in [true, false] {
            let world = world(waits, cleans);
            let mut editor = world.open();
            assert_eq!(ids(&editor), Vec::<String>::new());
            if waits {
                assert_eq!(wanted_tables(&editor), [NAME; 2], "what waits stays as it was built");
                assert!(matches!(editor.asleep(&RealHost), Asleep::Waiting(plan) if plan.patches.iter().all(|patch| patch.table.oem_table_id == NAME)));
            }
            editor.keep_asleep(&RealHost, &named(NAME)).unwrap();
            assert!(matches!(editor.asleep(&RealHost), Asleep::InUse(_)) && editor.findings().iter().all(|finding| finding.id != "headers"));
            let right = if cleans { *b"CBX3   ?" } else { NAME };
            assert_eq!(wanted_tables(&editor), [right; 2], "{waits} {cleans}");
            // Once more there is nothing to do.
            let done = editor.config().to_vec();
            editor.keep_asleep(&RealHost, &named(NAME)).unwrap();
            assert_eq!(editor.config(), &done[..]);
        }
    }
    // The names come from the tables of a start with clean names. What waits here knows the real ones.
    let clean = named(*b"CBX3   ?");
    let (waits, nothing) = (world(true, false), world(false, false));
    let mut editor = waits.open();
    editor.keep_asleep(&RealHost, &clean).unwrap();
    assert_eq!(wanted_tables(&editor), [NAME; 2]);
    let mut editor = nothing.open();
    assert!(editor.keep_asleep(&RealHost, &clean).is_err() && !editor.is_changed());
    // A name of zeros stands for every table, also after the names were cleaned.
    let world = with_sleep_repair([false; 3]);
    let mut editor = world.open();
    change(&mut editor, Edit::Set { path: at("ACPI/Quirks/NormalizeHeaders"), to: To::On(true) });
    editor.keep_asleep(&RealHost, &sleep_repair(1)).unwrap();
    assert_eq!(wanted_tables(&editor), [[0; 8]; 2]);
}

/// Files from elsewhere can list a patch that their table does not need. While it is off, nothing is missing.
#[test]
fn a_sleep_repair_is_whole_without_what_its_table_does_not_need() {
    const ONLY_ONE: &[u8] = b"GPRW XPRW";
    let world = |on: [bool; 3]| {
        let world = with_sleep_repair(on);
        put(&world.root(), PRW, &[&b"SSDT"[..], &[0; 40], ONLY_ONE].concat());
        world
    };
    let whole = world([true, true, false]);
    let mut editor = whole.open();
    assert_eq!(ids(&editor), Vec::<String>::new());
    assert!(matches!(editor.asleep(&RealHost), Asleep::InUse(plan) if plan.patches.len() == 1));
    editor.keep_asleep(&RealHost, &sleep_repair(1)).unwrap();
    assert!(!editor.is_changed());
    // The patch that it needs is off, the other one renames a method that then is missing, or the table is off.
    for on in [[true, false, false], [true, false, true], [true, true, true], [false, true, false], [false, false, true]] {
        let world = world(on);
        let editor = world.open();
        assert_eq!((editor.asleep(&RealHost), ids(&editor)), (Asleep::Unclear, vec!["sleep".to_owned()]), "{on:?}");
    }
    // The table comes from the editor and is not on the drive yet. It needs both.
    let plan = sleep_repair(1);
    editor.add(List::Tables, vec![NewFile { path: "SSDT-PRW.aml".into(), bytes: plan.tables[0].bytes.0.clone() }], None).unwrap();
    assert_eq!(ids(&editor), ["sleep"]);
    Copies::new(&RealHost, &whole.copies()).save(&editor).unwrap();
    editor.saved();
    assert_eq!((ids(&editor), ids(&whole.open())), (vec!["sleep".to_owned()], vec!["sleep".to_owned()]));
    change(&mut editor, Edit::Fix { id: "sleep".into() });
    assert_eq!((switches(&editor), ids(&editor)), ((vec![true, false], vec![true, false, false]), Vec::new()));
}

/// Somebody has removed the table that was off. The patches do nothing, so they are not in the way of a new repair.
#[test]
fn patches_that_are_left_over_are_replaced() {
    let removed = |on: [bool; 3]| {
        let world = with_sleep_repair(on);
        let mut editor = world.open();
        change(&mut editor, Edit::Remove { path: at("ACPI/Add/1") });
        (world, editor)
    };
    let (_world, mut editor) = removed([false; 3]);
    assert_eq!((ids(&editor), editor.asleep(&RealHost)), (Vec::new(), Asleep::Nothing));
    assert_eq!(switches(&editor), (vec![true], vec![true, false, false]));
    let plan = sleep_repair(7);
    editor.keep_asleep(&RealHost, &plan).unwrap();
    assert_eq!((switches(&editor), ids(&editor)), ((vec![true; 2], vec![true; 3]), Vec::new()));
    assert!(matches!(editor.asleep(&RealHost), Asleep::InUse(there) if there.patches == plan.patches && there.tables[0].bytes == plan.tables[0].bytes));
    // One of them is on, so something may use it.
    let (_world, mut editor) = removed([false, true, false]);
    assert_eq!(editor.asleep(&RealHost), Asleep::Unclear);
    assert!(editor.keep_asleep(&RealHost, &plan).is_err());
    // The table has another name in these files.
    let (_world, mut editor) = removed([false; 3]);
    editor.add(List::Tables, vec![NewFile { path: "SSDT-GPRW.aml".into(), bytes: plan.tables[0].bytes.0.clone() }], None).unwrap();
    assert_eq!(editor.asleep(&RealHost), Asleep::Unclear);
    assert!(editor.keep_asleep(&RealHost, &plan).is_err());
}

/// macOS shares its start area with Windows, and `BOOT` belongs to Windows.
#[test]
fn the_start_program_of_another_system_is_never_touched() {
    const START: &str = "EFI/BOOT/BOOTx64.efi";
    let (world, stick) = (good(), good());
    let there = |world: &World| fs::read(world.root().join(START)).unwrap();
    let windows = start_of("bootmgfw.efi");
    let folder = world.copies();
    let copies = Copies::new(&RealHost, &folder);
    // An earlier version has our own start program in it.
    copies.first(&world.open().spot, "First").unwrap();
    put(&world.root(), START, &windows);
    let mut editor = world.open();
    assert!(!editor.spot.files.iter().any(|file| file.starts_with("BOOT/")));
    change(&mut editor, Edit::Remove { path: at("Booter/Quirks/ResizeAppleGpuBars") });
    copies.save(&editor).unwrap();
    let first = copies.list(&editor.spot).into_iter().find(|copy| copy.reason.as_deref() == Some("First")).unwrap();
    copies.restore(&editor.spot, &first.id).unwrap();
    assert!(there(&world) == windows && world.open().config() != editor.config());

    // From the stick to the drive, and back again.
    let (drive, from) = (world.open().spot, stick.open().spot);
    put(&stick.root(), "EFI/OC/Drivers/New.efi", b"MZ new");
    assert!(!copies.same(&from, &drive));
    copies.over(&from, &drive, Goal::Drive, "Before").unwrap();
    assert!(copies.same(&from, &drive) && copies.same(&drive, &from) && there(&world) == windows);
    fs::remove_file(stick.root().join("EFI/OC/Drivers/New.efi")).unwrap();
    copies.over(&drive, &from, Goal::Stick, "Before").unwrap();
    assert!(there(&stick) == start_of(OPENCORE_FILE) && stick.root().join("EFI/OC/Drivers/New.efi").is_file());
}

/// Apple's usual driver stops processors without RDRAND. Only for them, and only after a click.
#[test]
fn an_old_processor_gets_the_other_driver_of_apple() {
    let mut config = good_config();
    set(&mut config, "UEFI/Drivers", Base::Array(vec![efi_driver("OpenRuntime.efi"), efi_driver(APPLE_HFS)]));
    let world = World::new(&config);
    fs::remove_file(world.root().join("EFI/OC/Drivers/OpenHfsPlus.efi")).unwrap();
    put(&world.root(), "EFI/OC/Drivers/HfsPlus.efi", b"MZ apple");
    let old = KnownDriver { list: List::Drivers, file: APPLE_HFS_OLD.into(), name: APPLE_HFS_OLD.into(), version: String::new(), note: String::new(), component: "hfspluslegacy".into(), min: String::new(), max: String::new() };
    let open = |no_rdrand| {
        let known = Known { no_rdrand, drivers: vec![old.clone()], ..world.known() };
        Editor::open(&RealHost, find(&RealHost, &world.root()).unwrap(), known).unwrap()
    };
    assert_eq!(ids(&open(false)), Vec::<String>::new(), "nobody knows the processor, or it has the command");
    let mut editor = open(true);
    let finding = editor.findings().remove(0);
    assert_eq!((finding.id.as_str(), finding.level, finding.fix, finding.get.as_slice()), ("processor", Level::Problem, None, &[APPLE_HFS_OLD.to_owned()][..]));
    assert!(editor.edit(&Edit::Fix { id: "processor".into() }, &random).is_err(), "the file is not there yet");

    let on = |editor: &Editor| edit::entries(&editor.now.doc, List::Drivers).into_iter().zip(editor.items("UEFI/Drivers")).filter(|(_, (path, _))| editor.is_on(path)).map(|(file, _)| file).collect::<Vec<_>>();
    editor.add_known(&old, vec![NewFile { path: APPLE_HFS_OLD.into(), bytes: b"MZ old".to_vec() }]).unwrap();
    assert_eq!((on(&editor), ids(&editor)), (vec!["OpenRuntime.efi".to_owned(), APPLE_HFS_OLD.into()], Vec::new()));
    // The person goes back to the first one. The file is there now, so nothing has to be downloaded.
    editor.undo();
    put(&world.root(), "EFI/OC/Drivers/HfsPlusLegacy.efi", b"MZ old");
    let mut editor = open(true);
    let finding = editor.findings().into_iter().find(|finding| finding.id == "processor").unwrap();
    assert!(finding.fix.is_some() && finding.get.is_empty());
    change(&mut editor, Edit::Fix { id: "processor".into() });
    assert_eq!((on(&editor), ids(&editor)), (vec!["OpenRuntime.efi".to_owned(), APPLE_HFS_OLD.into()], Vec::new()));
}

/// `NormalizeHeaders` changes the names of the tables before the patches look for them.
#[test]
fn patches_find_their_tables_after_the_names_were_cleaned() {
    let data = |bytes: &[u8]| Base::Data(hackbook_types::Bytes(bytes.to_vec()));
    let patch = |name: &[u8], on: bool| entry("ACPI/Patch", &[("OemTableId", data(name)), ("Enabled", Base::Bool(on)), ("Find", data(b"_STA")), ("Replace", data(b"XSTA"))]);
    let world = |clean: bool, names: &[(&[u8], bool)]| {
        let mut config = good_config();
        set(&mut config, "ACPI/Quirks/NormalizeHeaders", Base::Bool(clean));
        set(&mut config, "ACPI/Patch", Base::Array(names.iter().map(|(name, on)| patch(name, *on)).collect()));
        World::new(&config)
    };
    let short: &[u8] = b"PTL-U\0\0\0";
    // The switch is off, the name is whole, it stands for every table, or the patch is off.
    for (clean, name, on) in [(false, short, true), (true, b"SKTOP ST", true), (true, &[0; 8], true), (true, short, false)] {
        assert_eq!(ids(&world(clean, &[(name, on)]).open()), Vec::<String>::new(), "{name:?}");
    }
    let world = world(true, &[(&[0; 8], true), (short, true), (b"A M I\x01\0\0", true)]);
    let before = fs::read_to_string(world.root().join("EFI/OC/config.plist")).unwrap();
    let mut editor = world.open();
    assert_eq!(ids(&editor), ["headers"]);
    assert!(editor.findings()[0].title.starts_with("2 patches"));
    change(&mut editor, Edit::Fix { id: "headers".into() });
    assert_eq!(ids(&editor), Vec::<String>::new());
    let names: Vec<Vec<u8>> = editor.items("ACPI/Patch").iter().map(|(path, _)| match editor.get(&below(path, "OemTableId")).unwrap().value() {
        Value::Data(bytes) => bytes.to_vec(),
        _ => panic!("no data"),
    }).collect();
    assert_eq!(names, [vec![0; 8], b"PTL-U???".to_vec(), b"A M I???".to_vec()]);
    let after = String::from_utf8(editor.config().to_vec()).unwrap();
    assert_eq!(before.lines().zip(after.lines()).filter(|(old, new)| old != new).count(), 2, "nothing else is touched");
}
