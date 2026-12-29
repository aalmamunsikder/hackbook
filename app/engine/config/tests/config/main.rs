//! The test cases of spec 05, section 7, adjusted to 00.

mod checks;
mod offers;
mod pcs;
mod samples;

use hackbook_config::amd::{AmdPatchError, AmdPatchIndex, AmdPatchRole, AmdPatches, EXPECTED_PATCHES};
use hackbook_config::plist::Value;
use hackbook_config::schema::{OcConfig, PickerMode, SecureBootModel};
use hackbook_config::variants::VariantId;
use hackbook_config::*;
use hackbook_data::HardwareData;
use hackbook_types::*;
use pcs::*;

fn hex(text: &str) -> Bytes {
    text.parse().unwrap()
}

/// The properties of a device: bytes as hex text, texts as they are.
fn properties(output: &ConfigOutput, path: &str) -> Vec<(String, String)> {
    let device = output.config.DeviceProperties.Add.get(path);
    device.into_iter().flatten().map(|(name, value)| (name.clone(), value.describe())).collect()
}

fn has(output: &ConfigOutput, path: &str, name: &str) -> Option<String> {
    properties(output, path).into_iter().find(|(key, _)| key == name).map(|(_, value)| value)
}

fn args(output: &ConfigOutput) -> String {
    nvram(output, APPLE, "boot-args").unwrap()
}

fn nvram(output: &ConfigOutput, guid: &str, name: &str) -> Option<String> {
    output.config.NVRAM.Add.get(guid)?.get(name).map(Value::describe)
}

fn drivers(output: &ConfigOutput) -> Vec<&str> {
    output.config.UEFI.Drivers.iter().map(|driver| driver.Path.as_str()).collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
}

fn notice(output: &ConfigOutput, key: &str) -> bool {
    output.notices.iter().any(|notice| notice.key.as_str() == key)
}

#[test]
fn t01_comet_lake_desktop_with_built_in_graphics() {
    let output = comet_lake_desktop().ok();
    // 00, R01: 00009B3E first, and 07009B3E only as an alternative.
    let expected = [
        ("AAPL,ig-platform-id", "00009B3E"), ("framebuffer-patch-enable", "01000000"), ("framebuffer-stolenmem", "00003001"),
    ];
    assert_eq!(properties(&output, IGPU), pairs(&expected));
    assert_eq!(has(&output, SOUND, "layout-id").as_deref(), Some("0B000000"));
    let booter = &output.config.Booter.Quirks;
    assert!(booter.DevirtualiseMmio && !booter.EnableWriteUnprotector && booter.RebuildAppleMemoryMap);
    assert!(!booter.SetupVirtualMap && booter.ProtectUefiServices && booter.SyncRuntimePermissions);
    let kernel = &output.config.Kernel;
    assert!(kernel.Emulate.Cpuid1Data.is_empty() && kernel.Emulate.Cpuid1Mask.is_empty());
    assert!(kernel.Quirks.AppleXcpmCfgLock && !kernel.Quirks.AppleCpuPmCfgLock);
    assert!(kernel.Quirks.DisableIoMapper && !kernel.Quirks.ProvideCurrentCpuInfo);
    assert_eq!(output.config.Misc.Security.SecureBootModel, SecureBootModel::Disabled);
    assert_eq!(nvram(&output, RESTRICT, "revpatch").as_deref(), Some("auto,sbvmm"));
    assert_eq!(nvram(&output, RESTRICT, "revcpuname"), None);
    assert_eq!(nvram(&output, APPLE, "csr-active-config").as_deref(), Some("00000000"));
    assert_eq!(args(&output), "-v debug=0x100 keepsyms=1 igfxonln=1");
}

#[test]
fn t02_the_same_pc_with_a_card() {
    let output = comet_lake_with_card().ok();
    assert_eq!(properties(&output, IGPU), pairs(&[("AAPL,ig-platform-id", "0300C89B")]));
    assert_eq!(properties(&output, CARD), []);
    assert_eq!(args(&output), "-v debug=0x100 keepsyms=1 agdpmod=pikera");
}

/// 00, B05: only the plan says which device shows the picture.
#[test]
fn t03_where_a_monitor_is_plugged_in_does_not_matter() {
    for case in [comet_lake_desktop(), comet_lake_with_card()] {
        let expected = case.ok().plist;
        let mut unplugged = case.clone();
        unplugged.profile.monitors.clear();
        assert!(unplugged.ok().plist == expected);
        for wiring in [Some(pci_key(2)), Some(pci_key(1)), None] {
            for connector in [Connector::Vga, Connector::Hdmi, Connector::Dvi, Connector::Other] {
                let mut case = case.clone();
                case.profile.monitors[0].gpu = wiring.clone();
                case.profile.monitors[0].connector = Fact::measured(connector, "test");
                assert!(case.ok().plist == expected);
            }
        }
    }
}

#[test]
fn t04_coffee_lake_desktop() {
    let mut case = coffee_lake_desktop();
    let output = case.ok();
    let booter = &output.config.Booter.Quirks;
    assert!(!booter.EnableWriteUnprotector && booter.RebuildAppleMemoryMap && booter.SetupVirtualMap);
    assert!(booter.ProtectUefiServices && booter.DevirtualiseMmio);
    assert_eq!(output.config.Misc.Security.SecureBootModel, SecureBootModel::Default);
    assert_eq!(nvram(&output, RESTRICT, "revpatch"), None);

    // V-01 changes three settings, not two (00, R02), and nothing else.
    case.variants = vec![VariantId::OtherMemorySettings];
    let mut expected = output.config.clone();
    expected.Booter.Quirks.EnableWriteUnprotector = true;
    expected.Booter.Quirks.RebuildAppleMemoryMap = false;
    expected.Booter.Quirks.SyncRuntimePermissions = false;
    assert_eq!(case.ok().config, expected);
}

#[test]
fn t05_kaby_lake_laptop() {
    let output = kaby_lake_laptop().ok();
    let expected = [
        ("AAPL,ig-platform-id", "0000C087"), ("device-id", "16590000"),
        ("enable-backlight-registers-alternative-fix", "01000000"), ("framebuffer-fbmem", "00009000"),
        ("framebuffer-patch-enable", "01000000"), ("framebuffer-stolenmem", "00003001"),
    ];
    assert_eq!(properties(&output, IGPU), pairs(&expected));
    assert!(output.config.UEFI.Quirks.ReleaseUsbOwnership && output.config.Booter.Quirks.EnableWriteUnprotector);
    assert!(!args(&output).contains("igfxonln"));
    // Which repair of the screen light works depends on the version of macOS. The other one can be tried, and never are both there.
    let light = |case: &Case| {
        let output = case.ok();
        ["enable-backlight-registers-fix", "enable-backlight-registers-alternative-fix"].map(|name| has(&output, IGPU, name).is_some())
    };
    for (release, minor, second) in [(MacRelease::Monterey, 6, false), (MacRelease::Ventura, 6, true), (MacRelease::Sonoma, 6, true), (MacRelease::Sequoia, 6, false)] {
        let mut case = kaby_lake_laptop().release(release, minor);
        assert_eq!(light(&case), [!second, second], "{release:?}");
        case.variants = vec![VariantId::OtherBacklight];
        assert_eq!(light(&case), [second, !second], "{release:?}");
    }
}

#[test]
fn a_4k_screen_needs_other_memory_settings() {
    let mut laptop = kaby_lake_laptop();
    laptop.profile.monitors.clear();
    let output = laptop.clone().screen(3840, 2160, true).ok();
    assert_eq!(has(&output, IGPU, "framebuffer-stolenmem"), None);
    assert_eq!(has(&output, IGPU, "framebuffer-patch-enable"), None);
    assert!(has(&output, IGPU, "enable-max-pixel-clock-override").is_some());
    // Wide, but not high.
    let wide = laptop.screen(5120, 1440, true).ok();
    assert!(has(&wide, IGPU, "framebuffer-stolenmem").is_some());
}

#[test]
fn t06_two_processors_with_the_name_comet_lake_u() {
    let mut case = kaby_lake_laptop()
        .chipset("Comet Lake", ChipsetClass::Intel400)
        .cpu(CpuCodename::CometLakeU, SkuLine::Core, "10710", "Intel Core i7-10710U", 6)
        .release(MacRelease::Sequoia, 6);
    case.profile.gpus[0].family = Fact::measured(GpuFamily::CometLake, "test");
    // A report of another program does not say which one it is. This id fits both.
    assert_eq!(case.ok().config.Kernel.Emulate.Cpuid1Data, hex("EC060800000000000000000000000000"));
    case.profile.cpu.signature = Some(CpuSignature { family: 6, model: 166, stepping: 0 });
    let emulate = case.ok().config.Kernel.Emulate;
    assert_eq!(emulate.Cpuid1Data, hex("EC060800000000000000000000000000"));
    assert_eq!(emulate.Cpuid1Mask, hex("FFFFFFFF000000000000000000000000"));
    case.profile.cpu.signature = Some(CpuSignature { family: 6, model: 142, stepping: 12 });
    assert!(case.ok().config.Kernel.Emulate.Cpuid1Data.is_empty());
}

#[test]
fn t07_ryzen_desktop() {
    let output = ryzen_desktop().ok();
    let patches = &output.config.Kernel.Patch;
    let cores: Vec<_> = patches[..4].iter().map(|patch| patch.Replace.to_string()).collect();
    assert_eq!(cores, ["B80600000000", "BA0600000000", "BA0600000090", "BA06000000"]);
    assert!(patches[4].Enabled && !patches[5].Enabled && !patches[6].Enabled);
    let quirks = &output.config.Kernel.Quirks;
    assert!(quirks.ProvideCurrentCpuInfo && output.config.Kernel.Emulate.DummyPowerManagement);
    assert!(!quirks.DisableIoMapper && !quirks.AppleXcpmCfgLock && !quirks.AppleCpuPmCfgLock);
    let booter = &output.config.Booter.Quirks;
    assert!(!booter.SetupVirtualMap && booter.RebuildAppleMemoryMap && booter.SyncRuntimePermissions);
    assert!(!booter.DevirtualiseMmio);
    assert!(!args(&output).contains("agdpmod"));
    assert!(!notice(&output, "config.lessTested"));
    // The time limit is our own choice, and nobody has tried it yet.
    let timeout = output.decisions.iter().find(|d| d.key_path == "Misc/Boot/Timeout").unwrap();
    assert_eq!(timeout.evidence, Evidence::Uncertain);
    assert_eq!(output.config.PlatformInfo.Generic.ProcessorType, 1537);
    assert_eq!(nvram(&output, RESTRICT, "revcpu").as_deref(), Some("1"));
    assert_eq!(nvram(&output, RESTRICT, "revcpuname").as_deref(), Some("AMD Ryzen 5 5600X 6-Core Processor"));
}

#[test]
fn t08_ryzen_on_a_new_board() {
    let case = ryzen_desktop()
        .chipset("X670E", ChipsetClass::Amd600)
        .cpu(CpuCodename::Raphael, SkuLine::Ryzen, "7950", "AMD Ryzen 9 7950X 16-Core Processor", 16)
        .gpu((0x1002, 0x164e), GpuFamily::RdnaApu, Some("PciRoot(0x0)/Pci(0x8,0x1)/Pci(0x0,0x0)"), GpuRole::Disabled);
    let output = case.ok();
    assert_eq!(output.config.Kernel.Patch[3].Replace, hex("BA10000000"));
    assert!(output.config.Kernel.Patch[6].Enabled);
    let booter = &output.config.Booter;
    assert_eq!((booter.MmioWhitelist.len(), booter.MmioWhitelist[0].Address), (1, 4_244_635_648));
    assert!(booter.Quirks.DevirtualiseMmio);
    assert_eq!(output.config.PlatformInfo.Generic.ProcessorType, 3841);
    let built_in = &output.config.DeviceProperties.Add["PciRoot(0x0)/Pci(0x8,0x1)/Pci(0x0,0x0)"];
    assert!(built_in["disable-gpu"] == Value::Bool(true));
}

#[test]
fn t09_alder_lake_without_built_in_graphics() {
    let mut case = comet_lake_with_card()
        .chipset("B660", ChipsetClass::Intel600)
        .cpu(CpuCodename::AlderLakeS, SkuLine::Core, "12400", "12th Gen Intel Core i5-12400F", 6)
        .model("MacPro7,1");
    case.profile.gpus.remove(0);
    case.plan.gpu.roles.remove(&pci_key(2));
    let output = case.ok();
    assert!(output.config.Kernel.Emulate.Cpuid1Data.starts_with(&[0x55, 0x06, 0x0a, 0x00]));
    assert!(output.config.Kernel.Quirks.ProvideCurrentCpuInfo);
    assert_eq!(properties(&output, IGPU), []);
    assert!(!output.config.UEFI.Quirks.EnableVectorAcceleration);
    assert_eq!(nvram(&output, RESTRICT, "revcpuname").as_deref(), Some("12th Gen Intel Core i5-12400F"));
}

/// Processors that no version of macOS knows pose as one that the chosen version does know.
#[test]
fn newer_processors_pose_as_an_older_one_up_to_mojave() {
    use CpuCodename as C;
    use CpuGeneration as G;
    let id = |codename, release| {
        let mut case = comet_lake_with_card().cpu(codename, SkuLine::Core, "1", "Intel Core example", 6);
        case.profile.cpu.signature = Some(CpuSignature { family: 6, model: 0xa6, stepping: 0 });
        let output = case.release(release, 6).ok();
        let mut found = output.decisions.iter().filter(|d| d.key_path == "Kernel/Emulate/Cpuid1Data");
        let decision = found.next().unwrap();
        assert!(found.next().is_none());
        let warning = output.notices.iter().find(|notice| notice.key.as_str() == "config.processorNotProven");
        assert!(warning.is_none_or(|warning| warning.args["macos"] == release.to_string()));
        // The general warning is only for other settings, such as the speed of two kinds of core.
        let two_kinds = matches!(codename.generation(), G::Lakefield | G::MeteorLake | G::LunarLake | G::PantherLake);
        assert_eq!(notice(&output, "config.lessTested"), two_kinds, "{codename:?} {release}");
        let warned = warning.is_some();
        (output.config.Kernel.Emulate.Cpuid1Data.to_string(), decision.rule.to_string(), decision.evidence, warned)
    };
    let full = |start: &str| format!("{start}{}", "0".repeat(24));
    let newer = [
        C::RocketLakeS, C::AlderLakeS, C::AlderLakeP, C::RaptorLakeS, C::MeteorLakeH, C::LunarLake, C::ArrowLakeS,
        C::Lakefield, C::TigerLakeUp3, C::IceLakeU, C::CannonLakeU,
    ];
    for release in [MacRelease::HighSierra, MacRelease::Mojave] {
        for codename in newer {
            let expected = (full("EB060800"), "05.CE-09".to_owned(), Evidence::Uncertain, true);
            assert_eq!(id(codename, release), expected, "{codename:?} {release}");
        }
        for codename in [C::CometLakeS, C::CometLakeU] {
            let expected = (full("EB060800"), "05.CE-09".to_owned(), Evidence::ReferenceOnly, false);
            assert_eq!(id(codename, release), expected);
        }
    }
    for release in [MacRelease::Catalina, MacRelease::Sequoia] {
        let expected = (full("55060A00"), "05.CE-05".to_owned(), Evidence::Verified, false);
        assert_eq!(id(C::AlderLakeS, release), expected);
        assert_eq!(id(C::TigerLakeUp3, release).0, full("E5060700"));
        assert_eq!(id(C::PantherLake, release).2, Evidence::Uncertain);
        let ice = ice_lake_laptop().release(release, 6).ok();
        assert!(ice.config.Kernel.Emulate.Cpuid1Data.is_empty());
    }
}

/// Apple's older power management does not fit a small processor, whichever id it gets.
#[test]
fn small_processors_never_get_apples_old_power_management() {
    use CpuCodename as C;
    let emulate = |codename, line, release| {
        let mut case = comet_lake_with_card().cpu(codename, line, "1", "Example", 2);
        case.profile.cpu.signature = Some(CpuSignature { family: 6, model: 0xa6, stepping: 0 });
        case.release(release, 6).ok().config.Kernel.Emulate
    };
    for release in [MacRelease::HighSierra, MacRelease::Mojave, MacRelease::Catalina, MacRelease::Sonoma] {
        for codename in [C::Haswell, C::CoffeeLakeS, C::CometLakeS, C::CometLakeU, C::AlderLakeS] {
            assert!(emulate(codename, SkuLine::PentiumCeleron, release).DummyPowerManagement, "{codename:?} {release}");
            assert!(!emulate(codename, SkuLine::Core, release).DummyPowerManagement, "{codename:?} {release}");
        }
        // Apple used that generation, and its old power management fits it.
        assert!(!emulate(C::IvyBridge, SkuLine::PentiumCeleron, release).DummyPowerManagement);
    }
}

/// If the size of the graphics window is not known, its own notice says what to do.
#[test]
fn an_unknown_graphics_window_is_no_general_warning() {
    let mut case = coffee_lake_desktop();
    case = case.gpu((0x1002, 0x73ff), GpuFamily::Navi23, Some(CARD), GpuRole::Secondary);
    case.profile.gpus[1].large_bar = Fact::default();
    let output = case.ok();
    assert!(notice(&output, "config.turnOffResizableBar") && !notice(&output, "config.lessTested"));
}

/// The decisions are part of the summary, so they must not depend on the scan's order either.
#[test]
fn the_order_of_devices_does_not_show_in_the_decisions() {
    let mut case = comet_lake_desktop();
    for (at, id) in [(5, 0x15b8), (3, 0x1539), (4, 0x10d3)] {
        let (key, id) = (pci_key(at), PciId::new(0x8086, id));
        case.profile.pci.push(function(&key, id, Some(&format!("PciRoot(0x0)/Pci(0x{at:x},0x0)"))));
        let network = NetworkDevice::new(key.clone(), NetKind::Ethernet, HwId::Pci(id));
        case.profile.network.push(NetworkDevice { pci: Some(key), ..network });
    }
    for at in [9, 7] {
        let key = pci_key(at);
        case.profile.pci.push(function(&key, PciId::new(0x15b7, 0x5006), Some(&format!("PciRoot(0x0)/Pci(0x{at:x},0x0)"))));
        case.profile.storage.push(StorageController::new(key, StorageMode::Nvme));
    }
    let expected = case.ok();
    assert_eq!(expected.decisions.iter().filter(|d| d.key_path.ends_with("built-in")).count(), 5);
    case.profile.network.reverse();
    case.profile.storage.reverse();
    case.profile.pci.reverse();
    let output = case.ok();
    assert_eq!((output.decisions, output.notices), (expected.decisions, expected.notices));
}

fn evidence(output: &ConfigOutput, name: &str) -> Vec<Evidence> {
    let ours = output.decisions.iter().filter(|decision| decision.key_path.ends_with(&format!("/{name}")));
    ours.map(|decision| decision.evidence).collect()
}

/// No setting is called more certain than its source.
#[test]
fn graphics_settings_have_the_evidence_of_their_source() {
    use Evidence::{ReferenceOnly, Uncertain, Verified};
    let output = ice_lake_laptop().release(MacRelease::Ventura, 6).ok();
    assert_eq!(evidence(&output, "AAPL,ig-platform-id"), [Verified]);
    for key in ["enable-dbuf-early-optimizer", "enable-dvmt-calc-fix", "enable-cdclk-frequency-fix", "enable-backlight-registers-fix"] {
        assert_eq!(evidence(&output, key), [ReferenceOnly], "{key}");
    }
    for (case, mojave) in [(coffee_lake_desktop(), Verified), (comet_lake_desktop(), Uncertain)] {
        assert_eq!(evidence(&case.clone().release(MacRelease::Mojave, 6).ok(), "AAPL,ig-platform-id"), [mojave]);
        for release in [MacRelease::Catalina, MacRelease::Ventura] {
            let output = case.clone().release(release, 6).ok();
            assert_eq!(evidence(&output, "AAPL,ig-platform-id"), [ReferenceOnly], "{release}");
        }
    }
    // The spec speaks of laptops only.
    let mut mini = ice_lake_laptop();
    mini.profile.form_factor = Fact::measured(FormFactor::MiniPc, "test");
    assert_eq!(evidence(&mini.ok(), "AAPL,ig-platform-id"), [Uncertain]);
}

/// The kext that shows the name and the name itself come from one rule.
#[test]
fn tiger_lake_gets_its_name() {
    let name = "11th Gen Intel Core i7-1165G7";
    let case = comet_lake_with_card().cpu(CpuCodename::TigerLakeUp3, SkuLine::Core, "1165", name, 4);
    assert!(needs_processor_name(&case.profile.cpu));
    assert_eq!(nvram(&case.ok(), RESTRICT, "revcpuname").as_deref(), Some(name));
    let known = comet_lake_desktop();
    assert!(!needs_processor_name(&known.profile.cpu));
    assert_eq!(nvram(&known.ok(), RESTRICT, "revcpuname"), None);
}

#[test]
fn t10_ice_lake_laptop() {
    let output = ice_lake_laptop().ok();
    assert_eq!(has(&output, IGPU, "AAPL,ig-platform-id").as_deref(), Some("0000528A"));
    assert_eq!(has(&output, IGPU, "device-id"), None);
    for key in ["enable-dbuf-early-optimizer", "enable-dvmt-calc-fix", "enable-cdclk-frequency-fix", "enable-backlight-registers-fix"] {
        assert_eq!(has(&output, IGPU, key).as_deref(), Some("01000000"), "{key}");
    }
    assert!(!output.config.Booter.Quirks.SetupVirtualMap);
    assert_eq!(output.config.Booter.MmioWhitelist[0].Address, 4_284_481_536);
    assert!(args(&output).contains("-noDC9"));
}

#[test]
fn t11_haswell_desktop() {
    let case = |device| {
        comet_lake_desktop_as(CpuCodename::Haswell, "4790", (0x8086, device), GpuFamily::Haswell)
            .chipset("H97", ChipsetClass::IntelOld)
            .release(MacRelease::BigSur, 6)
    };
    let output = case(0x0412).ok();
    assert_eq!(has(&output, IGPU, "AAPL,ig-platform-id").as_deref(), Some("0300220D"));
    assert_eq!(has(&output, IGPU, "framebuffer-fbmem").as_deref(), Some("00009000"));
    assert_eq!(has(&output, IGPU, "device-id"), None);
    assert!(output.config.Booter.Quirks.EnableWriteUnprotector && output.config.UEFI.Quirks.IgnoreInvalidFlexRatio);
    assert!(drivers(&output).contains(&"HfsPlus.efi"));
    assert_eq!(output.config.Misc.Security.SecureBootModel, SecureBootModel::Default);
    assert_eq!(has(&case(0x041e).ok(), IGPU, "device-id").as_deref(), Some("12040000"));
}

fn comet_lake_desktop_as(codename: CpuCodename, number: &str, gpu: (u16, u16), family: GpuFamily) -> Case {
    let mut case = comet_lake_desktop().cpu(codename, SkuLine::Core, number, "Intel Core example", 4);
    case.profile.gpus.clear();
    case.profile.pci.retain(|function| function.key != pci_key(2));
    case.gpu(gpu, family, Some(IGPU), GpuRole::Display)
}

/// The owner wants all releases, so the oldest PCs count as well.
#[test]
fn sandy_bridge_on_high_sierra() {
    let mut case = comet_lake_desktop_as(CpuCodename::SandyBridge, "2600", (0x8086, 0x0102), GpuFamily::SandyBridge)
        .chipset("H61", ChipsetClass::IntelOld)
        .release(MacRelease::HighSierra, 7);
    // A board of the next year.
    case.profile.pci.push(function(&pci_key(0x16), PciId::new(0x8086, 0x1e3a), None));
    let output = case.ok();
    assert_eq!(has(&output, IGPU, "AAPL,snb-platform-id").as_deref(), Some("10000300"));
    assert_eq!(has(&output, "PciRoot(0x0)/Pci(0x16,0x0)", "device-id").as_deref(), Some("3A1C0000"));
    assert!(output.config.Kernel.Quirks.AppleCpuPmCfgLock && !output.config.Kernel.Quirks.AppleXcpmCfgLock);
    assert!(drivers(&output).contains(&"HfsPlusLegacy.efi"));
    let apfs = &output.config.UEFI.APFS;
    assert_eq!((apfs.MinDate, apfs.MinVersion), (20_180_621, 748_077_008_000_000));
    assert_eq!(output.config.Misc.Security.SecureBootModel, SecureBootModel::Disabled);
    // Laptops and mini PCs with a desktop processor. The mobile id works as it is.
    for (shape, id, expected) in [
        (FormFactor::Laptop, 0x0112, Some("26010000")), (FormFactor::MiniPc, 0x0122, Some("26010000")),
        (FormFactor::Laptop, 0x010a, Some("26010000")), (FormFactor::MiniPc, 0x010a, Some("26010000")),
        (FormFactor::Laptop, 0x0126, None), (FormFactor::MiniPc, 0x0116, None),
    ] {
        let mut case = case.clone();
        case.profile.form_factor = Fact::measured(shape, "test");
        case.profile.gpus[0].id = PciId::new(0x8086, id);
        assert_eq!(has(&case.ok(), IGPU, "device-id").as_deref(), expected, "{shape:?} {id:04x}");
    }
    // The same id with another processor would be a different PC.
    case.profile.cpu.codename = Fact::measured(CpuCodename::IvyBridge, "test");
    assert_eq!(properties(&case.ok(), "PciRoot(0x0)/Pci(0x16,0x0)"), []);
}

#[test]
fn a_core_2_has_no_locked_clock_setting() {
    let quirks = |codename| {
        let mut case = comet_lake_with_card().chipset("Example", ChipsetClass::IntelOld).release(MacRelease::HighSierra, 7);
        case.profile.cpu.codename = Fact::measured(codename, "test");
        let quirks = case.ok().config.Kernel.Quirks;
        (quirks.AppleCpuPmCfgLock, quirks.AppleXcpmCfgLock)
    };
    assert_eq!(quirks(CpuCodename::Penryn), (false, false));
    assert_eq!(quirks(CpuCodename::Lynnfield), (true, false));
}

/// The crash of macOS 13.3 comes from the processor. The graphics and the patcher have no part in it.
#[test]
fn a_processor_that_macos_takes_for_a_newer_one() {
    let word = |codename, avx2, release, minor| {
        let mut case = comet_lake_with_card().chipset("Example", ChipsetClass::IntelOld).release(release, minor);
        case.profile.cpu.codename = Fact::measured(codename, "test");
        case.profile.cpu.features.avx2 = avx2;
        nvram(&case.ok(), RESTRICT, "revpatch")
    };
    for codename in [CpuCodename::IvyBridge, CpuCodename::IvyBridgeE] {
        assert_eq!(word(codename, Tri::No, MacRelease::Ventura, 6).as_deref(), Some("auto,f16c"), "{codename:?}");
        assert_eq!(word(codename, Tri::No, MacRelease::Sequoia, 6).as_deref(), Some("auto,sbvmm,f16c"), "{codename:?}");
        assert_eq!(word(codename, Tri::No, MacRelease::Monterey, 6), None, "{codename:?}");
    }
    assert_eq!(word(CpuCodename::SandyBridge, Tri::No, MacRelease::Ventura, 6), None);
    assert_eq!(word(CpuCodename::Haswell, Tri::Yes, MacRelease::Ventura, 6), None);
}

/// The usual driver for the installer needs RDRAND, and stops a processor without it before the start menu.
#[test]
fn a_processor_without_random_numbers_gets_the_driver_for_old_ones() {
    let hfs = |case: &Case| {
        let output = case.ok();
        let found: Vec<&str> = drivers(&output).into_iter().filter(|name| name.contains("Hfs")).collect();
        assert!(output.files.contains(&format!("Drivers/{}", found[0]).parse().unwrap()));
        found.join(", ")
    };
    let intel = |codename, shape| {
        let mut case = comet_lake_with_card().chipset("Example", ChipsetClass::IntelOld).release(MacRelease::BigSur, 6);
        case.profile.cpu.codename = Fact::measured(codename, "test");
        case.profile.form_factor = Fact::measured(shape, "test");
        hfs(&case)
    };
    use CpuCodename as C;
    for shape in [FormFactor::Desktop, FormFactor::Laptop] {
        for old in [C::Lynnfield, C::SandyBridge, C::IvyBridge, C::IvyBridgeE] {
            assert_eq!(intel(old, shape), "HfsPlusLegacy.efi", "{old:?}");
        }
        for new in [C::Haswell, C::Skylake] {
            assert_eq!(intel(new, shape), "HfsPlus.efi", "{new:?}");
        }
    }
    let mut amd = ryzen_desktop().release(MacRelease::Monterey, 6);
    assert_eq!(hfs(&amd), "HfsPlus.efi");
    for old in [C::AmdFamily15h, C::AmdFamily16h] {
        amd.profile.cpu.codename = Fact::measured(old, "test");
        assert_eq!(hfs(&amd), "HfsPlusLegacy.efi", "{old:?}");
    }
    // The choice of OpenCore's own driver stays.
    amd.settings.hfs_driver = HfsDriver::OpenHfsPlus;
    assert_eq!(hfs(&amd), "OpenHfsPlus.efi");
}

#[test]
fn t12_apples_secure_start() {
    let model = |release, minor| comet_lake_desktop().release(release, minor).ok().config.Misc.Security.SecureBootModel;
    for release in MacRelease::ALL {
        let expected = match release {
            MacRelease::BigSur | MacRelease::Monterey | MacRelease::Ventura => SecureBootModel::Default,
            _ => SecureBootModel::Disabled,
        };
        assert_eq!(model(release, 6), expected, "{release}");
    }
}

#[test]
fn drive_driver_versions_follow_the_release() {
    for (release, expected) in [
        (MacRelease::Mojave, (20_190_820, 945_275_007_000_000)),
        (MacRelease::Catalina, (20_200_306, 1_412_101_001_000_000)),
        (MacRelease::BigSur, (0, 0)),
        (MacRelease::Tahoe, (0, 0)),
    ] {
        let apfs = comet_lake_desktop().release(release, 6).ok().config.UEFI.APFS;
        assert_eq!((apfs.MinDate, apfs.MinVersion), expected);
        assert!(apfs.EnableJumpstart);
    }
}

/// The kext crate chooses the layout (00, C04). Here it must only land in the right place.
#[test]
fn t13_sound() {
    let mut case = comet_lake_desktop();
    let plan = case.kexts.audio.as_mut().unwrap();
    plan.layout = 0;
    assert_eq!(has(&case.ok(), SOUND, "layout-id").as_deref(), Some("00000000"));
    plan_audio(&mut case).layout = 300;
    assert_eq!(has(&case.ok(), SOUND, "layout-id").as_deref(), Some("2C010000"));
    // The place is not known: a start argument, and no property.
    let sound = pci_key(0x1f);
    case.profile.pci.retain(|function| function.key != sound);
    let output = case.ok();
    assert!(args(&output).ends_with(" alcid=300"));
    assert!(output.config.DeviceProperties.Add.values().all(|properties| !properties.contains_key("layout-id")));
    // Tahoe has no built-in sound, so the plan has none either.
    case.kexts.audio = None;
    assert!(!args(&case.ok()).contains("alcid"));
    // A layout without the kext that reads it is a broken plan.
    let broken = comet_lake_desktop().without_kext("AppleALC").run().unwrap_err();
    assert_eq!(broken, ConfigError::PlanMismatch { what: "sound driver" });
}

fn plan_audio(case: &mut Case) -> &mut AudioPlan {
    case.kexts.audio.as_mut().unwrap()
}

#[test]
fn t14_makers_with_special_firmware() {
    let reset = "ResetNvramEntry.efi";
    let lenovo = kaby_lake_laptop().maker("LENOVO").ok();
    assert!(!drivers(&lenovo).contains(&reset) && !lenovo.config.UEFI.Quirks.EnableVectorAcceleration);
    // 00, R11: a laptop whose maker is unknown is treated the same way.
    let mut unknown = kaby_lake_laptop();
    unknown.profile.board.system_manufacturer = None;
    let unknown = unknown.ok();
    assert!(!drivers(&unknown).contains(&reset) && !unknown.config.UEFI.Quirks.EnableVectorAcceleration);
    let other = kaby_lake_laptop().ok();
    assert!(drivers(&other).contains(&reset) && other.config.UEFI.Quirks.EnableVectorAcceleration);
    assert!(drivers(&comet_lake_desktop().maker("LENOVO").ok()).contains(&reset));
    let entry = other.config.UEFI.Drivers.iter().find(|driver| driver.Path == reset).unwrap();
    assert_eq!(entry.Arguments, "--preserve-boot");

    let hp = comet_lake_desktop().maker("HP").ok().config;
    assert!(hp.Kernel.Quirks.LapicKernelPanic && hp.Kernel.Quirks.DisableRtcChecksum && hp.UEFI.Quirks.UnblockFsConnect);
}

#[test]
fn t15_graphics_that_cannot_be_switched_off() {
    let case = |path| comet_lake_desktop().gpu((0x10de, 0x2484), GpuFamily::Ampere, path, GpuRole::Disabled);
    let device = pci_key(1);
    let output = case(Some(CARD)).ok();
    assert!(output.config.DeviceProperties.Add[CARD]["disable-gpu"] == Value::Bool(true));
    assert_eq!(case(None).run().unwrap_err(), ConfigError::CannotSwitchOff { device: device.clone() });
    // The property does nothing without the kext that reads it.
    let alone = case(Some(CARD)).without_kext("WhateverGreen").run().unwrap_err();
    assert_eq!(alone, ConfigError::CannotSwitchOff { device: device.clone() });
    // An ACPI table does it instead. Then no property is needed.
    let mut by_table = case(None);
    by_table.plan.disable[0].carried_out_by = Carrier::Acpi;
    assert_eq!(by_table.run().unwrap_err(), ConfigError::CannotSwitchOff { device: device.clone() });
    by_table.acpi.hints.switched_off = [device].into();
    assert_eq!(properties(&by_table.ok(), CARD), []);
}

#[test]
fn a_model_without_built_in_graphics_switches_them_off() {
    let output = comet_lake_with_card().model("iMacPro1,1").ok();
    assert_eq!(properties(&output, IGPU), pairs(&[("disable-gpu", "true")]));
    let error = comet_lake_desktop().model("iMacPro1,1").run().unwrap_err();
    assert_eq!(error, ConfigError::PlanMismatch { what: "Mac model and built-in graphics" });
}

#[test]
fn a_device_that_is_not_graphics_cannot_be_switched_off_here() {
    let mut case = comet_lake_desktop();
    let device = pci_key(0x1c);
    case.plan.disable.push(DisableRequest {
        device: device.clone(),
        why: MessageKey::from_static("test"),
        mandatory: true,
        carried_out_by: Carrier::Config,
    });
    assert_eq!(case.run().unwrap_err(), ConfigError::CannotSwitchOff { device });
    case.plan.disable[0].mandatory = false;
    assert!(notice(&case.ok(), "config.deviceStaysOn"));
}

#[test]
fn t16_amd_patches_are_checked() {
    let mut case = ryzen_desktop();
    case.amd = None;
    assert_eq!(case.run().unwrap_err(), ConfigError::AmdPatchesMissing);

    let read = |change: fn(&mut Vec<schema::KernelPatch>)| read_amd(change).unwrap_err();
    assert_eq!(read(|p| drop(p.pop())), AmdPatchError::WrongCount { found: 26 });
    assert_eq!(read(|p| p[1].Replace = vec![0xba, 4, 0, 0, 0, 0].into()), AmdPatchError::CoreCountPatches);
    assert_eq!(read(|p| p[2].Replace = p[1].Replace.clone()), AmdPatchError::CoreCountPatches);
    assert_eq!(read(|p| p[9].Replace = p[1].Replace.clone()), AmdPatchError::CoreCountPatches);
    assert_eq!(read(|p| p[5].Enabled = true), AmdPatchError::MemoryPatches);
    assert_eq!(read(|p| p[4].Enabled = false), AmdPatchError::MemoryPatches);
    assert_eq!(read(|p| p[8].MinKernel = "20".into()), AmdPatchError::WrongForm { path: "Kernel/Patch/8".into() });
    let bytes = |bytes: &[u8]| AmdPatches::read(bytes, MADE_UP_HASH, &amd_index());
    assert!(matches!(bytes(b"<html>404</html>"), Err(AmdPatchError::NotReadable(_))));
    assert!(bytes(b"<plist><dict/></plist>").is_err());

    // No patch for the kernel of the chosen macOS.
    case.amd = Some(read_amd(|p| p[3].MaxKernel = "24.3.99".into()).unwrap());
    let kernel = DarwinVersion::new(24, 6, 0);
    assert_eq!(case.run().unwrap_err(), AmdPatchError::NoPatchForKernel { kernel }.into());
}

/// The index of the pinned file decides what a patch is for, and nothing else.
#[test]
fn the_comments_of_amd_patches_mean_nothing() {
    let words = ["reworded", "Shaneee | _mtrr_update_action", "algrey | _mtrr_update_action", "IOPCIIsHotplugPort", ""];
    for fast in [false, true] {
        let mut case = ryzen_desktop().chipset("X670E", ChipsetClass::Amd600);
        case.variants = if fast { vec![VariantId::FastGraphicsMemory] } else { vec![] };
        let on = |case: &Case| -> Vec<(bool, Bytes)> {
            case.ok().config.Kernel.Patch.iter().map(|p| (p.Enabled, p.Replace.clone())).collect()
        };
        let expected = on(&case);
        assert_eq!((expected[4].0, expected[5].0, expected[6].0), (!fast, fast, true));
        for word in words {
            case.amd = Some(read_amd(|p| p.iter_mut().for_each(|p| p.Comment = word.into())).unwrap());
            assert_eq!(on(&case), expected, "{word}");
        }
    }
}

#[test]
fn the_roles_of_amd_patches_belong_to_one_file() {
    let file = amd_file(|_| {});
    let read = |change: fn(&mut AmdPatchIndex)| {
        let mut index = amd_index();
        change(&mut index);
        AmdPatches::read(&file, MADE_UP_HASH, &index).unwrap_err()
    };
    assert_eq!(read(|i| i.sha256 = Sha256Hash([1; 32])), AmdPatchError::AnotherFile);
    assert_eq!(read(|i| i.patches.clear()), AmdPatchError::RolesMissing);
    assert_eq!(read(|i| drop(i.patches.pop())), AmdPatchError::WrongRoles);
    assert_eq!(read(|i| i.patches[8].id = i.patches[9].id.clone()), AmdPatchError::WrongRoles);
    assert_eq!(read(|i| i.patches[0].role = AmdPatchRole::Other), AmdPatchError::CoreCountPatches);
    assert_eq!(read(|i| i.patches[9].role = AmdPatchRole::CoreCount), AmdPatchError::CoreCountPatches);
    assert_eq!(read(|i| i.patches.swap(4, 5)), AmdPatchError::MemoryPatches);
    assert_eq!(read(|i| i.patches[4].role = AmdPatchRole::Other), AmdPatchError::MemoryPatches);
    assert_eq!(read(|i| i.patches[6].role = AmdPatchRole::Other), AmdPatchError::HotplugPatch);
    assert_eq!(read(|i| i.patches[7].role = AmdPatchRole::Other), AmdPatchError::ClockPatches);

    // The bundled index is for the pinned file only. `tools/catalogue` tests the two together.
    let bundled = AmdPatchIndex::bundled().unwrap();
    assert_eq!(bundled.patches.len(), EXPECTED_PATCHES);
    assert_eq!(AmdPatches::read(&file, bundled.sha256, &bundled), Err(AmdPatchError::MemoryPatches));
    assert_eq!(AmdPatches::read(&file, MADE_UP_HASH, &bundled), Err(AmdPatchError::AnotherFile));
}

#[test]
fn the_core_count_must_be_known_and_fit() {
    let with = |packages, cores| {
        let mut case = ryzen_desktop();
        case.profile.cpu.topology.packages = packages;
        case.profile.cpu.topology.physical_cores = cores;
        case.run().map(|output| output.config.Kernel.Patch[0].Replace[1])
    };
    let known = |n| Fact::measured(n, "test");
    let missing = Err(ConfigError::MissingFact { fact: "number of processor cores" });
    assert_eq!(with(known(1), known(16)), Ok(16));
    assert_eq!(with(known(2), known(16)), Ok(8));
    assert_eq!(with(Fact::default(), known(255)), Ok(255));
    assert_eq!(with(known(1), Fact::default()), missing);
    assert_eq!(with(known(1), known(0)), missing);
    assert_eq!(with(known(3), known(16)), missing);
    assert_eq!(with(known(1), known(256)), Err(AmdPatchError::CoreCount { cores: 256 }.into()));
}

#[test]
fn t17_processor_names_are_cleaned_and_cut() {
    let name = |text: &str| {
        let mut case = ryzen_desktop();
        case.profile.cpu.display_name = text.into();
        nvram(&case.ok(), RESTRICT, "revcpuname")
    };
    assert_eq!(name("AMD(R)  Example(TM)  CPU").as_deref(), Some("AMD Example CPU"));
    let long = format!("AMD(R) {}", "x".repeat(60));
    assert_eq!(name(&long), Some(format!("AMD {}", "x".repeat(43))));
    assert_eq!(name("Ryzen\u{0} é & <b>").as_deref(), Some("Ryzen & <b>"));
    let mut nameless = ryzen_desktop();
    nameless.profile.cpu.display_name.clear();
    assert!(notice(&nameless.ok(), "config.processorNameWrong"));
}

#[test]
fn t18_start_arguments_have_limits() {
    let with = |arguments: &[&str]| {
        let mut case = comet_lake_desktop();
        let asked = arguments.iter().map(|a| request("Lilu", ConfigSetting::BootArgument((*a).into())));
        case.kexts.requests = asked.collect();
        case.run()
    };
    let base = args(&with(&[]).unwrap());
    let fill = |bytes: usize| "x".repeat(bytes - base.len() - 1);
    let full = with(&[&fill(1023)]).unwrap();
    assert_eq!(args(&full).len(), 1023);
    assert!(notice(&full, "config.manyArguments"));
    assert_eq!(with(&[&fill(1024)]).unwrap_err(), ConfigError::TooManyArguments { bytes: 1024 });
    // A repeated argument keeps its first place.
    assert_eq!(args(&with(&["keepsyms=1", "new=1", "new=1"]).unwrap()), format!("{base} new=1"));
    let rule = RuleId::from_static("04.TEST");
    assert!(matches!(with(&["keepsyms=0"]), Err(ConfigError::Conflict { .. })));
    for bad in ["", "two words", "amfi=0x80", "-igfxvesa", "amfi_get_out_of_my_way=0x1", "-lilubetaall", "ü"] {
        assert_eq!(with(&[bad]).unwrap_err(), ConfigError::ForbiddenArgument { rule: rule.clone() }, "{bad}");
    }
}

#[test]
fn t19_the_finished_mac() {
    let mut case = comet_lake_desktop();
    let install = case.ok().config;
    // OpenCore saves the crash text of macOS only if the list of drivers is in it.
    assert!(!install.Kernel.Quirks.PanicNoKextDump);
    assert!(install.Misc.Debug.ApplePanic && install.Misc.Debug.AppleDebug && !install.Misc.Boot.HideAuxiliary);
    // 00, C08: no time limit while macOS installs.
    assert_eq!((install.Misc.Debug.Target, install.Misc.Boot.Timeout), (67, 0));
    case.build = BuildProfile::Daily;
    let daily = case.ok();
    assert_eq!(args(&daily), "igfxonln=1");
    let misc = &daily.config.Misc;
    assert!(!misc.Debug.ApplePanic && !misc.Debug.AppleDebug && misc.Boot.HideAuxiliary && daily.config.Kernel.Quirks.PanicNoKextDump);
    assert_eq!((misc.Debug.Target, misc.Boot.Timeout), (3, 20));
}

#[test]
fn the_person_can_switch_the_start_logs_off() {
    let mut case = comet_lake_desktop();
    case.settings.logs = StartLogs::Off;
    let config = case.ok().config;
    let debug = config.Misc.Debug;
    assert_eq!((debug.Target, debug.AppleDebug, debug.ApplePanic, debug.DisableWatchDog), (3, false, false, true));
    assert!(config.Kernel.Quirks.PanicNoKextDump);
}

#[test]
fn t20_a_card_that_poses_as_its_sibling() {
    let mut case = ryzen_desktop();
    case.profile.gpus[0].id = PciId::new(0x1002, 0x699f);
    case.data.gpu_identities = [(PciId::new(0x1002, 0x699f), PciId::new(0x1002, 0x67ff))].into();
    let output = case.ok();
    assert_eq!(properties(&output, CARD), pairs(&[("device-id", "FF670000"), ("model", "Example Graphics")]));
    assert!(args(&output).contains(" -radcodec"));
    let older = |device| {
        let mut case = ryzen_desktop();
        case.profile.gpus[0].id = PciId::new(0x1002, device);
        args(&case.ok())
    };
    assert!(older(0x683d).ends_with(" radpg=15") && older(0x67b0).ends_with(" -raddvi"));
}

#[test]
fn t21_the_same_input_gives_the_same_bytes() {
    for case in [comet_lake_with_card(), ryzen_desktop(), ice_lake_laptop()] {
        let first = case.ok();
        let mut shuffled = case.clone();
        shuffled.profile.gpus.reverse();
        shuffled.profile.pci.reverse();
        shuffled.profile.monitors.reverse();
        assert!(first.plist == case.ok().plist && first.plist == shuffled.ok().plist);
    }
}

/// T-22 without `ocvalidate`: everything we can make passes our own checks.
#[test]
fn t22_every_release_profile_and_variant() {
    let mut made = 0;
    let classes = [
        ("Z97", ChipsetClass::IntelOld), ("B360", ChipsetClass::Intel300), ("B460", ChipsetClass::Intel400),
        ("Z590", ChipsetClass::Intel500), ("Z690", ChipsetClass::Intel600), ("Z790", ChipsetClass::Intel700),
        ("X299", ChipsetClass::IntelHedtModern),
    ];
    let mut cases: Vec<Case> = classes.into_iter().map(|(name, class)| comet_lake_with_card().chipset(name, class)).collect();
    cases.extend([comet_lake_desktop(), coffee_lake_desktop(), kaby_lake_laptop(), ice_lake_laptop()]);
    let classes = [ChipsetClass::Amd300, ChipsetClass::Amd400, ChipsetClass::Amd500, ChipsetClass::Trx40, ChipsetClass::Amd800];
    cases.extend(classes.into_iter().map(|class| ryzen_desktop().chipset("Example", class)));
    for case in cases {
        for release in MacRelease::ALL {
            for build in [BuildProfile::Install, BuildProfile::Daily] {
                let mut case = case.clone().release(release, 6);
                case.build = build;
                case.settings.has_apfs_driver = true;
                let normal = case.ok();
                made += 1;
                for variant in &normal.variants {
                    case.variants = vec![variant.id];
                    let changed = case.ok();
                    assert!(changed.plist != normal.plist, "{variant:?}");
                    assert!(changed.variants.iter().all(|other| other.id != variant.id));
                    made += 1;
                }
            }
        }
    }
    assert!(made > 1000, "{made}");
}

#[test]
fn variants_change_only_what_they_say() {
    // Platform ids after a black screen.
    let mut case = coffee_lake_desktop();
    case.variants = vec![VariantId::NextPlatformId];
    assert_eq!(has(&case.ok(), IGPU, "AAPL,ig-platform-id").as_deref(), Some("07009B3E"));
    case.variants = vec![VariantId::PciAddresses];
    assert!(args(&case.ok()).ends_with(" npci=0x2000"));
    // One that helped stays, and the next one is added.
    case.variants = vec![VariantId::FlipVirtualMap, VariantId::SoundLayout(66)];
    let both = case.ok();
    assert!(!both.config.Booter.Quirks.SetupVirtualMap);
    assert_eq!(has(&both, SOUND, "layout-id").as_deref(), Some("42000000"));

    let mut navi = comet_lake_with_card();
    navi.variants = vec![VariantId::NoStartText];
    assert_eq!(args(&navi.ok()), "agdpmod=pikera");

    let mut amd = ryzen_desktop();
    amd.variants = vec![VariantId::FastGraphicsMemory];
    let patches = amd.ok().config.Kernel.Patch;
    assert!(!patches[4].Enabled && patches[5].Enabled);

    let mut tahoe = comet_lake_desktop().release(MacRelease::Tahoe, 2);
    tahoe.settings.has_apfs_driver = true;
    tahoe.variants = vec![VariantId::DriveDriver];
    let output = tahoe.ok();
    assert!(!output.config.UEFI.APFS.EnableJumpstart && drivers(&output).contains(&"apfs_aligned.efi"));

    let mut laptop = kaby_lake_laptop();
    laptop.variants = vec![VariantId::SecondScreenA];
    assert_eq!(has(&laptop.ok(), IGPU, "framebuffer-con1-enable").as_deref(), Some("01000000"));
    laptop.variants.push(VariantId::SecondScreenB);
    let error = ConfigError::VariantDoesNotFit { id: VariantId::SecondScreenB };
    assert_eq!(laptop.run().unwrap_err(), error);
    // A variant that was saved for another PC.
    let mut wrong = comet_lake_desktop();
    wrong.variants = vec![VariantId::FastGraphicsMemory];
    assert!(matches!(wrong.run(), Err(ConfigError::VariantDoesNotFit { .. })));
}

/// The numbers of the connectors that a config makes HDMI. Each has its switch, and the built-in screen is none of them.
fn hdmi_places(output: &ConfigOutput) -> String {
    let set = properties(output, IGPU);
    let kinds: Vec<_> = set.iter().filter(|(name, _)| name.starts_with("framebuffer-con") && name.ends_with("-type")).collect();
    for (name, value) in &kinds {
        assert_eq!(value, "00080000");
        assert!(set.contains(&(name.replace("-type", "-enable"), "01000000".into())), "{name}");
    }
    kinds.iter().map(|(name, _)| name["framebuffer-con".len()..].trim_end_matches("-type")).collect()
}

/// WhateverGreen stops calling the sockets HDMI as soon as we set the memory, and macOS sends sound only to HDMI.
#[test]
fn a_socket_that_was_measured_as_hdmi_can_have_sound() {
    use VideoPort as P;
    let with = |mut case: Case, ports: &[P]| {
        case.profile.gpus[0].hdmi_ports = ports.to_vec();
        case
    };
    let haswell = || comet_lake_desktop().chipset("H97", ChipsetClass::IntelOld)
        .cpu(CpuCodename::Haswell, SkuLine::Core, "4770", "Intel Core i7-4770", 4)
        .model("iMac14,4").release(MacRelease::BigSur, 6);
    let mut old = haswell();
    old.profile.gpus[0].id = PciId::new(0x8086, 0x0412);
    old.profile.gpus[0].family = Fact::measured(GpuFamily::Haswell, "test");
    // 05, 04 and 06, without a built-in screen before them.
    assert_eq!(has(&old.ok(), IGPU, "AAPL,ig-platform-id").as_deref(), Some("0300220D"));
    assert_eq!(hdmi_places(&old.ok()), "", "nobody measured it");
    assert_eq!(hdmi_places(&with(old.clone(), &[P::C]).ok()), "1");
    assert_eq!(hdmi_places(&with(old.clone(), &[P::B, P::D]).ok()), "02");
    // The numbers of another chipset, and a port that the list does not have.
    assert_eq!(hdmi_places(&with(old.clone(), &[P::Tc1, P::E]).ok()), "");
    // Ice Lake: 02 is the first entry behind the built-in screen, 09 the next.
    assert_eq!(hdmi_places(&with(ice_lake_laptop(), &[P::B]).ok()), "1");
    assert_eq!(hdmi_places(&with(ice_lake_laptop(), &[P::Tc1]).ok()), "2");
    // Here 04 is HDMI in Apple's own list, and 06 is not.
    let next = |mut case: Case| {
        case.variants = vec![VariantId::NextPlatformId];
        case
    };
    let kaby = || {
        let mut case = kaby_lake_laptop();
        case.profile.gpus[0].id = PciId::new(0x8086, 0x591b);
        case
    };
    assert_eq!(hdmi_places(&with(kaby(), &[P::C, P::D]).ok()), "2");
    // With another list, the same sockets have other numbers.
    assert_eq!(hdmi_places(&with(kaby(), &[P::B]).ok()), "");
    assert_eq!(hdmi_places(&next(with(kaby(), &[P::B])).ok()), "1");
    // Apple's list has only the built-in screen here, and one value of ours brings the sockets behind it.
    let ivy = |ports: &[P]| {
        let mut case = kaby_lake_laptop().chipset("HM77", ChipsetClass::IntelOld)
            .cpu(CpuCodename::IvyBridge, SkuLine::Core, "3210", "Intel Core i5-3210M", 2)
            .model("MacBookPro10,2").release(MacRelease::Catalina, 7);
        case.profile.gpus[0].id = PciId::new(0x8086, 0x0166);
        case.profile.gpus[0].family = Fact::measured(GpuFamily::IvyBridge, "test");
        with(case, ports).ok()
    };
    assert_eq!(has(&ivy(&[]), IGPU, "AAPL,ig-platform-id").as_deref(), Some("04006601"));
    assert_eq!([P::B, P::C, P::D].map(|port| hdmi_places(&ivy(&[port]))), ["1", "2", "3"]);
    // From the 300 series on, the numbers of the chipset are not those of the list.
    for case in [coffee_lake_desktop(), comet_lake_desktop()] {
        assert_eq!(hdmi_places(&with(case, &[P::B, P::C, P::D]).ok()), "");
    }
    // Without our memory setting, WhateverGreen does it.
    let large = with(old, &[P::C]).screen(3840, 2160, false).ok();
    assert!(properties(&large, IGPU).iter().all(|(name, _)| !name.starts_with("framebuffer-")));
}

#[test]
fn the_person_can_make_all_screen_sockets_hdmi() {
    let offered = |output: &ConfigOutput| {
        output.variants.iter().find(|variant| variant.id == VariantId::HdmiSockets).map(|variant| variant.symptom.to_string())
    };
    let all = |mut case: Case, others: &[VariantId]| {
        case.variants = others.iter().copied().chain([VariantId::HdmiSockets]).collect();
        hdmi_places(&case.ok())
    };
    let silent = Some("config.symptom.silentCable".to_owned());
    assert_eq!((offered(&coffee_lake_desktop().ok()), hdmi_places(&coffee_lake_desktop().ok())), (silent, String::new()));
    // This list begins with a built-in screen, and the next one does not.
    assert_eq!(all(coffee_lake_desktop(), &[]), "12");
    assert_eq!(all(coffee_lake_desktop(), &[VariantId::NextPlatformId]), "012");
    assert_eq!(all(ice_lake_laptop(), &[]), "12345");
    // The first set for the second screen makes both HDMI, the other one only the first.
    assert_eq!(all(kaby_lake_laptop(), &[VariantId::SecondScreenA]), "");
    assert_eq!(all(kaby_lake_laptop(), &[VariantId::SecondScreenB]), "2");
    // Tahoe has no sound of this kind, so nothing is said about it.
    let tahoe = coffee_lake_desktop().release(MacRelease::Tahoe, 2).ok();
    assert_eq!(offered(&tahoe).as_deref(), Some("config.symptom.pinkPicture"));
    // Nothing to change: WhateverGreen does it, all are measured, a card shows the picture, or nobody reads it.
    let mut measured = ice_lake_laptop();
    measured.profile.gpus[0].hdmi_ports = vec![VideoPort::B, VideoPort::Tc1, VideoPort::Tc2, VideoPort::Tc3, VideoPort::Tc4];
    let large = coffee_lake_desktop().screen(3840, 2160, false);
    for case in [measured, large, comet_lake_with_card(), ryzen_desktop(), coffee_lake_desktop().without_kext("WhateverGreen")] {
        assert_eq!(offered(&case.ok()), None);
    }
}

/// Skylake graphics run from Ventura on only as Kaby Lake. The manual of WhateverGreen names this against glitches.
#[test]
fn skylake_graphics_can_store_the_picture_in_another_way() {
    let case = |release| {
        let mut case = kaby_lake_laptop().cpu(CpuCodename::Skylake, SkuLine::Core, "6200", "Intel Core i5-6200U", 2).release(release, 6);
        case.profile.gpus[0].id = PciId::new(0x8086, 0x1916);
        case.profile.gpus[0].family = Fact::measured(GpuFamily::Skylake, "test");
        case
    };
    let offered = |case: &Case| case.ok().variants.iter().any(|variant| variant.id == VariantId::GraphicsTiles);
    let mut new = case(MacRelease::Ventura);
    assert!(offered(&new) && !offered(&case(MacRelease::Monterey)) && !offered(&kaby_lake_laptop()));
    assert_eq!(has(&new.ok(), IGPU, "AAPL,GfxYTile"), None);
    new.variants = vec![VariantId::GraphicsTiles];
    assert_eq!(has(&new.ok(), IGPU, "AAPL,GfxYTile").as_deref(), Some("01000000"));
}

fn arrow_lake(mut case: Case, codename: CpuCodename, cores: u16, threads: u16) -> Case {
    case = case.chipset("Z890", ChipsetClass::Intel700).cpu(codename, SkuLine::Core, "245", "Intel Core Ultra 5 245K", cores);
    case.profile.cpu.topology.logical_processors = Some(threads);
    case.profile.cpu.topology.thread_numbers = Some(64);
    case
}

#[test]
fn arrow_lake_is_told_its_speed_and_has_two_tries_of_its_own() {
    use VariantId::{NoIsolationTable, NoProcessorInfo};
    let ids = |output: &ConfigOutput| output.variants.iter().map(|variant| variant.id).collect::<Vec<_>>();
    let desktop = arrow_lake(comet_lake_with_card(), CpuCodename::ArrowLakeS, 14, 14);
    // One of these has cores with two threads, and so it needs the right number as Alder Lake does.
    let laptop = arrow_lake(ice_lake_laptop(), CpuCodename::ArrowLakeU, 12, 14);
    for (case, patches) in [(desktop, 0), (laptop, 3)] {
        for rebuild in [false, true] {
            let mut case = case.clone();
            if rebuild {
                case.kexts.ordered.push(kext("CpuTopologyRebuild"));
            }
            let output = case.ok();
            assert!(output.config.Kernel.Quirks.ProvideCurrentCpuInfo && output.config.ACPI.Delete.is_empty());
            let decision = output.decisions.iter().find(|d| d.key_path == "Kernel/Quirks/ProvideCurrentCpuInfo").unwrap();
            assert_eq!((decision.evidence, output.config.Kernel.Patch.len()), (Evidence::ReferenceOnly, patches));
            assert!(ids(&output).contains(&NoProcessorInfo) && ids(&output).contains(&NoIsolationTable));

            case.variants = vec![NoProcessorInfo];
            let off = case.ok();
            assert!(!off.config.Kernel.Quirks.ProvideCurrentCpuInfo && off.config.Kernel.Patch.is_empty());
            case.variants = vec![NoIsolationTable];
            let hidden = case.ok();
            let tables: Vec<_> = hidden.config.ACPI.Delete.iter().map(|d| (d.TableSignature.to_string(), d.All, d.Enabled)).collect();
            assert_eq!(tables, [("444D4152".to_owned(), true, true)]);
            assert!(hidden.config.Kernel.Quirks.ProvideCurrentCpuInfo);
        }
    }
    // A network chip that needs VT-d needs the table too.
    let mut network = arrow_lake(comet_lake_with_card(), CpuCodename::ArrowLakeS, 14, 14);
    network.kexts.requests = vec![request("Lilu", ConfigSetting::KernelQuirk(KernelQuirk::ForceAquantiaEthernet))];
    assert!(!ids(&network.ok()).contains(&NoIsolationTable));
    network.variants = vec![NoIsolationTable];
    assert!(matches!(network.run(), Err(ConfigError::VariantDoesNotFit { .. })));
    let alder = ids(&hybrid_laptop(Some(12), Some(64)).ok());
    assert!(!alder.contains(&NoProcessorInfo) && !alder.contains(&NoIsolationTable));
}

/// Nobody can know the memory areas of a TRX40 board in advance (05, BM-03). Then the person can leave the setting out.
#[test]
fn a_threadripper_board_can_do_without_the_memory_areas() {
    let mut case = ryzen_desktop().chipset("TRX40", ChipsetClass::Trx40);
    let warned = |output: &ConfigOutput| output.notices.iter().any(|notice| notice.key.as_str() == "config.memoryExceptionsMissing");
    let normal = case.ok();
    assert!(normal.config.Booter.Quirks.DevirtualiseMmio && warned(&normal));
    assert_eq!(normal.variants[0].id, VariantId::FewerMemoryChanges, "it comes first");
    case.variants = vec![VariantId::FewerMemoryChanges];
    let changed = case.ok();
    assert!(!changed.config.Booter.Quirks.DevirtualiseMmio && !warned(&changed));
    assert!(ryzen_desktop().ok().variants.iter().all(|variant| variant.id != VariantId::FewerMemoryChanges));
}

/// The tables make these two changes. The settings only say whether they fit.
#[test]
fn changes_of_the_tables_are_offered_if_they_fit() {
    let mut case = comet_lake_desktop();
    let offered = |case: &Case, id| case.ok().variants.iter().any(|variant| variant.id == id);
    assert!(!offered(&case, VariantId::StayAsleep) && !offered(&case, VariantId::FreshUsb));
    case.variants = vec![VariantId::StayAsleep];
    assert!(matches!(case.run(), Err(ConfigError::VariantDoesNotFit { id: VariantId::StayAsleep })));
    case.acpi.hints.can_stay_asleep = true;
    case.acpi.hints.can_hide_hub = true;
    assert!(offered(&case, VariantId::FreshUsb) && !offered(&case, VariantId::StayAsleep), "one is in use");
}

/// OpenCore takes no notice of it before somebody switches it on, and the person can still ask for it.
#[test]
fn a_repair_that_waits_is_written_down_switched_off() {
    let mut case = comet_lake_desktop();
    let without = case.ok();
    case.acpi.hints.can_stay_asleep = true;
    let patch = |find: [u8; 8], replace: [u8; 8]| AcpiPatch { comment: "Sleep".into(), find: find.into(), replace: replace.into(), count: 1, ..AcpiPatch::default() };
    case.acpi.patches = vec![patch(*b"_OSI1234", *b"XOSI1234")];
    let table = GeneratedTable { file_name: "SSDT-PRW.aml".parse().unwrap(), comment: "Sleep".into(), bytes: (*b"made up").into() };
    case.acpi.waiting = Some(WaitingRepair { table, patches: vec![patch(*b"GPRW1234", *b"XPRW1234"), patch(*b"UPRW1234", *b"YPRW1234")] });
    let output = case.ok();
    let acpi = &output.config.ACPI;
    assert_eq!(acpi.Add.iter().map(|table| (table.Path.as_str(), table.Enabled)).collect::<Vec<_>>(), [("SSDT-EC.aml", true), ("SSDT-PRW.aml", false)]);
    assert_eq!(acpi.Patch.iter().map(|patch| (&patch.Find.0[..4], patch.Enabled)).collect::<Vec<_>>(), [(&b"_OSI"[..], true), (b"GPRW", false), (b"UPRW", false)]);
    assert!(output.files.iter().any(|file| file.as_str() == "ACPI/SSDT-PRW.aml"));
    assert!(output.variants.iter().any(|variant| variant.id == VariantId::StayAsleep), "it is not in use");
    // Nothing else is different, and nobody is told about it.
    let mut same = output.config.clone();
    same.ACPI = without.config.ACPI.clone();
    assert!(same == without.config && output.notices == without.notices);
}

/// A T480 gets VoodooRMI by itself, and nobody has tried that on one. So there is a way back.
#[test]
fn a_touchpad_can_go_back_to_its_plain_driver() {
    let id = VariantId::PlainTouchpad;
    let offered = |case: &Case| case.ok().variants.iter().any(|variant| variant.id == id);
    let mut case = kaby_lake_laptop();
    let refused = |case: &Case| matches!(case.run(), Err(ConfigError::VariantDoesNotFit { id: other }) if other == id);
    case.variants = vec![id];
    assert!(refused(&case), "it has no such touchpad");
    case.profile.input.push(InputDevice {
        key: DeviceKey::numbered(ChildKind::Input, 1),
        name: "Touchpad".into(),
        kind: InputKind::Touchpad,
        transport: Bus::Ps2,
        acpi_hid: Some("LEN0071".into()),
        id: None,
        acpi_path: None,
        internal: Tri::Yes,
        smbus_capable: Tri::Unknown,
    });
    // The kext plan leaves the driver out, and only then the change is done.
    assert!(!refused(&case) && !offered(&case));
    case.kexts.ordered.extend([kext("VoodooRMI"), kext("VoodooSMBus-RMI")]);
    assert!(refused(&case));
    case.variants.clear();
    assert!(offered(&case));
    // If the person asked for the driver, that choice is the one to undo.
    case.kexts.offers.push(KextId::from_static("VoodooRMI"));
    assert!(!offered(&case));
}

/// With a touch screen on the same bus the touchpad is asked again and again. The person can end that.
#[test]
fn a_touchpad_beside_a_touch_screen_can_report_by_itself() {
    let id = VariantId::TouchpadInterrupts;
    let asked = |case: &Case| {
        let output = case.ok();
        let argument = args(&output).contains("-vi2c-force-polling");
        (argument, output.variants.iter().any(|variant| variant.id == id))
    };
    let mut case = kaby_lake_laptop();
    case.kexts.ordered.push(kext("VoodooI2C"));
    case.kexts.requests.push(request("VoodooI2C", ConfigSetting::BootArgument("-vi2c-force-polling".into())));
    assert_eq!(asked(&case), (true, false));
    case.acpi.hints.gpio_trackpad_shared = true;
    assert_eq!(asked(&case), (true, true));
    case.variants = vec![id];
    assert_eq!(asked(&case), (false, false));
}

/// An app saves these names, so this list may only grow.
#[test]
fn every_alternative_has_a_name_that_stays() {
    use VariantId as V;
    let names = [
        (V::OtherMemorySettings, "otherMemorySettings"),
        (V::FlipVirtualMap, "flipVirtualMap"),
        (V::PciAddresses, "pciAddresses"),
        (V::NextPlatformId, "nextPlatformId"),
        (V::NoStartText, "noStartText"),
        (V::SoundLayout(7), "soundLayout:7"),
        (V::SoundLayout(0), "soundLayout:0"),
        (V::SecondScreenA, "secondScreenA"),
        (V::SecondScreenB, "secondScreenB"),
        (V::DriveDriver, "driveDriver"),
        (V::FastGraphicsMemory, "fastGraphicsMemory"),
        (V::FewerMemoryChanges, "fewerMemoryChanges"),
        (V::StayAsleep, "stayAsleep"),
        (V::FreshUsb, "freshUsb"),
        (V::HdmiSockets, "hdmiSockets"),
        (V::GraphicsTiles, "graphicsTiles"),
        (V::NoProcessorInfo, "noProcessorInfo"),
        (V::NoIsolationTable, "noIsolationTable"),
        (V::PlainTouchpad, "plainTouchpad"),
        (V::TouchpadInterrupts, "touchpadInterrupts"),
        (V::OtherBacklight, "otherBacklight"),
        (V::PlainRadeon, "plainRadeon"),
    ];
    let mut changes = std::collections::BTreeSet::new();
    for (id, name) in names {
        assert_eq!(id.to_string(), name);
        assert_eq!(name.parse(), Ok(id));
        changes.insert(id.change().key);
    }
    assert_eq!(changes.len(), names.len() - 1);
    assert_eq!(V::SoundLayout(7).change().args["layout"], "7");
    for wrong in ["", "soundLayout", "soundLayout:", "soundLayout:+7", "soundLayout:07", "soundLayout:70000", "NoStartText", "noStartText "] {
        assert!(wrong.parse::<V>().is_err(), "{wrong:?}");
    }
}

/// `disable-gpu` hides a card, but its power stays on. That matters only with a battery.
#[test]
fn a_hidden_second_chip_still_uses_the_battery() {
    let told = |case: &Case| {
        let notices = case.ok().notices;
        notices.iter().find(|notice| notice.key.as_str() == "config.hiddenGraphicsPower").map(|notice| notice.args["device"].clone())
    };
    let card = |case: Case| case.gpu((0x10de, 0x1c8d), GpuFamily::Pascal, Some("PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)"), GpuRole::Disabled);
    let laptop = card(kaby_lake_laptop());
    assert_eq!(told(&laptop), Some(laptop.profile.gpus[1].key.to_string()));
    assert_eq!(told(&kaby_lake_laptop()), None);
    assert_eq!(told(&card(comet_lake_desktop())), None);
}

#[test]
fn the_picture_menu_is_only_used_when_it_has_pictures() {
    let mut case = comet_lake_desktop();
    let text = case.ok();
    assert_eq!(text.config.Misc.Boot.PickerMode, PickerMode::Builtin);
    assert_eq!(drivers(&text), ["OpenRuntime.efi", "HfsPlus.efi", "ResetNvramEntry.efi"]);
    case.settings.menu = StartMenu::Pictures;
    case.settings.hfs_driver = HfsDriver::OpenHfsPlus;
    let pictures = case.ok();
    assert_eq!(pictures.config.Misc.Boot.PickerMode, PickerMode::External);
    assert_eq!(drivers(&pictures), ["OpenRuntime.efi", "OpenHfsPlus.efi", "OpenCanopy.efi", "ResetNvramEntry.efi"]);
    assert!(pictures.files.contains(&"Drivers/OpenCanopy.efi".parse().unwrap()));
}

/// OpenCore finds Windows by itself, and Linux only with help.
#[test]
fn linux_on_another_drive_is_in_the_menu() {
    let drive = |number, linux, start| Drive { holds_linux: linux, has_start_area: start, external: Tri::No, ..Drive::new(DeviceKey::imported(number), "Example") };
    let tools = |drives: Vec<Drive>| {
        let mut case = comet_lake_desktop();
        case.profile.drives = drives;
        case.ok()
    };
    // Drive 1 gets macOS.
    let linux = tools(vec![drive(1, Tri::No, Tri::Yes), drive(2, Tri::Yes, Tri::Yes)]);
    let [entry] = linux.config.Misc.Tools.as_slice() else { panic!("{:?}", linux.config.Misc.Tools) };
    assert_eq!((entry.Name.as_str(), entry.Path.as_str(), entry.Enabled, entry.Auxiliary, entry.RealPath), ("Linux", SHELL, true, false, true));
    assert!(entry.Arguments.ends_with(&format!(r"-delay 0 \EFI\OC\Tools\{}", LINUX.0)) && entry.Arguments.len() < 128);
    assert!(linux.files.contains(&format!("Tools/{SHELL}").parse().unwrap()));
    // The start files can be on a third drive.
    assert_eq!(tools(vec![drive(1, Tri::No, Tri::Yes), drive(2, Tri::Yes, Tri::No), drive(3, Tri::No, Tri::Yes)]).config.Misc.Tools.len(), 1);
    let none = [
        vec![],
        vec![drive(1, Tri::Yes, Tri::Yes)],
        vec![drive(1, Tri::Yes, Tri::Yes), drive(2, Tri::No, Tri::Yes)],
        vec![drive(1, Tri::No, Tri::Yes), drive(2, Tri::Unknown, Tri::Unknown)],
        // Only files on it.
        vec![drive(1, Tri::No, Tri::Yes), drive(2, Tri::Yes, Tri::No)],
        vec![drive(1, Tri::No, Tri::Yes), Drive { external: Tri::Yes, ..drive(2, Tri::Yes, Tri::Yes) }],
    ];
    for drives in none {
        assert_eq!(tools(drives.clone()).config.Misc.Tools, [], "{drives:?}");
    }
}

/// OpenCore's shell reads only lines that end like those of Windows or Linux, and no letters outside ASCII.
#[test]
fn the_file_for_linux_is_one_that_the_shell_reads() {
    let text = std::str::from_utf8(LINUX.1).unwrap();
    assert!(text.is_ascii() && text.lines().all(|line| line.len() < 1024));
    let count = |word: &str| text.lines().filter(|line| line.trim() == word || line.trim().starts_with(&format!("{word} "))).count();
    assert_eq!((count("for"), count("if")), (count("endfor"), count("endif")));
    assert!(text.lines().last() == Some("exit") && text.contains("ubuntu\\shimx64"));
}

#[test]
fn requests_of_kexts_are_carried_out_or_refused() {
    let mut case = comet_lake_desktop();
    case.kexts.ordered.push(kext("BlueToolFixup"));
    let device = pci_key(0x1f);
    let value = |bytes: &[u8]| Bytes::from(bytes);
    let set = |case: &mut Case, setting| case.kexts.requests = vec![request("Lilu", setting)];
    let refused = ConfigError::BadRequest { kext: "Lilu".parse().unwrap(), rule: RuleId::from_static("04.TEST") };

    // Ours already, with the same value: fine.
    let dongle = |bytes: &[u8]| ConfigSetting::Nvram { guid: APPLE.into(), name: "bluetoothExternalDongleFailed".into(), value: value(bytes) };
    set(&mut case, dongle(&[0]));
    let output = case.ok();
    assert_eq!(nvram(&output, APPLE, "bluetoothInternalControllerInfo").as_deref(), Some("0".repeat(28).as_str()));
    assert!(output.config.NVRAM.Delete[APPLE].contains(&"bluetoothExternalDongleFailed".to_owned()));
    set(&mut case, dongle(&[1]));
    assert!(matches!(case.run(), Err(ConfigError::Conflict { .. })));
    // These are not for kexts to decide.
    for name in ["csr-active-config", "revpatch", "boot-args", "", "#x"] {
        set(&mut case, ConfigSetting::Nvram { guid: APPLE.into(), name: name.into(), value: value(&[0]) });
        assert_eq!(case.run().unwrap_err(), refused, "{name}");
    }
    set(&mut case, ConfigSetting::Nvram { guid: "not a guid".into(), name: "a".into(), value: value(&[0]) });
    assert_eq!(case.run().unwrap_err(), refused);

    set(&mut case, ConfigSetting::DeviceProperty { device, name: "example".into(), value: PropertyValue::Text("a & b".into()) });
    assert_eq!(has(&case.ok(), SOUND, "example").as_deref(), Some("a & b"));
    let nowhere = pci_key(0x1e);
    set(&mut case, ConfigSetting::DeviceProperty { device: nowhere.clone(), name: "a".into(), value: PropertyValue::Bool(true) });
    assert_eq!(case.run().unwrap_err(), ConfigError::NoDevicePath { device: nowhere });

    set(&mut case, ConfigSetting::KernelQuirk(KernelQuirk::ForceAquantiaEthernet));
    let output = case.ok();
    // The quirk needs VT-d, so `DisableIoMapper` has to be off (05, KQ-10).
    assert!(output.config.Kernel.Quirks.ForceAquantiaEthernet && !output.config.Kernel.Quirks.DisableIoMapper);
    assert!(notice(&output, "config.networkNeedsVtd"));

    let block = |strategy| ConfigSetting::BlockKext {
        identifier: "com.apple.iokit.IOSkywalkFamily".into(),
        kernel: KernelRange { min: Some(DarwinVersion::new(23, 0, 0)), max: None },
        strategy,
    };
    set(&mut case, block(BlockStrategy::Exclude));
    // Without its replacement, macOS would miss a part of itself.
    assert!(matches!(case.run(), Err(ConfigError::ChecksFailed(_))));
    case.kexts.ordered.push(kext("IOSkywalkFamily"));
    let blocks = case.ok().config.Kernel.Block;
    assert_eq!((blocks.len(), blocks[0].MinKernel.as_str()), (1, "23.0.0"));
    // The kext that asks must be in the plan.
    case.kexts.requests = vec![request("AirportItlwm", block(BlockStrategy::Disable))];
    assert!(matches!(case.run(), Err(ConfigError::BadRequest { .. })));
}

#[test]
fn network_and_drive_controllers() {
    let mut case = comet_lake_desktop();
    let mut add = |device, id: (u16, u16), named: bool| {
        let (key, id) = (pci_key(device), PciId::new(id.0, id.1));
        let mut function = function(&key, id, Some(&format!("PciRoot(0x0)/Pci({device:#x},0x0)")));
        if named {
            function.acpi = Some(AcpiLocation { path: "\\_SB.PCI0.GLAN".parse().unwrap(), below: vec![] });
        }
        case.profile.pci.push(function);
        case.profile.network.push(NetworkDevice::new(key, NetKind::Ethernet, HwId::Pci(id)));
    };
    add(0x1c, (0x14e4, 0x1686), true);
    add(0x1d, (0x14e4, 0x1688), false);
    add(0x1e, (0x8086, 0x15f3), true);
    let drive = pci_key(0x17);
    case.profile.pci.push(function(&drive, PciId::new(0x8086, 0xa282), Some("PciRoot(0x0)/Pci(0x17,0x0)")));
    case.profile.storage.push(StorageController::new(drive, StorageMode::Ahci));
    let output = case.ok();
    assert_eq!(properties(&output, "PciRoot(0x0)/Pci(0x1c,0x0)"), []);
    let posing = [("IOName", "pci14e4,16b4"), ("built-in", "01"), ("device-id", "B4160000")];
    assert_eq!(properties(&output, "PciRoot(0x0)/Pci(0x1d,0x0)"), pairs(&posing));
    assert_eq!(properties(&output, "PciRoot(0x0)/Pci(0x17,0x0)"), pairs(&[("built-in", "01")]));
    // Only Catalina needs help with this Intel chip.
    assert_eq!(properties(&output, "PciRoot(0x0)/Pci(0x1e,0x0)"), []);
    let catalina = case.release(MacRelease::Catalina, 6).ok();
    assert_eq!(properties(&catalina, "PciRoot(0x0)/Pci(0x1e,0x0)"), pairs(&[("device-id", "F2150000")]));
}

#[test]
fn unknown_facts_stop_or_are_marked() {
    type Change = fn(&mut Case);
    let stops: [(Change, ConfigError); 10] = [
        (|c| c.plan.needs = [Need::RootPatcher].into(), ConfigError::NeedNotMet { need: Need::RootPatcher }),
        (|c| c.profile.firmware.boot_mode = Fact::measured(BootMode::Legacy, "test"), ConfigError::LegacyFirmware),
        (|c| c.profile.cpu.codename = Fact::default(), ConfigError::UnknownProcessor),
        (|c| c.profile.form_factor = Fact::default(), ConfigError::MissingFact { fact: "shape of the PC" }),
        (|c| c.profile.gpus[0].family = Fact::default(), ConfigError::NoGraphicsRule { device: pci_key(2) }),
        (|c| c.plan.gpu.roles = [].into(), ConfigError::PlanMismatch { what: "devices to switch off" }),
        (|c| c.profile.gpus.push(Gpu::new(pci_key(9), PciId::new(1, 1))), ConfigError::NoRole { device: pci_key(9) }),
        (|c| c.profile.gpus.clear(), ConfigError::PlanMismatch { what: "graphics devices" }),
        (|c| c.mac.model = "iMac19,1".parse().unwrap(), ConfigError::PlanMismatch { what: "Mac model and identity" }),
        (|c| c.profile.board.chipset = Fact::measured(Chipset { name: "B550".into(), class: ChipsetClass::Amd500,
            precision: ChipsetPrecision::Exact, lpc_id: None }, "test"), ConfigError::PlanMismatch { what: "processor and chipset" }),
    ];
    for (change, expected) in stops {
        let mut case = comet_lake_desktop();
        change(&mut case);
        assert_eq!(case.run().unwrap_err(), expected);
    }
    let mut blocked = comet_lake_desktop();
    blocked.acpi.results.push(AcpiResult {
        rule: RuleId::from_static("06.TEST"),
        outcome: AcpiOutcome::Blocked,
        reason: MessageKey::from_static("test"),
        evidence: Evidence::Verified,
        notice: None,
    });
    assert_eq!(blocked.run().unwrap_err(), ConfigError::AcpiBlocked);

    // An unknown chipset follows the processor, and says so.
    let guessed = comet_lake_desktop().chipset("New", ChipsetClass::Unsupported).ok();
    assert_eq!(guessed.config.Booter, comet_lake_desktop().ok().config.Booter);
    assert!(notice(&guessed, "config.chipsetGuessed") && notice(&guessed, "config.lessTested"));
    let decision = guessed.decisions.iter().find(|d| d.key_path == "Booter/Quirks/SetupVirtualMap").unwrap();
    assert_eq!(decision.evidence, Evidence::Uncertain);

    // The place of Intel's built-in graphics never changes. Others have to be read.
    let mut placeless = comet_lake_desktop();
    placeless.profile.pci.retain(|function| function.key != pci_key(2));
    assert!(placeless.ok().config == comet_lake_desktop().ok().config);
}

/// A need of the plan is in the settings, or there is no config.
#[test]
fn every_need_is_carried_out_or_refused() {
    let with = |case: &Case, need| {
        let mut case = case.clone();
        case.plan.needs = [need].into();
        case.run().map(|_| ()).map_err(|error| {
            let same = matches!(&error, ConfigError::NeedNotMet { need: other } if *other == need);
            assert!(same || matches!(error, ConfigError::NoGraphicsIdentity { .. }), "{error:?}");
        })
    };
    let (intel, amd) = (comet_lake_with_card(), ryzen_desktop());
    // Nothing in these two PCs answers any of them, except the AMD patches.
    let drivers = [GraphicsDriver::WhateverXe, GraphicsDriver::NootedRed, GraphicsDriver::HackbookRadeon, GraphicsDriver::NullMoth];
    let plain = [
        Need::AmdKernelPatches, Need::CometLakeCpuIdentity, Need::CryptexFixup, Need::KabyLakeIdentity, Need::GpuIdentity,
        Need::NvmeFix, Need::SkHynixDrive, Need::RootPatcher,
    ];
    for need in plain.into_iter().chain(drivers.map(Need::GraphicsDriver)) {
        assert_eq!(with(&intel, need), Err(()), "{need:?}");
        assert_eq!(with(&amd, need).is_ok(), need == Need::AmdKernelPatches, "{need:?}");
    }

    // Kexts count only if they load on the macOS that is installed.
    for (need, name) in [(Need::CryptexFixup, "CryptexFixup"), (Need::NvmeFix, "NVMeFix"), (Need::SkHynixDrive, "PC711Probe")] {
        let mut case = intel.clone();
        case.kexts.ordered.push(kext(name));
        assert_eq!(with(&case, need), Ok(()));
        case.kexts.ordered.last_mut().unwrap().kernel = MacRelease::Ventura.kernel_range();
        assert_eq!(with(&case, need), Err(()));
    }
    let alder = intel.cpu(CpuCodename::AlderLakeS, SkuLine::Core, "12400", "12th Gen Intel Core i5-12400", 6);
    assert_eq!(with(&alder, Need::CometLakeCpuIdentity), Ok(()));

    let skylake = comet_lake_desktop_as(CpuCodename::Skylake, "6700", (0x8086, 0x1912), GpuFamily::Skylake)
        .chipset("Z170", ChipsetClass::IntelOld);
    assert_eq!(with(&skylake.clone().release(MacRelease::Ventura, 6), Need::KabyLakeIdentity), Ok(()));
    assert_eq!(with(&skylake.release(MacRelease::Monterey, 6), Need::KabyLakeIdentity), Err(()));
}

/// On macOS 10.13 an UHD 630 needs the id and the settings of an HD 630 (WhateverGreen's FAQ), even
/// if the plan forgets to say so.
#[test]
fn uhd_630_poses_as_hd_630_on_high_sierra() {
    let high_sierra = |shape, needs: &[Need]| {
        let mut case = coffee_lake_desktop().release(MacRelease::HighSierra, 7);
        case.profile.form_factor = Fact::measured(shape, "test");
        if shape == FormFactor::MiniPc {
            // With the processor of a desktop it would be one.
            case.profile.cpu.codename = Fact::measured(CpuCodename::CoffeeLakeH, "test");
        }
        case.plan.needs = needs.iter().copied().collect();
        case
    };
    for needs in [&[][..], &[Need::GpuIdentity]] {
        for (shape, platform, id) in [
            (FormFactor::Desktop, "00001259", "12590000"),
            (FormFactor::MiniPc, "00001B59", "1B590000"),
            (FormFactor::Laptop, "00001B59", "1B590000"),
        ] {
            let case = high_sierra(shape, needs);
            let output = case.ok();
            assert_eq!(has(&output, IGPU, "AAPL,ig-platform-id").as_deref(), Some(platform), "{shape:?}");
            assert_eq!(has(&output, IGPU, "device-id").as_deref(), Some(id), "{shape:?}");
            assert_eq!(evidence(&output, "device-id"), [Evidence::Uncertain]);
        }
    }
    let mut case = high_sierra(FormFactor::Desktop, &[Need::GpuIdentity]);
    case.plan.gpu.roles.insert(pci_key(2), GpuRole::HelperNoScreen);
    let case = case.gpu((0x1002, 0x67df), GpuFamily::Polaris10, Some(CARD), GpuRole::Display);
    assert_eq!(properties(&case.ok(), IGPU), pairs(&[("AAPL,ig-platform-id", "03001259"), ("device-id", "12590000")]));

    // The FAQ speaks only of UHD 630. The others pose as the older chip of their own size.
    for (device, platform, id) in
        [(0x3ea0, "00001659", "16590000"), (0x9b41, "00001659", "16590000"), (0x3ea5, "02002659", "26590000")]
    {
        let mut other = high_sierra(FormFactor::Laptop, &[Need::GpuIdentity]);
        other.profile.gpus[0].id = PciId::new(0x8086, device);
        let family = if device == 0x9b41 { GpuFamily::CometLake } else { GpuFamily::CoffeeLake };
        other.profile.gpus[0].family = Fact::measured(family, "test");
        let output = other.ok();
        assert_eq!(has(&output, IGPU, "AAPL,ig-platform-id").as_deref(), Some(platform), "{device:x}");
        assert_eq!(has(&output, IGPU, "device-id").as_deref(), Some(id), "{device:x}");
    }
    let mojave = coffee_lake_desktop().release(MacRelease::Mojave, 6).ok();
    assert_eq!(has(&mojave, IGPU, "device-id"), None);
}

/// Another card shows the picture. Built-in graphics that no source has settings for are not
/// needed then, so they are switched off instead of stopping the build.
#[test]
fn a_helper_without_settings_is_switched_off() {
    for (id, family, release, minor) in [
        (0x1616, GpuFamily::Broadwell, MacRelease::Monterey, 6),
        (0x3e96, GpuFamily::CoffeeLake, MacRelease::HighSierra, 7),
        (0x9bc8, GpuFamily::CometLake, MacRelease::Mojave, 6),
    ] {
        let mut case = coffee_lake_desktop().release(release, minor);
        (case.profile.gpus[0].id, case.profile.gpus[0].family) = (PciId::new(0x8086, id), Fact::measured(family, "test"));
        // As the display it has to work, or there is no config.
        let alone = case.clone().run();
        assert!(alone.is_ok(), "{alone:?}");
        case.plan.gpu.roles.insert(pci_key(2), GpuRole::HelperNoScreen);
        let case = case.gpu((0x1002, 0x67df), GpuFamily::Polaris10, Some(CARD), GpuRole::Display);
        let output = case.ok();
        assert_eq!(properties(&output, IGPU).len(), 1, "{family:?}");
        assert!(has(&output, IGPU, "disable-gpu").is_some());
        assert!(output.decisions.iter().any(|decision| decision.reason.as_str() == "config.helperGraphicsOff"));
        // Nothing would read the setting.
        assert_eq!(case.without_kext("WhateverGreen").run().unwrap_err(), ConfigError::CannotSwitchOff { device: pci_key(2) });
    }
}

/// Dortania's page for these processors goes by the processor. No list knows their chipsets.
#[test]
fn old_amd_processors_need_no_known_chipset() {
    let mut case = ryzen_desktop().release(MacRelease::Monterey, 6);
    case.profile.cpu.codename = Fact::measured(CpuCodename::AmdFamily15h, "test");
    for class in [ChipsetClass::Unknown, ChipsetClass::Unsupported, ChipsetClass::Amd300] {
        let output = case.clone().chipset("Example", class).ok();
        let quirks = &output.config.Booter.Quirks;
        assert!(quirks.EnableWriteUnprotector && quirks.SetupVirtualMap, "{class:?}");
        assert!(!quirks.RebuildAppleMemoryMap && !quirks.DevirtualiseMmio && !quirks.SyncRuntimePermissions);
        assert!(!notice(&output, "config.chipsetGuessed"));
    }
    let intel = case.chipset("Z390", ChipsetClass::Intel300).run().unwrap_err();
    assert_eq!(intel, ConfigError::PlanMismatch { what: "processor and chipset" });
}

/// A card that must pose as its sibling: with an id from the table, or not at all.
#[test]
fn cards_that_need_another_id_get_one_or_are_refused() {
    let id = PciId::new(0x1002, 0x699f);
    let mut case = comet_lake_with_card();
    let card = case.profile.gpus.iter_mut().find(|gpu| gpu.id.vendor == 0x1002).unwrap();
    (card.id, card.family) = (id, Fact::measured(GpuFamily::Polaris12, "test"));
    case.plan.needs = [Need::GpuIdentity].into();
    let refused = ConfigError::NoGraphicsIdentity { device: pci_key(1) };
    assert_eq!(case.run().unwrap_err(), refused);
    // Made up. The real table is in `hackbook-data`.
    case.data.gpu_identities.insert(id, PciId::new(0x1002, 0x67ff));
    assert_eq!(has(&case.ok(), CARD, "device-id").as_deref(), Some("FF670000"));
    // Nothing would read the property.
    assert!(case.without_kext("WhateverGreen").run().is_err());
}

/// 00, C01: below Big Sur it needs Secure Boot or `Kernel/Force`, and we write neither.
#[test]
fn intel_wifi_that_cannot_load_is_refused() {
    let mut case = ice_lake_laptop();
    case.kexts.ordered.push(kext("AirportItlwm"));
    for release in MacRelease::ALL {
        let result = case.clone().release(release, 6).run();
        if release <= MacRelease::Catalina {
            assert_eq!(result.unwrap_err(), ConfigError::KextCannotLoad { kext: "AirportItlwm".parse().unwrap() });
        } else {
            assert!(result.is_ok(), "{release}");
        }
    }
}

#[test]
fn a_config_for_another_opencore_is_refused() {
    let case = comet_lake_desktop();
    let input = |version| ConfigInput {
        profile: &case.profile, data: &case.data, plan: &case.plan, mac: &case.mac, identity: &case.identity,
        acpi: &case.acpi, kexts: &case.kexts, build: case.build, opencore_version: version, amd_patches: None, network_patches: None,
        settings: case.settings, variants: &[],
    };
    assert!(generate(&input("1.0.8")).is_ok());
    assert_eq!(generate(&input("1.0.9")).unwrap_err(), ConfigError::OpenCoreVersion);
}

#[test]
fn placeholders_and_private_values() {
    let private = ["TESTSERIAL01", "TESTBOARDSERIAL01", "01234567-89AB-4CDE-8F01-23456789ABCD", "02DEADBEEF01", "At6tvu8B"];
    let mut case = comet_lake_desktop();
    let output = case.ok();
    let file = String::from_utf8(output.plist.expose().clone()).unwrap();
    assert!(["TESTSERIAL01", "TESTBOARDSERIAL01", "01234567-89AB-4CDE-8F01-23456789ABCD", "At6tvu8B"].iter().all(|v| file.contains(v)));
    let mut shown = format!("{output:?} {:#?} {:?}", output.config, case.identity);
    shown += &serde_json::to_string(&(&output.decisions, &output.notices, &output.variants)).unwrap();
    assert!(private.iter().all(|value| !shown.contains(value)));
    assert_eq!(output.decisions.iter().filter(|decision| decision.value == "[hidden]").count(), 4);

    let bad: [(&str, fn(&mut IdentityFields)); 9] = [
        ("SystemSerialNumber", |i| i.serial = Private::new("W00000000001".into())),
        ("SystemSerialNumber", |i| i.serial = Private::new(String::new())),
        ("SystemSerialNumber", |i| i.serial = Private::new("secret value".into())),
        ("MLB", |i| i.board_serial = Private::new("M0000000000000001".into())),
        ("MLB", |i| i.board_serial = Private::new("A000000000000000Z".into())),
        ("SystemUUID", |i| i.uuid = Private::new("00000000-0000-0000-0000-000000000000".into())),
        ("SystemUUID", |i| i.uuid = Private::new("not a uuid".into())),
        ("ROM", |i| i.rom = Private::new([0x11, 0x22, 0x33, 0x44, 0x55, 0x66])),
        ("ROM", |i| i.rom = Private::new([0; 6])),
    ];
    for (field, change) in bad {
        case = comet_lake_desktop();
        change(&mut case.identity);
        assert_eq!(case.run().unwrap_err(), ConfigError::Identity { field });
    }
}

/// Whatever differs from the base has a decision with a rule and a reason.
#[test]
fn every_change_is_explained() {
    fn changes(path: &str, base: Option<&Value>, value: &Value, found: &mut Vec<String>) {
        match (base.and_then(Value::as_dict), value.as_dict()) {
            (Some(base), Some(dict)) => {
                for (key, value) in dict {
                    changes(&format!("{path}/{key}"), base.get(key), value, found);
                }
            }
            _ if base != Some(value) => found.push(path.trim_start_matches('/').to_owned()),
            _ => {}
        }
    }
    let base = schema::Node::to_value(&OcConfig::default());
    let mut aquantia = coffee_lake_desktop().maker("HP");
    aquantia.kexts.requests = vec![request("Lilu", ConfigSetting::KernelQuirk(KernelQuirk::ForceAquantiaEthernet))];
    for case in [comet_lake_with_card(), ryzen_desktop(), ice_lake_laptop(), kaby_lake_laptop(), aquantia] {
        let output = case.ok();
        let mut found = Vec::new();
        changes("", Some(&base), &schema::Node::to_value(&output.config), &mut found);
        // `Delete` only lists the names of `Add` again.
        for path in found.iter().filter(|path| !path.starts_with("NVRAM/Delete")) {
            let explained = output.decisions.iter().any(|d| path.starts_with(&d.key_path) || d.key_path.starts_with(path));
            assert!(explained, "{path}");
        }
        assert!(output.decisions.iter().all(|d| d.evidence != Evidence::HardwareTested));
    }
}

/// Aquantia chips: patches from macOS 12.3 on, for every processor. Before, VT-d on Intel only.
#[test]
fn aquantia_network_works_without_vtd() {
    use hackbook_config::aquantia::{NetworkPatchError, NetworkPatches};
    let with_card = |mut case: Case| {
        case.data = HardwareData::bundled().unwrap().clone();
        let id: PciId = "1D6A-07B1".parse().unwrap();
        case.profile.network.push(NetworkDevice::new(pci_key(0x1b), NetKind::Ethernet, HwId::Pci(id)));
        case
    };
    for (case, before) in [(comet_lake_desktop(), 0), (ryzen_desktop(), EXPECTED_PATCHES)] {
        let amd = before > 0;
        let mut case = with_card(case.release(MacRelease::Sequoia, 6));
        case.plan.needs.insert(Need::NetworkPatches);
        assert_eq!(case.run().unwrap_err(), ConfigError::NetworkPatches(NetworkPatchError::Missing));
        case.network = Some(NetworkPatches::read(&network_file(|_| {})).unwrap());
        let output = case.ok();
        let kernel = &output.config.Kernel;
        let own: Vec<_> = kernel.Patch.iter().filter(|patch| patch.Identifier.ends_with("Aqtion")).collect();
        assert!(own.len() == 9 && own.iter().all(|patch| patch.Enabled && !patch.Base.is_empty()));
        assert_eq!((own[0].MinKernel.as_str(), own[8].MinKernel.as_str()), ("21.4.0", "23.0.0"));
        assert_eq!(kernel.Patch.len(), before + 9);
        assert!(kernel.Quirks.ForceAquantiaEthernet && kernel.Quirks.DisableIoMapper != amd);
        assert!(!notice(&output, "config.networkNeedsVtd"));
    }
    let old = with_card(comet_lake_desktop().release(MacRelease::BigSur, 6)).ok();
    assert!(old.config.Kernel.Quirks.ForceAquantiaEthernet && !old.config.Kernel.Quirks.DisableIoMapper);
    assert!(notice(&old, "config.networkNeedsVtd"));
    // Nobody can turn on VT-d on an AMD board.
    let old = with_card(ryzen_desktop().release(MacRelease::BigSur, 6)).ok();
    assert!(!old.config.Kernel.Quirks.ForceAquantiaEthernet && !notice(&old, "config.networkNeedsVtd"));

    let wrong = |change: fn(&mut Vec<hackbook_config::schema::KernelPatch>)| NetworkPatches::read(&network_file(change)).unwrap_err();
    let at = |path: &str| NetworkPatchError::WrongForm { path: path.into() };
    assert_eq!(wrong(|p| drop(p.remove(0))), at("Kernel/Patch"));
    assert_eq!(wrong(|p| p[2].Identifier = "kernel".into()), at("Kernel/Patch/2"));
    assert_eq!(wrong(|p| p[3].Replace = vec![1].into()), at("Kernel/Patch/3"));
    assert_eq!(wrong(|p| p[4].MinKernel = "x".into()), at("Kernel/Patch/4"));
    assert!(matches!(NetworkPatches::read(b"<html>404</html>"), Err(NetworkPatchError::NotReadable(_))));
}

/// A mini PC with the parts of a desktop gets the settings of a desktop. One called NUC does not.
#[test]
fn mini_pcs_and_their_screens() {
    let mini = |codename, name: &str| {
        let mut case = comet_lake_desktop().maker(name);
        case.profile.form_factor = Fact::measured(FormFactor::MiniPc, "test");
        case.profile.cpu.codename = Fact::measured(codename, "test");
        let output = case.ok();
        (has(&output, IGPU, "AAPL,ig-platform-id").unwrap(), args(&output).contains("igfxonln=1"))
    };
    assert_eq!(mini(CpuCodename::CometLakeS, "Example"), ("00009B3E".into(), true));
    assert_eq!(mini(CpuCodename::CometLakeH, "Example"), ("00009B3E".into(), true));
    assert_eq!(mini(CpuCodename::CometLakeH, "NUC10"), ("07009B3E".into(), false));
}

#[test]
fn a_chromebook_of_another_maker_keeps_its_memory_protected() {
    let mut case = kaby_lake_laptop().maker("HP");
    assert!(!case.ok().config.Booter.Quirks.ProtectMemoryRegions);
    case.profile.pci[0].subsystem = Some(SubsystemId { vendor: 0x1ae0, device: 1 });
    let quirks = case.ok().config;
    assert!(quirks.Booter.Quirks.ProtectMemoryRegions && quirks.Kernel.Quirks.LapicKernelPanic);
}

#[test]
fn a_4k_screen_needs_an_argument_up_to_catalina() {
    let with = |release, width, height| args(&comet_lake_desktop().release(release, 6).screen(width, height, false).ok()).contains("-cdfon");
    assert!(with(MacRelease::Catalina, 3840, 2160) && !with(MacRelease::Catalina, 2560, 1440));
    assert!(!with(MacRelease::BigSur, 3840, 2160));
}

#[test]
fn laptops_get_the_arguments_for_their_screen() {
    let ice = args(&ice_lake_laptop().ok());
    assert!(ice.contains("-noDC9") && !ice.contains("applbkl"), "{ice}");
    let second = |case: Case| case.gpu((0x10de, 0x1c8d), GpuFamily::Pascal, Some("PciRoot(0x0)/Pci(0x1,0x0)/Pci(0x0,0x0)"), GpuRole::Disabled);
    assert!(args(&second(ice_lake_laptop()).ok()).contains("applbkl=1"));
}

/// 13 to 19 inch laptops with an i5-1235U and its relatives: two fast cores, eight small ones.
fn hybrid_laptop(threads: Option<u16>, numbers: Option<u8>) -> Case {
    let mut case = ice_lake_laptop().cpu(CpuCodename::AlderLakeU, SkuLine::Core, "1235", "12th Gen Intel Core i5-1235U", 10);
    case.profile.cpu.topology.logical_processors = threads;
    case.profile.cpu.topology.thread_numbers = numbers;
    case
}

/// What OpenCore does with an entry of `Kernel/Patch`, on the bytes behind its function.
fn carry_out(patch: &hackbook_config::schema::KernelPatch, code: &mut [u8]) -> bool {
    let (find, size) = (&patch.Find.0, patch.Find.len());
    let fits = |at: usize| (0..size).all(|i| code[at + i] & patch.Mask[i] == find[i] & patch.Mask[i]);
    let end = code.len().min(patch.Limit as usize);
    let Some(at) = (0..=end - size).find(|at| fits(*at)) else { return false };
    for i in 0..size {
        code[at + i] = code[at + i] & !patch.ReplaceMask[i] | patch.Replace[i] & patch.ReplaceMask[i];
    }
    true
}

/// OpenCore 1.0.8 always writes 128. After our patch there are the bytes that the newer OpenCore writes.
#[test]
fn processors_with_two_kinds_of_core_get_their_own_number_of_threads() {
    let output = hybrid_laptop(Some(12), Some(64)).ok();
    let patches = &output.config.Kernel.Patch;
    let ranges: Vec<_> = patches.iter().map(|p| (p.MinKernel.as_str(), p.MaxKernel.as_str())).collect();
    assert_eq!(ranges, [("18.0.0", "20.99.99"), ("21.0.0", "22.3.99"), ("22.4.0", "")]);
    for patch in patches {
        assert_eq!((patch.Base.as_str(), patch.Identifier.as_str(), patch.Count, patch.Limit), ("_cpuid_set_info", "kernel", 1, 0x4000));
        let sizes = [patch.Mask.len(), patch.Replace.len(), patch.ReplaceMask.len()];
        assert_eq!(sizes, [patch.Find.len(); 3]);
    }
    // Before and after: `mov` into `eax` and `edx`, and the short form. Around it is what macOS 15.4 has there.
    let around = |middle: &[u8]| [&[0x83, 0xe0, 0x07, 0x44, 0x89, 0xea], middle, &[0x15, 0xf8, 0xd6, 0xe6, 0x00]].concat();
    let cases: [(usize, &[u8], &[u8]); 5] = [
        (0, &[0xb8, 128, 0, 0, 0, 0x89], &[0xb8, 64, 0, 0, 0, 0x89]),
        (0, &[0xba, 128, 0, 0, 0, 0x89], &[0xba, 64, 0, 0, 0, 0x89]),
        (1, &[0xc1, 0xe8, 0x1a, 0x90, 0xb0, 128, 0x89], &[0xc1, 0xe8, 0x1a, 0x90, 0xb0, 64, 0x89]),
        (1, &[0xc1, 0xea, 0x1a, 0x90, 0xb2, 128, 0x89], &[0xc1, 0xea, 0x1a, 0x90, 0xb2, 64, 0x89]),
        (2, &[0xba, 128, 0, 0, 0, 0x89], &[0xba, 64, 0, 0, 0, 0x89]),
    ];
    for (patch, old, new) in cases {
        let mut code = around(old);
        assert!(carry_out(&patches[patch], &mut code));
        assert_eq!(code, around(new));
        // A newer OpenCore has written the right number, and then there is nothing to do.
        assert!(!carry_out(&patches[patch], &mut code));
    }
    assert!(output.config.Kernel.Quirks.ProvideCurrentCpuInfo && !notice(&output, "config.threadNumbersUnknown"));
}

#[test]
fn the_number_of_threads_is_left_alone_where_it_is_right() {
    let patches = |case: Case| {
        let output = case.ok();
        (output.config.Kernel.Patch.len(), output.config.Kernel.Quirks.ProvideCurrentCpuInfo, notice(&output, "config.threadNumbersUnknown"))
    };
    assert_eq!(patches(hybrid_laptop(Some(12), Some(128))), (0, true, false));
    // The small cores are off in the BIOS, so OpenCore takes the usual way.
    assert_eq!(patches(hybrid_laptop(Some(20), Some(64))), (0, true, false));
    // The newer OpenCore changes nothing if the numbers don't fit together.
    assert_eq!(patches(hybrid_laptop(Some(12), Some(8))), (0, false, false));
    // Made from a report.
    assert_eq!(patches(hybrid_laptop(None, None)), (0, true, true));
    assert_eq!(patches(hybrid_laptop(None, Some(32))), (3, true, false));
    for case in [comet_lake_desktop(), ice_lake_laptop(), kaby_lake_laptop()] {
        assert_eq!(patches(case), (0, false, false));
    }
}

#[test]
fn old_intel_clocks_get_only_the_clock_patches() {
    let mut case = kaby_lake_laptop().cpu(CpuCodename::IvyBridge, SkuLine::Core, "3210", "Intel Core i5-3210M", 2);
    case.plan.needs.insert(Need::ClockPatches);
    // The rules of the kexts left the kext out.
    let count = |output: &ConfigOutput| output.config.Kernel.Patch.len();
    let before = case.ok();
    assert_eq!(count(&before), 0);
    case.kexts.ordered.push(kext("ForgedInvariant"));
    assert_eq!(case.run().unwrap_err(), ConfigError::AmdPatchesMissing);
    case.amd = Some(read_amd(|_| {}).unwrap());
    let output = case.ok();
    assert_eq!(count(&output), 1);
    assert!(output.config.Kernel.Patch[0].Comment.contains("non-monotonic") && output.config.Kernel.Patch[0].Enabled);
}
