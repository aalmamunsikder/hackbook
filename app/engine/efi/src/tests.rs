use crate::save::{Copies, SaveError};
use crate::view::Control;
use crate::*;
use hackbook_build::{DriveKind, Host, Kind as FileKind, RealHost};
use hackbook_config::plist::{write, Value as Base};
use hackbook_smbios::identity::{MacIdentity, RANDOM_LEN};
use hackbook_types::Tri;
use std::any::Any;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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
}

impl Bad {
    fn never() -> Bad {
        Bad { step: AtomicU64::new(0), fail: u64::MAX, for_good: false, kind: io::ErrorKind::Other, free: None, stick: None }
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
        RealHost.read(path, limit)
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
        Known { opencore: vec![main(b"MZ OpenCore", true), main(b"MZ without logs", false)], drivers: vec![driver] }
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
    let cases: [(&str, Break); 18] = [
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
        ("graphics", |config, root| {
            kext("NootedRed", "org.ChefKiss.NootedRed", "1", &[LILU]).iter().for_each(|file| put(root, &format!("EFI/OC/Kexts/{}", file.path), &file.bytes));
            set(config, "Kernel/Add", Base::Array(["Lilu", "WhateverGreen", "NootedRed"].map(|name| listed(name, true)).to_vec()));
        }),
        // The one for the graphics has to come first, although nothing in the files says so.
        ("order", |config, root| {
            for (name, id) in [("NootedRed", "org.ChefKiss.NootedRed"), ("AppleALC", "as.vit9696.AppleALC")] {
                kext(name, id, "1", &[LILU]).iter().for_each(|file| put(root, &format!("EFI/OC/Kexts/{}", file.path), &file.bytes));
            }
            let mut list = ["Lilu", "AppleALC", "NootedRed"].map(|name| listed(name, true)).to_vec();
            list.push(listed("WhateverGreen", false));
            set(config, "Kernel/Add", Base::Array(list));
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
        assert!(matches!(Copies::new(&full, &folder).save(&editor), Err(SaveError::NoSpace { .. })), "{kind:?}");
        assert_eq!(world.files(), before);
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
    assert_eq!(word(&editor, "UEFI/Drivers/3").as_deref(), Some("Ext4Dxe.efi"), "the same form as the others");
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
    assert_eq!(editor.version(), Some("1.0.8"));
    // Only what was there is exchanged.
    assert!(editor.now.files.keys().all(|file| !file.contains("OpenCanopy")));
    let lines: Vec<String> = editor.changes().into_iter().map(|line| format!("{} {}", line.title, line.after)).collect();
    assert!(lines.contains(&"OpenCore.efi Replaced".to_owned()), "{lines:?}");

    editor.use_logs(false, vec![file(OPENCORE_FILE, b"MZ without logs")]).unwrap();
    assert_eq!(editor.start_logs(), StartLogs::Off);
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
    let known = Known { opencore: vec![KnownOpenCore { hash: place::file_hash(OPENCORE_FILE, b"MZ new"), version: "1.0.8".into(), logs: false }], drivers: Vec::new() };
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
    copies.over(from, &to, "Before the files of the drive").unwrap();
    assert!(copies.same(from, &to));
    let after = stick.files();
    assert_eq!(after["EFI/OC/config.plist"], drive.files()["EFI/OC/config.plist"]);
    assert!(before.iter().filter(|(file, _)| file.contains("Microsoft") || file.contains("other")).all(|(file, bytes)| after.get(file) == Some(bytes)));
    assert!(!after.contains_key("EFI/OC/ACPI/SSDT-EC.aml"));
    let back = &copies.list(&to)[0];
    assert_eq!(back.reason.as_deref(), Some("Before the files of the drive"));
    copies.restore(&to, &back.id).unwrap();
    assert_eq!(stick.files()["EFI/OC/config.plist"], before["EFI/OC/config.plist"]);

    // And all of them into a new folder.
    let out = stick.root().join("out");
    fs::create_dir(&out).unwrap();
    copies.export(from, &out).unwrap();
    assert!(copies.same(from, &find(&RealHost, &out).unwrap()));
    assert!(copies.export(from, &out).is_err(), "nothing is replaced");
}

/// Without its rename the table would do harm, and the same rename twice stops nothing but looks like a mistake.
#[test]
fn a_table_comes_with_its_renames_and_only_once() {
    use hackbook_types::{AcpiPatch, Bytes, GeneratedTable};
    let world = good();
    let mut editor = world.open();
    let mut bytes = b"SSDT".to_vec();
    bytes.extend(40u32.to_le_bytes());
    bytes.resize(40, 0);
    let table = GeneratedTable { file_name: "SSDT-PRW.aml".parse().unwrap(), comment: "Sleep".into(), bytes: Bytes(bytes) };
    let patch = |find: &[u8], replace: &[u8]| AcpiPatch { comment: "Sleep".into(), find: Bytes(find.to_vec()), replace: Bytes(replace.to_vec()), ..AcpiPatch::default() };
    let patches = [patch(b"GPRW", b"XPRW"), patch(b"UPRW", b"YPRW")];
    editor.add_table(&table, &patches).unwrap();
    editor.add_table(&table, &patches).unwrap();
    assert_eq!((editor.items("ACPI/Patch").len(), editor.items("ACPI/Add").len()), (2, 2));
    assert!(editor.items("ACPI/Patch").iter().all(|(entry, _)| editor.is_on(entry)));
    assert!(editor.findings().iter().all(|finding| finding.level != Level::Stop));
    Copies::new(&RealHost, &world.copies()).save(&editor).unwrap();
    assert!(world.files().contains_key("EFI/OC/ACPI/SSDT-PRW.aml"));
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
    copies.over(&from, &drive, "Before").unwrap();
    assert!(copies.same(&from, &drive) && copies.same(&drive, &from) && there(&world) == windows);
    fs::remove_file(stick.root().join("EFI/OC/Drivers/New.efi")).unwrap();
    copies.over(&drive, &from, "Before").unwrap();
    assert!(there(&stick) == start_of(OPENCORE_FILE) && stick.root().join("EFI/OC/Drivers/New.efi").is_file());
}
