//! Our own checks of a finished config (05, 3.15, layer 2). OpenCore's `ocvalidate` runs
//! after them. Passing means "well formed", never "will start".

use std::collections::{BTreeMap, BTreeSet};

use hackbook_types::{
    BuildProfile, CpuVendor, MacRelease, Message, MessageKey, PciDevicePath, RelPath, RuleId, Severity,
};
use serde::Serialize;

use crate::draft::{argument_name, is_allowed_argument, APPLE_NVRAM, MAX_BOOT_ARGS};
use crate::plist::Value;
use crate::schema::{BlockStrategy, DmgLoading, OcConfig, PickerMode, SmbiosMode, VaultMode};
use crate::special::Special;
use crate::variants::APFS_DRIVER;
use crate::{amd, amd::AmdPatches, IdentityFields};

/// OpenCore's limit for a path below its own folder, with the ending zero.
const MAX_PATH: usize = 192;

/// What the checks have to know about the PC. A config alone can't tell if it fits.
#[derive(Clone, Debug)]
pub struct CheckContext<'a> {
    pub processor: CpuVendor,
    /// Real cores of one processor. Only looked at for AMD.
    pub cores: Option<u8>,
    /// A Pentium or Celeron that Apple's older power management does not fit.
    pub small: bool,
    /// The file that the patches of an AMD config came from. It knows what they are for.
    pub amd_patches: Option<&'a AmdPatches>,
    pub build: BuildProfile,
    /// A Lenovo laptop, or a laptop of an unknown maker.
    pub keep_nvram: bool,
    /// The PCI path of the device that shows the picture, if known.
    pub display: Option<String>,
    /// Less protection is right only for these.
    pub special: Special,
    pub release: MacRelease,
}

/// A check that failed. It names the setting, never its value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub rule: RuleId,
    pub severity: Severity,
    pub key_path: String,
}

impl Problem {
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Blocker
    }

    pub fn message(&self) -> Message {
        Message::new(self.severity, MessageKey::from_static("config.checkFailed"))
            .with("rule", &self.rule)
            .with("setting", &self.key_path)
    }
}

/// Runs every check. An empty list is what we want. A [`Problem::is_error`] stops the build.
pub fn check(config: &OcConfig, context: &CheckContext) -> Vec<Problem> {
    let mut found = Findings(Vec::new());
    booter(config, &mut found);
    kernel(config, context, &mut found);
    start(config, context, &mut found);
    devices(config, context, &mut found);
    identity(config, &mut found);
    paths(config, &mut found);
    found.0
}

struct Findings(Vec<Problem>);

impl Findings {
    fn expect(&mut self, ok: bool, rule: &'static str, key_path: impl Into<String>) {
        if !ok {
            let (rule, key_path) = (RuleId::from_static(rule), key_path.into());
            self.0.push(Problem { rule, severity: Severity::Blocker, key_path });
        }
    }
}

fn has_driver(config: &OcConfig, name: &str) -> bool {
    config.UEFI.Drivers.iter().any(|driver| driver.Enabled && driver.Path == name)
}

fn booter(config: &OcConfig, found: &mut Findings) {
    let quirks = &config.Booter.Quirks;
    let runtime = has_driver(config, "OpenRuntime.efi");
    let path = |name: &str| format!("Booter/Quirks/{name}");
    found.expect(quirks.EnableWriteUnprotector != quirks.RebuildAppleMemoryMap, "05.CK-01", path("RebuildAppleMemoryMap"));
    found.expect(runtime || !(quirks.ProvideCustomSlide || quirks.EnableWriteUnprotector), "05.CK-02", "UEFI/Drivers");
    // The same driver carries the start entries and these two settings.
    let needs = quirks.DisableVariableWrite || config.UEFI.Quirks.RequestBootVarRouting;
    found.expect(runtime || !needs, "05.CK-02", "UEFI/Quirks/RequestBootVarRouting");
    found.expect(quirks.ProvideCustomSlide || !quirks.EnableSafeModeSlide, "05.CK-03", path("EnableSafeModeSlide"));
    let mmio = config.Booter.MmioWhitelist.iter().any(|entry| entry.Enabled);
    found.expect(quirks.DevirtualiseMmio || !mmio, "05.CK-04", "Booter/MmioWhitelist");
    let known = matches!(quirks.ResizeAppleGpuBars, -1 | 0);
    found.expect(known, "05.BQ-12", path("ResizeAppleGpuBars"));
}

fn kernel(config: &OcConfig, context: &CheckContext, found: &mut Findings) {
    let kernel = &config.Kernel;
    let custom = config.PlatformInfo.UpdateSMBIOSMode == SmbiosMode::Custom;
    found.expect(kernel.Quirks.CustomSMBIOSGuid == custom, "05.CK-05", "Kernel/Quirks/CustomSMBIOSGuid");
    found.expect(!kernel.Quirks.AppleXcpmForceBoost, "05.KQ-04", "Kernel/Quirks/AppleXcpmForceBoost");
    found.expect(!kernel.Quirks.XhciPortLimit, "05.KQ-13", "Kernel/Quirks/XhciPortLimit");

    let emulate = &kernel.Emulate;
    let lengths = (emulate.Cpuid1Data.len(), emulate.Cpuid1Mask.len());
    found.expect(matches!(lengths, (0, 0) | (16, 16)), "05.3.7", "Kernel/Emulate/Cpuid1Data");

    match context.processor {
        CpuVendor::Amd => {
            found.expect(kernel.Quirks.ProvideCurrentCpuInfo, "05.CK-10", "Kernel/Quirks/ProvideCurrentCpuInfo");
            found.expect(emulate.DummyPowerManagement, "05.CK-10", "Kernel/Emulate/DummyPowerManagement");
            let four = context.cores.is_some_and(|cores| amd::core_count_patches(&kernel.Patch, cores) == 4);
            found.expect(four, "05.CK-10", "Kernel/Patch");
            let clash = context.amd_patches.is_none_or(|file| file.memory_patches_clash(&kernel.Patch));
            found.expect(!clash, "05.KP-05", "Kernel/Patch");
        }
        _ => {
            found.expect(!amd::has_amd_patches(&kernel.Patch), "05.CK-11", "Kernel/Patch");
            // On Intel, only a small processor needs it (05, CE-10).
            let right = emulate.DummyPowerManagement == context.small;
            found.expect(right, "05.CK-11", "Kernel/Emulate/DummyPowerManagement");
        }
    }

    for (at, block) in kernel.Block.iter().enumerate().filter(|(_, block)| block.Enabled) {
        let path = format!("Kernel/Block/{at}");
        // Without a replacement, macOS would miss a part of itself (05, CK-12).
        let bundle = format!("{}.kext", block.Identifier.rsplit('.').next().unwrap_or_default());
        let replaced = kernel.Add.iter().any(|kext| kext.Enabled && file_name(&kext.BundlePath) == bundle);
        found.expect(block.Strategy == BlockStrategy::Disable || replaced, "05.CK-12", path.as_str());
        let range = amd::kernel_range(&block.MinKernel, &block.MaxKernel);
        found.expect(range.is_some() && !block.Identifier.is_empty(), "05.CK-23", path);
    }
    for (at, patch) in kernel.Patch.iter().enumerate() {
        let lengths = [&patch.Find, &patch.Mask, &patch.Replace, &patch.ReplaceMask].map(|bytes| bytes.len());
        // A patch may start at the name of a function instead of searching for bytes.
        let ok = patch_lengths(lengths, !patch.Base.is_empty())
            && amd::kernel_range(&patch.MinKernel, &patch.MaxKernel).is_some()
            && !patch.Identifier.is_empty();
        found.expect(ok, "05.CK-23", format!("Kernel/Patch/{at}"));
    }
    for (at, patch) in config.ACPI.Patch.iter().enumerate() {
        let lengths = [&patch.Find, &patch.Mask, &patch.Replace, &patch.ReplaceMask].map(|bytes| bytes.len());
        found.expect(patch_lengths(lengths, !patch.Base.is_empty()), "05.CK-23", format!("ACPI/Patch/{at}"));
    }
    for (at, kext) in kernel.Add.iter().enumerate() {
        let range = amd::kernel_range(&kext.MinKernel, &kext.MaxKernel);
        found.expect(range.is_some(), "05.CK-23", format!("Kernel/Add/{at}"));
        // A plug-in needs the kext around it. The order differs: some parents need their
        // plug-ins first, so only the kext crate can check that.
        let parent = kext.BundlePath.split("/Contents/PlugIns/").next().unwrap_or_default();
        let known = kernel.Add.iter().any(|other| other.BundlePath == parent);
        found.expect(known, "05.kextParent", format!("Kernel/Add/{at}"));
        found.expect(after_lilu(config, at), "05.kextOrder", format!("Kernel/Add/{at}"));
    }
}

fn patch_lengths([find, mask, replace, replace_mask]: [usize; 4], at_function: bool) -> bool {
    let find_ok = find == replace || (at_function && find == 0);
    replace > 0 && find_ok && (mask == 0 || mask == find) && (replace_mask == 0 || replace_mask == replace)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Kexts that need Lilu must come after it. The kext crate sorts the list; this only
/// catches the mistake that breaks every start.
fn after_lilu(config: &OcConfig, at: usize) -> bool {
    const NEED_LILU: [&str; 8] = [
        "WhateverGreen.kext", "AppleALC.kext", "VirtualSMC.kext", "RestrictEvents.kext", "NVMeFix.kext",
        "BlueToolFixup.kext", "AirportBrcmFixup.kext", "BrightnessKeys.kext",
    ];
    let kexts = &config.Kernel.Add;
    let needs = kexts.get(at).is_some_and(|kext| NEED_LILU.contains(&file_name(&kext.BundlePath)));
    !needs || kexts.iter().take(at).any(|kext| file_name(&kext.BundlePath) == "Lilu.kext")
}

fn start(config: &OcConfig, context: &CheckContext, found: &mut Findings) {
    let (misc, uefi) = (&config.Misc, &config.UEFI);
    let external = misc.Boot.PickerMode == PickerMode::External;
    found.expect(has_driver(config, "OpenCanopy.efi") == external, "05.CK-06", "Misc/Boot/PickerMode");
    found.expect(!uefi.Input.KeySupport || !has_driver(config, "OpenUsbKbDxe.efi"), "05.CK-07", "UEFI/Input/KeySupport");
    let security = &misc.Security;
    found.expect(security.ScanPolicy == 0, "05.CK-08", "Misc/Security/ScanPolicy");
    found.expect(security.Vault == VaultMode::Optional, "05.CK-08", "Misc/Security/Vault");
    found.expect(security.DmgLoading == DmgLoading::Signed, "05.CK-08", "Misc/Security/DmgLoading");
    let drive = uefi.APFS.EnableJumpstart || has_driver(config, APFS_DRIVER);
    found.expect(drive, "05.CK-09", "UEFI/APFS/EnableJumpstart");
    // -1 would accept every old driver with known holes.
    found.expect(uefi.APFS.MinDate >= 0 && uefi.APFS.MinVersion >= 0, "05.3.11.2", "UEFI/APFS/MinVersion");

    let hfs = ["HfsPlus.efi", "HfsPlusLegacy.efi", "OpenHfsPlus.efi"].iter().filter(|name| has_driver(config, name));
    found.expect(hfs.count() == 1 && uefi.ConnectDrivers, "05.3.11.1", "UEFI/Drivers");
    let names: BTreeSet<_> = uefi.Drivers.iter().map(|driver| driver.Path.to_ascii_lowercase()).collect();
    found.expect(names.len() == uefi.Drivers.len(), "05.3.11.1", "UEFI/Drivers");
    let early = uefi.Drivers.iter().any(|driver| driver.LoadEarly);
    found.expect(!early, "05.3.11.1", "UEFI/Drivers");
    let reset = has_driver(config, "ResetNvramEntry.efi");
    found.expect(!(reset && context.keep_nvram), "05.CK-22", "UEFI/Drivers");

    let install = context.build == BuildProfile::Install;
    let debug = &misc.Debug;
    found.expect(debug.Target & 0x80 == 0, "05.CK-21", "Misc/Debug/Target");
    found.expect(install || debug.Target & 0x40 == 0, "05.CK-21", "Misc/Debug/Target");
    found.expect(install || !debug.ApplePanic, "05.CK-21", "Misc/Debug/ApplePanic");
    found.expect(!(debug.ApplePanic && config.Kernel.Quirks.PanicNoKextDump), "05.CK-25", "Kernel/Quirks/PanicNoKextDump");

    let apple = |name: &str| config.NVRAM.Add.get(APPLE_NVRAM).and_then(|names| names.get(name));
    let forced = |name: &str| {
        config.NVRAM.Delete.get(APPLE_NVRAM).is_some_and(|names| names.iter().any(|known| known == name))
    };
    let path = |name: &str| format!("NVRAM/Add/{APPLE_NVRAM}/{name}");
    let protection = matches!(apple("csr-active-config"), Some(Value::Data(bytes)) if **bytes == context.special.protection(context.release));
    found.expect(protection && forced("csr-active-config"), "05.CK-13", path("csr-active-config"));

    let args = match apple("boot-args") {
        Some(Value::Text(args)) => args.as_str(),
        _ => "\u{0}",
    };
    let list: Vec<&str> = args.split(' ').filter(|_| !args.is_empty()).collect();
    let names: BTreeSet<_> = list.iter().map(|argument| argument_name(argument)).collect();
    let plain = args.len() <= MAX_BOOT_ARGS
        && names.len() == list.len()
        && list.iter().all(|argument| !argument.is_empty() && argument.bytes().all(|b| b.is_ascii_graphic()));
    found.expect(plain && forced("boot-args"), "05.CK-16", path("boot-args"));
    found.expect(list.iter().all(|argument| is_allowed_argument(argument, context.special)), "05.CK-15", path("boot-args"));
    let layouts = config.DeviceProperties.Add.values().filter(|p| p.contains_key("layout-id")).count();
    found.expect(layouts + usize::from(names.contains("alcid")) <= 1, "05.CK-14", path("boot-args"));
}

fn devices(config: &OcConfig, context: &CheckContext, found: &mut Findings) {
    let is_off = |properties: &BTreeMap<String, Value>| {
        !matches!(properties.get("disable-gpu"), None | Some(Value::Bool(false)))
    };
    for (device, properties) in &config.DeviceProperties.Add {
        let path = |name: &str| format!("DeviceProperties/Add/{device}/{name}");
        // The text must be exactly the one that OpenCore's own tools write.
        let parsed = device.parse::<PciDevicePath>().map(|parsed| parsed.to_string());
        found.expect(parsed.as_ref() == Ok(device), "05.CK-17", format!("DeviceProperties/Add/{device}"));
        let ids = properties.iter().filter(|(name, _)| name.ends_with("-platform-id") || *name == "device-id");
        for (name, value) in ids {
            let four = matches!(value, Value::Data(bytes) if bytes.len() == 4);
            found.expect(four, "05.CK-18", path(name));
            let off = is_off(properties) && name.ends_with("-platform-id");
            found.expect(!off, "05.CK-20", path(name));
        }
    }
    let display_off = context.display.as_ref().and_then(|path| config.DeviceProperties.Add.get(path)).is_some_and(is_off);
    found.expect(!display_off, "05.CK-24", "DeviceProperties/Add");
}

fn identity(config: &OcConfig, found: &mut Findings) {
    let generic = &config.PlatformInfo.Generic;
    let rom: Option<[u8; 6]> = generic.ROM.expose().0.as_slice().try_into().ok();
    let bad = bad_identity(
        &generic.SystemProductName,
        generic.SystemSerialNumber.expose(),
        generic.MLB.expose(),
        generic.SystemUUID.expose(),
        rom.unwrap_or_default(),
    );
    if let Some(field) = bad {
        found.expect(false, "05.CK-19", format!("PlatformInfo/Generic/{field}"));
    }
    found.expect(config.PlatformInfo.Automatic, "05.CK-19", "PlatformInfo/Automatic");
}

pub(crate) fn bad_identity_fields(identity: &IdentityFields) -> Option<&'static str> {
    bad_identity(
        identity.model.as_str(),
        identity.serial.expose(),
        identity.board_serial.expose(),
        identity.uuid.expose(),
        *identity.rom.expose(),
    )
}

/// The first field with a missing, malformed or published value. The crate `smbios` checks
/// the values themselves; this only keeps placeholders out of a file.
fn bad_identity(model: &str, serial: &str, board: &str, uuid: &str, rom: [u8; 6]) -> Option<&'static str> {
    let plain = |text: &str| text.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    // Values from OpenCore's sample and from OpCore Simplify. Many PCs already use them.
    let serial_ok = matches!(serial.len(), 11 | 12)
        && plain(serial)
        && !["W00000000001", "A00000000009"].contains(&serial)
        && serial.bytes().any(|b| Some(b) != serial.bytes().next());
    let board_ok = matches!(board.len(), 13 | 17)
        && plain(board)
        && !["M0000000000000001", "A000000000000000Z"].contains(&board)
        && board.bytes().any(|b| Some(b) != board.bytes().next());
    let hyphen = |at: usize| matches!(at, 8 | 13 | 18 | 23);
    let uuid_ok = uuid.len() == 36
        && uuid.bytes().enumerate().all(|(at, b)| if hyphen(at) { b == b'-' } else { b.is_ascii_digit() || (b'A'..=b'F').contains(&b) })
        && uuid.bytes().any(|b| !matches!(b, b'0' | b'-'));
    let rom_ok = rom != [0x11, 0x22, 0x33, 0x44, 0x55, 0x66] && rom != [0; 6] && rom != [0xff; 6];
    if model.parse::<hackbook_types::MacModelId>().is_err() {
        Some("SystemProductName")
    } else if !serial_ok {
        Some("SystemSerialNumber")
    } else if !board_ok {
        Some("MLB")
    } else if !uuid_ok {
        Some("SystemUUID")
    } else if !rom_ok {
        Some("ROM")
    } else {
        None
    }
}

fn paths(config: &OcConfig, found: &mut Findings) {
    let files = file_texts(config);
    let mut seen = BTreeSet::new();
    for (key_path, path) in files {
        let ok = path.len() < MAX_PATH && path.parse::<RelPath>().is_ok();
        found.expect(ok, "05.3.15", key_path.as_str());
        // Two entries for one file would load it twice.
        let twice = seen.insert(path.to_ascii_lowercase());
        found.expect(twice, "05.3.15", key_path);
    }
}

fn file_texts(config: &OcConfig) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for (at, table) in config.ACPI.Add.iter().enumerate() {
        files.push((format!("ACPI/Add/{at}"), format!("ACPI/{}", table.Path)));
    }
    for (at, kext) in config.Kernel.Add.iter().enumerate() {
        let inside = |file: &str| (format!("Kernel/Add/{at}"), format!("Kexts/{}/{file}", kext.BundlePath));
        files.push(inside(&kext.PlistPath));
        if !kext.ExecutablePath.is_empty() {
            files.push(inside(&kext.ExecutablePath));
        }
    }
    for (at, driver) in config.UEFI.Drivers.iter().enumerate() {
        files.push((format!("UEFI/Drivers/{at}"), format!("Drivers/{}", driver.Path)));
    }
    for (at, tool) in config.Misc.Tools.iter().enumerate() {
        files.push((format!("Misc/Tools/{at}"), format!("Tools/{}", tool.Path)));
    }
    files
}

/// Every file that the config names, below `EFI/OC`. Each must exist in the finished build
/// with exactly this spelling (05, 3.15, layer 4). The checks have already refused bad paths.
pub fn referenced_files(config: &OcConfig) -> Vec<RelPath> {
    file_texts(config).into_iter().filter_map(|(_, path)| path.parse().ok()).collect()
}
