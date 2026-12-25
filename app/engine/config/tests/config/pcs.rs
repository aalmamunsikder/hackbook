//! Made-up PCs. No value here was copied from a real computer.

use hackbook_config::aquantia::NetworkPatches;
use hackbook_config::amd::{AmdPatchError, AmdPatchIndex, AmdPatchRole, AmdPatches, IndexedPatch, EXPECTED_PATCHES};
use hackbook_config::plist::{self, Value};
use hackbook_config::schema::{KernelPatch, Node};
use hackbook_config::variants::VariantId;
use hackbook_config::*;
use hackbook_data::HardwareData;
use hackbook_types::*;

pub const APPLE: &str = "7C436110-AB2A-4BBB-A880-FE41995C9F82";
pub const RESTRICT: &str = "4D1FDA02-38C7-4A6A-9CC6-4BCCA8B30102";
pub const IGPU: &str = "PciRoot(0x0)/Pci(0x2,0x0)";
pub const CARD: &str = "PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)";
pub const SOUND: &str = "PciRoot(0x0)/Pci(0x1f,0x3)";

/// Everything that one config is made from.
#[derive(Clone)]
pub struct Case {
    pub profile: HardwareProfile,
    pub data: HardwareData,
    pub plan: ResolvedPlan,
    pub mac: SmbiosDecision,
    pub identity: IdentityFields,
    pub acpi: AcpiPlan,
    pub kexts: KextPlan,
    pub build: BuildProfile,
    pub amd: Option<AmdPatches>,
    pub network: Option<NetworkPatches>,
    pub settings: ConfigSettings,
    pub variants: Vec<VariantId>,
}

impl Case {
    pub fn run(&self) -> Result<ConfigOutput, ConfigError> {
        generate(&ConfigInput {
            profile: &self.profile,
            data: &self.data,
            plan: &self.plan,
            mac: &self.mac,
            identity: &self.identity,
            acpi: &self.acpi,
            kexts: &self.kexts,
            build: self.build,
            opencore_version: OPENCORE_VERSION,
            amd_patches: self.amd.as_ref(),
            network_patches: self.network.as_ref(),
            settings: self.settings,
            variants: &self.variants,
        })
    }

    pub fn ok(&self) -> ConfigOutput {
        self.run().unwrap()
    }

    pub fn release(mut self, release: MacRelease, minor: u8) -> Self {
        self.plan.target = MacTarget::whole(release, DarwinVersion::new(release.darwin_major(), minor, 0));
        self
    }

    pub fn model(mut self, model: &str) -> Self {
        self.mac.model = model.parse().unwrap();
        self.identity.model = self.mac.model.clone();
        self.mac.hints.expects_no_igpu = matches!(model, "iMacPro1,1" | "MacPro7,1");
        self
    }

    pub fn chipset(mut self, name: &str, class: ChipsetClass) -> Self {
        let precision = ChipsetPrecision::Exact;
        self.profile.board.chipset = Fact::measured(Chipset { name: name.into(), class, precision, lpc_id: None }, "test");
        self
    }

    pub fn maker(mut self, name: &str) -> Self {
        self.profile.board.system_manufacturer = Some(name.into());
        self
    }

    pub fn cpu(mut self, codename: CpuCodename, line: SkuLine, number: &str, name: &str, cores: u16) -> Self {
        let sku = CpuSku { line, number: number.into(), prefix: None, suffix: None, version: None };
        self.profile.cpu = CpuInfo {
            vendor: Fact::measured(codename.vendor(), "test"),
            display_name: name.into(),
            codename: Fact::measured(codename, "test"),
            sku: Some(sku),
            topology: CpuTopology {
                packages: Fact::measured(1, "test"),
                physical_cores: Fact::measured(cores, "test"),
                ..CpuTopology::default()
            },
            ..CpuInfo::default()
        };
        self
    }

    /// Adds a graphics device and its role. `path` is where it sits on the PCI bus.
    pub fn gpu(mut self, id: (u16, u16), family: GpuFamily, path: Option<&str>, role: GpuRole) -> Self {
        let built_in = matches!(id.0, 0x8086) || family == GpuFamily::RdnaApu;
        let key = pci_key(if built_in { 2 } else { 1 });
        let id = PciId::new(id.0, id.1);
        let mut gpu = Gpu::new(key.clone(), id);
        gpu.kind = Fact::measured(if built_in { GpuKind::Integrated } else { GpuKind::Discrete }, "test");
        gpu.family = Fact::measured(family, "test");
        gpu.name = "Example Graphics".into();
        gpu.large_bar = Fact::measured(false, "test");
        self.profile.gpus.push(gpu);
        self.profile.pci.push(function(&key, id, path));
        if role == GpuRole::Display {
            self.plan.gpu.display = key.clone();
        }
        if role == GpuRole::Disabled {
            self.plan.disable.push(DisableRequest {
                device: key.clone(),
                why: MessageKey::from_static("test"),
                mandatory: true,
                carried_out_by: Carrier::Config,
            });
        }
        self.plan.gpu.roles.insert(key, role);
        self
    }

    pub fn screen(mut self, width: u32, height: u32, internal: bool) -> Self {
        self.profile.monitors.push(Monitor {
            internal_panel: internal.into(),
            native_resolution: Fact::measured(Resolution { width, height }, "test"),
            ..Monitor::default()
        });
        self
    }

    pub fn without_kext(mut self, name: &str) -> Self {
        self.kexts.ordered.retain(|kext| kext.id.as_str() != name);
        self
    }
}

pub fn pci_key(device: u8) -> DeviceKey {
    DeviceKey::pci(PciAddress { segment: 0, bus: 0, device, function: 0 })
}

pub fn function(key: &DeviceKey, id: PciId, path: Option<&str>) -> PciFunction {
    PciFunction { path: path.map(|path| path.parse().unwrap()), ..PciFunction::new(key.clone(), id) }
}

pub fn kext(name: &str) -> PlannedKext {
    PlannedKext {
        id: name.parse().unwrap(),
        component: None,
        bundle_path: format!("{name}.kext").parse().unwrap(),
        executable_path: Some(format!("Contents/MacOS/{name}").parse().unwrap()),
        plist_path: "Contents/Info.plist".parse().unwrap(),
        identifier: None,
        kernel: KernelRange::ALL,
        tier: KextTier::Boot,
        rule: RuleId::from_static("04.TEST"),
        reason: MessageKey::from_static("test"),
        evidence: Evidence::Verified,
        device: None,
    }
}

pub fn request(kext: &str, setting: ConfigSetting) -> ConfigRequest {
    let kext = kext.parse().unwrap();
    ConfigRequest { kext, setting, rule: RuleId::from_static("04.TEST"), evidence: Evidence::Verified }
}

/// A PC without processor and graphics. Sound sits at the usual place.
fn empty(shape: FormFactor) -> Case {
    let sound = pci_key(0x1f);
    let mut profile = HardwareProfile {
        form_factor: Fact::measured(shape, "test"),
        has_internal_panel: (shape == FormFactor::Laptop).into(),
        ..HardwareProfile::default()
    };
    profile.board.system_manufacturer = Some("Example Computers".into());
    profile.firmware.boot_mode = Fact::measured(BootMode::Uefi, "test");
    profile.pci.push(function(&sound, PciId::new(0x8086, 0x1234), Some(SOUND)));
    Case {
        profile,
        data: HardwareData::default(),
        plan: ResolvedPlan {
            target: MacTarget::whole(MacRelease::Sequoia, DarwinVersion::new(24, 6, 0)),
            offer: Offer::NotYet { reason: SupportMatrix::NOT_LISTED },
            gpu: GpuPlan { display: pci_key(31), roles: [].into(), cable_move: None },
            install_drive: DeviceKey::imported(1),
            disable: vec![],
            internet: InternetPlan::NotSolved,
            pending_drive_mode_change: false,
            needs: [].into(),
            not_working: vec![],
            decisions: vec![],
        },
        mac: SmbiosDecision {
            model: "iMac20,1".parse().unwrap(),
            source: ChoiceSource::Automatic,
            rule: RuleId::from_static("03.TEST"),
            reason: MessageKey::from_static("test"),
            evidence: Evidence::Verified,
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
        identity: IdentityFields {
            model: "iMac20,1".parse().unwrap(),
            serial: Private::new("TESTSERIAL01".into()),
            board_serial: Private::new("TESTBOARDSERIAL01".into()),
            uuid: Private::new("01234567-89AB-4CDE-8F01-23456789ABCD".into()),
            rom: Private::new([0x02, 0xde, 0xad, 0xbe, 0xef, 0x01]),
        },
        acpi: AcpiPlan {
            tables: vec![GeneratedTable {
                file_name: "SSDT-EC.aml".parse().unwrap(),
                comment: "Embedded controller".into(),
                bytes: (*b"made up").into(),
            }],
            ..AcpiPlan::default()
        },
        kexts: KextPlan {
            ordered: ["Lilu", "VirtualSMC", "WhateverGreen", "AppleALC", "RestrictEvents"].map(kext).into(),
            audio: Some(AudioPlan {
                driver: "AppleALC".parse().unwrap(),
                codec: PciId::new(0x10ec, 0x0897),
                controller: Some(sound),
                layout: 11,
                alternatives: vec![66, 97],
                source: ChoiceSource::Automatic,
                evidence: Evidence::Uncertain,
            }),
            ..KextPlan::default()
        },
        build: BuildProfile::Install,
        amd: None,
        network: None,
        settings: ConfigSettings { cfg_lock_off: Tri::No, ..ConfigSettings::default() },
        variants: vec![],
    }
}

/// T-01: i5-10400 on a B460 board, built-in graphics only, Sequoia.
pub fn comet_lake_desktop() -> Case {
    empty(FormFactor::Desktop)
        .chipset("B460", ChipsetClass::Intel400)
        .cpu(CpuCodename::CometLakeS, SkuLine::Core, "10400", "Intel Core i5-10400", 6)
        .gpu((0x8086, 0x9bc8), GpuFamily::CometLake, Some(IGPU), GpuRole::Display)
        .screen(1920, 1080, false)
}

/// T-02: the same with an RX 6600.
pub fn comet_lake_with_card() -> Case {
    let mut case = comet_lake_desktop();
    case.plan.gpu.roles.insert(pci_key(2), GpuRole::HelperNoScreen);
    case.gpu((0x1002, 0x73ff), GpuFamily::Navi23, Some(CARD), GpuRole::Display)
}

/// T-04: i7-8700K, Z390, Ventura.
pub fn coffee_lake_desktop() -> Case {
    empty(FormFactor::Desktop)
        .chipset("Z390", ChipsetClass::Intel300)
        .cpu(CpuCodename::CoffeeLakeS, SkuLine::Core, "8700", "Intel Core i7-8700K", 6)
        .gpu((0x8086, 0x3e92), GpuFamily::CoffeeLake, Some(IGPU), GpuRole::Display)
        .model("iMac19,1")
        .release(MacRelease::Ventura, 6)
}

/// T-05: i5-8250U laptop, Ventura.
pub fn kaby_lake_laptop() -> Case {
    empty(FormFactor::Laptop)
        .chipset("200 Series", ChipsetClass::IntelOld)
        .cpu(CpuCodename::KabyLakeR, SkuLine::Core, "8250", "Intel Core i5-8250U", 4)
        .gpu((0x8086, 0x5917), GpuFamily::KabyLake, Some(IGPU), GpuRole::Display)
        .screen(1920, 1080, true)
        .model("MacBookPro14,1")
        .release(MacRelease::Ventura, 6)
}

/// T-10: i7-1065G7 laptop, Sonoma.
pub fn ice_lake_laptop() -> Case {
    empty(FormFactor::Laptop)
        .chipset("Ice Lake-LP", ChipsetClass::IceLake)
        .cpu(CpuCodename::IceLakeU, SkuLine::Core, "1065", "Intel Core i7-1065G7", 4)
        .gpu((0x8086, 0x8a52), GpuFamily::IceLake, Some(IGPU), GpuRole::Display)
        .screen(1920, 1200, true)
        .model("MacBookPro16,2")
        .release(MacRelease::Sonoma, 6)
}

/// T-07: Ryzen 5 5600X on a B550 board with an RX 580, Sequoia.
pub fn ryzen_desktop() -> Case {
    let mut case = empty(FormFactor::Desktop)
        .chipset("B550", ChipsetClass::Amd500)
        .cpu(CpuCodename::Vermeer, SkuLine::Ryzen, "5600", "AMD Ryzen 5 5600X 6-Core Processor", 6)
        .gpu((0x1002, 0x67df), GpuFamily::Polaris10, Some(CARD), GpuRole::Display)
        .model("MacPro7,1");
    case.amd = Some(read_amd(|_| {}).unwrap());
    case
}

/// The hash of no real file.
pub const MADE_UP_HASH: Sha256Hash = Sha256Hash([0x5a; 32]);

/// The roles of the patches in [`amd_file`].
pub fn amd_index() -> AmdPatchIndex {
    use AmdPatchRole as Role;
    let special = [
        Role::CoreCount, Role::CoreCount, Role::CoreCount, Role::CoreCount, Role::Memory, Role::FastMemory, Role::Hotplug,
        Role::Clocks,
    ];
    let roles = special.into_iter().chain(std::iter::repeat(Role::Other)).take(EXPECTED_PATCHES);
    AmdPatchIndex {
        about: "made up".into(),
        source: "made up".into(),
        commit: "made up".into(),
        sha256: MADE_UP_HASH,
        patches: roles.enumerate().map(|(at, role)| IndexedPatch { id: format!("patch-{at}"), role }).collect(),
    }
}

pub fn read_amd(change: impl Fn(&mut Vec<KernelPatch>)) -> Result<AmdPatches, AmdPatchError> {
    AmdPatches::read(&amd_file(change), MADE_UP_HASH, &amd_index())
}

/// A made-up file with the form of CaseySJ's network patches: nine with a function name, and the
/// same change in another form.
pub fn network_file(change: impl Fn(&mut Vec<KernelPatch>)) -> Vec<u8> {
    let patch = |base: &str, min: &str, max: &str| KernelPatch {
        Arch: "x86_64".into(),
        Base: base.into(),
        Comment: "made up | network".into(),
        Count: 1,
        Find: vec![0x90; 4].into(),
        Identifier: "com.apple.driver.AppleEthernetAquantiaAqtion".into(),
        MinKernel: min.into(),
        MaxKernel: max.into(),
        Replace: vec![3; 4].into(),
        ..KernelPatch::default()
    };
    let mut patches = vec![patch("example", "21.0.0", "25.99.99"); 8];
    patches.push(patch("example", "23.0.0", "25.99.99"));
    patches.extend(vec![patch("", "21.0.0", "25.99.99"); 2]);
    change(&mut patches);
    let kernel = Value::Dict([("Patch".to_owned(), patches.to_value())].into());
    plist::write(&Value::Dict([("Kernel".to_owned(), kernel)].into())).unwrap()
}

/// A made-up file with the form of `patches.plist` of AMD_Vanilla. The bytes to find are
/// invented. It can never start a PC.
pub fn amd_file(change: impl Fn(&mut Vec<KernelPatch>)) -> Vec<u8> {
    let patch = |comment: &str, min: &str, max: &str, replace: &[u8], enabled| KernelPatch {
        Arch: "x86_64".into(),
        Comment: format!("made up | {comment} | {min}"),
        Count: 1,
        Enabled: enabled,
        Find: vec![0x90; replace.len()].into(),
        Identifier: "kernel".into(),
        MinKernel: min.into(),
        MaxKernel: max.into(),
        Replace: replace.into(),
        ..KernelPatch::default()
    };
    let mut patches = vec![
        patch("algrey | cpuid_cores_per_package", "17.0.0", "18.99.99", &[0xb8, 0, 0, 0, 0, 0], true),
        patch("algrey | cpuid_cores_per_package", "19.0.0", "21.99.99", &[0xba, 0, 0, 0, 0, 0], true),
        patch("algrey | cpuid_cores_per_package", "22.0.0", "22.3.99", &[0xba, 0, 0, 0, 0, 0x90], true),
        patch("algrey | cpuid_cores_per_package", "22.4.0", "25.99.99", &[0xba, 0, 0, 0, 0], true),
        patch("algrey | _mtrr_update_action | PAT", "17.0.0", "25.99.99", &[1, 2, 3], true),
        patch("Shaneee | _mtrr_update_action | PAT", "17.0.0", "25.99.99", &[1, 2, 4], false),
        patch("CaseySJ | IOPCIIsHotplugPort", "20.0.0", "25.99.99", &[1, 2, 5], false),
        patch("Visual | non-monotonic time panic", "21.0.0", "25.99.99", &[1, 2, 6], true),
    ];
    while patches.len() < EXPECTED_PATCHES {
        patches.push(patch("other", "17.0.0", "", &[7, 7, 7], true));
    }
    change(&mut patches);
    let kernel = Value::Dict([("Patch".to_owned(), patches.to_value())].into());
    plist::write(&Value::Dict([("Kernel".to_owned(), kernel)].into())).unwrap()
}
