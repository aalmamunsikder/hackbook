//! The English wording of the errors of this crate, in the form of `hackbook_prepare::texts`.
//! No text has gaps.

use hackbook_prepare::texts::Text;
use hackbook_prepare::{PrepareError, TablesError};
use hackbook_types::{ActionKey, DataState, Message, MessageKey, UserError};

use crate::{AdminError, FoldersError, StoreError};

pub fn text(key: &MessageKey) -> Option<&'static Text> {
    TEXTS.iter().find(|text| text.key == key.as_str())
}

fn error(code: &str, message: Message, action: &'static str) -> UserError {
    UserError {
        code: code.to_owned(),
        message,
        data_state: DataState::NothingChanged,
        action: ActionKey::from_static(action),
    }
}

impl AdminError {
    pub fn user_error(self) -> UserError {
        let (code, key, action) = match self {
            AdminError::Declined => ("HO-DECLINED", "host.passwordDeclined", "tryAgain"),
            AdminError::NotAllowed => ("HO-REFUSED", "host.passwordRefused", "tryAgain"),
            AdminError::NoPasswordWindow => ("HO-NOWINDOW", "host.noPasswordWindow", "chooseFolder"),
            AdminError::CouldNotStart => ("HO-NOSTART", "host.helperNotStarted", "chooseFolder"),
            AdminError::Broken => ("HO-ANSWER", "host.helperBroken", "tryAgain"),
            AdminError::TooSlow => ("HO-SLOW", "host.helperBroken", "tryAgain"),
            AdminError::Incomplete => ("HO-PART", "host.tablesIncomplete", "chooseFolder"),
            AdminError::NotYet => ("HO-NOTYET", "host.notYet", "goBack"),
            // `hackbook-prepare` has words for these two.
            AdminError::Stopped | AdminError::Tables(_) => {
                return PrepareError::from(TablesError::from(self)).user_error();
            }
        };
        error(code, Message::blocker(key), action)
    }
}

impl StoreError {
    pub fn user_error(&self) -> UserError {
        let (code, key, action) = match self {
            StoreError::UnknownPc => ("HO-PC", "host.pcNotKnown", "saveReport"),
            StoreError::NoRandomSource => ("HO-RANDOM", "host.noRandomSource", "tryAgain"),
            StoreError::Damaged => ("HO-IDDAMAGED", "host.identityDamaged", "makeNewIdentity"),
            StoreError::FromNewerApp => ("HO-IDNEWER", "host.identityNewer", "checkForUpdates"),
            StoreError::NotMade(_) => ("HO-IDMAKE", "host.identityNotMade", "saveReport"),
            StoreError::Disk(_) => ("HO-IDDISK", "host.identityNotSaved", "tryAgain"),
        };
        error(code, Message::blocker(key), action)
    }
}

impl FoldersError {
    pub fn user_error(self) -> UserError {
        let (code, key, action) = match self {
            FoldersError::NoHome | FoldersError::Disk(_) => ("HO-FOLDERS", "host.noFolders", "tryAgain"),
            FoldersError::NotYet => ("HO-NOTYET", "host.notYet", "goBack"),
        };
        error(code, Message::blocker(key), action)
    }
}

const fn t(key: &'static str, title: &'static str, body: &'static str, next: &'static str) -> Text {
    Text { key, title, body, next }
}

pub const TEXTS: &[Text] = &[
    t(
        "host.passwordDeclined",
        "We still need your permission",
        "You closed the password window, so we have not read the description that your PC keeps of its own parts. We only read it and change nothing.",
        "Try again, and enter your password when your system asks for it.",
    ),
    t(
        "host.passwordRefused",
        "Your system did not give permission",
        "The password was not accepted, or your account may not do this.",
        "Try again, or ask the person who looks after this computer.",
    ),
    t(
        "host.noPasswordWindow",
        "Your system can't ask for your password here",
        "Reading the description of your PC needs the password of an administrator. The part of your system that asks for it is missing or not running.",
        "Restart the computer and try again, or choose a folder with a copy of the description.",
    ),
    t(
        "host.helperNotStarted",
        "We could not read the description of your PC",
        "Your system did not start the small helper that reads it.",
        "Install Hackbook as a package of your system, or choose a folder with a copy of the description.",
    ),
    t(
        "host.helperBroken",
        "We could not read the description of your PC",
        "The answer was not complete, so we did not use it.",
        "Please try again.",
    ),
    t(
        "host.tablesIncomplete",
        "Windows gave us only a part of what we need",
        "Your PC keeps a description of its own parts, and Windows did not hand over all of it. Files made from a part could stop macOS from starting, so we stopped. Nothing was changed.",
        "Start this PC with Linux and use Hackbook there, or choose a folder with a complete copy of the description.",
    ),
    t(
        "host.notYet",
        "This does not work on your system yet",
        "For now, Hackbook can prepare the files only on Linux.",
        "Use Hackbook on a computer with Linux.",
    ),
    t(
        "host.pcNotKnown",
        "We can't recognise this PC",
        "The PC does not say its name, so we could not find its serial numbers again at the next build. We stopped before making any.",
        "Save a report and send it to us.",
    ),
    t(
        "host.noRandomSource",
        "We could not make serial numbers",
        "Your system did not give us random numbers. We never use anything else, because other numbers could be guessed.",
        "Restart the computer and try again.",
    ),
    t(
        "host.identityDamaged",
        "The saved serial numbers are damaged",
        "We keep the serial numbers of your Mac setup, so that every build uses the same ones. That file can't be read any more. With new numbers, macOS and Apple see your PC as another computer.",
        "Make new serial numbers, or put the file back from a backup.",
    ),
    t(
        "host.identityNewer",
        "The saved serial numbers are from a newer Hackbook",
        "This version can't read them, and we did not change them.",
        "Update Hackbook and try again.",
    ),
    t(
        "host.identityNotMade",
        "We could not make serial numbers",
        "This is a mistake in our app and not in your PC. Nothing was changed.",
        "Save a report and send it to us.",
    ),
    t(
        "host.identityNotSaved",
        "We could not save your serial numbers",
        "Without them, the next build would look like another computer, so we stopped. Nothing was built.",
        "Check that your disk is not full, and try again.",
    ),
    t(
        "host.noFolders",
        "We could not use our folders on this computer",
        "Hackbook keeps its files in your home folder and could not write there.",
        "Check that your disk is not full, and try again.",
    ),
];
