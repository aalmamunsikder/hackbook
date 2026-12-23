//! Hardware detection: turns what a system reports into a [`HardwareProfile`].
//!
//! It reads and never writes, needs no administrator rights and does not use the
//! network. It decides nothing about macOS. If something cannot be read, the scan
//! goes on, the fact stays unknown and an [`Issue`] says so.
//!
//! Serial numbers, network addresses, computer and user names are never read into
//! any type of this crate, not even into an error text.
//!
//! What is read on Windows, and what nobody has tried there yet: `WINDOWS.md`.

mod clean;
pub mod cpu;
mod facts;
mod edid;
mod linux;
mod sniffer;
pub mod windows;

pub use linux::{detect_linux, detect_linux_with};
pub use sniffer::{import_sniffer_report, import_sniffer_report_with};
pub use windows::detect_snapshot;
#[cfg(any(windows, hackbook_check_windows))]
pub use windows::detect_windows;

use hackbook_data::DataError;
use hackbook_types::{FormFactor, HardwareProfile, Message};
use serde::{Deserialize, Serialize};

/// The result of a scan or an import.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detection {
    pub profile: HardwareProfile,
    /// What only the user can tell us. Empty in the best case.
    pub questions: Vec<ScanQuestion>,
    pub issues: Vec<Issue>,
}

impl Detection {
    /// The same result with the answer to [`QuestionCode::FormFactor`], which is no longer in
    /// `questions`. The shape is then `UserConfirmed`, and what follows from it is worked out again.
    ///
    /// `Unknown` is no answer, and a shape that the scan found stays. To change an answer, call
    /// this again on the result of the scan, not on the answered one.
    #[must_use]
    pub fn with_form_factor(&self, answer: FormFactor) -> Detection {
        let mut found = self.clone();
        facts::answer_form_factor(&mut found, answer);
        found
    }

    /// The same result with the answer to [`QuestionCode::CoreCount`], which is no longer in
    /// `questions`. The answer counts the real cores of all processors together, never threads,
    /// and is then `UserConfirmed`.
    ///
    /// `None` if the number is impossible: zero, more than any PC has, or more than the threads
    /// that this PC has. "I don't know" is no number: then the question stays open. A count that
    /// the scan found stays. An answer can be changed: just call this again.
    ///
    /// A number can be possible and still wrong. Ask [`Detection::core_count_doubt`] first.
    #[must_use]
    pub fn with_core_count(&self, answer: u16) -> Option<Detection> {
        let mut found = self.clone();
        facts::answer_core_count(&mut found, answer).then_some(found)
    }

    /// Why this is probably not the number of real cores. Then ask the person once more before
    /// you use it. `None` is no proof that the number is right, and also the answer if the scan
    /// has counted the cores itself.
    pub fn core_count_doubt(&self, answer: u16) -> Option<CoreDoubt> {
        facts::core_count_doubt(&self.profile.cpu, answer)
    }

    /// The number of cores that a person told us. `None` if nobody did.
    pub fn told_core_count(&self) -> Option<u16> {
        let topology = &self.profile.cpu.topology;
        topology.physical_cores.value().copied().filter(|_| facts::cores_were_told(topology))
    }
}

/// See [`Detection::core_count_doubt`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreDoubt {
    /// The name of the processor says another number, here for all processors of the PC together.
    NameSays(u16),
    /// The number does not go together with the threads. `likely` is the usual number of cores
    /// for them, `None` if this kind of processor has no usual one.
    Threads { threads: u16, likely: Option<u16> },
}

/// Something that was strange or missing during the scan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub code: IssueCode,
    pub blocks: Blocks,
    pub message: Message,
}

/// How far the user can get with this issue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Blocks {
    Nothing,
    /// The result can be shown, but nothing may be built from it.
    Build,
    Everything,
}

/// The codes of spec 01, section 5. Codes for ACPI tables come with a later stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IssueCode {
    /// E01
    NotA64BitPc,
    /// E02
    RealMac,
    /// E03
    StartedThroughOpenCore,
    /// E05
    NoGpu,
    /// E06
    NoStorageController,
    /// W01
    VirtualMachine,
    /// W02
    WindowsPe,
    /// W03
    NoMonitorInformation,
    /// W04
    DrivesBehindRaidOrVmd,
    /// W05
    UnknownGpuMaker,
    /// W06
    LaptopGraphicsSwitchedOff,
    /// W07
    SomeCoresOff,
    /// W08
    UnknownCpu,
    /// W09
    NoSoundChip,
    /// W10
    NoUsbController,
    /// An imported report lacks a section, or has a device that we had to skip.
    ReportIncomplete,
}

/// A question that the user must answer, because we do not guess.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanQuestion {
    pub code: QuestionCode,
    /// Fills the answer field. It is never used without the user's confirmation.
    pub suggestion: Option<String>,
}

/// The questions Q01 to Q05 of spec 01, section 6.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuestionCode {
    /// Q01: will macOS run on this PC, or on another one? Asked after an import.
    WhichPc,
    /// Q02: always there while the shape is unknown. For the answer, see
    /// [`Detection::with_form_factor`].
    FormFactor,
    /// Q03
    Motherboard,
    /// Q04: always there while the number of real cores is unknown. For the answer, see
    /// [`Detection::with_core_count`].
    CoreCount,
    /// Q05
    ScreenConnector,
}

/// A scan that could not start at all. A missing file is not an error.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DetectError {
    #[error("the folder does not look like a Linux system: it has no {missing}")]
    NotALinuxTree { missing: &'static str },
    #[error("Windows did not tell which devices are in this PC")]
    NoDeviceList,
    #[error(transparent)]
    Data(#[from] DataError),
}

/// A report file that we refuse. A problem with one device is only an [`Issue`].
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    /// F01. Also for a file that is too large or nested too deeply.
    #[error("this file is not a hardware report")]
    NotAReport,
    /// F02
    #[error("the report has no part named {}", missing.join(", "))]
    Incomplete { missing: Vec<&'static str> },
    #[error(transparent)]
    Data(#[from] DataError),
}
