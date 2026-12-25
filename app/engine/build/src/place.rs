//! Which folders we agree to work in. The engine never writes to a stick, to the
//! top of a drive or to a folder of the operating system.

use std::path::Path;

use hackbook_types::Tri;

use crate::error::{BuildError, FolderProblem};
use crate::host::{DriveKind, Host, Kind};
use crate::store::MARKER;

/// Looks at the name first, then at the folder itself. Changes nothing.
pub(crate) fn check_folder(host: &dyn Host, folder: &Path) -> Result<(), BuildError> {
    let name = folder.to_string_lossy();
    let refused = if cfg!(windows) { refused_on_windows(&name) } else { refused_on_unix(&name) };
    if let Some(problem) = refused {
        return Err(BuildError::Folder(problem));
    }
    // From the root down, so that nothing behind a link is looked at.
    let parts: Vec<&Path> = folder.ancestors().filter(|path| !path.as_os_str().is_empty()).collect();
    for path in parts.into_iter().rev() {
        let problem = match host.kind(path).map_err(|error| BuildError::disk(None, &error))? {
            // A build must stay as it was checked, so nothing may be added to it.
            Some(Kind::Folder) => match host.kind(&path.join(MARKER)) {
                Ok(Some(_)) => FolderProblem::InsideBuild,
                _ => continue,
            },
            Some(Kind::Link) => FolderProblem::Link,
            _ => FolderProblem::NotAFolder,
        };
        return Err(BuildError::Folder(problem));
    }
    if host.is_drive_root(folder) == Tri::Yes {
        return Err(BuildError::Folder(FolderProblem::Root));
    }
    match host.drive_kind(folder) {
        // Linux on an external drive, or the home folders of a school on its network. The person has no other place,
        // and everything else they have is there too.
        DriveKind::Removable | DriveKind::Network if host.is_beside_home(folder) => Ok(()),
        DriveKind::Removable => Err(BuildError::Folder(FolderProblem::Removable)),
        DriveKind::Network => Err(BuildError::Folder(FolderProblem::Network)),
        // The result of the build says that the drive is unknown.
        DriveKind::Internal | DriveKind::Unknown => Ok(()),
    }
}

/// Folders of the system with everything in them. macOS names are included, because
/// the app may run there later.
const UNIX_SYSTEM: &[&str] = &[
    "Applications", "Library", "System", "Volumes", "bin", "boot", "dev", "efi", "etc", "lib", "lib32", "lib64",
    "libx32", "lost+found", "media", "opt", "proc", "root", "run", "sbin", "snap", "srv", "sys", "usr", "var",
];
/// Shared folders. Something inside them is fine, they themselves are not.
const UNIX_SHARED: &[&str] = &["Users", "home", "mnt", "tmp"];

fn refused_on_unix(path: &str) -> Option<FolderProblem> {
    let Some(rest) = path.strip_prefix('/') else { return Some(FolderProblem::NotPlain) };
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    if parts.iter().any(|part| matches!(*part, "." | "..")) {
        return Some(FolderProblem::NotPlain);
    }
    match parts.as_slice() {
        [] => Some(FolderProblem::Root),
        // Home folders of some Linux systems, and the temporary folder that stays.
        ["var", "home" | "tmp", _, ..] => None,
        [first, ..] if UNIX_SYSTEM.contains(first) => Some(FolderProblem::System),
        [only] if UNIX_SHARED.contains(only) => Some(FolderProblem::System),
        _ => None,
    }
}

const WINDOWS_SYSTEM: &[&str] = &[
    "$recycle.bin", "boot", "efi", "msocache", "perflogs", "program files", "program files (x86)", "programdata",
    "recovery", "system volume information", "windows", "windows.old",
];

pub(crate) fn refused_on_windows(path: &str) -> Option<FolderProblem> {
    let path = path.replace('/', "\\").to_ascii_lowercase();
    // `C:\...` only. This leaves out network paths and `\\?\` paths.
    let (drive, rest) = match path.split_once(":\\") {
        Some(split) => split,
        None => return Some(FolderProblem::NotPlain),
    };
    if drive.len() != 1 || !drive.bytes().all(|b| b.is_ascii_lowercase()) {
        return Some(FolderProblem::NotPlain);
    }
    let parts: Vec<&str> = rest.split('\\').filter(|part| !part.is_empty()).collect();
    // Windows drops dots and spaces at the end, so such a name means another folder.
    if parts.iter().any(|part| part.contains(':') || part.ends_with(['.', ' '])) {
        return Some(FolderProblem::NotPlain);
    }
    match parts.as_slice() {
        [] => Some(FolderProblem::Root),
        [first, ..] if WINDOWS_SYSTEM.contains(first) => Some(FolderProblem::System),
        ["users"] => Some(FolderProblem::System),
        _ => None,
    }
}

/// What macOS says about the drive of a folder: the answers of `diskutil info -plist`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod mac {
    use plist::{Dictionary, Value};

    use crate::host::DriveKind;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Info {
        pub kind: DriveKind,
        pub name: Option<String>,
        pub volume: Option<String>,
    }

    fn dictionary(bytes: &[u8]) -> Option<Dictionary> {
        Value::from_reader_xml(bytes).ok()?.into_dictionary()
    }

    fn word<'a>(from: &'a Dictionary, key: &str) -> Option<&'a str> {
        from.get(key).and_then(Value::as_string).filter(|text| !text.is_empty())
    }

    /// The whole drive of a partition: `disk2`.
    pub fn disk(part: &[u8]) -> Option<String> {
        let part = dictionary(part)?;
        // APFS stands on another partition.
        let store = part.get("APFSPhysicalStores").and_then(Value::as_array).and_then(|all| all.first()?.as_dictionary()).and_then(|one| word(one, "APFSPhysicalStore"));
        let id = store.or_else(|| word(&part, "ParentWholeDisk"))?;
        let digits = id.strip_prefix("disk")?.split('s').next()?;
        (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| format!("disk{digits}"))
    }

    impl Info {
        pub fn read(part: &[u8], disk: Option<&[u8]>) -> Option<Info> {
            let part = dictionary(part)?;
            let disk = disk.and_then(dictionary);
            let either = |key: &str| disk.as_ref().and_then(|disk| word(disk, key)).or_else(|| word(&part, key));
            let is = |key: &str| disk.as_ref().and_then(|disk| disk.get(key)).or_else(|| part.get(key)).and_then(Value::as_boolean);
            let kind = match (either("BusProtocol"), is("Internal"), is("RemovableMediaOrExternalDevice").or_else(|| is("RemovableMedia"))) {
                (Some("USB" | "Secure Digital" | "Thunderbolt" | "FireWire"), ..) | (_, _, Some(true)) => DriveKind::Removable,
                (_, Some(true), _) => DriveKind::Internal,
                (_, Some(false), _) => DriveKind::Removable,
                _ => DriveKind::Unknown,
            };
            let name = either("MediaName").map(|name| name.split_whitespace().filter(|word| *word != "Media").collect::<Vec<_>>().join(" "));
            let name = name.filter(|name| !name.is_empty() && name.len() <= 60 && !name.chars().any(char::is_control));
            let volume = ["DiskUUID", "VolumeUUID"].iter().find_map(|key| word(&part, key)).map(str::to_owned);
            Some(Info { kind, name, volume })
        }
    }
}

/// What Linux says about the drive of a folder. `root` is `/`, or a made-up system
/// in the tests.
#[cfg(unix)]
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) mod linux {
    use std::fs;
    use std::path::{Path, PathBuf};

    use hackbook_types::Tri;

    use crate::host::DriveKind;

    struct Mount {
        device: String,
        /// The part of the file system that is shown at `point`. Mostly all of it.
        part: String,
        point: PathBuf,
        file_system: String,
        source: String,
    }

    pub fn is_drive_root(root: &Path, folder: &Path) -> Tri {
        mount_of(root, folder).map_or(Tri::Unknown, |mount| Tri::from(mount.point == folder))
    }

    pub fn drive_kind(root: &Path, folder: &Path) -> DriveKind {
        let Some(mount) = mount_of(root, folder) else { return DriveKind::Unknown };
        const NETWORK: &[&str] =
            &["9p", "afs", "ceph", "cifs", "fuse.rclone", "fuse.sshfs", "ncpfs", "nfs", "nfs4", "smb3", "smbfs"];
        if NETWORK.contains(&mount.file_system.as_str()) {
            return DriveKind::Network;
        }
        // Memory is not a stick, and it is gone after a restart.
        if mount.file_system == "tmpfs" {
            return DriveKind::Internal;
        }
        let real = fs::canonicalize(root).unwrap_or_default();
        device_of(root, &mount).map_or(DriveKind::Unknown, |device| block_kind(&real, &device, 0))
    }

    /// The real folder of a drive or partition below `/sys/devices`.
    fn device_of(root: &Path, mount: &Mount) -> Option<PathBuf> {
        // Btrfs has no device number of its own, only the name of the drive.
        fs::canonicalize(root.join("sys/dev/block").join(&mount.device)).ok().or_else(|| {
            let source = fs::canonicalize(root.join(mount.source.strip_prefix('/')?)).ok()?;
            fs::canonicalize(root.join("sys/class/block").join(source.file_name()?)).ok()
        })
    }

    /// Maker and model, as the drive says them.
    pub fn drive_name(root: &Path, folder: &Path) -> Option<String> {
        let device = device_of(root, &mount_of(root, folder)?)?;
        let disk = if device.join("partition").exists() { device.parent()? } else { &device };
        let text = |file: &str| {
            let text = fs::read_to_string(disk.join("device").join(file)).unwrap_or_default();
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        // "ATA" is no maker, only the way that the drive is connected.
        let (maker, model) = (text("vendor"), text("model"));
        let maker = if matches!(maker.as_str(), "ATA" | "USB" | "Generic") || model.starts_with(&maker) { "" } else { &maker };
        let name = format!("{maker} {model}").trim().to_owned();
        let plain = !model.is_empty() && name.len() <= 60 && !name.chars().any(char::is_control);
        plain.then_some(name)
    }

    /// The number that a file system got when it was made.
    pub fn volume(root: &Path, folder: &Path) -> Option<String> {
        let mount = mount_of(root, folder)?;
        let name = |path: PathBuf| Some(fs::canonicalize(path).ok()?.file_name()?.to_owned());
        let device = name(root.join("sys/dev/block").join(&mount.device)).or_else(|| name(root.join(mount.source.strip_prefix('/')?)))?;
        let all = fs::read_dir(root.join("dev/disk/by-uuid")).ok()?;
        let mut mine = all.flatten().filter(|entry| name(entry.path()).as_ref() == Some(&device)).filter_map(|entry| entry.file_name().into_string().ok());
        mine.next()
    }

    /// Where `folder` is inside its file system.
    pub fn on_volume(root: &Path, folder: &Path) -> Option<String> {
        let mount = mount_of(root, folder)?;
        Some(format!("{}/{}", mount.part.trim_end_matches('/'), folder.strip_prefix(&mount.point).ok()?.to_str()?))
    }

    /// `device` is the real folder of a drive or partition below `/sys/devices`.
    fn block_kind(root: &Path, device: &Path, depth: u8) -> DriveKind {
        let below_root = device.strip_prefix(root).unwrap_or(device);
        let is_usb = |part: &str| part.strip_prefix("usb").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()));
        if below_root.iter().filter_map(|part| part.to_str()).any(is_usb) {
            return DriveKind::Removable;
        }
        let text = |path: PathBuf| fs::read_to_string(path).map(|text| text.trim().to_owned()).unwrap_or_default();
        let is_partition = device.join("partition").exists();
        let disk = if is_partition { device.parent().unwrap_or(device) } else { device };
        // Memory cards often don't call themselves removable.
        if text(disk.join("removable")) == "1" || text(disk.join("device/type")) == "SD" {
            return DriveKind::Removable;
        }
        // Encrypted and combined drives stand on other drives.
        let below: Vec<DriveKind> = fs::read_dir(disk.join("slaves"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| fs::canonicalize(entry.path()).ok())
            .map(|path| if depth < 8 { block_kind(root, &path, depth.saturating_add(1)) } else { DriveKind::Unknown })
            .collect();
        if below.contains(&DriveKind::Removable) {
            return DriveKind::Removable;
        }
        let virtual_disk = below_root.iter().any(|part| part == "virtual");
        let unsure = below.contains(&DriveKind::Unknown) || (virtual_disk && below.is_empty());
        if unsure || !disk.join("removable").exists() { DriveKind::Unknown } else { DriveKind::Internal }
    }

    /// The mount that holds `folder`: the longest one that fits, and of two in the
    /// same place the later one.
    fn mount_of(root: &Path, folder: &Path) -> Option<Mount> {
        let list = fs::read(root.join("proc/self/mountinfo")).ok()?;
        String::from_utf8_lossy(&list)
            .lines()
            .filter_map(mount_line)
            .filter(|mount| folder.starts_with(&mount.point))
            .max_by_key(|mount| mount.point.components().count())
    }

    /// `36 35 8:1 / /home rw,noatime shared:1 - ext4 /dev/sda1 rw`
    fn mount_line(line: &str) -> Option<Mount> {
        let (left, right) = line.split_once(" - ")?;
        let mut left = left.split(' ').skip(2);
        let device = left.next()?.to_owned();
        let part = plain(left.next()?);
        let point = plain(left.next()?).into();
        let mut right = right.split(' ');
        Some(Mount { device, part, point, file_system: right.next()?.to_owned(), source: plain(right.next()?) })
    }

    /// The kernel writes spaces, tabs, line ends and backslashes as octal numbers.
    fn plain(text: &str) -> String {
        [("\\040", " "), ("\\011", "\t"), ("\\012", "\n"), ("\\134", "\\")]
            .iter()
            .fold(text.to_owned(), |text, (from, to)| text.replace(from, to))
    }
}
