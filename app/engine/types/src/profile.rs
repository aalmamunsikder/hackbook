//! The hardware profile: what is in the PC. Filled by `hackbook-detect` only.
//!
//! Lists refer to each other by [`DeviceKey`], never by position or name.
//! Everything may be missing. Missing means "we do not know".

use serde::{Deserialize, Serialize};

use crate::{
    AcpiPath, Chipset, CpuInfo, DeviceKey, Fact, Gpu, GpuKind, HwId, PciAddress, PciDevicePath, PciId, SubsystemId, Tri,
};

/// Everything we know about one PC. It holds no serial numbers, no network
/// addresses and no names of people or computers, so the user can share it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HardwareProfile {
    /// See [`HardwareProfile::SCHEMA_VERSION`]. 0 when a file does not say.
    #[serde(default = "no_version")]
    pub schema_version: u32,
    pub collection: CollectionInfo,
    pub form_factor: Fact<FormFactor>,
    /// The PC has a built-in screen. True for laptops and all-in-one PCs.
    pub has_internal_panel: Tri,
    /// A system battery, not a backup power unit.
    pub has_battery: Tri,
    pub board: Board,
    pub firmware: Firmware,
    pub cpu: CpuInfo,
    /// Order: discrete, integrated, unknown kind, then by PCI path. Do not rely on
    /// it: use [`HardwareProfile::integrated_gpu`] and [`HardwareProfile::discrete_gpus`].
    pub gpus: Vec<Gpu>,
    pub monitors: Vec<Monitor>,
    pub storage: Vec<StorageController>,
    pub drives: Vec<Drive>,
    pub network: Vec<NetworkDevice>,
    pub usb: Vec<UsbController>,
    pub audio: Vec<AudioDevice>,
    pub bluetooth: Vec<BluetoothDevice>,
    pub input: Vec<InputDevice>,
    /// Card readers and fingerprint readers.
    pub other: Vec<PeripheralDevice>,
    /// Every PCI function, also those in the lists above.
    pub pci: Vec<PciFunction>,
    pub acpi_devices: Vec<AcpiDevice>,
    /// The running system was started through OpenCore or Clover, so parts of this
    /// profile may describe a disguise. Unknown must never be treated as clean.
    pub started_through_opencore: Tri,
    /// The person wants this graphics device to show the picture. Versions of macOS that can't use it take another
    /// one. `None`: Hackbook takes the best one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chosen_display: Option<DeviceKey>,
}

fn no_version() -> u32 {
    0
}

impl Default for HardwareProfile {
    /// A PC of which nothing is known. Useful as a base for test data.
    fn default() -> Self {
        HardwareProfile {
            schema_version: Self::SCHEMA_VERSION,
            collection: CollectionInfo::default(),
            form_factor: Fact::default(),
            has_internal_panel: Tri::Unknown,
            has_battery: Tri::Unknown,
            board: Board::default(),
            firmware: Firmware::default(),
            cpu: CpuInfo::default(),
            chosen_display: None,
            gpus: Vec::new(),
            monitors: Vec::new(),
            storage: Vec::new(),
            drives: Vec::new(),
            network: Vec::new(),
            usb: Vec::new(),
            audio: Vec::new(),
            bluetooth: Vec::new(),
            input: Vec::new(),
            other: Vec::new(),
            pci: Vec::new(),
            acpi_devices: Vec::new(),
            started_through_opencore: Tri::Unknown,
        }
    }
}

impl HardwareProfile {
    /// Raise this when a field changes its meaning.
    pub const SCHEMA_VERSION: u32 = 1;

    pub fn pci_function(&self, key: &DeviceKey) -> Option<&PciFunction> {
        self.pci.iter().find(|function| &function.key == key)
    }

    pub fn gpu(&self, key: &DeviceKey) -> Option<&Gpu> {
        self.gpus.iter().find(|gpu| &gpu.key == key)
    }

    /// The graphics device that is known to be part of the processor. `None` also
    /// when a device exists whose kind we could not tell.
    pub fn integrated_gpu(&self) -> Option<&Gpu> {
        self.gpus.iter().find(|gpu| gpu.kind.or_unknown() == GpuKind::Integrated)
    }

    /// Every graphics device that is known to be a card or a separate chip.
    pub fn discrete_gpus(&self) -> impl Iterator<Item = &Gpu> {
        self.gpus.iter().filter(|gpu| gpu.kind.or_unknown() == GpuKind::Discrete)
    }

    pub fn drive(&self, key: &DeviceKey) -> Option<&Drive> {
        self.drives.iter().find(|drive| &drive.key == key)
    }

    pub fn storage_controller(&self, key: &DeviceKey) -> Option<&StorageController> {
        self.storage.iter().find(|controller| &controller.key == key)
    }

    /// Keys that stand for more than one thing, and links that lead nowhere.
    /// A correct profile gives an empty list.
    pub fn broken_keys(&self) -> Vec<DeviceKey> {
        fn repeated<'a>(keys: impl Iterator<Item = &'a DeviceKey>) -> Vec<&'a DeviceKey> {
            let mut keys: Vec<_> = keys.collect();
            keys.sort();
            keys.windows(2).filter(|pair| pair[0] == pair[1]).map(|pair| pair[0]).collect()
        }

        // The lists share keys with `pci` on purpose, so each list is checked alone.
        let mut broken = repeated(self.pci.iter().map(|d| &d.key));
        broken.extend(repeated(self.gpus.iter().map(|d| &d.key)));
        broken.extend(repeated(self.storage.iter().map(|d| &d.key)));
        broken.extend(repeated(self.drives.iter().map(|d| &d.key)));
        broken.extend(repeated(self.network.iter().map(|d| &d.key)));
        broken.extend(repeated(self.usb.iter().map(|d| &d.key)));
        broken.extend(repeated(self.audio.iter().map(|d| &d.key)));
        broken.extend(repeated(self.bluetooth.iter().map(|d| &d.key)));
        broken.extend(repeated(self.input.iter().map(|d| &d.key)));
        broken.extend(repeated(self.other.iter().map(|d| &d.key)));

        let to_gpu = self.monitors.iter().filter_map(|monitor| monitor.gpu.as_ref());
        broken.extend(to_gpu.filter(|key| self.gpu(key).is_none()));
        let to_storage = self.drives.iter().filter_map(|drive| drive.controller.as_ref());
        // A USB drive hangs on a USB controller, which is not a storage controller.
        let is_usb = |key: &DeviceKey| self.usb.iter().any(|controller| &controller.key == key);
        broken.extend(to_storage.filter(|key| self.storage_controller(key).is_none() && !is_usb(key)));
        let to_pci = (self.network.iter().filter_map(|d| d.pci.as_ref()))
            .chain(self.audio.iter().filter_map(|d| d.controller.as_ref()))
            .chain(self.other.iter().filter_map(|d| d.pci.as_ref()))
            .chain(self.gpus.iter().map(|d| &d.key));
        broken.extend(to_pci.filter(|key| self.pci_function(key).is_none()));

        broken.sort();
        broken.dedup();
        broken.into_iter().cloned().collect()
    }
}

/// How the profile was made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CollectionInfo {
    pub origin: Origin,
    pub app_version: String,
    /// RFC 3339 time in UTC. The caller fills it in: the engine has no clock.
    pub collected_at: Option<String>,
    /// The name of the virtual computer product, if we are sure this is one.
    pub virtual_machine: Option<String>,
    /// Windows runs in its small repair system, which hides many devices.
    pub windows_pe: Tri,
    /// This is a computer made by Apple.
    pub real_mac: Tri,
}

hw_enum! {
    Origin { LiveWindows, LiveLinux, SnifferWindows, SnifferLinux, SnifferUnknown } or Unknown
}

hw_enum! {
    /// The shape of the PC. Whether it has a built-in screen is a separate fact,
    /// see [`HardwareProfile::has_internal_panel`].
    FormFactor { Desktop, AllInOne, MiniPc, Laptop, Tablet, Server } or Unknown
}

impl FormFactor {
    /// False for `Unknown` as well.
    pub const fn is_portable(self) -> bool {
        matches!(self, FormFactor::Laptop | FormFactor::Tablet)
    }
}

/// Names of the PC and its motherboard. Placeholders such as "To be filled by
/// O.E.M." are stored as `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Board {
    pub system_manufacturer: Option<String>,
    pub system_model: Option<String>,
    pub system_family: Option<String>,
    pub board_manufacturer: Option<String>,
    pub board_model: Option<String>,
    /// For people only. Rules must use [`Board::has_word`].
    pub display_name: String,
    pub chipset: Fact<Chipset>,
}

impl Board {
    fn names(&self) -> impl Iterator<Item = &str> {
        let system = [&self.system_manufacturer, &self.system_model, &self.system_family];
        let board = [&self.board_manufacturer, &self.board_model];
        system.into_iter().chain(board).filter_map(|name| name.as_deref())
    }

    /// True if no name is known at all, so that a missing word proves nothing.
    pub fn is_unnamed(&self) -> bool {
        self.names().next().is_none()
    }

    /// Looks for a whole word in all names, ignoring case. `HP` does not match `HPE`.
    pub fn has_word(&self, word: &str) -> bool {
        self.find(word, |after| !after.is_some_and(char::is_alphanumeric))
    }

    /// Microsoft's Surface tablets and laptops. Their keyboard, touchpad and battery are like in no other PC.
    pub fn is_surface(&self) -> bool {
        self.has_word("Microsoft") && self.has_word("Surface")
    }

    /// Looks for a word that starts like this: `NUC` matches `NUC8i5BEH`.
    pub fn has_word_start(&self, start: &str) -> bool {
        self.find(start, |_| true)
    }

    fn find(&self, needle: &str, end_ok: impl Fn(Option<char>) -> bool) -> bool {
        let needle = needle.trim().to_ascii_lowercase();
        !needle.is_empty()
            && self.names().any(|name| {
                let name = name.to_ascii_lowercase();
                name.match_indices(&needle).any(|(at, found)| {
                    let before = name.get(..at).and_then(|text| text.chars().next_back());
                    let after = name.get(at + found.len()..).and_then(|text| text.chars().next());
                    !before.is_some_and(char::is_alphanumeric) && end_ok(after)
                })
            })
    }
}

/// The firmware (BIOS) and how the running system was started.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Firmware {
    pub vendor: Option<String>,
    pub version: Option<String>,
    /// `YYYY-MM-DD`
    pub release_date: Option<String>,
    /// How the running system was started. A PC in legacy mode may still support UEFI.
    pub boot_mode: Fact<BootMode>,
    pub secure_boot: Fact<SecureBoot>,
    /// 64 or 32.
    pub uefi_bitness: Fact<u8>,
    /// A device uses memory above 4 GB. Only for "Details": "no" does not mean that
    /// the BIOS setting is off.
    pub memory_above_4g_seen: Tri,
    /// Whether the firmware offers the deep sleep that macOS uses.
    pub deep_sleep: Fact<DeepSleep>,
}

hw_enum! {
    /// The sleep in which only the memory has power (S3). Newer laptops often have only the light sleep of Windows, in
    /// which the PC goes on running with a dark screen (S0 low-power idle).
    DeepSleep {
        /// No table of the firmware has it, and all of them were read.
        NotFound,
        /// It is there, but the firmware says that a system should use the light one.
        LightPreferred,
        Found,
    } or Unknown
}

hw_enum! {
    BootMode { Uefi, Legacy } or Unknown
}

hw_enum! {
    SecureBoot { Enabled, Disabled, NotSupported } or Unknown
}

hw_enum! {
    /// How a device is connected.
    Bus { Pci, Usb, Acpi, HdAudio, IntelSst, AmdAcp, Hid, Ps2, I2c, Smbus, Root } or Other
}

/// The 24-bit PCI class: base class, sub class and programming interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PciClass(pub u32);

impl PciClass {
    /// Base and sub class together, for example `0x0300` for a display controller.
    pub const fn base_and_sub(self) -> u16 {
        (self.0 >> 8) as u16
    }

    pub const fn interface(self) -> u8 {
        self.0 as u8
    }
}

/// One function of a PCI device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PciFunction {
    pub key: DeviceKey,
    pub name: String,
    pub id: PciId,
    pub subsystem: Option<SubsystemId>,
    pub revision: Option<u8>,
    pub class: Option<PciClass>,
    /// `None` for imported reports.
    pub address: Option<PciAddress>,
    /// `None` if any step is uncertain. A wrong path is worse than none.
    pub path: Option<PciDevicePath>,
    pub acpi: Option<AcpiLocation>,
    /// The `_UID` of the root bridge above it.
    pub root_uid: Fact<u32>,
    /// Thunderbolt or ExpressCard.
    pub removable: Tri,
    pub enabled_in_os: Tri,
    pub bars: Vec<Bar>,
}

impl PciFunction {
    pub fn new(key: DeviceKey, id: PciId) -> Self {
        PciFunction {
            key,
            name: String::new(),
            id,
            subsystem: None,
            revision: None,
            class: None,
            address: None,
            path: None,
            acpi: None,
            root_uid: Fact::default(),
            removable: Tri::Unknown,
            enabled_in_os: Tri::Unknown,
            bars: Vec::new(),
        }
    }
}

/// A memory window of a PCI function. The address itself is not kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bar {
    pub index: u8,
    pub bytes: u64,
    pub above_4g: bool,
    pub prefetchable: bool,
}

/// The ACPI name of a device, or of its nearest parent that has one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpiLocation {
    pub path: AcpiPath,
    /// (device, function) steps from `path` down to the device. Empty means that
    /// `path` is the device itself.
    pub below: Vec<(u8, u8)>,
}

impl AcpiLocation {
    /// The path, only if it names the device itself. Never use a parent's path
    /// as if it were the device.
    pub fn exact(&self) -> Option<&AcpiPath> {
        self.below.is_empty().then_some(&self.path)
    }
}

/// A connected screen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Monitor {
    pub name: String,
    /// `None` when we could not tell which device it is plugged into.
    pub gpu: Option<DeviceKey>,
    pub connector: Fact<Connector>,
    pub internal_panel: Tri,
    pub native_resolution: Fact<Resolution>,
    /// It shows a picture now.
    pub active: Tri,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

hw_enum! {
    Connector { Vga, Dvi, Hdmi, DisplayPort, EmbeddedDisplayPort, Lvds, InternalOther, UsbC, Virtual } or Other
}

/// A chip that drives are connected to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageController {
    /// The key of its PCI function, if it has one.
    pub key: DeviceKey,
    pub name: String,
    pub id: Option<PciId>,
    pub mode: StorageMode,
    /// NVMe drives sit behind it where macOS cannot see them.
    pub hides_nvme: Fact<bool>,
    /// The running system started from a drive on this controller.
    pub holds_running_os: Tri,
}

impl StorageController {
    pub fn new(key: DeviceKey, mode: StorageMode) -> Self {
        StorageController {
            key,
            name: String::new(),
            id: None,
            mode,
            hides_nvme: Fact::default(),
            holds_running_os: Tri::Unknown,
        }
    }
}

hw_enum! {
    StorageMode {
        Nvme,
        Ahci,
        /// Intel RST in RAID mode.
        RaidRst,
        /// Intel VMD.
        Vmd,
        Ide,
        Sas,
        Emmc,
        SdCard,
    } or Other
}

/// One drive. Model and size protect the user from erasing the wrong one, so they
/// must be shown exactly as read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub key: DeviceKey,
    /// A key in `storage`, or in `usb` for a USB drive.
    pub controller: Option<DeviceKey>,
    pub model: String,
    /// `None` for imported reports, which do not contain it.
    pub bytes: Option<u64>,
    /// Version of the drive's own software. Not a serial number.
    pub firmware: Option<String>,
    /// NVMe drives have their own PCI id.
    pub pci: Option<PciId>,
    pub subsystem: Option<SubsystemId>,
    /// Outside the case, for example on USB.
    pub external: Tri,
    pub rotational: Tri,
    /// A part of the running system lives on it, also one that is only needed at the start.
    pub holds_running_os: Tri,
    /// The running system uses it now: a mounted file system, swap space or a joined volume
    /// lives on it. That can be `Yes` for a drive with only photos on it, and `No` for a drive
    /// that this PC starts from. A drive may be erased only if both facts are `No`.
    #[serde(default)]
    pub in_use: Tri,
    pub holds_windows: Tri,
    /// A partition of a kind that Linux uses is on it. That can also be a drive with only files.
    #[serde(default)]
    pub holds_linux: Tri,
    /// It has a start area, the small partition (EFI) from which a PC starts its systems. The start files of a
    /// system can be on another drive than the system.
    #[serde(default)]
    pub has_start_area: Tri,
    pub behind_vmd_or_raid: Tri,
}

impl Drive {
    pub fn new(key: DeviceKey, model: impl Into<String>) -> Self {
        Drive {
            key,
            controller: None,
            model: model.into(),
            bytes: None,
            firmware: None,
            pci: None,
            subsystem: None,
            external: Tri::Unknown,
            rotational: Tri::Unknown,
            holds_running_os: Tri::Unknown,
            in_use: Tri::Unknown,
            holds_windows: Tri::Unknown,
            holds_linux: Tri::Unknown,
            has_start_area: Tri::Unknown,
            behind_vmd_or_raid: Tri::Unknown,
        }
    }

    /// The size as Apple and the maker print it: 1 GB is 1,000,000,000 bytes. Rounded.
    pub fn decimal_gb(&self) -> Option<u64> {
        self.bytes.map(|bytes| bytes / 1_000_000_000 + u64::from(bytes % 1_000_000_000 >= 500_000_000))
    }
}

/// An Ethernet or Wi-Fi device. Virtual adapters are left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkDevice {
    pub key: DeviceKey,
    pub name: String,
    pub bus: Bus,
    pub id: Option<HwId>,
    pub subsystem: Option<SubsystemId>,
    pub pci: Option<DeviceKey>,
    pub kind: NetKind,
    /// A USB adapter that can be unplugged.
    pub removable: Tri,
    /// Ethernet: a cable with a signal is plugged in. Wi-Fi: connected.
    pub link: Tri,
}

impl NetworkDevice {
    pub fn new(key: DeviceKey, kind: NetKind, id: HwId) -> Self {
        NetworkDevice {
            pci: id.pci().map(|_| key.clone()),
            key,
            name: String::new(),
            bus: if id.usb().is_some() { Bus::Usb } else { Bus::Pci },
            id: Some(id),
            subsystem: None,
            kind,
            removable: Tri::Unknown,
            link: Tri::Unknown,
        }
    }
}

hw_enum! {
    NetKind { Ethernet, WiFi, Cellular } or Unknown
}

/// A USB controller and what we know of its ports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbController {
    pub key: DeviceKey,
    pub name: String,
    pub id: Option<PciId>,
    pub kind: UsbHostKind,
    /// May be incomplete, see `all_ports_known`.
    pub ports: Vec<UsbPort>,
    pub all_ports_known: Tri,
}

hw_enum! {
    /// UHCI and OHCI are USB 1, EHCI is USB 2, xHCI is USB 3.
    UsbHostKind { Uhci, Ohci, Ehci, Xhci, Usb4 } or Unknown
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbPort {
    /// The number of the port on its controller, from 1.
    pub number: u8,
    pub speed: UsbSpeed,
    pub connector: UsbConnector,
    /// Something is plugged in now, or a built-in device sits on it.
    pub in_use: Tri,
}

hw_enum! {
    /// The highest speed of the port.
    UsbSpeed { Low, Full, High, Super, SuperPlus } or Unknown
}

hw_enum! {
    UsbConnector {
        TypeA,
        TypeC,
        /// Not reachable from outside: a camera, a Bluetooth chip, a header on the board.
        Internal,
    } or Unknown
}

/// A sound chip or a USB sound device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    pub key: DeviceKey,
    pub name: String,
    pub bus: Bus,
    pub id: Option<HwId>,
    pub subsystem: Option<SubsystemId>,
    pub revision: Option<u32>,
    /// The PCI function that the sound chip is connected to.
    pub controller: Option<DeviceKey>,
    pub role: AudioRole,
    pub endpoints: Vec<AudioEndpoint>,
}

hw_enum! {
    AudioRole {
        /// The normal sound chip with speakers and jacks.
        AnalogueCodec,
        /// Sound through HDMI or DisplayPort.
        DisplayAudio,
        Usb,
        /// Microphones on Intel Smart Sound or AMD ACP.
        DspMicrophones,
    } or Unknown
}

hw_enum! {
    AudioEndpoint { Speaker, Headphone, LineOut, Microphone, LineIn, Spdif, Display } or Other
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothDevice {
    pub key: DeviceKey,
    pub name: String,
    pub bus: Bus,
    pub id: Option<HwId>,
    pub removable: Tri,
}

/// A keyboard, touchpad or similar device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputDevice {
    pub key: DeviceKey,
    pub name: String,
    pub kind: InputKind,
    /// How it really talks to the PC: PS/2, I2C, SMBus or USB.
    pub transport: Bus,
    /// For example `SYNA7DB5`.
    pub acpi_hid: Option<String>,
    pub id: Option<HwId>,
    pub acpi_path: Option<AcpiPath>,
    /// Built into the PC.
    pub internal: Tri,
    /// A PS/2 touchpad that can also use the faster SMBus.
    pub smbus_capable: Tri,
}

hw_enum! {
    InputKind { Keyboard, Touchpad, Mouse, Trackpoint, Touchscreen } or Unknown
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeripheralDevice {
    pub key: DeviceKey,
    pub name: String,
    pub kind: PeripheralKind,
    pub bus: Bus,
    pub id: Option<HwId>,
    pub subsystem: Option<SubsystemId>,
    pub pci: Option<DeviceKey>,
    pub acpi_hid: Option<String>,
}

hw_enum! {
    PeripheralKind { CardReader, FingerprintReader } or Other
}

/// A device that the firmware describes in its ACPI tables.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpiDevice {
    pub hid: String,
    pub cids: Vec<String>,
    /// The number of this device among equal ones, such as `0` or `PCIEX`.
    pub uid: Option<String>,
    pub path: Option<AcpiPath>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChildKind, GpuFamily, GpuVendor, UsbId};

    fn key(address: &str) -> DeviceKey {
        DeviceKey::pci(address.parse().unwrap())
    }

    /// A made-up desktop with two graphics devices, a drive and a network cable.
    fn sample() -> HardwareProfile {
        let igpu = PciId::new(0x8086, 0x3e92);
        let card = PciId::new(0x1002, 0x67df);
        let nvme = key("0000:02:00.0");
        let lan = NetworkDevice {
            link: Tri::Yes,
            ..NetworkDevice::new(key("0000:00:1f.6"), NetKind::Ethernet, HwId::Pci(PciId::new(0x8086, 0x15b8)))
        };
        HardwareProfile {
            form_factor: Fact::measured(FormFactor::Desktop, "sysfs:dmi"),
            has_internal_panel: Tri::No,
            // The integrated device comes first here, against the usual order.
            gpus: vec![
                Gpu {
                    kind: Fact::measured(GpuKind::Integrated, "table"),
                    family: Fact::measured(GpuFamily::CoffeeLake, "table"),
                    ..Gpu::new(key("0000:00:02.0"), igpu)
                },
                Gpu { kind: Fact::measured(GpuKind::Discrete, "table"), ..Gpu::new(key("0000:01:00.0"), card) },
            ],
            monitors: vec![Monitor {
                gpu: Some(key("0000:01:00.0")),
                connector: Fact::measured(Connector::Hdmi, "sysfs:drm"),
                native_resolution: Fact::measured(Resolution { width: 2560, height: 1440 }, "edid"),
                ..Monitor::default()
            }],
            storage: vec![StorageController::new(nvme.clone(), StorageMode::Nvme)],
            drives: vec![Drive {
                controller: Some(nvme.clone()),
                bytes: Some(500_107_862_016),
                holds_windows: Tri::Yes,
                ..Drive::new(DeviceKey::child(&nvme, ChildKind::Drive, 0), "Example SSD 500GB")
            }],
            network: vec![lan],
            pci: vec![
                PciFunction {
                    class: Some(PciClass(0x030000)),
                    path: PciDevicePath::new(0, vec![(2, 0)]),
                    ..PciFunction::new(key("0000:00:02.0"), igpu)
                },
                PciFunction::new(key("0000:01:00.0"), card),
                PciFunction::new(key("0000:00:1f.6"), PciId::new(0x8086, 0x15b8)),
            ],
            ..HardwareProfile::default()
        }
    }

    #[test]
    fn a_profile_survives_a_round_trip() {
        let profile = sample();
        let json = serde_json::to_string_pretty(&profile).unwrap();
        assert_eq!(serde_json::from_str::<HardwareProfile>(&json).unwrap(), profile);
        assert!(json.contains(r#""hasInternalPanel": "no""#) && json.contains(r#""id": "1002-67DF""#), "{json}");
    }

    #[test]
    fn a_drive_from_an_older_file_is_not_called_unused() {
        let mut json = serde_json::to_value(sample()).unwrap();
        assert!(json["drives"][0].as_object_mut().unwrap().remove("inUse").is_some());
        assert_eq!(serde_json::from_value::<HardwareProfile>(json).unwrap().drives[0].in_use, Tri::Unknown);
    }

    #[test]
    fn an_empty_file_gives_an_unknown_pc() {
        let profile: HardwareProfile = serde_json::from_str("{}").unwrap();
        assert_eq!(profile.schema_version, 0);
        assert_eq!(profile, HardwareProfile { schema_version: 0, ..HardwareProfile::default() });
        assert!(profile.started_through_opencore.is_unknown() && profile.has_internal_panel.is_unknown());
        assert_eq!(profile.form_factor.or_unknown(), FormFactor::Unknown);
        assert_eq!(profile.firmware.boot_mode.or_unknown(), BootMode::Unknown);
    }

    #[test]
    fn graphics_roles_do_not_depend_on_the_order() {
        let mut profile = sample();
        for _ in 0..2 {
            assert_eq!(profile.integrated_gpu().unwrap().vendor(), GpuVendor::Intel);
            assert_eq!(profile.discrete_gpus().map(Gpu::vendor).collect::<Vec<_>>(), [GpuVendor::Amd]);
            profile.gpus.reverse();
        }
        // A device of unknown kind is in neither group.
        profile.gpus.iter_mut().for_each(|gpu| gpu.kind = Fact::default());
        assert!(profile.integrated_gpu().is_none() && profile.discrete_gpus().next().is_none());
    }

    #[test]
    fn broken_links_are_found() {
        let mut profile = sample();
        assert_eq!(profile.broken_keys(), []);
        profile.drives[0].controller = Some(key("0000:09:00.0"));
        profile.gpus.push(profile.gpus[0].clone());
        assert_eq!(profile.broken_keys(), [key("0000:00:02.0"), key("0000:09:00.0")]);
    }

    #[test]
    fn board_names_match_whole_words() {
        let board = |manufacturer: &str, model: &str| Board {
            system_manufacturer: Some(manufacturer.into()),
            board_model: Some(model.into()),
            ..Board::default()
        };
        assert!(board("HP", "8643").has_word("hp"));
        assert!(!board("HPE", "ProLiant").has_word("HP"));
        assert!(board("Intel", "NUC8i5BEH").has_word_start("NUC"));
        assert!(!board("Intel", "NUC8i5BEH").has_word("NUC"));
        assert!(!board("Example", "XNUC8").has_word_start("NUC"));
        assert!(!board("Example", "Board").has_word("") && !board("Größe", "é").has_word("e"));
        assert!(Board::default().is_unnamed() && !board("HP", "x").is_unnamed());
    }

    #[test]
    fn drive_sizes_are_decimal() {
        let mut drive = Drive::new(DeviceKey::imported(1), "Example");
        assert_eq!(drive.decimal_gb(), None);
        for (bytes, gb) in [(500_107_862_016, 500), (1_000_204_886_016, 1000), (u64::MAX, 18_446_744_074), (0, 0)] {
            drive.bytes = Some(bytes);
            assert_eq!(drive.decimal_gb(), Some(gb));
        }
    }

    #[test]
    fn a_parents_acpi_path_is_not_the_device() {
        let path: AcpiPath = "_SB.PCI0.RP01".parse().unwrap();
        assert_eq!(AcpiLocation { path: path.clone(), below: vec![] }.exact(), Some(&path));
        assert_eq!(AcpiLocation { path, below: vec![(0, 0)] }.exact(), None);
    }

    #[test]
    fn pci_classes_and_usb_network_devices() {
        let class = PciClass(0x0c0330);
        assert_eq!((class.base_and_sub(), class.interface()), (0x0c03, 0x30));
        let usb = NetworkDevice::new(DeviceKey::usb(1, &[2]), NetKind::Ethernet, HwId::Usb(UsbId::new(0xbda, 0x8153)));
        assert_eq!((usb.bus, usb.pci, usb.link), (Bus::Usb, None, Tri::Unknown));
    }
}
