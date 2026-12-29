//! The drives that macOS could go on.

use crate::pc::{mac, Pc};
use crate::report::{Drive, Note, StorageMode};
use crate::rows::note;
use crate::versions::Release;
use hackbook_types::{Origin, Tri};
use std::collections::BTreeMap;

/// Its text says that it is about Big Sur and newer.
pub(crate) const MAY_NOT_SHOW: &str = "compat.driveMayNotShow";

pub(crate) fn may_not_show_in(release: Release) -> bool {
    release >= Release::BigSur
}

/// Warnings about one drive, the most important first. What a question asks later is not here.
const WARNINGS: [&str; 8] = [
    "compat.driveNotFullyRead",
    "compat.driveModeSeen",
    MAY_NOT_SHOW,
    "compat.driveUnchecked",
    "compat.drive.intel600p",
    "compat.driveRisky",
    "compat.driveTight",
    "compat.driveSizeNotKnown",
];

pub(crate) fn size(drive: &hackbook_types::Drive) -> String {
    match drive.decimal_gb() {
        None => "size not known".into(),
        Some(gb) if gb >= 1000 && gb % 1000 < 100 => format!("{} TB", gb / 1000),
        Some(gb) if gb >= 1000 => format!("{:.1} TB", gb as f64 / 1000.0),
        Some(gb) => format!("{gb} GB"),
    }
}

pub(crate) fn name(drive: &hackbook_types::Drive) -> String {
    if drive.model.trim().is_empty() { "Drive without a name".into() } else { drive.model.clone() }
}

/// "Windows and Linux"
pub(crate) fn names<T: AsRef<str>>(systems: &[T]) -> String {
    match systems {
        [] => String::new(),
        [one] => one.as_ref().to_owned(),
        [all @ .., last] => format!("{} and {}", all.iter().map(AsRef::as_ref).collect::<Vec<_>>().join(", "), last.as_ref()),
    }
}

pub(crate) const WINDOWS: &str = "Windows";
pub(crate) const LINUX: &str = "Linux";

/// A drive with only files of Linux has no start area.
fn has_linux(drive: &hackbook_types::Drive) -> bool {
    drive.holds_linux == Tri::Yes && drive.has_start_area == Tri::Yes
}

impl Pc {
    /// What is known to be on this drive, without the system that runs now: that one has words of its own.
    pub(crate) fn systems_on(&self, drive: &hackbook_types::Drive) -> Vec<&'static str> {
        let runs = |origin| drive.holds_running_os == Tri::Yes && self.profile().collection.origin == origin;
        let mut systems = Vec::new();
        if drive.holds_windows == Tri::Yes && !runs(Origin::LiveWindows) {
            systems.push(WINDOWS);
        }
        if has_linux(drive) && !runs(Origin::LiveLinux) {
            systems.push(LINUX);
        }
        systems
    }

    /// A system of another drive that has no start area there, while this one has one. Its installer has put the start
    /// files here, and they go when this drive is erased.
    pub(crate) fn starts_from(&self, drive: &hackbook_types::Drive) -> Vec<&'static str> {
        if drive.has_start_area != Tri::Yes || drive.external == Tri::Yes {
            return Vec::new();
        }
        let others = || self.profile().drives.iter().filter(|d| d.key != drive.key && d.has_start_area == Tri::No && d.external != Tri::Yes);
        let mut systems = Vec::new();
        if others().any(|d| d.holds_windows == Tri::Yes) {
            systems.push(WINDOWS);
        }
        // Linux often has a drive with only files, so this needs the one that runs now.
        if self.profile().collection.origin == Origin::LiveLinux && others().any(|d| d.holds_running_os == Tri::Yes) {
            systems.push(LINUX);
        }
        systems
    }

    /// The drives that at least one version can use.
    pub(crate) fn usable(&self) -> Vec<&hackbook_types::Drive> {
        let works = |d: &&hackbook_types::Drive| Release::PREFERRED.into_iter().any(|r| self.goes_on(r, d));
        self.profile().drives.iter().filter(works).collect()
    }

    /// The engine names all drives of a warning in one text. Beside a drive it speaks only of this one.
    /// `release` is the version that would go on the drive.
    pub(crate) fn drive_note(&self, drive: &hackbook_types::Drive, release: Option<Release>) -> Option<Note> {
        let fits = |key: &str| key != MAY_NOT_SHOW || release.is_none_or(may_not_show_in);
        let about = |key: &&str| self.compat.warnings.iter().find(|w| fits(key) && w.key.as_str() == *key && w.devices.contains(&drive.key));
        let warning = WARNINGS.iter().find_map(about)?;
        let mut q = self.says(&warning.clone().with("drives", name(drive)), release);
        if let Some(older) = self.way_out(drive).filter(|_| warning.key.as_str() == MAY_NOT_SHOW) {
            q.body += &format!(" macOS {} should see it, but Apple does not update that version any more.", older.name());
        }
        // Here the person could stand in the installer without a drive to choose.
        Some(Note { caution: warning.key.as_str() == MAY_NOT_SHOW, ..note(q) })
    }

    /// Also if something more important is said beside the drive.
    pub(crate) fn may_not_show(&self, drive: &hackbook_types::Drive, release: Release) -> bool {
        may_not_show_in(release) && self.compat.warnings.iter().any(|w| w.key.as_str() == MAY_NOT_SHOW && w.devices.contains(&drive.key))
    }

    /// The newest version from before the drivers were removed, if it can go on this drive.
    fn way_out(&self, drive: &hackbook_types::Drive) -> Option<Release> {
        let older = Release::PREFERRED.into_iter().filter(|r| !may_not_show_in(*r) && self.goes_on(*r, drive));
        older.max()
    }

    fn goes_on(&self, release: Release, drive: &hackbook_types::Drive) -> bool {
        self.can_make(release).is_some() && self.plan(mac(release), &drive.key).is_ok()
    }

    /// What to know about each drive before this version goes on it. The keys are the ids of the drives.
    pub(crate) fn drive_notes(&self, release: Release) -> BTreeMap<String, Note> {
        self.usable().into_iter().filter_map(|d| Some((d.key.as_str().to_owned(), self.drive_note(d, Some(release))?))).collect()
    }

    pub(crate) fn drives(&self, main: Option<Release>) -> Vec<Drive> {
        let drive = |d: &hackbook_types::Drive| Drive {
            id: d.key.as_str().into(),
            name: name(d),
            size: size(d),
            has_windows: d.holds_windows == Tri::Yes,
            // The scan does not look at files, so no drive is ever called empty.
            empty: false,
            running: d.holds_running_os == Tri::Yes,
            in_use: d.in_use == Tri::Yes,
            unsure: d.holds_windows == Tri::Unknown || d.holds_running_os == Tri::Unknown,
            systems: self.systems_on(d).into_iter().map(Into::into).collect(),
            starts: self.starts_from(d).into_iter().map(Into::into).collect(),
            note: self.drive_note(d, main),
        };
        self.usable().into_iter().map(drive).collect()
    }

    /// RAID only when it was seen on every drive that could be used, not when the scan could not tell.
    pub(crate) fn storage(&self, main: Option<Release>) -> StorageMode {
        let usable = self.usable();
        let change = |d: &&hackbook_types::Drive| d.behind_vmd_or_raid == Tri::Yes && main.and_then(|r| self.plan(mac(r), &d.key).ok()).is_some_and(|(p, _)| p.pending_drive_mode_change);
        if !usable.is_empty() && usable.iter().all(change) { StorageMode::Raid } else { StorageMode::Ahci }
    }
}
