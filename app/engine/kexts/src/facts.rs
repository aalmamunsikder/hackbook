//! Answers the questions that the rules in `kexts.json` ask about the PC.

use std::collections::BTreeSet;

use hackbook_data::{NetworkFacts, PciGroup, SubsystemGroup, TouchpadGroup, UsbGroup};
use hackbook_types::{
    AudioDevice, AudioEndpoint, AudioRole, Bus, CpuGeneration, CpuVendor, DeviceKey, Evidence, FormFactor, HwId,
    InputDevice, InputKind, KernelRange, KextId, MacRelease, NetKind, NetworkDevice, PciFunction, StorageMode, Tri,
};

use crate::smbus::{synaptics_over_smbus, OverSmbus};
use crate::table::{BuildRow, Pcs, Table, When};
use crate::KextInput;

/// One "yes" to a question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    /// `None` if it is about the whole PC.
    pub device: Option<DeviceKey>,
    pub id: Option<HwId>,
    /// Lowers the evidence if a fact was unknown and we chose the safe side.
    pub sure: Evidence,
}

/// SimpleBCM has the driver for eight Broadcom cards (`Bridge::identify` in 1.2.1). The driver in it finds three by
/// itself, those that Apple's own one knew, and these only through AirPortBrcmNIC_Injector.
const NEED_INJECTOR: [u16; 5] = [0x4331, 0x4353, 0x4357, 0x43B1, 0x43B2];

/// How a touchpad has to be driven (04, section 3.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Touch {
    SynapticsI2c,
    AlpsI2c,
    OtherI2c,
    SynapticsSmbus,
    /// Only if the person asks.
    SynapticsPerhaps,
    ElanSmbus,
}

pub(crate) struct Facts<'a> {
    pub input: &'a KextInput<'a>,
    pub table: &'a Table,
    pub release: MacRelease,
    /// The kernels that this stick may start.
    pub target: KernelRange,
    pub laptop: bool,
    /// One driver does everything there that several do in other laptops, and they must not meet.
    pub surface: bool,
    /// Sorted by device, without those that are switched off.
    pub touch: Vec<(Touch, &'a InputDevice)>,
    /// The sound chip that we can set up.
    pub sound: Option<&'a AudioDevice>,
    /// A sound chip whose version the driver does not take. No layout helps it.
    pub refused_sound: Option<&'a AudioDevice>,
    /// `Yes` if only the newer VoodooI2C knows the I2C controller, `Unknown` if neither does.
    new_i2c: Tri,
    off: BTreeSet<&'a DeviceKey>,
}

impl<'a> Facts<'a> {
    pub fn new(input: &'a KextInput<'a>, table: &'a Table) -> Self {
        let (profile, target) = (input.profile, &input.plan.target);
        let mut range = target.release.kernel_range();
        if range.contains(target.first_boot) {
            range.min = Some(target.first_boot);
        }
        // An unknown shape counts as a laptop: a driver too many does no harm there, and a
        // missing one leaves the user without a keyboard.
        let laptop = match profile.form_factor.or_unknown() {
            FormFactor::Unknown => !profile.has_battery.is_no(),
            form => form.is_portable(),
        };
        let mut facts = Facts {
            input,
            table,
            release: target.release,
            target: range,
            laptop,
            surface: profile.board.is_surface(),
            touch: Vec::new(),
            sound: None,
            refused_sound: None,
            new_i2c: Tri::No,
            off: input.plan.disable.iter().map(|request| &request.device).collect(),
        };
        if laptop && !facts.surface {
            facts.touch = profile.input.iter().filter(|d| facts.is_on(&d.key)).filter_map(|d| Some((facts.touch(d)?, d))).collect();
            facts.touch.sort_by(|a, b| a.1.key.cmp(&b.1.key));
            facts.new_i2c = facts.new_i2c();
        }
        // The chip with speakers or headphones comes first (05, section 3.5.1). The key
        // decides between equals, never the place in the list.
        let chips = profile.audio.iter().filter(|d| facts.is_on(&d.key) && is_chip(d));
        let known = chips.filter(|d| d.id.and_then(HwId::codec).is_some_and(|id| input.data.codecs.contains_key(&id)));
        let first = |chips: Vec<&'a AudioDevice>| {
            chips.into_iter().min_by_key(|d| {
                let heard = d.endpoints.iter().any(|e| matches!(e, AudioEndpoint::Speaker | AudioEndpoint::Headphone));
                (!heard, &d.key)
            })
        };
        let accepted = |d: &AudioDevice| d.id.and_then(HwId::codec).map(|id| input.data.codec_accepted(id, d.revision));
        let (refused, taken) = known.partition(|d| accepted(d) == Some(Tri::No));
        (facts.sound, facts.refused_sound) = (first(taken), first(refused));
        facts
    }

    /// Not on the list of devices that macOS must not use.
    pub fn is_on(&self, key: &DeviceKey) -> bool {
        !self.off.contains(key)
    }

    /// Network devices that matter, sorted by key.
    pub fn network(&self) -> Vec<&'a NetworkDevice> {
        let all = self.input.profile.network.iter();
        let mut found: Vec<_> = all.filter(|d| self.is_on(&d.key) && d.kind != NetKind::Cellular).collect();
        found.sort_by(|a, b| a.key.cmp(&b.key));
        found
    }

    /// What the shared table says about a network device on this release. `None` means that
    /// we don't know the device.
    pub fn network_facts(&self, device: &NetworkDevice) -> Option<&'a NetworkFacts> {
        self.input.data.network_row(device.id?)?.releases.get(&self.release)
    }

    fn touch(&self, device: &InputDevice) -> Option<Touch> {
        let hid = device.acpi_hid.as_deref().map(|hid| hid.trim().to_ascii_uppercase());
        // The table also has touchpads by USB vendor and product: `044E1207`.
        let usb = device.id.and_then(HwId::usb).map(|id| format!("{:04X}{:04X}", id.vendor, id.product));
        let group = [&hid, &usb].into_iter().flatten().find_map(|name| self.input.data.touchpads.get(name));
        match device.transport {
            Bus::I2c => Some(match group {
                Some(TouchpadGroup::SynapticsRmi) => Touch::SynapticsI2c,
                Some(TouchpadGroup::Alps) => Touch::AlpsI2c,
                _ => Touch::OtherI2c,
            }),
            Bus::Ps2 | Bus::Smbus if device.kind != InputKind::Keyboard => {
                match (group, synaptics_over_smbus(self.input.profile, device)) {
                    (Some(TouchpadGroup::ElanSmbus), _) => Some(Touch::ElanSmbus),
                    (_, Some(OverSmbus::Yes { .. })) => Some(Touch::SynapticsSmbus),
                    (_, Some(OverSmbus::Perhaps)) => Some(Touch::SynapticsPerhaps),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Compares the I2C controllers of the PC with the lists of both builds.
    fn new_i2c(&self) -> Tri {
        let all = &self.input.profile.pci;
        let takes = |pcs: Pcs| {
            let build = self.table.row(&KextId::from_static("VoodooI2C"))?.builds.iter().find(|build| build.pcs == pcs)?;
            let meta = self.input.catalogue.get(build.component.as_ref()?, &build.bundles.first()?.path)?;
            all.iter().filter_map(|function| meta.takes(function.id)).reduce(|a, b| a || b)
        };
        match (takes(Pcs::OtherI2c), takes(Pcs::NewI2c)) {
            (Some(false), Some(true)) => Tri::Yes,
            (Some(false), Some(false)) if all.iter().any(is_i2c_controller) => Tri::Unknown,
            _ => Tri::No,
        }
    }

    /// Neither build of VoodooI2C knows the controller that the touchpad hangs on.
    pub fn is_i2c_unknown(&self) -> bool {
        self.new_i2c == Tri::Unknown && self.touch.iter().any(|(_, device)| device.transport == Bus::I2c)
    }

    /// The build is for this macOS and for this PC.
    pub fn takes(&self, build: &BuildRow) -> bool {
        let fits = match build.pcs {
            Pcs::All => true,
            Pcs::NewI2c => self.new_i2c.is_yes(),
            Pcs::OtherI2c => !self.new_i2c.is_yes(),
        };
        fits && build.kernel.overlaps(&self.target)
    }

    /// VoodooRMI drives a touchpad over SMBus, by itself or because the person asked.
    pub fn is_rmi_over_smbus(&self) -> bool {
        let asked = || self.input.choices.add.contains(&KextId::from_static("VoodooRMI"));
        self.has_touch(Touch::SynapticsSmbus) || self.has_touch(Touch::SynapticsPerhaps) && asked()
    }

    /// The person will run OpenCore Legacy Patcher, because the graphics need it.
    pub fn is_patched(&self) -> bool {
        self.input.plan.needs.contains(&hackbook_types::Need::RootPatcher)
    }

    pub fn has_touch(&self, kind: Touch) -> bool {
        self.touch.iter().any(|(touch, _)| *touch == kind)
    }

    /// Everything that a rule applies to, sorted by device. Empty means "no".
    pub fn hits(&self, when: &When) -> Vec<Hit> {
        let profile = self.input.profile;
        let cpu = &profile.cpu;
        let vendor = cpu.vendor.or_unknown();
        let whole = |yes: bool| if yes { vec![Hit { device: None, id: None, sure: Evidence::Verified }] } else { vec![] };
        // "Unknown" adds the kext as well, with less evidence.
        let careful = |answer: Tri| match answer {
            Tri::Yes => whole(true),
            Tri::No => whole(false),
            Tri::Unknown => vec![Hit { device: None, id: None, sure: Evidence::Uncertain }],
        };
        let found = |devices: Vec<(&DeviceKey, Option<HwId>)>| {
            let on = devices.into_iter().filter(|(key, _)| self.is_on(key));
            let mut hits: Vec<_> =
                on.map(|(key, id)| Hit { device: Some(key.clone()), id, sure: Evidence::Verified }).collect();
            hits.sort_by(|a, b| a.device.cmp(&b.device));
            hits
        };
        let touch = |wanted: &[Touch]| {
            found(self.touch.iter().filter(|(kind, _)| wanted.contains(kind)).map(|(_, d)| (&d.key, None)).collect())
        };
        // The newer build has no release yet, and few people have used it.
        let i2c = |wanted: &[Touch]| {
            let sure = if self.new_i2c == Tri::No { Evidence::Verified } else { Evidence::ReferenceOnly };
            touch(wanted).into_iter().map(|hit| Hit { sure, ..hit }).collect()
        };
        let needs = |need: hackbook_types::Need| self.input.plan.needs.contains(&need);
        match when {
            When::Always => whole(true),
            When::Need(need) => whole(needs(*need)),
            When::IntelCpu => whole(vendor == CpuVendor::Intel),
            When::AmdCpu => whole(vendor == CpuVendor::Amd),
            When::ArrowLake => whole(cpu.generation() == CpuGeneration::ArrowLake),
            When::SeveralSockets => whole(cpu.topology.packages.value().is_some_and(|count| *count > 1)),
            When::NoAvx2 if needs(hackbook_types::Need::CryptexFixup) => whole(true),
            When::NoAvx2 => careful(match cpu.features.avx2 {
                Tri::Yes => Tri::No,
                Tri::No => Tri::Yes,
                Tri::Unknown => Tri::Unknown,
            }),
            When::IntelBigPlatform => whole(vendor == CpuVendor::Intel && cpu.is_hedt().is_yes() && self.tsc_kext_helps()),
            When::AsusIntelLaptop => {
                whole(self.laptop && vendor == CpuVendor::Intel && profile.board.has_word_start("ASUS") && self.tsc_kext_helps())
            }
            When::OldIntelClocks => {
                let asus = self.laptop && profile.board.has_word_start("ASUS");
                whole(hackbook_types::has_old_clocks(cpu, asus) && !self.tsc_kext_helps())
            }
            When::AmdLaptopClocks => {
                let noted = needs(hackbook_types::Need::GraphicsDriver(hackbook_types::GraphicsDriver::NootedRed));
                whole(self.laptop && vendor == CpuVendor::Amd && (noted || profile.board.has_word_start("ASUS")))
            }
            When::SandyBridge => whole(cpu.generation() == CpuGeneration::SandyBridge),
            When::SandyOrIvyBridge => whole(matches!(cpu.generation(), CpuGeneration::SandyBridge | CpuGeneration::IvyBridge)),
            When::HybridIntel => {
                let hybrid = matches!(cpu.generation(), CpuGeneration::AlderLake | CpuGeneration::RaptorLake | CpuGeneration::ArrowLake);
                let many = cpu.topology.physical_cores.value().is_some_and(|cores| *cores > 6);
                whole(hybrid && many && cpu.topology.efficiency_cores != Some(0))
            }
            When::CpuNameNeeded => whole(hackbook_types::needs_processor_name(cpu)),
            When::TakenForAvx2 => whole(hackbook_types::is_taken_for_avx2(cpu)),
            When::MacProWarnings => whole(self.input.smbios.hints.needs_restrict_events),
            When::TouchIdModel => whole(self.input.smbios.hints.needs_no_touch_id),
            When::SoundAfterPatches if !self.is_patched() => vec![],
            When::SoundWithoutPatches if self.is_patched() => vec![],
            When::SoundChip | When::SoundAfterPatches | When::SoundWithoutPatches => found(self.sound.iter().map(|d| (&d.key, d.id)).collect()),
            When::NvmeDrive => {
                let hidden = |key: &DeviceKey| {
                    // A drive with its own PCI id behind VMD or RAID is an NVMe drive. The
                    // user will change that mode, so the drive has to be ready for it.
                    profile.drives.iter().any(|drive| drive.controller.as_ref() == Some(key) && drive.pci.is_some())
                };
                let controllers = profile.storage.iter().filter(|c| match c.mode {
                    StorageMode::Nvme => true,
                    StorageMode::RaidRst | StorageMode::Vmd => c.hides_nvme.value() == Some(&true) || hidden(&c.key),
                    _ => false,
                });
                let hits = found(controllers.map(|c| (&c.key, c.id.map(HwId::Pci))).collect());
                if hits.is_empty() { whole(needs(hackbook_types::Need::NvmeFix)) } else { hits }
            }
            When::Laptop => whole(self.laptop && !self.surface),
            When::Surface => whole(self.surface),
            // Only a clear "no" leaves ECEnabler out (00, C13).
            When::WideEcFields => if self.laptop { careful(self.input.acpi.ec_has_wide_fields) } else { vec![] },
            When::UsbMap => whole(self.input.usb_map.is_some()),
            When::NoUsbMap => whole(self.input.usb_map.is_none()),
            When::UsbToolBox => whole(self.input.usb_map.is_none_or(|map| map.apple_names)),
            When::AlpsTouchpad => touch(&[Touch::AlpsI2c]),
            When::AsusLaptop => whole(self.laptop && profile.board.has_word_start("ASUS")),
            When::DellLaptop => whole(self.laptop && profile.board.has_word_start("Dell")),
            When::LenovoKeys => whole(self.laptop && self.input.acpi.lenovo_keys),
            When::LightSensor => whole(self.laptop && !self.surface && self.input.acpi.light_sensor),
            When::AmdLaptopUsb if !self.laptop => vec![],
            When::AmdLaptopUsb => {
                let subsystem = |key: &DeviceKey| profile.pci.iter().find(|function| function.key == *key)?.subsystem;
                let inside = |key: &DeviceKey, id| {
                    !self.input.data.in_subsystem_group(SubsystemGroup::AmdGenericXhci, id, subsystem(key)).is_no()
                };
                found(profile.usb.iter().filter(|d| d.id.is_some_and(|id| inside(&d.key, id))).map(|d| (&d.key, d.id.map(HwId::Pci))).collect())
            }
            When::SataOnList => {
                let raid = |id| self.input.data.pci_in(PciGroup::IntelRaid, id) || self.input.data.pci_in(PciGroup::AmdRaid, id);
                let listed = |id| self.input.data.pci_in(PciGroup::SataCtlna, id) && !raid(id);
                let sata = profile.storage.iter().filter(|c| matches!(c.mode, StorageMode::Ahci | StorageMode::Other));
                found(sata.filter(|c| c.id.is_some_and(listed)).map(|c| (&c.key, c.id.map(HwId::Pci))).collect())
            }
            When::FingerprintReader => {
                let usb = self.hits(&When::Usb(UsbGroup::Fingerprint));
                if usb.is_empty() { whole(self.input.acpi.fingerprint_reader) } else { usb }
            }
            When::PretendNetwork => whole(self.input.acpi.pretend_network),
            When::WithOthers | When::ByHand => vec![],
            When::Asked(kext) => whole(self.input.choices.experimental.contains(kext) || self.input.choices.add.contains(kext)),
            When::AfterPatches(_) if !self.is_patched() => vec![],
            When::NetworkPci(group) | When::AfterPatches(group) => {
                let inside = |id: Option<HwId>| id.and_then(HwId::pci).is_some_and(|id| self.input.data.pci_in(*group, id));
                found(self.network().into_iter().filter(|d| inside(d.id)).map(|d| (&d.key, d.id)).collect())
            }
            // The patcher puts older parts of macOS beside it, and nobody has tried both together.
            When::SimpleBcm | When::BesideSimpleBcm if self.is_patched() && self.release < MacRelease::Tahoe => vec![],
            When::BesideSimpleBcm if self.hits(&When::Asked(KextId::from_static("SimpleBCM"))).is_empty() => vec![],
            When::SimpleBcm | When::BesideSimpleBcm => {
                let inside = |id: Option<HwId>| id.and_then(HwId::pci).is_some_and(|id| {
                    let needs_injector = id.vendor == 0x14E4 && NEED_INJECTOR.contains(&id.device);
                    needs_injector || *when == When::SimpleBcm && self.input.data.pci_in(PciGroup::WifiBroadcomNative, id)
                });
                found(self.network().into_iter().filter(|d| inside(d.id)).map(|d| (&d.key, d.id)).collect())
            }
            When::I2cTouchpad => i2c(&[Touch::SynapticsI2c, Touch::AlpsI2c, Touch::OtherI2c]),
            When::I2cHidTouchpad => i2c(&[Touch::AlpsI2c, Touch::OtherI2c]),
            When::SynapticsOverI2c => i2c(&[Touch::SynapticsI2c]),
            When::SynapticsOverSmbus => {
                let sure = self.touch.iter().any(|(kind, d)| *kind == Touch::SynapticsSmbus && matches!(synaptics_over_smbus(profile, d), Some(OverSmbus::Yes { sure: true })));
                let hits = touch(&[Touch::SynapticsSmbus]).into_iter();
                hits.map(|hit| if sure { hit } else { Hit { sure: Evidence::ReferenceOnly, ..hit } }).collect()
            }
            When::SynapticsPerhaps => touch(&[Touch::SynapticsPerhaps]),
            // If both kinds are reported, VoodooRMI already contains what is needed.
            When::ElanOverSmbus if self.is_rmi_over_smbus() => vec![],
            When::ElanOverSmbus => match self.smbus_controller_known() {
                Tri::Yes => touch(&[Touch::ElanSmbus]),
                Tri::No => vec![],
                Tri::Unknown => {
                    touch(&[Touch::ElanSmbus]).into_iter().map(|hit| Hit { sure: Evidence::Uncertain, ..hit }).collect()
                }
            },
            When::Pci(group) => {
                let inside = |id: Option<HwId>| id.and_then(HwId::pci).is_some_and(|id| self.input.data.pci_in(*group, id));
                found(self.devices().filter(|(_, id)| inside(*id)).collect())
            }
            When::Usb(group) => {
                let inside = |id: Option<HwId>| id.and_then(HwId::usb).is_some_and(|id| self.input.data.usb_in(*group, id));
                found(self.devices().filter(|(_, id)| inside(*id)).collect())
            }
            When::Network(driver) => {
                let mut hits = Vec::new();
                for device in self.network() {
                    let Some(facts) = self.network_facts(device).filter(|f| f.driver.as_deref() == Some(driver.as_str())) else {
                        continue;
                    };
                    hits.push(Hit { device: Some(device.key.clone()), id: device.id, sure: facts.evidence });
                }
                hits
            }
        }
    }

    /// VoodooSMBus takes the place of the driver for a plain mouse. With a controller that it
    /// does not know, the touchpad would then have no driver at all.
    fn smbus_controller_known(&self) -> Tri {
        let row = self.table.row(&KextId::from_static("VoodooSMBus"));
        let build = row.and_then(|row| row.builds.first());
        let meta = build.and_then(|build| {
            self.input.catalogue.get(build.component.as_ref()?, &build.bundles.first()?.path)
        });
        let answers = self.input.profile.pci.iter().filter_map(|function| meta?.takes(function.id));
        answers.map(Tri::from).reduce(Tri::or).unwrap_or(Tri::Unknown)
    }

    /// Devices that rules look up by id.
    fn devices(&self) -> impl Iterator<Item = (&'a DeviceKey, Option<HwId>)> {
        let profile = self.input.profile;
        let usb = profile.usb.iter().map(|d| (&d.key, d.id.map(HwId::Pci)));
        let bluetooth = profile.bluetooth.iter().map(|d| (&d.key, d.id));
        usb.chain(bluetooth).chain(profile.other.iter().map(|d| (&d.key, d.id)))
    }

    /// CpuTscSync needs a processor register that came with Haswell, on macOS 12 and
    /// newer. Which processors have it is our own knowledge, so nothing is claimed.
    fn tsc_kext_helps(&self) -> bool {
        use CpuGeneration as G;
        let generation = self.input.profile.cpu.generation();
        // The X58 generation needs it only as a server (04, section 3.3).
        let first_core = matches!(generation, G::Penryn | G::Nehalem | G::Westmere);
        let xeon = self.input.profile.cpu.brand_raw.contains("Xeon");
        let old = first_core || matches!(generation, G::SandyBridge | G::IvyBridge);
        (!first_core || xeon) && !(old && self.release >= MacRelease::Monterey)
    }
}

/// From Skylake on, Intel's I2C controllers are the functions of device 0x15, with one of two classes.
fn is_i2c_controller(function: &PciFunction) -> bool {
    let class = function.class.map(|class| class.base_and_sub());
    function.id.vendor == 0x8086
        && function.address.is_some_and(|at| (at.segment, at.bus, at.device) == (0, 0, 0x15))
        && matches!(class, Some(0x0C80 | 0x1180))
}

/// A sound chip on the board. HDMI sound has its own driver.
pub(crate) fn is_chip(device: &AudioDevice) -> bool {
    matches!(device.role, AudioRole::AnalogueCodec | AudioRole::Unknown) && matches!(device.id, Some(HwId::Codec(_)))
}
