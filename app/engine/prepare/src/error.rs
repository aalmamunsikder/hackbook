//! What can stop the way to a finished folder. An error of another crate stays as it is
//! inside ours, so "Details" can always show the cause.

use std::error::Error;
use std::io;

use hackbook_build::BuildError;
use hackbook_compat::ResolveError;
use hackbook_config::amd::AmdPatchError;
use hackbook_config::ConfigError;
use hackbook_fetch::{FetchError, FetchFailure};
use hackbook_kexts::KextError;
use hackbook_smbios::SmbiosError;
use hackbook_types::{
    AcpiOutcome, AcpiPlan, AcpiResult, ActionKey, DataState, DeviceKey, HardwareProfile, MacModelId, MacRelease,
    Message, Need, Offer, RelPath, Severity, UserError,
};

use crate::run::Step;
use crate::tables::TablesError;

/// Why there is no file for something that the plan needs.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MissingCause {
    #[error("no download in the catalogue has it")]
    NotInCatalogue,
    #[error("several downloads in the catalogue have it: {0}")]
    Ambiguous(String),
    #[error("the app did not bring it")]
    NotGiven,
    /// Planning does not use the network. See [`crate::fetch_for_plan`].
    #[error("it was not downloaded yet")]
    NotDownloaded,
    #[error("config.plist names it, but nothing in the plan puts it there")]
    NotPlanned,
    #[error("it was not in the unpacked download")]
    NotUnpacked,
    #[error("it could not be read after unpacking: {0}")]
    NotReadable(#[from] hackbook_build::PartError),
}

/// Something that must not happen. The app shows it as our mistake.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InternalCause {
    #[error("a path that we put together is not valid: {0}")]
    Path(#[from] hackbook_types::ParseError),
    #[error("two files have the same place: {0}")]
    SamePlace(RelPath),
    #[error("the ACPI rules stopped without a reason")]
    AcpiWithoutReason,
    #[error("the resolved plan contradicts itself")]
    PlanContradiction,
    #[error("the catalogue entry of {0} has a device list that can't be read")]
    DeviceList(RelPath),
    #[error("the built-in list of AMD patches is damaged: {0}")]
    AmdIndex(AmdPatchError),
}

/// No variant holds a serial number, a network name or a path of this computer.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PrepareError {
    #[error("the choices do not give a plan")]
    Choices {
        #[source]
        cause: ResolveError,
        message: Message,
    },
    #[error("no Mac model was chosen")]
    MacModel(#[source] SmbiosError),
    /// The serial numbers were made for another model. Make new ones.
    #[error("the identity is for {identity}, but the plan is for {chosen}")]
    OtherIdentity { chosen: MacModelId, identity: MacModelId },
    #[error("there are no ACPI tables to plan with")]
    PcTables(#[source] TablesError),
    /// Only the results that blocked the plan.
    #[error("the ACPI plan is blocked by {}", rules(.0))]
    Acpi(Vec<AcpiResult>),
    #[error("the kexts could not be planned")]
    Kexts(#[source] KextError),
    /// The kext plan says that nothing may be built from it.
    #[error("the kext plan must not be built: {}", keys(.0))]
    KextsBlocked(Vec<Message>),
    #[error("there are no settings for this plan")]
    Config {
        #[source]
        cause: Box<ConfigError>,
        message: Message,
    },
    #[error("{path} is missing")]
    MissingFile {
        path: RelPath,
        #[source]
        cause: MissingCause,
    },
    /// The plan is there to look at, but not to build. With `Offer::NotYet` the yes of the
    /// person is missing: see [`crate::PlanInput::untested_accepted`].
    #[error("{release} is not offered for this PC")]
    NotOffered { release: MacRelease, offer: Offer },
    /// The downloads would come from another catalogue than the plan. Plan again.
    #[error("the plan was made with another catalogue")]
    OtherCatalogue,
    #[error("a download failed")]
    Download(#[source] FetchFailure),
    /// The temporary folder for unpacking.
    #[error("the temporary folder can't be used: {0}")]
    TemporaryFolder(io::ErrorKind),
    #[error("the folder was not built")]
    Build(#[source] BuildError),
    #[error("a mistake in this program, in the step {}", .step.name())]
    Internal {
        step: Step,
        #[source]
        cause: InternalCause,
    },
    #[error("cancelled")]
    Cancelled,
}

fn rules(results: &[AcpiResult]) -> String {
    results.iter().map(|result| result.rule.as_str()).collect::<Vec<_>>().join(", ")
}

fn keys(messages: &[Message]) -> String {
    messages.iter().map(|message| message.key.as_str()).collect::<Vec<_>>().join(", ")
}

impl From<FetchFailure> for PrepareError {
    fn from(failure: FetchFailure) -> Self {
        if failure.error == FetchError::Cancelled { PrepareError::Cancelled } else { PrepareError::Download(failure) }
    }
}

impl From<BuildError> for PrepareError {
    fn from(error: BuildError) -> Self {
        if error == BuildError::Cancelled { PrepareError::Cancelled } else { PrepareError::Build(error) }
    }
}

impl From<TablesError> for PrepareError {
    fn from(error: TablesError) -> Self {
        if error == TablesError::Cancelled { PrepareError::Cancelled } else { PrepareError::PcTables(error) }
    }
}

impl PrepareError {
    /// `profile` gives the names of the devices.
    pub(crate) fn choices(cause: ResolveError, profile: &HardwareProfile) -> Self {
        PrepareError::Choices { message: cause.message(profile), cause }
    }

    pub(crate) fn config(cause: ConfigError, profile: &HardwareProfile) -> Self {
        let message = config_words(&cause, profile).0;
        PrepareError::Config { cause: Box::new(cause), message }
    }

    pub(crate) fn acpi(plan: &AcpiPlan) -> Self {
        let blocked = plan.results.iter().filter(|result| result.outcome == AcpiOutcome::Blocked);
        PrepareError::Acpi(blocked.cloned().collect())
    }

    pub(crate) fn internal(step: Step, cause: impl Into<InternalCause>) -> Self {
        PrepareError::Internal { step, cause: cause.into() }
    }

    /// For "Details" and for support. Errors of a download or a build keep the code of
    /// their own crate.
    pub fn code(&self) -> &'static str {
        match self {
            PrepareError::Choices { .. } => "PR-CHOICES",
            PrepareError::MacModel(_) => "PR-MODEL",
            PrepareError::OtherIdentity { .. } => "PR-IDENTITY",
            PrepareError::PcTables(_) => "PR-TABLES",
            PrepareError::Acpi(_) => "PR-ACPI",
            PrepareError::Kexts(_) | PrepareError::KextsBlocked(_) => "PR-KEXTS",
            PrepareError::Config { .. } => "PR-CONFIG",
            PrepareError::MissingFile { .. } => "PR-FILE",
            PrepareError::NotOffered { .. } => "PR-OFFER",
            PrepareError::OtherCatalogue => "PR-CATALOGUE",
            PrepareError::Download(failure) => failure.error.code(),
            PrepareError::TemporaryFolder(_) => "PR-FOLDER",
            PrepareError::Build(error) => error.code(),
            PrepareError::Internal { .. } => "PR-INTERNAL",
            PrepareError::Cancelled => "PR-CANCELLED",
        }
    }

    /// The one text and the one next step for the user. Nothing here ever changes the PC, a
    /// stick or an earlier build.
    pub fn user_error(&self) -> UserError {
        let (message, action) = match self {
            // These two bring their own.
            PrepareError::Download(failure) => return failure.user_error(),
            PrepareError::Build(error) => return error.for_user(),
            PrepareError::Choices { cause, message } => {
                let ours = matches!(cause, ResolveError::Internal(_));
                (message.clone(), if ours { "saveReport" } else { "goBack" })
            }
            PrepareError::MacModel(cause) => (cause.message(), model_action(cause)),
            PrepareError::OtherIdentity { chosen, .. } => {
                (Message::blocker("prepare.otherIdentity").with("model", chosen), "goBack")
            }
            PrepareError::PcTables(cause) => tables_words(*cause),
            PrepareError::Acpi(results) => match results.iter().find_map(|result| result.notice.as_ref()) {
                Some(notice) => (notice.clone(), acpi_action(notice)),
                None => (Message::blocker("prepare.ourMistake"), "saveReport"),
            },
            PrepareError::Kexts(cause) => (cause.message(), kext_action(cause)),
            PrepareError::KextsBlocked(messages) => match messages.first() {
                Some(message) => (message.clone(), "goBack"),
                None => (Message::blocker("prepare.ourMistake"), "saveReport"),
            },
            PrepareError::Config { cause, message } => (message.clone(), config_action(cause)),
            PrepareError::MissingFile { path, cause } => {
                let name = path.as_str().rsplit('/').next().unwrap_or_default();
                let action = match cause {
                    MissingCause::NotInCatalogue => "checkForUpdates",
                    MissingCause::NotDownloaded | MissingCause::NotUnpacked | MissingCause::NotReadable(_) => "tryAgain",
                    MissingCause::Ambiguous(_) | MissingCause::NotGiven | MissingCause::NotPlanned => "saveReport",
                };
                // The driver for the format of Apple's installer has a name that says nothing.
                let hfs = *cause == MissingCause::NotInCatalogue && name.starts_with("HfsPlus");
                let key = if hfs { "prepare.installerDriver" } else { "prepare.fileMissing" };
                (Message::blocker(key).with("file", name), action)
            }
            PrepareError::NotOffered { release, offer } => {
                let message = match offer {
                    Offer::Never { reason } => {
                        // The support matrix knows why. Its words are in `hackbook-compat`.
                        let why = Message::new(Severity::Blocker, reason.clone());
                        let known = hackbook_compat::texts::fill(&why).is_some();
                        if known { why } else { Message::blocker("prepare.neverOffered") }
                    }
                    _ => Message::blocker("prepare.notOffered"),
                };
                (message.with("release", release), "goBack")
            }
            PrepareError::OtherCatalogue => (Message::blocker("prepare.otherCatalogue"), "tryAgain"),
            PrepareError::TemporaryFolder(kind) => {
                let full = matches!(kind, io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded);
                let key = if full { "prepare.diskFull" } else { "prepare.temporaryFolder" };
                (Message::blocker(key), "tryAgain")
            }
            PrepareError::Internal { .. } => (Message::blocker("prepare.ourMistake"), "saveReport"),
            PrepareError::Cancelled => (Message::info("prepare.cancelled"), "tryAgain"),
        };
        // The place of a mistake in the PC's tables, so that a picture of the message is enough to find it.
        let place = message.args.get("place").filter(|place| !place.is_empty());
        UserError {
            code: place.map_or_else(|| self.code().to_owned(), |place| format!("{}, {place}", self.code())),
            message,
            data_state: DataState::NothingChanged,
            action: ActionKey::from_static(action),
        }
    }

    /// The error and all its causes, for "Details". English, for support.
    pub fn details(&self) -> Vec<String> {
        let mut lines = vec![self.to_string()];
        let mut next = self.source();
        while let Some(error) = next {
            let line = error.to_string();
            // Some errors only pass on the text of their cause.
            if lines.last() != Some(&line) {
                lines.push(line);
            }
            next = error.source();
        }
        lines
    }
}

fn tables_words(error: TablesError) -> (Message, &'static str) {
    if let TablesError::BadFile(Some(name)) = error {
        return (Message::blocker("prepare.tableFileNamed").with("file", name), "chooseFolder");
    }
    let (key, action) = match error {
        TablesError::NotRead => ("prepare.tablesNotRead", "scanAgain"),
        TablesError::NeedsRights => ("prepare.tablesNeedRights", "tryAgain"),
        TablesError::NoFolder | TablesError::Empty => ("prepare.tablesNotInFolder", "chooseFolder"),
        TablesError::TooLarge => ("prepare.tablesTooLarge", "chooseFolder"),
        TablesError::BadFile(_) => ("prepare.tableFile", "chooseFolder"),
        TablesError::Disk(_) => ("prepare.tablesNotReadable", "tryAgain"),
        // `From` has made it into our own `Cancelled`.
        TablesError::Cancelled => ("prepare.cancelled", "tryAgain"),
    };
    (Message::blocker(key), action)
}

fn model_action(error: &SmbiosError) -> &'static str {
    match error {
        SmbiosError::MissingFact { .. } | SmbiosError::PlanMismatch | SmbiosError::NoUsableGpu => "scanAgain",
        SmbiosError::ModelDataMissing { .. } | SmbiosError::ReleaseDataMissing { .. } => "saveReport",
        // No Mac fits this choice. Another macOS or another model may.
        _ => "goBack",
    }
}

fn acpi_action(notice: &Message) -> &'static str {
    match notice.key.as_str() {
        "acpi.tablesNotRead" | "acpi.tablesDamaged" | "acpi.alreadyPatched" => "scanAgain",
        "acpi.otherComputer" => "chooseFolder",
        "acpi.confirmDirectStart" => "goBack",
        _ => "saveReport",
    }
}

fn kext_action(error: &KextError) -> &'static str {
    match error {
        KextError::NotInCatalogue(_) | KextError::NotYet { .. } => "checkForUpdates",
        KextError::NotForRelease { .. } | KextError::ChoiceConflict { .. } | KextError::DependencyMissing { .. } => {
            "goBack"
        }
        KextError::Table(_) | KextError::Broken { .. } | KextError::OrderCycle(_) | KextError::Invalid { .. } => {
            "saveReport"
        }
    }
}

fn config_action(error: &ConfigError) -> &'static str {
    config_key(error).1
}

fn config_words(error: &ConfigError, profile: &HardwareProfile) -> (Message, &'static str) {
    let (key, action) = config_key(error);
    let message = Message::blocker(key);
    let message = match error {
        ConfigError::MissingFact { fact } => message.with("fact", fact),
        ConfigError::KextCannotLoad { kext } => message.with("name", kext),
        ConfigError::NoGraphicsRule { device }
        | ConfigError::NoGraphicsIdentity { device }
        | ConfigError::CannotSwitchOff { device }
        | ConfigError::NoDevicePath { device } => message.with("device", device_name(profile, device)),
        _ => message,
    };
    (message, action)
}

fn config_key(error: &ConfigError) -> (&'static str, &'static str) {
    match error {
        ConfigError::LegacyFirmware => ("prepare.oldBiosMode", "goBack"),
        ConfigError::UnknownProcessor => ("prepare.processorNotKnown", "saveReport"),
        ConfigError::UnknownChipset => ("prepare.chipsetNotKnown", "saveReport"),
        ConfigError::MissingFact { .. } => ("prepare.factMissing", "scanAgain"),
        ConfigError::NoGraphicsRule { .. } | ConfigError::NoGraphicsIdentity { .. } => {
            ("prepare.noGraphicsSettings", "goBack")
        }
        ConfigError::CannotSwitchOff { .. } | ConfigError::NoDevicePath { .. } => {
            ("prepare.deviceNotReached", "scanAgain")
        }
        ConfigError::KextCannotLoad { .. } => ("prepare.driverCannotLoad", "goBack"),
        // Some needs say something about the PC, and another macOS can help. The others are
        // carried out by our own rules, so there it is our mistake.
        ConfigError::NeedNotMet { need } => match need {
            Need::GraphicsDriver(_) | Need::RootPatcher | Need::KabyLakeIdentity | Need::GpuIdentity => ("prepare.graphicsNotReady", "goBack"),
            Need::CryptexFixup | Need::NvmeFix | Need::SkHynixDrive => ("prepare.driverNotThere", "goBack"),
            Need::AmdKernelPatches | Need::ClockPatches | Need::NetworkPatches | Need::CometLakeCpuIdentity => ("prepare.ourMistake", "saveReport"),
        },
        ConfigError::AmdPatches(AmdPatchError::NoPatchForKernel { .. }) => ("prepare.amdPatchesNotForThis", "goBack"),
        ConfigError::AmdPatchesMissing | ConfigError::AmdPatches(_) => ("prepare.amdPatches", "checkForUpdates"),
        ConfigError::NetworkPatches(_) => ("prepare.networkPatches", "checkForUpdates"),
        ConfigError::Identity { .. } => ("prepare.identityNotUsable", "goBack"),
        ConfigError::VariantDoesNotFit { .. } => ("prepare.variantDoesNotFit", "goBack"),
        ConfigError::OpenCoreVersion => ("prepare.openCoreVersion", "updateApp"),
        ConfigError::PlanMismatch { .. }
        | ConfigError::AcpiBlocked
        | ConfigError::NoRole { .. }
        | ConfigError::Conflict { .. }
        | ConfigError::ForbiddenArgument { .. }
        | ConfigError::TooManyArguments { .. }
        | ConfigError::BadRequest { .. }
        | ConfigError::ChecksFailed(_)
        | ConfigError::Tables { .. }
        | ConfigError::NotWritable => ("prepare.ourMistake", "saveReport"),
    }
}

/// The name for people, or "a device" if the scan has none.
pub(crate) fn device_name(profile: &HardwareProfile, key: &DeviceKey) -> String {
    let gpu = profile.gpus.iter().find(|gpu| gpu.key == *key).map(|gpu| gpu.name.as_str());
    let network = profile.network.iter().find(|device| device.key == *key).map(|device| device.name.as_str());
    let drive = profile.drive(key).map(|drive| drive.model.as_str());
    let audio = profile.audio.iter().find(|device| device.key == *key || device.controller.as_ref() == Some(key));
    let audio = audio.map(|device| device.name.as_str());
    let name = gpu.or(network).or(drive).or(audio).map(str::trim).filter(|name| !name.is_empty());
    name.unwrap_or("a device").to_owned()
}
