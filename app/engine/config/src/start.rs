//! `Misc`, `UEFI`, `NVRAM` and `PlatformInfo` (05, 3.10 to 3.13).

use hackbook_types::{needs_processor_name, BuildProfile, CpuGeneration, Evidence, MacRelease, Message, Private};

use crate::draft::{why, Draft, APPLE_NVRAM, OPENCORE_NVRAM, RESTRICT_EVENTS_NVRAM};
use crate::pc::Pc;
use crate::plist::Value;
use crate::schema::{Driver, MenuTool, PickerMode, SecureBootModel};
use crate::tables::{Maker, Tables};
use crate::{has_bundle, plain_text, ConfigError, ConfigInput, HfsDriver, StartLogs, StartMenu, LOG_TO_FILE, LOG_TO_SCREEN, LINUX, MENU_LOOK, MENU_THEME, SHELL};

/// The longest processor name that RestrictEvents accepts: 48 bytes with the ending zero.
const MAX_CPU_NAME: usize = 47;

pub(crate) fn misc(draft: &mut Draft, input: &ConfigInput) {
    let install = input.build == BuildProfile::Install;
    let release = input.plan.target.release;
    let misc = &mut draft.config.Misc;

    misc.Boot.PickerMode = match input.settings.menu {
        StartMenu::Text => PickerMode::Builtin,
        StartMenu::Pictures => PickerMode::External,
    };
    if input.settings.menu == StartMenu::Pictures {
        misc.Boot.PickerVariant = MENU_THEME.into();
        misc.Boot.PickerAttributes = MENU_LOOK;
    }
    // macOS restarts several times while it installs. Without a limit nothing else can start
    // while the user is away (00, C08).
    misc.Boot.Timeout = if install { 0 } else { 20 };
    // The recovery system counts as hidden. A beginner would think that the stick is broken.
    misc.Boot.HideAuxiliary = !install;
    let logs = install && input.settings.logs == StartLogs::On;
    misc.Debug.AppleDebug = logs;
    misc.Debug.ApplePanic = logs;
    // Without the list of drivers, OpenCore does not know the crash of macOS 10.15 and newer as one, and saves nothing.
    draft.config.Kernel.Quirks.PanicNoKextDump = !logs;
    let misc = &mut draft.config.Misc;
    // Log files only on the stick: some firmware damages a file system while writing.
    misc.Debug.Target = if logs { LOG_TO_FILE } else { LOG_TO_SCREEN };
    // From macOS 14.4 on, updates need "Disabled". Before macOS 11, "Default" can block the start.
    // Drivers that are not from Apple never start with it.
    let old = matches!(release, MacRelease::BigSur | MacRelease::Monterey | MacRelease::Ventura);
    let secure = old && !draft.special.refuses_secure_start();
    misc.Security.SecureBootModel = if secure { SecureBootModel::Default } else { SecureBootModel::Disabled };

    draft.note("Misc/Boot/PickerMode", why("00.B08", "config.startMenu", Evidence::Verified));
    for key in ["PickerVariant", "PickerAttributes"] {
        draft.note(&format!("Misc/Boot/{key}"), why("00.B08", "config.startMenu", Evidence::Verified));
    }
    draft.note("Misc/Boot/Timeout", why("00.C08", "config.startMenuWaits", Evidence::Uncertain));
    draft.note("Misc/Boot/HideAuxiliary", why("05.3.10", "config.showInstaller", Evidence::Verified));
    for key in ["AppleDebug", "ApplePanic", "Target"] {
        draft.note(&format!("Misc/Debug/{key}"), why("05.3.10", "config.startLogs", Evidence::Verified));
    }
    draft.note("Kernel/Quirks/PanicNoKextDump", why("05.KQ-11", "config.startLogs", Evidence::Verified));
    let reason = why("05.3.10.1", "config.appleSecureBoot", Evidence::Verified);
    draft.note("Misc/Security/SecureBootModel", reason);
    linux(draft, input);
}

/// Puts Linux into the start menu. OpenCore finds Windows by itself, but no Linux.
fn linux(draft: &mut Draft, input: &ConfigInput) {
    // What is on the drive for macOS will be gone.
    let others = || input.profile.drives.iter().filter(|drive| drive.key != input.plan.install_drive && !drive.external.is_yes());
    if !others().any(|drive| drive.holds_linux.is_yes()) || others().all(|drive| drive.has_start_area.is_no()) {
        return;
    }
    draft.config.Misc.Tools.push(MenuTool {
        Name: "Linux".into(),
        Path: SHELL.into(),
        Arguments: format!("-nostartup -noversion -nomap -delay 0 \\EFI\\OC\\Tools\\{}", LINUX.0),
        Flavour: "Linux:HardDrive".into(),
        Auxiliary: false,
        // The shell finds its file only if it knows where it is itself.
        RealPath: true,
        ..MenuTool::default()
    });
    draft.note("Misc/Tools", why("05.3.10.2", "config.linuxInMenu", Evidence::Verified));
}

pub(crate) fn uefi(draft: &mut Draft, input: &ConfigInput, pc: &Pc, tables: &Tables) {
    let mut driver = |path: &str, arguments: &str, why| {
        let entry = Driver { Path: path.to_owned(), Arguments: arguments.to_owned(), ..Driver::default() };
        draft.config.UEFI.Drivers.push(entry);
        draft.note("UEFI/Drivers", why);
    };
    driver("OpenRuntime.efi", "", why("05.3.11.1", "config.driverRuntime", Evidence::Verified));
    let hfs = match input.settings.hfs_driver {
        HfsDriver::OpenHfsPlus => "OpenHfsPlus.efi",
        // The usual driver runs the random number command without a look at the processor. One that has none stops there,
        // before the start menu. The driver for old processors does the same work and runs on all of them.
        HfsDriver::Apple if !pc.generation.has_random_numbers() => "HfsPlusLegacy.efi",
        HfsDriver::Apple => "HfsPlus.efi",
    };
    driver(hfs, "", why("05.3.11.1", "config.driverInstaller", Evidence::Verified));
    if input.settings.menu == StartMenu::Pictures {
        driver("OpenCanopy.efi", "", why("05.3.11.1", "config.startMenu", Evidence::Verified));
    }
    if !pc.must_keep_nvram() {
        // Keeps the entries of other systems, such as Windows.
        let why = why("05.3.11.1", "config.clearSettingsEntry", Evidence::Verified);
        driver("ResetNvramEntry.efi", "--preserve-boot", why);
    }

    let uefi = &mut draft.config.UEFI;
    // Older systems have older drive drivers. Newer ones load with 0 (05, 3.11.2).
    (uefi.APFS.MinDate, uefi.APFS.MinVersion) = match input.plan.target.release {
        MacRelease::HighSierra => (20_180_621, 748_077_008_000_000),
        MacRelease::Mojave => (20_190_820, 945_275_007_000_000),
        MacRelease::Catalina => (20_200_306, 1_412_101_001_000_000),
        _ => (0, 0),
    };
    let quirks = &mut uefi.Quirks;
    let newest = is_hybrid(pc.generation);
    // Off costs only a little speed, so an unknown maker counts as Lenovo.
    quirks.EnableVectorAcceleration = !matches!(pc.maker, Maker::Lenovo | Maker::Unknown) && !newest;
    quirks.IgnoreInvalidFlexRatio = pc.is_intel_up_to(CpuGeneration::Broadwell);
    quirks.ReleaseUsbOwnership = pc.is_laptop();
    quirks.UnblockFsConnect = pc.maker == Maker::Hp;
    let mut chips = pc.profile.pci.iter().filter_map(|f| Some((f.id, f.subsystem?)));
    quirks.ForceOcWriteFlash = chips.any(|(id, subsystem)| tables.is_flash_protected(id, subsystem));

    let apfs = why("05.3.11.2", "config.driveDriverAge", Evidence::Verified);
    draft.note("UEFI/APFS/MinDate", apfs.clone());
    draft.note("UEFI/APFS/MinVersion", apfs);
    let speed = match pc.maker {
        Maker::Lenovo => Evidence::Verified,
        Maker::Unknown => Evidence::Uncertain,
        _ if newest => Evidence::ReferenceOnly,
        _ => Evidence::Verified,
    };
    for (name, reason, evidence) in [
        ("EnableVectorAcceleration", "config.fasterChecks", speed),
        ("IgnoreInvalidFlexRatio", "config.oldProcessorSetting", Evidence::Verified),
        ("ReleaseUsbOwnership", "config.releaseUsb", Evidence::Verified),
        ("UnblockFsConnect", "config.hpFirmware", Evidence::Verified),
        ("ForceOcWriteFlash", "config.thinkpadFirmware", Evidence::Verified),
    ] {
        draft.note(&format!("UEFI/Quirks/{name}"), why("05.3.11.3", reason, evidence));
    }
}

/// Alder Lake and newer, with two kinds of core.
const fn is_hybrid(generation: CpuGeneration) -> bool {
    use CpuGeneration as G;
    matches!(
        generation,
        G::AlderLake | G::RaptorLake | G::MeteorLake | G::LunarLake | G::ArrowLake | G::PantherLake
    )
}

pub(crate) fn nvram(draft: &mut Draft, input: &ConfigInput, pc: &Pc) -> Result<(), ConfigError> {
    let text = |text: &str| Value::Text(text.to_owned());
    let data = |bytes: &[u8]| Value::Data(bytes.into());
    let sample = || why("05.3.12.1", "config.usualValue", Evidence::Verified);

    // All protection of macOS stays on. Kexts loaded by OpenCore do not need less.
    crate::special::protection(draft, input)?;
    // Not listed under "Delete", so that the user's own choice stays.
    let language = why("05.3.12.1", "config.askLanguage", Evidence::Verified);
    draft.nvram(APPLE_NVRAM, "prev-lang:kbd", data(&[]), false, language)?;
    draft.nvram(APPLE_NVRAM, "run-efi-updater", text("No"), false, sample())?;
    draft.nvram(APPLE_NVRAM, "SystemAudioVolume", data(&[0x46]), false, sample())?;
    draft.nvram(APPLE_NVRAM, "ForceDisplayRotationInEFI", Value::Integer(0), true, sample())?;
    draft.nvram(RESTRICT_EVENTS_NVRAM, "rtc-blacklist", data(&[]), true, sample())?;
    draft.nvram(OPENCORE_NVRAM, "DefaultBackgroundColor", data(&[0; 4]), true, sample())?;
    if has_bundle(input.kexts, "BlueToolFixup") {
        let bluetooth = why("05.3.12.1", "config.bluetooth", Evidence::Verified);
        draft.nvram(APPLE_NVRAM, "bluetoothExternalDongleFailed", data(&[0]), true, bluetooth.clone())?;
        draft.nvram(APPLE_NVRAM, "bluetoothInternalControllerInfo", data(&[0; 14]), true, bluetooth)?;
    }

    if input.build == BuildProfile::Install {
        for argument in ["-v", "debug=0x100", "keepsyms=1"] {
            draft.argument(argument, why("05.BA-01", "config.showStartText", Evidence::Verified))?;
        }
        // It keeps a log of its own in macOS, because OpenCore's log ends before the driver begins.
        if has_bundle(input.kexts, "HackbookRadeon") {
            draft.argument("-radeondbg", why("05.BA-01", "config.showStartText", Evidence::ReferenceOnly))?;
        }
        draft.notice(Message::info("config.whiteText"));
    }

    let restrict_events = has_bundle(input.kexts, "RestrictEvents");
    let patches: Vec<_> = updates_need_help(input).then_some("sbvmm").into_iter().chain(crate::special::event_patches(input, pc)).collect();
    if restrict_events && !patches.is_empty() {
        // Our value replaces the default, so "auto" has to be in it (00, C02).
        let updates = why("05.3.12.4", "config.allowUpdates", Evidence::Verified);
        draft.nvram(RESTRICT_EVENTS_NVRAM, "revpatch", Value::Text(format!("auto,{}", patches.join(","))), true, updates)?;
    }
    if needs_processor_name(&pc.profile.cpu) {
        processor_name(draft, pc, restrict_events)?;
    }
    Ok(())
}

/// From macOS 14.4 on, Apple offers updates to unknown computers only with this patch.
fn updates_need_help(input: &ConfigInput) -> bool {
    let latest = input.plan.target.assumed_latest;
    (latest.major, latest.minor) >= (23, 4)
}

fn processor_name(draft: &mut Draft, pc: &Pc, restrict_events: bool) -> Result<(), ConfigError> {
    let cpu = &pc.profile.cpu;
    let name = if cpu.display_name.trim().is_empty() { &cpu.brand_raw } else { &cpu.display_name };
    let name = plain_text(&name.replace("(R)", "").replace("(TM)", "").replace("(tm)", ""), MAX_CPU_NAME);
    if !restrict_events || name.is_empty() {
        draft.notice(Message::info("config.processorNameWrong"));
        return Ok(());
    }
    let reason = || why("05.3.12.4", "config.processorName", Evidence::Verified);
    draft.nvram(RESTRICT_EVENTS_NVRAM, "revcpu", Value::Integer(1), true, reason())?;
    draft.nvram(RESTRICT_EVENTS_NVRAM, "revcpuname", Value::Text(name), true, reason())?;
    if let Some(cores) = pc.physical_cores() {
        draft.config.PlatformInfo.Generic.ProcessorType = if cores < 8 { 0x0601 } else { 0x0f01 };
        draft.note("PlatformInfo/Generic/ProcessorType", reason());
    }
    Ok(())
}

pub(crate) fn identity(draft: &mut Draft, input: &ConfigInput) {
    let identity = input.identity;
    let generic = &mut draft.config.PlatformInfo.Generic;
    generic.SystemProductName = identity.model.to_string();
    generic.SystemSerialNumber = identity.serial.clone();
    generic.MLB = identity.board_serial.clone();
    generic.SystemUUID = identity.uuid.clone();
    generic.ROM = Private::new((*identity.rom.expose()).into());
    let model = why("03", "config.macModel", input.mac.evidence);
    draft.note("PlatformInfo/Generic/SystemProductName", model.clone());
    for key in ["SystemSerialNumber", "MLB", "SystemUUID", "ROM"] {
        draft.note(&format!("PlatformInfo/Generic/{key}"), model.clone());
    }
}
