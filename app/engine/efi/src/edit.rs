//! Every change that a person can make. Each one is a step that can be taken back.

use crate::kext::{self, Kext};
use crate::{below, pattern, starts_in, steps, text, way, words, At, Editor, KnownDriver, State, APPLE_HFS, APPLE_HFS_OLD, APPLE_NVRAM, OPENCORE_FILE, PICTURE_MENU, RESOURCES, SHORT_CRASH};
use hackbook_build::LABELS_FROM_FILES;
use hackbook_config::plist::Value as Base;
use hackbook_config::{LOG_TO_FILE, LOG_TO_SCREEN, MENU_LOOK, MENU_THEME};
use hackbook_plist::{Change, ChangeError, Document, Kind, NewValue, Step, Value};
use hackbook_smbios::identity::{MacIdentity, RANDOM_LEN};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

/// What the person sees in a field.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum To {
    On(bool),
    /// A text, a number, or bytes as hex digits.
    Text(String),
}

/// Only the kind, because the text can be a serial number.
impl std::fmt::Debug for To {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if matches!(self, To::On(_)) { "On" } else { "Text" })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Edit {
    Set { path: Vec<At>, to: To },
    /// One bit of a number. The others stay, also those that nobody knows.
    Bit { path: Vec<At>, bit: u32, on: bool },
    /// Of a driver, table or tool also the files, if nothing else needs them.
    Remove { path: Vec<At> },
    Move { path: Vec<At>, to: usize },
    Rename { path: Vec<At>, key: String },
    /// A new value or an empty list with this name.
    AddKey { path: Vec<At>, key: String, kind: KeyKind },
    /// A line in a list of words.
    AddWord { path: Vec<At>, text: String },
    /// A setting that is not in the file, with its usual value.
    AddUsual { path: Vec<At> },
    /// An entry with the usual values, not in use yet.
    AddEntry { path: Vec<At> },
    /// A start option. `None` takes it away.
    Option { word: String, value: Option<String> },
    /// Other settings for the sound chip: the number, wherever these files have it.
    Sound { number: u16 },
    /// New serial numbers for the Mac model that is set.
    NewNumbers,
    Fix { id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyKind {
    Text,
    Data,
    Number,
    Switch,
    Group,
    List,
}

/// The groups in these places are lists of names.
const GROUPS_OF_NAMES: [&str; 3] = ["DeviceProperties/Delete", "NVRAM/Delete", "NVRAM/LegacySchema"];

impl KeyKind {
    fn blank(self) -> NewValue {
        match self {
            KeyKind::Text => NewValue::Text(String::new()),
            KeyKind::Data => NewValue::Data(Vec::new()),
            KeyKind::Number => NewValue::Integer(0),
            KeyKind::Switch => NewValue::Bool(false),
            KeyKind::Group => NewValue::Dict(Vec::new()),
            KeyKind::List => NewValue::Array(Vec::new()),
        }
    }
}

/// Nothing has changed after an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("These files can only be looked at.")]
    ReadOnly,
    #[error("This is not a number. Use digits only, such as 20 or 0x14.")]
    NotNumber,
    #[error("These are not bytes. Use pairs of the digits 0 to 9 and A to F, such as 07 00 9B 3E.")]
    NotBytes,
    #[error("This text has a character that can't be in the settings.")]
    NotText,
    #[error("This has to have a name.")]
    NoName,
    #[error("This is there already.")]
    ThereAlready,
    #[error("This is not there any more.")]
    NotThere,
    #[error("Nothing useful is in this file or folder.")]
    WrongFile,
    #[error("Hackbook can't make numbers for this Mac model. Choose another model first.")]
    NoNumbers,
    #[error("The change does not fit into the settings.")]
    Other,
}

impl From<ChangeError> for EditError {
    fn from(error: ChangeError) -> Self {
        match error {
            ChangeError::NotThere => EditError::NotThere,
            ChangeError::ThereAlready => EditError::ThereAlready,
            ChangeError::Forbidden => EditError::NotText,
            ChangeError::Twice => EditError::ReadOnly,
            ChangeError::OtherType | ChangeError::Unreadable => EditError::Other,
        }
    }
}

/// The four lists with files behind them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum List {
    Kexts,
    Tables,
    Drivers,
    Tools,
}

impl List {
    pub const ALL: [List; 4] = [List::Kexts, List::Tables, List::Drivers, List::Tools];

    pub fn place(self) -> &'static str {
        match self {
            List::Kexts => "Kernel/Add",
            List::Tables => "ACPI/Add",
            List::Drivers => "UEFI/Drivers",
            List::Tools => "Misc/Tools",
        }
    }

    pub(crate) fn folder(self) -> &'static str {
        match self {
            List::Kexts => "Kexts",
            List::Tables => "ACPI",
            List::Drivers => "Drivers",
            List::Tools => "Tools",
        }
    }

    /// The key with the name of the file.
    pub(crate) fn key(self) -> &'static str {
        if self == List::Kexts { "BundlePath" } else { "Path" }
    }

    pub fn ending(self) -> &'static str {
        match self {
            List::Kexts => ".kext",
            List::Tables => ".aml",
            List::Drivers | List::Tools => ".efi",
        }
    }

    pub(crate) fn of(place: &str) -> Option<List> {
        List::ALL.into_iter().find(|list| place == list.place() || place == format!("{}/*", list.place()))
    }
}

/// A file that the person has chosen. The path begins with the name of the file or driver.
#[derive(Clone)]
pub struct NewFile {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// Plug-ins that stand in the way of a better driver, with the last system core where they do no harm. Our own
/// builds leave them out: `"use": "never"` in `kexts.json`. Here they are listed, but switched off.
/// VoodooInput is not among them, because a touchpad needs one, and a second one stays off anyway.
pub(crate) const LEFT_OUT: [(&str, Option<&str>); 4] = [
    ("AirportBrcmFixup.kext/Contents/PlugIns/AirPortBrcm4360_Injector.kext", Some("19.99.99")),
    ("IO80211ElCap.kext/Contents/PlugIns/AirPortBrcm4331.kext", None),
    ("IO80211ElCap.kext/Contents/PlugIns/AppleAirPortBrcm43224.kext", None),
    ("AirPort_RTW89.kext/Contents/PlugIns/OwlyAirLinkBridge.kext", None),
];

/// The standard settings of OpenCore 1.0.8, with one entry in every list.
pub(crate) fn template() -> &'static Base {
    static TEMPLATE: OnceLock<Base> = OnceLock::new();
    TEMPLATE.get_or_init(hackbook_config::schema::template)
}

/// The standard value at a place.
pub(crate) fn base(path: &[Step]) -> Option<&'static Base> {
    path.iter().try_fold(template(), |value, step| match (value, step) {
        (Base::Dict(dict), Step::Key(key)) => dict.get(key),
        (Base::Array(items), Step::Index(_)) => items.first(),
        _ => None,
    })
}

pub(crate) fn kind_of(base: &Base) -> Kind {
    match base {
        Base::Dict(_) => Kind::Dict,
        Base::Array(_) => Kind::Array,
        Base::Text(_) => Kind::Text,
        Base::Data(_) => Kind::Data,
        Base::Integer(_) => Kind::Integer,
        Base::Bool(_) => Kind::Bool,
    }
}

/// The lists in a standard value are empty, except for the entry that was asked for.
pub(crate) fn new_value(base: &Base) -> NewValue {
    match base {
        Base::Dict(dict) => NewValue::Dict(dict.iter().map(|(key, value)| (key.clone(), new_value(value))).collect()),
        Base::Array(_) => NewValue::Array(Vec::new()),
        Base::Text(text) => NewValue::Text(text.clone()),
        Base::Data(bytes) => NewValue::Data(bytes.to_vec()),
        Base::Integer(number) => NewValue::Integer(*number),
        Base::Bool(yes) => NewValue::Bool(*yes),
    }
}

/// The standard value for a place where the files have none. OpenCore does not use an entry without its
/// switch, so an entry that gets one stays off.
pub(crate) fn usual(path: &[Step]) -> Option<NewValue> {
    let mut value = base(path).map(new_value)?;
    match (path, &mut value) {
        ([.., Step::Index(_), Step::Key(key)], NewValue::Bool(on)) if key == "Enabled" => *on = false,
        ([.., Step::Index(_)], NewValue::Dict(entry)) => entry.iter_mut().filter(|(key, _)| key == "Enabled").for_each(|(_, on)| *on = NewValue::Bool(false)),
        _ => {}
    }
    Some(value)
}

/// What a value of the wrong kind says, in the kind that belongs there. `None` if that is not clear.
pub(crate) fn converted(value: Value, path: &[Step]) -> Option<NewValue> {
    let wanted = base(path)?;
    match (wanted, value) {
        (Base::Integer(_), Value::Text(text)) => number(&text).ok().map(NewValue::Integer),
        (Base::Bool(_), Value::Text(text)) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" => Some(NewValue::Bool(true)),
            "false" | "no" | "0" => Some(NewValue::Bool(false)),
            _ => None,
        },
        (Base::Bool(_), Value::Integer(number @ (0 | 1))) => Some(NewValue::Bool(number == 1)),
        (Base::Text(_), Value::Integer(number)) => Some(NewValue::Text(number.to_string())),
        // Older versions of OpenCore had only the names of its drivers, and a # in front of those that are off.
        (Base::Dict(_), Value::Text(name)) if path.len() == 3 && path.starts_with(&crate::way("UEFI/Drivers")) => {
            let file = name.trim_start_matches('#').trim();
            let NewValue::Dict(mut entry) = new_value(wanted) else { return None };
            for (key, value) in &mut entry {
                match key.as_str() {
                    "Path" => *value = NewValue::Text(file.to_owned()),
                    "Enabled" => *value = NewValue::Bool(!name.starts_with('#')),
                    _ => {}
                }
            }
            (!file.is_empty()).then_some(NewValue::Dict(entry))
        }
        _ => None,
    }
}

fn number(text: &str) -> Result<i64, EditError> {
    let text = text.trim();
    let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
    let number = match hex {
        // A number with 64 bits is written as a negative one.
        Some(hex) => u64::from_str_radix(hex, 16).ok().map(|number| i64::from_ne_bytes(number.to_ne_bytes())),
        None => text.parse().ok(),
    };
    number.ok_or(EditError::NotNumber)
}

fn bytes(text: &str) -> Result<Vec<u8>, EditError> {
    let digits: Vec<u8> = text.trim().trim_start_matches("0x").chars().filter(|c| !c.is_whitespace())
        .map(|c| c.to_digit(16).and_then(|digit| u8::try_from(digit).ok())).collect::<Option<_>>().ok_or(EditError::NotBytes)?;
    if digits.len() % 2 != 0 {
        return Err(EditError::NotBytes);
    }
    Ok(digits.chunks(2).map(|pair| pair[0] << 4 | pair[1]).collect())
}

fn read(kind: Kind, to: &To) -> Result<NewValue, EditError> {
    Ok(match (kind, to) {
        (Kind::Bool, To::On(on)) => NewValue::Bool(*on),
        (Kind::Text, To::Text(text)) if text.contains(['\n', '\r', '\t']) => return Err(EditError::NotText),
        (Kind::Text, To::Text(text)) => NewValue::Text(text.clone()),
        (Kind::Integer, To::Text(text)) => NewValue::Integer(number(text)?),
        (Kind::Data, To::Text(text)) => NewValue::Data(bytes(text)?),
        _ => return Err(EditError::Other),
    })
}

/// Sets a value, with everything above it that is missing.
pub(crate) fn put(doc: &mut Document, path: &[Step], value: NewValue) -> Result<(), EditError> {
    let there = |doc: &Document, path: &[Step]| doc.get(path).map(|entry| entry.map(|entry| entry.kind())).map_err(|_| EditError::ReadOnly);
    if there(doc, path)?.is_some() {
        doc.apply(&[Change::Replace { path: path.to_vec(), value }])?;
        return Ok(());
    }
    let mut at = path.len();
    let mut value = value;
    while at > 0 {
        at -= 1;
        let Step::Key(key) = &path[at] else { return Err(EditError::NotThere) };
        match there(doc, &path[..at])? {
            Some(Kind::Dict) => {
                doc.apply(&[Change::Insert { path: path[..at].to_vec(), key: key.clone(), value }])?;
                return Ok(());
            }
            Some(_) => return Err(EditError::Other),
            None => value = NewValue::Dict(vec![(key.clone(), value)]),
        }
    }
    Err(EditError::Other)
}

/// The words of the start options.
pub(crate) fn split_options(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

/// `alcid=11` and `alcid=` are the same option. `debug=0x100` is an option of its own only if it
/// is written that way in our list.
fn same_option(word: &str, name: &str) -> bool {
    match name.strip_suffix('=') {
        Some(_) => word.starts_with(name),
        None => word == name,
    }
}

pub(crate) fn option_value<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    split_options(line).into_iter().find(|word| same_option(word, name)).map(|word| &word[name.len()..])
}

pub(crate) fn boot_args() -> Vec<Step> {
    vec![Step::from("NVRAM"), Step::from("Add"), Step::from(APPLE_NVRAM), Step::from("boot-args")]
}

/// The start options. Some programs write them as bytes. An error if nobody can read them.
pub(crate) fn boot_line(doc: &Document) -> Result<Option<String>, EditError> {
    match doc.get(&boot_args()).map_err(|_| EditError::ReadOnly)?.map(|entry| entry.value()) {
        None => Ok(None),
        Some(Value::Text(line)) => Ok(Some(line)),
        Some(Value::Data(bytes)) => {
            let end = bytes.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1);
            let line = String::from_utf8(bytes[..end].to_vec()).map_err(|_| EditError::Other)?;
            if line.chars().any(char::is_control) { Err(EditError::Other) } else { Ok(Some(line)) }
        }
        Some(_) => Err(EditError::Other),
    }
}

impl Editor {
    /// `random` gives fresh bytes from the operating system, for new serial numbers.
    pub fn edit(&mut self, edit: &Edit, random: &dyn Fn() -> Option<[u8; RANDOM_LEN]>) -> Result<(), EditError> {
        if !self.can_change() {
            return Err(EditError::ReadOnly);
        }
        let mut next = self.now.clone();
        match edit {
            Edit::Set { path, to } => {
                let path = steps(path);
                let kind = match next.doc.get(&path).map_err(|_| EditError::ReadOnly)? {
                    Some(entry) => entry.kind(),
                    None => base(&path).map(kind_of).ok_or(EditError::NotThere)?,
                };
                put(&mut next.doc, &path, read(kind, to)?)?;
            }
            Edit::Bit { path, bit, on } => {
                let path = steps(path);
                let old = match next.doc.get(&path).map_err(|_| EditError::ReadOnly)?.map(|entry| entry.value()) {
                    Some(Value::Integer(old)) => old,
                    None => return Err(EditError::NotThere),
                    Some(_) => return Err(EditError::Other),
                };
                let new = if *on { old | i128::from(*bit) } else { old & !i128::from(*bit) };
                put(&mut next.doc, &path, NewValue::Integer(i64::try_from(new).map_err(|_| EditError::Other)?))?;
            }
            Edit::Remove { path } => self.remove(&mut next, &steps(path))?,
            Edit::Move { path, to } => {
                let mut path = steps(path);
                let Some(Step::Index(from)) = path.pop() else { return Err(EditError::Other) };
                next.doc.apply(&[Change::Move { path, from, to: *to }])?;
            }
            Edit::Rename { path, key } => {
                next.doc.apply(&[Change::Rename { path: steps(path), key: name(key)? }])?;
            }
            Edit::AddKey { path, key, kind } => {
                let path = steps(path);
                let kind = if *kind == KeyKind::Group && GROUPS_OF_NAMES.contains(&pattern(&path).as_str()) { KeyKind::List } else { *kind };
                let path = below(&path, name(key)?.as_str());
                // The list itself can be missing too.
                if next.doc.get(&path).map_err(|_| EditError::ReadOnly)?.is_some() {
                    return Err(EditError::ThereAlready);
                }
                put(&mut next.doc, &path, kind.blank())?;
            }
            Edit::AddWord { path, text } => {
                let word = name(text)?;
                let path = steps(path);
                // Not into a list of something else.
                if base(&below(&path, 0)).is_some() {
                    return Err(EditError::Other);
                }
                push(&mut next.doc, &path, read(Kind::Text, &To::Text(word))?)?;
            }
            Edit::AddUsual { path } => {
                let path = steps(path);
                if next.doc.get(&path).map_err(|_| EditError::ReadOnly)?.is_some() {
                    return Err(EditError::ThereAlready);
                }
                let value = usual(&path).ok_or(EditError::NotThere)?;
                put(&mut next.doc, &path, value)?;
            }
            Edit::AddEntry { path } => {
                let path = steps(path);
                let value = usual(&below(&path, 0)).ok_or(EditError::Other)?;
                push(&mut next.doc, &path, value)?;
            }
            Edit::Option { word, value } => {
                let old = boot_line(&self.now.doc)?.unwrap_or_default();
                if word.trim().is_empty() || value.as_deref().unwrap_or_default().contains(char::is_whitespace) || word.contains(char::is_whitespace) {
                    return Err(EditError::NotText);
                }
                let mut words: Vec<String> = split_options(&old).into_iter().map(str::to_owned).collect();
                match value.as_ref().filter(|value| !word.ends_with('=') || !value.is_empty()) {
                    Some(value) => {
                        // `debug=0x100` takes the place of `debug=0x144`: only one of them counts.
                        let key = word.find('=').map(|at| &word[..=at]);
                        let same = |known: &str| same_option(known, word) || key.is_some_and(|key| known.starts_with(key));
                        let place = words.iter().position(|known| same(known));
                        words.retain(|known| !same(known));
                        words.insert(place.unwrap_or(words.len()), format!("{word}{value}"));
                    }
                    None => words.retain(|known| !same_option(known, word)),
                }
                let new = words.join(" ");
                if new != split_options(&old).join(" ") {
                    put(&mut next.doc, &boot_args(), NewValue::Text(new))?;
                }
            }
            Edit::Sound { number } => self.use_sound(&mut next, *number)?,
            Edit::NewNumbers => self.new_numbers(&mut next, random)?,
            Edit::Fix { id } => self.fix(&mut next, id, random)?,
        }
        self.step(next);
        Ok(())
    }

    fn use_sound(&self, next: &mut State, number: u16) -> Result<(), EditError> {
        let devices = way("DeviceProperties/Add");
        let names: Vec<String> = self.get(&devices).filter(|all| all.kind() == Kind::Dict).map(|all| all.keys().map(str::to_owned).collect()).unwrap_or_default();
        let places: Vec<Vec<Step>> = names.into_iter().map(|name| below(&below(&devices, name.as_str()), "layout-id")).filter(|place| self.get(place).is_some()).collect();
        for place in &places {
            put(&mut next.doc, place, NewValue::Data(u32::from(number).to_le_bytes().to_vec()))?;
        }
        // The start option wins over the value of the device, so it can't keep another number.
        let old = boot_line(&self.now.doc)?.unwrap_or_default();
        let has_option = option_value(&old, "alcid=").is_some();
        if !has_option && places.is_empty() && !self.has_kext("AppleALC.kext") {
            return Err(EditError::NotThere);
        }
        if has_option || places.is_empty() {
            let mut words: Vec<String> = split_options(&old).into_iter().filter(|word| !word.starts_with("alcid=")).map(str::to_owned).collect();
            words.push(format!("alcid={number}"));
            put(&mut next.doc, &boot_args(), NewValue::Text(words.join(" ")))?;
        }
        Ok(())
    }

    pub(crate) fn new_numbers(&self, next: &mut State, random: &dyn Fn() -> Option<[u8; RANDOM_LEN]>) -> Result<(), EditError> {
        let model = self.text("PlatformInfo/Generic/SystemProductName").and_then(|model| model.parse().ok()).ok_or(EditError::NoNumbers)?;
        let made = MacIdentity::create(&model, &random().ok_or(EditError::NoNumbers)?, &[]).map_err(|_| EditError::NoNumbers)?;
        let generic = way("PlatformInfo/Generic");
        for (key, value) in [
            ("SystemSerialNumber", NewValue::Text(made.serial().to_owned())),
            ("MLB", NewValue::Text(made.board_serial().to_owned())),
            ("SystemUUID", NewValue::Text(made.uuid().to_owned())),
            ("ROM", NewValue::Data(made.rom().to_vec())),
        ] {
            put(&mut next.doc, &below(&generic, key), value)?;
        }
        Ok(())
    }

    fn remove(&self, next: &mut State, path: &[Step]) -> Result<(), EditError> {
        let entry = match path.last() {
            Some(Step::Index(index)) => Some(*index),
            _ => None,
        };
        let Some((list, index)) = List::of(&pattern(path)).zip(entry) else {
            next.doc.apply(&[Change::Remove { path: path.to_vec() }])?;
            return Ok(());
        };
        let file = entries(&self.now.doc, list).get(index).cloned().unwrap_or_default();
        next.doc.apply(&[Change::Remove { path: path.to_vec() }])?;
        let used = |doc: &Document| entries(doc, list).iter().any(|other| other.eq_ignore_ascii_case(&file));
        if file.is_empty() || used(&next.doc) || kext::parent(&file).is_some() {
            return Ok(());
        }
        if list == List::Kexts {
            remove_plugins(&mut next.doc, &file, |_| true)?;
        }
        let whole = self.spot.inside(list.folder(), &file);
        next.files.retain(|known, _| !known.eq_ignore_ascii_case(&whole) && !starts_in(known, &whole));
        next.kexts.retain(|kext| list != List::Kexts || (!kext.path.eq_ignore_ascii_case(&file) && !starts_in(&kext.path, &file)));
        Ok(())
    }

    /// Adds a driver, table or tool with its files. One with the same name is replaced, and its
    /// entry stays. `kernel` is the first and last system core of a new driver.
    pub fn add(&mut self, list: List, files: Vec<NewFile>, kernel: Option<(&str, &str)>) -> Result<(), EditError> {
        let next = self.with_files(list, files, kernel)?;
        self.step(next);
        Ok(())
    }

    pub(crate) fn with_files(&self, list: List, files: Vec<NewFile>, kernel: Option<(&str, &str)>) -> Result<State, EditError> {
        if !self.can_change() {
            return Err(EditError::ReadOnly);
        }
        let first = files.first().ok_or(EditError::WrongFile)?;
        let top = first.path.split('/').next().unwrap_or_default().to_owned();
        let right = top.len() > list.ending().len()
            && top.to_ascii_lowercase().ends_with(list.ending())
            && files.iter().all(|file| file.path == top || starts_in(&file.path, &top))
            && files.iter().all(|file| file.path.split('/').all(|part| !part.is_empty() && part != ".." && part != "." && !part.contains(['\\', ':'])));
        if !right || (list != List::Kexts && files.len() != 1) || files.iter().any(|file| list != List::Kexts && file.path != top) {
            return Err(EditError::WrongFile);
        }
        // Only what the ending says.
        let good = match list {
            List::Kexts => files.iter().any(|file| file.path.eq_ignore_ascii_case(&format!("{top}/Contents/Info.plist")) || file.path.eq_ignore_ascii_case(&format!("{top}/Info.plist"))),
            List::Tables => first.bytes.len() > 36 && matches!(first.bytes.get(..4), Some(b"SSDT" | b"DSDT" | b"DMAR" | b"APIC")),
            List::Drivers | List::Tools => first.bytes.starts_with(b"MZ"),
        };
        if !good {
            return Err(EditError::WrongFile);
        }
        let mut next = self.now.clone();
        let whole = self.spot.inside(list.folder(), &top);
        // The name that is there already stays as it is written. Linux tells large and small letters
        // apart, and the entry has to find the new files.
        let there = self.now.files.keys().find(|file| file.eq_ignore_ascii_case(&whole) || starts_in(file, &whole));
        let there = there.and_then(|file| file.get(whole.len() - top.len()..whole.len())).map(str::to_owned);
        let real = there.or_else(|| entries(&self.now.doc, list).into_iter().find(|file| file.eq_ignore_ascii_case(&top))).unwrap_or_else(|| top.clone());
        let files: Vec<NewFile> = files.into_iter().map(|file| NewFile { path: format!("{real}{}", &file.path[top.len()..]), bytes: file.bytes }).collect();
        let top = real;
        next.files.retain(|known, _| !known.eq_ignore_ascii_case(&whole) && !starts_in(known, &whole));
        let bytes: BTreeMap<String, Arc<[u8]>> = files.into_iter().map(|file| (file.path, Arc::from(file.bytes))).collect();
        for (path, bytes) in &bytes {
            next.files.insert(self.spot.inside(list.folder(), path), Some(bytes.clone()));
        }
        if list == List::Kexts {
            next.kexts.retain(|kext| !kext.path.eq_ignore_ascii_case(&top) && !starts_in(&kext.path, &top));
            let new: Vec<Kext> = kext::plists(bytes.keys().cloned()).into_iter()
                .filter_map(|(path, plist)| Kext::read(&path, &plist, bytes.get(&format!("{path}/{plist}"))?.to_vec())).collect();
            if !new.iter().any(|kext| kext.path == top) {
                return Err(EditError::WrongFile);
            }
            next.kexts.extend(new.iter().cloned());
            next.kexts.sort_by(|a, b| a.path.cmp(&b.path));
            add_kext_entries(&mut next, &top, &new, kernel, true)?;
        } else if !entries(&next.doc, list).iter().any(|known| known.eq_ignore_ascii_case(&top)) {
            push_file(&mut next.doc, list, &top, true)?;
        }
        Ok(next)
    }

    /// A driver of our list, with its files. The menu with pictures also brings what is in the
    /// folder `Resources`, and is switched on.
    pub fn add_known(&mut self, driver: &KnownDriver, files: Vec<NewFile>) -> Result<(), EditError> {
        let (pictures, files): (Vec<NewFile>, Vec<NewFile>) = files.into_iter().partition(|file| starts_in(&file.path, RESOURCES));
        let mut next = self.with_files(driver.list, files, Some((&driver.min, &driver.max)))?;
        if driver.file == PICTURE_MENU {
            self.use_pictures(&mut next, pictures)?;
        }
        if driver.file == APPLE_HFS_OLD {
            self.use_old_hfs(&mut next)?;
        }
        self.step(next);
        Ok(())
    }

    /// Switches the start logs on or off. `files` are `OpenCore.efi` and its drivers from the
    /// variant that fits. They take the place of files that are there, and nothing is added.
    pub fn use_logs(&mut self, on: bool, files: Vec<NewFile>) -> Result<(), EditError> {
        if !self.can_change() {
            return Err(EditError::ReadOnly);
        }
        let mut next = self.now.clone();
        for file in files {
            if !file.bytes.starts_with(b"MZ") {
                return Err(EditError::WrongFile);
            }
            let path = if file.path == OPENCORE_FILE { format!("{}/{OPENCORE_FILE}", self.spot.oc) } else { self.spot.inside(List::Drivers.folder(), &file.path) };
            if let Some(there) = self.file(&path).map(str::to_owned) {
                next.files.insert(there, Some(Arc::from(file.bytes)));
            }
        }
        self.log_settings(&mut next, on)?;
        self.step(next);
        Ok(())
    }

    /// The other places where a log can go stay. Fast writing (128) can damage the drive, so it goes.
    pub(crate) fn log_settings(&self, next: &mut State, on: bool) -> Result<(), EditError> {
        let debug = way("Misc/Debug");
        let old = match self.at("Misc/Debug/Target").map(|entry| entry.value()) {
            Some(Value::Integer(old)) => i64::try_from(old).unwrap_or(0),
            _ => 0,
        };
        let target = if on { (old | LOG_TO_FILE) & !0x80 } else { old & !(LOG_TO_FILE ^ LOG_TO_SCREEN) & !0x80 };
        put(&mut next.doc, &below(&debug, "Target"), NewValue::Integer(target))?;
        for key in ["AppleDebug", "ApplePanic"] {
            put(&mut next.doc, &below(&debug, key), NewValue::Bool(on))?;
        }
        // Without the list of drivers, OpenCore throws the crash report of macOS 10.15 and newer away.
        put(&mut next.doc, &way(SHORT_CRASH), NewValue::Bool(!on))?;
        if on {
            // Writing is slow, and the PC would restart in the middle.
            put(&mut next.doc, &below(&debug, "DisableWatchDog"), NewValue::Bool(true))?;
        }
        Ok(())
    }

    /// Another look for the start menu. `pictures` are the files of Hackbook's own one, and nothing for
    /// a look that is in the files already. The files of the look before stay.
    pub fn use_look(&mut self, look: &str, pictures: Vec<NewFile>) -> Result<(), EditError> {
        if !self.can_change() {
            return Err(EditError::ReadOnly);
        }
        let mut next = self.now.clone();
        if !pictures.is_empty() {
            self.put_look(&mut next, pictures)?;
        }
        put(&mut next.doc, &below(&way("Misc/Boot"), "PickerVariant"), NewValue::Text(look.into()))?;
        self.show_pictures(&mut next)?;
        self.step(next);
        Ok(())
    }

    /// Pictures that are there and complete stay: the person may have chosen another look.
    fn use_pictures(&self, next: &mut State, pictures: Vec<NewFile>) -> Result<(), EditError> {
        if !self.has_pictures() {
            self.put_look(next, pictures)?;
        }
        self.show_pictures(next)
    }

    fn put_look(&self, next: &mut State, pictures: Vec<NewFile>) -> Result<(), EditError> {
        let boot = way("Misc/Boot");
        for file in pictures {
            let path = self.spot.inside(RESOURCES, &file.path[RESOURCES.len() + 1..]);
            next.files.retain(|known, _| !known.eq_ignore_ascii_case(&path));
            next.files.insert(path, Some(Arc::from(file.bytes)));
        }
        // The own pictures of a drive (1) and names from files (4) don't fit to the look.
        let old = match self.at("Misc/Boot/PickerAttributes").map(|entry| entry.value()) {
            Some(Value::Integer(old)) => i64::try_from(old & !(1 | LABELS_FROM_FILES)).unwrap_or(0),
            _ => 0,
        };
        put(&mut next.doc, &below(&boot, "PickerVariant"), NewValue::Text(MENU_THEME.into()))?;
        put(&mut next.doc, &below(&boot, "PickerAttributes"), NewValue::Integer(old | MENU_LOOK))
    }

    fn show_pictures(&self, next: &mut State) -> Result<(), EditError> {
        put(&mut next.doc, &below(&way("Misc/Boot"), "PickerMode"), NewValue::Text("External".into()))?;
        self.switch_driver(next, PICTURE_MENU, true)
    }

    /// Switches every entry of a driver of OpenCore on or off.
    pub(crate) fn switch_driver(&self, next: &mut State, driver: &str, on: bool) -> Result<(), EditError> {
        for (index, file) in entries(&next.doc, List::Drivers).iter().enumerate().filter(|(_, file)| file.eq_ignore_ascii_case(driver)) {
            let entry = below(&way(List::Drivers.place()), index);
            let is_text = next.doc.get(&entry).ok().flatten().is_some_and(|entry| entry.kind() == Kind::Text);
            let (path, value) = if is_text {
                (entry, NewValue::Text(if on { file.clone() } else { format!("#{file}") }))
            } else {
                (below(&entry, "Enabled"), NewValue::Bool(on))
            };
            put(&mut next.doc, &path, value)?;
        }
        Ok(())
    }

    /// Apple's driver that runs on every processor takes the place of the other one. Both together would do the same twice.
    pub(crate) fn use_old_hfs(&self, next: &mut State) -> Result<(), EditError> {
        if !entries(&next.doc, List::Drivers).iter().any(|file| file.eq_ignore_ascii_case(APPLE_HFS_OLD)) {
            push_file(&mut next.doc, List::Drivers, APPLE_HFS_OLD, true)?;
        }
        self.switch_driver(next, APPLE_HFS_OLD, true)?;
        self.switch_driver(next, APPLE_HFS, false)
    }

    /// Puts a file that is in the folder already into the list, switched off: nobody knows why it was not in it.
    pub(crate) fn list_file(&self, next: &mut State, list: List, file: &str) -> Result<(), EditError> {
        if list != List::Kexts {
            return push_file(&mut next.doc, list, file, false);
        }
        let new: Vec<Kext> = next.kexts.iter().filter(|kext| kext.path == file || starts_in(&kext.path, file)).cloned().collect();
        add_kext_entries(next, file, &new, self.kernel_of(file), false)
    }

    /// The first and last system core of a driver of our list. Nothing if its versions there don't agree.
    fn kernel_of(&self, file: &str) -> Option<(&str, &str)> {
        let mut all = self.known.drivers.iter().filter(|known| known.list == List::Kexts && known.file.eq_ignore_ascii_case(file)).map(|known| (known.min.as_str(), known.max.as_str()));
        let first = all.next()?;
        all.all(|other| other == first).then_some(first)
    }
}

fn name(key: &str) -> Result<String, EditError> {
    let key = key.trim();
    if key.is_empty() { Err(EditError::NoName) } else { Ok(key.to_owned()) }
}

/// The files that a list names.
pub(crate) fn entries(doc: &Document, list: List) -> Vec<String> {
    let entries = doc.get(&way(list.place())).ok().flatten().filter(|entry| entry.kind() == Kind::Array);
    let count = entries.map_or(0, |entry| entry.len());
    (0..count).map(|index| {
        let entry = below(&way(list.place()), index);
        // OpenCore before 0.7.3 has only the names, and a # in front of those that are off.
        if let Some(name) = doc.get(&entry).ok().flatten().and_then(text) {
            return name.trim_start_matches('#').replace('\\', "/");
        }
        let path = below(&entry, list.key());
        doc.get(&path).ok().flatten().and_then(text).unwrap_or_default().replace('\\', "/")
    }).collect()
}

pub(crate) fn push(doc: &mut Document, list: &[Step], value: NewValue) -> Result<(), EditError> {
    match doc.get(list).map_err(|_| EditError::ReadOnly)?.map(|entry| (entry.kind(), entry.len())) {
        Some((Kind::Array, at)) => Ok(doc.apply(&[Change::Push { path: list.to_vec(), at, value }])?),
        Some(_) => Err(EditError::Other),
        None => put(doc, list, NewValue::Array(vec![value])),
    }
}

/// The usual entry of a list with these values in it.
fn entry_with(list: List, values: &[(&str, NewValue)]) -> Result<NewValue, EditError> {
    let NewValue::Dict(mut entry) = base(&below(&way(list.place()), 0)).map(new_value).ok_or(EditError::Other)? else { return Err(EditError::Other) };
    for (key, value) in &mut entry {
        if let Some((_, new)) = values.iter().find(|(known, _)| known == key) {
            *value = new.clone();
        }
    }
    Ok(NewValue::Dict(entry))
}

fn push_file(doc: &mut Document, list: List, file: &str, on: bool) -> Result<(), EditError> {
    let plain = file.strip_suffix(list.ending()).unwrap_or(file);
    let first = doc.get(&below(&way(list.place()), 0)).ok().flatten().map(|entry| entry.kind());
    let text = |text: &str| NewValue::Text(text.to_owned());
    if first == Some(Kind::Text) {
        return push(doc, &way(list.place()), if on { text(file) } else { text(&format!("#{file}")) });
    }
    let mut values = vec![("Path", text(file)), ("Enabled", NewValue::Bool(on)), ("Comment", text(""))];
    if list == List::Tools {
        values.push(("Name", text(plain)));
        values.push(("Auxiliary", NewValue::Bool(true)));
    }
    push(doc, &way(list.place()), entry_with(list, &values)?)
}

/// Takes the entries of plug-ins out for which `gone` is true.
fn remove_plugins(doc: &mut Document, kext: &str, gone: impl Fn(&str) -> bool) -> Result<(), EditError> {
    let changes: Vec<Change> = entries(doc, List::Kexts).iter().enumerate().rev()
        .filter(|(_, file)| starts_in(file, kext) && gone(file))
        .map(|(index, _)| Change::Remove { path: kext::entry_path(index) }).collect();
    Ok(doc.apply(&changes)?)
}

/// Lists the driver and its plug-ins, if they are not in the list yet, and corrects those that are. `on`: the
/// new ones are switched on, except for those that would do harm.
fn add_kext_entries(next: &mut State, top: &str, new: &[Kext], kernel: Option<(&str, &str)>, on: bool) -> Result<(), EditError> {
    remove_plugins(&mut next.doc, top, |file| !new.iter().any(|kext| kext.path.eq_ignore_ascii_case(file)))?;
    let mut new: Vec<&Kext> = new.iter().collect();
    // The driver itself, then its plug-ins.
    new.sort_by_key(|kext| (kext.path != top, kext.path.clone()));
    let had = entries(&next.doc, List::Kexts).iter().any(|file| file.eq_ignore_ascii_case(top));
    for kext in new {
        let listed = entries(&next.doc, List::Kexts);
        let text = |text: &str| NewValue::Text(text.to_owned());
        let program = kext.executable.clone().unwrap_or_default();
        if listed.iter().any(|file| file.eq_ignore_ascii_case(&kext.path)) {
            for (index, _) in listed.iter().enumerate().filter(|(_, file)| file.eq_ignore_ascii_case(&kext.path)) {
                let entry = kext::entry_path(index);
                put(&mut next.doc, &below(&entry, "ExecutablePath"), text(&program))?;
                put(&mut next.doc, &below(&entry, "PlistPath"), text(&kext.plist))?;
            }
            continue;
        }
        // Two drivers with one name can't both run. VoodooInput is in several of them.
        let twice = listed.iter().enumerate().any(|(index, file)| {
            let on = next.doc.get(&below(&kext::entry_path(index), "Enabled")).ok().flatten().map(|entry| entry.value());
            let same = next.kexts.iter().find(|other| other.path.eq_ignore_ascii_case(file)).is_some_and(|other| other.identifier == kext.identifier);
            on == Some(Value::Bool(true)) && same
        });
        let (min, max) = kernel.unwrap_or_default();
        let left_out = LEFT_OUT.iter().find(|(path, _)| path.eq_ignore_ascii_case(&kext.path));
        let max = left_out.and_then(|(_, last)| *last).unwrap_or(max);
        let entry = entry_with(List::Kexts, &[
            ("BundlePath", text(&kext.path)),
            ("ExecutablePath", text(&program)),
            ("PlistPath", text(&kext.plist)),
            ("MinKernel", text(min)),
            ("MaxKernel", text(max)),
            ("Comment", text("")),
            // A new plug-in of a driver that was there already waits for a yes.
            ("Enabled", NewValue::Bool(on && !twice && left_out.is_none() && (!had || kext.path == top))),
        ])?;
        push(&mut next.doc, &way("Kernel/Add"), entry)?;
    }
    let order = right_order(next, true);
    reorder(&mut next.doc, &order)
}

/// The numbers of the entries in an order where each driver comes after those that it needs. The
/// others stay as they are, also those that are switched off. `sound`: also where only the sound depends on it.
pub(crate) fn right_order(state: &State, sound: bool) -> Vec<usize> {
    let files = entries(&state.doc, List::Kexts);
    let on = |index: usize| matches!(state.doc.get(&below(&kext::entry_path(index), "Enabled")).ok().flatten().map(|entry| entry.value()), Some(Value::Bool(true)));
    let kexts: Vec<Option<&Kext>> = files.iter().enumerate().map(|(index, file)| state.kexts.iter().find(|kext| on(index) && kext.path.eq_ignore_ascii_case(file))).collect();
    fn named(kext: Option<&Kext>, name: &str) -> bool {
        kext.is_some_and(|kext| kext.name().eq_ignore_ascii_case(name))
    }
    fn visit(at: usize, kexts: &[Option<&Kext>], sound: bool, seen: &mut [bool], order: &mut Vec<usize>) {
        if std::mem::replace(&mut seen[at], true) {
            return;
        }
        for library in kexts[at].into_iter().flat_map(|kext| &kext.libraries) {
            // One of them is enough, if it is there twice.
            if let Some(other) = kexts.iter().position(|kext| kext.is_some_and(|kext| kext.identifier == *library)) {
                visit(other, kexts, sound, seen, order);
            }
        }
        // It needs nothing from NootedRed, but the sound of the screen cable only works behind it.
        if sound && named(kexts[at], "AppleALC") {
            if let Some(other) = kexts.iter().position(|kext| named(*kext, "NootedRed")) {
                visit(other, kexts, sound, seen, order);
            }
        }
        order.push(at);
    }
    let (mut seen, mut order) = (vec![false; kexts.len()], Vec::new());
    (0..kexts.len()).for_each(|at| visit(at, &kexts, sound, &mut seen, &mut order));
    order
}

pub(crate) fn reorder(doc: &mut Document, order: &[usize]) -> Result<(), EditError> {
    let mut now: Vec<usize> = (0..order.len()).collect();
    let mut changes = Vec::new();
    for (to, wanted) in order.iter().enumerate() {
        let from = now.iter().position(|at| at == wanted).ok_or(EditError::Other)?;
        if from != to {
            let moved = now.remove(from);
            now.insert(to, moved);
            changes.push(Change::Move { path: way("Kernel/Add"), from, to });
        }
    }
    Ok(doc.apply(&changes)?)
}

/// Every start option that we can explain and that is not a value.
pub(crate) fn known_option(word: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    words::OPTIONS.iter().find(|(name, ..)| same_option(word, name))
}
