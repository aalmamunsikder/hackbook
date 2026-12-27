//! The rehearsal and the real plan must say the same, for many PCs and every macOS.

#[path = "../../../detect/tests/ordinary/mod.rs"]
mod ordinary;

use std::collections::BTreeMap;

use hackbook_compat::ResolveError;
use hackbook_detect::import_sniffer_report;
use hackbook_fetch::{Cancel, Catalogue, FetchError, FetchFailure, BUNDLED};
use hackbook_types::*;

use super::world::*;
use crate::rehearse::{rehearse, rehearse_with};
use crate::texts;
use crate::*;

/// The real catalogue, or a made-up one that has everything.
fn real() -> Catalogue {
    Catalogue::parse(BUNDLED).unwrap()
}

/// Reads nothing. Good for every PC without an AMD processor.
struct NoFiles(Catalogue);

impl CheckedFiles for NoFiles {
    fn catalogue(&self) -> &Catalogue {
        &self.0
    }

    fn read(&self, _: &ComponentId, _: &Cancel) -> Result<Vec<u8>, FetchFailure> {
        Err(FetchError::Storage(std::io::ErrorKind::NotFound).into())
    }
}

/// The PCs of the other tests, and 28 ordinary ones with the simple tables of the nearest.
fn pcs() -> Vec<(&'static str, TestPc)> {
    let mut all = Vec::from(TestPc::all());
    for pc in &ordinary::PCS {
        let mut test = match (pc.is_amd(), pc.laptop) {
            (true, _) => TestPc::amd_desktop(),
            (false, true) => TestPc::ice_lake_laptop(),
            (false, false) => TestPc::intel_desktop(),
        };
        test.profile = import_sniffer_report(&serde_json::to_vec(&pc.report()).unwrap()).unwrap().profile;
        // The person says so in the app, because no report can tell.
        test.profile.started_through_opencore = Tri::No;
        test.data = hackbook_data::HardwareData::bundled().unwrap();
        all.push((pc.name, test));
    }
    all
}

/// The way of the app: every drive and every yes, and then the real plan with real tables.
/// `None` if there is nothing to plan, or if only the tables are the problem.
fn real_answer(pc: &mut TestPc, release: MacRelease, files: &dyn CheckedFiles) -> Option<Result<(), Message>> {
    pc.choices.release = release;
    let drives: Vec<_> = pc.profile.drives.iter().map(|drive| drive.key.clone()).collect();
    let mut answer = None;
    for drive in drives {
        pc.choices.install_drive = Some(drive);
        pc.choices.consents.clear();
        let selected = loop {
            match pc.select() {
                Err(PrepareError::Choices { cause: ResolveError::ConsentRequired(consent), .. }) => {
                    assert!(pc.choices.consents.insert(consent));
                }
                other => break other,
            }
        };
        let result = match selected {
            Err(PrepareError::Choices { .. }) => continue,
            Err(error) => Err(error),
            Ok(_) => pc.plan_with(files, &pc.tables, &Run::quiet()).and_then(may_be_built),
        };
        match result {
            Ok(()) => return Some(Ok(())),
            Err(PrepareError::Acpi(results)) if hackbook_acpi::refused_without_tables(&pc.profile).is_none() => {
                assert!(!results.is_empty());
                return None;
            }
            Err(error) => answer = answer.or(Some(Err(error.user_error().message))),
        }
    }
    answer
}

/// The first thing that `build` looks at.
fn may_be_built(prepared: Prepared) -> Result<(), PrepareError> {
    match prepared.plan().offer.clone() {
        offer @ Offer::Never { .. } => Err(PrepareError::NotOffered { release: prepared.plan().target.release, offer }),
        _ => Ok(()),
    }
}

fn has_words(message: &Message) -> bool {
    let compat = hackbook_compat::texts::fill(message).is_some_and(|text| !text.next.is_empty());
    let own = compat || texts::fill(message).is_some_and(|text| !text.next.is_empty() && !text.body.contains('?'));
    own || hackbook_smbios::texts::fill(message).is_some()
}

fn agree(name: &str, pc: &mut TestPc, files: &dyn CheckedFiles) -> (usize, usize) {
    let report = pc.report();
    let foretold = rehearse_with(&pc.profile, &report, pc.data, files.catalogue(), &pc.extras);
    let (mut good, mut refused) = (0, 0);
    for verdict in &report.releases {
        let release = verdict.release;
        if verdict.status == ReleaseStatus::NotPossible {
            assert!(!foretold.contains_key(&release), "{name}, {release}");
            continue;
        }
        let Some(real) = real_answer(pc, release, files) else { continue };
        assert_eq!(foretold.get(&release), real.as_ref().err(), "{name}, {release}");
        match real {
            Ok(()) => good += 1,
            Err(message) => {
                println!("  {release}: {} {:?}", message.key, message.args);
                assert!(has_words(&message), "{name}, {release}: {}", message.key);
                refused += 1;
            }
        }
    }
    (good, refused)
}

#[test]
fn the_rehearsal_and_the_plan_agree_with_every_driver() {
    let net = Net::new();
    let fetcher = net.fetcher();
    let mut sums = (0, 0);
    for (name, mut pc) in pcs() {
        // The patches for AMD are here before the plan, as in the app.
        if pc.profile.cpu.vendor.or_unknown() == CpuVendor::Amd {
            fetch_patches(&fetcher);
        }
        let (good, refused) = agree(name, &mut pc, &fetcher);
        println!("{name}: {good} {refused}");
        sums = (sums.0 + good, sums.1 + refused);
    }
    assert!(sums.0 > 60 && sums.1 > 5, "{sums:?}");
}

fn fetch_patches(fetcher: &hackbook_fetch::Fetcher<'_>) {
    let mut pc = TestPc::amd_desktop();
    pc.choices.release = MacRelease::Sonoma;
    fetch_for_plan(&pc.select().unwrap().resolved, fetcher, &Run::quiet()).unwrap();
}

#[test]
fn the_rehearsal_and_the_plan_agree_with_the_real_catalogue() {
    let files = NoFiles(real());
    let mut good = 0;
    for (name, mut pc) in pcs() {
        // These need the file with the AMD patches, and here is none.
        let patched = pc.profile.cpu.vendor.or_unknown() == CpuVendor::Amd || hackbook_types::has_old_clocks(&pc.profile.cpu, false);
        if !patched {
            let (fine, refused) = agree(name, &mut pc, &files);
            println!("{name}: {fine} {refused}");
            good += fine;
        }
    }
    assert!(good > 10, "{good}");
}

fn foretell(pc: &TestPc, catalogue: &Catalogue) -> BTreeMap<MacRelease, Message> {
    rehearse_with(&pc.profile, &pc.report(), pc.data, catalogue, &pc.extras)
}

/// Nobody has read the file with the patches yet. The catalogue tells whether it is ours.
#[test]
fn the_rehearsal_knows_the_patches_for_amd() {
    let pc = TestPc::amd_desktop();
    assert_eq!(foretell(&pc, &Net::new().catalogue), BTreeMap::new());
    // The list inside the program is for the real file, not for the made-up one.
    let of_another_file = rehearse(&pc.profile, &pc.report(), pc.data, &Net::new().catalogue);
    assert!(!of_another_file.is_empty());
    assert!(of_another_file.values().all(|message| message.key.as_str() == "prepare.amdPatches"));
    let real = rehearse(&pc.profile, &pc.report(), pc.data, &real());
    assert!(!real.values().any(|message| message.key.as_str() == "prepare.amdPatches"), "{real:?}");
    // Old workstations from Intel take three patches out of the same file.
    let (_, old) = pcs().into_iter().find(|(_, pc)| hackbook_types::has_old_clocks(&pc.profile.cpu, false)).unwrap();
    let told = rehearse(&old.profile, &old.report(), old.data, &self::real());
    assert!(!told.values().any(|message| message.key.as_str() == "prepare.amdPatches"), "{told:?}");
    let none = Net::with(|json| json["components"].as_array_mut().unwrap().retain(|item| item["id"] != "amd-vanilla"));
    let none = foretell(&pc, &none.catalogue);
    assert!(!none.is_empty() && none.values().all(|message| message.key.as_str() == "prepare.amdPatches"));
}

/// Every macOS that could be built otherwise asks for the modern way. If something else is in
/// the way too, nobody has to change this risky setting for nothing.
#[test]
fn a_pc_that_starts_in_the_old_way_is_told_before_the_build() {
    let net = Net::new();
    let mut pc = TestPc::intel_desktop();
    assert_eq!(foretell(&pc, &net.catalogue), BTreeMap::new());
    pc.profile.firmware.boot_mode = Fact::measured(BootMode::Legacy, "test");
    let told = foretell(&pc, &net.catalogue);
    assert!(told.contains_key(&MacRelease::Sonoma));
    assert!(told.values().all(|message| message.key.as_str() == "prepare.oldBiosMode"), "{told:?}");
    let words = texts::fill(&told[&MacRelease::Sonoma]).unwrap();
    assert!(words.body.contains("OpenCore") && words.next.contains("UEFI"));
    // The system may not start after it, and the PC can't go on without one that does.
    assert!(words.next.contains("change it back") && words.next.contains("installed in the new way"), "{}", words.next);

    let broken = Net::with(|json| json["components"].as_array_mut().unwrap().retain(|item| item["id"] != "lilu"));
    let told = foretell(&pc, &broken.catalogue);
    assert!(told.values().all(|message| message.key.as_str() == "kexts.missing.base"), "{told:?}");
    // An unknown way of starting is not the old one.
    pc.profile.firmware.boot_mode = Fact::default();
    assert_eq!(foretell(&pc, &net.catalogue), BTreeMap::new());
}

/// A question that the app asks is not a gap, and neither is a PC without a fitting drive.
#[test]
fn only_gaps_in_hackbook_are_told() {
    let catalogue = Net::new().catalogue;
    let mut pc = TestPc::intel_desktop();
    pc.profile.form_factor = Fact::default();
    assert_eq!(foretell(&pc, &catalogue), BTreeMap::new());
    let mut pc = TestPc::intel_desktop();
    pc.profile.drives.clear();
    assert_eq!(foretell(&pc, &catalogue), BTreeMap::new());
}

/// The same input gives the same answer, and no number of the made-up identity gets out.
#[test]
fn a_rehearsal_keeps_its_numbers() {
    let (pc, catalogue) = (TestPc::intel_desktop(), real());
    let told = foretell(&pc, &catalogue);
    assert_eq!(told, foretell(&pc, &catalogue));
    let text = format!("{told:?}");
    assert!(!text.contains("PlatformInfo") && !text.contains("MacIdentity"), "{text}");
}

/// The same PC with another graphics chip as its only one.
fn only_graphics(mut pc: TestPc, place: (u8, u8, u8), kind: GpuKind, id: &str) -> TestPc {
    pc.profile.gpus.clear();
    pc.profile.monitors.clear();
    pc.profile.pci.retain(|function| function.class.is_none_or(|class| class.0 >> 16 != 3));
    pc.graphics(place, kind, id);
    pc
}

fn with_codename(mut pc: TestPc, name: CpuCodename) -> TestPc {
    pc.profile.cpu.codename = Fact::measured(name, "test");
    pc
}

/// Everything that stops a plan and needs no tables is known before anybody chooses a macOS.
#[test]
fn every_refusal_without_tables_is_foretold() {
    use CpuCodename as C;
    let all = Net::new();
    let card = |pc, id| only_graphics(pc, (1, 0, 0), GpuKind::Discrete, id);
    let no_chipset = |mut pc: TestPc| {
        pc.profile.board.chipset = Fact::default();
        pc
    };
    let mut no_cores = TestPc::amd_desktop();
    no_cores.profile.cpu.topology.physical_cores = Fact::default();
    let mut nameless_amd = TestPc::amd_desktop();
    nameless_amd.profile.cpu.codename = Fact::default();
    for (pc, key) in [
        (no_cores, "prepare.factMissing"),
        (nameless_amd, "prepare.processorNotKnown"),
        // Drivers that volunteers wrote.
        (card(TestPc::intel_desktop(), "1002-73DF"), "kexts.gpuDriverNotYet"),
        // Cards of the family Polaris 12 without an id that fits.
        (card(TestPc::intel_desktop(), "1002-6986"), "prepare.noGraphicsSettings"),
        // Settings for the memory.
        (no_chipset(with_codename(TestPc::intel_desktop(), C::IceLakeSp)), "prepare.chipsetNotKnown"),
    ] {
        let report = pc.report();
        let possible = report.releases.iter().filter(|verdict| verdict.status != ReleaseStatus::NotPossible).count();
        let told = foretell(&pc, &all.catalogue);
        assert!(possible > 0 && told.len() == possible, "{key}: {possible} {told:?}");
        assert!(told.values().all(|message| message.key.as_str() == key && has_words(message)), "{key}: {told:?}");
    }

    // The driver for the format of Apple's installer, in the kind for old processors.
    let old = with_codename(TestPc::intel_desktop(), C::SandyBridge);
    assert_eq!(foretell(&old, &all.catalogue), BTreeMap::new());
    let none = Net::with(|json| json["components"].as_array_mut().unwrap().retain(|item| !item.to_string().contains("HfsPlusLegacy")));
    let told = foretell(&old, &none.catalogue);
    assert!(!told.is_empty() && told.values().all(|message| message.key.as_str() == "prepare.installerDriver"), "{told:?}");
}

/// Files from before have a driver that stops such a processor before the start menu. So new ones are offered.
#[test]
fn old_files_with_the_wrong_driver_for_the_installer_are_told() {
    let net = Net::new();
    let told = |pc: &TestPc, parts: &[&str]| -> Vec<NewDriver> {
        let report = pc.report();
        let old = parts.iter().map(|id| (id.parse().unwrap(), "1".to_owned())).collect();
        let found = new_drivers(&pc.selection(&report), &pc.select().unwrap(), &net.catalogue, &old).unwrap();
        found.into_iter().filter(|driver| driver.file.ends_with(".efi")).collect()
    };
    let mut old = with_codename(TestPc::intel_desktop(), CpuCodename::IvyBridge);
    old.profile.cpu.display_name = "Intel Core i3-3220".into();
    let legacy = NewDriver { file: "HfsPlusLegacy.efi".into(), device: Some("Intel Core i3-3220".into()) };
    assert_eq!(told(&old, &["hfsplus"]), [legacy]);
    assert_eq!(told(&old, &["hfspluslegacy"]), []);
    assert_eq!(told(&old, &["opencore"]), []);
    assert_eq!(told(&TestPc::intel_desktop(), &["hfsplus"]), []);
}

/// The release of VoodooI2C does not know the controller of a laptop with the 11th generation.
#[test]
fn old_files_with_a_touchpad_driver_that_does_not_fit_are_told() {
    let all = real();
    let told = |controller: &str, parts: &[&str]| -> Vec<String> {
        let mut pc = TestPc::ice_lake_laptop();
        pc.function((0, 0x15, 1), controller, 0x0C_8000);
        pc.profile.input.push(touchpad("ELAN0001", Bus::I2c));
        let report = pc.report();
        let old = parts.iter().map(|id| (id.parse().unwrap(), "1".to_owned())).collect();
        let found = new_drivers(&pc.selection(&report), &pc.select().unwrap(), &all, &old).unwrap();
        found.into_iter().map(|driver| driver.file).filter(|file| file.contains("I2C")).collect()
    };
    assert_eq!(told("8086-A0E9", &["voodooi2c"]), ["VoodooI2C-Gen11.kext"]);
    assert_eq!(told("8086-A0E9", &["voodooi2c-gen11"]), [""; 0]);
    assert_eq!(told("8086-9D61", &["voodooi2c"]), [""; 0]);
}

fn touchpad(hid: &str, transport: Bus) -> InputDevice {
    InputDevice {
        key: DeviceKey::numbered(ChildKind::Input, 0),
        name: "Touchpad".into(),
        kind: InputKind::Touchpad,
        transport,
        acpi_hid: Some(hid.into()),
        id: None,
        acpi_path: None,
        internal: Tri::Yes,
        smbus_capable: Tri::Unknown,
    }
}

/// A ThinkPad gets another driver than from Hackbook 1.4.0. The person can have the one from before back, and an
/// older ThinkPad can ask for the new one.
#[test]
fn the_touchpad_of_a_thinkpad_has_two_drivers() {
    use hackbook_config::variants::{Extra, VariantId as V};
    let net = Net::new();
    let plan = |codename, hid: &str, tries: &[V]| {
        let mut pc = with_codename(TestPc::ice_lake_laptop(), codename);
        pc.function((0, 0x1F, 4), "8086-34A3", 0x0C_0500);
        pc.profile.input.push(touchpad(hid, Bus::Ps2));
        pc.extras.variants = tries.to_vec();
        pc.plan(&net).unwrap()
    };
    let kexts = |prepared: &Prepared| prepared.plan().kexts.iter().map(|kext| kext.bundle_path.to_string()).filter(|path| path.contains("Voodoo") || path.contains("RMI")).collect::<Vec<_>>();
    let offered = |prepared: &Prepared, id| prepared.summary().variants.iter().any(|variant| variant.id == id);
    // A touchpad that is not in the list has the drivers of 1.4.0.
    let before = kexts(&plan(CpuCodename::IceLakeU, "LEN0001", &[]));
    let new = plan(CpuCodename::IceLakeU, "LEN0071", &[]);
    assert!(kexts(&new).contains(&"VoodooRMI.kext".to_owned()) && offered(&new, V::PlainTouchpad) && !offered(&new, V::Driver(Extra::SynapticsTouchpad)));
    let back = plan(CpuCodename::IceLakeU, "LEN0071", &[V::PlainTouchpad]);
    assert_eq!(kexts(&back), before);
    assert!(!offered(&back, V::PlainTouchpad) && !offered(&back, V::Driver(Extra::SynapticsTouchpad)));

    let asked = V::Driver(Extra::SynapticsTouchpad);
    let old = plan(CpuCodename::IceLakeU, "LEN0097", &[]);
    assert!(kexts(&old) == before && offered(&old, asked) && !offered(&old, V::PlainTouchpad));
    let old = plan(CpuCodename::IceLakeU, "LEN0097", &[asked]);
    assert!(kexts(&old) == kexts(&new) && !offered(&old, asked) && !offered(&old, V::PlainTouchpad));
}

/// Workstations, the first Core processors, the small ones and the newest ones. Without the name of
/// the board, the settings come from the processor.
#[test]
fn uncommon_intel_processors_can_be_built() {
    use CpuCodename as C;
    let all = Net::new();
    for codename in [
        C::Bloomfield, C::Gulftown, C::Lynnfield, C::Clarkdale, C::SandyBridgeE, C::IvyBridgeE, C::HaswellE, C::BroadwellE,
        C::SkylakeX, C::CascadeLakeX, C::CascadeLakeW, C::GeminiLake, C::JasperLake, C::MeteorLakeH, C::LunarLake, C::ArrowLakeS,
    ] {
        let mut pc = with_codename(TestPc::intel_desktop(), codename);
        pc.profile.board.chipset = Fact::default();
        let report = pc.report();
        assert!(report.releases.iter().any(|verdict| verdict.status != ReleaseStatus::NotPossible), "{codename:?}");
        assert_eq!(foretell(&pc, &all.catalogue), BTreeMap::new(), "{codename:?}");
    }
    let mut surface = TestPc::ice_lake_laptop();
    surface.profile.board.system_manufacturer = Some("Microsoft Corporation".into());
    surface.profile.board.system_model = Some("Surface Laptop 3".into());
    assert_eq!(foretell(&surface, &all.catalogue), BTreeMap::new());
}

/// A PC with one of the last Core 2 processors that starts the new way: High Sierra, and nothing newer.
#[test]
fn a_core_2_can_be_built_for_high_sierra() {
    let mut pc = with_codename(TestPc::intel_desktop(), CpuCodename::Penryn);
    pc.profile.board.chipset = Fact::default();
    let features = &mut pc.profile.cpu.features;
    (features.sse4_1, features.sse4_2, features.avx2) = (Tri::Yes, Tri::No, Tri::No);
    pc.profile.firmware.boot_mode = Fact::measured(BootMode::Uefi, "test");
    let report = pc.report();
    let possible: Vec<_> = report.releases.iter().filter(|verdict| verdict.status != ReleaseStatus::NotPossible).map(|verdict| (verdict.release, verdict.status)).collect();
    assert_eq!(possible, [(MacRelease::HighSierra, ReleaseStatus::Experimental)]);
    assert_eq!(foretell(&pc, &Net::new().catalogue), BTreeMap::new());
}

/// The first Threadrippers sit on X399, which needs the values of the first Ryzen boards. Later ones get a warning.
#[test]
fn threadrippers_can_be_built() {
    use CpuCodename as C;
    let all = Net::new();
    for (codename, chipset, warned) in [(C::Whitehaven, "X399", false), (C::Colfax, "X399", false), (C::CastlePeak, "TRX40", true)] {
        for known in [true, false] {
            let mut pc = with_codename(TestPc::amd_desktop(), codename);
            pc.profile.board.chipset = Fact::default();
            if known {
                let class = generous_data().chipsets.class_of(chipset, codename.generation());
                let chipset = Chipset { name: chipset.into(), class, precision: ChipsetPrecision::Exact, lpc_id: None };
                pc.profile.board.chipset = Fact::known(chipset, Confidence::Measured, "test");
            }
            assert_eq!(foretell(&pc, &all.catalogue), BTreeMap::new(), "{codename:?} {known}");
            let report = pc.report();
            let releases: Vec<_> = report.releases.iter().filter(|verdict| verdict.status != ReleaseStatus::NotPossible).collect();
            let told = |verdict: &&ReleaseVerdict| verdict.problems.iter().any(|p| p.key.as_str() == "compat.release.boardMayStop");
            assert!(!releases.is_empty() && releases.iter().all(|verdict| told(verdict) == warned), "{codename:?}");
        }
    }
}

/// What `compat` calls possible for these chips has settings in `config`.
#[test]
fn coffee_lake_graphics_have_settings_wherever_they_are_offered() {
    let all = Net::new();
    let mut old = 0;
    let ids = generous_data().gpus.exact.iter().filter(|(_, facts)| facts.family == GpuFamily::CoffeeLake);
    for id in ids.map(|(id, _)| id.to_string()) {
        for (pc, name) in [
            (TestPc::ice_lake_laptop(), CpuCodename::CoffeeLakeH),
            (TestPc::intel_desktop(), CpuCodename::CoffeeLakeS),
        ] {
            let pc = only_graphics(with_codename(pc, name), (0, 2, 0), GpuKind::Integrated, &id);
            assert_eq!(foretell(&pc, &all.catalogue), BTreeMap::new(), "{id}");
            let high_sierra = pc.report().release(MacRelease::HighSierra).unwrap().status;
            old += usize::from(high_sierra != ReleaseStatus::NotPossible);
        }
    }
    assert_eq!(old, 32);
}

/// One Realtek chip for 100 Mbit has no driver that anybody can download. The plan is made
/// without it, and every part of the answer says the same.
#[test]
fn a_cable_without_a_driver_does_not_stop_the_real_plan() {
    let files = NoFiles(real());
    let mut pc = TestPc::intel_desktop();
    pc.profile.network.clear();
    pc.profile.pci.retain(|function| function.class.is_none_or(|class| class.0 >> 16 != 2));
    pc.network(3, NetKind::Ethernet, "10EC-8137");
    assert_eq!(foretell(&pc, &files.0), BTreeMap::new());
    let prepared = pc.plan_with(&files, &pc.tables, &Run::quiet()).unwrap();
    assert!(matches!(prepared.summary().resolved.internet, InternetPlan::UsbAdapter | InternetPlan::NotSolved));
    let told = prepared.summary().notices.iter().find(|notice| notice.key.as_str() == "kexts.netNone").unwrap();
    let words = texts::fill(told).unwrap();
    assert!(words.next.contains("USB network adapter made for Mac before you start"), "{}", words.next);
}

/// The network table promises a cable or Wi-Fi only with a driver that can be downloaded and
/// that takes the device.
#[test]
fn the_catalogue_has_every_driver_of_the_network_table() {
    let catalogue = real();
    let kexts: serde_json::Value = serde_json::from_str(include_str!("../../../kexts/data/kexts.json")).unwrap();
    let rows = kexts["kexts"].as_array().unwrap();
    let data = hackbook_data::HardwareData::bundled().unwrap();
    let list = crate::catalogue::kext_catalogue(&catalogue).unwrap();
    let named = data.network.iter().flat_map(|row| row.releases.iter().map(move |(release, facts)| (row, *release, facts)));
    let mut count = 0;
    for (network, release, facts) in named {
        let Some(driver) = facts.driver.as_deref() else { continue };
        count += 1;
        let row = rows.iter().find(|row| row["id"] == *driver).unwrap_or_else(|| panic!("{driver}"));
        let fits = |part: &serde_json::Value| {
            let kernel: KernelRange = serde_json::from_value(part["kernel"].clone()).unwrap_or_default();
            kernel.overlaps(&release.kernel_range())
        };
        assert!(fits(row), "{driver} on {release}");
        let mut builds = row["builds"].as_array().unwrap().iter().filter(|build| fits(build)).peekable();
        assert!(builds.peek().is_some(), "{driver} on {release}");
        for build in builds {
            let id: ComponentId = build["component"].as_str().unwrap().parse().unwrap();
            assert!(catalogue.component(&id).is_some(), "{id}");
            let path = build["bundles"][0]["path"].as_str().unwrap().parse().unwrap();
            let known = &list.get(&id, &path).unwrap().pci;
            let unknown = network.devices.iter().filter_map(|id| id.pci());
            let unknown: Vec<_> = unknown.filter(|id| !known.is_empty() && !known.iter().any(|entry| entry.matches(*id))).collect();
            assert!(row["checksDevice"] != true || unknown.is_empty(), "{driver} on {release}: {unknown:?}");
        }
    }
    assert!(count > 40, "{count}");
}

/// The USB driver without code knows some controllers by their number. Our group has them all,
/// or such a PC would get no USB in macOS.
#[test]
fn the_group_of_usb_controllers_is_that_of_the_driver() {
    let catalogue: serde_json::Value = serde_json::from_slice(BUNDLED).unwrap();
    let item = catalogue["components"].as_array().unwrap().iter().find(|item| item["id"] == "xhci-unsupported").unwrap();
    let kexts = item["payload"]["kexts"].as_array().unwrap();
    let entries = kexts.iter().flat_map(|kext| kext["pciMatches"].as_array().unwrap());
    // Such as 0x7e7d8086: the device, then the vendor.
    let ids = entries.flat_map(|entry| entry.as_str().unwrap().split_whitespace()).map(|text| {
        let number = u32::from_str_radix(text.trim_start_matches("0x"), 16).unwrap();
        PciId::new((number & 0xffff) as u16, (number >> 16) as u16)
    });
    let ids: std::collections::BTreeSet<_> = ids.collect();
    let group = &hackbook_data::HardwareData::bundled().unwrap().pci_groups[&hackbook_data::PciGroup::XhciUnsupported];
    assert_eq!(&ids, group);
}

/// Without a card that macOS can use, the App Store and iMessage get a pretended port with the
/// address of the Mac. An adapter for a USB socket does not count, and one good card is enough.
#[test]
fn a_pc_without_a_usable_card_gets_a_pretended_port() {
    let files = NoFiles(real());
    let drivers = |cards: &[&str]| {
        let mut pc = TestPc::intel_desktop();
        pc.profile.network.clear();
        pc.profile.pci.retain(|function| function.class.is_none_or(|class| class.0 >> 16 != 2));
        cards.iter().zip(3..).for_each(|(id, bus)| pc.network(bus, NetKind::Ethernet, id));
        let prepared = pc.plan_with(&files, &pc.tables, &Run::quiet()).unwrap();
        let summary = prepared.summary();
        let has = |name: &str| summary.kexts.ordered.iter().any(|kext| kext.bundle_path.as_str().starts_with(name));
        let table = summary.acpi.tables.iter().any(|table| table.file_name.as_str() == "SSDT-NETWORK.aml");
        assert_eq!(has("NullEthernet"), table);
        (table, has("RealtekRTL8100"))
    };
    // MediaTek MT7902, as in some ASUS laptops.
    assert_eq!(drivers(&["14C3-7902"]), (true, false));
    assert_eq!(drivers(&[]), (true, false));
    assert_eq!(drivers(&["14C3-7902", "10EC-8136"]), (false, true));
}
