//! What `hackbook-compat` calls possible, taken through every other crate with the real tables.
//! A PC that passes the choice of macOS must not fail afterwards. All PCs, ACPI tables and kext
//! metadata are made up, and none was ever installed.
//!
//! The short test runs always. The long one looks at some thousand PCs and prints what fails:
//! `cargo test -p hackbook-config --test config every_kind -- --ignored --nocapture`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use hackbook_acpi::{AcpiInput, RawTable, TableSource};
use hackbook_compat::{assess_with_models, resolve};
use hackbook_config::*;
use hackbook_data::HardwareData;
use hackbook_kexts::{BundleMeta, KextCatalogue, KextChoices, KextInput};
use hackbook_smbios::choose_model;
use hackbook_types::*;

use crate::pcs::read_amd;

fn data() -> &'static HardwareData {
    HardwareData::bundled().unwrap()
}

/// Metadata for every kext of the real table, as in `hackbook-prepare`'s tests.
fn catalogue() -> &'static KextCatalogue {
    static CATALOGUE: OnceLock<KextCatalogue> = OnceLock::new();
    CATALOGUE.get_or_init(|| {
        let table: serde_json::Value = serde_json::from_str(include_str!("../../../kexts/data/kexts.json")).unwrap();
        let rows = table["kexts"].as_array().unwrap();
        let short = |path: &str| path.rsplit('/').next().unwrap().trim_end_matches(".kext").to_owned();
        let identifier = |bundle: &serde_json::Value| match bundle["identifier"].as_str() {
            Some(known) => known.to_owned(),
            None => format!("test.hackbook.{}", short(bundle["path"].as_str().unwrap())),
        };
        let mut bundles = Vec::new();
        for build in rows.iter().flat_map(|row| row["builds"].as_array().unwrap()) {
            let Some(component) = build["component"].as_str() else { continue };
            for bundle in build["bundles"].as_array().unwrap() {
                let path = bundle["path"].as_str().unwrap();
                let program = format!("Contents/MacOS/{}", short(path));
                bundles.push(BundleMeta {
                    component: component.parse().unwrap(),
                    path: path.parse().unwrap(),
                    identifier: identifier(bundle),
                    version: "1.0.0".into(),
                    plist: "Contents/Info.plist".parse().unwrap(),
                    executable: (bundle["codeless"] != true).then(|| program.parse().unwrap()),
                    libraries: BTreeMap::new(),
                    pci: vec![],
                });
            }
        }
        KextCatalogue { bundles }
    })
}

/// A main table with a bridge that has the clock, and a controller for a laptop.
fn acpi_tables(amd: bool, laptop: bool) -> Vec<RawTable> {
    fn sized(op: &[u8], body: Vec<u8>) -> Vec<u8> {
        let all = body.len() + 2;
        [op, &[0x40 | (all & 15) as u8, (all >> 4) as u8], &body].concat()
    }
    let number = |value: u32| [&[0x0c][..], &value.to_le_bytes()].concat();
    let name = |name: &[u8; 4], value: Vec<u8>| [&[0x08], &name[..], &value].concat();
    let device = |own: &[u8; 4], parts: &[Vec<u8>]| sized(&[0x5b, 0x82], [own.to_vec(), parts.concat()].concat());
    // `PNP0A08`, `PNP0B00` and `PNP0C09` as numbers.
    let hid = |last: [u8; 2]| name(b"_HID", number(u32::from_le_bytes([0x41, 0xd0, last[0], last[1]])));
    let place = if amd { 0x14_0003 } else { 0x1f_0000 };
    let mut inside = vec![name(b"_ADR", number(place)), device(b"RTC_", &[hid([0x0b, 0x00])])];
    if laptop {
        inside.push(device(b"H_EC", &[hid([0x0c, 0x09])]));
    }
    let bridge = device(if amd { b"SBRG" } else { b"LPCB" }, &inside);
    let root = device(b"PCI0", &[hid([0x0a, 0x08]), bridge]);
    let processors: Vec<_> = (0..4).map(|n| sized(&[0x5b, 0x83], vec![b'P', b'R', b'0', b'0' + n, n, 0x10, 0x18, 0, 0, 6])).collect();
    let body = sized(&[0x10], [b"\\_SB_".to_vec(), processors.concat(), root].concat());
    let length = (36 + body.len()) as u32;
    let mut bytes = [
        &b"DSDT"[..], &length.to_le_bytes(), &[2, 0], b"FAKEPC", b"MADE UP ", &1_u32.to_le_bytes(), b"TEST", &1_u32.to_le_bytes(), &body,
    ]
    .concat();
    bytes[9] = bytes.iter().fold(0_u8, |sum, b| sum.wrapping_add(*b)).wrapping_neg();
    vec![RawTable(bytes)]
}

fn key(bus: u8, device: u8, function: u8) -> DeviceKey {
    DeviceKey::pci(PciAddress { segment: 0, bus, device, function })
}

fn known<T>(value: T) -> Fact<T> {
    Fact::measured(value, "test")
}

/// The board that a processor usually has.
fn usual_chipset(codename: CpuCodename) -> ChipsetClass {
    use ChipsetClass as C;
    use CpuGeneration as G;
    match codename.generation() {
        G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::Haswell | G::Broadwell if codename.is_hedt() => C::IntelHedtOld,
        G::Skylake | G::KabyLake | G::CascadeLake | G::CooperLake if codename.is_hedt() => C::IntelHedtModern,
        G::Penryn | G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::Haswell | G::Broadwell | G::Skylake
        | G::KabyLake | G::AmberLake => C::IntelOld,
        G::CoffeeLake | G::WhiskeyLake => C::Intel300,
        G::CometLake => C::Intel400,
        G::IceLake if !codename.is_hedt() => C::IceLake,
        G::TigerLake | G::RocketLake => C::Intel500,
        G::AlderLake => C::Intel600,
        G::RaptorLake => C::Intel700,
        G::Zen | G::ZenPlus if codename.is_hedt() => C::Amd300,
        G::Zen2 | G::Zen3 if codename.is_hedt() => C::Trx40,
        G::Zen | G::ZenPlus | G::Zen2 | G::Zen3 | G::Zen3Plus => C::Amd400,
        G::Zen4 | G::Zen5 if codename.is_hedt() => C::AmdHedtModern,
        G::Zen4 | G::Zen5 => C::Amd600,
        _ => C::Unsupported,
    }
}

fn pc(form: FormFactor, codename: CpuCodename, line: SkuLine, number: &str, suffix: &str) -> HardwareProfile {
    use CpuGeneration as G;
    let laptop = form == FormFactor::Laptop;
    let generation = codename.generation();
    let old = matches!(
        generation,
        G::Penryn | G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::AmdFamily15h | G::AmdFamily16h | G::IntelAtom
    );
    let low = if line == SkuLine::PentiumCeleron { "Pentium " } else { "" };
    let mut pc = HardwareProfile {
        form_factor: known(form),
        has_internal_panel: matches!(form, FormFactor::Laptop | FormFactor::AllInOne).into(),
        has_battery: laptop.into(),
        started_through_opencore: Tri::No,
        cpu: CpuInfo {
            vendor: known(codename.vendor()),
            brand_raw: format!("Example {low}{number}{suffix}"),
            display_name: format!("Example {low}{number}{suffix}"),
            codename: known(codename),
            segment: Fact::inferred(codename.segment(), "test"),
            signature: Some(CpuSignature { family: 6, model: 1, stepping: 1 }),
            features: CpuFeatures { x86_64: Tri::Yes, sse4_2: Tri::Yes, avx2: (!old).into(), ..Default::default() },
            sku: Some(CpuSku {
                line,
                number: number.into(),
                prefix: None,
                suffix: (!suffix.is_empty()).then(|| suffix.into()),
                version: None,
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    pc.cpu.topology.packages = known(1);
    pc.cpu.topology.physical_cores = known(4);
    pc.firmware.boot_mode = known(BootMode::Uefi);
    pc.board.system_manufacturer = Some("Example".into());
    let class = usual_chipset(codename);
    pc.board.chipset = known(Chipset { name: "Example".into(), class, precision: ChipsetPrecision::Exact, lpc_id: None });
    let amd = codename.vendor() == CpuVendor::Amd;
    if amd {
        add(&mut pc, (0, 0x14, 3), "1022-790E", 0x06_0100);
    } else {
        add(&mut pc, (0, 0x1f, 0), "8086-A2C9", 0x06_0100);
    }
    let drive = add(&mut pc, (2, 0, 0), "15B7-5006", 0x01_0802);
    let id = Some("15B7-5006".parse().unwrap());
    pc.storage.push(StorageController { id, ..StorageController::new(drive.clone(), StorageMode::Nvme) });
    pc.drives.push(Drive {
        controller: Some(drive.clone()),
        bytes: Some(500_107_862_016),
        pci: id,
        external: Tri::No,
        ..Drive::new(DeviceKey::child(&drive, ChildKind::Drive, 0), "Example SSD 500GB")
    });
    pc
}

fn add(pc: &mut HardwareProfile, (bus, device, function): (u8, u8, u8), id: &str, class: u32) -> DeviceKey {
    let own = key(bus, device, function);
    let steps = if bus == 0 { vec![(device, function)] } else { vec![(bus % 32, 0), (device, function)] };
    pc.pci.push(PciFunction {
        address: Some(PciAddress { segment: 0, bus, device, function }),
        path: PciDevicePath::new(0, steps),
        class: Some(PciClass(class)),
        ..PciFunction::new(own.clone(), id.parse().unwrap())
    });
    own
}

fn graphics(pc: &mut HardwareProfile, place: (u8, u8, u8), kind: GpuKind, id: PciId) {
    let own = add(pc, place, &id.to_string(), 0x03_0000);
    let family = data().gpus.lookup(id).map(|facts| facts.family).unwrap_or_default();
    let name = format!("Example graphics {id}");
    let family = known(family);
    pc.gpus.push(Gpu { name, kind: known(kind), family, large_bar: known(false), ..Gpu::new(own, id) });
}

fn built_in(pc: &mut HardwareProfile, id: PciId) {
    graphics(pc, if id.vendor == 0x8086 { (0, 2, 0) } else { (8, 0, 0) }, GpuKind::Integrated, id);
}

fn card(pc: &mut HardwareProfile, id: PciId) {
    let bus = 0x10 + pc.gpus.len() as u8;
    graphics(pc, (bus, 0, 0), GpuKind::Discrete, id);
}

const CONSENTS: [Consent; 7] = [
    Consent::ExperimentalRelease,
    Consent::RootPatching,
    Consent::LessProtection,
    Consent::NoSecurityUpdates,
    Consent::ExternalDrive,
    Consent::RiskyDrive,
    Consent::DriveModeChange,
];

/// Everything after the choice of macOS. A blocked ACPI plan is noted, and an empty one takes its
/// place, so that the later steps are looked at too.
fn follow(pc: &HardwareProfile, plan: &ResolvedPlan) -> Vec<String> {
    let mut failures = Vec::new();
    let mac = match choose_model(pc, plan, data(), None) {
        Ok(mac) => mac,
        Err(error) => {
            failures.push(format!("smbios: {error:?}"));
            return failures;
        }
    };
    let amd = pc.cpu.vendor.or_unknown() == CpuVendor::Amd;
    let tables = acpi_tables(amd, pc.form_factor.or_unknown().is_portable());
    let mut acpi = hackbook_acpi::plan(&AcpiInput {
        tables: &tables,
        source: TableSource::LivePc,
        direct_start_confirmed: true,
        profile: pc,
        resolved: plan,
        model: Some(&mac.model),
        asked: Default::default(),
        pretend_network: None,
    });
    if acpi.is_blocked() {
        let blocked = acpi.results.iter().filter(|result| result.outcome == AcpiOutcome::Blocked);
        failures.extend(blocked.map(|result| result.reason.to_string()));
        acpi = AcpiPlan::default();
    }
    let kexts = hackbook_kexts::plan_kexts(&KextInput {
        profile: pc,
        plan,
        smbios: &mac,
        acpi: &acpi.hints,
        catalogue: catalogue(),
        data: data(),
        usb_map: None,
        choices: &KextChoices::default(),
    });
    let kexts = match kexts {
        Ok(kexts) => kexts,
        Err(error) => {
            failures.push(format!("kexts: {error:?}"));
            return failures;
        }
    };
    for notice in kexts.notices.iter().filter(|notice| notice.severity == Severity::Blocker) {
        failures.push(notice.key.to_string());
    }
    let identity = IdentityFields {
        model: mac.model.clone(),
        serial: Private::new("TESTSERIAL01".into()),
        board_serial: Private::new("TESTBOARDSERIAL01".into()),
        uuid: Private::new("01234567-89AB-4CDE-8F01-23456789ABCD".into()),
        rom: Private::new([0x02, 0xde, 0xad, 0xbe, 0xef, 0x01]),
    };
    static PATCHES: OnceLock<amd::AmdPatches> = OnceLock::new();
    let patches = PATCHES.get_or_init(|| read_amd(|_| {}).unwrap());
    let config = generate(&ConfigInput {
        profile: pc,
        data: data(),
        plan,
        mac: &mac,
        identity: &identity,
        acpi: &acpi,
        kexts: &kexts,
        build: BuildProfile::Install,
        opencore_version: OPENCORE_VERSION,
        amd_patches: [Need::AmdKernelPatches, Need::ClockPatches].iter().any(|need| plan.needs.contains(need)).then_some(patches),
        network_patches: None,
        settings: ConfigSettings::default(),
        variants: &[],
    });
    failures.extend(config.err().map(|error| format!("config: {error:?}")));
    failures
}

/// What compat calls possible although the app can't build it yet. Compat was asked to say so.
/// Each of these ends in a plain message, never in a half finished stick.
const NOT_YET: [&str; 5] = [
    // Boards for high-end desktops and servers.
    "acpi.reason.highEndDesktop",
    // The licence of NootRX forbids what Hackbook does.
    "kexts.gpuDriverNotYet",
    "config: NeedNotMet { need: GraphicsDriver(Noot",
    // Polaris 12 cards that no table lists, and Coffee Lake graphics other than UHD 630 on
    // High Sierra.
    "config: NoGraphicsIdentity",
    // Servers with Ice Lake.
    "config: UnknownChipset",
];

#[derive(Default)]
struct Outcome {
    plans: usize,
    /// What went wrong, with which PC and for which releases.
    failures: BTreeMap<String, BTreeMap<String, BTreeSet<u8>>>,
}

impl Outcome {
    /// Every release that compat offers, with the display that compat picks.
    fn add(&mut self, name: &str, pc: &HardwareProfile) {
        let no_model = |plan: &ResolvedPlan| choose_model(pc, plan, data(), None).err().and_then(|error| error.no_model());
        let report = assess_with_models(pc, data(), &no_model).unwrap();
        if !report.blockers.is_empty() {
            return;
        }
        for verdict in report.releases.iter().filter(|verdict| verdict.status != ReleaseStatus::NotPossible) {
            let choices = Choices {
                release: verdict.release,
                pinned: None,
                install_drive: Some(pc.drives[0].key.clone()),
                display: None,
                consents: CONSENTS.into(),
            };
            let plan = resolve(pc, &report, &choices, data()).unwrap_or_else(|error| panic!("{name}: {error}"));
            self.plans += 1;
            for failure in follow(pc, &plan) {
                let pcs = self.failures.entry(failure).or_default();
                pcs.entry(name.to_owned()).or_default().insert(verdict.release.darwin_major());
            }
        }
    }
}

fn id(text: &str) -> PciId {
    text.parse().unwrap()
}

/// A processor, the shape of the PC, its built-in graphics and its card.
type Kind = (CpuCodename, FormFactor, Option<&'static str>, Option<&'static str>);

fn made_up((codename, form, own, own_card): Kind, line: Option<SkuLine>) -> (String, HardwareProfile) {
    let suffix = if codename.segment() == CpuSegment::Mobile { "H" } else { "" };
    let (usual, number) = match codename.vendor() {
        CpuVendor::Amd => (SkuLine::Ryzen, "5600"),
        _ => (SkuLine::Core, "8700"),
    };
    let line = line.unwrap_or(usual);
    let mut pc = pc(form, codename, line, number, suffix);
    own.into_iter().for_each(|own| built_in(&mut pc, id(own)));
    own_card.into_iter().for_each(|own| card(&mut pc, id(own)));
    (format!("{codename:?} {line:?} {form:?} {} {}", own.unwrap_or("-"), own_card.unwrap_or("-")), pc)
}

/// PCs that the app is made for. Nothing here may fail, on no release that compat offers. The ones at the end
/// need a driver that is installed in macOS.
#[test]
fn what_compat_offers_gets_its_settings() {
    use CpuCodename as C;
    use FormFactor::{AllInOne, Desktop, Laptop, MiniPc};
    const RADEON: Option<&str> = Some("1002-67DF");
    let kinds: [Kind; 41] = [
        (C::SandyBridge, MiniPc, Some("8086-010A"), None),
        (C::CoffeeLakeS, Desktop, Some("8086-3E92"), Some("1002-6981")),
        (C::CoffeeLakeS, Desktop, Some("8086-3E92"), Some("1002-6985")),
        (C::Vermeer, Desktop, None, Some("1002-6987")),
        (C::SandyBridge, MiniPc, Some("8086-0112"), None),
        (C::SandyBridge, Laptop, Some("8086-0122"), None),
        (C::IvyBridge, Laptop, Some("8086-0166"), None),
        (C::Haswell, Desktop, Some("8086-0412"), RADEON),
        (C::BroadwellU, Laptop, Some("8086-1616"), None),
        (C::Broadwell, Desktop, Some("8086-1622"), RADEON),
        (C::Skylake, MiniPc, Some("8086-1912"), None),
        (C::KabyLakeR, Laptop, Some("8086-5917"), None),
        (C::AmberLakeY, MiniPc, Some("8086-87C0"), None),
        (C::AmberLakeY, Desktop, Some("8086-87C0"), RADEON),
        (C::CoffeeLakeS, Desktop, Some("8086-3E92"), None),
        (C::CoffeeLakeS, Desktop, Some("8086-3E92"), RADEON),
        (C::CoffeeLakeS, Desktop, Some("8086-3E96"), RADEON),
        (C::CoffeeLakeS, MiniPc, Some("8086-3E91"), None),
        (C::CoffeeLakeH, Laptop, Some("8086-3E9B"), None),
        (C::CometLakeS, AllInOne, Some("8086-9BC8"), None),
        (C::IceLakeU, Laptop, Some("8086-8A52"), None),
        (C::IceLakeU, Desktop, Some("8086-8A52"), None),
        (C::IceLakeU, Desktop, Some("8086-8A52"), RADEON),
        (C::TigerLakeH, Desktop, None, RADEON),
        (C::RocketLakeS, Desktop, Some("8086-4C8A"), Some("1002-73FF")),
        (C::AlderLakeS, Desktop, Some("8086-4680"), Some("1002-73FF")),
        (C::Vermeer, Desktop, None, RADEON),
        (C::AmdFamily15h, Desktop, None, RADEON),
        (C::TigerLakeUp3, Laptop, Some("8086-9A49"), None),
        (C::AlderLakeP, Laptop, Some("8086-46A6"), None),
        (C::RaptorLakeP, Laptop, Some("8086-A7A0"), None),
        (C::AlderLakeS, Desktop, Some("8086-4680"), None),
        (C::AlderLakeS, Desktop, Some("8086-4680"), Some("10DE-2504")),
        (C::CoffeeLakeS, Desktop, Some("8086-3E92"), Some("10DE-1F08")),
        (C::Vermeer, Desktop, None, Some("10DE-2504")),
        (C::Skylake, Desktop, None, Some("10DE-1C82")),
        (C::Skylake, Desktop, None, Some("10DE-13C2")),
        (C::IvyBridge, Desktop, Some("8086-0162"), Some("10DE-11C0")),
        (C::Haswell, Desktop, Some("8086-0412"), None),
        (C::CoffeeLakeS, Desktop, None, Some("1002-6798")),
        (C::Vermeer, Desktop, None, Some("1002-67B1")),
    ];
    let mut outcome = Outcome::default();
    for kind in kinds {
        let (name, pc) = made_up(kind, None);
        let before = outcome.plans;
        outcome.add(&name, &pc);
        assert!(outcome.plans > before, "{name} is not possible at all");
    }
    assert!(outcome.failures.is_empty(), "{:#?}", outcome.failures);
}

/// No processor may be offered in the report and then end in an error, on no release. The PC has a card that every
/// one of them can use, so only the processor and its usual board decide. Servers with Ice Lake are left out: no source
/// has settings for them, and `hackbook-prepare` says so before anybody chooses a macOS.
#[test]
fn every_processor_that_compat_offers_gets_its_settings() {
    let mut outcome = Outcome::default();
    for codename in CpuCodename::ALL.iter().copied().filter(|codename| codename.is_known() && *codename != CpuCodename::IceLakeSp) {
        let intel = codename.vendor() != CpuVendor::Amd;
        let form = if codename.segment() == CpuSegment::Mobile { FormFactor::Laptop } else { FormFactor::Desktop };
        for line in [None, intel.then_some(SkuLine::PentiumCeleron)] {
            let (name, pc) = made_up((codename, form, None, Some("1002-67DF")), line);
            outcome.add(&name, &pc);
        }
    }
    assert!(outcome.plans > 500, "{}", outcome.plans);
    assert!(outcome.failures.is_empty(), "{:#?}", outcome.failures);
}

fn own_graphics(generation: CpuGeneration) -> Option<&'static str> {
    use CpuGeneration as G;
    Some(match generation {
        G::SandyBridge => "8086-0126",
        G::IvyBridge => "8086-0162",
        G::Haswell => "8086-0412",
        G::Broadwell => "8086-1616",
        G::Skylake => "8086-1912",
        G::KabyLake | G::AmberLake => "8086-5912",
        G::CoffeeLake | G::WhiskeyLake => "8086-3E92",
        G::CometLake => "8086-9BC8",
        G::IceLake => "8086-8A52",
        G::TigerLake => "8086-9A49",
        G::RocketLake => "8086-4C8A",
        G::AlderLake => "8086-4680",
        G::RaptorLake => "8086-A780",
        G::Zen | G::ZenPlus | G::Zen2 | G::Zen3 => "1002-1638",
        G::Zen3Plus | G::Zen4 => "1002-1681",
        _ => return None,
    })
}

fn processors_for(family: GpuFamily) -> &'static [CpuCodename] {
    use CpuCodename as C;
    use GpuFamily as F;
    match family {
        F::SandyBridge => &[C::SandyBridge],
        F::IvyBridge => &[C::IvyBridge],
        F::Haswell => &[C::Haswell, C::HaswellUlt],
        F::Broadwell => &[C::Broadwell, C::BroadwellU],
        F::Skylake => &[C::Skylake],
        F::KabyLake => &[C::KabyLake, C::KabyLakeR],
        F::AmberLake => &[C::AmberLakeY],
        F::CoffeeLake => &[C::CoffeeLakeS, C::CoffeeLakeH, C::WhiskeyLakeU],
        F::CometLake => &[C::CometLakeS, C::CometLakeH, C::CometLakeU],
        F::IceLake => &[C::IceLakeU],
        F::VegaApu => &[C::Cezanne, C::Picasso],
        F::RdnaApu => &[C::Rembrandt, C::Raphael],
        _ => &[],
    }
}

/// All processors, all built-in graphics, all cards and all network chips of our tables.
#[test]
#[ignore = "takes minutes"]
fn every_kind_of_pc() {
    use CpuCodename as C;
    const FORMS: [FormFactor; 4] = [FormFactor::Desktop, FormFactor::MiniPc, FormFactor::AllInOne, FormFactor::Laptop];
    const RADEON: Option<&str> = Some("1002-67DF");
    let mut pcs = Vec::new();
    for form in FORMS {
        for codename in C::ALL.iter().copied().filter(|codename| codename.is_known()) {
            let intel = codename.vendor() != CpuVendor::Amd;
            for line in [None, intel.then_some(SkuLine::PentiumCeleron), intel.then_some(SkuLine::Xeon)] {
                pcs.push(made_up((codename, form, None, RADEON), line));
                pcs.push(made_up((codename, form, own_graphics(codename.generation()), None), line));
                pcs.push(made_up((codename, form, own_graphics(codename.generation()), RADEON), line));
            }
        }
        for (own, facts) in data().gpus.exact.iter().filter(|(_, facts)| facts.kind != GpuKind::Discrete) {
            for codename in processors_for(facts.family) {
                for with_card in [None, RADEON] {
                    let (name, mut pc) = made_up((*codename, form, None, None), None);
                    built_in(&mut pc, *own);
                    with_card.into_iter().for_each(|with| card(&mut pc, id(with)));
                    pcs.push((format!("{name} {own} {}", with_card.unwrap_or("-")), pc));
                }
            }
        }
    }
    let boards: [Kind; 4] = [
        (C::CoffeeLakeS, FormFactor::Desktop, None, None),
        (C::IvyBridge, FormFactor::Desktop, None, None),
        (C::AlderLakeS, FormFactor::Desktop, Some("8086-4680"), None),
        (C::Vermeer, FormFactor::Desktop, None, None),
    ];
    for board in boards {
        for (own, facts) in data().gpus.exact.iter().filter(|(_, facts)| facts.kind != GpuKind::Integrated) {
            let (name, mut pc) = made_up(board, None);
            card(&mut pc, *own);
            pcs.push((format!("{name} {own} {:?}", facts.family), pc));
        }
        for row in &data().network {
            for device in &row.devices {
                let (name, mut pc) = made_up((board.0, board.1, None, RADEON), None);
                let place = match device {
                    HwId::Pci(device) => add(&mut pc, (3, 0, 0), &device.to_string(), 0x02_0000),
                    _ => DeviceKey::numbered(ChildKind::Other, 7),
                };
                let pci = matches!(device, HwId::Pci(_)).then(|| place.clone());
                let kind = if row.rule.starts_with("eth") { NetKind::Ethernet } else { NetKind::WiFi };
                pc.network.push(NetworkDevice { pci, ..NetworkDevice::new(place, kind, *device) });
                pcs.push((format!("{name} network {device:?}"), pc));
            }
        }
    }

    let mut outcome = Outcome::default();
    for (name, pc) in &pcs {
        outcome.add(name, pc);
    }
    println!("{} PCs, {} plans", pcs.len(), outcome.plans);
    for (failure, pcs) in &outcome.failures {
        println!("\n{failure}");
        pcs.iter().for_each(|(pc, releases)| println!("   {pc}: {releases:?}"));
    }
    let new = |failure: &&String| !NOT_YET.iter().any(|known| failure.starts_with(known));
    assert_eq!(outcome.failures.keys().filter(new).collect::<Vec<_>>(), Vec::<&String>::new());
}
