//! Decisions that later steps read and must not make again.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    Consent, DeviceKey, Evidence, MacModelId, MacRelease, MacTarget, MacVersion, Message, MessageKey, Need, Offer,
    RuleId,
};

/// Which graphics device does what. This is the only source for it: no other
/// crate may look at the monitors again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuPlan {
    /// The device that shows the picture.
    pub display: DeviceKey,
    /// Every graphics device of the PC, `display` included.
    pub roles: BTreeMap<DeviceKey, GpuRole>,
    pub cable_move: Option<CableMove>,
}

impl GpuPlan {
    pub fn role(&self, gpu: &DeviceKey) -> Option<GpuRole> {
        self.roles.get(gpu).copied()
    }

    /// Exactly one device has the role `Display`, and it is `display`.
    pub fn is_consistent(&self) -> bool {
        self.role(&self.display) == Some(GpuRole::Display)
            && self.roles.values().filter(|role| **role == GpuRole::Display).count() == 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuRole {
    Display,
    /// Built-in graphics that help with video but show no picture.
    HelperNoScreen,
    /// A second card that keeps running.
    Secondary,
    /// Must be switched off for macOS.
    Disabled,
}

/// "Move the monitor cable from X to Y." Without it the screen stays black.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CableMove {
    pub from: DeviceKey,
    pub to: DeviceKey,
}

/// What the user has chosen. Only the release and the drive are required.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choices {
    pub release: MacRelease,
    /// An exact version, from the advanced settings.
    #[serde(default)]
    pub pinned: Option<MacVersion>,
    /// Never chosen for the user. `None` stops the plan.
    pub install_drive: Option<DeviceKey>,
    /// Another display device, from the advanced settings. Checked like our own choice.
    #[serde(default)]
    pub display: Option<DeviceKey>,
    /// What the user agreed to. Everything else counts as "no".
    #[serde(default)]
    pub consents: BTreeSet<Consent>,
}

/// The checked result for one release and one set of choices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedPlan {
    pub target: MacTarget,
    /// Copied from the report. A plan can exist for a release that is not offered,
    /// so that it can be shown and tested. The build step must refuse it.
    pub offer: Offer,
    pub gpu: GpuPlan,
    pub install_drive: DeviceKey,
    pub disable: Vec<DisableRequest>,
    pub internet: InternetPlan,
    /// The chosen drive is behind VMD or RAID, or we could not rule it out. The stick is
    /// built first, and the setting is checked and changed later, during the same visit to
    /// the BIOS. False means that no such change is needed.
    pub pending_drive_mode_change: bool,
    pub needs: BTreeSet<Need>,
    /// Devices that stay as they are and will not work. For the summary.
    pub not_working: Vec<DeviceKey>,
    pub decisions: Vec<Decision>,
}

impl ResolvedPlan {
    /// The last check before a build. The device that shows the picture and the
    /// drive that gets macOS must never be switched off.
    pub fn is_consistent(&self) -> bool {
        self.gpu.is_consistent()
            && !self.disable.iter().any(|r| r.device == self.gpu.display || r.device == self.install_drive)
    }
}

/// A device that macOS must not use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisableRequest {
    pub device: DeviceKey,
    pub why: MessageKey,
    /// macOS would fail with the device switched on.
    pub mandatory: bool,
    /// Every request names who carries it out. That module refuses the build if it can't.
    pub carried_out_by: Carrier,
}

/// The part of the engine that switches a device off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Carrier {
    /// An added ACPI table.
    Acpi,
    /// A device property or boot argument in `config.plist`.
    Config,
}

/// How Apple's installer gets online.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InternetPlan {
    Cable { device: DeviceKey },
    WifiInInstaller { device: DeviceKey },
    /// The user gets a USB network adapter that macOS supports.
    UsbAdapter,
    NotSolved,
}

/// One decision of the engine, for the summary and for "Details".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub rule: RuleId,
    pub reason: MessageKey,
    pub evidence: Evidence,
}

/// Which Mac this PC will appear as. The serial numbers are made much later, by
/// another step, and never travel in this type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmbiosDecision {
    pub model: MacModelId,
    pub source: ChoiceSource,
    /// The ladder that led to the model, for example `03.P7`.
    pub rule: RuleId,
    pub reason: MessageKey,
    pub evidence: Evidence,
    /// Other models for the advanced settings, all supported by the chosen macOS.
    pub alternatives: Vec<MacModelId>,
    pub hints: SmbiosHints,
    pub notices: Vec<Message>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChoiceSource {
    Automatic,
    UserOverride,
}

/// Facts about the chosen model that later steps need.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmbiosHints {
    /// Apple's board names of the model, for USB maps. Empty when our table has none.
    pub board_ids: Vec<String>,
    /// Apple's code name for models with a T2 chip, such as `j137`.
    pub secure_boot_model: Option<String>,
    /// The model expects a PC without built-in graphics, so [`GpuPlan`] must not
    /// keep them running.
    pub expects_no_igpu: bool,
    pub needs_restrict_events: bool,
    pub needs_no_touch_id: bool,
    /// The first macOS that knows this model.
    pub min_macos: MacVersion,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DarwinVersion, SupportMatrix};

    fn plan() -> ResolvedPlan {
        let key = |n| DeviceKey::imported(n);
        ResolvedPlan {
            target: MacTarget::whole(MacRelease::Sequoia, DarwinVersion::new(24, 6, 0)),
            offer: Offer::NotYet { reason: SupportMatrix::NOT_LISTED },
            gpu: GpuPlan {
                display: key(1),
                roles: [(key(1), GpuRole::Display), (key(2), GpuRole::Disabled)].into(),
                cable_move: Some(CableMove { from: key(2), to: key(1) }),
            },
            install_drive: key(3),
            disable: vec![DisableRequest {
                device: key(2),
                why: MessageKey::from_static("compat.gpuUnsupported"),
                mandatory: true,
                carried_out_by: Carrier::Config,
            }],
            internet: InternetPlan::Cable { device: key(4) },
            pending_drive_mode_change: false,
            needs: [Need::AmdKernelPatches].into(),
            not_working: vec![key(5)],
            decisions: vec![Decision {
                rule: RuleId::from_static("02.5.2"),
                reason: MessageKey::from_static("compat.bestGraphics"),
                evidence: Evidence::Verified,
            }],
        }
    }

    #[test]
    fn a_plan_survives_a_round_trip() {
        let plan = plan();
        assert!(plan.is_consistent());
        let json = serde_json::to_string(&plan).unwrap();
        assert_eq!(serde_json::from_str::<ResolvedPlan>(&json).unwrap(), plan);
    }

    #[test]
    fn a_plan_must_not_switch_off_what_it_needs() {
        for device in [plan().gpu.display, plan().install_drive] {
            let mut bad = plan();
            bad.disable[0].device = device;
            assert!(!bad.is_consistent());
        }
    }

    #[test]
    fn exactly_one_device_shows_the_picture() {
        let mut none = plan().gpu;
        none.roles.insert(none.display.clone(), GpuRole::Secondary);
        assert!(!none.is_consistent());
        let mut two = plan().gpu;
        two.roles.insert(DeviceKey::imported(2), GpuRole::Display);
        assert!(!two.is_consistent());
        let mut missing = plan().gpu;
        missing.display = DeviceKey::imported(9);
        assert!(!missing.is_consistent());
    }

    #[test]
    fn choices_start_without_a_drive_and_without_consent() {
        let choices: Choices = serde_json::from_str(r#"{"release":"sequoia"}"#).unwrap();
        assert_eq!(choices.install_drive, None);
        assert!(choices.consents.is_empty());
        assert!(serde_json::from_str::<Choices>("{}").is_err());
    }
}
