//! All facts about one PC, worked out once. The report and the plan both start here, so
//! they cannot disagree.

use hackbook_data::HardwareData;
use hackbook_types::{
    AudioDevice, AudioRole, BluetoothDevice, DeviceKey, Evidence, FeatureMatrix, FeatureState, GpuPlan,
    HardwareProfile, MacRelease, NetKind, NetworkDevice, Offer, PeripheralDevice, PeripheralKind,
    PlatformFacts, ReleaseStatus, Stability, SupportCell, SupportPath,
};

use crate::cpu::{self, Processor};
use crate::drive::{self, Hider, Storage};
use crate::gpu::{self, GpuView, Panel};
use crate::network::{self, NetView};
use crate::parts::{self, Look};
use crate::pc::{self, Screen};
use crate::CompatError;

pub(crate) struct Analysis<'a> {
    pub profile: &'a HardwareProfile,
    pub data: &'a HardwareData,
    pub screen: Screen,
    /// Nothing says whether this is a laptop or a desktop.
    pub shape_guessed: bool,
    pub cpu: Processor,
    pub gpus: Vec<GpuView<'a>>,
    pub panel: Option<Panel>,
    pub storage: Storage,
    // Each list is sorted by PCI path, so the order in the profile does not matter.
    pub network: Vec<(&'a NetworkDevice, NetView)>,
    pub audio: Vec<(&'a AudioDevice, Look)>,
    pub bluetooth: Vec<(&'a BluetoothDevice, Look)>,
    pub other: Vec<(&'a PeripheralDevice, Look)>,
}

fn sorted<'a, T>(index: &pc::Index, list: &'a [T], key: impl Fn(&T) -> &DeviceKey) -> Vec<&'a T> {
    let mut list: Vec<&T> = list.iter().collect();
    list.sort_by_cached_key(|device| index.place(key(device)));
    list.dedup_by(|a, b| key(a) == key(b));
    list
}

impl<'a> Analysis<'a> {
    pub fn new(profile: &'a HardwareProfile, data: &'a HardwareData) -> Result<Self, CompatError> {
        let empty = [
            ("releases", MacRelease::ALL.iter().any(|release| !data.releases.contains_key(release))),
            ("gpus", data.gpus.exact.is_empty() && data.gpus.prefixes.is_empty()),
            ("pci_groups", data.pci_groups.is_empty()),
            ("usb_groups", data.usb_groups.is_empty()),
            ("unsupported_nvme", data.unsupported_nvme.is_empty()),
            ("codecs", data.codecs.is_empty()),
            ("network", data.network.is_empty()),
        ];
        if let Some((table, _)) = empty.into_iter().find(|(_, empty)| *empty) {
            return Err(CompatError::DataMissing { table });
        }

        let (screen, shape_guessed) = pc::screen(profile);
        let index = pc::Index::new(profile);
        let gpus = gpu::view(profile, data, screen, &index);
        let panel = gpu::panel(profile, &gpus, screen);
        let network = sorted(&index, &profile.network, |d| &d.key);
        let audio = sorted(&index, &profile.audio, |d| &d.key);
        let bluetooth = sorted(&index, &profile.bluetooth, |d| &d.key);
        let other = sorted(&index, &profile.other, |d| &d.key);
        Ok(Analysis {
            profile,
            data,
            screen,
            shape_guessed,
            cpu: cpu::check(profile),
            gpus,
            panel,
            storage: drive::check(profile, data, &index),
            network: network.into_iter().map(|d| (d, network::check(d, data))).collect(),
            audio: audio.into_iter().map(|d| (d, parts::audio(d, data))).collect(),
            bluetooth: bluetooth.into_iter().map(|d| (d, parts::bluetooth(d, data))).collect(),
            other: other.into_iter().map(|d| (d, parts::peripheral(d, data))).collect(),
        })
    }

    pub fn gpu(&self, key: &DeviceKey) -> Option<&GpuView<'a>> {
        self.gpus.iter().find(|view| view.key() == key)
    }

    pub fn gpu_name(&self, key: &DeviceKey) -> String {
        match self.gpu(key) {
            Some(view) => view.name(),
            None => pc::name("", None),
        }
    }

    pub fn cpu_name(&self) -> String {
        let cpu = &self.profile.cpu;
        let shown = if cpu.display_name.trim().is_empty() { &cpu.brand_raw } else { &cpu.display_name };
        if shown.trim().is_empty() { "This processor".into() } else { pc::name(shown, None) }
    }

    pub fn gpu_plan(&self, release: MacRelease, wanted: Option<&DeviceKey>) -> Option<GpuPlan> {
        let plan = |wanted| gpu::plan(&self.gpus, self.panel.as_ref(), release, wanted);
        // The person's own device, where this release can use it.
        let chosen = || self.profile.chosen_display.as_ref().filter(|_| wanted.is_none()).and_then(|chosen| plan(Some(chosen)));
        chosen().or_else(|| plan(wanted))
    }

    pub fn display_cell(&self, plan: &GpuPlan, release: MacRelease) -> Option<&SupportCell> {
        self.gpu(&plan.display)?.cell(release)
    }

    /// No drive can take macOS now, but a BIOS setting or a new scan may bring one to light.
    pub fn drives_may_appear(&self) -> bool {
        let drives = &self.storage.drives;
        // A drive that crashes macOS does not become a target, however little we know of it.
        let unseen = drives.iter().any(|drive| !drive.hidden.is_no() && !drive.identified && !drive.dangerous);
        let all_seen = drives.iter().any(|drive| drive.hidden.is_yes()) && !unseen;
        self.profile.drives.is_empty() || (!self.storage.hiders.is_empty() && !all_seen)
    }

    /// VMD or RAID is on somewhere in this PC, whether or not we know which drives it hides.
    pub fn setting_seen(&self) -> bool {
        !self.storage.hiders.is_empty()
    }

    /// The setting that hides drives. VMD comes first, because turning off RAID does not help then.
    pub fn hider(&self) -> Option<Hider> {
        self.storage.hiders.first().map(|(hider, _)| *hider)
    }

    pub fn features(&self, release: MacRelease, display: Option<&SupportCell>) -> FeatureMatrix {
        let net = |kind| {
            let devices = self.network.iter().filter(move |(device, _)| device.kind == kind);
            self.best(devices.map(|(_, view)| match (view.known, view.support.get(&release)) {
                (true, Some(support)) if support.works_in_macos.is_yes() => FeatureState::Good,
                (known, _) => state(known, view.cells.get(&release)),
            }))
        };
        let looks =
            |looks: Vec<&Look>| self.best(looks.into_iter().map(|(known, map)| state(*known, map.get(&release))));
        // Sound over a monitor cable counts only if there is nothing else.
        let not_speakers = |role| matches!(role, AudioRole::DisplayAudio | AudioRole::DspMicrophones);
        let speakers: Vec<_> = self.audio.iter().filter(|(d, _)| !not_speakers(d.role)).map(|(_, look)| look).collect();
        let screens = self.audio.iter().filter(|(d, _)| d.role == AudioRole::DisplayAudio).map(|(_, look)| look);
        FeatureMatrix {
            graphics: match display {
                // A picture that needs a driver from volunteers is no "should work".
                Some(cell) => match state(true, Some(cell)) {
                    FeatureState::Good if !gpu::standard(cell) => FeatureState::ExtraSteps,
                    state => state,
                },
                None if self.gpus.iter().all(|view| view.known) && !self.gpus.is_empty() => FeatureState::No,
                None => FeatureState::Unknown,
            },
            ethernet: net(NetKind::Ethernet),
            wifi: net(NetKind::WiFi),
            audio: looks(if speakers.is_empty() { screens.collect() } else { speakers }),
            bluetooth: looks(self.bluetooth.iter().map(|(_, look)| look).collect()),
            card_reader: looks(
                self.other.iter().filter(|(d, _)| d.kind == PeripheralKind::CardReader).map(|(_, look)| look).collect(),
            ),
        }
    }

    fn best(&self, states: impl Iterator<Item = FeatureState>) -> FeatureState {
        let rank = |state: &FeatureState| match state {
            FeatureState::Good => 0,
            FeatureState::ExtraSteps => 1,
            FeatureState::Experimental => 2,
            FeatureState::Unknown => 3,
            FeatureState::No => 4,
            FeatureState::Absent => 5,
        };
        // An empty list proves something only if the scan saw the devices of the PC at all.
        let nothing = if self.profile.pci.is_empty() { FeatureState::Unknown } else { FeatureState::Absent };
        states.min_by_key(rank).unwrap_or(nothing)
    }

    /// What the support matrix says. It is the only source for this.
    pub fn offer(&self, plan: Option<&GpuPlan>, release: MacRelease) -> Offer {
        let family = plan.and_then(|plan| self.gpu(&plan.display)).map(|view| view.family).unwrap_or_default();
        // Some reports leave the maker out, and the code name still tells it.
        let facts = PlatformFacts { vendor: cpu::vendor(&self.profile.cpu), ..PlatformFacts::from(self.profile) };
        self.data.support.offer(&facts, family, release)
    }
}

fn state(known: bool, cell: Option<&SupportCell>) -> FeatureState {
    match cell {
        _ if !known => FeatureState::Unknown,
        None => FeatureState::No,
        Some(cell) if cell.stability == Stability::Experimental => FeatureState::Experimental,
        Some(cell) => match cell.path {
            SupportPath::RootPatch | SupportPath::PostInstall => FeatureState::ExtraSteps,
            SupportPath::Native | SupportPath::NativeTweaked | SupportPath::InjectedKext => FeatureState::Good,
        },
    }
}

/// Step 7.2. `drive` is `None` if a setting still hides the drives. The caller has already
/// sorted out releases that are not possible.
pub(crate) fn status(
    release: MacRelease,
    cpu: &SupportCell,
    display: &SupportCell,
    drive: Option<&SupportCell>,
) -> ReleaseStatus {
    let untried = |cell: &SupportCell| cell.stability == Stability::Experimental;
    // Decided by the owner: Tahoe is experimental on every PC (00, section 10). Graphics that hang on
    // a driver from volunteers are it too: nobody has told us of a PC on which they work.
    let volunteers = display.path == SupportPath::InjectedKext;
    if release == MacRelease::Tahoe || volunteers || untried(cpu) || untried(display) || drive.is_some_and(untried) {
        ReleaseStatus::Experimental
    } else if matches!(display.path, SupportPath::RootPatch | SupportPath::PostInstall) {
        ReleaseStatus::ExtraSteps
    } else {
        ReleaseStatus::Works
    }
}

/// The weakest evidence of the parts. Rules are never "tested": that needs a record.
pub(crate) fn evidence<'a>(cells: impl IntoIterator<Item = Option<&'a SupportCell>>) -> Evidence {
    let parts = cells.into_iter().map(|cell| cell.map_or(Evidence::Uncertain, |cell| cell.evidence));
    Evidence::weakest(parts).min(Evidence::Verified)
}
