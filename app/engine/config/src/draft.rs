//! The config while the rules fill it in. Two rules that want different values for the same
//! key are an error: the last one must not win silently.

use std::collections::BTreeMap;

use hackbook_types::{Bytes, DeviceKey, Evidence, Message, MessageKey, PciDevicePath, PropertyValue, RuleId};

use crate::plist::Value;
use crate::schema::{Node, OcConfig};
use crate::special::Special;
use crate::{ConfigDecision, ConfigError};

pub(crate) const APPLE_NVRAM: &str = "7C436110-AB2A-4BBB-A880-FE41995C9F82";
pub(crate) const RESTRICT_EVENTS_NVRAM: &str = "4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102";
pub(crate) const OPENCORE_NVRAM: &str = "4D1EDE05-38C7-4A6A-9CC6-4BCCA8B38C14";

/// The kernel has a buffer of 1024 bytes with the ending zero.
pub(crate) const MAX_BOOT_ARGS: usize = 1023;

/// Never in our files (05, 3.12.2 and CK-15): they switch graphics or protection off, or
/// force kexts onto a macOS that they were not made for.
const FORBIDDEN_ARGS: [&str; 11] = [
    "-igfxvesa", "-radvesa", "amfi", "amfi_get_out_of_my_way", "ipc_control_port_options", "-lilubetaall",
    "-lilubeta", "-wegbeta", "-alcbeta", "-revbeta", "-amfipassbeta",
];

/// The part before `=`. Two arguments with the same name exclude each other.
pub(crate) fn argument_name(argument: &str) -> &str {
    argument.split('=').next().unwrap_or(argument)
}

/// `special`: a few graphics drivers can't do without some of them.
pub(crate) fn is_allowed_argument(argument: &str, special: Special) -> bool {
    !FORBIDDEN_ARGS.contains(&argument_name(argument)) || special.allows(argument)
}

/// Our own bundled values. The conversion can't lose anything.
pub(crate) fn u32_bytes(number: u32) -> Bytes {
    number.to_le_bytes().into()
}

pub(crate) struct Note {
    pub path: Vec<String>,
    /// Only for one part of a value, such as one boot argument.
    pub value: Option<String>,
    pub rule: RuleId,
    pub reason: MessageKey,
    pub evidence: Evidence,
}

/// A rule and how sure it is.
#[derive(Clone)]
pub(crate) struct Why {
    pub rule: RuleId,
    pub reason: MessageKey,
    pub evidence: Evidence,
}

pub(crate) const fn why(rule: &'static str, reason: &'static str, evidence: Evidence) -> Why {
    Why { rule: RuleId::from_static(rule), reason: MessageKey::from_static(reason), evidence }
}

impl Why {
    pub fn with_rule(rule: &RuleId, reason: &'static str, evidence: Evidence) -> Why {
        Why { rule: rule.clone(), reason: MessageKey::from_static(reason), evidence }
    }
}

/// What the variants need to know about the choice of built-in graphics.
pub(crate) struct IgpuChoice {
    pub path: String,
    pub key: String,
    pub next: Option<Bytes>,
}

#[derive(Default)]
pub(crate) struct Draft {
    pub special: Special,
    pub config: OcConfig,
    pub notes: Vec<Note>,
    pub notices: Vec<Message>,
    pub args: Vec<String>,
    pub igpu: Option<IgpuChoice>,
}

impl Draft {
    /// Remembers why a setting has its value. The value itself is read from the finished
    /// config, so that the two can't differ.
    pub fn note(&mut self, path: &str, why: Why) {
        self.note_at(path.split('/').map(str::to_owned).collect(), None, why);
    }

    fn note_at(&mut self, path: Vec<String>, value: Option<String>, why: Why) {
        self.notes.push(Note { path, value, rule: why.rule, reason: why.reason, evidence: why.evidence });
    }

    pub fn notice(&mut self, message: Message) {
        if !self.notices.contains(&message) {
            self.notices.push(message);
        }
    }

    pub fn argument(&mut self, argument: &str, why: Why) -> Result<(), ConfigError> {
        let path = || vec!["NVRAM".into(), "Add".into(), APPLE_NVRAM.into(), "boot-args".into()];
        let plain = !argument.is_empty() && argument.bytes().all(|b| b.is_ascii_graphic());
        if !plain || !is_allowed_argument(argument, self.special) {
            return Err(ConfigError::ForbiddenArgument { rule: why.rule });
        }
        match self.args.iter().find(|known| argument_name(known) == argument_name(argument)) {
            Some(known) if known != argument => Err(ConfigError::Conflict { key_path: path().join("/"), rule: why.rule }),
            Some(_) => Ok(()),
            None => {
                self.args.push(argument.to_owned());
                self.note_at(path(), Some(argument.to_owned()), why);
                Ok(())
            }
        }
    }

    pub fn property(&mut self, path: &str, name: &str, value: Value, why: Why) -> Result<(), ConfigError> {
        let place = vec!["DeviceProperties".into(), "Add".into(), path.to_owned(), name.to_owned()];
        put(self.config.DeviceProperties.Add.entry(path.to_owned()).or_default(), name, value, &place, &why)?;
        self.note_at(place, None, why);
        Ok(())
    }

    /// `forced` also lists the name under `Delete`, because OpenCore does not replace a
    /// variable that exists already.
    pub fn nvram(&mut self, guid: &str, name: &str, value: Value, forced: bool, why: Why) -> Result<(), ConfigError> {
        let place = vec!["NVRAM".into(), "Add".into(), guid.to_owned(), name.to_owned()];
        put(self.config.NVRAM.Add.entry(guid.to_owned()).or_default(), name, value, &place, &why)?;
        if forced {
            let names = self.config.NVRAM.Delete.entry(guid.to_owned()).or_default();
            if !names.iter().any(|known| known == name) {
                names.push(name.to_owned());
            }
        }
        self.note_at(place, None, why);
        Ok(())
    }

    /// Writes the start arguments. Nothing may add one afterwards.
    pub fn finish_arguments(&mut self) -> Result<(), ConfigError> {
        let text = self.args.join(" ");
        if text.len() > MAX_BOOT_ARGS {
            return Err(ConfigError::TooManyArguments { bytes: text.len() });
        }
        if text.len() > 800 {
            self.notice(Message::warning("config.manyArguments").with("bytes", text.len()));
        }
        let why = why("05.3.12.2", "config.startArguments", Evidence::Verified);
        self.nvram(APPLE_NVRAM, "boot-args", Value::Text(text), true, why)
    }

    pub fn decisions(&self) -> Vec<ConfigDecision> {
        let config = self.config.to_value();
        let shown = |note: &Note| {
            // The only values that are private.
            if note.path.starts_with(&["PlatformInfo".to_owned(), "Generic".to_owned()])
                && note.path.last().is_some_and(|key| ["MLB", "ROM", "SystemSerialNumber", "SystemUUID"].contains(&key.as_str()))
            {
                return "[hidden]".to_owned();
            }
            note.value.clone().or_else(|| config.at(&note.path).map(Value::describe)).unwrap_or_default()
        };
        let all = self.notes.iter().map(|note| ConfigDecision {
            key_path: note.path.join("/"),
            value: shown(note),
            rule: note.rule.clone(),
            reason: note.reason.clone(),
            evidence: note.evidence,
        });
        all.collect()
    }
}

fn put(
    dict: &mut BTreeMap<String, Value>,
    name: &str,
    value: Value,
    place: &[String],
    why: &Why,
) -> Result<(), ConfigError> {
    match dict.get(name) {
        Some(known) if *known != value => {
            Err(ConfigError::Conflict { key_path: place.join("/"), rule: why.rule.clone() })
        }
        _ => {
            dict.insert(name.to_owned(), value);
            Ok(())
        }
    }
}

pub(crate) fn property_value(value: &PropertyValue) -> Value {
    match value {
        PropertyValue::Data(bytes) => Value::Data(bytes.clone()),
        PropertyValue::Text(text) => Value::Text(text.clone()),
        PropertyValue::Bool(yes) => Value::Bool(*yes),
    }
}

/// The PCI path of a device in OpenCore's form.
pub(crate) fn device_path(profile: &hackbook_types::HardwareProfile, key: &DeviceKey) -> Option<String> {
    profile.pci_function(key)?.path.as_ref().map(PciDevicePath::to_string)
}
