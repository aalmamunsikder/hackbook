//! Finds the startup files in a folder that a person has chosen. It only looks.

use crate::opencore::{is_own_start, START_FILE};
use crate::save::{FILE_MOST, NEW};
use hackbook_build::{Host, Kind};
use hackbook_plist::PlistError;
use hackbook_types::Sha256Hash;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

const FILES_MOST: usize = 20_000;
const DEPTH_MOST: usize = 24;

/// Never with a path in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    #[error("there are no startup files in this folder")]
    NotFound,
    #[error("these are files of Clover")]
    Clover,
    #[error("the folder OC has no config.plist")]
    NoConfig,
    #[error("there are several startup files below this folder")]
    Several,
    #[error("config.plist can't be read")]
    Damaged(PlistError),
    #[error("the folder has too many files")]
    TooLarge,
    #[error("the folder can't be read: {0}")]
    Disk(io::ErrorKind),
}

impl OpenError {
    /// A title and a sentence for the person.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            OpenError::NotFound => ("No startup files here", "Choose the folder or the USB stick that has a folder called EFI in it."),
            OpenError::Clover => ("These files are for Clover", "Clover is another way to start macOS. Hackbook can only change files for OpenCore."),
            OpenError::NoConfig => ("The settings are missing", "There is a folder for OpenCore, but no file config.plist with settings in it."),
            OpenError::Several => ("There is more than one", "Several folders in here have startup files. Choose the one that you want to change."),
            OpenError::Damaged(_) => ("The settings can't be read", "The file config.plist is damaged. Hackbook has changed nothing."),
            OpenError::TooLarge => ("Too many files", "This folder has far more files than OpenCore uses. Choose only the folder with EFI in it."),
            OpenError::Disk(io::ErrorKind::PermissionDenied) => ("No access", "You are not allowed to open this folder. Copy it to your own folder first."),
            OpenError::Disk(io::ErrorKind::NotFound) => ("The folder is gone", "Maybe the stick was unplugged. Plug it in and choose the folder again."),
            OpenError::Disk(_) => ("The folder can't be read", "The drive gave an error. If it is a USB stick, plug it in again."),
        }
    }
}

/// Where the files are. The path is for this computer only.
#[derive(Clone, PartialEq, Eq)]
pub struct Spot {
    /// The folder with `OC` in it, usually called `EFI`.
    pub efi: PathBuf,
    /// The name of the folder of OpenCore as it is written there.
    pub(crate) oc: String,
    /// `OC/config.plist`
    pub(crate) config: String,
    /// Everything in `OC`, and OpenCore's own `BOOT/BOOTx64.efi`. With `/`, from [`Self::efi`].
    pub(crate) files: BTreeSet<String>,
    /// Half a file from a crash, or from a save that goes on now. They belong to nothing.
    pub(crate) left: BTreeSet<String>,
    pub(crate) strange: bool,
}

impl std::fmt::Debug for Spot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Spot({} files)", self.files.len())
    }
}

impl Spot {
    /// Belongs to exactly the files that are there now. Nothing if one of them can't be read.
    pub fn print(&self, host: &dyn Host) -> Option<String> {
        let now = look_at_rest(host, self.efi.clone(), self.oc.clone()).ok()?;
        let mut hash = Sha256::new();
        for file in &now.files {
            let bytes = host.read(&now.efi.join(file), FILE_MOST).ok()?;
            hash.update(file_hash(file, &bytes).0);
        }
        Some(Sha256Hash(hash.finalize().into()).to_string())
    }

    pub(crate) fn sealed(&self) -> bool {
        ["vault.plist", "vault.sig"].iter().any(|name| self.files.iter().any(|file| file.eq_ignore_ascii_case(&format!("{}/{name}", self.oc))))
    }

    /// `OC/Kexts/<file>` with the letters of the folder that is there.
    pub(crate) fn inside(&self, folder: &str, file: &str) -> String {
        let start = format!("{}/{folder}", self.oc);
        let real = self.files.iter().find(|file| crate::starts_in(file, &start)).and_then(|file| file.get(..start.len()));
        format!("{}/{}", real.unwrap_or(&start), file.replace('\\', "/"))
    }
}

/// The hash of a tree that has only this one file.
pub(crate) fn file_hash(name: &str, bytes: &[u8]) -> Sha256Hash {
    let hash = Sha256Hash(Sha256::digest(bytes).into());
    Sha256Hash(Sha256::digest(format!("{name}\0{}\0{hash}\n", bytes.len())).into())
}

type Names = Vec<(String, Kind)>;

fn list(host: &dyn Host, folder: &Path) -> Result<(Names, bool), OpenError> {
    let mut strange = false;
    let mut names = Vec::new();
    for (name, kind) in host.list(folder).map_err(|e| OpenError::Disk(e.kind()))? {
        match name.into_string() {
            Ok(name) => names.push((name, kind)),
            Err(_) => strange = true,
        }
    }
    names.sort_by(|a: &(String, Kind), b| a.0.cmp(&b.0));
    Ok((names, strange))
}

fn child(names: &Names, name: &str, kind: Kind) -> Option<String> {
    names.iter().find(|(known, its)| known.eq_ignore_ascii_case(name) && *its == kind).map(|(known, _)| known.clone())
}

/// `EFI` with `OC` in it, or the error that says best what is there.
fn try_efi(host: &dyn Host, efi: &Path) -> Result<(PathBuf, String), OpenError> {
    let (names, _) = list(host, efi)?;
    let clover = child(&names, "CLOVER", Kind::Folder).is_some();
    let Some(oc) = child(&names, "OC", Kind::Folder) else {
        return Err(if clover { OpenError::Clover } else { OpenError::NotFound });
    };
    let (inside, _) = list(host, &efi.join(&oc))?;
    child(&inside, "config.plist", Kind::File).map(|_| (efi.to_owned(), oc)).ok_or(OpenError::NoConfig)
}

fn try_folder(host: &dyn Host, folder: &Path) -> Result<(PathBuf, String), OpenError> {
    let (names, _) = list(host, folder)?;
    if let Some(efi) = child(&names, "EFI", Kind::Folder) {
        return try_efi(host, &folder.join(efi));
    }
    // The folder `OC` itself.
    let name = folder.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    if name.eq_ignore_ascii_case("OC") && child(&names, "config.plist", Kind::File).is_some() {
        if let Some(parent) = folder.parent() {
            return Ok((parent.to_owned(), name.to_owned()));
        }
    }
    try_efi(host, folder)
}

/// Looks in the folder itself, and one level deeper.
pub fn find(host: &dyn Host, picked: &Path) -> Result<Spot, OpenError> {
    let (efi, oc) = match try_folder(host, picked) {
        Err(OpenError::NotFound) => {
            let (names, _) = list(host, picked)?;
            let folders = names.iter().filter(|(name, kind)| *kind == Kind::Folder && !name.starts_with('.'));
            // A folder that nobody may open is not the one.
            let mut found = folders.take(200).filter_map(|(name, _)| match try_folder(host, &picked.join(name)) {
                Err(OpenError::NotFound | OpenError::Disk(_)) => None,
                other => Some(other),
            });
            match (found.next(), found.next()) {
                (Some(_), Some(_)) => return Err(OpenError::Several),
                (Some(one), None) => one?,
                (None, _) => return Err(OpenError::NotFound),
            }
        }
        other => other?,
    };
    look(host, efi, oc)
}

/// The place of startup files that nobody can open, because the settings are damaged or gone. Only
/// good for putting an earlier version back.
pub fn broken(host: &dyn Host, picked: &Path) -> Option<Spot> {
    let has_oc = |efi: &Path| child(&list(host, efi).ok()?.0, "OC", Kind::Folder).map(|oc| (efi.to_owned(), oc));
    let inside = |folder: &Path| {
        let efi = child(&list(host, folder).ok()?.0, "EFI", Kind::Folder)?;
        has_oc(&folder.join(efi))
    };
    let itself = || {
        let name = picked.file_name()?.to_str()?;
        name.eq_ignore_ascii_case("OC").then(|| has_oc(picked.parent()?)).flatten()
    };
    let deeper = || {
        let (names, _) = list(host, picked).ok()?;
        let mut found = names.iter().filter(|(name, kind)| *kind == Kind::Folder && !name.starts_with('.')).take(200).filter_map(|(name, _)| inside(&picked.join(name)));
        found.next().filter(|_| found.next().is_none())
    };
    let (efi, oc) = inside(picked).or_else(itself).or_else(|| has_oc(picked)).or_else(deeper)?;
    Some(Spot { config: format!("{oc}/config.plist"), files: BTreeSet::new(), left: BTreeSet::new(), strange: false, efi, oc })
}

/// Reads the names again.
pub(crate) fn look(host: &dyn Host, efi: PathBuf, oc: String) -> Result<Spot, OpenError> {
    let spot = look_at_rest(host, efi, oc)?;
    if spot.files.contains(&spot.config) { Ok(spot) } else { Err(OpenError::NoConfig) }
}

/// The same for a folder that may have lost its settings. `config` is then the place where they belong.
pub(crate) fn look_at_rest(host: &dyn Host, efi: PathBuf, oc: String) -> Result<Spot, OpenError> {
    let mut spot = Spot { config: String::new(), files: BTreeSet::new(), left: BTreeSet::new(), strange: false, efi, oc };
    walk(host, &spot.efi.clone(), &spot.oc.clone(), 0, &mut spot)?;
    let config = format!("{}/config.plist", spot.oc);
    spot.config = spot.files.iter().find(|file| file.eq_ignore_ascii_case(&config)).cloned().unwrap_or(config);
    let (names, _) = list(host, &spot.efi)?;
    if let Some(boot) = child(&names, "BOOT", Kind::Folder) {
        let (names, _) = list(host, &spot.efi.join(&boot))?;
        spot.left.extend(names.iter().filter(|(name, kind)| *kind == Kind::File && name.starts_with(NEW)).map(|(name, _)| format!("{boot}/{name}")));
        let start = child(&names, START_FILE, Kind::File).map(|file| format!("{boot}/{file}"));
        spot.files.extend(start.filter(|start| !is_foreign_start(host, &spot.efi, start)));
    }
    Ok(spot)
}

/// Windows or Linux on the same drive can have their start program in this place. Then it is none of our business: it
/// goes into no copy, and nothing is written over it. The same for one that can't be read.
pub(crate) fn is_foreign_start(host: &dyn Host, efi: &Path, path: &str) -> bool {
    if !path.eq_ignore_ascii_case(&format!("BOOT/{START_FILE}")) {
        return false;
    }
    match host.read(&efi.join(path), FILE_MOST) {
        Ok(program) => !is_own_start(&program),
        Err(error) => error.kind() != io::ErrorKind::NotFound,
    }
}

fn walk(host: &dyn Host, efi: &Path, folder: &str, depth: usize, spot: &mut Spot) -> Result<(), OpenError> {
    let (names, strange) = list(host, &efi.join(folder))?;
    spot.strange |= strange;
    for (name, kind) in names {
        let path = format!("{folder}/{name}");
        match kind {
            Kind::File if name.starts_with(NEW) => {
                spot.left.insert(path);
            }
            Kind::File => {
                spot.files.insert(path);
            }
            Kind::Folder if depth < DEPTH_MOST => walk(host, efi, &path, depth + 1, spot)?,
            _ => spot.strange = true,
        }
        if spot.files.len() > FILES_MOST {
            return Err(OpenError::TooLarge);
        }
    }
    Ok(())
}
