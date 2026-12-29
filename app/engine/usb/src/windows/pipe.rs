//! What the app and the writer tell each other: one JSON text in a line.

use serde::{Deserialize, Serialize};

use crate::drive::{DriveError, Hardware};

/// The first argument of the program when it is the writer. The second is the name of the pipe.
pub(crate) const ARGUMENT: &str = "--hackbook-writes-a-drive";
/// Before the random part of the name.
pub(crate) const PIPE: &str = r"\\.\pipe\hackbook-writer-";
/// Only in builds for tests: a disk that is a file counts as a USB drive.
#[cfg(debug_assertions)]
pub(crate) const IMAGES: &str = "--images";
/// No message is longer.
pub(crate) const LONGEST: u64 = 1 << 16;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub(crate) enum Ask {
    /// Closes a volume for everybody else until [`Ask::Open`], the erase, or the end.
    Close { volume: String },
    Open { volume: String },
    /// Returns when everything is on the drive.
    Flush { volume: String },
    /// Everything on this disk is gone after that. All its volumes have to be closed.
    Erase { disk: Hardware },
    /// Our partition on an empty disk. Answers with the name of the volume. Where it is, how large, and what it is
    /// called, the writer knows by itself.
    Make { disk: Hardware, uuid: String, second: Option<Second> },
    /// Opens our second partition. The next three are only for that, and count from its beginning.
    Area { disk: Hardware, uuid: String },
    /// So many bytes follow this line.
    Put { at: u64, length: u32 },
    /// So many bytes follow the answer, if it is a good one.
    Get { at: u64, length: u32 },
    FlushArea,
}

/// Room for the whole installer of macOS, behind the first partition.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Second {
    pub size: u64,
    pub uuid: String,
}

/// The most that [`Ask::Put`] and [`Ask::Get`] move.
pub(crate) const AREA_PIECE: u32 = 4 << 20;

pub(crate) type Answer = Result<String, DriveError>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reply {
    pub done: Answer,
    /// The step that failed, and the number that Windows gave.
    pub at: Option<String>,
}
