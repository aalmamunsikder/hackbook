//! Small helpers that build made-up PCs.

use std::sync::OnceLock;

use hackbook_compat::{assess, resolve, ResolveError};
use hackbook_data::HardwareData;
use hackbook_types::*;

pub fn data() -> &'static HardwareData {
    HardwareData::bundled().expect("the bundled tables can be read")
}

/// The real tables, but with a support list that offers everything. The tests need it to
/// look at offered releases. It says "tested" only because the type asks for a record.
pub fn generous_data() -> &'static HardwareData {
    static DATA: OnceLock<HardwareData> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut data = data().clone();
        data.support.rows = MacRelease::ALL
            .into_iter()
            .flat_map(|release| GpuFamily::ALL.iter().map(move |gpu| (release, *gpu)))
            .map(|(release, gpu)| SupportRow {
                platform: PlatformMatch::default(),
                gpu,
                release,
                offer: Offer::Offered,
                evidence: Evidence::HardwareTested,
                tested_on: vec!["made up for a test".into()],
            })
            .collect();
        data
    })
}

pub fn pci(bus: u8, device: u8) -> DeviceKey {
    DeviceKey::pci(PciAddress { segment: 0, bus, device, function: 0 })
}

pub const IGPU: (u8, u8) = (0, 2);
pub const CARD: (u8, u8) = (1, 0);

pub fn igpu() -> DeviceKey {
    pci(IGPU.0, IGPU.1)
}

pub fn card() -> DeviceKey {
    pci(CARD.0, CARD.1)
}

pub fn id(text: &str) -> PciId {
    text.parse().expect("an id")
}

#[derive(Clone, Debug)]
pub struct Pc(pub HardwareProfile);

impl Pc {
    /// SSE4.2 and AVX2, one ordinary drive, a Realtek cable socket and a normal sound chip,
    /// as spec 02, section 7, assumes.
    pub fn new(form: FormFactor, codename: CpuCodename, brand: &str) -> Pc {
        let built_in = matches!(form, FormFactor::Laptop | FormFactor::AllInOne);
        let mut pc = Pc(HardwareProfile {
            form_factor: Fact::measured(form, "test"),
            has_internal_panel: built_in.into(),
            started_through_opencore: Tri::No,
            cpu: CpuInfo {
                vendor: Fact::measured(codename.vendor(), "test"),
                brand_raw: brand.into(),
                display_name: brand.into(),
                codename: Fact::measured(codename, "test"),
                features: CpuFeatures { x86_64: Tri::Yes, sse4_2: Tri::Yes, avx2: Tri::Yes, ..Default::default() },
                ..Default::default()
            },
            audio: vec![AudioDevice {
                key: DeviceKey::child(&pci(0, 0x1f), ChildKind::Codec, 0),
                name: "Example sound chip".into(),
                bus: Bus::HdAudio,
                id: Some(HwId::Codec(id("10EC-0295"))),
                subsystem: None,
                revision: None,
                controller: None,
                role: AudioRole::AnalogueCodec,
                endpoints: vec![],
            }],
            ..Default::default()
        });
        pc.add_net(3, NetKind::Ethernet, "10EC-8168");
        pc.nvme(2, "15B7-5006", "Example SSD 500GB")
    }

    pub fn desktop(codename: CpuCodename, brand: &str) -> Pc {
        Pc::new(FormFactor::Desktop, codename, brand)
    }

    pub fn laptop(codename: CpuCodename, brand: &str) -> Pc {
        Pc::new(FormFactor::Laptop, codename, brand)
    }

    pub fn edit(mut self, change: impl FnOnce(&mut HardwareProfile)) -> Pc {
        change(&mut self.0);
        self
    }

    pub fn no_avx2(self) -> Pc {
        self.edit(|p| p.cpu.features.avx2 = Tri::No)
    }

    fn function(&mut self, (bus, device): (u8, u8), id: PciId) {
        let steps = if bus == 0 { vec![(device, 0)] } else { vec![(bus.min(31), 0), (device, 0)] };
        self.0.pci.push(PciFunction {
            address: Some(PciAddress { segment: 0, bus, device, function: 0 }),
            path: PciDevicePath::new(0, steps),
            ..PciFunction::new(pci(bus, device), id)
        });
    }

    fn gpu(mut self, place: (u8, u8), kind: GpuKind, text: &str) -> Pc {
        self.function(place, id(text));
        let gpu = Gpu {
            name: format!("Example graphics {text}"),
            kind: Fact::measured(kind, "test"),
            ..Gpu::new(pci(place.0, place.1), id(text))
        };
        self.0.gpus.push(gpu);
        self
    }

    pub fn igpu(self, id: &str) -> Pc {
        self.gpu(IGPU, GpuKind::Integrated, id)
    }

    pub fn card(self, id: &str) -> Pc {
        self.gpu(CARD, GpuKind::Discrete, id)
    }

    pub fn card_at(self, bus: u8, id: &str) -> Pc {
        self.gpu((bus, 0), GpuKind::Discrete, id)
    }

    pub fn monitor(self, gpu: DeviceKey, connector: Connector) -> Pc {
        let monitor = Monitor {
            gpu: Some(gpu),
            connector: Fact::measured(connector, "test"),
            internal_panel: Tri::No,
            ..Default::default()
        };
        self.edit(|p| p.monitors.push(monitor))
    }

    pub fn panel(self, gpu: DeviceKey) -> Pc {
        let connector = Fact::measured(Connector::EmbeddedDisplayPort, "test");
        let monitor = Monitor { gpu: Some(gpu), connector, internal_panel: Tri::Yes, ..Default::default() };
        self.edit(|p| p.monitors.push(monitor))
    }

    fn add_net(&mut self, bus: u8, kind: NetKind, text: &str) {
        let device = NetworkDevice::new(pci(bus, 0), kind, HwId::Pci(id(text)));
        self.0.network.push(NetworkDevice { name: format!("Example network {text}"), ..device });
        self.function((bus, 0), id(text));
    }

    /// Replaces the cable socket.
    pub fn cable(mut self, id: &str) -> Pc {
        self = self.no_network();
        self.add_net(3, NetKind::Ethernet, id);
        self
    }

    pub fn wifi(mut self, id: &str) -> Pc {
        self.add_net(4, NetKind::WiFi, id);
        self
    }

    pub fn no_network(self) -> Pc {
        self.edit(|p| p.network.clear())
    }

    pub fn bluetooth(self, vendor: u16, product: u16) -> Pc {
        let device = BluetoothDevice {
            key: DeviceKey::usb(1, &[7]),
            name: "Example Bluetooth".into(),
            bus: Bus::Usb,
            id: Some(HwId::Usb(UsbId::new(vendor, product))),
            removable: Tri::No,
        };
        self.edit(|p| p.bluetooth.push(device))
    }

    pub fn no_drives(self) -> Pc {
        self.edit(|p| {
            p.drives.clear();
            p.storage.clear();
        })
    }

    fn drive(mut self, bus: u8, mode: StorageMode, id: Option<PciId>, model: &str) -> Pc {
        let controller = pci(bus, 0);
        self.0.storage.push(StorageController { id, ..StorageController::new(controller.clone(), mode) });
        self.0.drives.push(Drive {
            controller: Some(controller.clone()),
            bytes: Some(500_107_862_016),
            pci: id.filter(|_| mode == StorageMode::Nvme),
            external: Tri::No,
            ..Drive::new(drive_key(bus), model)
        });
        if let Some(id) = id {
            self.function((bus, 0), id);
        }
        self
    }

    pub fn nvme(self, bus: u8, text: &str, model: &str) -> Pc {
        self.drive(bus, StorageMode::Nvme, Some(id(text)), model)
    }

    pub fn sata(self, bus: u8, model: &str) -> Pc {
        self.drive(bus, StorageMode::Ahci, None, model)
    }

    pub fn behind(self, bus: u8, mode: StorageMode, model: &str) -> Pc {
        self.drive(bus, mode, None, model)
    }

    pub fn assess(&self) -> CompatReport {
        assess(&self.0, data()).expect("a report")
    }

    pub fn resolve(&self, release: MacRelease, consents: &[Consent]) -> Result<ResolvedPlan, ResolveError> {
        resolve(&self.0, &self.assess(), &choices(release, consents), data())
    }
}

/// The drive on the controller at this bus. The usual drive is on bus 2.
pub fn drive_key(bus: u8) -> DeviceKey {
    DeviceKey::child(&pci(bus, 0), ChildKind::Drive, 0)
}

pub fn choices(release: MacRelease, consents: &[Consent]) -> Choices {
    Choices {
        release,
        pinned: None,
        install_drive: Some(drive_key(2)),
        display: None,
        consents: consents.iter().copied().collect(),
    }
}

pub const EVERY_CONSENT: [Consent; 7] = [
    Consent::ExperimentalRelease,
    Consent::RootPatching,
    Consent::LessProtection,
    Consent::NoSecurityUpdates,
    Consent::ExternalDrive,
    Consent::RiskyDrive,
    Consent::DriveModeChange,
];

/// One letter for each release, from High Sierra to Tahoe: Works, extra Steps, eXperimental, - not possible.
pub fn states(report: &CompatReport) -> String {
    let letter = |release: &MacRelease| match report.release(*release).expect("all nine").status {
        ReleaseStatus::Works => 'W',
        ReleaseStatus::ExtraSteps => 'S',
        ReleaseStatus::Experimental => 'X',
        ReleaseStatus::NotPossible => '-',
    };
    MacRelease::ALL.iter().map(letter).collect()
}

/// The verdict of a device that has only one.
pub fn device<'a>(report: &'a CompatReport, key: &DeviceKey) -> &'a DeviceVerdict {
    let verdicts = report.verdicts(key);
    assert_eq!(verdicts.len(), 1, "{key}");
    verdicts[0]
}

/// The releases a device has a cell for, as kernel major versions.
pub fn majors(report: &CompatReport, key: &DeviceKey) -> Vec<u8> {
    device(report, key).support.keys().map(|release| release.darwin_major()).collect()
}

pub fn role(report: &CompatReport, release: MacRelease, gpu: &DeviceKey) -> Option<GpuRole> {
    report.release(release)?.gpu_plan.as_ref()?.role(gpu)
}

pub fn has_problem(report: &CompatReport, release: MacRelease, key: &str) -> bool {
    report.release(release).expect("all nine").problems.iter().any(|message| message.key.as_str() == key)
}

pub fn has_warning(report: &CompatReport, key: &str) -> bool {
    report.warnings.iter().any(|message| message.key.as_str() == key)
}

pub fn codes(report: &CompatReport) -> Vec<BlockerCode> {
    report.blockers.iter().map(|blocker| blocker.code).collect()
}
