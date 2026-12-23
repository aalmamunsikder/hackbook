//! All contact with the computer: files, free space, drives, clock and chance.

use std::any::Any;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hackbook_types::Tri;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    File,
    Folder,
    /// Also a junction on Windows. Links are never followed.
    Link,
    /// Devices, pipes and the like.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DriveKind {
    Internal,
    /// Any USB drive, and memory cards.
    Removable,
    Network,
    Unknown,
}

/// The build does nothing to the computer except through this trait.
///
/// Every function that makes something must fail if it is already there.
pub trait Host: Send + Sync {
    /// What is at `path` itself, without following a link. `None` if nothing is.
    fn kind(&self, path: &Path) -> io::Result<Option<Kind>>;
    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Kind)>>;
    /// Reads at most `limit` bytes of a plain file. Anything else gives `InvalidInput`
    /// at once: a link is not followed, and a pipe is not waited for.
    fn read(&self, path: &Path, limit: u64) -> io::Result<Vec<u8>>;
    /// Makes a folder that only this user can open.
    fn create_folder(&self, path: &Path) -> io::Result<()>;
    /// Writes a new file that only this user can read, and waits until the drive has it.
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// Waits until the drive has the names in this folder.
    fn sync_folder(&self, path: &Path) -> io::Result<()>;
    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// Gives a new file the name of an old one, in one step. Both are in one folder. The only
    /// function here that can lose something, so the caller has a copy of the old one.
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    /// Only for an empty folder.
    fn remove_folder(&self, path: &Path) -> io::Result<()>;
    /// Locks a file until the result is dropped, or fails with `WouldBlock`. The
    /// system frees the lock if the app dies.
    fn lock(&self, path: &Path, new: bool) -> io::Result<Box<dyn Any + Send>>;
    /// `None` if the system does not say.
    fn free_bytes(&self, folder: &Path) -> Option<u64>;
    fn drive_kind(&self, folder: &Path) -> DriveKind;
    /// A text that belongs to this one drive or partition. Two sticks can have the same path one
    /// after the other. `None` if the system does not say.
    fn volume(&self, folder: &Path) -> Option<String> {
        let _ = folder;
        None
    }
    /// The name of the drive from its maker: "SanDisk Ultra". `None` if the system does not say.
    fn drive_name(&self, folder: &Path) -> Option<String> {
        let _ = folder;
        None
    }
    /// `folder` is the top of a drive or partition.
    fn is_drive_root(&self, folder: &Path) -> Tri;
    /// Nobody but this user and the administrator can look into `folder`.
    fn is_private(&self, folder: &Path) -> Tri;
    /// Seconds since 1970, UTC.
    fn now(&self) -> u64;
    fn random(&self) -> u64;
    fn pause(&self, time: Duration);
}

/// Fails for a link in the last part of a path, and never waits for the other end of a
/// pipe. For plain files both make no difference.
fn careful(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        let flags = (OFlags::NOFOLLOW | OFlags::NONBLOCK).bits();
        options.custom_flags(i32::try_from(flags).unwrap_or(0));
    }
    options
}

/// The drive has the bytes when this is done, not only the memory of the system.
fn write_and_flush(mut file: File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}

/// This computer.
#[derive(Clone, Copy, Debug, Default)]
pub struct RealHost;

fn kind_of(kind: fs::FileType) -> Kind {
    // `is_symlink` comes first: on Windows it is also true for junctions.
    if kind.is_symlink() {
        Kind::Link
    } else if kind.is_dir() {
        Kind::Folder
    } else if kind.is_file() {
        Kind::File
    } else {
        Kind::Other
    }
}

impl Host for RealHost {
    fn kind(&self, path: &Path) -> io::Result<Option<Kind>> {
        match fs::symlink_metadata(path) {
            Ok(data) => Ok(Some(kind_of(data.file_type()))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Kind)>> {
        fs::read_dir(folder)?
            .map(|entry| {
                let entry = entry?;
                Ok((entry.file_name(), kind_of(entry.file_type()?)))
            })
            .collect()
    }

    fn read(&self, path: &Path, limit: u64) -> io::Result<Vec<u8>> {
        // Looked at before opening, because opening a device can already do something,
        // and after it, because the file could be another one by then.
        let plain = |data: fs::Metadata| data.is_file().then_some(()).ok_or(io::ErrorKind::InvalidInput);
        plain(fs::symlink_metadata(path)?)?;
        let file = careful(OpenOptions::new().read(true)).open(path)?;
        plain(file.metadata()?)?;
        let mut bytes = Vec::new();
        file.take(limit).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn create_folder(&self, path: &Path) -> io::Result<()> {
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(path)
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        write_and_flush(options.open(path)?, bytes)
    }

    fn sync_folder(&self, path: &Path) -> io::Result<()> {
        // Windows has no such step. NTFS keeps names in its journal.
        if cfg!(unix) { File::open(path)?.sync_all() } else { Ok(()) }
    }

    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            use rustix::fs::{renameat_with, RenameFlags, CWD};
            use rustix::io::Errno;
            match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
                // Some file systems don't know the flag.
                Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => {}
                result => return Ok(result?),
            }
        }
        // Here only an empty folder with the same name could be lost, and only if it
        // appears between these two steps. A folder with files stops the rename.
        if self.kind(to)?.is_some() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(from, to)
    }

    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        // Never a folder or a link in the place of a file.
        match self.kind(to)? {
            None | Some(Kind::File) => fs::rename(from, to),
            Some(_) => Err(io::ErrorKind::AlreadyExists.into()),
        }
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir(path)
    }

    fn lock(&self, path: &Path, new: bool) -> io::Result<Box<dyn Any + Send>> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(new);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = careful(&mut options).open(path)?;
        file.try_lock()?;
        Ok(Box::new(file))
    }

    fn free_bytes(&self, folder: &Path) -> Option<u64> {
        system::free_bytes(folder)
    }

    fn drive_kind(&self, folder: &Path) -> DriveKind {
        system::drive_kind(folder)
    }

    fn volume(&self, folder: &Path) -> Option<String> {
        system::volume(folder)
    }

    #[cfg(unix)]
    fn drive_name(&self, folder: &Path) -> Option<String> {
        crate::place::linux::drive_name(Path::new("/"), folder)
    }

    fn is_drive_root(&self, folder: &Path) -> Tri {
        system::is_drive_root(folder)
    }

    fn is_private(&self, folder: &Path) -> Tri {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            match fs::symlink_metadata(folder) {
                Ok(data) if data.permissions().mode() & 0o077 == 0 => Tri::Yes,
                Ok(_) => Tri::No,
                Err(_) => Tri::Unknown,
            }
        }
        // On Windows a new folder inherits its rights. They are private below the
        // user's local app data, but we don't read them here.
        #[cfg(not(unix))]
        {
            let _ = folder;
            Tri::Unknown
        }
    }

    fn now(&self) -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
    }

    fn random(&self) -> u64 {
        // std gives every hasher new random keys. Good enough for names, not for secrets.
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos()));
        hasher.finish()
    }

    fn pause(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

#[cfg(unix)]
mod system {
    use std::path::Path;

    use hackbook_types::Tri;

    use super::DriveKind;
    use crate::place::linux;

    pub fn free_bytes(folder: &Path) -> Option<u64> {
        let stat = rustix::fs::statvfs(folder).ok()?;
        stat.f_bavail.checked_mul(stat.f_frsize)
    }

    pub fn drive_kind(folder: &Path) -> DriveKind {
        linux::drive_kind(Path::new("/"), folder)
    }

    pub fn volume(folder: &Path) -> Option<String> {
        linux::volume(Path::new("/"), folder)
    }

    pub fn is_drive_root(folder: &Path) -> Tri {
        linux::is_drive_root(Path::new("/"), folder)
    }
}

/// Written from Microsoft's documentation. Not compiled or run on Windows yet.
#[cfg(windows)]
mod system {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Path};

    use hackbook_types::Tri;

    use super::DriveKind;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(folder: *const u16, free: *mut u64, total: *mut u64, total_free: *mut u64) -> i32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeInformationW(
            root: *const u16, name: *mut u16, name_size: u32, serial: *mut u32, longest: *mut u32, flags: *mut u32,
            file_system: *mut u16, file_system_size: u32,
        ) -> i32;
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    pub fn free_bytes(folder: &Path) -> Option<u64> {
        let mut free = 0;
        let folder = wide(folder);
        // SAFETY: the text ends with a zero, `free` outlives the call, and the other
        // two pointers may be null.
        let ok = unsafe {
            GetDiskFreeSpaceExW(folder.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut())
        };
        (ok != 0).then_some(free)
    }

    /// `C:\` with a zero at the end.
    fn top(folder: &Path) -> Option<Vec<u16>> {
        let Some(Component::Prefix(prefix)) = folder.components().next() else { return None };
        let mut root = prefix.as_os_str().to_owned();
        root.push("\\");
        Some(wide(Path::new(&root)))
    }

    pub fn volume(folder: &Path) -> Option<String> {
        let (root, mut serial) = (top(folder)?, 0);
        let none = std::ptr::null_mut;
        // SAFETY: the text ends with a zero, `serial` outlives the call, and the other pointers
        // may be null.
        let ok = unsafe { GetVolumeInformationW(root.as_ptr(), none(), 0, &mut serial, std::ptr::null_mut(), std::ptr::null_mut(), none(), 0) };
        (ok != 0).then(|| format!("{serial:08X}"))
    }

    /// Many USB hard drives call themselves "fixed". This does not find them.
    pub fn drive_kind(folder: &Path) -> DriveKind {
        let Some(root) = top(folder) else { return DriveKind::Unknown };
        // SAFETY: the text ends with a zero.
        match unsafe { GetDriveTypeW(root.as_ptr()) } {
            2 | 5 => DriveKind::Removable,
            3 => DriveKind::Internal,
            4 => DriveKind::Network,
            _ => DriveKind::Unknown,
        }
    }

    /// Drives that are mounted in a folder are junctions, which are refused as links.
    pub fn is_drive_root(folder: &Path) -> Tri {
        Tri::from(folder.parent().is_none())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// The device /dev/null takes every byte, but it can't be flushed.
    #[test]
    fn a_new_file_is_flushed() {
        let null = OpenOptions::new().write(true).open("/dev/null").unwrap();
        assert_eq!(write_and_flush(null, b"x").unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }

    /// The look before opening is not enough, because the file can change in between.
    #[test]
    fn links_are_refused_while_opening() {
        let link = std::env::temp_dir().join(format!("hackbook-link-{:016x}", RealHost.random()));
        std::os::unix::fs::symlink("/dev/null", &link).unwrap();
        let opened = careful(OpenOptions::new().read(true)).open(&link);
        fs::remove_file(&link).unwrap();
        assert!(opened.is_err());
    }
}
