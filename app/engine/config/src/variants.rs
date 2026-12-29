//! Safe alternatives for when the first try does not start (05, 3.14). Each changes one
//! thing, starting from the normal config.

use std::fmt;
use std::str::FromStr;

use hackbook_kexts::{synaptics_over_smbus, OverSmbus};
use hackbook_types::{
    Bytes, CpuGeneration, CpuVendor, Evidence, Gpu, GpuFamily, GpuRole, GpuVendor, GraphicsDriver, KextId, MacRelease, Message, MessageKey,
    Need, ParseError, RuleId,
};
use serde::{Deserialize, Serialize};

use crate::draft::{argument_name, u32_bytes, why, Draft};
use crate::kernel::THREADS;
use crate::pc::Pc;
use crate::plist::Value;
use crate::schema::{AcpiDelete, Driver};
use crate::tables::{Shape, Tables};
use crate::{devices, graphics, has_bundle, ConfigError, ConfigInput};

/// The driver for macOS 26 drives that V-08 loads instead of Apple's own.
pub const APFS_DRIVER: &str = "apfs_aligned.efi";

/// VoodooI2C asks the touchpad again and again (rule 04.REQ-4).
const TOUCHPAD_ASKED: &str = "-vi2c-force-polling";

/// Drivers that nobody gets without asking: extras and experiments. The kext plan says which fit this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Extra {
    SimpleHda,
    ForbiddenItlwm,
    SimpleBcm,
    AirPortRtw89,
    Feixiao,
    OldAtheros,
    AsusKeys,
    LenovoKeys,
    CardReader,
    ProcessorCores,
    AmdUsb,
    AlpsGestures,
    DellFans,
    RoomLight,
    OldCardReader,
    Fingerprint,
    SynapticsTouchpad,
}

/// The driver, what the person sees without it, and what the change says.
const EXTRAS: [(Extra, &str, &str, &str); 17] = [
    (Extra::SimpleHda, "SimpleHDA", "config.symptom.noSound", "config.change.driverSimpleHda"),
    (Extra::ForbiddenItlwm, "ForbiddenItlwm", "config.symptom.noWifi", "config.change.driverForbiddenItlwm"),
    (Extra::SimpleBcm, "SimpleBCM", "config.symptom.noWifi", "config.change.driverSimpleBcm"),
    (Extra::AirPortRtw89, "AirPort_RTW89", "config.symptom.noWifi", "config.change.driverAirPortRtw89"),
    (Extra::Feixiao, "Feixiao", "config.symptom.noWifi", "config.change.driverFeixiao"),
    (Extra::OldAtheros, "IO80211ElCap", "config.symptom.noWifi", "config.change.driverOldAtheros"),
    (Extra::AsusKeys, "AsusSMC", "config.symptom.keysDoNothing", "config.change.driverAsusKeys"),
    (Extra::LenovoKeys, "YogaSMC", "config.symptom.keysDoNothing", "config.change.driverLenovoKeys"),
    (Extra::CardReader, "RealtekCardReader", "config.symptom.noCardReader", "config.change.driverCardReader"),
    (Extra::ProcessorCores, "CpuTopologyRebuild", "config.symptom.slowProcessor", "config.change.driverProcessorCores"),
    (Extra::AmdUsb, "GenericUSBXHCI", "config.symptom.usbDead", "config.change.driverAmdUsb"),
    (Extra::AlpsGestures, "AlpsHID", "config.symptom.touchpadGestures", "config.change.driverAlpsGestures"),
    (Extra::DellFans, "SMCDellSensors", "config.symptom.noSensors", "config.change.driverDellFans"),
    (Extra::RoomLight, "SMCLightSensor", "config.symptom.noSensors", "config.change.driverRoomLight"),
    (Extra::OldCardReader, "Sinetek-rtsx", "config.symptom.noCardReader", "config.change.driverOldCardReader"),
    (Extra::Fingerprint, "NativeTouchID", "config.symptom.noFingerprint", "config.change.driverFingerprint"),
    (Extra::SynapticsTouchpad, "VoodooRMI", "config.symptom.touchpadGestures", "config.change.driverSynaptics"),
];

impl Extra {
    pub fn all() -> impl Iterator<Item = Extra> {
        EXTRAS.into_iter().map(|row| row.0)
    }

    fn row(self) -> (Extra, &'static str, &'static str, &'static str) {
        // Every member has its row, in the same order. A test checks it.
        EXTRAS[self as usize]
    }

    /// The kext that leads the group.
    pub fn kext(self) -> KextId {
        KextId::from_static(self.row().1)
    }
}

/// One alternative.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VariantId {
    /// V-01: the other set of three memory settings (00, R02).
    OtherMemorySettings,
    /// V-02: flips `SetupVirtualMap`.
    FlipVirtualMap,
    /// V-03: only if the BIOS has no setting "Above 4G Decoding". Never both.
    PciAddresses,
    /// V-04: the next platform id for Intel's built-in graphics.
    NextPlatformId,
    /// V-05: no white text while macOS starts.
    NoStartText,
    /// V-06: another sound layout from the kext plan.
    SoundLayout(u16),
    /// V-07: one of two sets of settings for the second screen.
    SecondScreenA,
    SecondScreenB,
    /// V-08: another driver for macOS 26 drives.
    DriveDriver,
    /// V-09: faster graphics memory on AMD processors. May break sound over the screen cable.
    FastGraphicsMemory,
    /// V-10: `DevirtualiseMmio` off, for boards that would need a list that nobody can know in advance.
    FewerMemoryChanges,
    /// V-12: USB devices don't wake the PC. The tables do it, so nothing changes here.
    StayAsleep,
    /// V-13: macOS finds the USB sockets itself. The tables do it, too.
    FreshUsb,
    /// V-14: every DisplayPort entry of Intel's built-in graphics becomes HDMI, as WhateverGreen does by default.
    HdmiSockets,
    /// V-15: another form of the picture memory, for Skylake graphics that pose as Kaby Lake.
    GraphicsTiles,
    /// V-16: `ProvideCurrentCpuInfo` off, only for Arrow Lake.
    NoProcessorInfo,
    /// V-17: hides the table of the BIOS about VT-d, only for Arrow Lake.
    NoIsolationTable,
    /// V-18: the driver of 1.4.0 for a touchpad that gets VoodooRMI by itself. The kext plan leaves it out, so nothing
    /// changes here.
    PlainTouchpad,
    /// V-19: a touchpad beside a second touch device uses its interrupt after all.
    TouchpadInterrupts,
    /// V-20: the other one of the two repairs for the light of a laptop's panel.
    OtherBacklight,
    /// V-21: macOS without our driver for the Radeon RX 6000 cards that Apple left out.
    PlainRadeon,
    /// V-11: a driver that is only offered. The kext plan adds it, so nothing changes here.
    Driver(Extra),
}

/// All without a number. Only used to read a name.
const PLAIN: [VariantId; 20] = [
    VariantId::OtherMemorySettings,
    VariantId::FlipVirtualMap,
    VariantId::PciAddresses,
    VariantId::NextPlatformId,
    VariantId::NoStartText,
    VariantId::SecondScreenA,
    VariantId::SecondScreenB,
    VariantId::DriveDriver,
    VariantId::FastGraphicsMemory,
    VariantId::FewerMemoryChanges,
    VariantId::StayAsleep,
    VariantId::FreshUsb,
    VariantId::HdmiSockets,
    VariantId::GraphicsTiles,
    VariantId::NoProcessorInfo,
    VariantId::NoIsolationTable,
    VariantId::PlainTouchpad,
    VariantId::TouchpadInterrupts,
    VariantId::OtherBacklight,
    VariantId::PlainRadeon,
];

/// The name outside the engine, such as `noStartText` or `soundLayout:7`. Apps save it, so it
/// never changes.
impl fmt::Display for VariantId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            VariantId::OtherMemorySettings => "otherMemorySettings",
            VariantId::FlipVirtualMap => "flipVirtualMap",
            VariantId::PciAddresses => "pciAddresses",
            VariantId::NextPlatformId => "nextPlatformId",
            VariantId::NoStartText => "noStartText",
            VariantId::SoundLayout(layout) => return write!(f, "soundLayout:{layout}"),
            VariantId::Driver(extra) => return write!(f, "driver:{}", extra.kext()),
            VariantId::SecondScreenA => "secondScreenA",
            VariantId::SecondScreenB => "secondScreenB",
            VariantId::DriveDriver => "driveDriver",
            VariantId::FastGraphicsMemory => "fastGraphicsMemory",
            VariantId::FewerMemoryChanges => "fewerMemoryChanges",
            VariantId::StayAsleep => "stayAsleep",
            VariantId::FreshUsb => "freshUsb",
            VariantId::HdmiSockets => "hdmiSockets",
            VariantId::GraphicsTiles => "graphicsTiles",
            VariantId::NoProcessorInfo => "noProcessorInfo",
            VariantId::NoIsolationTable => "noIsolationTable",
            VariantId::PlainTouchpad => "plainTouchpad",
            VariantId::TouchpadInterrupts => "touchpadInterrupts",
            VariantId::OtherBacklight => "otherBacklight",
            VariantId::PlainRadeon => "plainRadeon",
        })
    }
}

impl FromStr for VariantId {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let layout = text.strip_prefix("soundLayout:").and_then(|layout| layout.parse().ok()).map(VariantId::SoundLayout);
        // Only the one way to write it, so `soundLayout:+7` is not a name.
        let driver = text.strip_prefix("driver:").and_then(|name| Extra::all().find(|extra| extra.row().1 == name)).map(VariantId::Driver);
        let found = layout.into_iter().chain(driver).chain(PLAIN).find(|id| id.to_string() == text);
        found.ok_or_else(|| ParseError::new("alternative", text))
    }
}

impl VariantId {
    /// What it changes, in the words of a person. What they see before is [`Variant::symptom`].
    pub fn change(self) -> Message {
        match self {
            VariantId::OtherMemorySettings => Message::info("config.change.otherMemorySettings"),
            VariantId::FlipVirtualMap => Message::info("config.change.flipVirtualMap"),
            VariantId::PciAddresses => Message::info("config.change.pciAddresses"),
            VariantId::NextPlatformId => Message::info("config.change.nextPlatformId"),
            VariantId::NoStartText => Message::info("config.change.noStartText"),
            VariantId::SoundLayout(layout) => Message::info("config.change.soundLayout").with("layout", layout),
            VariantId::Driver(extra) => Message::info(extra.row().3),
            VariantId::SecondScreenA => Message::info("config.change.secondScreenA"),
            VariantId::SecondScreenB => Message::info("config.change.secondScreenB"),
            VariantId::DriveDriver => Message::info("config.change.driveDriver"),
            VariantId::FastGraphicsMemory => Message::info("config.change.fastGraphicsMemory"),
            VariantId::FewerMemoryChanges => Message::info("config.change.fewerMemoryChanges"),
            VariantId::StayAsleep => Message::info("config.change.stayAsleep"),
            VariantId::FreshUsb => Message::info("config.change.freshUsb"),
            VariantId::HdmiSockets => Message::info("config.change.hdmiSockets"),
            VariantId::GraphicsTiles => Message::info("config.change.graphicsTiles"),
            VariantId::NoProcessorInfo => Message::info("config.change.noProcessorInfo"),
            VariantId::NoIsolationTable => Message::info("config.change.noIsolationTable"),
            VariantId::PlainTouchpad => Message::info("config.change.plainTouchpad"),
            VariantId::TouchpadInterrupts => Message::info("config.change.touchpadInterrupts"),
            VariantId::OtherBacklight => Message::info("config.change.otherBacklight"),
            VariantId::PlainRadeon => Message::info("config.change.plainRadeon"),
        }
    }
}

/// An alternative that fits this PC, for the question "What do you see?".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    pub id: VariantId,
    pub rule: RuleId,
    /// What the user sees when this may help.
    pub symptom: MessageKey,
    pub evidence: Evidence,
}

fn is_used(input: &ConfigInput, gpu: &Gpu) -> bool {
    input.plan.gpu.role(&gpu.key).is_some_and(|role| role != GpuRole::Disabled)
}

/// Every alternative for this PC, in the order to try them. Those in use are left out.
pub(crate) fn available(draft: &Draft, input: &ConfigInput, pc: &Pc, tables: &Tables) -> Vec<Variant> {
    use Evidence::{ReferenceOnly, Uncertain, Verified};
    use VariantId as V;
    let display = input.profile.gpu(&input.plan.gpu.display);
    let family = display.map(|gpu| gpu.family.or_unknown()).unwrap_or_default();
    let used_amd = input.profile.gpus.iter().any(|gpu| gpu.vendor() == GpuVendor::Amd && is_used(input, gpu));

    let mut list = Vec::new();
    let mut add = |id, rule, symptom, evidence| {
        if !input.variants.contains(&id) {
            let (rule, symptom) = (RuleId::from_static(rule), MessageKey::from_static(symptom));
            list.push(Variant { id, rule, symptom, evidence });
        }
    };
    if draft.notices.iter().any(|notice| notice.key.as_str() == "config.memoryExceptionsMissing") {
        add(V::FewerMemoryChanges, "05.V-10", "config.symptom.stopsAtOnce", Verified);
    }
    add(V::OtherMemorySettings, "05.V-01", "config.symptom.stopsAtOnce", Verified);
    add(V::FlipVirtualMap, "05.V-02", "config.symptom.stopsAtOnce", Verified);
    if pc.generation == CpuGeneration::ArrowLake {
        let quirks = &draft.config.Kernel.Quirks;
        if quirks.ProvideCurrentCpuInfo {
            add(V::NoProcessorInfo, "05.V-16", "config.symptom.stopsAtOnce", ReferenceOnly);
        }
        // Apple's driver for these network chips needs the table.
        if !quirks.ForceAquantiaEthernet {
            add(V::NoIsolationTable, "05.V-17", "config.symptom.stopsAtOnce", ReferenceOnly);
        }
    }
    add(V::PciAddresses, "05.V-03", "config.symptom.stopsAtPci", Verified);
    if draft.igpu.as_ref().is_some_and(|igpu| igpu.next.is_some()) {
        let sure = matches!(family, GpuFamily::CoffeeLake | GpuFamily::CometLake) && pc.shape == Shape::Desktop;
        add(V::NextPlatformId, "05.V-04", "config.symptom.blackIntel", if sure { Verified } else { ReferenceOnly });
    }
    if draft.igpu.is_some() && family == GpuFamily::Skylake && input.plan.target.release >= MacRelease::Ventura {
        add(V::GraphicsTiles, "05.V-15", "config.symptom.stripes", ReferenceOnly);
    }
    if draft.igpu.as_ref().is_some_and(|igpu| backlight(draft, &igpu.path).is_some()) {
        add(V::OtherBacklight, "05.V-20", "config.symptom.darkPanel", ReferenceOnly);
    }
    if graphics::display_port_places(draft, input, pc, tables).iter().any(|(_, measured)| !measured) {
        // Apple's driver for this sound is not in Tahoe any more, so there it can only be about the picture.
        let tahoe = input.plan.target.release >= MacRelease::Tahoe;
        let symptom = if tahoe { "config.symptom.pinkPicture" } else { "config.symptom.silentCable" };
        add(V::HdmiSockets, "05.V-14", symptom, ReferenceOnly);
    }
    if matches!(family, GpuFamily::Navi21 | GpuFamily::Navi23) && draft.args.iter().any(|arg| arg == "-v") {
        add(V::NoStartText, "05.V-05", "config.symptom.blackRadeon", ReferenceOnly);
    }
    if input.plan.needs.contains(&Need::GraphicsDriver(GraphicsDriver::HackbookRadeon)) {
        add(V::PlainRadeon, "05.V-21", "config.symptom.blackRadeon", ReferenceOnly);
    }
    for layout in input.kexts.audio.iter().flat_map(|audio| &audio.alternatives) {
        add(V::SoundLayout(*layout), "05.V-06", "config.symptom.noSound", Verified);
    }
    for extra in Extra::all().filter(|extra| input.kexts.offers.contains(&extra.kext())) {
        add(V::Driver(extra), "05.V-11", extra.row().2, ReferenceOnly);
    }
    // The bus driver is only there for such a touchpad. If the person asked for it, there is that choice to undo.
    if has_bundle(input.kexts, "VoodooSMBus-RMI") && !input.kexts.offers.contains(&Extra::SynapticsTouchpad.kext()) {
        add(V::PlainTouchpad, "05.V-18", "config.symptom.touchpadDead", Verified);
    }
    if input.acpi.hints.gpio_trackpad_shared && draft.args.iter().any(|arg| arg == TOUCHPAD_ASKED) {
        add(V::TouchpadInterrupts, "05.V-19", "config.symptom.touchpadRough", ReferenceOnly);
    }
    if pc.is_laptop() && family == GpuFamily::KabyLake {
        add(V::SecondScreenA, "05.V-07", "config.symptom.freezesWithScreen", ReferenceOnly);
        add(V::SecondScreenB, "05.V-07", "config.symptom.freezesWithScreen", ReferenceOnly);
    }
    if input.plan.target.release == MacRelease::Tahoe && input.settings.has_apfs_driver {
        add(V::DriveDriver, "05.V-08", "config.symptom.passwordRefused", Uncertain);
    }
    if pc.vendor == CpuVendor::Amd && used_amd {
        add(V::FastGraphicsMemory, "05.V-09", "config.symptom.slowRadeon", Verified);
    }
    if input.acpi.hints.can_hide_hub {
        add(V::FreshUsb, "05.V-13", "config.symptom.usbDead", ReferenceOnly);
    }
    if input.acpi.hints.can_stay_asleep {
        add(V::StayAsleep, "05.V-12", "config.symptom.wakesAlone", ReferenceOnly);
    }
    list
}

/// Applies the variants that the user keeps, and the new one. A variant that does not fit
/// this PC is an error: it must have come from another PC or macOS.
pub(crate) fn apply(draft: &mut Draft, input: &ConfigInput, pc: &Pc, tables: &Tables) -> Result<(), ConfigError> {
    let mut fitting = available(draft, &ConfigInput { variants: &[], ..*input }, pc, tables);
    // Its work is done already: the driver is not in the plan any more. So the touchpad itself decides.
    let gets_driver = |device| synaptics_over_smbus(input.profile, device).is_some_and(|fits| fits != OverSmbus::Perhaps);
    if !fitting.iter().any(|variant| variant.id == VariantId::PlainTouchpad) && input.profile.input.iter().any(gets_driver) {
        let (rule, symptom) = (RuleId::from_static("05.V-18"), MessageKey::from_static("config.symptom.touchpadDead"));
        fitting.push(Variant { id: VariantId::PlainTouchpad, rule, symptom, evidence: Evidence::Verified });
    }
    let mut done = Vec::new();
    for id in input.variants {
        let variant = fitting.iter().find(|variant| variant.id == *id);
        let variant = variant.filter(|_| !done.contains(&excludes(*id))).ok_or(ConfigError::VariantDoesNotFit { id: *id })?;
        done.push(excludes(*id));
        change(draft, input, pc, variant)?;
    }
    Ok(())
}

/// Variants with the same number change the same setting, so only one can be used.
fn excludes(id: VariantId) -> VariantId {
    match id {
        VariantId::SoundLayout(_) => VariantId::SoundLayout(0),
        VariantId::SecondScreenB => VariantId::SecondScreenA,
        other => other,
    }
}

fn change(draft: &mut Draft, input: &ConfigInput, pc: &Pc, variant: &Variant) -> Result<(), ConfigError> {
    let reason = || crate::draft::Why {
        rule: variant.rule.clone(),
        reason: MessageKey::from_static("config.triedAlternative"),
        evidence: variant.evidence,
    };
    let quirks = &mut draft.config.Booter.Quirks;
    match variant.id {
        VariantId::OtherMemorySettings => {
            let old = !quirks.EnableWriteUnprotector;
            quirks.EnableWriteUnprotector = old;
            quirks.RebuildAppleMemoryMap = !old;
            quirks.SyncRuntimePermissions = !old;
            for name in ["EnableWriteUnprotector", "RebuildAppleMemoryMap", "SyncRuntimePermissions"] {
                replace_note(draft, &["Booter", "Quirks", name], reason());
            }
        }
        VariantId::FlipVirtualMap => {
            quirks.SetupVirtualMap = !quirks.SetupVirtualMap;
            replace_note(draft, &["Booter", "Quirks", "SetupVirtualMap"], reason());
        }
        VariantId::FewerMemoryChanges => {
            quirks.DevirtualiseMmio = false;
            replace_note(draft, &["Booter", "Quirks", "DevirtualiseMmio"], reason());
            draft.notices.retain(|notice| notice.key.as_str() != "config.memoryExceptionsMissing");
        }
        VariantId::PciAddresses => {
            draft.argument(if pc.is_amd() { "npci=0x3000" } else { "npci=0x2000" }, reason())?;
        }
        VariantId::NextPlatformId => {
            if let Some((path, key, next)) = draft.igpu.as_ref().and_then(|i| Some((&i.path, &i.key, i.next.clone()?))) {
                let (path, key) = (path.clone(), key.clone());
                draft.config.DeviceProperties.Add.entry(path.clone()).or_default().insert(key.clone(), Value::Data(next));
                replace_note(draft, &["DeviceProperties", "Add", &path, &key], reason());
            }
        }
        VariantId::NoStartText => {
            let quiet = |argument: &str| ["-v", "debug", "keepsyms"].contains(&argument_name(argument));
            draft.args.retain(|argument| !quiet(argument));
            draft.notes.retain(|note| !note.value.as_deref().is_some_and(quiet));
            draft.notices.retain(|notice| notice.key.as_str() != "config.whiteText");
        }
        VariantId::SoundLayout(layout) => {
            for properties in draft.config.DeviceProperties.Add.values_mut() {
                properties.remove("layout-id");
            }
            draft.config.DeviceProperties.Add.retain(|_, properties| !properties.is_empty());
            draft.args.retain(|argument| argument_name(argument) != "alcid");
            draft.notes.retain(|note| note.rule.as_str() != "05.DP-10");
            devices::sound(draft, input, Some(layout))?;
        }
        VariantId::Driver(extra) => {
            if !input.kexts.has(&extra.kext()) {
                return Err(ConfigError::VariantDoesNotFit { id: variant.id });
            }
        }
        VariantId::PlainTouchpad => {
            if input.kexts.has(&Extra::SynapticsTouchpad.kext()) && has_bundle(input.kexts, "VoodooSMBus-RMI") {
                return Err(ConfigError::VariantDoesNotFit { id: variant.id });
            }
        }
        VariantId::TouchpadInterrupts => {
            draft.args.retain(|argument| argument != TOUCHPAD_ASKED);
            draft.notes.retain(|note| note.value.as_deref() != Some(TOUCHPAD_ASKED));
        }
        VariantId::OtherBacklight => {
            let path = draft.igpu.as_ref().map(|igpu| igpu.path.clone()).unwrap_or_default();
            if let Some(now) = backlight(draft, &path) {
                if let Some(properties) = draft.config.DeviceProperties.Add.get_mut(&path) {
                    properties.remove(graphics::BACKLIGHT[now]);
                }
                draft.notes.retain(|note| note.rule.as_str() != "05.IG-30");
                draft.property(&path, graphics::BACKLIGHT[1 - now], Value::Data(u32_bytes(1)), reason())?;
            }
        }
        VariantId::PlainRadeon => draft.argument("-radeonoff", reason())?,
        // Fitting means that the plan of the tables has it.
        VariantId::StayAsleep | VariantId::FreshUsb => {}
        // Done after all variants, by `graphics::hdmi_sockets`.
        VariantId::HdmiSockets => {}
        VariantId::GraphicsTiles => {
            if let Some(path) = draft.igpu.as_ref().map(|igpu| igpu.path.clone()) {
                draft.property(&path, "AAPL,GfxYTile", Value::Data(u32_bytes(1)), reason())?;
            }
        }
        VariantId::NoProcessorInfo => {
            draft.config.Kernel.Quirks.ProvideCurrentCpuInfo = false;
            replace_note(draft, &["Kernel", "Quirks", "ProvideCurrentCpuInfo"], reason());
            // They correct a number that OpenCore writes only with this setting.
            draft.config.Kernel.Patch.retain(|patch| patch.Comment != THREADS);
            draft.notes.retain(|note| note.rule.as_str() != "05.KQ-16");
            draft.notices.retain(|notice| notice.key.as_str() != "config.threadNumbersUnknown");
        }
        VariantId::NoIsolationTable => {
            draft.config.ACPI.Delete.push(AcpiDelete {
                All: true,
                Comment: "Hide the table about VT-d".to_owned(),
                TableSignature: b"DMAR".as_slice().into(),
                ..AcpiDelete::default()
            });
            draft.note("ACPI/Delete", reason());
        }
        VariantId::SecondScreenA => second_screen(draft, "01050A00000800008701000002040A000008000087010000", reason())?,
        VariantId::SecondScreenB => second_screen(draft, "01050A00000800008701000003060A000004000087010000", reason())?,
        VariantId::DriveDriver => {
            draft.config.UEFI.APFS.EnableJumpstart = false;
            let after_runtime = draft.config.UEFI.Drivers.len().min(1);
            let driver = Driver { Path: APFS_DRIVER.to_owned(), ..Driver::default() };
            draft.config.UEFI.Drivers.insert(after_runtime, driver);
            draft.note("UEFI/APFS/EnableJumpstart", reason());
            draft.note("UEFI/Drivers", reason());
        }
        VariantId::FastGraphicsMemory => {
            input.amd_patches.ok_or(ConfigError::AmdPatchesMissing)?.use_fast_memory(&mut draft.config.Kernel.Patch);
            draft.note("Kernel/Patch", reason());
        }
    }
    Ok(())
}

/// Which one of [`graphics::BACKLIGHT`] is in the files.
fn backlight(draft: &Draft, path: &str) -> Option<usize> {
    let properties = draft.config.DeviceProperties.Add.get(path)?;
    graphics::BACKLIGHT.iter().position(|name| properties.contains_key(*name))
}

fn second_screen(draft: &mut Draft, port: &str, reason: crate::draft::Why) -> Result<(), ConfigError> {
    let Some(path) = draft.igpu.as_ref().map(|igpu| igpu.path.clone()) else { return Ok(()) };
    let port: Bytes = port.parse().map_err(|_| ConfigError::Tables { problem: "second screen".to_owned() })?;
    draft.property(&path, "framebuffer-con1-enable", Value::Data(u32_bytes(1)), reason.clone())?;
    draft.property(&path, "framebuffer-con1-alldata", Value::Data(port), reason)?;
    let patch = why("05.V-07", "config.triedAlternative", Evidence::Verified);
    draft.property(&path, "framebuffer-patch-enable", Value::Data(u32_bytes(1)), patch)
}

fn replace_note(draft: &mut Draft, path: &[&str], reason: crate::draft::Why) {
    draft.notes.retain(|note| note.path != path);
    let path: Vec<String> = path.iter().map(|part| (*part).to_owned()).collect();
    draft.notes.push(crate::draft::Note {
        path,
        value: None,
        rule: reason.rule,
        reason: reason.reason,
        evidence: reason.evidence,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A driver that a person can add, but that no page offers, would never be used.
    #[test]
    fn every_driver_that_can_be_added_is_offered() {
        let table: serde_json::Value = serde_json::from_str(include_str!("../../kexts/data/kexts.json")).unwrap();
        for row in table["kexts"].as_array().unwrap() {
            let id = row["id"].as_str().unwrap();
            let by_hand = row["rules"][0]["when"] == "byHand";
            let extra = !by_hand && ["optional", "experimental"].contains(&row["tier"].as_str().unwrap());
            // PCs that need these get them by themselves now. Choices of Hackbook 1.3 may still name them.
            // VoodooRMI is a normal driver, but some touchpads get it only if the person asks.
            let before = ["SimpleHDA", "GenericUSBXHCI", "VoodooRMI"].contains(&id);
            assert_eq!(Extra::all().any(|extra| extra.kext().as_str() == id), extra || before, "{id}");
        }
    }

    #[test]
    fn every_extra_has_its_row_and_its_name() {
        for (at, (extra, kext, ..)) in EXTRAS.into_iter().enumerate() {
            assert_eq!(extra as usize, at);
            let id = VariantId::Driver(extra);
            assert_eq!(id.to_string(), format!("driver:{kext}"));
            assert_eq!(id.to_string().parse(), Ok(id));
        }
        assert!("driver:Lilu".parse::<VariantId>().is_err());
    }
}
