//! Turns a plan into the exact list of files, before anything is written. After
//! this step nothing about the content of the folder is open any more.

use std::collections::BTreeMap;

use hackbook_types::{
    BuildPlan, BuildProfile, Bytes, ComponentId, FileKind, FileSource, RelPath, Sha256Hash, TreeEntry,
    TreeManifest,
};
use sha2::{Digest, Sha256};

use crate::check::{Problem, ProblemKind};
use crate::error::BuildError;
use crate::parts::{Part, PartSource};

/// OpenCore's own limit for a path below `EFI/OC`, with the zero byte at the end.
pub(crate) const OC_PATH_MAX: usize = 192;
pub(crate) const OC_FOLDER: &str = "EFI/OC";
pub(crate) const BOOT_FILE: &str = "EFI/BOOT/BOOTx64.efi";
pub(crate) const OPENCORE_FILE: &str = "EFI/OC/OpenCore.efi";
/// OpenCore shows the text of this file as the name of Apple's installer (08, 4.3).
pub(crate) const ENTRY_NAME_FILE: &str = "com.apple.recovery.boot/.contentDetails";
/// OpenCore takes the picture of Apple's installer from the names in this file: the first one that the
/// start menu has. Without it the menu can't know which macOS the installer is for.
pub const ENTRY_PICTURE_FILE: &str = "com.apple.recovery.boot/.contentFlavour";
pub(crate) const GUIDE_FILE: &str = "START HERE.html";
/// A program for macOS. It copies the startup files to the drive that macOS is on.
pub const COPY_FILE: &str = "Start without the stick.command";
/// A program for macOS. It gets the graphics driver that has to be installed there.
pub const GRAPHICS_FILE: &str = "Set up the graphics.command";
/// A page for macOS: what to try there.
pub const LIST_FILE: &str = "CHECK IN MACOS.html";
/// A program for macOS. It gets Hackbook itself.
pub const APP_FILE: &str = "Open Hackbook.command";
/// Everything on the stick that is opened in macOS.
pub const FOR_MACOS: [&str; 4] = [COPY_FILE, GRAPHICS_FILE, LIST_FILE, APP_FILE];
/// FAT32 can't hold a larger file.
const FAT_FILE_MAX: u64 = u32::MAX as u64;
/// Far more than any real build. Stops a broken catalogue from filling the drive.
const BUILD_MAX: u64 = 1 << 30;
const FILES_MAX: usize = 20_000;

pub(crate) enum ItemSource {
    Part { id: ComponentId, path: RelPath },
    Generated(Bytes),
    /// Read from the plan at the moment of writing, so there is no second copy of the
    /// serial numbers.
    Config,
}

/// One file to write.
pub(crate) struct Item {
    pub path: RelPath,
    /// The name to show, for example `Lilu.kext`.
    pub shown: String,
    pub kind: Option<FileKind>,
    pub size: u64,
    pub sha256: Sha256Hash,
    pub source: ItemSource,
}

pub(crate) struct Layout {
    pub items: Vec<Item>,
    /// What the finished folder must hold, without our own two files.
    pub expected: TreeManifest,
    pub versions: BTreeMap<ComponentId, String>,
}

impl Layout {
    pub fn bytes(&self) -> u64 {
        self.items.iter().fold(0, |sum, item| sum.saturating_add(item.size))
    }
}

pub(crate) fn sha256(bytes: &[u8]) -> Sha256Hash {
    Sha256Hash(Sha256::digest(bytes).into())
}

pub(crate) fn length(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

pub(crate) fn plan_layout(plan: &BuildPlan, parts: &dyn PartSource) -> Result<Layout, BuildError> {
    if !plan.may_be_built() {
        return Err(BuildError::NotOffered);
    }
    let mut problems = plan_problems(plan)?;

    // Every download has to be there, also the ones that are not copied: without the
    // AMD patches the config can't be right (07, B3).
    let mut found: BTreeMap<ComponentId, Part> = BTreeMap::new();
    for id in plan.components() {
        let part = parts.part(&id).ok_or_else(|| BuildError::MissingPart(id.clone()))?;
        found.insert(id, part);
    }

    let mut items = Vec::new();
    for placement in plan.placements().map_err(|_| too_long())? {
        let shown = placement.path.as_str().rsplit('/').next().unwrap_or_default().to_owned();
        match placement.source {
            FileSource::Generated(bytes) => items.push(Item {
                path: placement.path,
                shown,
                kind: Some(placement.kind),
                size: length(&bytes),
                sha256: sha256(&bytes),
                source: ItemSource::Generated(bytes),
            }),
            FileSource::Component { id, output } => {
                let part = found.get(&id).ok_or_else(|| BuildError::MissingPart(id.clone()))?;
                if placement.kind == FileKind::Boot && part.version != plan.opencore_version {
                    problems.push(Problem::at("07.6.3.7", ProblemKind::WrongVersion, &placement.path));
                }
                let before = items.len();
                for entry in part.files.entries() {
                    let Some(path) = target_path(&placement.path, &output, &entry.path)? else { continue };
                    items.push(Item {
                        path,
                        shown: shown.clone(),
                        kind: Some(placement.kind),
                        size: entry.size,
                        sha256: entry.sha256,
                        source: ItemSource::Part { id: id.clone(), path: entry.path.clone() },
                    });
                }
                if items.len() == before {
                    return Err(BuildError::MissingPart(id));
                }
            }
        }
    }
    let config = plan.config.expose();
    items.push(Item {
        path: config_path()?,
        shown: "config.plist".to_owned(),
        kind: None,
        size: length(config),
        sha256: sha256(config),
        source: ItemSource::Config,
    });

    problems.extend(path_problems(&items));
    if !problems.is_empty() {
        return Err(BuildError::Check(problems));
    }
    let entries =
        items.iter().map(|item| TreeEntry { path: item.path.clone(), size: item.size, sha256: item.sha256 }).collect();
    let expected = TreeManifest::new(entries)
        .map_err(|twice| BuildError::Check(vec![Problem::at("07.6.3.6", ProblemKind::NameClash, &twice.0)]))?;
    let versions = found.into_iter().map(|(id, part)| (id, part.version)).collect();
    let layout = Layout { items, expected, versions };
    if layout.bytes() > BUILD_MAX || layout.items.len() > FILES_MAX {
        return Err(BuildError::Check(vec![Problem::new("07.5.2", ProblemKind::TooLarge)]));
    }
    Ok(layout)
}

pub(crate) fn config_path() -> Result<RelPath, BuildError> {
    BuildPlan::CONFIG_PATH.parse().map_err(|_| too_long())
}

/// A path that is not valid any more once it is put together: it is too long.
fn too_long() -> BuildError {
    BuildError::Check(vec![Problem::new("07.6.3.6", ProblemKind::PathTooLong)])
}

/// Where a file of a download goes. `None` if the placement does not include it.
fn target_path(target: &RelPath, output: &RelPath, file: &RelPath) -> Result<Option<RelPath>, BuildError> {
    if file == output {
        return Ok(Some(target.clone()));
    }
    let Some(rest) = file.as_str().strip_prefix(output.as_str()).and_then(|rest| rest.strip_prefix('/')) else {
        return Ok(None);
    };
    format!("{target}/{rest}").parse().map(Some).map_err(|_| too_long())
}

/// Things that are wrong in the plan itself.
fn plan_problems(plan: &BuildPlan) -> Result<Vec<Problem>, BuildError> {
    let clashes = plan.clashing_paths().map_err(|_| too_long())?;
    let mut problems: Vec<Problem> =
        clashes.iter().map(|path| Problem::at("07.6.3.6", ProblemKind::NameClash, path)).collect();
    for file in &plan.files {
        if !fits_kind(&file.path, file.kind) {
            problems.push(Problem::at("07.6.2", ProblemKind::WrongFolder, &file.path));
        }
    }
    // A kext that we make ourselves has no download, so its files must be in the plan.
    for kext in plan.kexts.iter().filter(|kext| kext.component.is_none() && !kext.is_plugin()) {
        let bundle = kext.bundle_path.under(BuildPlan::KEXT_FOLDER).map_err(|_| too_long())?;
        if !plan.files.iter().any(|file| is_inside(&file.path, bundle.as_str())) {
            problems.push(Problem::at("07.6.3.2", ProblemKind::MissingFile, &bundle));
        }
    }
    Ok(problems)
}

pub(crate) fn is_inside(path: &RelPath, folder: &str) -> bool {
    path.as_str().strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

/// Each kind of file has its own place. Nothing else belongs on the stick.
fn fits_kind(path: &RelPath, kind: FileKind) -> bool {
    let inside = |folder: &str| is_inside(path, folder);
    match kind {
        FileKind::Boot => {
            let folder = path.as_str().rsplit_once('/').map(|(folder, _)| folder);
            matches!(folder, Some("EFI/BOOT" | OC_FOLDER))
        }
        FileKind::Acpi => inside(BuildPlan::ACPI_FOLDER),
        FileKind::Kext => inside(BuildPlan::KEXT_FOLDER),
        FileKind::Driver => inside("EFI/OC/Drivers"),
        FileKind::Tool => inside("EFI/OC/Tools"),
        FileKind::Resource => inside("EFI/OC/Resources"),
        FileKind::Guide => path.as_str() == ENTRY_NAME_FILE || path.as_str() == ENTRY_PICTURE_FILE || path.as_str() == GUIDE_FILE || FOR_MACOS.contains(&path.as_str()) || inside("Licences"),
    }
}

/// Names that Windows, FAT32 or OpenCore can't use together. `RelPath` has already
/// refused everything that is not safe on its own.
fn path_problems(items: &[Item]) -> Vec<Problem> {
    let mut problems = Vec::new();
    // Every file and every folder above it, without case.
    let mut seen: BTreeMap<String, (&str, bool)> = BTreeMap::new();
    for item in items {
        let path = item.path.as_str();
        let below_oc = path.strip_prefix(OC_FOLDER).and_then(|rest| rest.strip_prefix('/'));
        if below_oc.is_some_and(|rest| rest.len().saturating_add(1) > OC_PATH_MAX) {
            problems.push(Problem::at("07.6.3.6", ProblemKind::PathTooLong, &item.path));
        }
        if item.size > FAT_FILE_MAX {
            problems.push(Problem::at("07.5.2", ProblemKind::TooLarge, &item.path));
        }
        let folders = path.match_indices('/').filter_map(|(end, _)| path.get(..end)).map(|folder| (folder, false));
        for (name, is_file) in folders.chain([(path, true)]) {
            let before = seen.insert(name.to_ascii_lowercase(), (name, is_file));
            if before.is_some_and(|before| is_file || before != (name, false)) {
                problems.push(Problem::at("07.6.3.6", ProblemKind::NameClash, &item.path));
                break;
            }
        }
    }
    problems
}

/// The text of [`ENTRY_NAME_FILE`]. `None` for a finished Mac, which needs no installer.
pub(crate) fn entry_name(plan: &BuildPlan) -> Option<String> {
    (plan.profile == BuildProfile::Install).then(|| format!("Install macOS {}", plan.target.release.name()))
}
