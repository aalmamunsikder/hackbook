//! What the planners read from the catalogue, without any download (00, B07).

use hackbook_config::{OPENCORE, OPENCORE_WITH_LOGS};
use hackbook_fetch::{Catalogue, CatalogueProblem, CatalogueStatus, Component, FetchError, FetchFailure, Fetcher};
use hackbook_fetch::{Cancel, KextInfo, Payload};
use hackbook_kexts::{BundleMeta, KextCatalogue, PciMatch};
use hackbook_types::{ComponentId, RelPath};

use crate::error::{InternalCause, MissingCause, PrepareError};
use crate::run::Step;

const INFO_PLIST: &str = "Contents/Info.plist";
/// Parts of OpenCore. They must have its version, so they never come from anywhere else.
const OPENCORE_FILES: [&str; 7] =
    ["BOOTx64.efi", "OpenCore.efi", "OpenRuntime.efi", "OpenCanopy.efi", "OpenHfsPlus.efi", "ResetNvramEntry.efi", "OpenShell.efi"];

/// The catalogue, and files that were compared with its hashes. Planning reads one small
/// file at most: the kernel patches for AMD processors.
pub trait CheckedFiles {
    fn catalogue(&self) -> &Catalogue;

    /// The content of a download with one file. It never uses the network, so a file that
    /// is not here yet is an error: see [`crate::fetch_for_plan`].
    fn read(&self, id: &ComponentId, cancel: &Cancel) -> Result<Vec<u8>, FetchFailure>;
}

impl CheckedFiles for Fetcher<'_> {
    fn catalogue(&self) -> &Catalogue {
        self.catalogue
    }

    fn read(&self, id: &ComponentId, cancel: &Cancel) -> Result<Vec<u8>, FetchFailure> {
        Fetcher::read(self, id, cancel)
    }
}

/// The empty catalogue of a test version of the app has no downloads at all. Say that, and
/// not that one kext is missing.
pub(crate) fn check_published(catalogue: &Catalogue) -> Result<(), PrepareError> {
    match catalogue.status {
        CatalogueStatus::Published => Ok(()),
        CatalogueStatus::Template => {
            Err(PrepareError::Download(FetchError::Catalogue(CatalogueProblem::Template).into()))
        }
    }
}

/// The facts about all kexts in the form that the planner reads.
pub(crate) fn kext_catalogue(catalogue: &Catalogue) -> Result<KextCatalogue, PrepareError> {
    let plist: RelPath = INFO_PLIST.parse().map_err(|error| PrepareError::internal(Step::Kexts, InternalCause::Path(error)))?;
    let mut bundles = Vec::new();
    for component in &catalogue.components {
        for info in component.payload.kexts() {
            bundles.push(bundle(component, info, &plist)?);
        }
    }
    Ok(KextCatalogue { bundles })
}

fn bundle(component: &Component, info: &KextInfo, plist: &RelPath) -> Result<BundleMeta, PrepareError> {
    let entries = info.pci_matches.iter().flat_map(|entry| entry.split_whitespace());
    // An entry that is left out would look like "this driver does not take the device".
    let pci = entries.map(str::parse).collect::<Result<Vec<PciMatch>, _>>();
    let mut pci =
        pci.map_err(|_| PrepareError::internal(Step::Kexts, InternalCause::DeviceList(info.path.clone())))?;
    pci.sort();
    pci.dedup();
    Ok(BundleMeta {
        component: component.id.clone(),
        path: info.path.clone(),
        identifier: info.identifier.clone(),
        version: info.bundle_version.clone(),
        plist: plist.clone(),
        executable: info.executable.clone(),
        libraries: info.libraries.clone(),
        pci,
    })
}

/// The download with the kernel patches for AMD processors.
pub(crate) fn amd_patches(catalogue: &Catalogue) -> Option<&ComponentId> {
    patch_file(catalogue, "patches.plist")
}

/// The download with the kernel patches for Aquantia network chips.
pub(crate) fn network_patches(catalogue: &Catalogue) -> Option<&ComponentId> {
    patch_file(catalogue, "aquantia.plist")
}

fn patch_file<'a>(catalogue: &'a Catalogue, name: &str) -> Option<&'a ComponentId> {
    let own = |item: &&Component| matches!(&item.payload, Payload::PatchPlist { output } if output.as_str() == name);
    let mut found = catalogue.components.iter().filter(own);
    let first = found.next();
    first.filter(|_| found.next().is_none()).map(|item| &item.id)
}

pub(crate) fn has_output(catalogue: &Catalogue, output: &str) -> bool {
    holders(catalogue, output).next().is_some()
}

fn holders<'a>(catalogue: &'a Catalogue, output: &'a str) -> impl Iterator<Item = &'a Component> {
    let holds = move |item: &&Component| item.payload.outputs().iter().any(|own| own.as_str() == output);
    catalogue.components.iter().filter(holds)
}

/// Is this one of the two downloads with OpenCore itself?
pub(crate) fn is_opencore(id: &ComponentId) -> bool {
    [OPENCORE, OPENCORE_WITH_LOGS].contains(&id.as_str())
}

/// The one download that has this file. Two of them would make the choice a guess. Parts of
/// OpenCore all come from the same download: the one that writes logs, or the other.
pub(crate) fn holder(catalogue: &Catalogue, output: &str, logs: bool) -> Result<ComponentId, MissingCause> {
    if OPENCORE_FILES.contains(&output) {
        let wanted = if logs { OPENCORE_WITH_LOGS } else { OPENCORE };
        let own = holders(catalogue, output).find(|item| item.id.as_str() == wanted);
        return own.map(|item| item.id.clone()).ok_or(MissingCause::NotInCatalogue);
    }
    let found: Vec<&str> = holders(catalogue, output).map(|item| item.id.as_str()).collect();
    match holders(catalogue, output).next() {
        Some(only) if found.len() == 1 => Ok(only.id.clone()),
        Some(_) => Err(MissingCause::Ambiguous(found.join(", "))),
        None => Err(MissingCause::NotInCatalogue),
    }
}
