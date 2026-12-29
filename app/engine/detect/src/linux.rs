//! Reads a Linux system from its `/sys` and `/proc` folders.

mod devices;
mod pci;
mod storage;
mod system;
mod tree;
mod unplug;

use std::path::Path;

use hackbook_data::HardwareData;
use hackbook_types::{CollectionInfo, Fact, GpuKind, HardwareProfile, Message, Origin, PciId, Tri};

use crate::{facts, Blocks, DetectError, Detection, IssueCode};
use tree::Tree;

// The report import and the Windows scan ask the same questions.
pub(crate) use devices::{
    codec_role, is_hid, is_usb_host, is_usb_wifi, other_radio, pci_net_kind, readers, usb_controller, usb_radios, usb_sound, UsbDevice,
};
pub(crate) use pci::{maker_name, Node};
pub(crate) use storage::{behind_vmd_or_raid, linux_in, mode, start_area_in, windows_in, Part, EFI, JOINED};
pub(crate) use system::{chipset, display_name, gpus};
pub(crate) use tree::natural;
pub(crate) use unplug::is_thunderbolt;

/// Scans a Linux system with the tables that ship with the app.
///
/// `root` is `/` for the running PC. A test passes a folder with a made-up tree. The
/// scan reads only below `root`: `sys`, `proc/cpuinfo`, `proc/self/mountinfo`,
/// `proc/swaps`, `proc/asound`, and a few named values from `run/udev/data`, where the system keeps
/// device names and partition types that everybody may read. Links are followed inside
/// `root`, also absolute ones. The same tree always gives the same result. Only for `/`
/// itself, the CPUID instruction of the processor is asked as well.
/// `CollectionInfo::collected_at` and `app_version` stay empty for the caller.
///
/// Never read: serial numbers, `product_uuid`, `address` of network devices, host and
/// user names. ACPI tables need administrator rights and are not part of this scan, so
/// `started_through_opencore` can become `Yes` or stay `Unknown`, but never `No`.
pub fn detect_linux(root: &Path) -> Result<Detection, DetectError> {
    detect_linux_with(root, HardwareData::bundled()?)
}

/// Like [`detect_linux`], with other tables. For tests.
pub fn detect_linux_with(root: &Path, data: &HardwareData) -> Result<Detection, DetectError> {
    let tree = Tree::new(root);
    if tree.list("sys").is_empty() {
        return Err(DetectError::NotALinuxTree { missing: "sys" });
    }
    let (nodes, unplug) = pci::scan(&tree, data);
    let ids: Vec<PciId> = nodes.iter().map(|node| node.function.id).collect();

    let (mut gpus, strange_gpus) = system::gpus(&nodes, data);
    system::hdmi_ports(&tree, &mut gpus);
    let igpu = gpus.iter().find(|gpu| gpu.kind.or_unknown() == GpuKind::Integrated).and_then(|gpu| gpu.family.value().copied());
    let mut issues = Vec::new();
    let cpu = system::cpu(&tree, root, igpu, &mut issues);
    let mut board = system::board(&tree);
    let mut screens = system::screens(&tree, &gpus);
    let battery = system::battery(&tree);
    let chassis = tree.number("sys/class/dmi/id/chassis_type").and_then(|value| u8::try_from(value).ok());
    let form_factor = facts::form_factor(chassis, battery, screens.internal_connected, &board, cpu.segment.or_unknown());
    let form = form_factor.or_unknown();
    if facts::remove_ghosts(form, &mut screens.monitors) {
        screens.internal_connected = facts::panel_seen(&screens.monitors);
    }
    let portable = if form_factor.is_known() { form.is_portable().into() } else { Tri::Unknown };
    board.chipset = system::chipset(&nodes, &ids, &board, &cpu, portable, data);

    // Apple puts its own number on the parts of a Mac.
    let makers: Vec<u16> = nodes.iter().filter_map(|node| node.function.subsystem).map(|id| id.vendor).collect();
    let apple_parts = if makers.len() < 3 { Tri::Unknown } else { makers.contains(&0x106b).into() };
    let (started_through_opencore, real_mac) = facts::opencore_clue(&board, &cpu, apple_parts);

    let usb_devices = devices::usb_devices(&tree, &unplug);
    let usb = devices::usb_controllers(&tree, &nodes);
    let (storage, drives) = storage::scan(&tree, &nodes, data);
    let bars: Vec<_> = nodes.iter().flat_map(|node| &node.function.bars).collect();
    let mut firmware = system::firmware(&tree);
    firmware.memory_above_4g_seen = if bars.is_empty() { Tri::Unknown } else { bars.iter().any(|bar| bar.above_4g).into() };

    let profile = HardwareProfile {
        collection: CollectionInfo {
            origin: Origin::LiveLinux,
            virtual_machine: crate::clean::virtual_machine(board.system_manufacturer.as_deref(), board.system_model.as_deref()),
            windows_pe: Tri::No,
            real_mac,
            ..CollectionInfo::default()
        },
        has_internal_panel: facts::internal_panel(form, screens.internal_connected, screens.internal_exists),
        form_factor,
        has_battery: battery,
        board,
        firmware,
        cpu,
        monitors: screens.monitors,
        gpus,
        storage,
        drives,
        network: devices::network(&tree, &nodes, &usb_devices, data),
        usb,
        audio: devices::audio(&tree, &nodes, &usb_devices),
        bluetooth: devices::bluetooth(&tree, &usb_devices, data),
        input: devices::input(&tree, &usb_devices, portable, data),
        other: devices::readers(&nodes, &usb_devices, data),
        acpi_devices: devices::acpi(&tree),
        pci: nodes.into_iter().map(|node| node.function).collect(),
        started_through_opencore,
        ..HardwareProfile::default()
    };
    for id in strange_gpus {
        let message = Message::info("detect.unknownGpuMaker").with("id", id);
        issues.push(facts::issue(IssueCode::UnknownGpuMaker, Blocks::Nothing, message));
    }
    let mut questions = Vec::new();
    facts::check(&profile, &mut issues, &mut questions);
    Ok(Detection { profile, questions, issues })
}

/// Yes, no or unknown from a sysfs switch that holds `1` or `0`.
fn switch(tree: &Tree, path: &str) -> Tri {
    tree.number(path).map(|value| value != 0).into()
}

/// A fact that the scan could not find out, because the system does not offer it.
fn not_exposed<T>() -> Fact<T> {
    Fact::default()
}
