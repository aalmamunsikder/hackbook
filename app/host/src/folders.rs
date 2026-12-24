//! Where the app keeps its files. On Linux it follows the XDG rules, on Windows everything is in
//! the local data folder of the user, and in macOS it is in the two folders that Apple names for it.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const APP: &str = "hackbook";
/// Programs on Windows and in macOS write their name with a capital letter.
const APP_NAME: &str = "Hackbook";

/// All five exist, belong to this user, and are closed to others.
#[derive(Clone, PartialEq, Eq)]
pub struct Folders {
    /// Finished EFI folders: `Workshop::folder`.
    pub builds: PathBuf,
    /// For `hackbook_fetch::Cache::open`. The user may delete it at any time.
    pub downloads: PathBuf,
    /// For [`crate::IdentityStore::open`]. Never in a report, a backup hint or a log.
    pub identities: PathBuf,
    /// Copies of startup files from before they were changed. They hold serial numbers.
    pub backups: PathBuf,
    /// For [`crate::SettingsChecker`]. Not in `/tmp`, where programs often may not run.
    pub temporary: PathBuf,
}

/// Without the paths, which contain the user's name.
impl fmt::Debug for Folders {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Folders")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FoldersError {
    #[error("this user has no home folder")]
    NoHome,
    #[error("the folders of the app can't be used: {0}")]
    Disk(io::ErrorKind),
    #[error("the folders for this system are not decided yet")]
    NotYet,
}

impl Folders {
    /// Below `~/.local/share/hackbook` and `~/.cache/hackbook`, or where the user has moved
    /// them. On Windows below `%LOCALAPPDATA%\Hackbook`, in macOS below `~/Library`. Makes what is missing.
    pub fn of_this_user() -> Result<Folders, FoldersError> {
        if cfg!(windows) {
            return Folders::from_windows_variables(|name| std::env::var_os(name));
        }
        if cfg!(target_os = "macos") {
            return Folders::from_mac_variables(|name| std::env::var_os(name));
        }
        if !cfg!(target_os = "linux") {
            return Err(FoldersError::NotYet);
        }
        Folders::from_variables(|name| std::env::var_os(name))
    }

    /// All five below one folder, for tests.
    pub fn below(root: &Path) -> Result<Folders, FoldersError> {
        Folders::make(root, root)
    }

    pub(crate) fn from_variables(variable: impl Fn(&str) -> Option<OsString>) -> Result<Folders, FoldersError> {
        // The XDG rules say that a path that is not absolute is to be ignored.
        let absolute = |name: &str| variable(name).map(PathBuf::from).filter(|path| path.is_absolute());
        let base = |name: &str, usual: &str| {
            absolute(name).or_else(|| Some(absolute("HOME")?.join(usual))).ok_or(FoldersError::NoHome)
        };
        let data = base("XDG_DATA_HOME", ".local/share")?;
        let cache = base("XDG_CACHE_HOME", ".cache")?;
        Folders::make(&data.join(APP), &cache.join(APP))
    }

    /// This folder stays on this PC. The other one, `APPDATA`, may be copied to other computers of
    /// a company, and serial numbers must not go there.
    pub(crate) fn from_windows_variables(variable: impl Fn(&str) -> Option<OsString>) -> Result<Folders, FoldersError> {
        let absolute = |name: &str| variable(name).map(PathBuf::from).filter(|path| path.is_absolute());
        let usual = || Some(absolute("USERPROFILE")?.join("AppData").join("Local"));
        let root = absolute("LOCALAPPDATA").or_else(usual).ok_or(FoldersError::NoHome)?.join(APP_NAME);
        Folders::make(&root, &root)
    }

    /// macOS may empty `Caches` when the drive is full. The downloads come again then.
    pub(crate) fn from_mac_variables(variable: impl Fn(&str) -> Option<OsString>) -> Result<Folders, FoldersError> {
        let home = variable("HOME").map(PathBuf::from).filter(|path| path.is_absolute()).ok_or(FoldersError::NoHome)?;
        let library = home.join("Library");
        Folders::make(&library.join("Application Support").join(APP_NAME), &library.join("Caches").join(APP_NAME))
    }

    fn make(data: &Path, cache: &Path) -> Result<Folders, FoldersError> {
        let make = |folder: &Path| private_folder(folder).map_err(|error| FoldersError::Disk(error.kind()));
        let (data, cache) = (make(data)?, make(cache)?);
        Ok(Folders {
            builds: make(&data.join("builds"))?,
            identities: make(&data.join("identities"))?,
            backups: make(&data.join("backups"))?,
            downloads: make(&cache.join("downloads"))?,
            temporary: make(&cache.join("temporary"))?,
        })
    }
}

/// Makes the folder with everything above it, closes it to others, and returns its real path.
/// `hackbook-build` accepts no path through a link, and on some systems `/home` is one.
///
/// Windows closes the data folder of a user to other users, and new folders inherit that.
pub(crate) fn private_folder(folder: &Path) -> io::Result<PathBuf> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)?;
    let folder = plain(folder.canonicalize()?);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Fails if the folder belongs to somebody else, and that is right.
        if fs::metadata(&folder)?.permissions().mode() & 0o777 != 0o700 {
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(folder)
}

/// The folder without links on the way, or as it was given if nobody can tell.
pub fn real_place(path: &Path) -> PathBuf {
    path.canonicalize().map_or_else(|_| path.to_owned(), plain)
}

/// Windows gives real paths as `\\?\C:\...`, which many programs don't understand.
pub(crate) fn plain(path: PathBuf) -> PathBuf {
    let short = path.to_str().and_then(|path| path.strip_prefix(r"\\?\"));
    // Only for a drive letter. `\\?\UNC\...` means something else without its start.
    match short.filter(|short| short.as_bytes().get(1..3) == Some(br":\")) {
        Some(short) => PathBuf::from(short),
        None => path,
    }
}
