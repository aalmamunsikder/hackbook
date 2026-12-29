//! What works on which macOS release, and what the app offers.
//!
//! Two questions stay apart: "can macOS run here?" ([`ReleaseStatus`]) and "can
//! this version of the app set it up?" ([`Offer`]). The main screen shows the
//! second. Neither says that anybody tested it: that is [`Evidence`].

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    ChipsetClass, CpuGeneration, CpuVendor, DeviceKey, Evidence, FormFactor, GpuFamily, GpuPlan, HardwareProfile,
    MacRelease, MacVersion, Message, MessageKey, RuleId, Tri, UnknownValue,
};

// --- the support matrix ----------------------------------------------------

/// What the app does with a kind of PC and a macOS release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Offer {
    /// The app can build it.
    Offered,
    /// It may be possible, but we can't set it up yet.
    NotYet { reason: MessageKey },
    Never { reason: MessageKey },
}

impl Offer {
    pub const fn is_offered(&self) -> bool {
        matches!(self, Offer::Offered)
    }

    /// Higher is more careful.
    const fn caution(&self) -> u8 {
        match self {
            Offer::Offered => 0,
            Offer::NotYet { .. } => 1,
            Offer::Never { .. } => 2,
        }
    }
}

/// Which PCs a row is about. An empty list or `None` means "any". An unknown fact
/// never matches a list, so a PC we don't understand is never offered by accident.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct PlatformMatch {
    pub vendor: Option<CpuVendor>,
    pub generations: BTreeSet<CpuGeneration>,
    pub form_factors: BTreeSet<FormFactor>,
    pub chipsets: BTreeSet<ChipsetClass>,
}

/// The facts of a PC that rows are compared with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlatformFacts {
    pub vendor: CpuVendor,
    pub generation: CpuGeneration,
    pub form_factor: FormFactor,
    pub chipset: ChipsetClass,
}

impl From<&HardwareProfile> for PlatformFacts {
    fn from(profile: &HardwareProfile) -> Self {
        PlatformFacts {
            vendor: profile.cpu.vendor.or_unknown(),
            generation: profile.cpu.generation(),
            form_factor: profile.form_factor.or_unknown(),
            chipset: profile.board.chipset.value().map(|chipset| chipset.class).unwrap_or_default(),
        }
    }
}

impl PlatformMatch {
    pub fn matches(&self, facts: &PlatformFacts) -> bool {
        fn allows<T: UnknownValue + Ord>(list: &BTreeSet<T>, value: T) -> bool {
            list.is_empty() || (value != T::UNKNOWN && list.contains(&value))
        }
        self.vendor.is_none_or(|vendor| vendor == facts.vendor && vendor != CpuVendor::UNKNOWN)
            && allows(&self.generations, facts.generation)
            && allows(&self.form_factors, facts.form_factor)
            && allows(&self.chipsets, facts.chipset)
    }
}

/// One row of the support list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SupportRow {
    pub platform: PlatformMatch,
    /// The device that shows the picture.
    pub gpu: GpuFamily,
    pub release: MacRelease,
    pub offer: Offer,
    pub evidence: Evidence,
    /// The kinds of PC with a completed installation. No names of people or serial numbers.
    #[serde(default)]
    pub tested_on: Vec<String>,
}

/// The only list of what the app offers. No other crate may keep its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SupportMatrix {
    pub version: u32,
    pub rows: Vec<SupportRow>,
}

impl SupportMatrix {
    /// The reason when no row matches.
    pub const NOT_LISTED: MessageKey = MessageKey::from_static("support.notListed");

    /// The answer for one PC, one display device and one release. If several rows
    /// match, the most careful one wins, so the order of the rows does not matter.
    /// No matching row means "not yet".
    pub fn offer(&self, facts: &PlatformFacts, gpu: GpuFamily, release: MacRelease) -> Offer {
        self.rows
            .iter()
            .filter(|row| row.release == release && row.gpu == gpu && gpu != GpuFamily::UNKNOWN)
            .filter(|row| row.platform.matches(facts))
            .map(|row| &row.offer)
            .max_by_key(|offer| offer.caution())
            .cloned()
            .unwrap_or(Offer::NotYet { reason: Self::NOT_LISTED })
    }

    /// Positions of rows that must not be in a release of the app. Either they claim more
    /// than they can prove: a row may be offered only after a completed installation, and
    /// a test needs a record of the PC. Or they name something we do not know, which is
    /// most likely a spelling mistake and would never match.
    pub fn bad_rows(&self) -> Vec<usize> {
        let bad = |row: &SupportRow| {
            let tested = row.evidence == Evidence::HardwareTested;
            tested == row.tested_on.is_empty() || (row.offer.is_offered() && !tested) || row.names_unknown()
        };
        self.rows.iter().enumerate().filter(|(_, row)| bad(row)).map(|(at, _)| at).collect()
    }
}

impl SupportRow {
    fn names_unknown(&self) -> bool {
        self.gpu == GpuFamily::UNKNOWN
            || self.platform.vendor == Some(CpuVendor::UNKNOWN)
            || self.platform.generations.contains(&CpuGeneration::UNKNOWN)
            || self.platform.form_factors.contains(&FormFactor::UNKNOWN)
            || self.platform.chipsets.contains(&ChipsetClass::UNKNOWN)
    }
}

// --- one device on one release ---------------------------------------------

/// How a device works on a release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SupportCell {
    pub path: SupportPath,
    pub stability: Stability,
    /// Lowest point version, for example 12.1 within Monterey.
    pub minimum: Option<MacVersion>,
    /// Graphics without Metal: slow, and many apps don't work.
    pub renderer_limited: bool,
    /// What the build has to add to make it work.
    #[serde(default)]
    pub needs: BTreeSet<Need>,
    pub evidence: Evidence,
    pub rule: RuleId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SupportPath {
    /// Apple's own driver.
    Native,
    /// Apple's own driver, after a changed property or device id.
    NativeTweaked,
    /// A community driver that OpenCore loads. macOS files stay untouched.
    InjectedKext,
    /// The user must install a driver package inside macOS.
    PostInstall,
    /// OpenCore Legacy Patcher changes macOS system files.
    RootPatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stability {
    Stable,
    /// Widely used but unofficial, with known rough edges.
    Community,
    /// New, unfinished or untried on this device. Needs the user's consent.
    Experimental,
}

/// Something the build needs for a device or processor. Later crates turn it into
/// kexts and settings; this only names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Need {
    /// The kernel patches for AMD processors.
    AmdKernelPatches,
    /// The kernel patches for Aquantia network chips.
    NetworkPatches,
    /// The part of the AMD patches that lets old Intel clocks drift without stopping macOS.
    ClockPatches,
    /// Present an 11th generation or newer Intel processor as Comet Lake.
    CometLakeCpuIdentity,
    /// For processors without AVX2 on Ventura and newer.
    CryptexFixup,
    /// Present Skylake graphics as Kaby Lake.
    KabyLakeIdentity,
    /// Present a graphics card as a sister model that Apple's driver accepts.
    GpuIdentity,
    GraphicsDriver(GraphicsDriver),
    /// The NVMeFix driver for drives with known problems.
    NvmeFix,
    /// The PC711Probe driver for SK hynix drives that stop macOS 11 to 15.
    SkHynixDrive,
    /// OpenCore Legacy Patcher after the installation.
    RootPatcher,
}

/// Graphics drivers that do not come from Apple. At most one of them can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GraphicsDriver {
    WhateverXe,
    NootedRed,
    /// Our own, for the Radeon RX 6000 cards that Apple left out. Only for Sequoia.
    HackbookRadeon,
    NullMoth,
    NvidiaWebDrivers,
}

/// A release without an entry means "does not work there". If the device itself is
/// not known, see [`DeviceVerdict::known`]: then nothing is said at all.
pub type SupportMap = BTreeMap<MacRelease, SupportCell>;

/// Internet in Apple's installer and in the finished macOS are two different facts.
/// The installer downloads macOS, so the first one decides whether it can finish.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSupport {
    pub works_in_installer: Tri,
    pub works_in_macos: Tri,
}

// --- the report --------------------------------------------------------------

/// The full answer for one PC. Always computed in full, so that the user sees all
/// problems at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatReport {
    pub schema_version: u32,
    /// Date of the rule data, shown in "Details".
    pub data_version: String,
    pub outcome: Outcome,
    pub blockers: Vec<Blocker>,
    /// The processor comes first, under [`DeviceKey::cpu`].
    pub devices: Vec<DeviceVerdict>,
    /// Always all nine, newest first.
    pub releases: Vec<ReleaseVerdict>,
    pub suggested: Option<MacRelease>,
    pub suggestion_reasons: Vec<MessageKey>,
    /// Steps that need the user's yes. An answer goes into [`crate::Choices::consents`].
    pub consents: Vec<ConsentRequest>,
    pub warnings: Vec<Message>,
}

impl CompatReport {
    pub const SCHEMA_VERSION: u32 = 1;

    pub fn release(&self, release: MacRelease) -> Option<&ReleaseVerdict> {
        self.releases.iter().find(|verdict| verdict.release == release)
    }

    /// The verdict on one device. The category is needed because one device can have two jobs
    /// and then has two verdicts with the same key, such as a stick with Wi-Fi and Bluetooth.
    pub fn device(&self, key: &DeviceKey, category: DeviceCategory) -> Option<&DeviceVerdict> {
        self.devices.iter().find(|verdict| &verdict.device == key && verdict.category == category)
    }

    /// Every verdict on one device, in the order of the report.
    pub fn verdicts(&self, key: &DeviceKey) -> Vec<&DeviceVerdict> {
        self.devices.iter().filter(|verdict| &verdict.device == key).collect()
    }

    /// The releases that this version of the app can build for this PC.
    pub fn offered(&self) -> impl Iterator<Item = &ReleaseVerdict> {
        self.releases.iter().filter(|verdict| verdict.can_build())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// At least one release should work. Whether we can build it is in [`ReleaseVerdict::offer`].
    Ready,
    /// A setting, a cable or a new scan solves everything that is in the way.
    NeedsUserFix,
    ExperimentalOnly,
    NotPossible,
}

/// Something that stops the user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Blocker {
    pub code: BlockerCode,
    /// A setting, a cable, an update or a new scan solves it. Buying something does not count.
    pub user_fixable: bool,
    pub devices: Vec<DeviceKey>,
    pub message: Message,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlockerCode {
    /// The scan is missing something. This says nothing about the PC.
    NoGpuInReport,
    /// There is a graphics device, but it is not in our tables. It may work or not.
    GpuNotKnown,
    /// We could not tell which graphics device the built-in screen is connected to, and the
    /// answer depends on it.
    PanelWiringNotKnown,
    NoStorageInReport,
    CpuFeaturesUnknown,
    /// The PC was started through OpenCore, so the scan may describe a disguise.
    StartedThroughOpenCore,

    CpuNotSupported,
    CpuTooOld,
    NoSupportedGpu,
    LaptopPanelGpuUnsupported,

    /// Only when every drive that could be used is behind Intel VMD or RAID and
    /// cannot be identified. Otherwise see [`crate::ResolvedPlan::pending_drive_mode_change`].
    IntelVmdOn,
    IntelRaidOn,
    NoUsableDrive,
    /// Every internal drive is below the smallest size for macOS.
    DriveTooSmall,
    /// macOS would touch this drive and could crash, even if it is not the target.
    /// The user removes it or switches it off in the BIOS.
    ProblemDrivePresent,
}

/// What the rules say about one device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceVerdict {
    pub device: DeviceKey,
    pub category: DeviceCategory,
    pub support: SupportMap,
    /// Network devices only. A release without an entry means "we don't know".
    #[serde(default)]
    pub network: BTreeMap<MacRelease, NetworkSupport>,
    /// False: we do not recognise the device. An empty `support` then means
    /// "unknown", and the text must never say "not supported".
    pub known: bool,
    pub message: Message,
}

hw_enum! {
    DeviceCategory {
        Processor,
        Graphics,
        StorageController,
        Drive,
        Ethernet,
        WiFi,
        Audio,
        Bluetooth,
        CardReader,
        FingerprintReader,
    } or Other
}

/// What the rules say about one release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseVerdict {
    pub release: MacRelease,
    pub status: ReleaseStatus,
    /// From the support matrix, for the display device of `gpu_plan`.
    pub offer: Offer,
    /// The weakest evidence among the processor, the display device and the best drive.
    pub evidence: Evidence,
    pub gpu_plan: Option<GpuPlan>,
    pub features: FeatureMatrix,
    /// `None` when the release is not possible.
    pub score: Option<Score>,
    pub gets_security_updates: bool,
    pub problems: Vec<Message>,
}

impl ReleaseVerdict {
    /// The app can set this up: it is possible, and the support matrix offers it.
    pub fn can_build(&self) -> bool {
        self.offer.is_offered() && self.status != ReleaseStatus::NotPossible
    }
}

/// What the rules expect. This is a prediction, not a test result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReleaseStatus {
    /// Should work without extra steps.
    Works,
    /// The screen needs a driver package or a patched system after the installation.
    ExtraSteps,
    /// Something essential is new or unproven. The user must agree first.
    Experimental,
    NotPossible,
}

/// What the user can expect from each part of the PC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureMatrix {
    pub graphics: FeatureState,
    pub ethernet: FeatureState,
    pub wifi: FeatureState,
    pub audio: FeatureState,
    pub bluetooth: FeatureState,
    pub card_reader: FeatureState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FeatureState {
    Good,
    ExtraSteps,
    Experimental,
    /// The PC has the part, and it will not work.
    No,
    /// The PC does not have the part.
    Absent,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Decides the suggestion. Compared from top to bottom; higher is better.
/// Internet is left out on purpose: we suggest the best release and solve the
/// internet problem on its own screen (00, C14).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    pub offered: bool,
    /// macOS uses the graphics that the person has chosen, or nobody has chosen any.
    pub wanted: bool,
    /// Not experimental.
    pub safe: bool,
    /// Graphics tier 0 to 3.
    pub graphics: u8,
    /// Monterey or newer.
    pub modern: bool,
    /// Apple still fixes security problems in it.
    pub security: bool,
    /// One point for sound, one for Bluetooth.
    pub extras: u8,
    /// Our own order of preference. No two releases have the same.
    pub preference: u8,
}

/// Something the user has to agree to first. Everything starts as "no".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsentRequest {
    pub consent: Consent,
    /// The releases it is about. Empty means all.
    pub releases: Vec<MacRelease>,
    pub devices: Vec<DeviceKey>,
    pub message: Message,
}

/// A step that needs a clear yes from the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Consent {
    ExperimentalRelease,
    /// macOS protections are off and small updates stop working.
    RootPatching,
    /// A graphics driver from volunteers needs macOS with less protection.
    LessProtection,
    NoSecurityUpdates,
    ExternalDrive,
    /// The chosen drive is known to cause crashes.
    RiskyDrive,
    /// VMD or RAID must be turned off, which can stop Windows from starting.
    DriveModeChange,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(offer: Offer, evidence: Evidence, tested_on: &[&str]) -> SupportRow {
        SupportRow {
            platform: PlatformMatch {
                vendor: Some(CpuVendor::Intel),
                generations: [CpuGeneration::CoffeeLake].into(),
                form_factors: [FormFactor::Desktop].into(),
                chipsets: BTreeSet::new(),
            },
            gpu: GpuFamily::CoffeeLake,
            release: MacRelease::Sequoia,
            offer,
            evidence,
            tested_on: tested_on.iter().map(|text| text.to_string()).collect(),
        }
    }

    const FACTS: PlatformFacts = PlatformFacts {
        vendor: CpuVendor::Intel,
        generation: CpuGeneration::CoffeeLake,
        form_factor: FormFactor::Desktop,
        chipset: ChipsetClass::Unknown,
    };

    fn never() -> Offer {
        Offer::Never { reason: MessageKey::from_static("support.test") }
    }

    #[test]
    fn no_row_means_not_yet() {
        let not_listed = Offer::NotYet { reason: SupportMatrix::NOT_LISTED };
        let empty = SupportMatrix::default();
        assert_eq!(empty.offer(&FACTS, GpuFamily::CoffeeLake, MacRelease::Sequoia), not_listed);

        let matrix = SupportMatrix { version: 1, rows: vec![row(Offer::Offered, Evidence::HardwareTested, &["Z390"])] };
        assert_eq!(matrix.offer(&FACTS, GpuFamily::CoffeeLake, MacRelease::Sequoia), Offer::Offered);
        assert_eq!(matrix.offer(&FACTS, GpuFamily::CoffeeLake, MacRelease::Sonoma), not_listed);
        assert_eq!(matrix.offer(&FACTS, GpuFamily::Navi23, MacRelease::Sequoia), not_listed);
    }

    #[test]
    fn unknown_facts_are_never_offered() {
        let matrix = SupportMatrix { version: 1, rows: vec![row(Offer::Offered, Evidence::HardwareTested, &["Z390"])] };
        let unknowns = [
            PlatformFacts { vendor: CpuVendor::Other, ..FACTS },
            PlatformFacts { generation: CpuGeneration::Unknown, ..FACTS },
            PlatformFacts { form_factor: FormFactor::Unknown, ..FACTS },
            PlatformFacts::from(&HardwareProfile::default()),
        ];
        for facts in unknowns {
            assert!(!matrix.offer(&facts, GpuFamily::CoffeeLake, MacRelease::Sequoia).is_offered(), "{facts:?}");
        }
        // Not even if a row names the unknown value, for example after reading a newer file.
        let mut odd = row(Offer::Offered, Evidence::HardwareTested, &["Z390"]);
        odd.platform.form_factors = [FormFactor::Unknown].into();
        odd.gpu = GpuFamily::Unknown;
        let matrix = SupportMatrix { version: 1, rows: vec![odd] };
        let facts = PlatformFacts { form_factor: FormFactor::Unknown, ..FACTS };
        assert!(!matrix.offer(&facts, GpuFamily::Unknown, MacRelease::Sequoia).is_offered());
    }

    #[test]
    fn the_most_careful_row_wins_in_any_order() {
        let offered = row(Offer::Offered, Evidence::HardwareTested, &["Z390"]);
        let mut rows = vec![offered, row(never(), Evidence::Verified, &[])];
        for _ in 0..2 {
            let matrix = SupportMatrix { version: 1, rows: rows.clone() };
            assert_eq!(matrix.offer(&FACTS, GpuFamily::CoffeeLake, MacRelease::Sequoia), never());
            rows.reverse();
        }
    }

    #[test]
    fn claims_without_a_test_are_found() {
        let rows = vec![
            row(Offer::Offered, Evidence::HardwareTested, &["Z390, UHD 630"]),
            row(never(), Evidence::Verified, &[]),
            row(Offer::Offered, Evidence::Verified, &[]),
            row(never(), Evidence::HardwareTested, &[]),
            row(never(), Evidence::Verified, &["Z390"]),
        ];
        assert_eq!(SupportMatrix { version: 1, rows }.bad_rows(), [2, 3, 4]);
    }

    #[test]
    fn a_misspelled_name_is_found() {
        let good = SupportMatrix { version: 1, rows: vec![row(never(), Evidence::Verified, &[])] };
        assert!(good.bad_rows().is_empty());
        let json = serde_json::to_string(&good).unwrap();
        for name in ["coffeeLake", "desktop", "intel"] {
            let wrong = json.replacen(&format!("\"{name}\""), "\"typo\"", 1);
            assert_eq!(serde_json::from_str::<SupportMatrix>(&wrong).unwrap().bad_rows(), [0], "{name}");
        }
    }

    #[test]
    fn the_matrix_survives_a_round_trip_and_refuses_spelling_mistakes() {
        let matrix = SupportMatrix { version: 3, rows: vec![row(never(), Evidence::ReferenceOnly, &[])] };
        let json = serde_json::to_string(&matrix).unwrap();
        assert_eq!(serde_json::from_str::<SupportMatrix>(&json).unwrap(), matrix);
        // A dropped limit would offer the row to more PCs than intended.
        let wrong = json.replace("generations", "generation");
        assert!(serde_json::from_str::<SupportMatrix>(&wrong).is_err());
    }

    #[test]
    fn scores_compare_from_the_top() {
        let base = Score {
            wanted: true,
            offered: false,
            safe: true,
            graphics: 3,
            modern: true,
            security: true,
            extras: 2,
            preference: 9,
        };
        assert!(Score { offered: true, graphics: 0, ..base } > base);
        assert!(Score { graphics: 2, extras: 9, ..base } < base);
        assert!(Score { preference: 8, ..base } < base);
    }

    #[test]
    fn support_maps_use_release_names_as_keys() {
        let cell = SupportCell {
            path: SupportPath::NativeTweaked,
            stability: Stability::Stable,
            minimum: Some(MacVersion::new(12, 1, 0)),
            renderer_limited: false,
            needs: [Need::GpuIdentity, Need::GraphicsDriver(GraphicsDriver::HackbookRadeon)].into(),
            evidence: Evidence::Verified,
            rule: RuleId::from_static("02.A4"),
        };
        let map: SupportMap = [(MacRelease::Monterey, cell)].into();
        let json = serde_json::to_string(&map).unwrap();
        assert!(json.starts_with(r#"{"monterey":{"path":"nativeTweaked""#) && json.contains(r#""12.1""#), "{json}");
        assert_eq!(serde_json::from_str::<SupportMap>(&json).unwrap(), map);
    }

    #[test]
    fn nothing_known_about_the_network_is_not_a_no() {
        let support = NetworkSupport::default();
        assert!(support.works_in_installer.is_unknown() && support.works_in_macos.is_unknown());
        assert_eq!(FeatureMatrix::default().wifi, FeatureState::Unknown);
    }
}
