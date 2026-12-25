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
    /// Where `folder` is on its drive or partition, whatever letter or path that has today.
    fn on_volume(&self, folder: &Path) -> Option<String> {
        let _ = folder;
        None
    }
    /// The name of the drive from its maker: "SanDisk Ultra". `None` if the system does not say.
    fn drive_name(&self, folder: &Path) -> Option<String> {
        let _ = folder;
        None
    }
    /// `folder` is on the drive or partition with the home folder of the user, wherever that is.
    fn is_beside_home(&self, folder: &Path) -> bool {
        let _ = folder;
        false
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

    fn on_volume(&self, folder: &Path) -> Option<String> {
        system::on_volume(folder)
    }

    #[cfg(unix)]
    fn drive_name(&self, folder: &Path) -> Option<String> {
        system::drive_name(folder)
    }

    fn is_beside_home(&self, folder: &Path) -> bool {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(std::path::PathBuf::from);
        let Some(home) = home.filter(|home| home.is_absolute()) else { return false };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let device = |path: &Path| fs::metadata(path).ok().map(|data| data.dev());
            device(&home).is_some_and(|own| device(folder) == Some(own))
        }
        #[cfg(windows)]
        {
            let letter = |path: &Path| path.to_str()?.split_once(":\\").map(|(drive, _)| drive.to_ascii_lowercase());
            letter(&home).is_some_and(|own| letter(folder) == Some(own))
        }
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
        #[cfg(windows)]
        system::is_private(folder)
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

/// `diskutil` of macOS, asked about the partition that has the folder.
#[cfg(target_os = "macos")]
mod system {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use hackbook_types::Tri;

    use super::DriveKind;
    use crate::place::mac;

    pub fn free_bytes(folder: &Path) -> Option<u64> {
        let stat = rustix::fs::statvfs(folder).ok()?;
        stat.f_bavail.checked_mul(stat.f_frsize)
    }

    /// The top of the partition: the last folder on the way up that is on the same one.
    fn top(folder: &Path) -> Option<PathBuf> {
        use std::os::unix::fs::MetadataExt;
        let folder = std::fs::canonicalize(folder).ok()?;
        let device = std::fs::metadata(&folder).ok()?.dev();
        folder.ancestors().take_while(|path| std::fs::metadata(path).is_ok_and(|data| data.dev() == device)).last().map(Path::to_owned)
    }

    fn info(folder: &Path) -> Option<mac::Info> {
        let ask = |what: &std::ffi::OsStr| {
            let output = Command::new("/usr/sbin/diskutil").args(["info", "-plist"]).arg(what).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
            output.status.success().then_some(output.stdout)
        };
        let part = ask(top(folder)?.as_os_str())?;
        // The name of the maker is only with the whole drive.
        let disk = mac::disk(&part).and_then(|disk| ask(disk.as_ref()));
        mac::Info::read(&part, disk.as_deref())
    }

    pub fn drive_kind(folder: &Path) -> DriveKind {
        info(folder).map_or(DriveKind::Unknown, |info| info.kind)
    }

    pub fn drive_name(folder: &Path) -> Option<String> {
        info(folder)?.name
    }

    pub fn volume(folder: &Path) -> Option<String> {
        info(folder)?.volume
    }

    pub fn on_volume(folder: &Path) -> Option<String> {
        let real = std::fs::canonicalize(folder).ok()?;
        Some(format!("/{}", real.strip_prefix(top(folder)?).ok()?.to_str()?))
    }

    pub fn is_drive_root(folder: &Path) -> Tri {
        top(folder).map_or(Tri::Unknown, |top| Tri::from(std::fs::canonicalize(folder).is_ok_and(|real| real == top)))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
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

    pub fn drive_name(folder: &Path) -> Option<String> {
        linux::drive_name(Path::new("/"), folder)
    }

    pub fn volume(folder: &Path) -> Option<String> {
        linux::volume(Path::new("/"), folder)
    }

    pub fn on_volume(folder: &Path) -> Option<String> {
        linux::on_volume(Path::new("/"), folder)
    }

    pub fn is_drive_root(folder: &Path) -> Tri {
        linux::is_drive_root(Path::new("/"), folder)
    }
}

/// Written from Microsoft's documentation. It ran only in GitHub's virtual machines so far.
#[cfg(windows)]
mod system {
    use std::ffi::c_void;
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
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn GetNamedSecurityInfoW(
            name: *const u16, kind: i32, wanted: u32, owner: *mut *mut c_void, group: *mut *mut c_void,
            rights: *mut *mut Rights, audit: *mut *mut Rights, all: *mut *mut c_void,
        ) -> u32;
        fn GetAce(rights: *const Rights, index: u32, entry: *mut *mut Entry) -> i32;
        fn EqualSid(one: *const c_void, other: *const c_void) -> i32;
        fn IsWellKnownSid(sid: *const c_void, kind: i32) -> i32;
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        fn GetTokenInformation(token: *mut c_void, class: i32, info: *mut c_void, size: u32, needed: *mut u32) -> i32;
    }

    /// The head of an access control list (`ACL`).
    #[repr(C)]
    struct Rights {
        revision: u8,
        unused: u8,
        size: u16,
        count: u16,
        unused_too: u16,
    }

    /// One entry of the list (`ACCESS_ALLOWED_ACE`). The id of the account begins at `account`.
    #[repr(C)]
    struct Entry {
        kind: u8,
        flags: u8,
        size: u16,
        mask: u32,
        account: u32,
    }

    /// Who runs this program. Windows writes a `TOKEN_USER` into `space`: a pointer to the id,
    /// and the id behind it. So the result points into `space`.
    fn this_user(space: &mut [u64; 32]) -> Option<*const c_void> {
        const QUERY: u32 = 8;
        const USER: i32 = 1;
        let mut token = std::ptr::null_mut();
        // SAFETY: `token` outlives the call. The handle of the process needs no closing.
        if unsafe { OpenProcessToken(GetCurrentProcess(), QUERY, &mut token) } == 0 {
            return None;
        }
        let (space, mut needed) = (space.as_mut_ptr(), 0);
        // SAFETY: `space` has 256 bytes, more than the longest id needs, and the token is open.
        let ok = unsafe { GetTokenInformation(token, USER, space.cast(), 256, &mut needed) };
        // SAFETY: it was opened above and is not used again.
        unsafe { CloseHandle(token) };
        // SAFETY: after a success the first thing in `space` is the pointer, and it is aligned.
        (ok != 0).then(|| unsafe { space.cast::<*const c_void>().read() })
    }

    /// Whether everybody in the list is this user, the system or an administrator.
    ///
    /// # Safety
    /// `rights` is null or a list from Windows, and `user` is an id. Both have to be alive.
    unsafe fn only_trusted(rights: *const Rights, user: *const c_void) -> bool {
        const ALLOWED: u8 = 0;
        const DENIED: u8 = 1;
        // The system, administrators, and the two names for "whoever made the file".
        const TRUSTED: [i32; 4] = [22, 26, 3, 71];
        // No list at all means that everybody may do everything.
        if rights.is_null() {
            return false;
        }
        // SAFETY: the caller promises a list. Windows checks the number, and gives entries
        // inside the list. An entry of these two kinds has an id at `account`.
        unsafe {
            (0..u32::from((*rights).count)).all(|index| {
                let mut entry = std::ptr::null_mut();
                if GetAce(rights, index, &mut entry) == 0 {
                    return false;
                }
                match (*entry).kind {
                    DENIED => true,
                    ALLOWED => {
                        let account = std::ptr::addr_of!((*entry).account).cast();
                        EqualSid(account, user) != 0 || TRUSTED.iter().any(|kind| IsWellKnownSid(account, *kind) != 0)
                    }
                    _ => false,
                }
            })
        }
    }

    /// Yes if only this user, the system and administrators have rights. Never no: somebody else
    /// in the list may have few rights, and on many drives that is the normal state.
    pub fn is_private(folder: &Path) -> Tri {
        const FILE: i32 = 1;
        const RIGHTS: u32 = 4;
        let mut space = [0; 32];
        let Some(user) = this_user(&mut space) else { return Tri::Unknown };
        let (folder, none) = (wide(folder), std::ptr::null_mut);
        let (mut rights, mut all) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: the text ends with a zero, the two results outlive the call, and the other
        // pointers may be null.
        let error = unsafe {
            GetNamedSecurityInfoW(folder.as_ptr(), FILE, RIGHTS, none(), none(), &mut rights, std::ptr::null_mut(), &mut all)
        };
        if error != 0 {
            return Tri::Unknown;
        }
        // SAFETY: the list lives until it is freed below, and the id lives in `space`.
        let private = unsafe { only_trusted(rights, user) };
        // SAFETY: Windows made it for us, and nothing points to it any more.
        unsafe { LocalFree(all) };
        if private { Tri::Yes } else { Tri::Unknown }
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

    /// Everything after `C:\`.
    pub fn on_volume(folder: &Path) -> Option<String> {
        let mut parts = folder.components();
        let (Some(Component::Prefix(_)), Some(Component::RootDir)) = (parts.next(), parts.next()) else { return None };
        let names: Option<Vec<_>> = parts.map(|part| part.as_os_str().to_str()).collect();
        Some(format!("/{}", names?.join("/")))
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
