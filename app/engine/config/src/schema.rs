//! Every setting of OpenCore 1.0.8, with its type and our safe base value. The fields have
//! OpenCore's own names, so that a rule, the manual and the file all say the same word.
//!
//! **Not confirmed yet:** `Docs/Sample.plist` and `ocvalidate` of 1.0.8 were not available
//! when this was written. The names, types and base values come from spec 05 and from
//! knowledge of the format. [`differences_from_sample`] does the comparison. No build may be
//! released before it gives an empty list. What the manual has and the sample leaves out is in
//! `NOT_IN_SAMPLE`.

#![allow(non_snake_case)]

use std::collections::BTreeMap;

use hackbook_types::{Bytes, Private};

use crate::plist::Value;

/// The only OpenCore release that this schema fits.
pub const OPENCORE_VERSION: &str = "1.0.8";

/// A key that is missing, unknown or has another type. Never contains the value.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{path}: {problem}")]
pub struct SchemaError {
    pub path: String,
    pub problem: SchemaProblem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SchemaProblem {
    #[error("the key is missing")]
    Missing,
    #[error("the key is not known")]
    Unknown,
    #[error("the value has another type or is not allowed")]
    WrongValue,
}

fn error(path: &str, problem: SchemaProblem) -> SchemaError {
    SchemaError { path: path.to_owned(), problem }
}

fn below(path: &str, key: &str) -> String {
    if path.is_empty() { key.to_owned() } else { format!("{path}/{key}") }
}

/// A part of the config that can be written and read again.
pub trait Node: Sized {
    fn to_value(&self) -> Value;
    fn from_value(value: &Value, path: &str) -> Result<Self, SchemaError>;
}

macro_rules! simple_node {
    ($($type:ty => $variant:ident),+) => {$(
        impl Node for $type {
            fn to_value(&self) -> Value {
                Value::$variant(self.clone())
            }

            fn from_value(value: &Value, path: &str) -> Result<Self, SchemaError> {
                match value {
                    Value::$variant(inner) => Ok(inner.clone()),
                    _ => Err(error(path, SchemaProblem::WrongValue)),
                }
            }
        }
    )+};
}

simple_node!(bool => Bool, i64 => Integer, String => Text, Bytes => Data);

/// For places where the type of the value depends on its name.
impl Node for Value {
    fn to_value(&self) -> Value {
        self.clone()
    }

    fn from_value(value: &Value, _: &str) -> Result<Self, SchemaError> {
        Ok(value.clone())
    }
}

impl<T: Node> Node for Private<T> {
    fn to_value(&self) -> Value {
        self.expose().to_value()
    }

    fn from_value(value: &Value, path: &str) -> Result<Self, SchemaError> {
        T::from_value(value, path).map(Private::new)
    }
}

impl<T: Node> Node for Vec<T> {
    fn to_value(&self) -> Value {
        Value::Array(self.iter().map(Node::to_value).collect())
    }

    fn from_value(value: &Value, path: &str) -> Result<Self, SchemaError> {
        let items = value.as_array().ok_or_else(|| error(path, SchemaProblem::WrongValue))?;
        items.iter().enumerate().map(|(at, item)| T::from_value(item, &below(path, &at.to_string()))).collect()
    }
}

impl<T: Node> Node for BTreeMap<String, T> {
    fn to_value(&self) -> Value {
        Value::Dict(self.iter().map(|(key, value)| (key.clone(), value.to_value())).collect())
    }

    fn from_value(value: &Value, path: &str) -> Result<Self, SchemaError> {
        let dict = value.as_dict().ok_or_else(|| error(path, SchemaProblem::WrongValue))?;
        dict.iter().map(|(key, value)| Ok((key.clone(), T::from_value(value, &below(path, key))?))).collect()
    }
}

fn known_dict<'a>(value: &'a Value, path: &str, keys: &[&str]) -> Result<&'a BTreeMap<String, Value>, SchemaError> {
    let dict = value.as_dict().ok_or_else(|| error(path, SchemaProblem::WrongValue))?;
    match dict.keys().find(|key| !keys.contains(&key.as_str())) {
        Some(key) => Err(error(&below(path, key), SchemaProblem::Unknown)),
        None => Ok(dict),
    }
}

fn entry<T: Node>(dict: &BTreeMap<String, Value>, path: &str, key: &str) -> Result<T, SchemaError> {
    let path = below(path, key);
    T::from_value(dict.get(key).ok_or_else(|| error(&path, SchemaProblem::Missing))?, &path)
}

/// Dictionaries with fixed keys. Reading one back accepts exactly these keys.
macro_rules! settings {
    ($($(#[$meta:meta])* $name:ident { $($(#[$note:meta])* $key:ident: $type:ty = $base:expr),+ $(,)? })+) => {$(
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            $($(#[$note])* pub $key: $type,)+
        }

        impl Default for $name {
            fn default() -> Self {
                $name { $($key: $base,)+ }
            }
        }

        impl Node for $name {
            fn to_value(&self) -> Value {
                Value::Dict([$((stringify!($key).to_owned(), self.$key.to_value()),)+].into())
            }

            fn from_value(value: &Value, path: &str) -> Result<Self, SchemaError> {
                let dict = known_dict(value, path, &[$(stringify!($key)),+])?;
                Ok($name { $($key: entry(dict, path, stringify!($key))?,)+ })
            }
        }
    )+};
}

/// Texts of which OpenCore knows only a few. We list those that we write.
macro_rules! words {
    ($($(#[$meta:meta])* $name:ident { $first:ident $(, $word:ident)* $(,)? })+) => {$(
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $first, $($word,)* }

        impl Default for $name {
            fn default() -> Self {
                $name::$first
            }
        }

        impl Node for $name {
            fn to_value(&self) -> Value {
                Value::Text(format!("{self:?}"))
            }

            fn from_value(value: &Value, path: &str) -> Result<Self, SchemaError> {
                match value {
                    Value::Text(text) if text == stringify!($first) => Ok($name::$first),
                    $(Value::Text(text) if text == stringify!($word) => Ok($name::$word),)*
                    _ => Err(error(path, SchemaProblem::WrongValue)),
                }
            }
        }
    )+};
}

words! {
    /// The first value is the base value.
    PickerMode { Builtin, External }
    SecureBootModel { Disabled, Default }
    SmbiosMode { Custom, Create }
    VaultMode { Optional, Basic, Secure }
    DmgLoading { Signed, Disabled, Any }
    BlockStrategy { Disable, Exclude }
}

fn text(value: &str) -> String {
    value.to_owned()
}

fn zeros(count: usize) -> Bytes {
    vec![0; count].into()
}

settings! {
    /// The whole `config.plist`.
    OcConfig {
        ACPI: Acpi = Acpi::default(),
        Booter: Booter = Booter::default(),
        DeviceProperties: DeviceProperties = DeviceProperties::default(),
        Kernel: Kernel = Kernel::default(),
        Misc: Misc = Misc::default(),
        NVRAM: Nvram = Nvram::default(),
        PlatformInfo: PlatformInfo = PlatformInfo::default(),
        UEFI: Uefi = Uefi::default(),
    }

    // --- ACPI ---
    Acpi {
        Add: Vec<AcpiAdd> = Vec::new(),
        Delete: Vec<AcpiDelete> = Vec::new(),
        Patch: Vec<AcpiPatch> = Vec::new(),
        Quirks: AcpiQuirks = AcpiQuirks::default(),
    }
    AcpiAdd {
        Comment: String = String::new(),
        Enabled: bool = true,
        Path: String = String::new(),
    }
    AcpiDelete {
        All: bool = false,
        Comment: String = String::new(),
        Enabled: bool = true,
        OemTableId: Bytes = zeros(8),
        TableLength: i64 = 0,
        TableSignature: Bytes = zeros(4),
    }
    AcpiPatch {
        Base: String = String::new(),
        BaseSkip: i64 = 0,
        Comment: String = String::new(),
        Count: i64 = 0,
        Enabled: bool = true,
        Find: Bytes = zeros(0),
        Limit: i64 = 0,
        Mask: Bytes = zeros(0),
        OemTableId: Bytes = zeros(8),
        Replace: Bytes = zeros(0),
        ReplaceMask: Bytes = zeros(0),
        Skip: i64 = 0,
        TableLength: i64 = 0,
        TableSignature: Bytes = zeros(4),
    }
    AcpiQuirks {
        FadtEnableReset: bool = false,
        NormalizeHeaders: bool = false,
        RebaseRegions: bool = false,
        ResetHwSig: bool = false,
        ResetLogoStatus: bool = false,
        SyncTableIds: bool = false,
    }

    // --- Booter ---
    Booter {
        MmioWhitelist: Vec<MmioEntry> = Vec::new(),
        Patch: Vec<BooterPatch> = Vec::new(),
        Quirks: BooterQuirks = BooterQuirks::default(),
    }
    MmioEntry {
        Address: i64 = 0,
        Comment: String = String::new(),
        Enabled: bool = true,
    }
    BooterPatch {
        Arch: String = text("Any"),
        Comment: String = String::new(),
        Count: i64 = 0,
        Enabled: bool = true,
        Find: Bytes = zeros(0),
        Identifier: String = String::new(),
        Limit: i64 = 0,
        Mask: Bytes = zeros(0),
        Replace: Bytes = zeros(0),
        ReplaceMask: Bytes = zeros(0),
        Skip: i64 = 0,
    }
    BooterQuirks {
        AllowRelocationBlock: bool = false,
        AvoidRuntimeDefrag: bool = true,
        ClearTaskSwitchBit: bool = false,
        DevirtualiseMmio: bool = false,
        DisableSingleUser: bool = false,
        DisableVariableWrite: bool = false,
        DiscardHibernateMap: bool = false,
        EnableSafeModeSlide: bool = true,
        EnableWriteUnprotector: bool = false,
        FixupAppleEfiImages: bool = true,
        ForceBooterSignature: bool = false,
        ForceExitBootServices: bool = false,
        ProtectMemoryRegions: bool = false,
        ProtectSecureBoot: bool = false,
        ProtectUefiServices: bool = false,
        ProvideCustomSlide: bool = true,
        ProvideMaxSlide: i64 = 0,
        RebuildAppleMemoryMap: bool = true,
        ResizeAppleGpuBars: i64 = -1,
        SetupVirtualMap: bool = false,
        SignalAppleOS: bool = false,
        SyncRuntimePermissions: bool = true,
    }

    // --- DeviceProperties ---
    DeviceProperties {
        Add: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new(),
        Delete: BTreeMap<String, Vec<String>> = BTreeMap::new(),
    }

    // --- Kernel ---
    Kernel {
        Add: Vec<KernelAdd> = Vec::new(),
        Block: Vec<KernelBlock> = Vec::new(),
        Emulate: Emulate = Emulate::default(),
        Force: Vec<KernelForce> = Vec::new(),
        Patch: Vec<KernelPatch> = Vec::new(),
        Quirks: KernelQuirks = KernelQuirks::default(),
        Scheme: Scheme = Scheme::default(),
    }
    KernelAdd {
        Arch: String = text("Any"),
        BundlePath: String = String::new(),
        Comment: String = String::new(),
        Enabled: bool = true,
        ExecutablePath: String = String::new(),
        MaxKernel: String = String::new(),
        MinKernel: String = String::new(),
        PlistPath: String = String::new(),
    }
    KernelBlock {
        Arch: String = text("Any"),
        Comment: String = String::new(),
        Enabled: bool = true,
        Identifier: String = String::new(),
        MaxKernel: String = String::new(),
        MinKernel: String = String::new(),
        Strategy: BlockStrategy = BlockStrategy::Disable,
    }
    Emulate {
        Cpuid1Data: Bytes = zeros(0),
        Cpuid1Mask: Bytes = zeros(0),
        DummyPowerManagement: bool = false,
        MaxKernel: String = String::new(),
        MinKernel: String = String::new(),
    }
    KernelForce {
        Arch: String = text("Any"),
        BundlePath: String = String::new(),
        Comment: String = String::new(),
        Enabled: bool = true,
        ExecutablePath: String = String::new(),
        Identifier: String = String::new(),
        MaxKernel: String = String::new(),
        MinKernel: String = String::new(),
        PlistPath: String = String::new(),
    }
    KernelPatch {
        Arch: String = text("Any"),
        Base: String = String::new(),
        Comment: String = String::new(),
        Count: i64 = 0,
        Enabled: bool = true,
        Find: Bytes = zeros(0),
        Identifier: String = String::new(),
        Limit: i64 = 0,
        Mask: Bytes = zeros(0),
        MaxKernel: String = String::new(),
        MinKernel: String = String::new(),
        Replace: Bytes = zeros(0),
        ReplaceMask: Bytes = zeros(0),
        Skip: i64 = 0,
    }
    KernelQuirks {
        AppleCpuPmCfgLock: bool = false,
        AppleXcpmCfgLock: bool = false,
        AppleXcpmExtraMsrs: bool = false,
        AppleXcpmForceBoost: bool = false,
        CustomPciSerialDevice: bool = false,
        CustomSMBIOSGuid: bool = true,
        DisableIoMapper: bool = false,
        DisableIoMapperMapping: bool = false,
        DisableLinkeditJettison: bool = true,
        DisableRtcChecksum: bool = false,
        ExtendBTFeatureFlags: bool = false,
        ExternalDiskIcons: bool = false,
        ForceAquantiaEthernet: bool = false,
        ForceSecureBootScheme: bool = false,
        IncreasePciBarSize: bool = false,
        LapicKernelPanic: bool = false,
        LegacyCommpage: bool = false,
        PanicNoKextDump: bool = true,
        PowerTimeoutKernelPanic: bool = true,
        ProvideCurrentCpuInfo: bool = false,
        SetApfsTrimTimeout: i64 = -1,
        ThirdPartyDrives: bool = false,
        XhciPortLimit: bool = false,
    }
    Scheme {
        CustomKernel: bool = false,
        FuzzyMatch: bool = true,
        KernelArch: String = text("Auto"),
        KernelCache: String = text("Auto"),
    }

    // --- Misc ---
    Misc {
        BlessOverride: Vec<String> = Vec::new(),
        Boot: Boot = Boot::default(),
        Debug: Debugging = Debugging::default(),
        Entries: Vec<MenuEntry> = Vec::new(),
        Security: Security = Security::default(),
        Serial: Serial = Serial::default(),
        Tools: Vec<MenuTool> = Vec::new(),
    }
    Boot {
        ConsoleAttributes: i64 = 0,
        HibernateMode: String = text("None"),
        HibernateSkipsPicker: bool = false,
        HideAuxiliary: bool = false,
        InstanceIdentifier: String = String::new(),
        LauncherOption: String = text("Disabled"),
        LauncherPath: String = text("Default"),
        PickerAttributes: i64 = 17,
        PickerAudioAssist: bool = false,
        PickerMode: PickerMode = PickerMode::Builtin,
        PickerVariant: String = text("Auto"),
        PollAppleHotKeys: bool = false,
        ShowPicker: bool = true,
        TakeoffDelay: i64 = 0,
        Timeout: i64 = 0,
    }
    Debugging {
        AppleDebug: bool = false,
        ApplePanic: bool = false,
        DisableWatchDog: bool = true,
        DisplayDelay: i64 = 0,
        DisplayLevel: i64 = 0x8000_0002,
        LogModules: String = text("*"),
        SysReport: bool = false,
        Target: i64 = 3,
    }
    MenuEntry {
        Arguments: String = String::new(),
        Auxiliary: bool = false,
        Comment: String = String::new(),
        Enabled: bool = true,
        Flavour: String = text("Auto"),
        Name: String = String::new(),
        Path: String = String::new(),
        TextMode: bool = false,
    }
    Security {
        AllowSetDefault: bool = true,
        ApECID: i64 = 0,
        AuthRestart: bool = false,
        BlacklistAppleUpdate: bool = true,
        DmgLoading: DmgLoading = DmgLoading::Signed,
        EnablePassword: bool = false,
        /// Its version, and where it was started from: Hackbook needs both in macOS.
        ExposeSensitiveData: i64 = 7,
        HaltLevel: i64 = 0x8000_0000,
        PasswordHash: Bytes = zeros(0),
        PasswordSalt: Bytes = zeros(0),
        ScanPolicy: i64 = 0,
        SecureBootModel: SecureBootModel = SecureBootModel::Disabled,
        Vault: VaultMode = VaultMode::Optional,
    }
    Serial {
        Custom: SerialPort = SerialPort::default(),
        Init: bool = false,
        Override: bool = false,
    }
    SerialPort {
        BaudRate: i64 = 115_200,
        ClockRate: i64 = 1_843_200,
        DetectCable: bool = false,
        ExtendedTxFifoSize: i64 = 64,
        FifoControl: i64 = 7,
        LineControl: i64 = 7,
        PciDeviceInfo: Bytes = [0xff].into(),
        RegisterAccessWidth: i64 = 8,
        RegisterBase: i64 = 1016,
        RegisterStride: i64 = 1,
        UseHardwareFlowControl: bool = false,
        UseMmio: bool = false,
    }
    MenuTool {
        Arguments: String = String::new(),
        Auxiliary: bool = true,
        Comment: String = String::new(),
        Enabled: bool = true,
        Flavour: String = text("Auto"),
        FullNvramAccess: bool = false,
        Name: String = String::new(),
        Path: String = String::new(),
        RealPath: bool = false,
        TextMode: bool = false,
    }

    // --- NVRAM ---
    Nvram {
        Add: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new(),
        Delete: BTreeMap<String, Vec<String>> = BTreeMap::new(),
        LegacyOverwrite: bool = false,
        LegacySchema: BTreeMap<String, Vec<String>> = BTreeMap::new(),
        WriteFlash: bool = true,
    }

    // --- PlatformInfo ---
    PlatformInfo {
        Automatic: bool = true,
        CustomMemory: bool = false,
        Generic: Generic = Generic::default(),
        UpdateDataHub: bool = true,
        UpdateNVRAM: bool = true,
        UpdateSMBIOS: bool = true,
        UpdateSMBIOSMode: SmbiosMode = SmbiosMode::Custom,
        UseRawUuidEncoding: bool = false,
    }
    /// The identity. Its values are hidden in debug text.
    Generic {
        AdviseFeatures: bool = false,
        MLB: Private<String> = Private::new(String::new()),
        MaxBIOSVersion: bool = false,
        ProcessorType: i64 = 0,
        ROM: Private<Bytes> = Private::new(zeros(0)),
        SpoofVendor: bool = true,
        SystemMemoryStatus: String = text("Auto"),
        SystemProductName: String = String::new(),
        SystemSerialNumber: Private<String> = Private::new(String::new()),
        SystemUUID: Private<String> = Private::new(String::new()),
    }

    // --- UEFI ---
    Uefi {
        APFS: Apfs = Apfs::default(),
        AppleInput: AppleInput = AppleInput::default(),
        Audio: Audio = Audio::default(),
        ConnectDrivers: bool = true,
        Drivers: Vec<Driver> = Vec::new(),
        Input: Input = Input::default(),
        Output: Output = Output::default(),
        ProtocolOverrides: ProtocolOverrides = ProtocolOverrides::default(),
        Quirks: UefiQuirks = UefiQuirks::default(),
        ReservedMemory: Vec<ReservedMemory> = Vec::new(),
        Unload: Vec<String> = Vec::new(),
    }
    Apfs {
        EnableJumpstart: bool = true,
        GlobalConnect: bool = false,
        HideVerbose: bool = true,
        JumpstartHotPlug: bool = false,
        MinDate: i64 = 0,
        MinVersion: i64 = 0,
    }
    AppleInput {
        AppleEvent: String = text("Builtin"),
        CustomDelays: bool = false,
        GraphicsInputMirroring: bool = true,
        KeyInitialDelay: i64 = 50,
        KeySubsequentDelay: i64 = 5,
        PointerDwellClickTimeout: i64 = 0,
        PointerDwellDoubleClickTimeout: i64 = 0,
        PointerDwellRadius: i64 = 0,
        PointerPollMask: i64 = -1,
        PointerPollMax: i64 = 80,
        PointerPollMin: i64 = 10,
        PointerSpeedDiv: i64 = 1,
        PointerSpeedMul: i64 = 1,
    }
    /// Sound of the start menu. Off, so the other values have no effect.
    Audio {
        AudioCodec: i64 = 0,
        AudioDevice: String = String::new(),
        AudioOutMask: i64 = -1,
        AudioSupport: bool = false,
        DisconnectHda: bool = false,
        MaximumGain: i64 = -15,
        MinimumAssistGain: i64 = -30,
        MinimumAudibleGain: i64 = -55,
        PlayChime: String = text("Auto"),
        ResetTrafficClass: bool = false,
        SetupDelay: i64 = 0,
    }
    Driver {
        Arguments: String = String::new(),
        Comment: String = String::new(),
        Enabled: bool = true,
        /// Only spec 05 names this key. Compare it with the sample first.
        HideVerbose: bool = false,
        LoadEarly: bool = false,
        Path: String = String::new(),
    }
    Input {
        KeyFiltering: bool = false,
        KeyForgetThreshold: i64 = 5,
        KeySupport: bool = true,
        KeySupportMode: String = text("Auto"),
        KeySwap: bool = false,
        PointerSupport: bool = false,
        PointerSupportMode: String = text("ASUS"),
        TimerResolution: i64 = 50_000,
    }
    Output {
        ClearScreenOnModeSwitch: bool = false,
        ConsoleFont: String = String::new(),
        ConsoleMode: String = String::new(),
        DirectGopRendering: bool = false,
        ForceResolution: bool = false,
        GopBurstMode: bool = false,
        GopPassThrough: String = text("Disabled"),
        IgnoreTextInGraphics: bool = false,
        InitialMode: String = text("Auto"),
        ProvideConsoleGop: bool = true,
        ReconnectGraphicsOnConnect: bool = false,
        ReconnectOnResChange: bool = false,
        ReplaceTabWithSpace: bool = false,
        Resolution: String = text("Max"),
        SanitiseClearScreen: bool = false,
        TextRenderer: String = text("BuiltinGraphics"),
        UIScale: i64 = 0,
        UgaPassThrough: bool = false,
    }
    ProtocolOverrides {
        AppleAudio: bool = false,
        AppleBootPolicy: bool = false,
        AppleDebugLog: bool = false,
        AppleEg2Info: bool = false,
        AppleFramebufferInfo: bool = false,
        AppleImageConversion: bool = false,
        AppleImg4Verification: bool = false,
        AppleKeyMap: bool = false,
        AppleRtcRam: bool = false,
        AppleSecureBoot: bool = false,
        AppleSmcIo: bool = false,
        AppleUserInterfaceTheme: bool = false,
        DataHub: bool = false,
        DeviceProperties: bool = false,
        FirmwareVolume: bool = true,
        HashServices: bool = false,
        OSInfo: bool = false,
        PciIo: bool = false,
        UnicodeCollation: bool = false,
    }
    UefiQuirks {
        ActivateHpetSupport: bool = false,
        DisableSecurityPolicy: bool = false,
        EnableVectorAcceleration: bool = true,
        EnableVmx: bool = false,
        ExitBootServicesDelay: i64 = 0,
        ForceOcWriteFlash: bool = false,
        ForgeUefiSupport: bool = false,
        IgnoreInvalidFlexRatio: bool = false,
        ReleaseUsbOwnership: bool = false,
        ReloadOptionRoms: bool = false,
        RequestBootVarRouting: bool = true,
        ResizeGpuBars: i64 = -1,
        ResizeUsePciRbIo: bool = false,
        ShimRetainProtocol: bool = false,
        TscSyncTimeout: i64 = 0,
        UnblockFsConnect: bool = false,
    }
    ReservedMemory {
        Address: i64 = 0,
        Comment: String = String::new(),
        Enabled: bool = true,
        Size: i64 = 0,
        Type: String = text("Reserved"),
    }
}

impl OcConfig {
    /// Reads a parsed file. Every key must be there, and no other.
    pub fn read(value: &Value) -> Result<OcConfig, SchemaError> {
        OcConfig::from_value(value, "")
    }
}

/// All settings with their base values, and one new entry in every list. For the editor.
pub fn template() -> Value {
    full_example()
}

/// One entry in every list, so that the keys of the entries can be compared too.
fn full_example() -> Value {
    let mut config = OcConfig::default();
    config.ACPI.Add = vec![AcpiAdd::default()];
    config.ACPI.Delete = vec![AcpiDelete::default()];
    config.ACPI.Patch = vec![AcpiPatch::default()];
    config.Booter.MmioWhitelist = vec![MmioEntry::default()];
    config.Booter.Patch = vec![BooterPatch::default()];
    config.Kernel.Add = vec![KernelAdd::default()];
    config.Kernel.Block = vec![KernelBlock::default()];
    config.Kernel.Force = vec![KernelForce::default()];
    config.Kernel.Patch = vec![KernelPatch::default()];
    config.Misc.Entries = vec![MenuEntry::default()];
    config.Misc.Tools = vec![MenuTool::default()];
    config.UEFI.Drivers = vec![Driver::default()];
    config.UEFI.ReservedMemory = vec![ReservedMemory::default()];
    config.to_value()
}

/// Compares our keys and types with OpenCore's own `Docs/Sample.plist` of the same release.
/// Comments (`#`) and the free parts, device paths and NVRAM names, are left out. Values are
/// not compared, because we choose some of them ourselves.
pub fn differences_from_sample(sample: &Value) -> Vec<SchemaError> {
    let mut found = Vec::new();
    compare(&full_example(), sample, "", &mut found);
    found
}

const FREE_PARTS: [&str; 5] =
    ["DeviceProperties/Add", "DeviceProperties/Delete", "NVRAM/Add", "NVRAM/Delete", "NVRAM/LegacySchema"];

/// OpenCore's manual describes these, but its sample does not have them.
const NOT_IN_SAMPLE: [&str; 1] = ["Misc/Serial/Custom"];

fn compare(ours: &Value, sample: &Value, path: &str, found: &mut Vec<SchemaError>) {
    match (ours, sample) {
        (Value::Dict(ours), Value::Dict(sample)) if !FREE_PARTS.contains(&path) => {
            for (key, value) in ours {
                match sample.get(key) {
                    Some(sample) => compare(value, sample, &below(path, key), found),
                    None if NOT_IN_SAMPLE.contains(&below(path, key).as_str()) => {}
                    None => found.push(error(&below(path, key), SchemaProblem::Unknown)),
                }
            }
            let missing = sample.keys().filter(|key| !key.starts_with('#') && !ours.contains_key(*key));
            found.extend(missing.map(|key| error(&below(path, key), SchemaProblem::Missing)));
        }
        (Value::Array(ours), Value::Array(sample)) => {
            if let (Some(ours), Some(sample)) = (ours.first(), sample.first()) {
                compare(ours, sample, &below(path, "0"), found);
            }
        }
        _ if ours.type_name() != sample.type_name() => found.push(error(path, SchemaProblem::WrongValue)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plist;

    #[test]
    fn the_base_survives_a_round_trip() {
        let config = OcConfig::default();
        let bytes = plist::write(&config.to_value()).unwrap();
        assert_eq!(OcConfig::read(&plist::read(&bytes).unwrap()), Ok(config));
        assert_eq!(bytes, plist::write(&OcConfig::default().to_value()).unwrap());
    }

    #[test]
    fn wrong_keys_and_types_are_found() {
        let change = |path: &[&str], new: Option<Value>| {
            let mut value = OcConfig::default().to_value();
            let (last, parents) = path.split_last().unwrap();
            let mut at = &mut value;
            for key in parents {
                let Value::Dict(dict) = at else { panic!() };
                at = dict.get_mut(*key).unwrap();
            }
            let Value::Dict(dict) = at else { panic!() };
            match new {
                Some(new) => drop(dict.insert((*last).to_owned(), new)),
                None => drop(dict.remove(*last)),
            }
            OcConfig::read(&value).unwrap_err()
        };
        let quirk = ["Booter", "Quirks", "SetupVirtualMap"];
        assert_eq!(change(&quirk, None), error("Booter/Quirks/SetupVirtualMap", SchemaProblem::Missing));
        assert_eq!(change(&quirk, Some(Value::Integer(1))).problem, SchemaProblem::WrongValue);
        let unknown = change(&["Misc", "DeviceColors"], Some(Value::Bool(true)));
        assert_eq!(unknown, error("Misc/DeviceColors", SchemaProblem::Unknown));
        let word = change(&["Misc", "Security", "Vault"], Some(Value::Text("Sometimes".into())));
        assert_eq!(word.problem, SchemaProblem::WrongValue);
    }

    #[test]
    fn the_comparison_with_a_sample_reports_both_sides() {
        assert_eq!(differences_from_sample(&full_example()), []);
        let mut sample = full_example();
        let Value::Dict(root) = &mut sample else { panic!() };
        root.insert("#WARNING - 1".into(), Value::Text("read the manual".into()));
        let Some(Value::Dict(misc)) = root.get_mut("Misc") else { panic!() };
        misc.insert("New".into(), Value::Bool(true));
        misc.remove("Tools");
        let mut found = differences_from_sample(&sample);
        found.sort_by(|a, b| a.path.cmp(&b.path));
        let expected = [("Misc/New", SchemaProblem::Missing), ("Misc/Tools", SchemaProblem::Unknown)];
        assert_eq!(found, expected.map(|(path, problem)| error(path, problem)));
    }

    /// The sample has no `Custom`, because the usual serial port needs none. A key beside it
    /// that is missing still counts, and so does a wrong `Custom`.
    #[test]
    fn the_serial_port_may_be_missing_in_the_sample() {
        let without = |key: &str, value: Option<Value>| {
            let mut sample = full_example();
            let Value::Dict(root) = &mut sample else { panic!() };
            let Some(Value::Dict(misc)) = root.get_mut("Misc") else { panic!() };
            let Some(Value::Dict(serial)) = misc.get_mut("Serial") else { panic!() };
            assert!(serial.remove(key).is_some());
            serial.extend(value.map(|value| (key.to_owned(), value)));
            differences_from_sample(&sample)
        };
        assert_eq!(without("Custom", None), []);
        assert_eq!(without("Custom", Some(Value::Bool(true))), [error("Misc/Serial/Custom", SchemaProblem::WrongValue)]);
        assert_eq!(without("Init", None), [error("Misc/Serial/Init", SchemaProblem::Unknown)]);
    }

    /// Run by hand or in CI once the pinned release was downloaded:
    /// `HACKBOOK_OC_SAMPLE=/path/Sample.plist cargo test -p hackbook-config -- --ignored`
    #[test]
    #[ignore = "needs Docs/Sample.plist of OpenCore 1.0.8"]
    fn our_keys_are_the_keys_of_the_real_sample() {
        let path = std::env::var_os("HACKBOOK_OC_SAMPLE").expect("HACKBOOK_OC_SAMPLE is not set");
        let sample = plist::read(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(differences_from_sample(&sample), []);
    }
}
