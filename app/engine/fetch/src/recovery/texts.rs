//! The English wording of what only the download of macOS says: its own errors, the notice
//! about another image, and the steps. Same form as in `hackbook-prepare`, which has the
//! words for all other errors of this crate, such as `fetch.offline`.

use hackbook_types::{Message, MessageKey};

/// One text with its gaps still open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    pub key: &'static str,
    pub title: &'static str,
    pub body: &'static str,
    /// The one next step. Empty if the user has nothing to do.
    pub next: &'static str,
}

/// A text that is ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filled {
    pub title: String,
    pub body: String,
    pub next: String,
}

/// `None` for a key of another crate.
pub fn text(key: &MessageKey) -> Option<&'static Text> {
    TEXTS.iter().find(|text| text.key == key.as_str())
}

/// The text of a message. The only gap is `{macos}`.
pub fn fill(message: &Message) -> Option<Filled> {
    let text = text(&message.key)?;
    let macos = message.args.get("macos").map_or("macOS", String::as_str);
    let fill = |template: &str| template.replace("{macos}", macos);
    Some(Filled { title: fill(text.title), body: fill(text.body), next: fill(text.next) })
}

/// Before the size is known: asking Apple.
pub const STEP_ASK: &str = "fetch.apple.stepAsk";
/// [`crate::FetchStage::Recovery`], once it has a total.
pub const STEP_DOWNLOAD: &str = "fetch.apple.stepDownload";
/// [`crate::StageState::Waiting`]: only for the whole installer.
pub const STEP_WAIT: &str = "fetch.apple.stepWait";
/// [`crate::FetchStage::Check`]: an image that is here already.
pub const STEP_CHECK: &str = "fetch.apple.stepCheck";

const fn t(key: &'static str, title: &'static str, body: &'static str, next: &'static str) -> Text {
    Text { key, title, body, next }
}

pub const TEXTS: &[Text] = &[
    t(
        "fetch.apple",
        "Apple's server did not answer as expected",
        "We could not get the macOS installer. Your choices are saved.",
        "Please try again later.",
    ),
    t(
        "fetch.appleSignature",
        "The macOS download is not right",
        "It was damaged on the way, or it is not the real one from Apple. We did not use it.",
        "Download it again, if possible in another network.",
    ),
    t(
        "fetch.appleTooBig",
        "The macOS download is too large",
        "Apple's installer does not fit on the kind of stick that we make.",
        "Please send us the report.",
    ),
    t(
        "fetch.appleOtherImage",
        "Apple has changed this download",
        "It is really from Apple, but it is not the one we know for {macos}. It may install another version of macOS.",
        "Look at the version that the installer shows before you install it.",
    ),
    t(STEP_ASK, "Asking Apple for macOS", "We ask Apple's server for the installer.", ""),
    t(STEP_DOWNLOAD, "Downloading macOS from Apple", "Every part is checked when it arrives.", ""),
    t(STEP_WAIT, "Waiting for the internet", "The connection is gone. The download goes on by itself when it is back, and what is here stays.", ""),
    t(STEP_CHECK, "Checking the macOS installer", "It is on this PC already. We make sure that nothing in it has changed.", ""),
];
