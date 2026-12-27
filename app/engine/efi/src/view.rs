//! What the pages of the editor show, in words for people.

use crate::edit::{base, boot_args, boot_line, entries, known_option, option_value, split_options, List};
use crate::{ats, below, kext, pattern, steps, text, way, words, At, Editor, APPLE_NVRAM};
use hackbook_config::plist::Value as Base;
use hackbook_data::HardwareData;
use hackbook_plist::{Entry, Kind, Step, Value};
use hackbook_types::MacRelease;
use serde::{Deserialize, Serialize};

/// Belong to one PC only, wherever they are in the settings for the Mac model or in the small memory.
const PRIVATE: [&str; 14] = [
    "SystemSerialNumber", "MLB", "SystemUUID", "ROM", "ChassisSerialNumber", "BoardSerialNumber", "SerialNumber",
    "HW_MLB", "HW_ROM", "HW_SSN", "SSN", "platform-uuid", "system-id", "BoardAssetTag",
];

pub(crate) fn is_private(path: &[Step]) -> bool {
    let Some(Step::Key(key)) = path.last() else { return false };
    let place = pattern(path);
    (place.starts_with("PlatformInfo/") || place.starts_with("NVRAM/Add/")) && PRIVATE.iter().any(|name| name.eq_ignore_ascii_case(key))
}
const FOUND_MOST: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Section {
    Options,
    Drivers,
    Tables,
    Devices,
    Mac,
    Menu,
    All,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Bit {
    pub bit: u32,
    pub label: &'static str,
    pub on: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Control {
    Switch { on: bool },
    Number { text: String },
    Text { text: String },
    Data { text: String },
    /// `choices` always has the value that is set.
    Choice { value: String, choices: Vec<String> },
    /// `rest` are bits that Hackbook has no words for. They stay.
    Bits { text: String, bits: Vec<Bit>, rest: Option<String> },
    /// A serial number. `text` only if the person has asked for it.
    Private { text: Option<String>, empty: bool },
    Open { count: usize },
    /// The setting is not in the file. Nobody shows a value that is not there: the one that
    /// OpenCore uses then is often another one than the usual one.
    Unset,
    /// A form that OpenCore does not use, or a damaged value.
    Unreadable,
}

/// A start option or a value: only the kind.
impl std::fmt::Debug for Control {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Control::Switch { .. } => "Switch",
            Control::Number { .. } => "Number",
            Control::Text { .. } => "Text",
            Control::Data { .. } => "Data",
            Control::Choice { .. } => "Choice",
            Control::Bits { .. } => "Bits",
            Control::Private { .. } => "Private",
            Control::Open { .. } => "Open",
            Control::Unset => "Unset",
            Control::Unreadable => "Unreadable",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// The value that the control changes.
    pub path: Vec<At>,
    /// Another page, or the entry itself.
    pub open: Option<Vec<At>>,
    pub title: String,
    /// The name that OpenCore uses.
    pub key: String,
    pub note: String,
    /// "Version 1.7.3, for macOS Ventura and newer"
    pub detail: String,
    /// Where it is, for the search.
    pub place: String,
    pub control: Control,
    pub changed: bool,
    /// Its file is not in the folder.
    pub missing: bool,
    /// Belongs to the driver above it.
    pub inner: bool,
    /// The person can take it out.
    pub remove: bool,
    /// The person can move it.
    pub moves: bool,
    /// A newer version that Hackbook can download.
    pub update: Option<String>,
    /// For [`crate::Edit::Option`] in place of the path.
    pub option: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Add {
    /// A driver of our list, or a file.
    Kext,
    Table,
    Driver,
    Tool,
    /// An empty entry in a list.
    Entry { path: Vec<At> },
    /// A value with a name.
    Key { path: Vec<At> },
    /// A line in a list of words.
    Word { path: Vec<At> },
    /// A group with a name, such as a device.
    Group { path: Vec<At> },
    /// A start option.
    Option,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Group {
    pub title: String,
    pub note: String,
    pub rows: Vec<Row>,
    pub add: Option<Add>,
    /// The person can take the whole group out.
    pub remove: Option<Vec<At>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Crumb {
    pub title: String,
    pub path: Vec<At>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Page {
    pub title: String,
    pub note: String,
    /// The way back, from the outside to the inside.
    pub crumbs: Vec<Crumb>,
    pub groups: Vec<Group>,
    /// The page is about one entry of a list. The person can move it or take it out.
    pub entry: Option<Place>,
    /// `false`: the settings don't have this place, for example after "Undo".
    pub exists: bool,
}

/// Where an entry is in its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Place {
    pub index: usize,
    pub count: usize,
}

fn group(title: &str, note: &str, rows: Vec<Row>) -> Group {
    Group { title: title.into(), note: note.into(), rows, add: None, remove: None }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(" ")
}

/// "macOS Ventura and newer"
pub fn versions(min: &str, max: &str) -> String {
    let part = |text: &str, at: usize| text.split('.').nth(at).and_then(|part| part.parse::<u8>().ok());
    let release = |text: &str| part(text, 0).and_then(MacRelease::from_darwin_major);
    // 23.4.0 is in the middle of Sonoma.
    let inside = |text: &str, whole: u8| part(text, 1).is_some_and(|minor| minor != whole);
    let from = match (min.is_empty(), release(min)) {
        (true, _) => None,
        (_, Some(release)) => Some((release, format!("{}{}", if inside(min, 0) { "a later " } else { "" }, release.name()))),
        _ => return format!("System core {min} to {max}").trim_end_matches(" to ").to_owned(),
    };
    let to = match (max.is_empty(), release(max)) {
        (true, _) => None,
        (_, Some(release)) => Some((release, format!("{}{}", if inside(max, 99) { "an earlier " } else { "" }, release.name()))),
        _ => return format!("System core up to {max}"),
    };
    match (from, to) {
        (None, None) => String::new(),
        (Some((_, from)), None) => format!("macOS {from} and newer"),
        (None, Some((_, to))) => format!("macOS {to} and older"),
        (Some((a, from)), Some((b, _))) if a == b => format!("only macOS {from}"),
        (Some((_, from)), Some((_, to))) => format!("macOS {from} to {to}"),
    }
}

/// Usual places of devices in PCs with Intel.
fn device_name(path: &str) -> &'static str {
    match path.to_ascii_lowercase().as_str() {
        "pciroot(0x0)/pci(0x2,0x0)" => "Built-in graphics",
        "pciroot(0x0)/pci(0x1f,0x3)" | "pciroot(0x0)/pci(0x1b,0x0)" => "Sound",
        "pciroot(0x0)/pci(0x16,0x0)" => "Management chip (IMEI)",
        path if path.starts_with("pciroot(0x0)/pci(0x1,0x0)/pci(0x0,0x0)") => "Graphics card",
        _ => "Device",
    }
}

fn same_path(entry: Entry<'_>, key: &str) -> Option<String> {
    let at = entry.keys().position(|name| name == key)?;
    text(entry.items().nth(at)?).filter(|text| !text.is_empty())
}

/// What a person calls an entry of a list.
pub(crate) fn item_name(place: &str, entry: Entry<'_>, index: usize) -> String {
    let word = |key: &str| same_path(entry, key);
    let file = |path: String| {
        let last = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
        last.strip_suffix(".kext").map(str::to_owned).unwrap_or(last)
    };
    let name = match (place, entry.kind()) {
        (_, Kind::Text) => text(entry),
        ("Kernel/Add" | "Kernel/Force", _) => word("BundlePath").map(file),
        ("ACPI/Add" | "UEFI/Drivers", _) => word("Path").map(file),
        ("Misc/Tools" | "Misc/Entries", _) => word("Name").or_else(|| word("Path").map(file)),
        ("Kernel/Block", _) => word("Identifier").or_else(|| word("Comment")),
        _ => word("Comment").or_else(|| word("Identifier")).or_else(|| word("Name")),
    };
    name.filter(|name| !name.is_empty()).unwrap_or_else(|| format!("Entry {}", index.saturating_add(1)))
}

/// Title and sentence of a value with a name that everybody can choose.
fn free_words(path: &[Step]) -> Option<(&'static str, &'static str)> {
    let Some(Step::Key(key)) = path.last() else { return None };
    // `framebuffer-con1-type`: the same words for each of the six places.
    let place = key.strip_prefix("framebuffer-con").and_then(|rest| rest.strip_prefix(['0', '1', '2', '3', '4', '5']));
    let any = place.map(|rest| format!("framebuffer-con*{rest}"));
    let key = any.as_ref().unwrap_or(key);
    let place = pattern(path);
    let list = if place.starts_with("NVRAM/Add/") { words::NVRAM } else if place.starts_with("DeviceProperties/Add/") { words::DEVICE } else { return None };
    list.iter().find(|(name, ..)| name.eq_ignore_ascii_case(key)).map(|(_, title, note)| (*title, *note))
}

impl Editor {
    fn title(&self, path: &[Step]) -> String {
        let place = pattern(path);
        if let Some((title, _)) = words::of(&place).or_else(|| free_words(path)) {
            return title.to_owned();
        }
        if let (true, Some(Step::Key(key))) = (place.starts_with("NVRAM/") && path.len() == 3, path.last()) {
            if let Some((_, title)) = words::NVRAM_GROUPS.iter().find(|(id, _)| id.eq_ignore_ascii_case(key)) {
                return (*title).to_owned();
            }
        }
        match path.split_last() {
            Some((Step::Index(index), above)) => self.get(path).map_or_else(|| format!("Entry {}", index.saturating_add(1)), |entry| item_name(&pattern(above), entry, *index)),
            Some((Step::Key(key), above)) if place.starts_with("DeviceProperties/") && above.len() == 2 => match device_name(key) {
                "Device" => key.clone(),
                name => name.to_owned(),
            },
            Some((Step::Key(key), _)) => key.clone(),
            None => "All Settings".into(),
        }
    }

    /// "Drivers and system core, Drivers, Lilu"
    pub(crate) fn place_words(&self, path: &[Step]) -> String {
        (1..=path.len()).map(|end| self.title(&path[..end])).collect::<Vec<_>>().join(" › ")
    }

    fn crumbs(&self, path: &[Step]) -> Vec<Crumb> {
        (0..path.len()).map(|end| Crumb { title: self.title(&path[..end]), path: ats(&path[..end]) }).collect()
    }

    /// The same entry in the files as they were opened, whatever its number was.
    pub(crate) fn before(&self, path: &[Step]) -> Option<Entry<'_>> {
        let mut old: Vec<Step> = Vec::new();
        for (depth, step) in path.iter().enumerate() {
            old.push(match step {
                Step::Key(_) => step.clone(),
                Step::Index(index) => {
                    let place = pattern(&old);
                    let list = self.first.doc.get(&old).ok()??;
                    let now = self.get(&path[..=depth])?;
                    let known = |entry: Entry<'_>, at| item_name(&place, entry, at);
                    let name = known(now, usize::MAX - 1);
                    let same = list.items().nth(*index).is_some_and(|entry| known(entry, usize::MAX - 1) == name);
                    Step::Index(if same { *index } else { list.items().position(|entry| known(entry, usize::MAX - 1) == name)? })
                }
            });
        }
        self.first.doc.get(&old).ok()?
    }

    fn changed(&self, path: &[Step]) -> bool {
        let raw = |entry: Option<Entry<'_>>| entry.map(|entry| (entry.kind(), entry.value(), entry.raw().to_owned()));
        self.is_changed() && raw(self.get(path)) != raw(self.before(path))
    }

    fn control(&self, path: &[Step], reveal: bool) -> Control {
        let place = pattern(path);
        let private = is_private(path);
        let Some(entry) = self.get(path) else {
            return match base(path) {
                _ if private => Control::Private { text: reveal.then(String::new), empty: true },
                None | Some(Base::Dict(_) | Base::Array(_)) => Control::Open { count: 0 },
                Some(_) => Control::Unset,
            };
        };
        match entry.value() {
            Value::Dict => Control::Open { count: entry.keys().filter(|key| !key.starts_with('#')).count() },
            Value::Array => Control::Open { count: entry.len() },
            Value::Text(text) if private => Control::Private { empty: text.is_empty(), text: reveal.then_some(text) },
            Value::Data(bytes) if private => Control::Private { empty: bytes.iter().all(|byte| *byte == 0), text: reveal.then(|| hex(&bytes)) },
            Value::Bool(on) => Control::Switch { on },
            Value::Data(bytes) => Control::Data { text: hex(&bytes) },
            Value::Integer(number) => match words::BITS.iter().find(|(known, _)| *known == place) {
                Some((_, bits)) => {
                    let known = bits.iter().fold(0, |sum, (bit, _)| sum | i128::from(*bit));
                    let bits = bits.iter().map(|(bit, label)| Bit { bit: *bit, label, on: number & i128::from(*bit) != 0 }).collect();
                    // A negative number has all high bits. Nobody can show that with switches.
                    if number < 0 {
                        return Control::Number { text: number.to_string() };
                    }
                    Control::Bits { text: number.to_string(), bits, rest: (number & !known != 0).then(|| format!("0x{:X}", number & !known)) }
                }
                None => Control::Number { text: number.to_string() },
            },
            Value::Text(text) => {
                let mut choices: Vec<String> = match place.as_str() {
                    "PlatformInfo/Generic/SystemProductName" => HardwareData::bundled().map(|data| data.mac_models.keys().map(|id| id.as_str().to_owned()).collect()).unwrap_or_default(),
                    _ => words::CHOICES.iter().find(|(known, _)| *known == place).map(|(_, choices)| choices.iter().map(|word| (*word).to_owned()).collect()).unwrap_or_default(),
                };
                if choices.is_empty() {
                    return Control::Text { text };
                }
                if !choices.contains(&text) {
                    choices.insert(0, text.clone());
                }
                Control::Choice { value: text, choices }
            }
            Value::Real(_) | Value::Date(_) | Value::Unreadable(_) => Control::Unreadable,
        }
    }

    pub(crate) fn row(&self, path: &[Step], reveal: bool) -> Row {
        let place = pattern(path);
        let (above, last) = path.split_last().map_or((&[][..], None), |(last, above)| (above, Some(last)));
        let note = words::of(&place).or_else(|| free_words(path)).map_or("", |(_, note)| note);
        let mut row = Row {
            path: ats(path),
            open: None,
            title: self.title(path),
            key: match last {
                Some(Step::Key(key)) => key.clone(),
                _ => String::new(),
            },
            note: note.to_owned(),
            detail: String::new(),
            place: self.place_words(above),
            control: self.control(path, reveal),
            // Of a new entry the dot at the entry itself is enough.
            changed: self.changed(path) && (above.is_empty() || self.before(above).is_some() || self.get(above).is_none()),
            missing: false,
            inner: false,
            remove: false,
            moves: false,
            update: None,
            option: None,
        };
        if matches!(row.control, Control::Open { .. }) {
            row.open = Some(ats(path));
        }
        let free = ["DeviceProperties/Add/", "DeviceProperties/Delete/", "NVRAM/Add/", "NVRAM/Delete/", "NVRAM/LegacySchema/"].iter().any(|start| place.starts_with(start));
        let unknown = base(path).is_none();
        row.remove = (free || unknown || matches!(last, Some(Step::Index(_)))) && self.get(path).is_some();
        if let Some(Step::Index(index)) = last {
            self.entry_row(&mut row, path, above, *index);
        }
        row
    }

    /// An entry of a list, with its switch and what its file says.
    fn entry_row(&self, row: &mut Row, path: &[Step], above: &[Step], index: usize) {
        row.moves = true;
        if self.get(path).is_some_and(|entry| entry.kind() != Kind::Dict) {
            // The drivers of an older OpenCore are only names.
            if let Some(list) = List::of(&pattern(above)) {
                let file = entries(&self.now.doc, list).get(index).cloned().unwrap_or_default();
                row.note = words::driver(&file).unwrap_or_default().to_owned();
                row.missing = !self.is_there(list, &file, path);
            }
            return;
        }
        row.open = Some(ats(path));
        let switch = below(path, "Enabled");
        if let Some(Value::Bool(on)) = self.get(&switch).map(Entry::value) {
            row.path = ats(&switch);
            row.control = Control::Switch { on };
        }
        let comment = self.text_in(path, "Comment");
        let Some(list) = List::of(&pattern(above)) else {
            row.note = if comment == row.title { String::new() } else { comment };
            row.detail = versions(&self.text_in(path, "MinKernel"), &self.text_in(path, "MaxKernel"));
            return;
        };
        let file = self.text_in(path, list.key());
        row.key = file.clone();
        let known = if list == List::Tables { words::table(&file) } else { words::driver(&file) };
        row.note = known.map_or(comment, str::to_owned);
        row.missing = !self.is_there(list, &file, path);
        if list == List::Kexts {
            row.inner = kext::parent(&file).is_some();
            let mut parts = Vec::new();
            if let Some(kext) = self.kext(&file).filter(|kext| !kext.version.is_empty()) {
                parts.push(format!("Version {}", kext.version));
                let newer = self.known.drivers.iter().find(|known| known.file.eq_ignore_ascii_case(&file));
                row.update = newer.filter(|known| kext::is_older(&kext.version, &known.version) == Some(true)).map(|known| known.version.clone());
            }
            parts.push(versions(&self.text_in(path, "MinKernel"), &self.text_in(path, "MaxKernel")));
            parts.retain(|part| !part.is_empty());
            row.detail = parts.join(", ");
        }
    }

    /// Everything directly below a place.
    fn rows(&self, path: &[Step], reveal: bool) -> Vec<Row> {
        let Some(entry) = self.get(path) else { return Vec::new() };
        match entry.kind() {
            Kind::Dict => entry.keys().filter(|key| !key.starts_with('#')).map(|key| self.row(&below(path, key), reveal)).collect(),
            Kind::Array => (0..entry.len()).map(|index| self.row(&below(path, index), reveal)).collect(),
            _ => Vec::new(),
        }
    }

    fn list(&self, title: &str, note: &str, list: List, add: Add) -> Group {
        Group { add: Some(add), ..group(title, note, self.rows(&way(list.place()), false)) }
    }

    fn some(&self, title: &str, places: &[&str]) -> Group {
        group(title, "", places.iter().map(|place| self.row(&way(place), false)).collect())
    }

    fn option_row(&self, word: &str, title: &str, note: &str, line: &str) -> Row {
        let path = boot_args();
        let value = option_value(line, word);
        let before = boot_line(&self.first.doc).ok().flatten().unwrap_or_default();
        Row {
            path: ats(&path),
            open: None,
            title: title.into(),
            key: word.into(),
            note: note.into(),
            detail: String::new(),
            place: "Start options".into(),
            control: if word.ends_with('=') { Control::Text { text: value.unwrap_or_default().into() } } else { Control::Switch { on: value.is_some() } },
            changed: value != option_value(&before, word),
            missing: false,
            inner: false,
            remove: false,
            moves: false,
            update: None,
            option: Some(word.into()),
        }
    }

    fn option_rows(&self) -> Vec<Row> {
        let line = boot_line(&self.now.doc).ok().flatten().unwrap_or_default();
        let mut rows: Vec<Row> = split_options(&line).into_iter().filter(|word| known_option(word).is_none()).map(|word| {
            // `name=value` is one option with a value.
            self.option_row(word, word, "Hackbook has no words for this option. Switch it off if you don't need it.", &line)
        }).collect();
        // Those that were there when the files were opened stay on the page.
        let old = boot_line(&self.first.doc).ok().flatten().unwrap_or_default();
        for word in split_options(&old).into_iter().filter(|word| known_option(word).is_none()) {
            if !rows.iter().any(|row| row.key == word) {
                rows.push(self.option_row(word, word, "", &line));
            }
        }
        let mut known: Vec<Row> = words::OPTIONS.iter().map(|(word, title, note)| self.option_row(word, title, note, &line)).collect();
        // Those in use come first. A row must not jump when somebody presses its switch, so only the
        // files as they were opened count.
        let was_used = |row: &Row| option_value(&old, &row.key).is_some();
        known.sort_by_key(|row| !was_used(row));
        let used = known.iter().take_while(|row| was_used(row)).count();
        let rest = known.split_off(used);
        known.extend(rows);
        known.extend(rest);
        known
    }

    pub fn section(&self, section: Section, reveal: bool) -> Page {
        let apple = |key: &str| self.row(&below(&way(&format!("NVRAM/Add/{APPLE_NVRAM}")), key), false);
        let there = |key: &str| self.at(&format!("NVRAM/Add/{APPLE_NVRAM}")).is_some_and(|list| list.keys().any(|known| known == key));
        let (title, note, groups) = match section {
            Section::Options => {
                let mut more: Vec<Row> = ["boot-args", "csr-active-config", "prev-lang:kbd"].into_iter().filter(|key| there(key)).map(apple).collect();
                if let Some(line) = more.first_mut().filter(|row| row.key == "boot-args") {
                    line.title = "The whole line".into();
                    line.note = "All options as macOS gets them.".into();
                }
                more.push(self.row(&way("NVRAM"), false));
                ("Start Options", "Small switches for the start of macOS. Useful when something does not work.", vec![
                    Group { add: Some(Add::Option), ..group("Options", "", self.option_rows()) },
                    group("More", "", more),
                    self.some("Repairs", &["Booter/Quirks", "Kernel/Quirks", "ACPI/Quirks", "UEFI/Quirks"]),
                ])
            }
            Section::Drivers => ("Drivers", "Small programs that make the parts of this PC work in macOS. OpenCore loads them from top to bottom.", vec![
                self.list("", "", List::Kexts, Add::Kext),
                self.some("More", &["Kernel/Quirks", "Kernel/Patch", "Kernel/Block", "Kernel/Force", "Kernel/Emulate", "Kernel/Scheme"]),
            ]),
            Section::Tables => ("Hardware Tables", "They describe parts of this PC in a way that macOS understands.", vec![
                self.list("", "", List::Tables, Add::Table),
                self.some("More", &["ACPI/Quirks", "ACPI/Patch", "ACPI/Delete"]),
            ]),
            Section::Devices => {
                let place = way("DeviceProperties/Add");
                let mut groups: Vec<Group> = self.get(&place).filter(|list| list.kind() == Kind::Dict).into_iter().flat_map(Entry::keys).filter(|key| !key.starts_with('#')).map(|key| {
                    let path = below(&place, key);
                    Group { add: Some(Add::Key { path: ats(&path) }), remove: Some(ats(&path)), ..group(device_name(key), key, self.rows(&path, false)) }
                }).collect();
                groups.push(Group { add: Some(Add::Group { path: ats(&place) }), ..self.some("More", &["DeviceProperties/Delete"]) });
                ("Devices", "What macOS is told about single parts, such as graphics and sound.", groups)
            }
            Section::Mac => ("Mac Model", "Which Mac this PC says it is. The numbers belong to this PC only, so don't share them.", vec![
                group("", "", ["SystemProductName", "SystemSerialNumber", "MLB", "SystemUUID", "ROM"].iter().map(|key| self.row(&way(&format!("PlatformInfo/Generic/{key}")), reveal)).collect()),
                self.some("More", &["PlatformInfo/Generic/ProcessorType", "PlatformInfo/Generic/SystemMemoryStatus", "PlatformInfo/Generic/AdviseFeatures", "PlatformInfo/Generic/SpoofVendor", "PlatformInfo/Automatic", "PlatformInfo/UpdateSMBIOSMode"]),
            ]),
            Section::Menu => ("Start Menu", "What you see before macOS starts, and what it can start.", vec![
                self.some("", &["Misc/Boot/ShowPicker", "Misc/Boot/Timeout", "Misc/Boot/HideAuxiliary", "Misc/Boot/PickerMode", "Misc/Boot/PickerVariant", "Misc/Boot/PollAppleHotKeys", "Misc/Security/AllowSetDefault"]),
                self.some("Looking for systems", &["Misc/Security/ScanPolicy", "Misc/Security/SecureBootModel", "Misc/Security/DmgLoading", "UEFI/APFS/MinVersion", "UEFI/APFS/MinDate"]),
                self.list("Drivers of OpenCore", "They work only before macOS starts.", List::Drivers, Add::Driver),
                self.list("Tools", "Small programs in the start menu.", List::Tools, Add::Tool),
                self.some("More", &["Misc/Boot", "Misc/Entries", "Misc/Debug", "UEFI/Output", "UEFI/Audio", "UEFI/Input"]),
            ]),
            Section::All => return self.page(&[], reveal),
        };
        Page { title: title.into(), note: note.into(), crumbs: Vec::new(), groups, entry: None, exists: true }
    }

    /// One place in the tree of all settings.
    pub fn page(&self, path: &[At], reveal: bool) -> Page {
        let path = steps(path);
        let place = pattern(&path);
        let title = self.title(&path);
        let words = words::of(&place).map_or("", |(_, note)| note);
        let kind = self.get(&path).map(Entry::kind);
        let mut rows = self.rows(&path, reveal);
        let mut groups = Vec::new();
        let mut note = words.to_owned();
        if path.is_empty() {
            note = "Everything that OpenCore can do, with its own names. Change only what you know.".into();
        }
        // An entry with a file says at the top what it is.
        if let Some((Step::Index(index), above)) = path.split_last() {
            let mut row = self.row(&path, false);
            self.entry_row(&mut row, &path, above, *index);
            note = [row.note, row.detail].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ");
        }
        let add = match (List::of(&place).filter(|_| kind == Some(Kind::Array) || kind.is_none()), kind) {
            (Some(List::Kexts), _) => Some(Add::Kext),
            (Some(List::Tables), _) => Some(Add::Table),
            (Some(List::Drivers), _) => Some(Add::Driver),
            (Some(List::Tools), _) => Some(Add::Tool),
            (_, Some(Kind::Array)) if base(&below(&path, 0)).is_some() => Some(Add::Entry { path: ats(&path) }),
            (_, Some(Kind::Array)) => Some(Add::Word { path: ats(&path) }),
            (_, Some(Kind::Dict)) if matches!(place.as_str(), "DeviceProperties/Add" | "DeviceProperties/Delete" | "NVRAM/Add" | "NVRAM/Delete" | "NVRAM/LegacySchema") => Some(Add::Group { path: ats(&path) }),
            (_, Some(Kind::Dict)) if base(&path).is_none() => Some(Add::Key { path: ats(&path) }),
            _ => None,
        };
        // Switches first, because they are what people look for. The order in lists counts.
        if kind == Some(Kind::Dict) && place.ends_with("Quirks") {
            rows.sort_by_key(|row| !matches!(row.control, Control::Switch { on: true }));
        }
        // The switch is what people look for in an entry.
        if matches!(path.last(), Some(Step::Index(_))) {
            rows.sort_by_key(|row| row.key != "Enabled");
        }
        groups.push(Group { add, ..group("", "", rows) });
        let entry = path.split_last().and_then(|(last, above)| {
            let (Step::Index(index), Some(list)) = (last, self.get(above)) else { return None };
            (*index < list.len()).then(|| Place { index: *index, count: list.len() })
        });
        Page { title, note, crumbs: self.crumbs(&path), groups, entry, exists: kind.is_some() }
    }

    /// Settings, drivers and options with these words in their name, their explanation or their
    /// value. Serial numbers are never searched.
    pub fn search(&self, words: &str) -> Page {
        let wanted: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
        let fits = |row: &Row| {
            let value = match &row.control {
                Control::Text { text } | Control::Data { text } | Control::Number { text } => text.as_str(),
                Control::Choice { value, .. } => value.as_str(),
                _ => "",
            };
            let all = [&row.title, &row.key, &row.note, &row.detail, value].map(str::to_lowercase).join("\n");
            wanted.iter().all(|word| all.contains(word.as_str()))
        };
        let mut found: Vec<Row> = Vec::new();
        if !wanted.is_empty() {
            found.extend(self.option_rows().into_iter().filter(&fits));
            let mut open = vec![Vec::new()];
            while let Some(path) = open.pop() {
                let mut inner = Vec::new();
                for row in self.rows(&path, false) {
                    let own = steps(row.open.as_deref().unwrap_or(&row.path));
                    // The fields of a driver say the same words again and again.
                    if row.open.is_some() && !matches!(own.last(), Some(Step::Index(_))) {
                        inner.push(own);
                    }
                    if fits(&row) {
                        found.push(row);
                    }
                }
                open.extend(inner.into_iter().rev());
            }
            // The name counts more than the explanation.
            found.sort_by_key(|row| {
                let name = format!("{} {}", row.title, row.key).to_lowercase();
                !wanted.iter().all(|word| name.contains(word.as_str()))
            });
        }
        let note = match found.len() {
            0 => "Nothing found. Try another word, such as “sound” or “USB”.".to_owned(),
            1 => "1 result".into(),
            count if count > FOUND_MOST => format!("The first {FOUND_MOST} of {count} results"),
            count => format!("{count} results"),
        };
        found.truncate(FOUND_MOST);
        Page { title: "Search".into(), note, crumbs: Vec::new(), groups: vec![group("", "", found)], entry: None, exists: true }
    }
}
