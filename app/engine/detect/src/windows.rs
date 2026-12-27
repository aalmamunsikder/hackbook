//! Reads a PC that runs Windows 10 or 11. What is read from where: `WINDOWS.md`.
//!
//! `system` asks Windows and is as thin as possible, because nobody could try it yet. It
//! fills a [`Snapshot`]. Everything that needs thinking is in [`detect_snapshot`], which runs
//! and is tested on every system. **Nothing here has ever run on Windows.**
//!
//! A snapshot holds no serial numbers, network addresses, instance ids or names of people.

mod devices;
mod nodes;
pub mod raw;
mod storage;
#[cfg(any(windows, hackbook_check_windows))]
mod system;

use hackbook_data::HardwareData;
use hackbook_types::{
    Board, BootMode, CollectionInfo, Connector, CpuTopology, CpuVendor, Fact, Firmware, Gpu, GpuKind, HardwareProfile, Message,
    Monitor, Origin, PciId, Resolution, SecureBoot, Tri, UnknownReason,
};

use crate::cpu::{self, RawCpuid};
use crate::linux::{chipset, display_name, gpus, is_usb_host, readers, usb_controller, usb_radios};
use crate::{clean, facts, Blocks, Detection, Issue, IssueCode};
use nodes::Pci;
use raw::{Cores, Names, Partition};

/// Scans the running PC with the tables that ship with the app. Reads only, starts no other
/// program and needs no administrator rights.
///
/// `CollectionInfo::collected_at` and `app_version` stay empty for the caller.
#[cfg(any(windows, hackbook_check_windows))]
pub fn detect_windows() -> Result<Detection, crate::DetectError> {
    let data = HardwareData::bundled()?;
    Ok(detect_snapshot(&system::snapshot()?, data))
}

/// What Windows says about one PC. `None` and an empty list mean that it did not say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The processor is a 64-bit Intel or AMD, also if this program is only translated for it.
    pub is_x86_64: Option<bool>,
    /// The small repair system of Windows.
    pub is_repair_system: Option<bool>,
    pub started_with_uefi: Option<bool>,
    pub secure_boot: Option<bool>,
    pub names: Names,
    pub cpuid: Option<RawCpuid>,
    pub cores: Option<Cores>,
    /// Everything that is there now. A device comes after its parent.
    pub devices: Vec<Device>,
    /// `None` if Windows could not list them.
    pub disks: Option<Vec<Disk>>,
    pub volumes: Volumes,
    pub screens: Option<Vec<Screen>>,
}

/// One device in the tree of Windows. Of the kinds that [`may_read`] refuses, only the place in
/// the tree and `bus` are known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// Position in [`Snapshot::devices`].
    pub parent: Option<usize>,
    /// The name of the enumerator: `PCI`, `USB`, `HID`.
    pub bus: String,
    pub hardware_ids: Vec<String>,
    pub compatible_ids: Vec<String>,
    /// The setup class in lower case, without brackets.
    pub class: Option<String>,
    pub service: Option<String>,
    /// From its driver, and so often in the language of the user.
    pub name: Option<String>,
    /// What the device calls itself.
    pub product: Option<String>,
    pub location_paths: Vec<String>,
    pub bus_number: Option<u32>,
    pub address: Option<u32>,
    /// 1: never comes off while the PC runs.
    pub removal_policy: Option<u32>,
    /// 0: it works.
    pub problem: Option<u32>,
    pub memory: Vec<MemoryWindow>,
}

/// A range of memory that a PCI device uses. The address itself is not kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryWindow {
    pub bytes: u64,
    pub above_4g: bool,
}

/// One drive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Disk {
    /// Position in [`Snapshot::devices`].
    pub device: Option<usize>,
    /// The 1 of `PhysicalDrive1`.
    pub number: Option<u32>,
    pub name: Option<String>,
    pub bytes: Option<u64>,
    /// A card reader without a card.
    pub is_empty: bool,
    pub descriptor: raw::Descriptor,
    pub spins: Option<bool>,
    pub partitions: Option<Vec<Partition>>,
}

/// Which drives the running system uses, by their number. `None`: Windows did not say, or
/// did not say all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Volumes {
    /// Of the folder of Windows.
    pub windows: Option<Vec<u32>>,
    /// Of the partition that the PC started from.
    pub start: Option<Vec<u32>>,
    /// Of everything that has a letter or a folder.
    pub mounted: Option<Vec<u32>>,
}

/// One output of a graphics device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    /// Position in [`Snapshot::devices`].
    pub gpu: Option<usize>,
    /// `DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY`
    pub technology: i32,
    pub is_connected: bool,
    pub is_active: bool,
    pub name: Option<String>,
    pub resolution: Option<(u32, u32)>,
    /// The screen has said what it is. `None` if Windows did not tell.
    pub has_edid: Option<bool>,
}

/// Whether the ids and names of the devices of this kind may be read at all. The ids of
/// Bluetooth devices contain their network address, and people give names to phones, printers and
/// other things. A kind that we don't know is not read.
pub fn may_read(bus: &str) -> bool {
    let known = ["PCI", "ACPI", "USB", "HID", "HDAUDIO", "INTELAUDIO", "SCSI", "USBSTOR", "IDE", "SD", "SBP2", "UART"];
    known.iter().any(|known| bus.eq_ignore_ascii_case(known))
}

/// The ids of a device without anything private. The HID ids of some wireless keyboards contain
/// their network address, so of those only the general kind and the two USB numbers stay.
pub fn plain_ids(bus: &str, ids: Vec<String>) -> Vec<String> {
    if !bus.eq_ignore_ascii_case("HID") {
        return ids;
    }
    let short = |id: String| {
        let start = |length| id.get(..length).unwrap_or_default().to_ascii_uppercase();
        let general = "HID_DEVICE_UP:0001_U:0006".len();
        let is_general = start(14) == "HID_DEVICE_UP:" && id.len() <= general;
        let numbers = "HID\\VID_1234&PID_5678".len();
        let is_numbers = start(8) == "HID\\VID_" && start(17).ends_with("&PID_");
        if is_general { Some(id) } else { id.get(..numbers).filter(|_| is_numbers).map(str::to_owned) }
    };
    ids.into_iter().filter_map(short).collect()
}

impl Device {
    fn is_on(&self, bus: &str) -> bool {
        self.bus.eq_ignore_ascii_case(bus)
    }

    fn is_bluetooth(&self) -> bool {
        self.bus.get(..3).is_some_and(|start| start.eq_ignore_ascii_case("BTH"))
    }

    /// All ids, the most exact one first, in upper case.
    fn ids(&self) -> impl Iterator<Item = String> + '_ {
        self.hardware_ids.iter().chain(&self.compatible_ids).map(|id| id.to_ascii_uppercase())
    }

    fn has_class(&self, class: &str) -> bool {
        self.class.as_deref() == Some(class)
    }

    fn display_name(&self) -> Option<String> {
        // Words such as `Intel(R)` only make names longer.
        // An old driver may give a place instead of a text: `@oem1.inf,%name%;Example`.
        let name = self.name.as_deref()?;
        let name = if name.starts_with('@') { name.rsplit(';').next()? } else { name };
        let plain = name.replace("(R)", " ").replace("(TM)", " ").replace("(C)", " ");
        clean::name(&plain)
    }

    /// Windows has no driver for this card and only shows a plain picture.
    fn has_basic_display(&self) -> bool {
        self.service.as_deref().is_some_and(|service| service.eq_ignore_ascii_case("BasicDisplay"))
    }
}

/// The device itself and everything above it.
fn upwards(devices: &[Device], from: usize) -> impl Iterator<Item = (usize, &Device)> {
    let next = move |at: &usize| devices.get(*at)?.parent.filter(|parent| parent < at);
    std::iter::successors(Some(from), next).filter_map(|at| Some((at, devices.get(at)?)))
}

/// Works out the profile. The same snapshot always gives the same result.
pub fn detect_snapshot(snapshot: &Snapshot, data: &HardwareData) -> Detection {
    let devices = &snapshot.devices;
    let pci = Pci::new(devices, data);
    let nodes = &pci.nodes;
    let ids: Vec<PciId> = nodes.iter().map(|node| node.function.id).collect();

    let (mut gpus, strange_gpus) = gpus(nodes, data);
    for gpu in &mut gpus {
        gpu.large_bar = large_bar(gpu, pci.device_of(devices, &gpu.key));
    }
    let igpu = gpus.iter().find(|gpu| gpu.kind.or_unknown() == GpuKind::Integrated).and_then(|gpu| gpu.family.value().copied());
    let mut issues = Vec::new();
    let mut cpu = snapshot.cpuid.as_ref().map(|raw| cpu::decode(raw, igpu)).unwrap_or_default();
    // Windows on ARM translates programs, and then the processor seems to be another one.
    if snapshot.is_x86_64 == Some(false) {
        cpu.features.x86_64 = Tri::No;
    }
    let counted = topology(snapshot, cpu.vendor.or_unknown(), &mut issues);
    cpu.topology = CpuTopology { thread_numbers: cpu.topology.thread_numbers, ..counted };

    let names = &snapshot.names;
    let name = |raw: &Option<String>| raw.as_deref().and_then(clean::name);
    let mut board = Board {
        system_manufacturer: name(&names.system_manufacturer),
        system_model: name(&names.system_model),
        system_family: name(&names.system_family),
        board_manufacturer: name(&names.board_manufacturer),
        board_model: name(&names.board_model),
        ..Board::default()
    };
    board.display_name = display_name(&board, names.chassis.map(u64::from));
    // A backup power unit is on USB, and only the battery of a laptop is in ACPI.
    let is_battery = |device: &Device| device.is_on("ACPI") && devices::acpi_ids(device).iter().any(|id| id == "PNP0C0A");
    let battery = if devices.is_empty() { Tri::Unknown } else { devices.iter().any(is_battery).into() };
    let mut screens = screens(snapshot, &gpus, &pci);
    let form_factor = facts::form_factor(names.chassis, battery, screens.internal_connected, &board, cpu.segment.or_unknown());
    let form = form_factor.or_unknown();
    if facts::remove_ghosts(form, &mut screens.monitors) {
        screens.internal_connected = facts::panel_seen(&screens.monitors);
    }
    let portable = if form_factor.is_known() { form.is_portable().into() } else { Tri::Unknown };
    board.chipset = chipset(nodes, &ids, &board, &cpu, portable, data);

    // Apple puts its own number on the parts of a Mac.
    let makers: Vec<u16> = nodes.iter().filter_map(|node| node.function.subsystem).map(|id| id.vendor).collect();
    let apple_parts = if makers.len() < 3 { Tri::Unknown } else { makers.contains(&0x106b).into() };
    let (started_through_opencore, real_mac) = facts::opencore_clue(&board, &cpu, apple_parts);

    let usb_devices = nodes::usb_devices(devices, &pci, data);
    let usb = &usb_devices.list;
    let (storage, drives) = storage::scan(snapshot, &pci, data);
    let mut radios = usb_radios(usb, data);
    radios.extend(devices::other_radios(devices, radios.len()));
    let mut other = readers(nodes, usb, data);
    devices::add_fingerprint_readers(devices, &usb_devices, &mut other);

    let profile = HardwareProfile {
        collection: CollectionInfo {
            origin: Origin::LiveWindows,
            virtual_machine: clean::virtual_machine(board.system_manufacturer.as_deref(), board.system_model.as_deref()),
            windows_pe: snapshot.is_repair_system.into(),
            real_mac,
            ..CollectionInfo::default()
        },
        has_internal_panel: facts::internal_panel(form, screens.internal_connected, screens.internal_exists),
        form_factor,
        has_battery: battery,
        board,
        firmware: firmware(snapshot),
        cpu,
        monitors: screens.monitors,
        gpus,
        storage,
        drives,
        network: devices::network(devices, &pci, &usb_devices, data),
        usb: nodes.iter().filter(|node| is_usb_host(node)).map(usb_controller).collect(),
        audio: devices::audio(devices, &pci, usb, data),
        bluetooth: radios,
        input: devices::input(devices, &usb_devices, portable, data),
        other,
        acpi_devices: devices::acpi(devices),
        pci: pci.nodes.into_iter().map(|node| node.function).collect(),
        started_through_opencore,
        ..HardwareProfile::default()
    };
    for id in strange_gpus {
        let message = Message::info("detect.unknownGpuMaker").with("id", id);
        issues.push(facts::issue(IssueCode::UnknownGpuMaker, Blocks::Nothing, message));
    }
    let mut questions = Vec::new();
    facts::check(&profile, &mut issues, &mut questions);
    Detection { profile, questions, issues }
}

/// Windows lists real cores. The firmware lists them too, and if it knows more of them,
/// Windows was told to leave some out.
fn topology(snapshot: &Snapshot, vendor: CpuVendor, issues: &mut Vec<Issue>) -> CpuTopology {
    let source = "windows.cores";
    let Some(cores) = &snapshot.cores else {
        return CpuTopology::default();
    };
    let count = u16::try_from(cores.efficiency.len()).ok().filter(|count| facts::CORE_COUNTS.contains(count));
    let Some(count) = count.filter(|count| cores.threads >= *count) else {
        return CpuTopology::default();
    };
    let mut result = CpuTopology { logical_processors: Some(cores.threads), ..CpuTopology::default() };
    if snapshot.names.cores.is_some_and(|all| all > count) {
        result.logical_processors = snapshot.names.threads.filter(|threads| *threads >= cores.threads);
        result.physical_cores = Fact::unknown(UnknownReason::Conflict);
        issues.push(facts::issue(IssueCode::SomeCoresOff, Blocks::Nothing, Message::warning("detect.someCoresOff")));
        return result;
    }
    result.physical_cores = Fact::measured(count, source);
    result.packages = if cores.packages > 0 { Fact::measured(cores.packages, source) } else { Fact::default() };
    // Only Intel has two kinds of core that matter to macOS.
    let fastest = cores.efficiency.iter().max().copied().unwrap_or(0);
    let fast = cores.efficiency.iter().filter(|class| **class == fastest).count() as u16;
    if vendor == CpuVendor::Intel && fast < count {
        (result.performance_cores, result.efficiency_cores) = (Some(fast), Some(count - fast));
    }
    result
}

fn firmware(snapshot: &Snapshot) -> Firmware {
    let name = |raw: &Option<String>| raw.as_deref().and_then(clean::name);
    let boot_mode = match snapshot.started_with_uefi {
        Some(true) => Fact::measured(BootMode::Uefi, "windows.firmwareType"),
        Some(false) => Fact::measured(BootMode::Legacy, "windows.firmwareType"),
        None => Fact::unknown(UnknownReason::ReadFailed),
    };
    let windows: Vec<_> = snapshot.devices.iter().filter(|device| device.is_on("PCI")).flat_map(|device| &device.memory).collect();
    Firmware {
        vendor: name(&snapshot.names.bios_vendor),
        version: name(&snapshot.names.bios_version),
        release_date: snapshot.names.bios_date.as_deref().and_then(clean::date),
        secure_boot: match (boot_mode.or_unknown(), snapshot.secure_boot) {
            (BootMode::Legacy, _) => Fact::inferred(SecureBoot::NotSupported, "legacy start"),
            (BootMode::Uefi, Some(true)) => Fact::measured(SecureBoot::Enabled, "windows.secureBoot"),
            (BootMode::Uefi, Some(false)) => Fact::measured(SecureBoot::Disabled, "windows.secureBoot"),
            _ => Fact::unknown(UnknownReason::ReadFailed),
        },
        // Windows only starts from UEFI firmware of its own width, and we need a 64-bit one.
        uefi_bitness: match (boot_mode.or_unknown(), snapshot.is_x86_64) {
            (BootMode::Uefi, Some(true)) => Fact::inferred(64, "64-bit Windows"),
            _ => Fact::default(),
        },
        boot_mode,
        memory_above_4g_seen: if windows.is_empty() { Tri::Unknown } else { windows.iter().any(|window| window.above_4g).into() },
        // It is in the tables, and those are read elsewhere: `hackbook_acpi::deep_sleep`.
        deep_sleep: Fact::default(),
    }
}

/// Resizable BAR is in use when a memory window is larger than the usual 256 MiB.
fn large_bar(gpu: &Gpu, device: Option<&Device>) -> Fact<bool> {
    match device.map(|device| device.memory.as_slice()) {
        None | Some([]) => Fact::default(),
        _ if gpu.kind.or_unknown() != GpuKind::Discrete => Fact::default(),
        Some(windows) => Fact::measured(windows.iter().any(|window| window.bytes > 256 << 20), "windows.resources"),
    }
}

// ---- screens ------------------------------------------------------------

struct Screens {
    monitors: Vec<Monitor>,
    internal_connected: Tri,
    internal_exists: Tri,
}

fn screens(snapshot: &Snapshot, gpus: &[Gpu], pci: &Pci) -> Screens {
    let mut found: Vec<(Option<usize>, Monitor)> = Vec::new();
    let (mut exists, mut connected) = (false, false);
    let mut seen = vec![false; gpus.len()];
    for screen in snapshot.screens.iter().flatten() {
        let Some((kind, internal)) = connector(screen.technology) else {
            continue;
        };
        let device = screen.gpu.and_then(|at| snapshot.devices.get(at));
        let key = screen.gpu.and_then(|at| pci.node_of(at)).map(|node| &node.function.key);
        let gpu = gpus.iter().position(|gpu| Some(&gpu.key) == key);
        // Without a real driver, Windows does not know where the picture goes. Then the person
        // is asked, as on Linux.
        if device.is_some_and(Device::has_basic_display) {
            continue;
        }
        if let Some(seen) = gpu.and_then(|gpu| seen.get_mut(gpu)) {
            *seen = true;
        }
        exists |= internal;
        if !screen.is_connected {
            continue;
        }
        connected |= internal;
        let usual = if internal { "Built-in screen" } else { "Screen" };
        found.push((gpu, Monitor {
            name: screen.name.as_deref().and_then(clean::name).unwrap_or_else(|| usual.to_owned()),
            gpu: gpu.and_then(|at| gpus.get(at)).map(|gpu| gpu.key.clone()),
            connector: Fact::measured(kind, if internal && screen.has_edid == Some(false) { "windows.displayConfig.noEdid" } else { "windows.displayConfig" }),
            internal_panel: internal.into(),
            native_resolution: match screen.resolution {
                Some((width, height)) if width > 0 && height > 0 => Fact::measured(Resolution { width, height }, "windows.displayConfig"),
                _ => Fact::default(),
            },
            active: screen.is_active.into(),
        }));
    }
    let complete = !gpus.is_empty() && seen.iter().all(|seen| *seen);
    // Only a list with an unused output shows that Windows names those too. Otherwise the
    // screen of a laptop with a closed lid could be missing.
    let names_unused = snapshot.screens.iter().flatten().any(|screen| !screen.is_connected);
    let answer = |seen: bool, sure: bool| if seen { Tri::Yes } else if sure { Tri::No } else { Tri::Unknown };
    found.sort_by_key(|(gpu, _)| (gpu.is_none(), *gpu));
    Screens {
        monitors: found.into_iter().map(|(_, monitor)| monitor).collect(),
        internal_connected: answer(connected, complete),
        internal_exists: answer(exists, complete && names_unused),
    }
}

/// The connector, and whether it leads to a built-in screen. `None` for outputs that are not
/// real, such as a screen on the network.
fn connector(technology: i32) -> Option<(Connector, bool)> {
    Some(match technology {
        0 => (Connector::Vga, false),
        4 => (Connector::Dvi, false),
        5 => (Connector::Hdmi, false),
        6 => (Connector::Lvds, true),
        10 | 18 => (Connector::DisplayPort, false),
        11 => (Connector::EmbeddedDisplayPort, true),
        13 => (Connector::InternalOther, true),
        15..=17 => return None,
        // The highest bit means "built in".
        other if other != -1 && other < 0 => (Connector::InternalOther, true),
        _ => (Connector::Other, false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_with_names_of_people_are_not_read() {
        for bus in ["PCI", "acpi", "USB", "HID", "HDAUDIO", "USBSTOR", "SCSI"] {
            assert!(may_read(bus), "{bus}");
        }
        for bus in ["BTHENUM", "BTHLE", "BTHLEDevice", "BTH", "SWD", "ROOT", "WpdBusEnumRoot", "PRINTENUM", "STORAGE", "DISPLAY", ""] {
            assert!(!may_read(bus), "{bus}");
        }
    }

    #[test]
    fn ids_without_network_addresses() {
        let ids = |bus, ids: &[&str]| plain_ids(bus, ids.iter().map(|id| (*id).to_owned()).collect());
        let wireless = [
            r"HID\{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID&021234_PID&5678_REV&0100_SECRETMAC",
            r"HID\VID_1234&PID_5678&SECRETMAC",
            "HID_DEVICE_UP:0001_U:0006",
            "HID_DEVICE_UP:0001_U:0006_SECRETMAC",
            "HID_DEVICE",
        ];
        assert_eq!(ids("HID", &wireless), [r"HID\VID_1234&PID_5678", "HID_DEVICE_UP:0001_U:0006"]);
        assert_eq!(ids("PCI", &[r"PCI\VEN_8086&DEV_A348"]), [r"PCI\VEN_8086&DEV_A348"]);
    }

    #[test]
    fn outputs() {
        assert_eq!(connector(5), Some((Connector::Hdmi, false)));
        assert_eq!(connector(i32::MIN), Some((Connector::InternalOther, true)));
        assert_eq!(connector(-1), Some((Connector::Other, false)));
        assert_eq!(connector(16), None);
    }

    #[test]
    fn a_broken_tree_ends() {
        let device = |parent| Device { parent, ..Device::default() };
        let devices = [device(Some(1)), device(Some(0)), device(Some(9)), device(Some(1))];
        assert_eq!(upwards(&devices, 3).map(|(at, _)| at).collect::<Vec<_>>(), [3, 1, 0]);
        assert_eq!(upwards(&devices, 2).count(), 1);
        assert_eq!(upwards(&devices, 7).count(), 0);
    }
}
