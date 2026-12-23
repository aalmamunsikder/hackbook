//! T-23: break each rule once, and see that its check notices.

use hackbook_config::check::{check, CheckContext, Problem};
use hackbook_config::plist::Value;
use hackbook_config::schema::*;
use hackbook_config::special::Special;
use hackbook_types::{BuildProfile, Bytes, CpuVendor, MacRelease, Private};

use crate::pcs::*;

fn context(processor: CpuVendor, build: BuildProfile) -> CheckContext<'static> {
    let cores = (processor == CpuVendor::Amd).then_some(6);
    CheckContext { processor, cores, small: false, amd_patches: None, build, keep_nvram: false, display: Some(IGPU.to_owned()), special: Special::default(), release: MacRelease::Sequoia }
}

fn rules(problems: &[Problem]) -> Vec<&str> {
    assert!(problems.iter().all(Problem::is_error));
    problems.iter().map(|problem| problem.rule.as_str()).collect()
}

type Break = fn(&mut OcConfig);

fn set(config: &mut OcConfig, device: &str, name: &str, value: Value) {
    config.DeviceProperties.Add.entry(device.into()).or_default().insert(name.into(), value);
}

fn boot_args(config: &mut OcConfig, args: &str) {
    config.NVRAM.Add.get_mut(APPLE).unwrap().insert("boot-args".into(), Value::Text(args.into()));
}

fn driver(name: &str) -> Driver {
    Driver { Path: name.into(), ..Driver::default() }
}

#[test]
fn intel_checks() {
    let good = comet_lake_desktop().ok().config;
    let install = context(CpuVendor::Intel, BuildProfile::Install);
    assert_eq!(check(&good, &install), []);

    let breaks: &[(&str, Break)] = &[
        ("05.CK-01", |c| c.Booter.Quirks.EnableWriteUnprotector = true),
        ("05.CK-01", |c| c.Booter.Quirks.RebuildAppleMemoryMap = false),
        ("05.CK-02", |c| c.UEFI.Drivers.retain(|d| d.Path != "OpenRuntime.efi")),
        ("05.CK-03", |c| c.Booter.Quirks.ProvideCustomSlide = false),
        ("05.CK-04", |c| {
            c.Booter.Quirks.DevirtualiseMmio = false;
            c.Booter.MmioWhitelist.push(MmioEntry::default());
        }),
        ("05.CK-05", |c| c.Kernel.Quirks.CustomSMBIOSGuid = false),
        ("05.CK-05", |c| c.PlatformInfo.UpdateSMBIOSMode = SmbiosMode::Create),
        ("05.CK-06", |c| c.UEFI.Drivers.push(driver("OpenCanopy.efi"))),
        ("05.CK-06", |c| c.Misc.Boot.PickerMode = PickerMode::External),
        ("05.CK-07", |c| c.UEFI.Drivers.push(driver("OpenUsbKbDxe.efi"))),
        ("05.CK-08", |c| c.Misc.Security.ScanPolicy = 0x10_F103),
        ("05.CK-08", |c| c.Misc.Security.Vault = VaultMode::Secure),
        ("05.CK-08", |c| c.Misc.Security.DmgLoading = DmgLoading::Any),
        ("05.CK-09", |c| c.UEFI.APFS.EnableJumpstart = false),
        ("05.CK-11", |c| c.Kernel.Emulate.DummyPowerManagement = true),
        ("05.CK-11", |c| c.Kernel.Patch = ryzen_desktop().ok().config.Kernel.Patch),
        ("05.CK-12", |c| {
            let block = KernelBlock { Strategy: BlockStrategy::Exclude, ..KernelBlock::default() };
            c.Kernel.Block.push(KernelBlock { Identifier: "com.apple.iokit.IOSkywalkFamily".into(), ..block });
        }),
        ("05.CK-13", |c| {
            let bits = Value::Data([3, 0x0a, 0, 0].into());
            c.NVRAM.Add.get_mut(APPLE).unwrap().insert("csr-active-config".into(), bits);
        }),
        ("05.CK-13", |c| c.NVRAM.Delete.get_mut(APPLE).unwrap().retain(|name| name != "csr-active-config")),
        ("05.CK-14", |c| boot_args(c, "alcid=1")),
        ("05.CK-15", |c| boot_args(c, "-igfxvesa")),
        ("05.CK-15", |c| boot_args(c, "amfi=0x80")),
        ("05.CK-16", |c| boot_args(c, "-v  a=1")),
        ("05.CK-16", |c| boot_args(c, "a=1 a=2")),
        ("05.CK-16", |c| boot_args(c, "ü")),
        ("05.CK-16", |c| boot_args(c, &"x".repeat(1024))),
        ("05.CK-17", |c| set(c, "PciRoot(0x0)", "a", Value::Bool(true))),
        ("05.CK-17", |c| set(c, "PciRoot(0x0)/Pci(0x02,0x0)", "a", Value::Bool(true))),
        ("05.CK-18", |c| set(c, IGPU, "device-id", Value::Data([1, 2].into()))),
        ("05.CK-18", |c| set(c, IGPU, "AAPL,ig-platform-id", Value::Text("00009B3E".into()))),
        ("05.CK-19", |c| c.PlatformInfo.Generic.SystemSerialNumber = Private::new("W00000000001".into())),
        ("05.CK-19", |c| c.PlatformInfo.Generic.ROM = Private::new(Bytes::default())),
        ("05.CK-19", |c| c.PlatformInfo.Generic.SystemProductName = "PC".into()),
        ("05.CK-20", |c| set(c, IGPU, "disable-gpu", Value::Bool(true))),
        ("05.CK-24", |c| {
            c.DeviceProperties.Add.remove(IGPU);
            set(c, IGPU, "disable-gpu", Value::Data([1].into()));
        }),
        ("05.CK-21", |c| c.Misc.Debug.Target |= 0x80),
        ("05.CK-23", |c| {
            c.ACPI.Patch.push(AcpiPatch { Find: [1].into(), Replace: [1, 2].into(), ..AcpiPatch::default() });
        }),
        ("05.CK-23", |c| c.Kernel.Add[0].MinKernel = "24".into()),
        ("05.CK-23", |c| (c.Kernel.Add[0].MinKernel, c.Kernel.Add[0].MaxKernel) = ("24.0.0".into(), "23.0.0".into())),
        ("05.kextOrder", |c| c.Kernel.Add.rotate_left(1)),
        ("05.kextParent", |c| c.Kernel.Add[1].BundlePath = "Other.kext/Contents/PlugIns/VirtualSMC.kext".into()),
        ("05.3.15", |c| c.Kernel.Add[0].ExecutablePath = "x".repeat(192)),
        ("05.3.15", |c| c.ACPI.Add[0].Path = "../../../other".into()),
        ("05.3.15", |c| c.ACPI.Add.push(AcpiAdd { Path: "ssdt-ec.AML".into(), ..AcpiAdd::default() })),
        ("05.3.7", |c| c.Kernel.Emulate.Cpuid1Data = [1, 2, 3, 4].into()),
        ("05.3.11.1", |c| c.UEFI.Drivers[0].LoadEarly = true),
        ("05.3.11.1", |c| c.UEFI.Drivers.retain(|d| d.Path != "HfsPlus.efi")),
        ("05.3.11.2", |c| c.UEFI.APFS.MinVersion = -1),
        ("05.BQ-12", |c| c.Booter.Quirks.ResizeAppleGpuBars = 8),
        ("05.KQ-04", |c| c.Kernel.Quirks.AppleXcpmForceBoost = true),
        ("05.KQ-13", |c| c.Kernel.Quirks.XhciPortLimit = true),
    ];
    for (at, (rule, change)) in breaks.iter().enumerate() {
        let mut bad = good.clone();
        change(&mut bad);
        assert!(bad != good, "{at} {rule}");
        let problems = check(&bad, &install);
        assert!(rules(&problems).contains(rule), "{at} {rule}: {problems:?}");
        // Mistakes may show up twice, but not all over the place.
        assert!(problems.len() <= 3 || *rule == "05.kextOrder", "{at} {rule}: {problems:?}");
    }

    // Depends on what the config is for.
    let daily = context(CpuVendor::Intel, BuildProfile::Daily);
    assert_eq!(rules(&check(&good, &daily)), ["05.CK-21", "05.CK-21"]);
    let lenovo = CheckContext { keep_nvram: true, ..install };
    assert_eq!(rules(&check(&good, &lenovo)), ["05.CK-22"]);
}

#[test]
fn amd_checks() {
    let case = ryzen_desktop();
    let good = case.ok().config;
    let amd = CheckContext { display: Some(CARD.to_owned()), amd_patches: case.amd.as_ref(), ..context(CpuVendor::Amd, BuildProfile::Install) };
    assert_eq!(check(&good, &amd), []);
    let breaks: &[(&str, Break)] = &[
        ("05.CK-10", |c| c.Kernel.Quirks.ProvideCurrentCpuInfo = false),
        ("05.CK-10", |c| c.Kernel.Emulate.DummyPowerManagement = false),
        ("05.CK-10", |c| c.Kernel.Patch[0].Replace.0[1] = 12),
        ("05.CK-10", |c| c.Kernel.Patch[1].Enabled = false),
        ("05.CK-10", |c| c.Kernel.Patch.clear()),
        ("05.KP-05", |c| c.Kernel.Patch[5].Enabled = true),
        ("05.CK-23", |c| c.Kernel.Patch[9].Mask = [0xff].into()),
        ("05.CK-23", |c| c.Kernel.Patch[9].MaxKernel = "newest".into()),
    ];
    for (rule, change) in breaks {
        let mut bad = good.clone();
        change(&mut bad);
        assert_eq!(rules(&check(&bad, &amd)), [*rule]);
    }
    // Without the file nobody can tell what the patches are for.
    assert_eq!(rules(&check(&good, &CheckContext { amd_patches: None, ..amd.clone() })), ["05.KP-05"]);
    // A patch may replace the start of a function without searching.
    let mut at_function = good;
    at_function.Kernel.Patch[9].Find = Bytes::default();
    assert_eq!(rules(&check(&at_function, &amd)), ["05.CK-23"]);
    at_function.Kernel.Patch[9].Base = "_example".into();
    assert_eq!(check(&at_function, &amd), []);
}
