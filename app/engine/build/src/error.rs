//! What can stop a build. No error holds a full path, because a path on this
//! computer often contains the user's name.

use std::io;

use hackbook_types::{ActionKey, ComponentId, DataState, Message, MessageKey, RelPath, Severity, UserError};

use crate::check::Problem;

/// Why we don't work in the folder that the caller named.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, thiserror::Error)]
pub enum FolderProblem {
    #[error("not a complete path from the root of a drive, or it has unusual parts")]
    NotPlain,
    #[error("the root of a drive")]
    Root,
    #[error("a folder of the operating system")]
    System,
    #[error("the path goes through a link")]
    Link,
    #[error("it is missing or not a folder")]
    NotAFolder,
    #[error("it is part of an earlier build")]
    InsideBuild,
    #[error("it is on a removable drive")]
    Removable,
    #[error("it is on a network drive")]
    Network,
    #[error("other users of this computer could read the files there")]
    NotPrivate,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BuildError {
    #[error("the folder can't be used: {0}")]
    Folder(FolderProblem),
    /// The support matrix says never, or nobody has tested it and the person has not said
    /// yes to that. See `BuildPlan::may_be_built`.
    #[error("this combination is not offered, and nobody accepted an untested one")]
    NotOffered,
    #[error("a required download is missing: {0}")]
    MissingPart(ComponentId),
    /// The files of a download are not the ones in the catalogue.
    #[error("a download is damaged: {0}")]
    DamagedPart(ComponentId),
    /// `ocvalidate` is not there.
    #[error("the check program for config.plist is missing")]
    NoValidator,
    /// It is there and gave no answer: it was not allowed to start, it took too long, or it says something unknown.
    #[error("the check program for config.plist could not run")]
    CheckerDidNotRun,
    #[error("{needed} bytes are needed")]
    NoSpace {
        needed: u64,
        /// `None` if the drive was full although it looked fine before.
        free: Option<u64>,
    },
    #[error("{} problems in the files", .0.len())]
    Check(Vec<Problem>),
    /// Another program holds the files.
    #[error("another program is using the files")]
    Locked,
    #[error("cancelled")]
    Cancelled,
    #[error("the disk reported: {kind}")]
    Disk {
        /// The file, if it is one of the build.
        path: Option<RelPath>,
        kind: io::ErrorKind,
    },
}

impl BuildError {
    pub(crate) fn disk(path: Option<&RelPath>, error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => BuildError::NoSpace { needed: 0, free: None },
            kind => BuildError::Disk { path: path.cloned(), kind },
        }
    }

    /// The codes of 07, section 8. `BD-FOLDER`, `BD-OFFER`, `BD-DISK`, `BD-CHECKER` and
    /// `BD-CANCELLED` are new.
    pub fn code(&self) -> &'static str {
        match self {
            BuildError::Folder(_) => "BD-FOLDER",
            BuildError::NotOffered => "BD-OFFER",
            BuildError::MissingPart(_) | BuildError::NoValidator => "BD-MISSING",
            BuildError::CheckerDidNotRun => "BD-CHECKER",
            BuildError::DamagedPart(_) => "DL-UNPACK",
            BuildError::NoSpace { .. } => "DL-SPACE",
            BuildError::Check(_) => "BD-CHECK",
            BuildError::Locked => "BD-LOCKED",
            BuildError::Cancelled => "BD-CANCELLED",
            BuildError::Disk { .. } => "BD-DISK",
        }
    }

    /// A failed build never changed anything that the user had before.
    pub fn for_user(&self) -> UserError {
        let (key, action) = match self {
            BuildError::Folder(_) => ("build.folderRefused", "chooseFolder"),
            BuildError::NotOffered => ("build.notOffered", "goBack"),
            BuildError::MissingPart(_) | BuildError::NoValidator => ("build.missingPart", "tryAgain"),
            BuildError::CheckerDidNotRun => ("build.checkerDidNotRun", "tryAgain"),
            BuildError::DamagedPart(_) => ("build.damagedPart", "tryAgain"),
            BuildError::NoSpace { .. } => ("build.noSpace", "tryAgain"),
            BuildError::Check(_) => ("build.checkFailed", "saveReport"),
            BuildError::Locked => ("build.locked", "tryAgain"),
            BuildError::Cancelled => ("build.cancelled", "tryAgain"),
            BuildError::Disk { .. } => ("build.diskError", "tryAgain"),
        };
        let mut message = Message::new(Severity::Blocker, MessageKey::from_static(key));
        match self {
            BuildError::MissingPart(id) | BuildError::DamagedPart(id) => message = message.with("name", id),
            // Zero means that we don't know how much is missing.
            BuildError::NoSpace { needed, free } if *needed > 0 => {
                message = message.with("bytes", needed.saturating_sub(free.unwrap_or(0)));
            }
            _ => {}
        }
        UserError {
            code: self.code().to_owned(),
            message,
            data_state: DataState::NothingChanged,
            action: ActionKey::from_static(action),
        }
    }
}
