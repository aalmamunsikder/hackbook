//! The small start areas (EFI) of the drives, where OpenCore is. macOS hides those of the drives inside the PC and opens
//! one only for somebody who may change the computer, so macOS itself asks for the password. Hackbook never sees it.

use super::{read, Drive, Programs};
use plist::Value as Plist;
use std::path::PathBuf;

/// One partition that can hold startup files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Area {
    /// `disk0s1`. Another one after the next start.
    pub partition: String,
    /// Stays the same.
    pub uuid: String,
    pub drive: Drive,
    /// Where it is open now: `/Volumes/EFI`.
    pub folder: Option<PathBuf>,
    /// The running macOS is on the same drive.
    pub home: bool,
    /// OpenCore was started from here.
    pub started: bool,
}

/// The best ones first: where OpenCore was started from, then the drive of macOS, then the others.
pub fn areas(programs: &dyn Programs) -> Vec<Area> {
    let info = |id: &str| programs.ask("/usr/sbin/diskutil", &["info", "-plist", id]);
    let Some(list) = programs.ask("/usr/sbin/diskutil", &["list", "-plist"]) else { return Vec::new() };
    let home = info("/").and_then(|bytes| read::home_partition(&bytes)).and_then(|partition| read::whole_disk(&partition));
    let started = super::started_from(programs);
    let mut found: Vec<Area> = read::partitions(&list).into_iter().filter_map(|part| {
        let disk = read::whole_disk(&part.id)?;
        let open = part.folder.as_ref().is_some_and(|folder| folder.join("EFI/OC").is_dir());
        if !part.efi && !open {
            return None;
        }
        let drive = read::drive(&info(&disk)?)?;
        Some(Area { home: home.as_ref() == Some(&disk), started: started.as_ref().is_some_and(|uuid| uuid.eq_ignore_ascii_case(&part.uuid)), partition: part.id, uuid: part.uuid, folder: part.folder, drive })
    }).collect();
    found.sort_by_key(|area| (!area.started, !area.home, area.drive.usb));
    found
}

/// Opens it. macOS asks for the password in its own window, and that can take as long as the person needs. `None` if
/// the person has said no, or it did not work.
pub fn open(programs: &dyn Programs, partition: &str) -> Option<PathBuf> {
    // It becomes a part of a command.
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let (disk, part) = partition.strip_prefix("disk")?.split_once('s')?;
    if !digits(disk) || !digits(part) {
        return None;
    }
    let script = format!("do shell script \"/usr/sbin/diskutil mount {partition}\" with prompt \"Hackbook wants to open the startup files of this PC.\" with administrator privileges");
    programs.ask_person("/usr/bin/osascript", &["-e", &script])?;
    folder(programs, partition)
}

/// Where a partition is open.
pub fn folder(programs: &dyn Programs, partition: &str) -> Option<PathBuf> {
    let info = programs.ask("/usr/sbin/diskutil", &["info", "-plist", partition])?;
    let info = Plist::from_reader_xml(&info[..]).ok()?.into_dictionary()?;
    info.get("MountPoint").and_then(Plist::as_string).filter(|place| place.starts_with('/') && place.len() > 1).map(PathBuf::from)
}

/// Hides it again, as it was before. Nothing depends on it: macOS does the same at the next start.
pub fn close(programs: &dyn Programs, partition: &str) {
    let _ = programs.ask("/usr/sbin/diskutil", &["unmount", partition]);
}
