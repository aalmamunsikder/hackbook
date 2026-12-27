//! Conclusions that the scans of Linux and Windows and the report import draw in the same way.
//! Pure functions: they get what was read and never read themselves.

use hackbook_data::{HardwareData, PciGroup};
use hackbook_types::{
    Board, Chipset, ChipsetPrecision, Confidence, CpuCodename, CpuGeneration, CpuInfo, CpuSegment, CpuTopology,
    CpuVendor, Fact, FormFactor, Gpu, GpuKind, GpuVendor, HardwareProfile, Message, Monitor, Origin, PciId, SkuLine,
    StorageMode, Tri, UnknownReason,
};

use crate::{Blocks, CoreDoubt, Detection, Issue, IssueCode, QuestionCode, ScanQuestion};

/// More cores than this are a mistake.
pub(crate) const CORE_COUNTS: std::ops::RangeInclusive<u16> = 1..=1024;

pub(crate) fn issue(code: IssueCode, blocks: Blocks, message: Message) -> Issue {
    Issue { code, blocks, message }
}

pub(crate) fn question(code: QuestionCode) -> ScanQuestion {
    ScanQuestion { code, suggestion: None }
}

/// The table of spec 01, section 3.2.1. The row with the FADT is missing, because ACPI
/// tables need administrator rights. `panel` means a built-in screen that is connected.
pub(crate) fn form_factor(chassis: Option<u8>, battery: Tri, panel: Tri, board: &Board, segment: CpuSegment) -> Fact<FormFactor> {
    use FormFactor as F;
    let source = "smbios";
    // Bit 7 only says whether the case has a lock.
    let from_case = match chassis.map(|value| value & 0x7f) {
        Some(8 | 9 | 10 | 14 | 31 | 32) => Some(F::Laptop),
        Some(30) => Some(F::Tablet),
        Some(13) => Some(F::AllInOne),
        Some(35 | 36) => Some(F::MiniPc),
        _ if board.has_word_start("NUC") => Some(F::MiniPc),
        Some(17 | 23 | 28 | 29) if segment == CpuSegment::Server => Some(F::Server),
        Some(3..=7 | 15 | 16 | 24) => Some(F::Desktop),
        _ => None,
    };
    let looks_portable = battery.is_yes() && panel.is_yes();
    match from_case {
        Some(form) if looks_portable && !form.is_portable() => Fact::unknown(UnknownReason::Conflict),
        Some(form) => Fact::measured(form, source),
        None if looks_portable => Fact::inferred(F::Laptop, "battery and built-in screen"),
        None => Fact::unknown(UnknownReason::NotExposed),
    }
}

/// Fills family, kind and code name of a graphics device from the table.
/// `on_processor` is a clue from its place on the bus.
pub(crate) fn name_gpu(gpu: &mut Gpu, data: &HardwareData, on_processor: Tri) {
    let row = data.gpus.lookup(gpu.id);
    gpu.family = row.map_or(Fact::unknown(UnknownReason::NotInTable), |row| Fact::measured(row.family, "gpu table"));
    gpu.codename = match row {
        Some(row) if !row.codename.is_empty() => Fact::measured(row.codename.clone(), "gpu table"),
        _ => Fact::unknown(UnknownReason::NotInTable),
    };
    gpu.kind = match row.map(|row| row.kind) {
        Some(kind) if kind != GpuKind::Unknown => Fact::measured(kind, "gpu table"),
        // NVIDIA makes no graphics that are part of a PC processor.
        _ if gpu.vendor() == GpuVendor::Nvidia => Fact::inferred(GpuKind::Discrete, "maker"),
        _ if on_processor.is_yes() => Fact::inferred(GpuKind::Integrated, "place on the bus"),
        _ => Fact::unknown(UnknownReason::NotInTable),
    };
}

/// Discrete, then integrated, then unknown.
pub(crate) fn gpu_rank(gpu: &Gpu) -> u8 {
    match gpu.kind.or_unknown() {
        GpuKind::Discrete => 0,
        GpuKind::Integrated => 1,
        GpuKind::Unknown => 2,
    }
}

/// The first digit of a chipset name is its series: `B550` and `500 Series` fit together.
fn series(name: &str) -> Option<char> {
    name.chars().find(char::is_ascii_digit)
}

/// Boards of the 800 series have the chips of the 600 series. Some of their parts have a new id and others the old one.
fn family(name: &str) -> Option<char> {
    series(name).map(|digit| if digit == '8' { '6' } else { digit })
}

pub(crate) fn chipset(name: &str, data: &HardwareData, cpu: CpuGeneration, lpc_id: Option<PciId>) -> Chipset {
    // Retail names are one short word with a digit. `Sunrise Point-H` and `500 Series` are families.
    let exact = series(name).is_some() && !name.contains([' ', '-']) && !name.starts_with(|c: char| c.is_ascii_digit());
    Chipset {
        name: name.to_owned(),
        class: data.chipsets.class_of(name, cpu),
        precision: if exact { ChipsetPrecision::Exact } else { ChipsetPrecision::SeriesOnly },
        lpc_id,
    }
}

/// Intel: the id of the ISA bridge decides (spec 01, section 3.2.2).
pub(crate) fn intel_chipset(bridge: Option<PciId>, all: &[PciId], data: &HardwareData, cpu: CpuGeneration) -> Fact<Chipset> {
    let Some(id) = bridge else {
        return Fact::unknown(UnknownReason::NotExposed);
    };
    if let Some(name) = data.chipsets.by_bridge.get(&id) {
        return Fact::measured(chipset(name, data, cpu, Some(id)), "isa bridge");
    }
    // X58 boards have a common ICH10 bridge. The hub above it gives them away.
    let is = |id: &PciId, from: u16, to: u16| id.vendor == 0x8086 && (from..=to).contains(&id.device);
    let ich10 = is(&id, 0x3a14, 0x3a1a);
    if ich10 && all.iter().any(|id| is(id, 0x3400, 0x3407)) {
        return Fact::inferred(chipset("X58", data, cpu, Some(id)), "host bridge");
    }
    Fact::unknown(UnknownReason::NotInTable)
}

/// AMD: the ISA bridge is the same everywhere, so a name in the board's texts and the
/// ids of chipset parts have to agree.
pub(crate) fn amd_chipset(board: &Board, all: &[PciId], data: &HardwareData, cpu: CpuGeneration, portable: Tri) -> Fact<Chipset> {
    let by_name = amd_name(board, data);
    let mut by_part: Vec<&str> = all.iter().filter_map(|id| data.chipsets.amd_series.get(id)).map(String::as_str).collect();
    // `X370` says more than `300 Series`, so exact names come first. A part of the 800 series is only on its boards.
    by_part.sort_by_key(|name| (name.starts_with(|c: char| c.is_ascii_digit()), series(name) != Some('8'), *name));
    let parts_agree = by_part.windows(2).all(|pair| family(pair[0]) == family(pair[1]));
    let found = |name: &str, source: &'static str| Fact::measured(chipset(name, data, cpu, None), source);
    match (by_name, by_part.first()) {
        (_, Some(_)) if !parts_agree => Fact::unknown(UnknownReason::Conflict),
        (Some(name), Some(part)) if family(name) != family(part) => Fact::unknown(UnknownReason::Conflict),
        (Some(name), _) => found(name, "board name"),
        (None, Some(part)) => found(part, "chipset part"),
        // In laptops the chipset is a part of the processor.
        (None, None) if portable.is_yes() => Fact::inferred(chipset("AMD", data, cpu, None), "laptop"),
        (None, None) => Fact::unknown(UnknownReason::NotExposed),
    }
}

/// Looks for a chipset name inside the names of the board. The longest one wins, so
/// that `X670E` is not read as `X670`.
fn amd_name<'a>(board: &Board, data: &'a HardwareData) -> Option<&'a str> {
    let texts: Vec<String> =
        [&board.system_manufacturer, &board.system_model, &board.system_family, &board.board_manufacturer, &board.board_model]
            .into_iter()
            .flatten()
            .map(|text| text.to_ascii_uppercase())
            .collect();
    let contains = |text: &str, token: &str| {
        text.match_indices(token).any(|(at, _)| {
            let before = text.get(..at).and_then(|t| t.chars().next_back());
            let after = text.get(at + token.len()..).and_then(|t| t.chars().next());
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(|c| c.is_ascii_digit())
        })
    };
    let named = data.chipsets.amd_names.iter().filter(|name| series(name).is_some() && !name.contains(' '));
    named.filter(|name| texts.iter().any(|text| contains(text, name))).max_by_key(|name| name.len()).map(String::as_str)
}

/// How a storage controller works if only its id is known. `None` if the tables cannot
/// tell, for example because the controller has the same id in several modes.
pub(crate) fn storage_mode_by_id(id: PciId, data: &HardwareData) -> Option<StorageMode> {
    let groups = [
        (PciGroup::IntelVmd, StorageMode::Vmd),
        (PciGroup::IntelRaid, StorageMode::RaidRst),
        (PciGroup::SataAhci, StorageMode::Ahci),
        (PciGroup::SataIde, StorageMode::Ide),
    ];
    let listed = groups.into_iter().find(|(group, _)| data.pci_in(*group, id)).map(|(_, mode)| mode);
    listed.or_else(|| data.is_nvme_drive(id).then_some(StorageMode::Nvme))
}

/// The checks of spec 01, section 3.13, that hold for every source.
pub(crate) fn check(profile: &HardwareProfile, issues: &mut Vec<Issue>, questions: &mut Vec<ScanQuestion>) {
    let cpu = &profile.cpu;
    let portable = profile.form_factor.or_unknown().is_portable();
    if profile.collection.real_mac.is_yes() {
        issues.push(issue(IssueCode::RealMac, Blocks::Everything, Message::blocker("detect.realMac")));
    }
    if cpu.features.x86_64.is_no() {
        issues.push(issue(IssueCode::NotA64BitPc, Blocks::Everything, Message::blocker("detect.notA64BitPc")));
    }
    if profile.started_through_opencore.is_yes() {
        issues.push(issue(IssueCode::StartedThroughOpenCore, Blocks::Everything, Message::blocker("detect.startedThroughOpenCore")));
    }
    if let Some(name) = &profile.collection.virtual_machine {
        let message = Message::warning("detect.virtualMachine").with("name", name);
        issues.push(issue(IssueCode::VirtualMachine, Blocks::Nothing, message));
    }
    if profile.gpus.is_empty() {
        issues.push(issue(IssueCode::NoGpu, Blocks::Everything, Message::blocker("detect.noGpu")));
    }
    if profile.storage.is_empty() {
        // The report leaves out empty parts, so its result can still be shown.
        let live = matches!(profile.collection.origin, Origin::LiveLinux | Origin::LiveWindows);
        let blocks = if live { Blocks::Everything } else { Blocks::Build };
        issues.push(issue(IssueCode::NoStorageController, blocks, Message::blocker("detect.noStorageController")));
    }
    if profile.usb.is_empty() {
        issues.push(issue(IssueCode::NoUsbController, Blocks::Nothing, Message::warning("detect.noUsbController")));
    }
    if profile.monitors.is_empty() {
        issues.push(issue(IssueCode::NoMonitorInformation, Blocks::Nothing, Message::warning("detect.noMonitorInformation")));
        questions.push(question(QuestionCode::ScreenConnector));
    }
    let hidden = profile.storage.iter().any(|controller| controller.hides_nvme.tri().is_yes());
    let behind: Vec<_> = profile.drives.iter().filter(|drive| drive.behind_vmd_or_raid.is_yes()).collect();
    if hidden || !behind.is_empty() {
        // Whether this PC still starts after a change in the BIOS depends on the start drive.
        // A drive that is hidden from us too may hold another system.
        let unseen = if hidden || behind.is_empty() { Tri::Unknown } else { Tri::No };
        let start_drive = match behind.iter().map(|drive| drive.holds_running_os).fold(unseen, Tri::or) {
            Tri::Yes => "yes",
            Tri::No => "no",
            Tri::Unknown => "unknown",
        };
        let message =
            Message::warning("detect.drivesBehindRaidOrVmd").with("drives", behind.len()).with("startDrive", start_drive);
        issues.push(issue(IssueCode::DrivesBehindRaidOrVmd, Blocks::Nothing, message));
    }
    issues.extend(laptop_graphics_off(profile));
    if !cpu.codename.or_unknown().is_known() {
        let message = Message::warning("detect.unknownCpu").with("name", &cpu.display_name);
        issues.push(issue(IssueCode::UnknownCpu, Blocks::Build, message));
    }
    if !profile.audio.iter().any(|device| device.role == hackbook_types::AudioRole::AnalogueCodec) {
        issues.push(issue(IssueCode::NoSoundChip, Blocks::Nothing, Message::warning("detect.noSoundChip")));
    }

    if profile.form_factor.or_unknown() == FormFactor::Unknown {
        questions.push(question(QuestionCode::FormFactor));
    }
    if !profile.board.chipset.is_known() && !portable {
        questions.push(question(QuestionCode::Motherboard));
    }
    // The AMD kernel patches need the number, and so does the choice of many Intel Mac models.
    if !cpu.topology.physical_cores.is_known() {
        questions.push(question(QuestionCode::CoreCount));
    }
    sort_issues(issues);
    questions.sort_by_key(|question| question.code);
}

fn sort_issues(issues: &mut [Issue]) {
    issues.sort_by_key(|issue| (std::cmp::Reverse(issue.blocks), issue.code));
}

fn laptop_graphics_off(profile: &HardwareProfile) -> Option<Issue> {
    let cpu = &profile.cpu;
    // Models with an F have no graphics. Of all others we only expect it in laptops.
    let no_igpu = profile.gpus.iter().all(|gpu| gpu.kind.or_unknown() == GpuKind::Discrete);
    let has_f = cpu.sku.as_ref().is_none_or(|sku| sku.suffix.as_deref().unwrap_or("").contains('F'));
    let portable = profile.form_factor.or_unknown().is_portable();
    (portable && !profile.gpus.is_empty() && no_igpu && !has_f && cpu.segment.or_unknown() == CpuSegment::Mobile)
        .then(|| issue(IssueCode::LaptopGraphicsSwitchedOff, Blocks::Nothing, Message::warning("detect.laptopGraphicsSwitchedOff")))
}

/// Enters the shape of the PC that the user chose, with everything that follows from it.
pub(crate) fn answer_form_factor(found: &mut Detection, form: FormFactor) {
    let profile = &mut found.profile;
    if form == FormFactor::Unknown || profile.form_factor.or_unknown() != FormFactor::Unknown {
        return;
    }
    let live = matches!(profile.collection.origin, Origin::LiveLinux | Origin::LiveWindows);
    if remove_ghosts(form, &mut profile.monitors) {
        profile.has_internal_panel = panel_seen(&profile.monitors);
    }
    profile.has_internal_panel = match profile.has_internal_panel {
        // Perhaps a graphics driver is missing. The screens that we see do not tell.
        Tri::Unknown if live => Tri::Unknown,
        Tri::Unknown => internal_panel(form, panel_seen(&profile.monitors), Tri::Unknown),
        known => internal_panel(form, known, Tri::Unknown),
    };
    profile.form_factor = Fact::from_user(form);
    // Nobody needs the name of the board in a laptop.
    let done = |code| code == QuestionCode::FormFactor || code == QuestionCode::Motherboard && form.is_portable();
    found.questions.retain(|question| !done(question.code));
    found.issues.extend(laptop_graphics_off(profile));
    sort_issues(&mut found.issues);
}

/// Enters the number of real cores that the user gave. False if the number is impossible.
pub(crate) fn answer_core_count(found: &mut Detection, cores: u16) -> bool {
    let topology = &mut found.profile.cpu.topology;
    // What the scan counted stays. What the person told us can be changed.
    if topology.physical_cores.is_known() && !cores_were_told(topology) {
        return true;
    }
    // Every core has at least one thread.
    if !CORE_COUNTS.contains(&cores) || topology.logical_processors.is_some_and(|threads| cores > threads) {
        return false;
    }
    topology.physical_cores = Fact::from_user(cores);
    found.questions.retain(|question| question.code != QuestionCode::CoreCount);
    true
}

pub(crate) fn cores_were_told(topology: &CpuTopology) -> bool {
    topology.physical_cores.confidence() == Some(Confidence::UserConfirmed)
}

/// Why a number that a person gives is probably not the number of real cores. The usual mistake
/// is the number of threads.
pub(crate) fn core_count_doubt(cpu: &CpuInfo, cores: u16) -> Option<CoreDoubt> {
    let topology = &cpu.topology;
    if topology.physical_cores.is_known() && !cores_were_told(topology) {
        return None;
    }
    let threads = topology.logical_processors.unwrap_or(u16::MAX);
    // The name counts one processor. It can't be right if there are fewer threads than that.
    let packages = topology.packages.value().copied().unwrap_or(1);
    let named = cores_in_name(&cpu.brand_raw).and_then(|cores| cores.checked_mul(packages));
    if let Some(named) = named.filter(|named| *named > 0 && *named <= threads) {
        return (named != cores).then_some(CoreDoubt::NameSays(named));
    }
    let threads = topology.logical_processors.filter(|threads| *threads > 1)?;
    if one_thread_per_core(cpu, threads) {
        return (cores != threads).then_some(CoreDoubt::Threads { threads, likely: Some(threads) });
    }
    // Two kinds of core, and only one of them has two threads.
    let mixed = may_have_two_kinds(cpu);
    let between = threads / 2 < cores && cores < threads;
    if cores.checked_mul(2) == Some(threads) || (mixed && between) {
        return None;
    }
    let likely = Some(threads / 2).filter(|_| !mixed && threads % 2 == 0);
    Some(CoreDoubt::Threads { threads, likely })
}

/// `8` for "AMD Ryzen 7 5800X 8-Core Processor", `6` for "AMD Ryzen 5 2600 Six-Core Processor".
fn cores_in_name(name: &str) -> Option<u16> {
    const WORDS: [(&str, u16); 5] = [("dual", 2), ("triple", 3), ("quad", 4), ("six", 6), ("eight", 8)];
    let name = name.to_ascii_lowercase();
    let word = name.split_whitespace().find_map(|word| word.strip_suffix("-core").or(word.strip_suffix("-cores")))?;
    word.parse().ok().or_else(|| WORDS.iter().find(|(text, _)| *text == word).map(|(_, cores)| *cores))
}

/// Processors without a second thread for each core.
fn one_thread_per_core(cpu: &CpuInfo, threads: u16) -> bool {
    use CpuCodename as C;
    use CpuGeneration as G;
    let codename = cpu.codename.or_unknown();
    let core = cpu.sku.as_ref().is_some_and(|sku| sku.line == SkuLine::Core);
    match cpu.generation() {
        // Core i3-8100 to i7-9700. The models with two threads have 12 or 16.
        G::CoffeeLake => codename == C::CoffeeLakeS && core && threads <= 8,
        G::ArrowLake => codename != C::ArrowLakeU,
        G::LunarLake | G::PantherLake | G::IntelAtom | G::AmdFamily15h | G::AmdFamily16h => true,
        _ => codename == C::AlderLakeN,
    }
}

fn may_have_two_kinds(cpu: &CpuInfo) -> bool {
    use CpuGeneration as G;
    let hybrid = [G::Unknown, G::Lakefield, G::AlderLake, G::RaptorLake, G::MeteorLake, G::ArrowLake];
    hybrid.contains(&cpu.generation()) && cpu.vendor.value() != Some(&CpuVendor::Amd)
}

/// Whether one of the screens is built in. Without any screen, nobody can say.
pub(crate) fn panel_seen(monitors: &[Monitor]) -> Tri {
    let none_seen = if monitors.is_empty() { Tri::Unknown } else { Tri::No };
    monitors.iter().map(|monitor| monitor.internal_panel).fold(none_seen, Tri::or)
}

/// The end of the source of a [`Monitor::connector`] if the screen has not said what it is.
pub(crate) const NO_EDID: &str = ".noEdid";

/// Some desktop boards say that a screen is on the connector for a built-in one, and nothing is there. Such a screen
/// never says what it is. A real one without a name is only believed if it is the only screen. True if one was removed.
pub(crate) fn remove_ghosts(form: FormFactor, monitors: &mut Vec<Monitor>) -> bool {
    let outside = monitors.iter().any(|monitor| monitor.internal_panel.is_no());
    if !matches!(form, FormFactor::Desktop | FormFactor::MiniPc | FormFactor::Server) || !outside {
        return false;
    }
    let before = monitors.len();
    monitors.retain(|monitor| !(monitor.internal_panel.is_yes() && monitor.connector.source().0.ends_with(NO_EDID)));
    monitors.len() < before
}

/// Built-in screens belong to laptops and all-in-one PCs by definition. A connector
/// alone proves nothing: some desktop boards have one that nobody uses.
pub(crate) fn internal_panel(form: FormFactor, connected: Tri, connector_exists: Tri) -> Tri {
    match (form, connected) {
        (_, Tri::Yes) => Tri::Yes,
        (FormFactor::Laptop | FormFactor::Tablet | FormFactor::AllInOne, Tri::Unknown) => Tri::Yes,
        // Perhaps its driver is missing, or the screen is broken.
        (FormFactor::Laptop | FormFactor::Tablet | FormFactor::AllInOne, Tri::No) => Tri::Unknown,
        (FormFactor::Unknown, Tri::No) => if connector_exists.is_no() { Tri::No } else { Tri::Unknown },
        (FormFactor::Desktop | FormFactor::MiniPc | FormFactor::Server, Tri::No) => Tri::No,
        (_, Tri::Unknown) => Tri::Unknown,
    }
}

/// The names of a system that was started through OpenCore or Clover (spec 01,
/// section 3.1). Never `No`: a careful disguise cannot be seen from here.
pub(crate) fn opencore_clue(board: &Board, cpu: &CpuInfo, apple_parts: Tri) -> (Tri, Tri) {
    let is_apple = |name: &Option<String>| name.as_deref().is_some_and(|name| name.starts_with("Apple"));
    let acidanthera = board.has_word("Acidanthera");
    let mac_name = board.system_model.as_deref().is_some_and(crate::clean::is_mac_model);
    let apple = is_apple(&board.system_manufacturer) || is_apple(&board.board_manufacturer);
    let all_apple = is_apple(&board.system_manufacturer) && board.board_manufacturer.is_none()
        || is_apple(&board.system_manufacturer) && is_apple(&board.board_manufacturer);
    let impossible = cpu.vendor.value().is_some_and(|vendor| *vendor != CpuVendor::Intel) || apple_parts.is_no();
    if board.is_unnamed() {
        (Tri::Unknown, Tri::Unknown)
    } else if acidanthera || (apple || mac_name) && (impossible || !all_apple) {
        (Tri::Yes, Tri::No)
    } else if apple && apple_parts.is_yes() {
        (Tri::Unknown, Tri::Yes)
    } else if apple || mac_name {
        (Tri::Unknown, Tri::Unknown)
    } else {
        (Tri::Unknown, Tri::No)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hackbook_types::ChipsetClass;

    fn board(maker: &str, model: &str) -> Board {
        Board { board_manufacturer: Some(maker.into()), board_model: Some(model.into()), ..Board::default() }
    }

    fn data() -> HardwareData {
        let mut data = HardwareData::default();
        let names = ["B450", "B550", "X670", "X670E", "B850", "X870", "X870E", "TRX40", "AMD", "500 Series"];
        data.chipsets.amd_names = names.map(str::to_owned).into();
        data.chipsets.amd_series = [(0x43d5, "400 Series"), (0x43ee, "500 Series"), (0x43f7, "600 Series"), (0x43f6, "600 Series"), (0x43fc, "800 Series"), (0x43fd, "800 Series"), (0x43b9, "X370"), (0x43b7, "300 Series")]
            .map(|(id, name)| (PciId::new(0x1022, id), name.to_owned()))
            .into();
        data.chipsets.by_bridge = [(PciId::new(0x8086, 0xa305), "Z390".to_owned())].into();
        data.chipsets.classes = [("B550".to_owned(), ChipsetClass::Amd500), ("Z390".to_owned(), ChipsetClass::Intel300)].into();
        data
    }

    #[test]
    fn form_factors() {
        use {CpuSegment as S, FormFactor as F, Tri::*};
        let none = Board::default();
        for (chassis, battery, panel, expected) in [
            (0x8a, Unknown, Unknown, Some(F::Laptop)),
            (31, Yes, Yes, Some(F::Laptop)),
            (30, Yes, Yes, Some(F::Tablet)),
            (13, No, Yes, Some(F::AllInOne)),
            (35, No, No, Some(F::MiniPc)),
            (2, No, No, None),
            (2, Yes, Yes, Some(F::Laptop)),
            (1, Yes, Unknown, None),
            (3, Yes, Yes, None),
            (3, No, No, Some(F::Desktop)),
            (17, No, No, None),
            (200, No, No, None),
        ] {
            assert_eq!(form_factor(Some(chassis), battery, panel, &none, S::Desktop).value().copied(), expected, "{chassis}");
        }
        assert_eq!(form_factor(Some(3), Yes, Yes, &none, S::Desktop).reason(), Some(UnknownReason::Conflict));
        assert_eq!(form_factor(Some(17), No, No, &none, S::Server).value(), Some(&F::Server));
        assert_eq!(form_factor(None, No, No, &board("Intel", "NUC8i5BEH"), S::Mobile).value(), Some(&F::MiniPc));
        assert_eq!(form_factor(None, Unknown, Unknown, &none, S::Unknown).reason(), Some(UnknownReason::NotExposed));
    }

    #[test]
    fn amd_chipsets_need_two_clues_that_agree() {
        let data = data();
        let id = |device| PciId::new(0x1022, device);
        let find = |model: &str, ids: &[PciId], portable| amd_chipset(&board("Example", model), ids, &data, CpuGeneration::Zen3, portable);
        let name = |fact: &Fact<Chipset>| fact.value().map(|c| (c.name.clone(), c.precision));
        let exact = |text: &str| Some((text.to_owned(), ChipsetPrecision::Exact));
        assert_eq!(name(&find("TUF GAMING X670E-PLUS", &[id(0x43f7)], Tri::No)), exact("X670E"));
        assert_eq!(name(&find("TUF GAMING B550M-PLUS", &[], Tri::No)), exact("B550"));
        assert_eq!(name(&find("B450 TOMAHAWK MAX (MS-7C02)", &[id(0x43d5)], Tri::No)), exact("B450"));
        assert_eq!(name(&find("Prime", &[id(0x43b7), id(0x43b9)], Tri::No)), exact("X370"));
        let series = Some(("500 Series".to_owned(), ChipsetPrecision::SeriesOnly));
        assert_eq!(name(&find("Default", &[id(0x43ee)], Tri::No)), series);
        // The controller for the drives has the id of the 600 series on both.
        assert_eq!(name(&find("X870E AORUS ELITE WIFI7", &[id(0x43fd), id(0x43f6)], Tri::No)), exact("X870E"));
        assert_eq!(name(&find("B850 board", &[id(0x43fc), id(0x43f6)], Tri::No)), exact("B850"));
        let series = |text: &str| Some((text.to_owned(), ChipsetPrecision::SeriesOnly));
        assert_eq!(name(&find("Default", &[id(0x43f6), id(0x43fc)], Tri::No)), series("800 Series"));
        assert_eq!(name(&find("Default", &[id(0x43f7), id(0x43f6)], Tri::No)), series("600 Series"));
        assert_eq!(find("B550 PRO", &[id(0x43fc), id(0x43f6)], Tri::No).reason(), Some(UnknownReason::Conflict));
        // Part of a longer word or number is not a name.
        assert_eq!(name(&find("AB4502", &[], Tri::No)), None);
        assert_eq!(find("B450 PRO", &[id(0x43ee)], Tri::No).reason(), Some(UnknownReason::Conflict));
        assert_eq!(find("Prime", &[id(0x43ee), id(0x43d5)], Tri::No).reason(), Some(UnknownReason::Conflict));
        assert_eq!(find("Prime", &[], Tri::Unknown).value(), None);
        assert_eq!(find("Prime", &[], Tri::Yes).value().unwrap().name, "AMD");
        assert_eq!(find("TUF GAMING B550M-PLUS", &[], Tri::No).value().unwrap().class, ChipsetClass::Amd500);
    }

    #[test]
    fn intel_chipsets_come_from_the_bridge() {
        let data = data();
        let id = |device| PciId::new(0x8086, device);
        let find = |bridge, all: &[PciId]| intel_chipset(bridge, all, &data, CpuGeneration::CoffeeLake);
        let z390 = find(Some(id(0xa305)), &[]);
        assert_eq!(z390.value().map(|c| (c.name.as_str(), c.class)), Some(("Z390", ChipsetClass::Intel300)));
        assert_eq!(find(Some(id(0xfffe)), &[]).reason(), Some(UnknownReason::NotInTable));
        assert_eq!(find(None, &[]).reason(), Some(UnknownReason::NotExposed));
        assert_eq!(find(Some(id(0x3a16)), &[id(0x3405)]).value().unwrap().name, "X58");
        assert_eq!(find(Some(id(0x3a16)), &[]).value(), None);
    }

    #[test]
    fn disguises_and_real_macs() {
        let mac = Board {
            system_manufacturer: Some("Apple Inc.".into()),
            system_model: Some("iMac19,1".into()),
            board_manufacturer: Some("Apple Inc.".into()),
            ..Board::default()
        };
        let vendor = |vendor| CpuInfo { vendor: Fact::measured(vendor, "test"), ..CpuInfo::default() };
        let intel = vendor(CpuVendor::Intel);
        assert_eq!(opencore_clue(&mac, &intel, Tri::Yes), (Tri::Unknown, Tri::Yes));
        assert_eq!(opencore_clue(&mac, &intel, Tri::No), (Tri::Yes, Tri::No));
        assert_eq!(opencore_clue(&mac, &intel, Tri::Unknown), (Tri::Unknown, Tri::Unknown));
        assert_eq!(opencore_clue(&mac, &vendor(CpuVendor::Amd), Tri::Unknown), (Tri::Yes, Tri::No));
        let disguised = Board { system_manufacturer: Some("Acidanthera".into()), ..mac };
        assert_eq!(opencore_clue(&disguised, &intel, Tri::Unknown), (Tri::Yes, Tri::No));
        // An ordinary PC is not a Mac, but that does not prove a clean start.
        assert_eq!(opencore_clue(&board("Example", "B550"), &intel, Tri::No), (Tri::Unknown, Tri::No));
        assert_eq!(opencore_clue(&Board::default(), &intel, Tri::Unknown), (Tri::Unknown, Tri::Unknown));
    }

    #[test]
    fn built_in_screens() {
        use FormFactor as F;
        assert_eq!(internal_panel(F::Laptop, Tri::Unknown, Tri::Unknown), Tri::Yes);
        assert_eq!(internal_panel(F::Laptop, Tri::No, Tri::Yes), Tri::Unknown);
        assert_eq!(internal_panel(F::Laptop, Tri::No, Tri::No), Tri::Unknown);
        assert_eq!(internal_panel(F::Desktop, Tri::No, Tri::Yes), Tri::No);
        assert_eq!(internal_panel(F::Desktop, Tri::Unknown, Tri::Unknown), Tri::Unknown);
        assert_eq!(internal_panel(F::Unknown, Tri::No, Tri::No), Tri::No);
    }
}
