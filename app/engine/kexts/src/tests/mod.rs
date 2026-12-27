//! Tests from spec 04, section 7, adjusted to 00. All PCs, names and metadata are made up.

mod files;
mod missing;
mod offers;
mod rules;
mod systems;
mod units;

use std::collections::{BTreeMap, BTreeSet};

use hackbook_data::{AudioLayout, HardwareData, NetworkFacts, NetworkRow, PciGroup, TouchpadGroup, UsbGroup};
use hackbook_types::*;

use crate::table::Table;
use crate::*;

/// Metadata for every kext in our table. The identifiers start with `test.` unless a
/// primary source names the real one. The libraries follow the sources that 04 names.
pub fn catalogue() -> KextCatalogue {
    let table = Table::bundled().unwrap();
    let mut bundles = Vec::new();
    let identifier = |bundle: &crate::table::BundleRow| {
        let name = file_name(bundle.path.as_str());
        bundle.identifier.clone().unwrap_or_else(|| format!("test.hackbook.{name}"))
    };
    let main = |id: &str| identifier(&table.row(&id.parse().unwrap()).unwrap().builds[0].bundles[0]);
    for row in &table.kexts {
        for build in row.builds.iter().filter(|build| build.component.is_some()) {
            for (at, bundle) in build.bundles.iter().enumerate() {
                let name = file_name(bundle.path.as_str());
                let mut needs: Vec<String> = match name {
                    // These need the keyboard kext in the plan, but don't link to it.
                    "VoodooRMI" | "VoodooSMBus" => vec![],
                    "VoodooI2C" => vec!["com.alexandred.VoodooI2CServices".into(), "org.coolstar.VoodooGPIO".into()],
                    "RMII2C" => vec![main("VoodooRMI"), main("VoodooI2C")],
                    "RMISMBus" => vec![main("VoodooRMI"), main("VoodooSMBus")],
                    "VoodooPS2Keyboard" | "VoodooPS2Mouse" | "VoodooPS2Trackpad" => vec![main("VoodooPS2Controller")],
                    _ if at == 0 => row.requires.iter().map(|id| main(id.as_str())).collect(),
                    _ => vec![],
                };
                needs.push("com.apple.kpi.iokit".into());
                bundles.push(BundleMeta {
                    component: build.component.clone().unwrap(),
                    path: bundle.path.clone(),
                    identifier: identifier(bundle),
                    version: "1.0.0".into(),
                    plist: path("Contents/Info.plist"),
                    executable: (!bundle.codeless).then(|| path(&format!("Contents/MacOS/{name}"))),
                    libraries: needs.into_iter().map(|id| (id, "1.0.0".to_owned())).collect(),
                    pci: vec![],
                });
            }
        }
    }
    KextCatalogue { bundles }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap().trim_end_matches(".kext")
}

pub fn path(text: &str) -> RelPath {
    text.parse().unwrap()
}

pub fn kext(id: &str) -> KextId {
    id.parse().unwrap()
}

pub fn key(text: &str) -> DeviceKey {
    text.parse().unwrap()
}

pub fn pci(id: &str) -> PciId {
    id.parse().unwrap()
}

pub fn darwin(text: &str) -> Option<DarwinVersion> {
    (!text.is_empty()).then(|| text.parse().unwrap())
}

pub fn range(min: &str, max: &str) -> KernelRange {
    KernelRange { min: darwin(min), max: darwin(max) }
}

/// Rows as in the real table: first Darwin version, installer, macOS, driver.
fn network() -> Vec<NetworkRow> {
    use Tri::{No as N, Unknown as U, Yes as Y};
    type Step = (u8, Tri, Tri, &'static str);
    let rows: &[(&str, &[Step])] = &[
        ("8086-0D4D", &[(17, Y, Y, "IntelMausi")]),
        ("8086-1539", &[(17, N, N, ""), (21, Y, Y, "AppleIGB")]),
        ("10EC-8168", &[(17, N, N, ""), (18, Y, Y, "RealtekRTL8111")]),
        ("10EC-8125", &[(17, N, N, ""), (19, Y, Y, "RTL812xLucy")]),
        ("1D6A-07B1", &[(17, N, N, "")]),
        ("10EC-8136", &[(17, Y, Y, "RealtekRTL8100")]),
        ("10EC-8137", &[(17, N, N, "")]),
        ("8086-02F0", &[(17, N, Y, "itlwm"), (20, Y, Y, "AirportItlwm"), (24, N, Y, "itlwm")]),
        ("8086-24FD", &[(17, N, Y, "itlwm"), (20, Y, Y, "AirportItlwm"), (24, N, Y, "itlwm"), (25, N, U, "itlwm")]),
        ("14E4-43A0", &[(17, Y, Y, ""), (23, N, N, "")]),
        ("14E4-43B1", &[(17, U, Y, "AirportBrcmFixup"), (23, N, N, "")]),
        ("14E4-4331", &[(17, Y, Y, ""), (20, U, Y, "AirportBrcmFixup"), (23, N, N, "")]),
        ("14E4-4311", &[(17, U, U, "AirportBrcmFixup"), (23, N, N, "")]),
        ("168C-002B", &[(17, Y, Y, ""), (18, N, N, "")]),
    ];
    let row = |(id, steps): &(&str, &[Step])| NetworkRow {
        rule: id.to_string(),
        devices: [HwId::Pci(pci(id))].into(),
        releases: MacRelease::ALL
            .into_iter()
            .map(|release| {
                let step = steps.iter().rfind(|step| step.0 <= release.darwin_major()).unwrap();
                let support = NetworkSupport { works_in_installer: step.1, works_in_macos: step.2 };
                let driver = (!step.3.is_empty()).then(|| step.3.to_owned());
                let evidence = if step.3 == "itlwm" && step.0 == 17 { Evidence::Uncertain } else { Evidence::Verified };
                (release, NetworkFacts { support, driver, evidence })
            })
            .collect(),
        note: String::new(),
    };
    rows.iter().map(row).collect()
}

/// A small table with the ids that the tests use.
pub fn data() -> HardwareData {
    let pcis = |ids: &[&str]| ids.iter().map(|id| pci(id)).collect::<BTreeSet<_>>();
    let usbs = |ids: &[&str]| ids.iter().map(|id| id.parse().unwrap()).collect::<BTreeSet<UsbId>>();
    let layout = |(id, comment): (u16, &str)| AudioLayout { id, comment: comment.into() };
    let touch = |ids: &[&str], group| ids.iter().map(move |id| (id.to_string(), group)).collect::<BTreeMap<_, _>>();
    let mut touchpads = touch(&["SYNA2B33", "SYN3054"], TouchpadGroup::SynapticsRmi);
    touchpads.extend(touch(&["ELAN001D"], TouchpadGroup::ElanSmbus));
    touchpads.extend(touch(&["044E1207"], TouchpadGroup::Alps));
    HardwareData {
        pci_groups: [
            (PciGroup::XhciUnsupported, pcis(&["8086-06ED", "8086-02ED"])),
            (PciGroup::CardReaderRealtek, pcis(&["10EC-525A"])),
        ]
        .into(),
        usb_groups: [
            (UsbGroup::BluetoothIntel, usbs(&["8087-0026"])),
            (UsbGroup::BluetoothBroadcom, usbs(&["0A5C-21E8"])),
            (UsbGroup::BluetoothAtheros, usbs(&["0CF3-3004"])),
            (UsbGroup::BluetoothRealtek, usbs(&["0BDA-C822"])),
            (UsbGroup::BluetoothCsr, usbs(&["0A12-0001"])),
        ]
        .into(),
        codecs: [
            (
                pci("10EC-0897"),
                [
                    (11, "Example ALC897 for GIGABYTE Z590M"),
                    (12, "Example ALC897 for GIGABYTE Z590 Gaming X"),
                    (22, "Asus VivoBook 15 example"),
                    (66, "Asus_PRIME_B460M-K_ALC897"),
                    (97, "Realtek ALC897 for ASUS B560M Tuf Gaming Plus"),
                    (99, "Toleda - ALC897"),
                ]
                .map(layout)
                .to_vec(),
            ),
            (pci("10EC-0257"), [(11, "Example one"), (18, "Example for ThinkPad E490")].map(layout).to_vec()),
            // Layout 0 is valid, and 3 is listed twice.
            (pci("1102-0011"), [(3, "a"), (0, "b"), (3, "Toleda")].map(layout).to_vec()),
        ]
        .into(),
        codec_revisions: [(pci("10EC-0897"), [0x10_0402, 0x10_0500].into())].into(),
        touchpads,
        network: network(),
        ..HardwareData::default()
    }
}

/// Everything that the planner needs, ready to be changed by a test.
pub struct Pc {
    pub profile: HardwareProfile,
    pub plan: ResolvedPlan,
    pub smbios: SmbiosDecision,
    pub acpi: AcpiHints,
    pub catalogue: KextCatalogue,
    pub data: HardwareData,
    pub usb_map: Option<UsbMap>,
    pub choices: KextChoices,
}

impl Pc {
    /// A PC with a processor and a graphics device, and nothing else.
    pub fn new(form: FormFactor, brand: &str, codename: CpuCodename, release: MacRelease) -> Pc {
        let gpu = key("pci:0000:00:02.0");
        let mut profile = HardwareProfile { form_factor: Fact::measured(form, "test"), ..HardwareProfile::default() };
        profile.cpu.vendor = Fact::measured(codename.vendor(), "test");
        profile.cpu.codename = Fact::measured(codename, "test");
        profile.cpu.brand_raw = brand.into();
        profile.cpu.features.avx2 = Tri::Yes;
        profile.cpu.topology.packages = Fact::measured(1, "test");
        profile.gpus.push(Gpu { name: "Example graphics".into(), ..Gpu::new(gpu.clone(), pci("8086-9BC8")) });
        Pc {
            profile,
            plan: ResolvedPlan {
                target: MacTarget::whole(release, DarwinVersion::new(release.darwin_major(), 6, 0)),
                offer: Offer::NotYet { reason: MessageKey::from_static("test") },
                gpu: GpuPlan { display: gpu.clone(), roles: [(gpu, GpuRole::Display)].into(), cable_move: None },
                install_drive: key("pci:0000:01:00.0/drive.0"),
                disable: vec![],
                internet: InternetPlan::NotSolved,
                pending_drive_mode_change: false,
                needs: BTreeSet::new(),
                not_working: vec![],
                decisions: vec![],
            },
            smbios: SmbiosDecision {
                model: "iMac20,1".parse().unwrap(),
                source: ChoiceSource::Automatic,
                rule: RuleId::from_static("test"),
                reason: MessageKey::from_static("test"),
                evidence: Evidence::Uncertain,
                alternatives: vec![],
                hints: SmbiosHints {
                    board_ids: vec![],
                    secure_boot_model: None,
                    expects_no_igpu: false,
                    needs_restrict_events: false,
                    needs_no_touch_id: false,
                    min_macos: MacVersion::new(10, 15, 6),
                },
                notices: vec![],
            },
            acpi: AcpiHints { ec_has_wide_fields: Tri::No, ..AcpiHints::default() },
            catalogue: catalogue(),
            data: data(),
            usb_map: None,
            choices: KextChoices::default(),
        }
    }

    pub fn desktop(release: MacRelease) -> Pc {
        Pc::new(FormFactor::Desktop, "Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz", CpuCodename::CometLakeS, release)
    }

    pub fn laptop(release: MacRelease) -> Pc {
        Pc::new(FormFactor::Laptop, "Intel(R) Core(TM) i5-10210U CPU @ 1.60GHz", CpuCodename::CometLakeU, release)
    }

    pub fn board(mut self, maker: &str, model: &str) -> Pc {
        self.profile.board.board_manufacturer = Some(maker.into());
        self.profile.board.board_model = Some(model.into());
        self
    }

    pub fn net(mut self, slot: u8, kind: NetKind, id: &str) -> Pc {
        let mut device = NetworkDevice::new(key(&format!("pci:0000:{slot:02x}:00.0")), kind, HwId::Pci(pci(id)));
        device.name = format!("Example network {id}");
        self.profile.network.push(device);
        self
    }

    pub fn nvme(mut self) -> Pc {
        self.profile.storage.push(StorageController::new(key("pci:0000:01:00.0"), StorageMode::Nvme));
        self
    }

    pub fn usb(mut self, id: &str) -> Pc {
        self.profile.usb.push(UsbController {
            key: key("pci:0000:00:14.0"),
            name: "Example USB".into(),
            id: Some(pci(id)),
            kind: UsbHostKind::Xhci,
            ports: vec![],
            all_ports_known: Tri::Unknown,
        });
        self
    }

    pub fn sound(mut self, id: &str) -> Pc {
        let number = u16::try_from(self.profile.audio.len()).unwrap();
        let controller = key("pci:0000:00:1f.3");
        self.profile.audio.push(AudioDevice {
            key: DeviceKey::child(&controller, ChildKind::Codec, number),
            name: format!("Example sound {id}"),
            bus: Bus::HdAudio,
            id: Some(HwId::Codec(pci(id))),
            subsystem: None,
            revision: None,
            controller: Some(controller),
            role: AudioRole::AnalogueCodec,
            endpoints: vec![],
        });
        self
    }

    pub fn bluetooth(mut self, id: &str) -> Pc {
        self.profile.bluetooth.push(BluetoothDevice {
            key: DeviceKey::usb(1, &[10]),
            name: "Example Bluetooth".into(),
            bus: Bus::Usb,
            id: Some(HwId::Usb(id.parse().unwrap())),
            removable: Tri::No,
        });
        self
    }

    pub fn touchpad(mut self, hid: &str, transport: Bus, smbus: Tri) -> Pc {
        let number = u16::try_from(self.profile.input.len()).unwrap();
        self.profile.input.push(InputDevice {
            key: DeviceKey::numbered(ChildKind::Input, number),
            name: "Example touchpad".into(),
            kind: InputKind::Touchpad,
            transport,
            acpi_hid: Some(hid.into()),
            id: None,
            acpi_path: None,
            internal: Tri::Yes,
            smbus_capable: smbus,
        });
        self
    }

    pub fn input(&self) -> KextInput<'_> {
        KextInput {
            profile: &self.profile,
            plan: &self.plan,
            smbios: &self.smbios,
            acpi: &self.acpi,
            catalogue: &self.catalogue,
            data: &self.data,
            usb_map: self.usb_map.as_ref(),
            choices: &self.choices,
        }
    }

    pub fn try_plan(&self) -> Result<KextPlan, KextError> {
        plan_kexts(&self.input())
    }

    pub fn plan(&self) -> KextPlan {
        self.try_plan().unwrap()
    }
}

/// Names of the bundles in load order. A nested one is `Parent/Name`.
pub fn names(plan: &KextPlan) -> Vec<String> {
    let name = |kext: &PlannedKext| {
        let parts = kext.bundle_path.as_str().split("/Contents/PlugIns/").map(|part| part.trim_end_matches(".kext"));
        parts.collect::<Vec<_>>().join("/")
    };
    plan.ordered.iter().map(name).collect()
}

pub fn find<'a>(plan: &'a KextPlan, bundle: &str) -> &'a PlannedKext {
    plan.ordered.iter().find(|kext| kext.bundle_path.as_str() == format!("{bundle}.kext")).unwrap()
}

pub fn has(plan: &KextPlan, id: &str) -> bool {
    plan.has(&kext(id))
}

pub fn notices(plan: &KextPlan) -> Vec<&str> {
    plan.notices.iter().map(|notice| notice.key.as_str().trim_start_matches("kexts.")).collect()
}

pub fn arguments(plan: &KextPlan) -> Vec<&str> {
    let args = plan.requests.iter().map(|request| &request.setting);
    args.filter_map(|s| if let ConfigSetting::BootArgument(text) = s { Some(text.as_str()) } else { None }).collect()
}
