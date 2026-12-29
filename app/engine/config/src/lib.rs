//! Config: turns the plans into one checked OpenCore `config.plist`. Spec 05, corrected by
//! 00 (B05, B08, C01 to C08, R01 to R12).
//!
//! Everything is pure: no files, network, clock or chance, and the same input gives the same
//! bytes. The crate decides only what is left to it: `Booter`, `Kernel`, `Misc`, `NVRAM`,
//! `UEFI` and start arguments. Graphics roles come from `compat`, the Mac model and identity
//! from `smbios`, tables from `acpi`, kexts and the sound layout from `kexts`.
//!
//! The identity is private. It is only in [`ConfigOutput::plist`] and in the hidden fields of
//! [`schema::Generic`], and in no debug text, error, decision or notice.
//!
//! **Nothing here was tested on real hardware or with `ocvalidate`.**

pub mod amd;
pub mod aquantia;
pub mod check;
pub mod plist;
pub mod schema;
pub mod special;
pub mod variants;

mod devices;
mod draft;
mod graphics;
mod kernel;
mod memory;
mod needs;
mod pc;
mod start;
mod tables;

use hackbook_data::HardwareData;
use hackbook_types::{
    AcpiPlan, BootMode, BuildProfile, ConfigSetting, CpuVendor, DeviceKey, Evidence, HardwareProfile, KextId, KextPlan,
    MacModelId, Message, MessageKey, Need, Private, RelPath, ResolvedPlan, RuleId, SmbiosDecision, Tri,
};
use serde::{Deserialize, Serialize};

pub use schema::OPENCORE_VERSION;

use amd::{AmdPatchError, AmdPatches};
use aquantia::{NetworkPatchError, NetworkPatches};
use check::{CheckContext, Problem};
use draft::{property_value, Draft, Why};
use plist::Value;
use schema::{Node, OcConfig};
use tables::Tables;
use variants::{Variant, VariantId};

/// Everything that goes into a config. All parts must belong to the same PC and choices.
#[derive(Clone, Copy, Debug)]
pub struct ConfigInput<'a> {
    pub profile: &'a HardwareProfile,
    pub data: &'a HardwareData,
    pub plan: &'a ResolvedPlan,
    pub mac: &'a SmbiosDecision,
    pub identity: &'a IdentityFields,
    pub acpi: &'a AcpiPlan,
    pub kexts: &'a KextPlan,
    pub build: BuildProfile,
    /// The version of the OpenCore files that go on the stick. Must be [`OPENCORE_VERSION`].
    pub opencore_version: &'a str,
    /// Needed for every AMD processor. See [`AmdPatches::read`].
    pub amd_patches: Option<&'a AmdPatches>,
    /// For `Need::NetworkPatches`.
    pub network_patches: Option<&'a NetworkPatches>,
    pub settings: ConfigSettings,
    /// Alternatives that helped before, and the one to try now. Usually empty.
    pub variants: &'a [VariantId],
}

/// The values of `hackbook-smbios`'s `MacIdentity`, as they go into the file. The caller
/// fills it in from there. Debug text shows only the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityFields {
    pub model: MacModelId,
    pub serial: Private<String>,
    pub board_serial: Private<String>,
    pub uuid: Private<String>,
    pub rom: Private<[u8; 6]>,
}

/// Choices that do not depend on the PC. The default is the safe one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfigSettings {
    /// The user confirmed that "CFG Lock" is off in the BIOS.
    pub cfg_lock_off: Tri,
    pub menu: StartMenu,
    pub logs: StartLogs,
    pub hfs_driver: HfsDriver,
    /// The build can supply [`variants::APFS_DRIVER`], so V-08 may be offered.
    pub has_apfs_driver: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartMenu {
    /// OpenCore's built-in menu. It needs no pictures (00, B08).
    #[default]
    Text,
    /// OpenCanopy with the theme [`MENU_THEME`]. Only if the build has its pictures and the font in `Resources`.
    Pictures,
}

/// Whether OpenCore writes a file about every start to the stick. Only in an install build: some
/// firmware damages a file system while writing, and the PC's own drive also starts Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartLogs {
    /// Every step. It needs the files of [`OPENCORE_WITH_LOGS`], the others know only mistakes.
    #[default]
    On,
    Off,
}

/// The names of the two OpenCore downloads in the catalogue.
pub const OPENCORE: &str = "opencore";
pub const OPENCORE_WITH_LOGS: &str = "opencore-debug";

/// OpenCore's own shell. It starts a Linux as the PC itself does, with the program of that Linux. The driver
/// OpenLinuxBoot would need a driver for each file system, and can't read joined or encrypted drives.
pub const SHELL: &str = "OpenShell.efi";
/// What the shell does, and its name in the folder `Tools`.
pub const LINUX: (&str, &[u8]) = ("StartLinux.nsh", include_bytes!("linux.nsh"));

/// To the screen (2) and to a file (64).
pub const LOG_TO_FILE: i64 = 0x43;
/// Only to the screen.
pub const LOG_TO_SCREEN: i64 = 0x03;

/// The folder of our theme below `Resources/Image`, as OpenCore wants it.
pub const MENU_THEME: &str = hackbook_menu::NAME;
/// The pointer of the mouse (16), and the pictures of the theme (128). Not 1, which would take the
/// picture that macOS keeps on its own drive.
pub const MENU_LOOK: i64 = 144;

/// The driver that reads Apple's installer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HfsDriver {
    /// `HfsPlus.efi`, or `HfsPlusLegacy.efi` for processors without the command RDRAND. Made by Apple.
    #[default]
    Apple,
    /// `OpenHfsPlus.efi`, part of OpenCore. Slower.
    OpenHfsPlus,
}

/// A finished config that passed our checks.
#[derive(Clone, Debug)]
pub struct ConfigOutput {
    pub config: OcConfig,
    /// The bytes of `config.plist`, for [`hackbook_types::BuildPlan::config`].
    pub plist: Private<Vec<u8>>,
    /// Why each setting has its value. The identity is shown as `[hidden]`.
    pub decisions: Vec<ConfigDecision>,
    pub notices: Vec<Message>,
    /// What to try if the PC does not start, in order.
    pub variants: Vec<Variant>,
    /// Every file that the config names, below `EFI/OC`. The build must contain them.
    pub files: Vec<RelPath>,
}

/// One setting with its reason, for "Explain these settings".
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDecision {
    /// `Booter/Quirks/SetupVirtualMap`. For display only: a device path has slashes too.
    pub key_path: String,
    pub value: String,
    pub rule: RuleId,
    pub reason: MessageKey,
    pub evidence: Evidence,
}

/// Why there is no config. Never contains a serial number or another private value.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("this PC starts in the old BIOS mode")]
    LegacyFirmware,
    #[error("the processor is not recognised")]
    UnknownProcessor,
    #[error("the chipset is not recognised, and the processor does not tell enough")]
    UnknownChipset,
    #[error("the settings can't be chosen without the {fact}")]
    MissingFact { fact: &'static str },
    #[error("settings are only known for OpenCore {OPENCORE_VERSION}")]
    OpenCoreVersion,
    /// The plans contradict each other or belong to another PC.
    #[error("the plans do not fit together: {what}")]
    PlanMismatch { what: &'static str },
    #[error("the ACPI plan could not solve something essential")]
    AcpiBlocked,
    #[error("the plan does not say what {device} does")]
    NoRole { device: DeviceKey },
    #[error("there are no settings for the graphics of {device}")]
    NoGraphicsRule { device: DeviceKey },
    /// macOS accepts it only as another model, and we have no id for that.
    #[error("{device} has to pose as another model, and we don't know a fitting one")]
    NoGraphicsIdentity { device: DeviceKey },
    /// The plan asks for something that is not in the finished settings.
    #[error("the plan needs {need:?}, and nothing carries it out")]
    NeedNotMet { need: Need },
    #[error("{kext} can't load on this macOS with these settings")]
    KextCannotLoad { kext: KextId },
    #[error("{device} must be switched off, but we don't know how")]
    CannotSwitchOff { device: DeviceKey },
    #[error("the place of {device} on the PCI bus is not known")]
    NoDevicePath { device: DeviceKey },
    #[error("rule {rule} wants another value for {key_path}")]
    Conflict { key_path: String, rule: RuleId },
    #[error("rule {rule} asked for a start argument that we don't allow")]
    ForbiddenArgument { rule: RuleId },
    #[error("the start arguments need {bytes} bytes, which is too many")]
    TooManyArguments { bytes: usize },
    /// A kext asked for something that only this crate decides, or in a wrong form.
    #[error("the request of {kext} in rule {rule} can't be carried out")]
    BadRequest { kext: KextId, rule: RuleId },
    #[error("the kernel patches for AMD processors are missing")]
    AmdPatchesMissing,
    #[error(transparent)]
    AmdPatches(#[from] AmdPatchError),
    #[error(transparent)]
    NetworkPatches(#[from] NetworkPatchError),
    #[error("the Mac identity is missing or not usable: {field}")]
    Identity { field: &'static str },
    #[error("the alternative {id:?} does not fit this PC")]
    VariantDoesNotFit { id: VariantId },
    #[error("the finished settings failed {} of our checks", .0.len())]
    ChecksFailed(Vec<Problem>),
    /// A mistake in this program.
    #[error("the built-in tables are damaged: {problem}")]
    Tables { problem: String },
    #[error("the file could not be written correctly")]
    NotWritable,
}

/// Makes the config, checks it, writes it and reads it back.
pub fn generate(input: &ConfigInput) -> Result<ConfigOutput, ConfigError> {
    let tables = Tables::bundled().map_err(|problem| ConfigError::Tables { problem })?;
    precheck(input)?;
    let pc = pc::Pc::new(input.profile)?;

    let mut draft = Draft { special: special::Special::of(&input.plan.needs, input.kexts), ..Draft::default() };
    kernel::acpi(&mut draft, input.acpi);
    kernel::kexts(&mut draft, input.kexts);
    start::nvram(&mut draft, input, &pc)?;
    graphics::apply(&mut draft, input, &pc, tables)?;
    special::apply(&mut draft, input, &pc)?;
    devices::apply(&mut draft, input, &pc, tables)?;
    memory::apply(&mut draft, input, &pc, tables)?;
    kernel::processor(&mut draft, input, &pc)?;
    kernel::amd_patches(&mut draft, input, &pc, tables)?;
    kernel::clock_patches(&mut draft, input, &pc)?;
    kernel::thread_numbers(&mut draft, &pc);
    kernel::aquantia(&mut draft, input, &pc)?;
    start::misc(&mut draft, input);
    start::uefi(&mut draft, input, &pc, tables);
    start::identity(&mut draft, input);
    requests(&mut draft, input)?;
    devices::firmware_notices(&mut draft, input, &pc);
    let variants = variants::available(&draft, input, &pc, tables);
    variants::apply(&mut draft, input, &pc, tables)?;
    graphics::hdmi_sockets(&mut draft, input, &pc, tables)?;
    needs::check(&draft, input, &pc, tables)?;
    draft.finish_arguments()?;
    let emulate = ["Kernel".to_owned(), "Emulate".to_owned()];
    // Sound (its evidence is in `AudioPlan`) and the menu's time limit are guesses on every
    // PC. They stay marked in the decisions, but a warning that always shows says nothing.
    // The processor id and the window into graphics memory have their own notices.
    let left_out = |note: &draft::Note| {
        matches!(note.rule.as_str(), "05.DP-10" | "00.C08" | "05.BQ-12") || note.path.starts_with(&emulate)
    };
    let matters = |note: &draft::Note| note.evidence == Evidence::Uncertain && !left_out(note);
    if draft.notes.iter().any(matters) {
        draft.notice(Message::warning("config.lessTested"));
    }

    let cores = match pc.vendor {
        CpuVendor::Amd => u8::try_from(kernel::cores_per_package(&pc)?).ok(),
        _ => None,
    };
    let context = CheckContext {
        processor: pc.vendor,
        cores,
        small: kernel::is_small_intel(&pc),
        amd_patches: input.amd_patches,
        build: input.build,
        keep_nvram: pc.must_keep_nvram(),
        display: graphics::display_path(input),
        special: draft.special,
        release: input.plan.target.release,
    };
    let problems = check::check(&draft.config, &context);
    if problems.iter().any(Problem::is_error) {
        return Err(ConfigError::ChecksFailed(problems));
    }
    for problem in &problems {
        draft.notice(problem.message());
    }

    let plist = plist::write(&draft.config.to_value()).map_err(|_| ConfigError::NotWritable)?;
    let read = plist::read(&plist).ok().and_then(|value| OcConfig::read(&value).ok());
    if read.as_ref() != Some(&draft.config) {
        return Err(ConfigError::NotWritable);
    }
    Ok(ConfigOutput {
        decisions: draft.decisions(),
        notices: draft.notices,
        variants,
        files: check::referenced_files(&draft.config),
        plist: Private::new(plist),
        config: draft.config,
    })
}

/// Reasons to stop before anything is decided (05, 3.1).
fn precheck(input: &ConfigInput) -> Result<(), ConfigError> {
    if input.profile.firmware.boot_mode.or_unknown() == BootMode::Legacy {
        return Err(ConfigError::LegacyFirmware);
    }
    if input.opencore_version != OPENCORE_VERSION {
        return Err(ConfigError::OpenCoreVersion);
    }
    if !input.plan.is_consistent() {
        return Err(ConfigError::PlanMismatch { what: "devices to switch off" });
    }
    if input.acpi.is_blocked() {
        return Err(ConfigError::AcpiBlocked);
    }
    if input.identity.model != input.mac.model {
        return Err(ConfigError::PlanMismatch { what: "Mac model and identity" });
    }
    match check::bad_identity_fields(input.identity) {
        Some(field) => Err(ConfigError::Identity { field }),
        None => Ok(()),
    }
}

/// Variables that only this crate decides (00, 6.1).
const OWN_VARIABLES: [&str; 8] = [
    "boot-args", "csr-active-config", "revpatch", "revblock", "revcpu", "revcpuname", "prev-lang:kbd", "run-efi-updater",
];

/// Carries out every request of the kext plan, or refuses the plan.
fn requests(draft: &mut Draft, input: &ConfigInput) -> Result<(), ConfigError> {
    for request in &input.kexts.requests {
        let why = || Why::with_rule(&request.rule, "config.askedByKext", request.evidence);
        let refused = || ConfigError::BadRequest { kext: request.kext.clone(), rule: request.rule.clone() };
        if !input.kexts.has(&request.kext) {
            return Err(refused());
        }
        match &request.setting {
            ConfigSetting::KernelQuirk(quirk) => kernel::quirk(draft, *quirk, why()),
            ConfigSetting::BootArgument(argument) => draft.argument(argument, why())?,
            ConfigSetting::Nvram { guid, name, value } => {
                let plain = !name.is_empty() && !name.starts_with('#') && name.bytes().all(|b| b.is_ascii_graphic());
                if !is_guid(guid) || !plain || OWN_VARIABLES.contains(&name.as_str()) {
                    return Err(refused());
                }
                draft.nvram(guid, name, Value::Data(value.clone()), true, why())?;
            }
            ConfigSetting::DeviceProperty { device, name, value } => {
                devices::requested(draft, input, request, device, name, property_value(value))?;
            }
            ConfigSetting::KernelPatch { comment, identifier, find, replace, kernel } => {
                if find.is_empty() || find.len() != replace.len() {
                    return Err(refused());
                }
                kernel::patch(draft, comment, identifier, (find, replace), kernel, why());
            }
            ConfigSetting::BlockKext { identifier, kernel, strategy } => {
                kernel::block(draft, identifier, kernel, *strategy, why());
            }
        }
    }
    Ok(())
}

/// Upper case with hyphens, as OpenCore writes it.
fn is_guid(text: &str) -> bool {
    let hex = |b: u8| b.is_ascii_digit() || (b'A'..=b'F').contains(&b);
    text.len() == 36
        && text.bytes().enumerate().all(|(at, b)| if matches!(at, 8 | 13 | 18 | 23) { b == b'-' } else { hex(b) })
}

/// Looks for a bundle by its file name, whatever id the kext table gives it. Also finds
/// plug-ins, such as BlueToolFixup.
pub(crate) fn has_bundle(kexts: &KextPlan, name: &str) -> bool {
    kexts.ordered.iter().any(|kext| {
        let bundle = kext.bundle_path.as_str().rsplit('/').next().unwrap_or_default();
        bundle.strip_suffix(".kext") == Some(name)
    })
}

/// Printable ASCII with single spaces, at most `max` bytes. Other characters are left out.
pub(crate) fn plain_text(text: &str, max: usize) -> String {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|word| word.chars().filter(char::is_ascii_graphic).collect::<String>())
        .filter(|word| !word.is_empty())
        .collect();
    let mut text = words.join(" ");
    text.truncate(max);
    text.trim_end().to_owned()
}
