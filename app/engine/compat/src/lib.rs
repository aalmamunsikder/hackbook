//! Compatibility: which macOS releases this PC can run, and what that takes.
//!
//! Owner of these decisions: what is offered (by applying the support matrix), the
//! macOS release, the graphics roles, the drive, and which devices are switched off.
//! Spec 02, with the corrections in 00: B01, B04, B06, B11, B12, C14 and C15.
//!
//! Both functions are pure. The same input gives the same output, and the order of
//! the lists in the profile does not matter.
//!
//! Messages carry a key and the words for its gaps. [`texts`] has the English wording.

mod analysis;
mod cells;
mod cpu;
mod drive;
mod gpu;
mod network;
mod parts;
mod pc;
mod report;
mod resolve;
pub mod texts;

pub use gpu::WHY_NEVER;

use hackbook_data::HardwareData;
use hackbook_types::{
    Choices, CompatReport, Consent, DeviceKey, HardwareProfile, MacRelease, MacVersion, Message, MessageKey,
    ResolvedPlan,
};

/// The rules could not run. Not a statement about the PC: everything that is wrong
/// with the PC is a blocker inside the report.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CompatError {
    /// Without this table, good devices would look unsupported.
    #[error("the table {table} is empty")]
    DataMissing { table: &'static str },
}

impl CompatError {
    /// The same problem as a text for the user.
    pub fn message(&self) -> Message {
        Message::blocker("compat.dataMissing")
    }
}

/// Compares a PC with every macOS release.
///
/// - Every step always runs, so the report shows all problems at once.
/// - The report has all nine releases, newest first, each with the weakest evidence
///   behind it. Nothing may look tested unless the evidence says `HardwareTested`.
/// - A device that no table knows gets `known: false` and no other claim.
/// - Tahoe is never better than `Experimental`.
/// - `offer` comes only from `data.support`.
/// - A release with `Offer::Never` keeps its status, but it is never suggested and no consent is
///   asked for it.
/// - A warning about certain devices names them in `Message::devices`, and a hint about one
///   macOS names it in `Message::release`.
/// - An unknown fact never turns into a no: it gives a user-fixable blocker or a warning.
///   A graphics device that no table knows has the code `GpuNotKnown`, and a screen whose
///   wiring is not known has `PanelWiringNotKnown`.
pub fn assess(profile: &HardwareProfile, data: &HardwareData) -> Result<CompatReport, CompatError> {
    Ok(report::report(&analysis::Analysis::new(profile, data)?))
}

/// [`assess`], and then the question whether a Mac model fits. This is the only way to make a
/// report that a person sees: without it, a PC is told yes and refused later.
///
/// Another crate owns the choice of the model, so the caller brings the question. `no_model`
/// gets a plan and returns the key of the reason if no Mac model fits, or if that cannot be told
/// and the user has no way to answer. A question that the user can answer, such as the shape of
/// the PC, is `None`, and so is everything else. It must be pure: the same plan always gets the
/// same answer.
///
/// The question is asked for every release that the processor and the graphics allow, also if a
/// BIOS setting hides all drives or no drive will do: nobody should change a setting or buy a
/// drive for nothing. The plan uses a drive that would do, or else a made-up one that is not in
/// the profile, and counts every consent as given. If there is a reason, the other devices that
/// may show the picture are tried, best first. The first one with a model shows the picture in this release, and everything in its
/// verdict is about that device. Beside a built-in screen whose wire is not known, the release
/// then says so (`compat.release.panelNotSure`).
///
/// If no device has a model, the release becomes `NotPossible` with the problem
/// `compat.noMacModel`, without a score or graphics plan. Its argument `reason` is the key
/// for the best device, or `compat.release.cardNeedsNewer` if the user's own card works in a
/// newer release that is left. Outcome, suggestion and questions follow. If no release is left,
/// the outcome is `NotPossible` even if there are blockers that the user could solve. But a
/// card that no table knows keeps it open, with the blocker `GpuNotKnown`, and so does an Intel
/// processor without a known generation, with `CpuFeaturesUnknown` and `compat.cpuNotInList`.
///
/// If only a new graphics card could help, the question is asked with a made-up supported one
/// that shows the picture (`device.65535`, a Radeon RX 6600). If no release has a model then
/// either, `compat.noSupportedGpu` becomes `compat.cardNotEnough`, which does not advise buying
/// one, and the releases say why.
///
/// Every release stays as it is if the scan itself is in doubt. The question comes again with
/// the next scan.
pub fn assess_with_models(
    profile: &HardwareProfile,
    data: &HardwareData,
    no_model: &dyn Fn(&ResolvedPlan) -> Option<MessageKey>,
) -> Result<CompatReport, CompatError> {
    Ok(report::with_models(&analysis::Analysis::new(profile, data)?, no_model))
}

/// The one reason to show for the whole PC. `None` if nothing stops it.
///
/// If the PC can never run macOS, that is the reason, and not a drive setting that would change
/// nothing. A scan that is in doubt comes before everything that rests on it, and advice to buy a
/// graphics card comes only after the processor and the Mac model are clear. If no Mac model
/// fits, the message is `compat.noMacModel`, and its argument `reason` is the key of the text
/// that says why. That text can belong to this crate or to the one that chooses the model.
pub fn why_not(report: &CompatReport) -> Option<&Message> {
    report::why_not(report)
}

/// Why there is no plan for these choices.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("{release} is not possible on this PC")]
    NotAvailable { release: MacRelease },
    #[error("the user has not agreed to {0:?}")]
    ConsentRequired(Consent),
    #[error("{device} needs macOS {minimum} or newer")]
    VersionTooEarly { device: DeviceKey, minimum: MacVersion },
    /// The pinned version is not part of the chosen release.
    #[error("macOS {pinned} does not belong to {release}")]
    WrongVersion { release: MacRelease, pinned: MacVersion },
    #[error("no drive was chosen")]
    NoDriveChosen,
    /// It does not work, is too small, or is not in the profile.
    #[error("macOS cannot be installed on {device}")]
    DriveNotUsable { device: DeviceKey },
    /// The drive is behind VMD or RAID, and model and size are not both known. The user
    /// could not recognise it later, so nothing may be built.
    #[error("{device} is behind VMD or RAID and cannot be identified")]
    DriveNotIdentified { device: DeviceKey },
    /// The display device from the advanced settings breaks the rules.
    #[error("{device} cannot show the picture")]
    DisplayNotAllowed { device: DeviceKey },
    /// A mistake in our rules, caught by `ResolvedPlan::is_consistent`. Never build.
    #[error("the plan contradicts itself: {0}")]
    Internal(&'static str),
}

/// Turns the user's choices into the final plan (spec 02, step 8).
///
/// `report` must be the result of [`assess_with_models`] or [`assess`] for the same profile and
/// data; anything else is refused. Without a wish in `choices.display`, the device from the
/// report shows the picture. The plan is
/// also made for a release that is not offered, so that it can be shown; `offer` in the
/// plan then stops the build. After any change, call this again with the original
/// report and never edit a plan.
pub fn resolve(
    profile: &HardwareProfile,
    report: &CompatReport,
    choices: &Choices,
    data: &HardwareData,
) -> Result<ResolvedPlan, ResolveError> {
    resolve::resolve(profile, report, choices, data)
}
