//! What is on a stick: only names, and only as far as the person needs them to decide
//! (07, U5).

use std::fs;
use std::io;
use std::path::Path;

use hackbook_types::Tri;
use sha2::{Digest, Sha256};

use crate::drive::{clean, used_bytes, Drive, DriveError, Drives, Volume};
use crate::marker::{Marker, MarkerState, MARKER, MARKER_MAX, MARKER_NEW};
use crate::rules::Contents;
use crate::write::unmount_ours;

/// After so many files the fingerprint ends with the folder that it is in.
const FILES_MAX: usize = 5000;
/// So many names are shown.
const SHOWN_NAMES: usize = 8;
/// Space without a partition up to this size is normal at the start and at the end.
const NORMAL_GAP: u64 = 8 << 20;
/// Files that systems put on every stick.
pub(crate) const SYSTEM_ITEMS: [&str; 5] =
    ["System Volume Information", "$RECYCLE.BIN", ".Trashes", ".fseventsd", ".Spotlight-V100"];
/// Mounting these without writing really writes nothing. The others may repair themselves.
const SAFE_TO_MOUNT: [&str; 6] = ["vfat", "exfat", "ntfs", "iso9660", "udf", "hfsplus"];
const MAC_SYSTEM: &[&str] = &["system/library/coreservices"];
/// Folders of an installed system or a backup. All folders of a line have to be there.
/// Except [`MAC_SYSTEM`] on a stick of Apple's own installer.
const IMPORTANT: [&[&str]; 6] = [
    &["windows/system32"],
    &["windowsimagebackup"],
    &["filehistory"],
    &["backups.backupdb"],
    MAC_SYSTEM,
    &["etc", "usr", "var"],
];

/// What was found in one volume. `None` if it could not be read.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Inside {
    pub names: Vec<String>,
    /// How many more there are.
    pub more: usize,
    pub used: Option<u64>,
    pub important: bool,
    /// Changes when a file comes, goes or gets another size. See [`fingerprint`].
    pub files: [u8; 32],
    pub marker: Option<Marker>,
}

#[derive(Clone)]
pub(crate) struct Look {
    /// In the order of the volumes of the drive.
    pub volumes: Vec<Option<Inside>>,
    pub contents: Contents,
    pub important: Tri,
    pub marker: Option<Marker>,
}

impl Look {
    /// The person decided with what was seen before. Is it still that?
    pub fn is_still(&self, now: &Look) -> bool {
        let same = |pair: (&Option<Inside>, &Option<Inside>)| match pair {
            (None, None) => true,
            (Some(before), Some(now)) => {
                (&before.names, before.more, before.important, before.files) == (&now.names, now.more, now.important, now.files)
            }
            _ => false,
        };
        (self.contents, self.important, &self.marker, self.volumes.len()) == (now.contents, now.important, &now.marker, now.volumes.len())
            && self.volumes.iter().zip(&now.volumes).all(same)
    }
}

/// Looks into all volumes. One that is not mounted is mounted for reading and unmounted
/// again. Only for a drive that has passed the rules.
pub(crate) fn look(drives: &dyn Drives, drive: &Drive) -> Result<Look, DriveError> {
    let mut volumes = Vec::new();
    for volume in &drive.volumes {
        volumes.push(look_into(drives, volume)?);
    }
    let marker = ours(&drive.volumes, &volumes);
    let is_container = |volume: &Volume| volume.part.as_ref().is_some_and(|part| part.container);
    let unreadable = drive.volumes.iter().zip(&volumes).any(|(volume, inside)| inside.is_none() && !is_container(volume));
    let contents = match marker.as_ref().map(|marker| marker.state) {
        Some(MarkerState::Complete) => Contents::MadeByUs,
        Some(MarkerState::Updating) => Contents::HalfUpdated,
        // The space after our own partition is ours too: see `partition_size`.
        _ if unreadable || drive.volumes.is_empty() || (marker.is_none() && has_gap(drive)) => Contents::CannotRead,
        _ if volumes.iter().flatten().any(|inside| !inside.names.is_empty()) => Contents::HasFiles,
        _ => Contents::Empty,
    };
    // A volume that can't be read is not a no. The person is told and has to type the word.
    let important = volumes.iter().flatten().any(|inside| inside.important).into();
    Ok(Look { volumes, contents, important, marker })
}

/// The marker, if the stick has exactly the partitions that belong to it.
fn ours(volumes: &[Volume], inside: &[Option<Inside>]) -> Option<Marker> {
    let mut markers = inside.iter().zip(volumes).filter_map(|(inside, volume)| Some((inside.as_ref()?.marker.as_ref()?, volume)));
    let (Some((marker, first)), None) = (markers.next(), markers.next()) else { return None };
    has_only_ours(volumes, first, marker).then(|| marker.clone())
}

/// There is nothing beside `first` but the second partition that the marker names.
pub(crate) fn has_only_ours(volumes: &[Volume], first: &Volume, marker: &Marker) -> bool {
    let others: Vec<Option<&str>> =
        volumes.iter().filter(|volume| volume.object != first.object).map(|volume| volume.part.as_ref().map(|part| part.uuid.as_str())).collect();
    others == marker.area.as_deref().map(Some).into_iter().collect::<Vec<_>>()
}

fn look_into(drives: &dyn Drives, volume: &Volume) -> Result<Option<Inside>, DriveError> {
    if volume.usage != "filesystem" || !volume.can_mount || volume.ignored {
        return Ok(None);
    }
    let partition = volume.part.as_ref().map_or("", |part| part.uuid.as_str());
    if let Some(folder) = volume.mounts.first() {
        return Ok(read_folder(folder, partition).ok());
    }
    if !SAFE_TO_MOUNT.contains(&volume.kind.as_str()) {
        return Ok(None);
    }
    match drives.mount(&volume.object, true) {
        Ok(mounted) => {
            let inside = read_folder(&mounted.folder, partition).ok();
            unmount_ours(drives, &volume.object)?;
            Ok(inside)
        }
        // Also if it is not allowed: then the person is told that nobody could look.
        Err(DriveError::Gone) => Err(DriveError::Gone),
        Err(_) => Ok(None),
    }
}

fn read_folder(folder: &Path, partition: &str) -> io::Result<Inside> {
    let all = names(folder)?;
    let mut shown: Vec<&String> =
        all.iter().filter(|name| !SYSTEM_ITEMS.iter().any(|item| item.eq_ignore_ascii_case(name))).collect();
    shown.sort();
    let marker = marker_text(folder);
    // An installed macOS has its programs in a folder, never beside it.
    let installer = all.iter().any(|name| {
        let name = name.to_ascii_lowercase();
        name.ends_with(".app") && (name.starts_with("install macos ") || name.starts_with("install os x "))
    });
    Ok(Inside {
        more: shown.len().saturating_sub(SHOWN_NAMES),
        names: shown.into_iter().take(SHOWN_NAMES).map(|name| clean(name)).collect(),
        used: used_bytes(folder),
        files: fingerprint(folder),
        important: IMPORTANT.iter().filter(|all| !installer || **all != MAC_SYSTEM).any(|all| all.iter().all(|path| has_folder(folder, path))),
        marker: marker.and_then(|bytes| Marker::read(&bytes, partition)),
    })
}

/// Paths and sizes of the files, up to [`FILES_MAX`] of them so that a full stick does not take long.
/// Nothing of it can be read back.
fn fingerprint(root: &Path) -> [u8; 32] {
    let mut lines = Vec::new();
    let mut open = vec![root.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if folder == root && SYSTEM_ITEMS.iter().any(|item| name.eq_ignore_ascii_case(item)) {
                continue;
            }
            let Ok(data) = fs::symlink_metadata(entry.path()) else { continue };
            lines.push(format!("{:?}", (entry.path().strip_prefix(root).ok(), data.is_file().then_some(data.len()))));
            if data.is_dir() {
                open.push(entry.path());
            }
        }
        if lines.len() >= FILES_MAX {
            break;
        }
    }
    lines.sort_unstable();
    Sha256::digest(lines.join("\n")).into()
}

/// Under its second name only if writing it was cut short: see `Stick::write_marker`.
fn marker_text(folder: &Path) -> Option<Vec<u8>> {
    let mut places = [MARKER, MARKER_NEW].into_iter().map(|name| folder.join(name));
    let place = places.find(|place| fs::symlink_metadata(place).is_ok())?;
    let fits = fs::symlink_metadata(&place).is_ok_and(|data| data.is_file() && data.len() <= MARKER_MAX);
    if fits { fs::read(place).ok() } else { None }
}

fn names(folder: &Path) -> io::Result<Vec<String>> {
    fs::read_dir(folder)?.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned())).collect()
}

/// Without case, because Windows does the same.
fn has_folder(folder: &Path, path: &str) -> bool {
    let mut at = folder.to_owned();
    for part in path.split('/') {
        let found = names(&at).ok().and_then(|names| names.into_iter().find(|name| name.eq_ignore_ascii_case(part)));
        let Some(name) = found else { return false };
        at.push(name);
        if !fs::symlink_metadata(&at).is_ok_and(|data| data.is_dir()) {
            return false;
        }
    }
    true
}

/// There is space that belongs to no partition. Something could be hidden there.
fn has_gap(drive: &Drive) -> bool {
    let mut parts: Vec<(u64, u64)> = drive
        .volumes
        .iter()
        .filter_map(|volume| volume.part.as_ref())
        .filter(|part| !part.container)
        .map(|part| (part.offset, part.offset.saturating_add(part.size)))
        .collect();
    if parts.is_empty() {
        // One file system on the whole disk.
        return false;
    }
    parts.sort_unstable();
    parts.push((drive.identity.hardware.size, u64::MAX));
    let mut end = 0;
    parts.into_iter().any(|(start, next)| {
        let gap = start.saturating_sub(end);
        end = next.max(end);
        gap > NORMAL_GAP
    })
}
