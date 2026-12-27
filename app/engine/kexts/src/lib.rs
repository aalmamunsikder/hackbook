//! Kexts: chooses the drivers that macOS needs, their order and the sound layout. Spec 04.
//!
//! [`plan_kexts`] is the only entry point that a build needs. It is a pure function: the
//! same input always gives the same plan, and the order of lists in the profile does not
//! matter. It does not decide whether a device is supported; that is `compat`'s work.
//!
//! The kexts, their rules and their limits are data: `data/kexts.json`. Identifiers,
//! executables and dependencies come from the signed catalogue ([`KextCatalogue`]), so
//! nothing has to be downloaded for a plan (00, B07).
//!
//! **A plan with a notice of the severity `Blocker` must not be built.** An `Err` means
//! that something is wrong on our side, or that two choices exclude each other.
//!
//! Nothing here was tested on real hardware.

mod bundle;
mod choose;
mod facts;
mod missing;
mod network;
mod order;
pub mod plist;
mod smbus;
mod sound;
mod table;
mod usb;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use hackbook_data::HardwareData;
use hackbook_types::{
    AcpiHints, AudioPlan, ComponentId, ConfigRequest, DeviceKey, Evidence, HardwareProfile, KernelRange, KextId, KextPlan, KextTier,
    MacRelease, Message, MessageKey, RelPath, ResolvedPlan, RuleId, SmbiosDecision,
};
use serde::{Deserialize, Serialize};

pub use bundle::{clean_itlwm_plist, keep_itlwm_networks, BundleMeta, KextCatalogue, PciMatch, WifiLogin};
pub use smbus::{needs_smbus, synaptics_over_smbus, OverSmbus};
pub use sound::{rank_layouts, RankedLayout};
pub use usb::{is_name_of_apple, is_usb_map_by_hand, is_usb_map_of, usb_map_plist, ControllerMatch, UsbMap, UsbMapController, UsbMapPort, UsbPlug, MAX_PORTS, USB_BY_HAND, USB_MAP_ID, USB_MAP_INFO};

/// A driver that people can add by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Download {
    pub id: KextId,
    pub component: ComponentId,
    /// `Lilu.kext`
    pub file: RelPath,
    /// The macOS versions that it supports.
    pub kernel: KernelRange,
}

/// Every driver of our table that is a download, in the load order.
pub fn downloads() -> Result<Vec<Download>, KextError> {
    let mut rows: Vec<_> = table::Table::bundled()?.kexts.iter().collect();
    rows.sort_by_key(|row| row.order);
    let builds = rows.into_iter().flat_map(|row| row.builds.iter().map(move |build| (row, build)));
    Ok(builds.filter_map(|(row, build)| {
        let kernel = if build.kernel == KernelRange::default() { row.kernel } else { build.kernel };
        Some(Download { id: row.id.clone(), component: build.component.clone()?, file: build.bundles.first()?.path.clone(), kernel })
    }).collect())
}

/// Everything that the planner looks at.
#[derive(Clone, Copy, Debug)]
pub struct KextInput<'a> {
    pub profile: &'a HardwareProfile,
    pub plan: &'a ResolvedPlan,
    pub smbios: &'a SmbiosDecision,
    pub acpi: &'a AcpiHints,
    pub catalogue: &'a KextCatalogue,
    pub data: &'a HardwareData,
    /// `None` until the user has done the USB check.
    pub usb_map: Option<&'a UsbMap>,
    pub choices: &'a KextChoices,
}

/// What the user changed. The default is what almost everybody uses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KextChoices {
    /// Extras, or the other of two drivers: `itlwm` instead of `AirportItlwm`.
    pub add: BTreeSet<KextId>,
    /// Allowed for everything that macOS can start without.
    pub remove: BTreeSet<KextId>,
    /// Experimental kexts that the user agreed to, such as `SimpleHDA`.
    pub experimental: BTreeSet<KextId>,
    /// Another sound layout, after "no sound? Try the next one".
    pub audio_layout: Option<u16>,
}

/// The decisions without the files: for the summary, and as the first half of the plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KextSelection {
    /// In the order of our table. The load order is in [`KextPlan::ordered`].
    pub kexts: Vec<ChosenKext>,
    pub audio: Option<AudioPlan>,
    pub requests: Vec<ConfigRequest>,
    pub notices: Vec<Message>,
}

impl KextSelection {
    pub fn has(&self, id: &KextId) -> bool {
        self.kexts.iter().any(|kext| kext.id == *id)
    }
}

/// One kext and why it was chosen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChosenKext {
    pub id: KextId,
    pub tier: KextTier,
    pub kernel: KernelRange,
    pub rule: RuleId,
    pub reason: MessageKey,
    pub evidence: Evidence,
    /// The devices that need it. Empty if it is for the whole PC.
    pub devices: Vec<DeviceKey>,
}

/// Why there is no plan. Nothing on the PC or the stick was changed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum KextError {
    #[error("the table of kexts is wrong: {0}")]
    Table(String),
    #[error("the catalogue has no entry for {0}")]
    NotInCatalogue(String),
    /// macOS does not start without it.
    #[error("the catalogue does not have {kext} yet")]
    NotYet { kext: KextId, notice: Box<Message> },
    #[error("{name} is damaged: {problem}")]
    Broken { name: String, problem: String },
    #[error("{name} needs {needs}, which is not in the plan")]
    DependencyMissing { name: String, needs: String },
    #[error("these kexts wait for each other: {}", .0.join(", "))]
    OrderCycle(Vec<String>),
    #[error("{name}: {problem}")]
    Invalid { name: String, problem: String },
    #[error("{kext} does not support {release}")]
    NotForRelease { kext: KextId, release: MacRelease },
    #[error("{a} and {b} exclude each other")]
    ChoiceConflict { a: KextId, b: KextId },
}

impl KextError {
    /// The text for the user. The error itself belongs under "Details".
    pub fn message(&self) -> Message {
        match self {
            KextError::Table(_) | KextError::OrderCycle(_) | KextError::Invalid { .. } => {
                Message::blocker("kexts.ourMistake")
            }
            KextError::NotInCatalogue(name) => Message::blocker("kexts.notInCatalogue").with("name", name),
            KextError::NotYet { notice, .. } => Message::clone(notice),
            KextError::Broken { name, .. } => Message::blocker("kexts.broken").with("name", name),
            KextError::DependencyMissing { name, .. } => Message::blocker("kexts.dependencyMissing").with("name", name),
            KextError::NotForRelease { kext, release } => {
                Message::blocker("kexts.notForRelease").with("name", kext).with("macos", release)
            }
            KextError::ChoiceConflict { a, b } => Message::blocker("kexts.choiceConflict").with("a", a).with("b", b),
        }
    }
}

/// Chooses the kexts and explains them. The catalogue is used only to check that a
/// network driver knows the device, so this also works with an empty one.
pub fn choose_kexts(input: &KextInput) -> Result<KextSelection, KextError> {
    let facts = facts::Facts::new(input, table::Table::bundled()?);
    let picks = choose::choose(&facts, false)?;
    Ok(choose::describe(&facts, &picks))
}

/// The full plan with every bundle in its load order.
pub fn plan_kexts(input: &KextInput) -> Result<KextPlan, KextError> {
    let facts = facts::Facts::new(input, table::Table::bundled()?);
    let picks = choose::choose(&facts, true)?;
    let (ordered, generated) = order::assemble(&facts, &picks)?;
    let KextSelection { audio, requests, notices, .. } = choose::describe(&facts, &picks);
    Ok(KextPlan { ordered, generated, audio, requests, notices, offers: picks.offers() })
}

/// For the maintainers' tool: compares the whole catalogue with our table. Empty means
/// that every bundle that a plan could name is there and fits.
pub fn check_catalogue(catalogue: &KextCatalogue) -> Result<Vec<String>, KextError> {
    Ok(order::check_catalogue(table::Table::bundled()?, catalogue))
}
