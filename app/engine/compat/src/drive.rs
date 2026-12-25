//! Drives (spec 02, step 4, with 00 B04, B11, B12 and C15).
//!
//! Three things can be wrong with a drive: macOS cannot use it, it sits behind a BIOS
//! setting that hides it, or it is too small. They have different ways out, so they stay
//! apart.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use hackbook_data::{HardwareData, PciGroup};
use hackbook_types::{
    ChildKind, Consent, DeviceKey, Drive, Evidence, HardwareProfile, HwId, MacRelease, Need, PciId, Stability,
    StorageController, StorageMode, SupportCell, SupportMap, Tri,
};

use crate::cells::{Cells, ALL, KX, NS, NX};
use crate::pc::{self, Index};

/// The hard limit for an installation (08, S07). Drives of 60 GB have a little more than this.
const MIN_BYTES: u64 = 60_000_000_000;
/// Below this, macOS fits but updates soon fail.
const COMFORTABLE_BYTES: u64 = 120_000_000_000;

/// Linux gives drives behind Intel VMD address segments from here up.
const VMD_SEGMENTS: u32 = 0x10000;

/// The numbers of the SK hynix PC711, BC711 and PC611, which stop macOS up to 15 without a driver of their
/// own. The Gold P31 has the first one too. The driver starts with Big Sur, and macOS 26 knows them itself.
const SK_HYNIX: [PciId; 2] = [PciId::new(0x1c5c, 0x174a), PciId::new(0x1c5c, 0x1639)];
const INTEL_600P: PciId = PciId::new(0x8086, 0xf1a5);

/// Which setting hides drives from macOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Hider {
    Vmd,
    /// Intel, or RAID of which only the drives tell.
    Raid,
    AmdRaid,
}

/// One drive and the result of the rules.
pub(crate) struct DriveView {
    pub key: DeviceKey,
    pub name: String,
    /// Empty: macOS cannot use it.
    pub cells: SupportMap,
    /// macOS starts every NVMe drive it finds. This one can crash it, target or not.
    pub dangerous: bool,
    /// Our ACPI table can keep macOS away from it, because it is an NVMe drive that stands alone.
    /// Whether its place in the tables of the PC allows that comes out while building.
    pub can_hide: bool,
    /// Stops every macOS before Big Sur, target or not, unless we keep macOS away from it.
    pub stops_older: bool,
    /// We could not tell a good drive from a bad one with the same id.
    pub unchecked: bool,
    /// It is or may be behind VMD or RAID, and the scan shows its name but not its id. A bad
    /// drive could be among those, so nobody may read this as a yes.
    pub name_only: bool,
    /// Its SATA controller may have no driver from Big Sur on. Then the installer shows no drive.
    pub may_not_show: bool,
    pub external: Tri,
    pub too_small: Tri,
    pub tight: bool,
    /// Behind VMD or RAID.
    pub hidden: Tri,
    /// `hidden` is unknown, but the drive shows up by itself, or nothing in this PC is known to
    /// hide drives. Then the user gets a question instead of a no.
    pub mode_open: bool,
    /// Model and size are both known, so that the user can recognise it later.
    pub identified: bool,
    pub notes: Vec<&'static str>,
    /// A controller of a drive that the scan did not list. It cannot be a target.
    pub listed: bool,
}

impl DriveView {
    /// An ordinary drive that is not in this PC. Only for questions that have nothing to do with
    /// the drive, when no drive of the PC could take macOS.
    pub fn stand_in() -> DriveView {
        DriveView {
            key: DeviceKey::numbered(ChildKind::Drive, u16::MAX),
            name: String::new(),
            cells: Cells::new("02.D6", Evidence::Uncertain, &[(ALL, NS)]).0,
            dangerous: false,
            can_hide: false,
            stops_older: false,
            unchecked: false,
            name_only: false,
            may_not_show: false,
            external: Tri::No,
            too_small: Tri::No,
            tight: false,
            hidden: Tri::No,
            mode_open: false,
            identified: false,
            notes: Vec::new(),
            listed: false,
        }
    }

    pub fn cell(&self, release: MacRelease) -> Option<&SupportCell> {
        self.cells.get(&release)
    }

    /// It could take macOS if the user chose it, apart from the question of the case.
    pub fn usable(&self) -> bool {
        self.listed && !self.cells.is_empty() && !self.too_small.is_yes() && self.reachable()
    }

    /// False if it is hidden and not recognisable: the user could erase the wrong drive later.
    pub fn reachable(&self) -> bool {
        self.hidden.is_no() || (self.hidden.is_yes() && self.identified) || self.mode_open
    }

    /// Spec 02, 4.3: an external drive counts only after the user asked for it.
    pub fn candidate(&self) -> bool {
        self.usable() && !self.external.is_yes()
    }

    pub fn risky(&self) -> bool {
        self.cells.values().any(|cell| cell.stability == Stability::Experimental)
            || self.notes.contains(&"compat.drive.intel600p")
    }

    /// What the user has to agree to before this drive is used.
    pub fn consents(&self) -> Vec<Consent> {
        let mut consents = Vec::new();
        // Unknown counts too: a drive outside the case can be unplugged by accident.
        if !self.external.is_no() {
            consents.push(Consent::ExternalDrive);
        }
        if self.risky() {
            consents.push(Consent::RiskyDrive);
        }
        if !self.hidden.is_no() {
            consents.push(Consent::DriveModeChange);
        }
        consents
    }
}

pub(crate) struct Storage {
    /// Lowest PCI path first.
    pub drives: Vec<DriveView>,
    /// Settings that hide drives, with their controllers.
    pub hiders: Vec<(Hider, DeviceKey)>,
}

impl Storage {
    pub fn drive(&self, key: &DeviceKey) -> Option<&DriveView> {
        self.drives.iter().find(|view| view.listed && &view.key == key)
    }

    pub fn candidates(&self) -> impl Iterator<Item = &DriveView> {
        self.drives.iter().filter(|view| view.candidate())
    }

    /// The best cell of any drive that could take this release.
    pub fn best(&self, release: MacRelease) -> Option<&SupportCell> {
        let cells = self.candidates().filter_map(|view| view.cell(release));
        cells.min_by_key(|cell| (cell.stability, cell.path, Reverse(cell.evidence)))
    }

    /// Every drive that could take this release may be missing in its installer.
    pub fn may_show_none(&self, release: MacRelease) -> bool {
        let mut drives = self.candidates().filter(|view| view.cell(release).is_some()).peekable();
        release >= MacRelease::BigSur && drives.peek().is_some() && drives.all(|view| view.may_not_show)
    }
}

/// Whether the setting that hides drives is on somewhere in this PC.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hiding {
    Yes,
    /// Nothing hides drives as far as we see, but how some controller works is not known.
    Open,
    No,
}

pub(crate) fn check(profile: &HardwareProfile, data: &HardwareData, index: &Index) -> Storage {
    let mut hiders: Vec<_> = profile.storage.iter().filter_map(|c| Some((hider(c, data)?, c.key.clone()))).collect();
    // VMD is also a device of its own, and it can be there when no drive is listed.
    for function in &profile.pci {
        if let Some(hider) = hider_by_id(function.id, data) {
            hiders.push((hider, function.key.clone()));
        }
    }
    if hiders.is_empty() {
        // The scan is sure about a drive, but not about the chip that hides it.
        let drives = profile.drives.iter().filter(|drive| drive.behind_vmd_or_raid.is_yes());
        hiders.extend(drives.map(|drive| (Hider::Raid, drive.controller.as_ref().unwrap_or(&drive.key).clone())));
    }
    hiders.sort();
    hiders.dedup_by(|a, b| a.1 == b.1);

    let all_clear = !profile.storage.is_empty() && !profile.storage.iter().any(|c| mode_not_clear(c.mode));
    let hiding = match (hiders.is_empty(), all_clear) {
        (false, _) => Hiding::Yes,
        (true, false) => Hiding::Open,
        (true, true) => Hiding::No,
    };
    let mut drives: Vec<_> = profile.drives.iter().map(|drive| look_at(index, drive, data, hiding)).collect();
    // An NVMe controller without a drive in the list is still a drive that macOS would start.
    let used: BTreeSet<_> = profile.drives.iter().filter_map(|drive| drive.controller.as_ref()).collect();
    let alone = |c: &&StorageController| c.mode == StorageMode::Nvme && !used.contains(&c.key);
    for controller in profile.storage.iter().filter(alone) {
        let drive =
            Drive { controller: Some(controller.key.clone()), ..Drive::new(controller.key.clone(), &controller.name) };
        drives.push(DriveView { listed: false, ..look_at(index, &drive, data, hiding) });
    }
    if drives.iter().any(|view| view.stops_older && !view.can_hide && !view.external.is_yes()) {
        for view in &mut drives {
            view.cells.retain(|release, _| *release >= MacRelease::BigSur);
        }
    }
    drives.sort_by_cached_key(|view| (index.place(&view.key), view.name.clone()));
    drives.dedup_by(|a, b| a.key == b.key);
    Storage { drives, hiders }
}

fn hider_by_id(id: PciId, data: &HardwareData) -> Option<Hider> {
    let groups =
        [(PciGroup::IntelVmd, Hider::Vmd), (PciGroup::IntelRaid, Hider::Raid), (PciGroup::AmdRaid, Hider::AmdRaid)];
    groups.into_iter().find(|(group, _)| data.pci_in(*group, id)).map(|(_, hider)| hider)
}

fn hider(controller: &StorageController, data: &HardwareData) -> Option<Hider> {
    match controller.mode {
        StorageMode::Vmd => Some(Hider::Vmd),
        StorageMode::RaidRst => Some(Hider::Raid),
        _ => controller
            .id
            .and_then(|id| hider_by_id(id, data))
            // A SATA controller that swallows NVMe drives is the same BIOS setting as RAID.
            .or_else(|| controller.hides_nvme.tri().is_yes().then_some(Hider::Raid)),
    }
}

/// Without a class code, a RAID controller looks like any other one.
fn mode_not_clear(mode: StorageMode) -> bool {
    matches!(mode, StorageMode::Other | StorageMode::Sas)
}

/// Whether the drive is behind VMD or RAID. The second value is true if that is unknown, but
/// worth a question (see [`DriveView::mode_open`]).
fn hidden(index: &Index, drive: &Drive, data: &HardwareData, hiding: Hiding) -> (Tri, bool) {
    if !drive.behind_vmd_or_raid.is_unknown() {
        return (drive.behind_vmd_or_raid, false);
    }
    let not_linked = match hiding {
        // We cannot tell which drives it hides.
        Hiding::Yes => (Tri::Unknown, false),
        Hiding::Open => (Tri::Unknown, true),
        Hiding::No => (Tri::No, false),
    };
    let Some(key) = &drive.controller else { return not_linked };
    let segment = index.pci(key).and_then(|function| function.address).map(|address| address.segment);
    if segment.is_some_and(|segment| segment >= VMD_SEGMENTS) {
        return (Tri::Yes, false);
    }
    match index.storage(key) {
        Some(controller) => {
            // Its own SATA drives stay visible; only NVMe drives behind it do not.
            let raid = controller.id.is_some_and(|id| hider_by_id(id, data).is_some());
            let own_sata = controller.mode == StorageMode::Ahci && !raid;
            if !own_sata && hider(controller, data).is_some() {
                (Tri::Yes, false)
            } else if mode_not_clear(controller.mode)
                // Linux shows a drive behind VMD as if it were alone.
                || (controller.mode == StorageMode::Nvme && hiding == Hiding::Yes)
            {
                (Tri::Unknown, true)
            } else {
                (Tri::No, false)
            }
        }
        None if index.is_usb(key) => (Tri::No, false),
        None => not_linked,
    }
}

fn look_at(index: &Index, drive: &Drive, data: &HardwareData, hiding: Hiding) -> DriveView {
    let controller = drive.controller.as_ref().and_then(|key| index.storage(key));
    let mode = controller.map(|c| c.mode).unwrap_or_default();
    let on_usb = drive.controller.as_ref().is_some_and(|key| index.is_usb(key));
    // An NVMe drive is its own PCI device, and that is also its controller.
    let id = drive.pci.or_else(|| controller.filter(|c| c.mode == StorageMode::Nvme).and_then(|c| c.id));
    let subsystem = drive.subsystem.or_else(|| {
        let key = drive.controller.as_ref().filter(|_| mode == StorageMode::Nvme)?;
        index.pci(key)?.subsystem
    });
    let model = drive.model.trim();
    let upper = model.to_ascii_uppercase();
    let has = |words: &[&str]| words.iter().any(|word| upper.contains(word));

    let (hidden, mode_open) = hidden(index, drive, data, hiding);

    // The id decides. Without one, the name may still say that it is a bad drive. In a USB case,
    // macOS talks to the case and not to the drive.
    let listed_bad = match id {
        Some(id) => data.nvme_unsupported(id, subsystem),
        None if on_usb => Tri::No,
        None => data.nvme_unsupported_name(model),
    };
    let sk_hynix = !listed_bad.is_no() && id.or_else(|| data.nvme_named(model).filter(|_| !on_usb)).is_some_and(|id| SK_HYNIX.contains(&id));
    let (mut dangerous, mut unchecked, mut name_only) = (false, false, false);
    let mut notes = Vec::new();
    let cells = if matches!(mode, StorageMode::Emmc | StorageMode::SdCard) {
        Cells::none()
    } else if sk_hynix {
        Cells::new("04.STO-4", Evidence::Uncertain, &[(20..=24, KX), (25..=25, NX)]).need(20..=24, Need::SkHynixDrive)
    } else if listed_bad.is_yes() {
        dangerous = true;
        Cells::none()
    } else if !on_usb && has(&["PM981", "PM991", "MZVLB", "MZVLQ"]) {
        Cells::new("02.D5", Evidence::Uncertain, &[(17..=17, NX), (18..=25, KX)]).need(18..=25, Need::NvmeFix)
    } else if listed_bad.is_unknown() && !has(&["970 EVO", "970 PRO"]) {
        // Good and bad drives share this id, and the detail that tells them apart is missing.
        unchecked = true;
        Cells::new("02.D4", Evidence::Uncertain, &[(ALL, NX)])
    } else {
        name_only = id.is_none() && !hidden.is_no();
        // The rule is about NVMe, SATA and USB. Other controllers are our own guess.
        let sure = !name_only && (on_usb || id.is_some() || matches!(mode, StorageMode::Nvme | StorageMode::Ahci));
        Cells::new("02.D6", if sure { Evidence::Verified } else { Evidence::Uncertain }, &[(ALL, NS)])
    };
    // The list also has ids of RAID mode, where another text is right (04, STO-2 and STO-3).
    let sata = controller.filter(|c| matches!(c.mode, StorageMode::Ahci | StorageMode::Other)).and_then(|c| c.id);
    let may_not_show = !cells.0.is_empty()
        && !hidden.is_yes()
        && sata.is_some_and(|id| data.pci_in(PciGroup::SataCtlna, id) && hider_by_id(id, data).is_none());
    let cells = if may_not_show {
        cells.at_most(20..=25, Evidence::Uncertain).rule(20..=25, "04.STO-2")
    } else {
        cells
    };
    if !on_usb && has(&["970 EVO PLUS"]) {
        notes.push("compat.drive.samsung970");
    }
    if id == Some(INTEL_600P) {
        notes.push("compat.drive.intel600p");
    }

    DriveView {
        key: drive.key.clone(),
        name: pc::name(model, id.map(HwId::Pci)),
        cells: cells.0,
        dangerous,
        can_hide: mode == StorageMode::Nvme && hidden.is_no() && drive.controller.as_ref().is_some_and(|key| index.pci(key).is_some()),
        stops_older: sk_hynix,
        unchecked,
        name_only,
        may_not_show,
        external: if on_usb && drive.external.is_unknown() { Tri::Yes } else { drive.external },
        too_small: drive.bytes.map(|bytes| bytes < MIN_BYTES).into(),
        tight: drive.bytes.is_some_and(|bytes| (MIN_BYTES..COMFORTABLE_BYTES).contains(&bytes)),
        hidden,
        mode_open,
        identified: !model.is_empty() && drive.bytes.is_some_and(|bytes| bytes > 0),
        notes,
        listed: true,
    }
}
