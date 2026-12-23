//! What can go wrong, and what state the stick is in then.

use hackbook_types::{ActionKey, DataState, Message, MessageKey, Severity, UserError};
use serde::{Deserialize, Serialize};

use crate::drive::DriveError;
use crate::rules::{smallest_stick, Block, Room, Verdict};

/// Every error says this. Nothing else on the computer is ever changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StickState {
    NothingChanged,
    /// What was on it is gone.
    Erased,
    /// The system began to erase it and failed, so what was on it may still be there.
    MaybeErased,
    /// Erased, and some of the new files are on it.
    PartlyWritten,
    /// The startup files are being replaced. Everything else is still there.
    HalfUpdated,
}

impl StickState {
    /// The last sentence under every error. The text is in [`crate::texts`].
    pub const fn message(self) -> MessageKey {
        MessageKey::from_static(match self {
            StickState::NothingChanged => "usb.state.nothingChanged",
            StickState::Erased => "usb.state.erased",
            StickState::MaybeErased => "usb.state.maybeErased",
            StickState::PartlyWritten => "usb.state.partlyWritten",
            StickState::HalfUpdated => "usb.state.halfUpdated",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    #[error("this system is not supported yet")]
    NotYetHere,
    #[error("the drive service of the system does not answer")]
    NoService,
    /// Another job is running, maybe started twice.
    #[error("a stick is being made already")]
    Working,
    #[error("the person has not confirmed what is needed, or too long ago")]
    NotConfirmed,
    /// The name of the stick is not one that we gave out, or it is out of date.
    #[error("no such stick")]
    UnknownStick,
    #[error("the stick may not be used: {0:?}")]
    NotAllowed(Verdict),
    #[error("the files on this computer are not complete")]
    Files,
    #[error("the files do not fit on FAT32")]
    FilesDoNotFit,
    #[error("the stick is too small")]
    TooSmall { needed: Room },
    #[error("another program is using the stick")]
    Busy,
    #[error("the system does not allow it")]
    Refused,
    /// Only for the second partition on Linux. Asked before anything is erased.
    #[error("the person did not type the password of this computer")]
    NoPassword,
    #[error("the stick is not the same any more")]
    Changed,
    /// Something came after the person looked at what is on the stick.
    #[error("there are new files on the stick")]
    NewFiles,
    #[error("the stick was removed")]
    Removed,
    #[error("the stick could not be prepared after the erase began")]
    Format,
    #[error("the stick could not be written")]
    Write,
    #[error("files on the stick are not correct")]
    Verify,
    /// The files on the stick do not fit an update.
    #[error("the stick can not be updated")]
    CannotUpdate,
    #[error("the stick has no room for the new files")]
    NoRoom,
    #[error("stopped")]
    Stopped,
}

impl From<DriveError> for Problem {
    fn from(error: DriveError) -> Self {
        match error {
            DriveError::NotYetHere => Problem::NotYetHere,
            DriveError::NoService | DriveError::NotRunning => Problem::NoService,
            DriveError::Refused => Problem::Refused,
            DriveError::Busy | DriveError::Mounted => Problem::Busy,
            DriveError::Gone => Problem::Removed,
            DriveError::Encrypted => Problem::NotAllowed(Verdict::Blocked(Block::Encrypted)),
            DriveError::NotMounted | DriveError::Failed => Problem::Changed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{problem}")]
pub struct UsbError {
    pub problem: Problem,
    pub state: StickState,
}

impl From<Problem> for UsbError {
    fn from(problem: Problem) -> Self {
        UsbError { problem, state: StickState::NothingChanged }
    }
}

impl From<DriveError> for UsbError {
    fn from(error: DriveError) -> Self {
        Problem::from(error).into()
    }
}

impl UsbError {
    /// The codes of 07, section 8. `US-NOTYET`, `US-SERVICE`, `US-WORKING`, `US-CONFIRM`,
    /// `US-FILES`, `US-WRITE`, `US-PASSWORD`, `US-UPDATE`, `US-ROOM`, `US-NEWFILES` and `US-STOPPED` are new.
    pub fn code(&self) -> &'static str {
        self.words().0
    }

    /// Code, text and next step.
    fn words(&self) -> (&'static str, &'static str, &'static str) {
        match self.problem {
            Problem::NotYetHere => ("US-NOTYET", "usb.error.notYetHere", "saveCopy"),
            Problem::NoService => ("US-SERVICE", "usb.error.noService", "saveCopy"),
            Problem::Working => ("US-WORKING", "usb.error.working", "wait"),
            Problem::NotConfirmed => ("US-CONFIRM", "usb.error.notConfirmed", "confirmAgain"),
            Problem::UnknownStick | Problem::Changed => ("US-CHANGED", "usb.error.changed", "chooseStick"),
            Problem::NewFiles => ("US-NEWFILES", "usb.error.newFiles", "chooseStick"),
            Problem::NotAllowed(verdict) => match verdict {
                Verdict::Blocked(block) => block_words(block),
                Verdict::NeedsReplug => ("US-REPLUG", "usb.stick.needsReplug", "chooseStick"),
                Verdict::Eligible | Verdict::Hidden(_) => ("US-CHANGED", "usb.error.changed", "chooseStick"),
            },
            Problem::TooSmall { .. } => block_words(Block::TooSmall),
            Problem::Files => ("US-FILES", "usb.error.files", "buildAgain"),
            Problem::FilesDoNotFit => ("RC-TOOBIG", "usb.error.filesDoNotFit", "saveReport"),
            Problem::Busy => ("US-BUSY", "usb.error.busy", "tryAgain"),
            Problem::Refused => ("US-PERMISSION", "usb.error.refused", "saveCopy"),
            Problem::NoPassword => ("US-PASSWORD", "usb.error.noPassword", "tryAgain"),
            Problem::Removed => ("US-REMOVED", "usb.error.removed", "chooseStick"),
            Problem::Format => ("US-FORMAT", "usb.error.format", "chooseStick"),
            Problem::Write => ("US-WRITE", "usb.error.write", "chooseStick"),
            Problem::Verify => ("US-VERIFY", "usb.error.verify", "chooseStick"),
            Problem::CannotUpdate => ("US-UPDATE", "usb.error.cannotUpdate", "chooseStick"),
            Problem::NoRoom => ("US-ROOM", "usb.error.noRoom", "chooseStick"),
            Problem::Stopped => ("US-STOPPED", "usb.error.stopped", "chooseStick"),
        }
    }

    /// Show the text of [`StickState::message`] below it.
    pub fn for_user(&self) -> UserError {
        let (code, key, action) = self.words();
        let mut message = Message::new(Severity::Blocker, MessageKey::from_static(key));
        if let Problem::TooSmall { needed } = self.problem {
            message = message.with("size", smallest_stick(needed));
        }
        UserError {
            code: code.to_owned(),
            message,
            data_state: match self.state {
                StickState::NothingChanged => DataState::NothingChanged,
                StickState::Erased | StickState::MaybeErased | StickState::PartlyWritten | StickState::HalfUpdated => {
                    DataState::StickNotReady
                }
            },
            action: ActionKey::from_static(action),
        }
    }
}

pub(crate) const fn block_words(block: Block) -> (&'static str, &'static str, &'static str) {
    match block {
        Block::TooSmall => ("US-SMALL", "usb.stick.tooSmall", "chooseStick"),
        Block::TooLarge => ("US-LARGE", "usb.stick.tooLarge", "chooseStick"),
        Block::ReadOnly => ("US-READONLY", "usb.stick.readOnly", "chooseStick"),
        Block::Unsupported => ("US-UNSUPPORTED", "usb.stick.unsupported", "chooseStick"),
        Block::Encrypted => ("US-ENCRYPTED", "usb.stick.encrypted", "chooseStick"),
        Block::Important => ("US-IMPORTANT", "usb.stick.important", "chooseStick"),
    }
}
