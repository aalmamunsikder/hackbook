//! Messages. The engine names what happened; the app holds the wording.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{DeviceKey, MacRelease};

key_type! {
    /// Names a text in the message catalogue, for example `compat.cpuTooOld`.
    MessageKey
}

key_type! {
    /// Names something the user can do next, for example `scanAgain`.
    ActionKey
}

key_type! {
    /// The number of a rule in the specs, for example `02.I12` or `03.P7`.
    /// Shown under "Details", so that a wrong result can be traced.
    RuleId
}

/// How much attention a message needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Info,
    Warning,
    /// The user can't go on without dealing with this.
    Blocker,
}

/// A text for the user, as a key and the words that go into its gaps.
/// Never put serial numbers, network names, user names or file paths in `args`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub key: MessageKey,
    #[serde(default)]
    pub args: BTreeMap<String, String>,
    pub severity: Severity,
    /// The devices it is about, so that the app can show it beside them. Empty means that the
    /// message is not about single devices, or that its place says it already.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<DeviceKey>,
    /// The macOS it is about, for a message that does not already belong to a release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<MacRelease>,
}

impl Message {
    pub fn new(severity: Severity, key: MessageKey) -> Self {
        Message { key, args: BTreeMap::new(), severity, devices: Vec::new(), release: None }
    }

    pub fn info(key: &'static str) -> Self {
        Message::new(Severity::Info, MessageKey::from_static(key))
    }

    pub fn warning(key: &'static str) -> Self {
        Message::new(Severity::Warning, MessageKey::from_static(key))
    }

    pub fn blocker(key: &'static str) -> Self {
        Message::new(Severity::Blocker, MessageKey::from_static(key))
    }

    /// Fills the gap `{name}` of the text.
    pub fn with(mut self, name: &str, value: impl ToString) -> Self {
        self.args.insert(name.to_owned(), value.to_string());
        self
    }

    /// Names the devices it is about.
    pub fn about(mut self, devices: impl IntoIterator<Item = DeviceKey>) -> Self {
        self.devices.extend(devices);
        self
    }

    /// Names the macOS it is about.
    pub fn for_release(mut self, release: MacRelease) -> Self {
        self.release = Some(release);
        self
    }
}

/// An error that the user sees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserError {
    /// A short code for "Details" and for support, for example `E05`.
    pub code: String,
    pub message: Message,
    pub data_state: DataState,
    /// The one next step that we suggest.
    pub action: ActionKey,
}

/// The first question after any error: is my data still fine?
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DataState {
    NothingChanged,
    /// The USB stick was changed and cannot be used yet. The PC itself was not changed.
    StickNotReady,
    StickReady,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_a_round_trip() {
        let error = UserError {
            code: "E05".into(),
            message: Message::blocker("detect.noGpu").with("count", 0),
            data_state: DataState::NothingChanged,
            action: ActionKey::from_static("scanAgain"),
        };
        let json = serde_json::to_string(&error).unwrap();
        assert!(json.contains(r#""dataState":"nothingChanged""#), "{json}");
        assert_eq!(serde_json::from_str::<UserError>(&json).unwrap(), error);
    }

    #[test]
    fn a_message_says_what_it_is_about() {
        let drive = DeviceKey::numbered(crate::ChildKind::Drive, 1);
        let message = Message::info("example.note").about([drive.clone()]).for_release(MacRelease::Sonoma);
        let json = serde_json::to_string(&message).unwrap();
        assert_eq!(serde_json::from_str::<Message>(&json).unwrap(), message);
        assert_eq!((message.devices, message.release), (vec![drive], Some(MacRelease::Sonoma)));
        // A message without them looks as before, and an old one can still be read.
        let old = r#"{"key":"example.note","args":{},"severity":"info"}"#;
        assert_eq!(serde_json::to_string(&Message::info("example.note")).unwrap(), old);
        assert_eq!(serde_json::from_str::<Message>(old).unwrap(), Message::info("example.note"));
    }

    #[test]
    fn keys_are_plain() {
        assert_eq!("02.I12".parse::<RuleId>().unwrap(), RuleId::from_static("02.I12"));
        for bad in ["", "two words", "../x/y", "a\nb", "schlüssel"] {
            assert!(bad.parse::<MessageKey>().is_err(), "{bad}");
        }
        assert!("x".repeat(81).parse::<ActionKey>().is_err());
    }

    #[test]
    fn a_blocker_is_the_most_severe() {
        assert!(Severity::Info < Severity::Warning && Severity::Warning < Severity::Blocker);
    }
}
