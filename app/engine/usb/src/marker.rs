//! The file in the root of a stick that says that we made it. No serial numbers, and
//! nothing about the PC or the person.

use std::collections::BTreeMap;

use hackbook_build::BuildInfo;
use hackbook_types::{MacRelease, Sha256Hash};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::load::StickFile;

pub(crate) const MARKER: &str = "hackbook-usb.json";
/// The marker is written under this name first, so that there is always one that is whole.
pub(crate) const MARKER_NEW: &str = "hackbook-usb.new";
pub(crate) const MARKER_MAX: u64 = 64 << 10;
const FORMAT: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MarkerState {
    /// The files are being written.
    Incomplete,
    Complete,
    /// The folder `EFI` and the guide are being replaced.
    Updating,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Marker {
    pub format: u32,
    pub state: MarkerState,
    pub build_id: String,
    pub app_version: String,
    pub release: MacRelease,
    /// The id of the partition. A copy of this file on another stick does not count.
    pub partition: String,
    /// The id of the second partition, if the whole installer of macOS is on the stick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    /// The installer in there has Apple's signature. Up to Hackbook 1.3.0 it did not, and macOS says that such an
    /// installer is damaged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signed: bool,
    /// The hash of the folder `EFI` as we wrote it. If it is another one now, the person has
    /// changed something in there.
    pub efi_hash: Sha256Hash,
    /// Only while updating.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<Update>,
}

/// What is needed to finish or take back an update that was interrupted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Update {
    /// The folder `EFI` as it was on the stick.
    pub before: Sha256Hash,
    /// The new one.
    pub after: Sha256Hash,
    /// The new guide. It names the drive to erase, so an old one must never stay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide: Option<Sha256Hash>,
    /// The new programs for macOS, by name. `None` if an older Hackbook began the update: it wrote them at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub programs: Option<BTreeMap<String, Sha256Hash>>,
    pub build_id: String,
    pub app_version: String,
}

impl Marker {
    pub fn new(info: &BuildInfo, partition: &str, area: Option<&str>, files: &[StickFile], state: MarkerState) -> Self {
        Marker {
            format: FORMAT,
            state,
            build_id: info.id.clone(),
            app_version: info.app_version.clone(),
            release: info.release,
            partition: partition.to_owned(),
            area: area.map(str::to_owned),
            signed: area.is_some(),
            efi_hash: efi_hash(files),
            update: None,
        }
    }

    pub fn text(&self) -> Vec<u8> {
        // Can't fail: the type has only texts, numbers and names.
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    /// Ours, and made for this partition.
    pub fn read(bytes: &[u8], partition: &str) -> Option<Marker> {
        let marker: Marker = serde_json::from_slice(bytes).ok()?;
        (marker.format == FORMAT && !partition.is_empty() && marker.partition == partition).then_some(marker)
    }
}

pub(crate) fn efi_hash(files: &[StickFile]) -> Sha256Hash {
    tree_hash(files.iter().filter(|file| file.is_efi()).map(StickFile::facts))
}

/// In the form of 07, rule C6. The order of `files` makes no difference.
pub(crate) fn tree_hash(files: impl Iterator<Item = (String, u64, Sha256Hash)>) -> Sha256Hash {
    let mut lines: Vec<String> = files.map(|(path, size, hash)| format!("{path}\0{size}\0{hash}\n")).collect();
    lines.sort();
    Sha256Hash(Sha256::digest(lines.concat()).into())
}
