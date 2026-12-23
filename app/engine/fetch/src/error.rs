//! Everything that can go wrong, with the codes of 07 section 8.

use std::io;

use hackbook_types::{ActionKey, ComponentId, DataState, Message, MessageKey, Severity, UserError};

use crate::{CatalogueProblem, SendError};

/// No variant holds a file path, a cookie or anything else about the user.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FetchError {
    #[error("no internet connection")]
    Offline,
    #[error("the connection was interrupted")]
    Interrupted,
    #[error("a web page came instead of the file")]
    Portal,
    #[error("the server is busy")]
    Busy { retry_after_seconds: Option<u64> },
    #[error("the file is not at any of its addresses")]
    Gone,
    #[error("the server sent us to an address that is not allowed")]
    RefusedAddress,
    #[error("the file does not have the expected SHA-256")]
    WrongHash,
    #[error("no secure connection")]
    Tls,
    /// `needed` is how much more is needed, if we know it.
    #[error("the disk is full")]
    NoSpace { needed: Option<u64> },
    #[error("the archive is refused: {0}")]
    Unpack(UnpackProblem),
    #[error("the file was withdrawn")]
    Revoked,
    #[error("the catalogue has no download named {0}")]
    NotInCatalogue(ComponentId),
    #[error("{0} is not the kind of download that this needs")]
    WrongKind(ComponentId),
    #[error(transparent)]
    Catalogue(#[from] CatalogueProblem),
    #[error("file error: {0}")]
    Storage(io::ErrorKind),
    #[error("another window uses the downloads")]
    AlreadyRunning,
    #[error("the folder has files that are not ours")]
    FolderNotOurs,
    #[error("cancelled")]
    Cancelled,
    #[cfg(feature = "recovery")]
    #[error("Apple's server gave an unexpected answer: {0}")]
    Apple(&'static str),
    #[cfg(feature = "recovery")]
    #[error("the macOS image is not genuine or is damaged: {0}")]
    AppleSignature(&'static str),
    #[cfg(feature = "recovery")]
    #[error("the macOS image does not fit on FAT32")]
    AppleTooBig,
}

/// Why an archive was refused (07, rules X1 to X5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, thiserror::Error)]
pub enum UnpackProblem {
    #[error("not a readable zip file")]
    Unreadable,
    #[error("a name that is not safe")]
    UnsafeName,
    #[error("two names that differ only in upper and lower case, or not at all")]
    SameName,
    #[error("a link or a special file")]
    Link,
    #[error("an encrypted file")]
    Encrypted,
    #[error("a compression method that we do not use")]
    Method,
    #[error("too many files")]
    TooManyFiles,
    #[error("too much data")]
    TooBig,
    #[error("a file that the catalogue names is missing")]
    Missing,
    #[error("the unpacked files are not the expected ones")]
    WrongTree,
}

impl From<UnpackProblem> for FetchError {
    fn from(problem: UnpackProblem) -> Self {
        FetchError::Unpack(problem)
    }
}

impl From<io::Error> for FetchError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => FetchError::NoSpace { needed: None },
            kind => FetchError::Storage(kind),
        }
    }
}

impl From<SendError> for FetchError {
    fn from(error: SendError) -> Self {
        match error {
            SendError::Offline => FetchError::Offline,
            SendError::Interrupted => FetchError::Interrupted,
            SendError::Tls => FetchError::Tls,
            SendError::RefusedAddress => FetchError::RefusedAddress,
        }
    }
}

impl FetchError {
    /// The code of 07 section 8. The codes after the blank line are not in the spec yet.
    pub fn code(&self) -> &'static str {
        match self {
            FetchError::Offline => "DL-OFFLINE",
            FetchError::Portal => "DL-PORTAL",
            FetchError::Busy { .. } => "DL-BUSY",
            FetchError::Gone => "DL-GONE",
            FetchError::WrongHash => "DL-HASH",
            FetchError::Tls => "DL-TLS",
            FetchError::NoSpace { .. } => "DL-SPACE",
            FetchError::Unpack(_) => "DL-UNPACK",
            FetchError::Catalogue(CatalogueProblem::NeedsNewerApp) => "DL-APPUPDATE",
            FetchError::NotInCatalogue(_) => "BD-MISSING",
            #[cfg(feature = "recovery")]
            FetchError::Apple(_) => "RC-APPLE",
            #[cfg(feature = "recovery")]
            FetchError::AppleSignature(_) => "RC-SIGNATURE",
            #[cfg(feature = "recovery")]
            FetchError::AppleTooBig => "RC-TOOBIG",

            FetchError::Interrupted => "DL-INTERRUPTED",
            FetchError::RefusedAddress => "DL-ADDRESS",
            FetchError::Revoked => "DL-REVOKED",
            FetchError::Catalogue(_) => "DL-CATALOGUE",
            FetchError::Storage(_) => "DL-STORAGE",
            FetchError::AlreadyRunning => "DL-RUNNING",
            FetchError::FolderNotOurs => "DL-FOLDER",
            FetchError::WrongKind(_) => "BD-KIND",
            FetchError::Cancelled => "DL-CANCELLED",
        }
    }

    /// The message key and the one next step.
    fn words(&self) -> (&'static str, &'static str) {
        match self {
            FetchError::Offline => ("fetch.offline", "tryAgain"),
            FetchError::Interrupted => ("fetch.interrupted", "tryAgain"),
            FetchError::Portal => ("fetch.portal", "tryAgain"),
            FetchError::Busy { retry_after_seconds: Some(_) } => ("fetch.busyUntil", "tryAgain"),
            FetchError::Busy { .. } => ("fetch.busy", "tryAgain"),
            FetchError::Gone => ("fetch.gone", "checkForUpdates"),
            FetchError::RefusedAddress => ("fetch.refusedAddress", "tryAgain"),
            FetchError::WrongHash => ("fetch.wrongHash", "tryAgain"),
            FetchError::Tls => ("fetch.tls", "tryAgain"),
            FetchError::NoSpace { needed: Some(_) } => ("fetch.noSpace", "tryAgain"),
            FetchError::NoSpace { needed: None } => ("fetch.diskFull", "tryAgain"),
            FetchError::Unpack(_) => ("fetch.unpack", "tryAgain"),
            FetchError::Revoked => ("fetch.revoked", "checkForUpdates"),
            FetchError::NotInCatalogue(_) => ("fetch.partMissing", "checkForUpdates"),
            FetchError::Catalogue(CatalogueProblem::NeedsNewerApp) => ("fetch.appUpdate", "updateApp"),
            FetchError::Catalogue(_) | FetchError::WrongKind(_) => ("fetch.catalogue", "saveReport"),
            FetchError::Storage(_) => ("fetch.storage", "tryAgain"),
            FetchError::AlreadyRunning => ("fetch.alreadyRunning", "tryAgain"),
            FetchError::FolderNotOurs => ("fetch.folderNotOurs", "saveReport"),
            FetchError::Cancelled => ("fetch.cancelled", "tryAgain"),
            #[cfg(feature = "recovery")]
            FetchError::Apple(_) => ("fetch.apple", "tryAgain"),
            #[cfg(feature = "recovery")]
            FetchError::AppleSignature(_) => ("fetch.appleSignature", "downloadAgain"),
            #[cfg(feature = "recovery")]
            FetchError::AppleTooBig => ("fetch.appleTooBig", "saveReport"),
        }
    }
}

/// An error and the download that it is about.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{error}")]
pub struct FetchFailure {
    /// The name for people, for example `Lilu`.
    pub name: Option<String>,
    pub error: FetchError,
}

impl From<FetchError> for FetchFailure {
    fn from(error: FetchError) -> Self {
        FetchFailure { name: None, error }
    }
}

impl FetchFailure {
    /// Downloads never touch a stick or a build, so nothing was changed.
    pub fn user_error(&self) -> UserError {
        let (key, action) = self.error.words();
        let mut message = Message::new(Severity::Blocker, MessageKey::from_static(key));
        if let Some(name) = &self.name {
            message = message.with("name", name);
        }
        message = match self.error {
            FetchError::Busy { retry_after_seconds: Some(seconds) } => message.with("seconds", seconds),
            FetchError::NoSpace { needed: Some(needed) } => message.with("bytes", needed),
            _ => message,
        };
        UserError {
            code: self.error.code().to_owned(),
            message,
            data_state: DataState::NothingChanged,
            action: ActionKey::from_static(action),
        }
    }
}
