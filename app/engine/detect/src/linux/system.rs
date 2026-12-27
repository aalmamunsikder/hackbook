//! Processor, board, firmware, graphics devices and screens.

use std::collections::BTreeSet;
use std::path::Path;

use hackbook_data::HardwareData;
use hackbook_types::{
    Board, BootMode, Chipset, Connector, CpuInfo, CpuTopology, CpuVendor, DeepSleep, Fact, Firmware, Gpu, GpuFamily, GpuKind,
    GpuVendor, Message, Monitor, PciId, Resolution, SecureBoot, Tri, UnknownReason, VideoPort,
};

use super::pci::{nearest_function, Node};
use super::tree::{natural, Tree};
use crate::cpu::{decode, decode_cpuinfo, RawCpuid};
use crate::{clean, edid, facts, Blocks, Issue, IssueCode};

// ---- processor ----------------------------------------------------------

pub(super) fn cpu(tree: &Tree, root: &Path, igpu: Option<GpuFamily>, issues: &mut Vec<Issue>) -> CpuInfo {
    let text = tree.long_text("proc/cpuinfo").unwrap_or_default();
    let mut cpu = match live_cpuid(root) {
        Some(raw) => decode(&raw, igpu),
        None => decode_cpuinfo(&text, igpu),
    };
    // ARM systems have no maker line that we know, but they name themselves like this.
    if text.contains("CPU implementer") {
        cpu.features.x86_64 = Tri::No;
    }
    cpu.topology = CpuTopology { thread_numbers: cpu.topology.thread_numbers, ..topology(tree, issues) };
    cpu
}

/// Asks the processor itself, but only when the scan is about the running PC.
fn live_cpuid(root: &Path) -> Option<RawCpuid> {
    if root.canonicalize().ok()? != Path::new("/") {
        return None;
    }
    crate::cpu::ask_processor()
}

/// Real cores are counted by package, die and core number. The lines of
/// `/proc/cpuinfo` are threads and are never counted.
fn topology(tree: &Tree, issues: &mut Vec<Issue>) -> CpuTopology {
    let dir = "sys/devices/system/cpu";
    let list = |file: &str| tree.text(&format!("{dir}/{file}")).and_then(|text| cpu_list(&text));
    let (Some(present), Some(online)) = (list("present"), list("online")) else {
        return CpuTopology::default();
    };
    let cores = |threads: &BTreeSet<u16>| -> Option<BTreeSet<(i64, i64, i64)>> {
        let read = |thread: &u16| {
            // A number is -1 when the firmware does not tell. That is no number to count by.
            // Old kernels have no die number, and then there is one die.
            let value = |file: &str| tree.text(&format!("{dir}/cpu{thread}/topology/{file}"))?.parse().ok().filter(|number: &i64| *number >= 0);
            Some((value("physical_package_id")?, value("die_id").unwrap_or(0), value("core_id")?))
        };
        threads.iter().map(read).collect()
    };
    let mut result = CpuTopology { logical_processors: u16::try_from(present.len()).ok(), ..CpuTopology::default() };
    let Some(all) = cores(&online).filter(|cores| !cores.is_empty()) else {
        return result;
    };
    // With SMT switched off, only the second thread of every core is missing.
    let no_smt = matches!(tree.text(&format!("{dir}/smt/control")).as_deref(), Some("off" | "forceoff"));
    if online == present || (no_smt && present.len() == online.len() * 2) {
        result.physical_cores = Fact::measured(all.len() as u16, "sysfs.topology");
        let packages: BTreeSet<i64> = all.iter().map(|core| core.0).collect();
        result.packages = Fact::measured(packages.len() as u16, "sysfs.topology");
        // Only processors with two kinds of core have these folders.
        let kind = |name: &str| cpu_list(&tree.text(&format!("sys/devices/{name}/cpus"))?).and_then(|list| cores(&list));
        if let (Some(fast), Some(small)) = (kind("cpu_core"), kind("cpu_atom")) {
            if !fast.is_empty() && !small.is_empty() && fast.len() + small.len() == all.len() {
                result.performance_cores = u16::try_from(fast.len()).ok();
                result.efficiency_cores = u16::try_from(small.len()).ok();
            }
        }
    } else {
        // Nobody can tell whether whole cores or only threads are missing.
        result.physical_cores = Fact::unknown(UnknownReason::Conflict);
        issues.push(facts::issue(IssueCode::SomeCoresOff, Blocks::Nothing, Message::warning("detect.someCoresOff")));
    }
    result
}

/// `0-3,8` to its numbers.
fn cpu_list(text: &str) -> Option<BTreeSet<u16>> {
    let mut numbers = BTreeSet::new();
    for part in text.split(',') {
        let (from, to) = part.trim().split_once('-').unwrap_or((part.trim(), part.trim()));
        let (from, to) = (from.parse::<u16>().ok()?, to.parse::<u16>().ok()?);
        // Linux itself stops at 8192.
        if to >= 8192 {
            return None;
        }
        numbers.extend(from..=to);
    }
    Some(numbers)
}

// ---- board and firmware -------------------------------------------------

fn dmi(tree: &Tree, file: &str) -> Option<String> {
    clean::name(&tree.text(&format!("sys/class/dmi/id/{file}"))?)
}

pub(super) fn board(tree: &Tree) -> Board {
    let mut board = Board {
        system_manufacturer: dmi(tree, "sys_vendor"),
        system_model: dmi(tree, "product_name"),
        system_family: dmi(tree, "product_family"),
        board_manufacturer: dmi(tree, "board_vendor"),
        board_model: dmi(tree, "board_name"),
        ..Board::default()
    };
    board.display_name = display_name(&board, tree.number("sys/class/dmi/id/chassis_type"));
    board
}

/// A PC from a shop is known by its own name, a self-made one by its motherboard.
pub(crate) fn display_name(board: &Board, chassis: Option<u64>) -> String {
    let from_shop = ["Dell", "HP", "Hewlett-Packard", "Lenovo", "Acer", "Fujitsu", "Medion"].iter().any(|maker| board.has_word(maker));
    let self_made = matches!(chassis, Some(3..=7)) && !from_shop;
    // Lenovo puts a number such as `20XW` where others put the name.
    let is_number = |model: &str| model.len() >= 4 && !model.contains(' ') && model.starts_with(|c: char| c.is_ascii_digit());
    let family = board.system_family.as_deref().filter(|_| board.has_word("Lenovo"));
    let model = match board.system_model.as_deref() {
        Some(model) if is_number(model) => family.or(Some(model)),
        model => model,
    };
    let system = (board.system_manufacturer.as_deref(), model);
    let own = (board.board_manufacturer.as_deref(), board.board_model.as_deref());
    let (first, second) = if self_made || system.1.is_none() { (own, system) } else { (system, own) };
    let (maker, model) = if first.1.is_some() { first } else { second };
    clean::maker_and_model(maker, model)
}

pub(super) fn firmware(tree: &Tree) -> Firmware {
    let boot_mode = if tree.exists("sys/firmware/efi") {
        Fact::measured(BootMode::Uefi, "sysfs.efi")
    } else if tree.exists("sys/firmware") {
        Fact::measured(BootMode::Legacy, "sysfs.efi")
    } else {
        Fact::unknown(UnknownReason::ReadFailed)
    };
    // Four bytes of flags, then the value.
    let variable = "sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c";
    let secure_boot = match (boot_mode.or_unknown(), tree.bytes(variable, 16).as_deref()) {
        (BootMode::Legacy, _) => Fact::inferred(SecureBoot::NotSupported, "legacy start"),
        (BootMode::Uefi, Some([_, _, _, _, 1])) => Fact::measured(SecureBoot::Enabled, "efivars"),
        (BootMode::Uefi, Some([_, _, _, _, 0])) => Fact::measured(SecureBoot::Disabled, "efivars"),
        _ => Fact::unknown(UnknownReason::ReadFailed),
    };
    Firmware {
        vendor: dmi(tree, "bios_vendor"),
        version: dmi(tree, "bios_version"),
        release_date: tree.text("sys/class/dmi/id/bios_date").and_then(|date| clean::date(&date)),
        boot_mode,
        secure_boot,
        uefi_bitness: match tree.number("sys/firmware/efi/fw_platform_size") {
            Some(64) => Fact::measured(64, "sysfs.efi"),
            Some(32) => Fact::measured(32, "sysfs.efi"),
            _ => super::not_exposed(),
        },
        memory_above_4g_seen: Tri::Unknown,
        deep_sleep: deep_sleep(tree),
    }
}

/// Linux lists `deep` here only if the firmware offers S3 now. Its tables can't be read without a password, so this is all
/// that can be known on the check page. `s2idle` alone means that there is none, or that a setting of the BIOS hides it.
/// Source: Documentation/admin-guide/pm/sleep-states.rst of Linux about `/sys/power/mem_sleep` ("a list of strings
/// representing supported system suspend variants"), and `acpi_sleep_suspend_setup` in drivers/acpi/sleep.c.
///
/// If both are there, the chosen one says nothing: the person can have changed it. Without ACPI there is no word about the
/// firmware.
fn deep_sleep(tree: &Tree) -> Fact<DeepSleep> {
    let Some(modes) = tree.text("sys/power/mem_sleep").filter(|_| tree.exists("sys/firmware/acpi")) else { return super::not_exposed() };
    let mut modes = modes.split_whitespace().map(|mode| mode.trim_matches(['[', ']'])).collect::<Vec<_>>();
    modes.sort_unstable();
    match modes.as_slice() {
        ["s2idle"] => Fact::measured(DeepSleep::NotFound, "sysfs.memSleep"),
        modes if modes.contains(&"deep") => Fact::measured(DeepSleep::Found, "sysfs.memSleep"),
        _ => super::not_exposed(),
    }
}

/// A battery of the PC itself. Mice and backup power units have batteries too.
pub(super) fn battery(tree: &Tree) -> Tri {
    let dir = "sys/class/power_supply";
    if !tree.exists(dir) {
        return Tri::Unknown;
    }
    let text = |name: &str, file: &str| tree.text(&format!("{dir}/{name}/{file}"));
    let is_ours = |name: &String| text(name, "type").as_deref() == Some("Battery") && text(name, "scope").as_deref() != Some("Device");
    tree.list(dir).iter().any(is_ours).into()
}

pub(crate) fn chipset(nodes: &[Node], ids: &[PciId], board: &Board, cpu: &CpuInfo, portable: Tri, data: &HardwareData) -> Fact<Chipset> {
    let bridges = || nodes.iter().filter(|node| node.class() == 0x0601 && node.function.id.vendor == 0x8086);
    let usual_place = |node: &&Node| (node.address.device, node.address.function) == (0x1f, 0);
    match cpu.vendor.or_unknown() {
        CpuVendor::Intel => {
            let bridge = bridges().find(usual_place).or_else(|| bridges().next()).map(|node| node.function.id);
            facts::intel_chipset(bridge, ids, data, cpu.generation())
        }
        CpuVendor::Amd => facts::amd_chipset(board, ids, data, cpu.generation(), portable),
        CpuVendor::Other => super::not_exposed(),
    }
}

// ---- graphics -----------------------------------------------------------

/// All graphics devices in a fixed order, and the ids of those whose maker we do not know.
pub(crate) fn gpus(nodes: &[Node], data: &HardwareData) -> (Vec<Gpu>, Vec<PciId>) {
    let mut strange = Vec::new();
    let mut found: Vec<(&Node, Gpu)> = Vec::new();
    for node in nodes.iter().filter(|node| matches!(node.class(), 0x0300 | 0x0302 | 0x0380)) {
        if GpuVendor::from_pci_vendor(node.function.id.vendor) == GpuVendor::Other {
            strange.push(node.function.id);
            continue;
        }
        // Old cards have a second function that is only the other half of the same card.
        let same_card = |(first, _): &(&Node, Gpu)| {
            node.address.function > 0
                && (first.address.segment, first.address.bus, first.address.device)
                    == (node.address.segment, node.address.bus, node.address.device)
        };
        if found.iter().any(same_card) {
            continue;
        }
        let mut gpu = Gpu::new(node.function.key.clone(), node.function.id);
        facts::name_gpu(&mut gpu, data, on_processor(node, nodes));
        gpu.name = card_name(&node.function.name);
        gpu.subsystem = node.function.subsystem;
        gpu.large_bar = large_bar(node, gpu.kind.or_unknown());
        gpu.boot_display = node.boot_display;
        found.push((node, gpu));
    }
    found.sort_by_key(|(node, gpu)| (facts::gpu_rank(gpu), node.function.path.is_none(), node.function.path.clone(), node.address));
    (found.into_iter().map(|(_, gpu)| gpu).collect(), strange)
}

/// Intel graphics always sit at 00:02.0. AMD puts them on a bus together with other
/// parts of the processor.
fn on_processor(node: &Node, nodes: &[Node]) -> Tri {
    let place = |node: &Node| (node.address.segment, node.address.bus);
    let yes = match node.function.id.vendor {
        0x8086 => place(node) == (0, 0) && (node.address.device, node.address.function) == (2, 0),
        0x1002 => nodes.iter().any(|other| {
            place(other) == place(node) && other.function.id.vendor == 0x1022 && matches!(other.class(), 0x1080 | 0x0c03)
        }),
        _ => false,
    };
    if yes { Tri::Yes } else { Tri::Unknown }
}

/// `AMD Navi 23 [Radeon RX 6600]` to `AMD Radeon RX 6600`: people know the name on the box.
fn card_name(name: &str) -> String {
    let inner = name.strip_suffix(']').and_then(|name| name.rsplit_once('['));
    match (name.split_once(' '), inner) {
        (Some((maker, _)), Some((_, product))) if !product.trim().is_empty() => clean::maker_and_model(Some(maker), Some(product)),
        _ => name.to_owned(),
    }
}

/// Resizable BAR is in use when a memory window is larger than the usual 256 MiB.
fn large_bar(node: &Node, kind: GpuKind) -> Fact<bool> {
    let windows: Vec<u64> = node.function.bars.iter().filter(|bar| bar.prefetchable).map(|bar| bar.bytes).collect();
    if kind != GpuKind::Discrete || windows.is_empty() {
        return super::not_exposed();
    }
    Fact::measured(windows.iter().any(|bytes| *bytes > 256 << 20), "sysfs.resource")
}

// ---- screens ------------------------------------------------------------

pub(super) struct Screens {
    pub monitors: Vec<Monitor>,
    /// A built-in screen is connected. Unknown if no graphics driver says anything.
    pub internal_connected: Tri,
    /// There is a connector for one, used or not.
    pub internal_exists: Tri,
}

/// Card and kind of a connector: `card1-HDMI-A-1` is `card1` and `HDMI-A`. The number at the end is left out.
fn parts(name: &str) -> Option<(&str, &str)> {
    let (card, rest) = name.strip_prefix("card")?.split_once('-')?;
    let (kind, _) = rest.rsplit_once('-').filter(|_| card.bytes().all(|b| b.is_ascii_digit()))?;
    Some((card, kind))
}

/// The graphics device that a connector belongs to.
fn owner(tree: &Tree, name: &str, card: &str, gpus: &[Gpu]) -> Option<usize> {
    let address = tree.real(&format!("sys/class/drm/{name}")).as_deref().and_then(nearest_function);
    let address = address.or_else(|| nearest_function(&tree.real(&format!("sys/class/drm/card{card}/device"))?));
    let key = address.map(hackbook_types::DeviceKey::pci)?;
    gpus.iter().position(|gpu| gpu.key == key)
}

/// Asks the data wire of every HDMI connector for its port. Empty sockets have one too.
pub(super) fn hdmi_ports(tree: &Tree, gpus: &mut [Gpu]) {
    let (mut hdmi, mut shared) = (BTreeSet::new(), BTreeSet::new());
    for name in tree.list("sys/class/drm") {
        let Some((card, kind)) = parts(&name).filter(|(_, kind)| matches!(*kind, "HDMI-A" | "HDMI-B" | "DP")) else { continue };
        let Some(at) = owner(tree, &name, card, gpus) else { continue };
        let wire = tree.text(&format!("sys/class/drm/{name}/ddc/name")).unwrap_or_default();
        if kind != "DP" {
            hdmi.extend(wire.strip_prefix("i915 gmbus ").map(|wire| (at, video_port(wire.strip_prefix("dp").unwrap_or(wire)))));
            continue;
        }
        // `AUX B/DDI B/PHY B`. A DisplayPort socket that can do both also has a connector of each kind. Older
        // kernels don't name the port, and then every port may be such a one.
        let ports: Vec<_> = wire.split(['/', ' ']).map(video_port).filter(|port| *port != VideoPort::Unknown).collect();
        shared.extend(if ports.is_empty() { VideoPort::ALL.to_vec() } else { ports }.into_iter().map(|port| (at, port)));
    }
    for (at, port) in hdmi.difference(&shared).filter(|(_, port)| *port != VideoPort::Unknown) {
        if let Some(gpu) = gpus.get_mut(*at).filter(|gpu| gpu.vendor() == GpuVendor::Intel) {
            gpu.hdmi_ports.push(*port);
        }
    }
}

fn video_port(name: &str) -> VideoPort {
    use VideoPort as P;
    match name.to_ascii_lowercase().as_str() {
        "a" => P::A,
        "b" => P::B,
        "c" => P::C,
        "d" => P::D,
        "e" => P::E,
        "tc1" => P::Tc1,
        "tc2" => P::Tc2,
        "tc3" => P::Tc3,
        "tc4" => P::Tc4,
        "tc5" => P::Tc5,
        "tc6" => P::Tc6,
        _ => P::Unknown,
    }
}

pub(super) fn screens(tree: &Tree, gpus: &[Gpu]) -> Screens {
    let mut found: Vec<(Option<usize>, String, Monitor)> = Vec::new();
    let (mut exists, mut connected) = (false, false);
    let mut cards_with_connectors = BTreeSet::new();
    for name in tree.list("sys/class/drm") {
        let Some((card, kind)) = parts(&name) else {
            continue;
        };
        let Some((connector, internal)) = connector(kind) else {
            continue;
        };
        let dir = format!("sys/class/drm/{name}");
        let gpu = owner(tree, &name, card, gpus);
        cards_with_connectors.extend(gpu);
        exists |= internal;
        if tree.text(&format!("{dir}/status")).as_deref() != Some("connected") {
            continue;
        }
        connected |= internal;
        let edid = tree.bytes(&format!("{dir}/edid"), 32 << 10).and_then(|bytes| edid::parse(&bytes));
        let source = if internal && edid.is_none() { concat!("sysfs.drm", ".noEdid") } else { "sysfs.drm" };
        let edid = edid.unwrap_or_default();
        let resolution = match edid.resolution {
            Some(resolution) => Fact::measured(resolution, "edid"),
            None => first_mode(tree, &dir).map_or(super::not_exposed(), |mode| Fact::measured(mode, "sysfs.modes")),
        };
        let monitor = Monitor {
            name: edid.name.unwrap_or_else(|| if internal { "Built-in screen" } else { "Screen" }.to_owned()),
            gpu: gpu.and_then(|index| gpus.get(index)).map(|gpu| gpu.key.clone()),
            connector: Fact::measured(connector, source),
            internal_panel: internal.into(),
            native_resolution: resolution,
            active: match tree.text(&format!("{dir}/enabled")).as_deref() {
                Some("enabled") => Tri::Yes,
                Some("disabled") => Tri::No,
                _ => Tri::Unknown,
            },
        };
        found.push((gpu, natural(&name), monitor));
    }
    // A card without a driver shows no connectors, so then a missing screen proves nothing.
    let complete = !gpus.is_empty() && cards_with_connectors.len() == gpus.len();
    let answer = |seen: bool| if seen { Tri::Yes } else if complete { Tri::No } else { Tri::Unknown };
    found.sort_by(|a, b| (a.0.is_none(), a.0, &a.1).cmp(&(b.0.is_none(), b.0, &b.1)));
    Screens {
        monitors: found.into_iter().map(|(_, _, monitor)| monitor).collect(),
        internal_connected: answer(connected),
        internal_exists: answer(exists),
    }
}

/// The kernel's name of a connector, and whether it leads to a built-in screen.
/// `None` for outputs that are not real.
fn connector(kind: &str) -> Option<(Connector, bool)> {
    Some(match kind {
        "VGA" => (Connector::Vga, false),
        "DVI-I" | "DVI-D" | "DVI-A" => (Connector::Dvi, false),
        "HDMI-A" | "HDMI-B" => (Connector::Hdmi, false),
        "DP" => (Connector::DisplayPort, false),
        "eDP" => (Connector::EmbeddedDisplayPort, true),
        "LVDS" => (Connector::Lvds, true),
        "DSI" => (Connector::InternalOther, true),
        "Virtual" | "Writeback" => return None,
        _ => (Connector::Other, false),
    })
}

/// The first line of `modes` is the one that the screen prefers.
fn first_mode(tree: &Tree, dir: &str) -> Option<Resolution> {
    let text = tree.text(&format!("{dir}/modes"))?;
    let (width, height) = text.lines().next()?.split_once('x')?;
    let height = height.trim_end_matches(|c: char| !c.is_ascii_digit());
    let resolution = Resolution { width: width.parse().ok()?, height: height.parse().ok()? };
    (resolution.width > 0 && resolution.height > 0).then_some(resolution)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_processors() {
        assert_eq!(cpu_list("0-3,8").unwrap().into_iter().collect::<Vec<_>>(), [0, 1, 2, 3, 8]);
        for bad in ["", "a", "3-", "0-99999", "0-65535", "-1"] {
            assert_eq!(cpu_list(bad), None, "{bad}");
        }
        assert!(cpu_list("5-2").unwrap().is_empty());
    }

    #[test]
    fn cards_get_the_name_on_the_box() {
        assert_eq!(card_name("AMD Navi 23 [Radeon RX 6600/6600 XT]"), "AMD Radeon RX 6600/6600 XT");
        assert_eq!(card_name("Intel Iris Plus Graphics G7"), "Intel Iris Plus Graphics G7");
        assert_eq!(card_name("AMD x []"), "AMD x []");
    }

    #[test]
    fn display_names() {
        let board = |system: (&str, &str, &str), own: (&str, &str)| {
            let some = |text: &str| (!text.is_empty()).then(|| text.to_owned());
            Board {
                system_manufacturer: some(system.0),
                system_model: some(system.1),
                system_family: some(system.2),
                board_manufacturer: some(own.0),
                board_model: some(own.1),
                ..Board::default()
            }
        };
        let laptop = board(("LENOVO", "20XWCTO1WW", "ThinkPad X1 Carbon Gen 9"), ("LENOVO", "20XWCTO1WW"));
        assert_eq!(display_name(&laptop, Some(10)), "Lenovo ThinkPad X1 Carbon Gen 9");
        let desktop = board(("", "", ""), ("ASRock", "B550M Pro4"));
        assert_eq!(display_name(&desktop, Some(3)), "ASRock B550M Pro4");
        let numbered = board(("Micro-Star International Co., Ltd.", "MS-7C02", ""), ("Micro-Star International Co., Ltd.", "B450 TOMAHAWK"));
        assert_eq!(display_name(&numbered, Some(3)), "MSI B450 TOMAHAWK");
        let office = board(("Dell Inc.", "OptiPlex 7050", "OptiPlex"), ("Dell Inc.", "0ABC12"));
        assert_eq!(display_name(&office, Some(3)), "Dell OptiPlex 7050");
        assert_eq!(display_name(&board(("", "", ""), ("", "")), None), "");
    }
}
