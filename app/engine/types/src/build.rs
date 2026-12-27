//! Plans that travel from the crates that decide (`acpi`, `kexts`, `config`) to
//! the crate that makes the files (`build`).
//!
//! Lists are in their final order, and everything in them is used: what is not
//! wanted is left out, never "present but switched off". Paths use `/`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{
    AcpiPath, ChoiceSource, DeviceKey, Evidence, KernelRange, MacTarget, Message, MessageKey, Offer, ParseError, PciId,
    RuleId, Tri,
};

// --- small building blocks -------------------------------------------------

key_type! {
    /// One download of the catalogue, for example `lilu`. Its version, address and
    /// hash are in the catalogue only.
    ComponentId
}

key_type! {
    /// One kext of our kext table, for example `WhateverGreen`.
    KextId
}

/// Holds a value with serial numbers or other identity data. It prints as
/// `[hidden]` and can't be turned into JSON, so it can't reach a log, a report or
/// the window by accident.
///
/// ```compile_fail
/// serde_json::to_string(&hackbook_types::Private::new(1)).unwrap();
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct Private<T>(T);

impl<T> Private<T> {
    pub const fn new(value: T) -> Self {
        Private(value)
    }

    /// Only for writing the final file and for checks. Never for messages or errors.
    pub const fn expose(&self) -> &T {
        &self.0
    }

    pub fn into_exposed(self) -> T {
        self.0
    }
}

impl<T> fmt::Debug for Private<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[hidden]")
    }
}

/// Raw bytes without private data. In JSON they are hex text: `5F4F5349`.
/// Long values print only their length.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bytes(pub Vec<u8>);

impl From<Vec<u8>> for Bytes {
    fn from(bytes: Vec<u8>) -> Self {
        Bytes(bytes)
    }
}

impl From<&[u8]> for Bytes {
    fn from(bytes: &[u8]) -> Self {
        Bytes(bytes.to_vec())
    }
}

impl<const N: usize> From<[u8; N]> for Bytes {
    fn from(bytes: [u8; N]) -> Self {
        Bytes(bytes.to_vec())
    }
}

impl std::ops::Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Display for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02X}"))
    }
}

impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.len() <= 32 { write!(f, "Bytes({self})") } else { write!(f, "Bytes({} bytes)", self.0.len()) }
    }
}

/// Pairs of hex digits, upper or lower case, without spaces.
fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    let digit = |b: &u8| char::from(*b).to_digit(16).and_then(|d| u8::try_from(d).ok());
    text.as_bytes()
        .chunks(2)
        .map(|pair| match pair {
            [high, low] => Some((digit(high)? << 4) | digit(low)?),
            _ => None,
        })
        .collect()
}

impl FromStr for Bytes {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        hex_bytes(text).map(Bytes).ok_or_else(|| ParseError::new("hex bytes", text))
    }
}

/// A SHA-256 value. Text: 64 hex digits, written in lower case. This crate only
/// carries hashes. `fetch` and `build` calculate them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sha256Hash(pub [u8; 32]);

impl fmt::Display for Sha256Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Sha256Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sha256Hash({self})")
    }
}

impl FromStr for Sha256Hash {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let bytes = hex_bytes(text).and_then(|bytes| bytes.try_into().ok());
        bytes.map(Sha256Hash).ok_or_else(|| ParseError::new("SHA-256 value", text))
    }
}

/// A path below a folder that the field names, such as `EFI/OC/OpenCore.efi`.
/// It can't leave that folder, and it is valid on Windows, Linux and FAT32: plain
/// ASCII, no `..`, no empty part, no Windows device name, at most 240 characters.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelPath(String);

impl RelPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The same path below `folder`. Fails only if the result is not a valid path.
    pub fn under(&self, folder: &str) -> Result<RelPath, ParseError> {
        format!("{folder}/{}", self.0).parse()
    }

    pub fn first_part(&self) -> &str {
        self.0.split('/').next().unwrap_or_default()
    }

    /// FAT32 and Windows treat `A.efi` and `a.EFI` as the same file. Compare this
    /// text to find such pairs.
    pub fn without_case(&self) -> String {
        self.0.to_ascii_lowercase()
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for RelPath {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let ok = text.len() <= 240 && text.split('/').all(is_safe_name);
        if ok { Ok(RelPath(text.to_owned())) } else { Err(ParseError::new("relative path", text)) }
    }
}

fn is_safe_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|n| n.len() == 1 && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT");
    !name.is_empty()
        && !device
        && !name.starts_with(' ')
        && !name.ends_with([' ', '.'])
        && name.bytes().all(|b| (b == b' ' || b.is_ascii_graphic()) && !b"\\/:*?\"<>|".contains(&b))
}

serde_as_text!(Bytes, Sha256Hash, RelPath);

// --- ACPI, made by the crate `acpi` ----------------------------------------

/// Everything that OpenCore does with the ACPI tables. OpenCore's order is delete,
/// quirks, patch, add, so patches never touch our own tables.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpiPlan {
    pub tables: Vec<GeneratedTable>,
    pub deletes: Vec<AcpiDelete>,
    pub patches: Vec<AcpiPatch>,
    pub quirks: AcpiQuirks,
    pub hints: AcpiHints,
    /// One for every rule that was looked at, "not needed" included.
    pub results: Vec<AcpiResult>,
    /// The repair for a PC that wakes up by itself, if nobody has asked for it yet. It goes into the files switched off:
    /// newer versions of macOS don't give out the tables, so nobody can make it there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<WaitingRepair>,
}

/// A table and its patches that are good only together, so they are always switched on and off together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingRepair {
    pub table: GeneratedTable,
    pub patches: Vec<AcpiPatch>,
}

impl AcpiPlan {
    /// Something essential could not be done. No files may be made from this plan.
    pub fn is_blocked(&self) -> bool {
        self.results.iter().any(|result| result.outcome == AcpiOutcome::Blocked)
    }
}

/// A finished table for `EFI/OC/ACPI`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedTable {
    /// The name only, for example `SSDT-EC.aml`.
    pub file_name: RelPath,
    /// ASCII, for the `Comment` in `config.plist`.
    pub comment: String,
    /// The whole table with its header. Never a `DSDT`.
    pub bytes: Bytes,
}

/// Which firmware tables an entry is for. Zero means "any", as in OpenCore.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TableFilter {
    /// For example `*b"SSDT"`.
    pub signature: [u8; 4],
    pub oem_table_id: [u8; 8],
    pub length: u32,
}

/// An entry of `ACPI > Delete`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpiDelete {
    pub comment: String,
    pub table: TableFilter,
    /// Every table that fits, not only the first.
    pub all: bool,
}

/// An entry of `ACPI > Patch`, with OpenCore's meaning of every field.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpiPatch {
    pub comment: String,
    pub table: TableFilter,
    /// Where to start searching. `None` is written as an empty text.
    pub base: Option<AcpiPath>,
    pub base_skip: u32,
    /// `find` and `replace` have the same length. The masks have it too, or are empty.
    pub find: Bytes,
    pub mask: Bytes,
    pub replace: Bytes,
    pub replace_mask: Bytes,
    /// 0 means every place.
    pub count: u32,
    pub skip: u32,
    /// How many bytes to search. 0 means the whole table.
    pub limit: u32,
}

/// `ACPI > Quirks`. All off is the default and the normal result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpiQuirks {
    pub fadt_enable_reset: bool,
    pub normalize_headers: bool,
    pub rebase_regions: bool,
    pub reset_hw_sig: bool,
    pub reset_logo_status: bool,
    pub sync_table_ids: bool,
}

/// What the tables say, for the kext and config crates. `None` and
/// [`Tri::Unknown`] mean that we could not tell.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AcpiHints {
    pub pci_root: Option<AcpiPath>,
    pub lpc: Option<AcpiPath>,
    pub igpu: Option<AcpiPath>,
    /// The USB controllers.
    pub xhci: Vec<AcpiPath>,
    pub i2c_hid_devices: Vec<AcpiPath>,
    /// The embedded controller has fields wider than 8 bits. On a laptop, only a
    /// clear "no" means that ECEnabler is not needed.
    pub ec_has_wide_fields: Tri,
    /// The touchpad can use its interrupt line. Otherwise it has to be polled.
    pub gpio_trackpad_ready: Tri,
    /// It could, but a second touch device is on the bus, so it is polled to be safe.
    #[serde(default)]
    pub gpio_trackpad_shared: bool,
    /// A device for the special keys of a Lenovo laptop is there.
    pub lenovo_keys: bool,
    /// A sensor for the light of the room is there.
    pub light_sensor: bool,
    /// Our plan switches the firmware's USB root hubs off for macOS.
    pub rhub_disabled: bool,
    /// Devices that our tables switch off for macOS. Every `DisableRequest` with
    /// the carrier `Acpi` must be in here, or the plan is blocked.
    pub switched_off: BTreeSet<DeviceKey>,
    /// Graphics chips that our tables take the power from. They are hidden as well.
    #[serde(default)]
    pub powered_off: BTreeSet<DeviceKey>,
    /// Two changes that nobody gets without asking would work here, or are in the plan because
    /// the person asked: no waking by USB, and USB root hubs that macOS sets up itself.
    #[serde(default)]
    pub can_stay_asleep: bool,
    #[serde(default)]
    pub can_hide_hub: bool,
    /// A fingerprint reader that is not on the USB bus, and that NativeTouchID knows.
    #[serde(default)]
    pub fingerprint_reader: bool,
    /// Our tables have a pretended network port, which needs the driver NullEthernet.
    #[serde(default)]
    pub pretend_network: bool,
    /// Names of PCI devices, as far as the tables show them.
    pub paths: BTreeMap<DeviceKey, AcpiPath>,
}

/// What came out of one ACPI rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpiResult {
    pub rule: RuleId,
    pub outcome: AcpiOutcome,
    pub reason: MessageKey,
    pub evidence: Evidence,
    /// Only if the user should know about it.
    pub notice: Option<Message>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AcpiOutcome {
    /// Checked, nothing to do.
    NotNeeded,
    /// The firmware already does this.
    AlreadyPresent,
    Generated,
    /// Could not or should not be done. It is safe to go on.
    SkippedOptional,
    /// Essential, and could not be done.
    Blocked,
}

// --- kexts, made by the crate `kexts` --------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KextPlan {
    /// The final load order for `Kernel > Add`. Nested plug-ins have their own entry.
    pub ordered: Vec<PlannedKext>,
    /// Files of kexts that we write ourselves, such as a USB map. Paths start with `EFI/`.
    #[serde(default)]
    pub generated: Vec<FilePlacement>,
    /// `None` if there is no sound chip that we can set up.
    pub audio: Option<AudioPlan>,
    pub requests: Vec<ConfigRequest>,
    #[serde(default)]
    pub notices: Vec<Message>,
    /// Extras and experiments that fit this PC, in use or not. Nobody gets one without asking.
    #[serde(default)]
    pub offers: Vec<KextId>,
}

impl KextPlan {
    /// The kext or one of its plug-ins is in the plan.
    pub fn has(&self, id: &KextId) -> bool {
        self.ordered.iter().any(|kext| kext.id == *id)
    }
}

/// One bundle for `Kernel > Add`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedKext {
    /// The kext that was chosen. A nested plug-in has the id of its parent.
    pub id: KextId,
    /// The download that contains it. Its unpacked folder has the name of the first
    /// part of `bundle_path`. `None` if we make the kext: see [`KextPlan::generated`].
    pub component: Option<ComponentId>,
    /// Below `EFI/OC/Kexts`: `VoodooPS2Controller.kext/Contents/PlugIns/VoodooInput.kext`.
    pub bundle_path: RelPath,
    /// Below the bundle: `Contents/MacOS/Lilu`. `None` for a kext without code.
    pub executable_path: Option<RelPath>,
    /// Below the bundle: `Contents/Info.plist`.
    pub plist_path: RelPath,
    /// The expected `CFBundleIdentifier`. `None` if nobody has confirmed it yet.
    pub identifier: Option<String>,
    /// What the kext supports. Not narrowed to the chosen macOS without need.
    pub kernel: KernelRange,
    pub tier: KextTier,
    pub rule: RuleId,
    pub reason: MessageKey,
    pub evidence: Evidence,
    /// The device that needs it.
    pub device: Option<DeviceKey>,
}

impl PlannedKext {
    pub fn is_plugin(&self) -> bool {
        self.bundle_path.as_str().contains('/')
    }
}

/// How much depends on a kext.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KextTier {
    /// macOS does not start without it.
    Boot,
    /// A device or function needs it.
    Feature,
    /// An extra that the user switched on.
    Optional,
    /// Needs the user's consent.
    Experimental,
}

/// The sound setup. The kext crate is the only one that chooses it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioPlan {
    /// The kext that reads the layout.
    pub driver: KextId,
    pub codec: PciId,
    /// The PCI function that gets the `layout-id`. If it is `None`, or its path is
    /// not known, `config` uses a boot argument. Never both.
    pub controller: Option<DeviceKey>,
    /// 0 is a valid layout.
    pub layout: u16,
    /// What to try next if there is no sound, best first, without `layout`.
    pub alternatives: Vec<u16>,
    pub source: ChoiceSource,
    pub evidence: Evidence,
}

/// Something that a kext needs in `config.plist`. The crate `config` carries out
/// every request or refuses the plan. It decides on `SecureBootModel` and
/// `revpatch` by itself, so there are no requests for them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigRequest {
    pub kext: KextId,
    pub setting: ConfigSetting,
    pub rule: RuleId,
    pub evidence: Evidence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConfigSetting {
    /// Switch a kernel quirk on.
    KernelQuirk(KernelQuirk),
    /// One argument, for example `-vi2c-force-polling`.
    BootArgument(String),
    /// `guid` in upper case, for example `7C436110-AB2A-4BBB-A880-FE41995C9F82`.
    Nvram { guid: String, name: String, value: Bytes },
    /// A property of a PCI device. `config` turns the key into the device path.
    DeviceProperty { device: DeviceKey, name: String, value: PropertyValue },
    /// Change a kext that we add. Both byte strings have the same length.
    KernelPatch { comment: String, identifier: String, find: Bytes, replace: Bytes, kernel: KernelRange },
    /// Stop a kext of macOS from loading.
    BlockKext { identifier: String, kernel: KernelRange, strategy: BlockStrategy },
}

/// The kernel quirks that a kext can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KernelQuirk {
    DisableLinkeditJettison,
    ForceAquantiaEthernet,
}

/// The type is always stated. Never guess it from the look of a text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PropertyValue {
    Data(Bytes),
    Text(String),
    Bool(bool),
}

/// OpenCore's `Kernel > Block > Strategy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlockStrategy {
    Disable,
    Exclude,
}

// --- the build -------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BuildProfile {
    /// The stick that starts Apple's installer.
    Install,
    /// The finished Mac, once macOS works.
    Daily,
}

/// One file or folder on the stick, and where it comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePlacement {
    /// Below the root of the stick: `EFI/OC/Drivers/OpenRuntime.efi`.
    pub path: RelPath,
    pub kind: FileKind,
    pub source: FileSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    /// OpenCore itself and the file that the firmware starts.
    Boot,
    Acpi,
    Kext,
    Driver,
    Tool,
    /// Pictures and fonts of the start menu.
    Resource,
    /// Help for the user in the root of the stick, and its name in the start menu.
    Guide,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileSource {
    /// `output` is the name that the catalogue gives to an unpacked file or folder.
    /// A folder is copied whole.
    Component { id: ComponentId, output: RelPath },
    /// Made by us. Never for `config.plist` or anything else with serial numbers.
    Generated(Bytes),
}

/// Everything that the build needs. It is final before the files are put together:
/// the build crate decides nothing and copies only what is named here.
///
/// It holds serial numbers in `config`, so it can't be stored as JSON. After a
/// restart of the app the plan is made again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildPlan {
    pub profile: BuildProfile,
    pub target: MacTarget,
    /// From [`crate::ResolvedPlan`]. See [`BuildPlan::may_be_built`].
    pub offer: Offer,
    /// The person was told clearly that nobody has tested this, and said yes. It never
    /// changes the offer.
    pub untested_accepted: bool,
    /// All parts of OpenCore, `ocvalidate` included, must have this version.
    pub opencore_version: String,
    pub tables: Vec<GeneratedTable>,
    /// In load order, as in [`KextPlan::ordered`].
    pub kexts: Vec<PlannedKext>,
    /// All other files: OpenCore, drivers, tools, pictures, guide, [`KextPlan::generated`], and the
    /// table of [`AcpiPlan::waiting`], which is switched off.
    pub files: Vec<FilePlacement>,
    /// Downloads that are used but not copied to the stick, such as the AMD kernel
    /// patches that `config` was written from.
    pub other_components: BTreeSet<ComponentId>,
    /// The finished `config.plist`.
    pub config: Private<Vec<u8>>,
}

impl BuildPlan {
    pub const CONFIG_PATH: &'static str = "EFI/OC/config.plist";
    pub const ACPI_FOLDER: &'static str = "EFI/OC/ACPI";
    pub const KEXT_FOLDER: &'static str = "EFI/OC/Kexts";

    /// What is not offered yet needs the yes of the person, because somebody has to make
    /// the first test. A no from the support list stays a no.
    pub const fn may_be_built(&self) -> bool {
        match self.offer {
            Offer::Offered => true,
            Offer::NotYet { .. } => self.untested_accepted,
            Offer::Never { .. } => false,
        }
    }

    /// Every file and folder of the stick except `config.plist`. A nested plug-in
    /// has no entry, because it arrives inside its parent. Fails if a path gets too long.
    pub fn placements(&self) -> Result<Vec<FilePlacement>, ParseError> {
        let tables = self.tables.iter().map(|table| {
            Ok(FilePlacement {
                path: table.file_name.under(Self::ACPI_FOLDER)?,
                kind: FileKind::Acpi,
                source: FileSource::Generated(table.bytes.clone()),
            })
        });
        let kexts = self.kexts.iter().filter(|kext| !kext.is_plugin()).filter_map(|kext| {
            let source = FileSource::Component { id: kext.component.clone()?, output: kext.bundle_path.clone() };
            let path = kext.bundle_path.under(Self::KEXT_FOLDER);
            Some(path.map(|path| FilePlacement { path, kind: FileKind::Kext, source }))
        });
        tables.chain(kexts).chain(self.files.iter().cloned().map(Ok)).collect()
    }

    /// Every download that the build needs.
    pub fn components(&self) -> BTreeSet<ComponentId> {
        let files = self.files.iter().filter_map(|file| match &file.source {
            FileSource::Component { id, .. } => Some(id),
            FileSource::Generated(_) => None,
        });
        let kexts = self.kexts.iter().filter_map(|kext| kext.component.as_ref());
        kexts.chain(files).chain(&self.other_components).cloned().collect()
    }

    /// Paths that are used twice, ignoring case, or that lie inside another entry.
    /// `config.plist` is included. A plan with such paths must be refused.
    pub fn clashing_paths(&self) -> Result<Vec<RelPath>, ParseError> {
        let mut paths = vec![Self::CONFIG_PATH.parse::<RelPath>()?];
        paths.extend(self.placements()?.into_iter().map(|file| file.path));
        let mut uses: BTreeMap<String, usize> = BTreeMap::new();
        for path in &paths {
            let count = uses.entry(path.without_case()).or_default();
            *count = count.saturating_add(1);
        }
        paths.retain(|path| {
            let own = path.without_case();
            let mut parents = own.match_indices('/').filter_map(|(end, _)| own.get(..end));
            uses.get(&own).is_some_and(|count| *count > 1) || parents.any(|parent| uses.contains_key(parent))
        });
        Ok(paths)
    }
}

/// All files of a finished folder, sorted by path. For checking a copy, and for the
/// tree hash of an unpacked download.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ManifestFile")]
pub struct TreeManifest {
    entries: Vec<TreeEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeEntry {
    pub path: RelPath,
    pub size: u64,
    pub sha256: Sha256Hash,
}

/// Two files with the same path, or with paths that differ only in case.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the path is used twice: {0}")]
pub struct DuplicatePath(pub RelPath);

impl TreeManifest {
    pub fn new(mut entries: Vec<TreeEntry>) -> Result<Self, DuplicatePath> {
        let mut seen = BTreeSet::new();
        if let Some(twice) = entries.iter().find(|entry| !seen.insert(entry.path.without_case())) {
            return Err(DuplicatePath(twice.path.clone()));
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(TreeManifest { entries })
    }

    pub fn entries(&self) -> &[TreeEntry] {
        &self.entries
    }

    pub fn get(&self, path: &RelPath) -> Option<&TreeEntry> {
        self.entries.binary_search_by(|entry| entry.path.cmp(path)).ok().and_then(|at| self.entries.get(at))
    }

    /// The text whose SHA-256 is the tree hash (07, rule C6): for each file the
    /// path, a zero byte, the size, a zero byte, the hash and a new line.
    pub fn hash_input(&self) -> String {
        self.entries.iter().map(|e| format!("{}\0{}\0{}\n", e.path, e.size, e.sha256)).collect()
    }
}

#[derive(Deserialize)]
struct ManifestFile {
    entries: Vec<TreeEntry>,
}

impl TryFrom<ManifestFile> for TreeManifest {
    type Error = DuplicatePath;

    fn try_from(file: ManifestFile) -> Result<Self, DuplicatePath> {
        TreeManifest::new(file.entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DarwinVersion, MacRelease, SupportMatrix};

    fn path(text: &str) -> RelPath {
        text.parse().unwrap()
    }

    fn round_trip<T>(value: &T)
    where
        T: Serialize + for<'de> Deserialize<'de> + PartialEq + fmt::Debug,
    {
        let json = serde_json::to_string(value).unwrap();
        assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
    }

    fn table() -> GeneratedTable {
        GeneratedTable { file_name: path("SSDT-EC.aml"), comment: "SSDT-EC".into(), bytes: vec![7; 40].into() }
    }

    fn acpi() -> AcpiPlan {
        AcpiPlan {
            tables: vec![table()],
            deletes: vec![AcpiDelete {
                comment: "old power table".into(),
                table: TableFilter { signature: *b"SSDT", oem_table_id: *b"CpuPm\0\0\0", length: 0 },
                all: true,
            }],
            patches: vec![AcpiPatch {
                comment: "_OSI to XOSI".into(),
                base: Some("\\_SB.PCI0".parse().unwrap()),
                find: (*b"_OSI").into(),
                replace: (*b"XOSI").into(),
                ..AcpiPatch::default()
            }],
            quirks: AcpiQuirks::default(),
            hints: AcpiHints {
                ec_has_wide_fields: Tri::Yes,
                switched_off: [DeviceKey::imported(3)].into(),
                paths: [(DeviceKey::imported(1), "\\_SB.PCI0.GFX0".parse().unwrap())].into(),
                ..AcpiHints::default()
            },
            results: vec![AcpiResult {
                rule: RuleId::from_static("06.R5.1"),
                outcome: AcpiOutcome::Generated,
                reason: MessageKey::from_static("acpi.ecMissing"),
                evidence: Evidence::Verified,
                notice: Some(Message::info("acpi.example")),
            }],
            waiting: Some(WaitingRepair { table: table(), patches: vec![AcpiPatch { find: (*b"GPRW").into(), ..AcpiPatch::default() }] }),
        }
    }

    fn kext(id: &'static str, bundle: &str, component: Option<&'static str>) -> PlannedKext {
        PlannedKext {
            id: KextId::from_static(id),
            component: component.map(ComponentId::from_static),
            bundle_path: path(bundle),
            executable_path: Some(path("Contents/MacOS/Example")),
            plist_path: path("Contents/Info.plist"),
            identifier: Some("org.example.kext".into()),
            kernel: KernelRange { min: Some(DarwinVersion::new(20, 0, 0)), max: None },
            tier: KextTier::Boot,
            rule: RuleId::from_static("04.SYS-1"),
            reason: MessageKey::from_static("kexts.always"),
            evidence: Evidence::Verified,
            device: Some(DeviceKey::imported(1)),
        }
    }

    fn kexts() -> KextPlan {
        let settings = [
            ConfigSetting::KernelQuirk(KernelQuirk::DisableLinkeditJettison),
            ConfigSetting::BootArgument("-example".into()),
            ConfigSetting::Nvram { guid: "00000000-0000".into(), name: "example".into(), value: [0].into() },
            ConfigSetting::DeviceProperty {
                device: DeviceKey::imported(1),
                name: "IOName".into(),
                value: PropertyValue::Text("pci14e4,43a0".into()),
            },
            ConfigSetting::BlockKext {
                identifier: "com.apple.example".into(),
                kernel: KernelRange::ALL,
                strategy: BlockStrategy::Exclude,
            },
        ];
        let request = |setting| ConfigRequest {
            kext: KextId::from_static("Example"),
            setting,
            rule: RuleId::from_static("04.3.12"),
            evidence: Evidence::Verified,
        };
        KextPlan {
            ordered: vec![
                kext("Lilu", "Lilu.kext", Some("lilu")),
                kext("Parent", "Parent.kext", Some("parent")),
                kext("Parent", "Parent.kext/Contents/PlugIns/Child.kext", Some("parent")),
                kext("UTBMap", "UTBMap.kext", None),
            ],
            generated: vec![FilePlacement {
                path: path("EFI/OC/Kexts/UTBMap.kext/Contents/Info.plist"),
                kind: FileKind::Kext,
                source: FileSource::Generated((*b"<plist/>").into()),
            }],
            audio: Some(AudioPlan {
                driver: KextId::from_static("AppleALC"),
                codec: PciId::new(0x10ec, 0x0897),
                controller: Some(DeviceKey::imported(2)),
                layout: 0,
                alternatives: vec![11, 66],
                source: ChoiceSource::Automatic,
                evidence: Evidence::Uncertain,
            }),
            requests: settings.map(request).into(),
            notices: vec![Message::info("kexts.audioTry")],
            offers: vec![KextId::from_static("SimpleHDA")],
        }
    }

    const SECRET: &str = "MADEUPSERIAL";

    fn build() -> BuildPlan {
        let mut files = kexts().generated;
        files.push(FilePlacement {
            path: path("EFI/OC/OpenCore.efi"),
            kind: FileKind::Boot,
            source: FileSource::Component { id: ComponentId::from_static("opencore"), output: path("OpenCore.efi") },
        });
        BuildPlan {
            profile: BuildProfile::Install,
            target: MacTarget::whole(MacRelease::Sequoia, DarwinVersion::new(24, 6, 0)),
            offer: Offer::NotYet { reason: SupportMatrix::NOT_LISTED },
            untested_accepted: false,
            opencore_version: "1.0.8".into(),
            tables: vec![table()],
            kexts: kexts().ordered,
            files,
            other_components: [ComponentId::from_static("amd-patches")].into(),
            config: Private::new(SECRET.into()),
        }
    }

    #[test]
    fn plans_survive_a_round_trip() {
        round_trip(&acpi());
        round_trip(&AcpiPlan::default());
        round_trip(&kexts());
        round_trip(&KextPlan::default());
        round_trip(&build().placements().unwrap());
        for profile in [BuildProfile::Install, BuildProfile::Daily] {
            round_trip(&profile);
        }
        for value in [PropertyValue::Data([1, 2].into()), PropertyValue::Text("01".into()), PropertyValue::Bool(true)] {
            round_trip(&value);
        }
    }

    #[test]
    fn debug_text_hides_the_serial_numbers() {
        let plan = build();
        for text in [format!("{plan:?}"), format!("{plan:#?}"), format!("{:?}", Private::new(SECRET))] {
            assert!(text.contains("[hidden]"), "{text}");
            assert!(!text.contains(SECRET), "{text}");
            // The first bytes as numbers, in case the bytes are printed one by one.
            assert!(!text.contains("77, 65") && !text.contains("4D4144"), "{text}");
        }
        assert_eq!(plan.config.expose(), SECRET.as_bytes());
    }

    #[test]
    fn a_yes_opens_only_what_is_not_offered_yet() {
        let reason = SupportMatrix::NOT_LISTED;
        for (offer, without, with) in [
            (Offer::Offered, true, true),
            (Offer::NotYet { reason: reason.clone() }, false, true),
            (Offer::Never { reason }, false, false),
        ] {
            for (untested_accepted, expected) in [(false, without), (true, with)] {
                let plan = BuildPlan { offer: offer.clone(), untested_accepted, ..build() };
                assert_eq!(plan.may_be_built(), expected, "{offer:?} {untested_accepted}");
            }
        }
    }

    #[test]
    fn a_blocked_rule_blocks_the_plan() {
        let mut plan = acpi();
        assert!(!plan.is_blocked());
        plan.results[0].outcome = AcpiOutcome::Blocked;
        assert!(plan.is_blocked());
    }

    #[test]
    fn placements_leave_out_plugins_and_our_own_kexts() {
        let paths: Vec<_> = build().placements().unwrap().into_iter().map(|file| file.path.to_string()).collect();
        assert_eq!(
            paths,
            [
                "EFI/OC/ACPI/SSDT-EC.aml",
                "EFI/OC/Kexts/Lilu.kext",
                "EFI/OC/Kexts/Parent.kext",
                "EFI/OC/Kexts/UTBMap.kext/Contents/Info.plist",
                "EFI/OC/OpenCore.efi",
            ]
        );
        let components: Vec<_> = build().components().iter().map(ToString::to_string).collect();
        assert_eq!(components, ["amd-patches", "lilu", "opencore", "parent"]);
        assert!(kexts().has(&KextId::from_static("Lilu")) && !kexts().has(&KextId::from_static("Other")));
    }

    #[test]
    fn clashing_paths_are_found() {
        assert_eq!(build().clashing_paths().unwrap(), []);
        for bad in ["EFI/OC/Config.plist", "efi/oc/opencore.EFI", "EFI/OC/Kexts/Lilu.kext/Contents/Info.plist"] {
            let mut plan = build();
            plan.files.push(FilePlacement {
                path: path(bad),
                kind: FileKind::Resource,
                source: FileSource::Generated(Bytes::default()),
            });
            assert!(plan.clashing_paths().unwrap().contains(&path(bad)), "{bad}");
        }
    }

    #[test]
    fn paths_stay_inside_their_folder() {
        for good in ["EFI/OC/config.plist", ".contentDetails", "START HERE.html", "Lilu.kext", "Console/a", "COM10"] {
            round_trip(&path(good));
        }
        let bad = [
            "", "/", "/EFI", "EFI/", "EFI//OC", ".", "..", "EFI/../x", "C:/x", "a\\b", "a:b", "a.", "a ", " a", "nul",
            "x/CON.txt", "com1", "con .txt", "a\nb", "a\0b", "é", "a*", "a?",
        ];
        for text in bad {
            assert!(text.parse::<RelPath>().is_err(), "{text:?}");
        }
        assert!("x".repeat(241).parse::<RelPath>().is_err());
        assert!(path(&"x".repeat(240)).under("EFI").is_err());
    }

    #[test]
    fn bytes_and_hashes_are_hex_text() {
        assert_eq!(serde_json::to_string(&Bytes::from(*b"_OSI")).unwrap(), r#""5F4F5349""#);
        assert_eq!("00ffAB".parse(), Ok(Bytes::from([0, 255, 171])));
        assert_eq!("".parse(), Ok(Bytes::default()));
        for bad in ["0", "0g", "+1", "0x00", "00 ff", "é"] {
            assert!(bad.parse::<Bytes>().is_err(), "{bad}");
        }
        assert_eq!(format!("{:?}", Bytes(vec![0; 9000])), "Bytes(9000 bytes)");
        let hash = Sha256Hash([0xab; 32]);
        assert_eq!(hash.to_string(), "ab".repeat(32));
        round_trip(&hash);
        assert!("ab".repeat(31).parse::<Sha256Hash>().is_err());
        assert!("ab".repeat(33).parse::<Sha256Hash>().is_err());
    }

    #[test]
    fn a_manifest_is_sorted_and_has_no_doubles() {
        let entry = |text: &str, size| TreeEntry { path: path(text), size, sha256: Sha256Hash([0x11; 32]) };
        let manifest = TreeManifest::new(vec![entry("b", 2), entry("a/c", 1), entry("B2", 3)]).unwrap();
        let order: Vec<_> = manifest.entries().iter().map(|e| e.path.as_str()).collect();
        assert_eq!(order, ["B2", "a/c", "b"]);
        assert_eq!(manifest.get(&path("b")).map(|e| e.size), Some(2));
        assert_eq!(manifest.get(&path("c")), None);
        assert!(manifest.hash_input().starts_with(&format!("B2\x003\x00{}\na/c\x001\x00", "11".repeat(32))));
        round_trip(&manifest);

        let twice = vec![entry("a", 1), entry("A", 1)];
        assert_eq!(TreeManifest::new(twice.clone()), Err(DuplicatePath(path("A"))));
        // A file on disk can't bring doubles in either.
        let json = format!(r#"{{"entries":{}}}"#, serde_json::to_string(&twice).unwrap());
        assert!(serde_json::from_str::<TreeManifest>(&json).is_err());
    }
}
