//! Goes through the real steps before anybody chooses a macOS, so that nobody picks one that
//! Hackbook can't build today. It has no rules of its own. The tables of the PC are not read
//! yet, so a problem that only they can show is not found here.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;

use hackbook_acpi::refused_without_tables;
use hackbook_compat::ResolveError;
use hackbook_config::amd::{AmdPatchError, AmdPatches};
use hackbook_config::aquantia::{NetworkPatchError, NetworkPatches};
use hackbook_config::ConfigError;
use hackbook_data::HardwareData;
use hackbook_fetch::{Cancel, Catalogue, FetchError, FetchFailure};
use hackbook_smbios::identity::{MacIdentity, RANDOM_LEN};
use hackbook_types::{
    AcpiHints, AcpiPlan, BootMode, BuildProfile, Carrier, Choices, CompatReport, ComponentId, DeviceKey, Fact, HardwareProfile, MacModelId,
    MacRelease, Message, Offer, ReleaseStatus,
};

use crate::catalogue::{amd_patches, network_patches, CheckedFiles};
use crate::error::{InternalCause, PrepareError};
use crate::plan::{complete, index_of_patches, select, Extras, Papers, PlanInput, Selected, Selection};
use crate::run::{Run, Step};
use crate::tables::NoTables;

/// For each macOS that `report` calls possible and that can't be built today: why. A macOS
/// that is not in the answer can be built, unless the tables of the PC say something else.
///
/// Uses no files and no network. `report` belongs to the same profile and data, as for
/// [`select`].
pub fn rehearse(
    profile: &HardwareProfile,
    report: &CompatReport,
    data: &HardwareData,
    catalogue: &Catalogue,
) -> BTreeMap<MacRelease, Message> {
    rehearse_with(profile, report, data, catalogue, &Extras::default())
}

pub(crate) fn rehearse_with(
    profile: &HardwareProfile,
    report: &CompatReport,
    data: &HardwareData,
    catalogue: &Catalogue,
    extras: &Extras,
) -> BTreeMap<MacRelease, Message> {
    // The old way of starting is the only problem that the person can solve. So it counts only
    // if nothing else is in the way: nobody should change this setting for nothing.
    let old_start = profile.firmware.boot_mode.or_unknown() == BootMode::Legacy;
    let mut modern = profile.clone();
    if old_start {
        modern.firmware.boot_mode = Fact::measured(BootMode::Uefi, "rehearsal");
    }
    let releases = report.releases.iter().filter(|verdict| verdict.status != ReleaseStatus::NotPossible);
    let answers = releases.filter_map(|verdict| {
        let stage = Stage { profile, modern: &modern, report, data, catalogue, extras, release: verdict.release };
        let refused = match stage.play() {
            Err(error) => Some(error),
            Ok(true) if old_start => Some(PrepareError::config(ConfigError::LegacyFirmware, profile)),
            Ok(_) => None,
        };
        Some((verdict.release, refused?.user_error().message))
    });
    answers.collect()
}

struct Stage<'a> {
    profile: &'a HardwareProfile,
    /// The same PC with the way of starting that macOS needs.
    modern: &'a HardwareProfile,
    report: &'a CompatReport,
    data: &'a HardwareData,
    catalogue: &'a Catalogue,
    extras: &'a Extras,
    release: MacRelease,
}

impl Stage<'_> {
    /// `false` if there is nothing to build yet, because the person has to answer first or no
    /// drive fits. That is not a gap in Hackbook. One drive that works is enough.
    fn play(&self) -> Result<bool, PrepareError> {
        let mut refused = None;
        for drive in &self.profile.drives {
            match self.with_drive(&drive.key) {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(error) => refused = refused.or(Some(error)),
            }
        }
        refused.map_or(Ok(false), Err)
    }

    fn with_drive(&self, drive: &DeviceKey) -> Result<bool, PrepareError> {
        let run = Run::quiet();
        let mut choices = Choices {
            release: self.release,
            pinned: None,
            install_drive: Some(drive.clone()),
            display: None,
            consents: BTreeSet::new(),
        };
        // Asks for one yes after the other.
        let selected = loop {
            let ask = Selection { profile: self.profile, report: self.report, choices: &choices, data: self.data, model: None };
            match select(&ask, &run) {
                Err(PrepareError::Choices { cause: ResolveError::ConsentRequired(consent), .. })
                    if choices.consents.insert(consent) => {}
                Err(PrepareError::Choices { cause, message }) => match cause {
                    ResolveError::Internal(_) => return Err(PrepareError::Choices { cause, message }),
                    _ => return Ok(false),
                },
                // The app asks for the shape of the PC, and then everything is checked again.
                Err(PrepareError::MacModel(cause)) if cause.message().key.as_str() == "smbios.missing.shape" => {
                    return Ok(false);
                }
                result => break result?,
            }
        };
        if let Some(result) = refused_without_tables(self.profile) {
            return Err(PrepareError::Acpi(vec![result]));
        }
        let offer = selected.resolved.offer.clone();
        self.rest(&choices, selected, &run)?;
        // The build says it last, too. A yes of the person does not help here.
        match offer {
            Offer::Never { .. } => Err(PrepareError::NotOffered { release: self.release, offer }),
            Offer::Offered | Offer::NotYet { .. } => Ok(true),
        }
    }

    fn rest(&self, choices: &Choices, selected: Selected, run: &Run) -> Result<(), PrepareError> {
        let identity = made_up_identity(&selected.mac.model)?;
        let papers = Papers { guide: Some(Vec::new()), ..Papers::default() };
        let input = PlanInput {
            selection: Selection {
                profile: self.modern,
                report: self.report,
                choices,
                data: self.data,
                model: None,
            },
            identity: &identity,
            tables: &NoTables,
            direct_start_confirmed: false,
            untested_accepted: true,
            files: &OnlyCatalogue(self.catalogue),
            extras: self.extras,
            build: BuildProfile::Install,
            papers: &papers,
        };
        // The tables of the PC are not here, so nobody can say yet that they keep a drive visible.
        let by_acpi = selected.resolved.disable.iter().filter(|request| request.carried_out_by == Carrier::Acpi);
        let hints = AcpiHints { switched_off: by_acpi.map(|request| request.device.clone()).collect(), ..AcpiHints::default() };
        complete(&input, selected, AcpiPlan { hints, ..AcpiPlan::default() }, (&|| self.patches(), &|| self.network_patches()), run).map(drop)
    }

    /// The file with the AMD patches is not here yet. The catalogue must have the very file
    /// that our list belongs to.
    fn patches(&self) -> Result<(ComponentId, AmdPatches), PrepareError> {
        let error = |error| PrepareError::config(error, self.profile);
        let id = amd_patches(self.catalogue).ok_or_else(|| error(ConfigError::AmdPatchesMissing))?;
        let index = index_of_patches(self.extras)?;
        if self.catalogue.component(id).is_none_or(|item| item.sha256 != index.sha256) {
            return Err(error(ConfigError::AmdPatches(AmdPatchError::AnotherFile)));
        }
        if index.patches.is_empty() {
            return Err(error(ConfigError::AmdPatches(AmdPatchError::RolesMissing)));
        }
        Ok((id.clone(), AmdPatches::stand_in()))
    }

    fn network_patches(&self) -> Result<(ComponentId, NetworkPatches), PrepareError> {
        let missing = || PrepareError::config(ConfigError::NetworkPatches(NetworkPatchError::Missing), self.profile);
        let id = network_patches(self.catalogue).ok_or_else(missing)?;
        Ok((id.clone(), NetworkPatches::stand_in()))
    }
}

/// Fixed and useless numbers. They end with the rehearsal, and nobody ever sees them.
fn made_up_identity(model: &MacModelId) -> Result<MacIdentity, PrepareError> {
    let mut bytes = [0; RANDOM_LEN];
    for (byte, value) in bytes.iter_mut().zip(1_u8..) {
        *byte = value;
    }
    MacIdentity::create(model, &bytes, &[]).map_err(|_| PrepareError::internal(Step::Config, InternalCause::PlanContradiction))
}

/// A rehearsal reads no files.
struct OnlyCatalogue<'a>(&'a Catalogue);

impl CheckedFiles for OnlyCatalogue<'_> {
    fn catalogue(&self) -> &Catalogue {
        self.0
    }

    fn read(&self, _: &ComponentId, _: &Cancel) -> Result<Vec<u8>, FetchFailure> {
        Err(FetchError::Storage(ErrorKind::NotFound).into())
    }
}
