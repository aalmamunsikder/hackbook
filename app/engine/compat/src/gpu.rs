//! Graphics: what works where (spec 02, step 3), and which device does what (step 5).

use std::collections::{BTreeMap, BTreeSet};

use hackbook_data::{HardwareData, PciGroup};
use hackbook_types::{
    CableMove, Connector, DeviceKey, Evidence, Gpu, GpuFamily, GpuKind, GpuPlan, GpuRole, GpuVendor, GraphicsDriver,
    HardwareProfile, HwId, MacRelease, Need, PciId, Stability, SupportCell, SupportMap, SupportPath, Tri,
};

use crate::cells::*;
use crate::pc::{self, Index, Screen};
use crate::cpu;

/// One graphics device and the result of the rules.
pub(crate) struct GpuView<'a> {
    pub gpu: &'a Gpu,
    pub kind: GpuKind,
    pub family: GpuFamily,
    /// Its name in our table. Empty if it is not there.
    chip: String,
    /// False: no table and no rule knows it. Then `cells` says nothing.
    pub known: bool,
    pub cells: SupportMap,
    /// A monitor that people can see is plugged into it.
    pub has_monitor: bool,
    /// Its place in the list, which is sorted by PCI path.
    order: usize,
}

impl GpuView<'_> {
    pub fn key(&self) -> &DeviceKey {
        &self.gpu.key
    }

    pub fn name(&self) -> String {
        pc::name(&self.gpu.name, Some(HwId::Pci(self.gpu.id)))
    }

    pub fn cell(&self, release: MacRelease) -> Option<&SupportCell> {
        self.cells.get(&release)
    }
}

/// All graphics devices, lowest PCI path first. The order in the profile does not matter.
pub(crate) fn view<'a>(
    profile: &'a HardwareProfile,
    data: &HardwareData,
    screen: Screen,
    index: &Index,
) -> Vec<GpuView<'a>> {
    let mut gpus: Vec<&Gpu> = profile.gpus.iter().collect();
    gpus.sort_by_cached_key(|gpu| (index.place(&gpu.key), gpu.id, gpu.name.clone()));
    gpus.dedup_by(|a, b| a.key == b.key);
    let cpu = CpuFacts {
        avx2: profile.cpu.features.avx2,
        low_end: cpu::is_low_end(&profile.cpu),
        unnamed: profile.cpu.brand_raw.trim().is_empty() && profile.cpu.display_name.trim().is_empty(),
        laptop: screen == Screen::BuiltIn,
    };
    let visible = profile.monitors.iter().filter(|monitor| !pc::is_panel(monitor));
    let with_monitor: BTreeSet<_> = visible.filter_map(|monitor| monitor.gpu.as_ref()).collect();
    let look = |(order, gpu): (usize, &'a Gpu)| {
        let facts = data.gpus.lookup(gpu.id);
        // The id wins. What the profile says counts only if our table has no answer.
        let family = match facts.map(|facts| facts.family) {
            Some(GpuFamily::Unknown) | None => gpu.family.or_unknown(),
            Some(family) => family,
        };
        let kind = match gpu.kind.or_unknown() {
            GpuKind::Unknown => facts.map(|facts| facts.kind).unwrap_or_default(),
            kind => kind,
        };
        let cells = match gpu.vendor() {
            GpuVendor::Intel => intel(gpu.id, family, kind, cpu, data),
            GpuVendor::Amd => amd(gpu.id, profile.pci_function(&gpu.key).and_then(|function| function.revision), family, cpu, data),
            GpuVendor::Nvidia => nvidia(gpu.id, family, data),
            GpuVendor::Other => None,
        };
        let chip = facts.map(|facts| facts.codename.clone()).unwrap_or_default();
        GpuView { gpu, kind, family, chip, known: cells.is_some(), cells: cells.unwrap_or_default().0, has_monitor: with_monitor.contains(&gpu.key), order }
    };
    gpus.into_iter().enumerate().map(look).collect()
}

#[derive(Clone, Copy)]
struct CpuFacts {
    avx2: Tri,
    low_end: bool,
    /// No name is known, so we cannot tell whether it is a low-end processor.
    unnamed: bool,
    laptop: bool,
}

use Evidence::{ReferenceOnly, Uncertain, Verified};

/// `None` means that we do not know the device. Empty cells mean that it does not work.
fn intel(id: PciId, family: GpuFamily, kind: GpuKind, cpu: CpuFacts, data: &HardwareData) -> Option<Cells> {
    use GpuFamily as F;
    let device = id.device;
    // First, because the result is experimental anyway: the group has some Celerons.
    if data.pci_in(PciGroup::GpuWhateverXe, id) {
        let cells = Cells::new("02.I1", Verified, &[(20..=25, PX)])
            .need(ALL, Need::GraphicsDriver(GraphicsDriver::WhateverXe))
            .minimum(11, 7, 11)
            .minimum(12, 7, 6)
            .minimum(13, 7, 8)
            .minimum(14, 8, 9)
            .minimum(15, 8, 0)
            .minimum(26, 7, 0);
        return Some(cells);
    }
    if (cpu.low_end && kind != GpuKind::Discrete) || data.pci_in(PciGroup::GpuIntelGt1, id) {
        return Some(Cells::none());
    }
    // For Tahoe, no source names these drivers. That they remain is our own conclusion.
    let modern = |rule, rows: &[(Majors, Kind)]| Cells::new(rule, Verified, rows).at_most(25..=25, Uncertain);
    let cells = match family {
        F::Unknown => return None,
        F::IronLake if cpu.laptop => Cells::new("02.I4", Verified, &[(17..=17, NS), (20..=24, OCN), (25..=25, OXN)]),
        F::SandyBridge if matches!(device, 0x0116 | 0x0126) => {
            Cells::new("02.I5", Verified, &[(17..=17, NS), (20..=24, OCN), (25..=25, OXN)])
        }
        F::SandyBridge if matches!(device, 0x0112 | 0x0122) => {
            Cells::new("02.I6", Verified, &[(17..=17, TS), (20..=24, OCN), (25..=25, OXN)])
                .need(17..=17, Need::GpuIdentity)
                .at_most(17..=17, Uncertain)
        }
        // HD Graphics P3000. Dortania and OpCore Simplify say it works, but Linux lists it as the smaller part.
        F::SandyBridge if device == 0x010a => {
            Cells::new("02.I6", Uncertain, &[(17..=17, TS), (20..=24, OCN), (25..=25, OXN)])
                .need(17..=17, Need::GpuIdentity)
        }
        F::IvyBridge if matches!(device, 0x0162 | 0x0166 | 0x016a) => {
            Cells::new("02.I7", Verified, &[(17..=20, NS), (21..=24, OC), (25..=25, OX)])
        }
        F::Haswell => Cells::new("02.I8", Verified, &[(17..=21, NS), (22..=24, OC), (25..=25, OX)]),
        F::Broadwell => Cells::new("02.I9", Verified, &[(17..=21, NS), (22..=24, OC), (25..=25, OX)]),
        // 00 C11: the exact ids for Ventura and newer are uncertain, so they count as untried.
        F::Skylake => Cells::new("02.I10", Verified, &[(17..=21, NS), (22..=25, TX)])
            .need(22..=25, Need::KabyLakeIdentity)
            .at_most(22..=25, Uncertain)
            .rule(22..=25, "00.C11"),
        // Older versions than 10.14.1 know its elder sister, which has the same graphics.
        F::AmberLake | F::KabyLake if family == F::AmberLake || device == 0x87c0 => {
            as_older(modern("02.I11", &[(17..=17, TC), (18..=25, NS)]).minimum(10, 14, 1), 17)
        }
        F::KabyLake => modern("02.I12", &[(17..=25, NS)]),
        // The reference tables call Comet Lake "Coffee Lake". The id tells them apart.
        F::CoffeeLake | F::CometLake if device >> 8 == 0x9b => {
            as_older(modern("02.I14", &[(17..=18, TC), (19..=25, NS)]).minimum(10, 15, 4), 18)
        }
        F::CoffeeLake | F::CometLake => as_older(modern("02.I13", &[(17..=17, TC), (18..=25, NS)]), 17),
        F::IceLake if data.pci_in(PciGroup::GpuIceLakeSupported, id) => {
            modern("02.I15", &[(19..=25, NS)]).minimum(10, 15, 4)
        }
        // "UHD Graphics" without a number behind it. Apple's list has only the larger parts, but its driver
        // also runs these under the id of one. Some owners report success, others a stop while starting.
        F::IceLake => {
            Cells::new("02.I15", Uncertain, &[(19..=25, TX)]).need(ALL, Need::GpuIdentity).minimum(10, 15, 4)
        }
        _ => Cells::none(),
    };
    Some(if cpu.unnamed { cells.at_most(ALL, Uncertain) } else { cells })
}

/// Up to this version, macOS needs the id of an older chip of the same family.
fn as_older(cells: Cells, last: u8) -> Cells {
    cells.need(17..=last, Need::GpuIdentity).at_most(17..=last, Uncertain)
}

/// Sold as RX 580 and RX 590, but another chip. The code name would mislead.
pub(crate) fn is_other_chip(id: PciId) -> bool {
    (id.vendor, id.device) == (0x1002, 0x6fdf)
}

/// The texts that say more about graphics than "no driver": a card with nearly the same name works, or volunteers work
/// on a driver.
pub const WHY_NEVER: [&str; 5] = [OTHER_CHIP, RADEON_OLD_PC, RADEON_TOO_NEW, RADEON_NEWEST, VOLUNTEERS];
const OTHER_CHIP: &str = "compat.device.radeonOtherChip";
const RADEON_OLD_PC: &str = "compat.device.radeonNeedsNewerPc";
const RADEON_TOO_NEW: &str = "compat.device.radeonTooNew";
const RADEON_NEWEST: &str = "compat.device.radeonNewest";
const VOLUNTEERS: &str = "compat.device.graphicsVolunteers";

/// Which of these texts fits graphics that work in no release.
pub(crate) fn why_never(view: &GpuView) -> Option<&'static str> {
    use GpuFamily as F;
    if !view.known || !view.cells.is_empty() {
        return None;
    }
    if view.kind == GpuKind::Integrated {
        // WTLIntelGfx and nullarc. The names are those of our table.
        let names = ["Meteor Lake", "Arrow Lake-S", "Arrow Lake-H", "Arrow Lake-U", "Phoenix", "Hawk Point"];
        return names.contains(&view.chip.as_str()).then_some(VOLUNTEERS);
    }
    match view.family {
        _ if is_other_chip(view.gpu.id) => Some(OTHER_CHIP),
        F::Navi22 | F::Navi24 => Some(RADEON_OLD_PC),
        F::Navi3x => Some(RADEON_TOO_NEW),
        F::Navi4x => Some(RADEON_NEWEST),
        _ => None,
    }
}

/// Radeon RX 6000 cards that Apple's drivers leave out, and that no other card's number helps.
/// 73A1 is the Pro V620. Two cards share the number of the RX 6600 and differ only in the revision: the RX 6600 LE, whose
/// board Apple's list lacks, and the RX 6750 GRE 10GB, which has the chip of the RX 6700. Source: our driver's check
/// against Apple's code of 15.8.5 (github.com/aalmamunsikder/hackbook-radeon).
fn left_out_by_apple(id: PciId, revision: Option<u8>, family: GpuFamily) -> bool {
    matches!(family, GpuFamily::Navi22 | GpuFamily::Navi24)
        || id.device == 0x73a1
        || (id.device == 0x73ff && matches!(revision, Some(0xcf | 0xdf)))
}

/// The driver for them is new, and nobody has reported a picture on a real card yet. So anything else comes first.
pub(crate) fn is_unproven(cell: &SupportCell) -> bool {
    cell.needs.contains(&Need::GraphicsDriver(GraphicsDriver::HackbookRadeon))
}

fn amd(id: PciId, revision: Option<u8>, family: GpuFamily, cpu: CpuFacts, data: &HardwareData) -> Option<Cells> {
    use GpuFamily as F;
    match id.device {
        0x15d8 | 0x15dd | 0x15e7 | 0x1636 | 0x1638 | 0x164c => {
            let cells = Cells::new("02.A1", Uncertain, &[(19..=23, KC), (24..=25, KX)]);
            return Some(cells.need(ALL, Need::GraphicsDriver(GraphicsDriver::NootedRed)));
        }
        _ if is_other_chip(id) => return Some(Cells::none()),
        // The driver compares every place that it changes and was checked with 15.8.5 only. Apple's drivers of that
        // version need AVX2.
        _ if left_out_by_apple(id, revision, family) => {
            let cells = if cpu.avx2.is_yes() { Cells::new("02.A5", Uncertain, &[(24..=24, KX)]) } else { Cells::none() };
            return Some(cells.need(ALL, Need::GraphicsDriver(GraphicsDriver::HackbookRadeon)).minimum(15, 8, 5));
        }
        _ => {}
    }
    // Ventura and newer drivers need AVX2. Sources disagree about the way around it.
    let native = |rule, first: u8, evidence| {
        let last = if cpu.avx2.is_yes() { 25 } else { 21 };
        let old = Cells::new(rule, evidence, &[(22..=25, OX)]).at_most(ALL, Uncertain);
        let mut cells = Cells::new(rule, evidence, &[(first..=last, NS)]);
        if !cpu.avx2.is_yes() {
            cells.0.extend(old.0);
        }
        cells
    };
    let cells = match family {
        // Sources say nothing about Vega 12, so we do not either.
        F::Unknown | F::Vega12 => return None,
        F::Navi23 => native("02.A4", 21, Verified).minimum(12, 1, 0),
        F::Navi21 => native("02.A6", 20, Verified).minimum(11, 4, 0),
        F::Navi10 | F::Navi12 | F::Navi14 => native("02.A7", 19, Verified).minimum(10, 15, 1),
        F::Vega20 => native("02.A8", 18, Verified).minimum(10, 14, 5),
        F::Vega10 | F::Polaris10 | F::Polaris11 => native("02.A9", 17, Verified),
        F::Polaris22 => native("02.A9", 17, ReferenceOnly),
        // Radeon 550X and RX 640: Dortania names the other id, but says that nobody confirmed it.
        F::Polaris12 if id.device == 0x6987 => native("02.A10", 17, ReferenceOnly),
        F::Polaris12 => native("02.A10", 17, Verified),
        F::Gcn1 | F::Gcn2 | F::Gcn3 => {
            Cells::new("02.A11", Verified, &[(17..=21, NS), (22..=24, OC), (25..=25, OX)])
        }
        _ => Cells::none(),
    };
    // Sister models that Apple's driver accepts only under another id.
    let listed = data.gpu_identities.contains_key(&id);
    if !listed && family != F::Polaris12 {
        return Some(cells);
    }
    let mut cells = cells;
    for cell in cells.0.values_mut().filter(|cell| cell.path == SupportPath::Native) {
        cell.path = SupportPath::NativeTweaked;
        cell.needs.insert(Need::GpuIdentity);
        if !listed {
            // Every Lexa card needs another id, but we have none for this one.
            cell.evidence = Uncertain;
        }
    }
    Some(cells)
}

fn nvidia(id: PciId, family: GpuFamily, data: &HardwareData) -> Option<Cells> {
    use GpuFamily as F;
    if data.pci_in(PciGroup::GpuNullMoth, id) {
        let cells = Cells::new("02.V5", Verified, &[(24..=25, PX)]).minimum(15, 5, 0);
        return Some(cells.need(ALL, Need::GraphicsDriver(GraphicsDriver::NullMoth)));
    }
    Some(match family {
        F::Unknown => return None,
        F::Kepler => Cells::new("02.V1", Verified, &[(17..=20, NS), (21..=24, OC), (25..=25, OX)]),
        F::Fermi | F::Tesla => Cells::new("02.V2", Verified, &[(17..=17, NS), (20..=24, OCN), (25..=25, OXN)]),
        F::Maxwell | F::Pascal => Cells::new("02.V3", Verified, &[(17..=17, PC), (20..=24, OCN), (25..=25, OXN)])
            .need(17..=17, Need::GraphicsDriver(GraphicsDriver::NvidiaWebDrivers))
            .minimum(10, 13, 6),
        _ => Cells::none(),
    })
}

/// Tier 0 to 3 (step 7.1). Higher is better.
pub(crate) fn tier(cell: &SupportCell) -> u8 {
    if cell.stability == Stability::Experimental || cell.renderer_limited {
        return 0;
    }
    match cell.path {
        SupportPath::RootPatch => 1,
        SupportPath::InjectedKext | SupportPath::PostInstall => 2,
        SupportPath::Native | SupportPath::NativeTweaked => 3,
    }
}

/// Apple's drivers with WhateverGreen. The community drivers tolerate nothing beside them.
pub(crate) fn standard(cell: &SupportCell) -> bool {
    let alone = |driver: &GraphicsDriver| *driver != GraphicsDriver::NvidiaWebDrivers;
    !cell.needs.iter().any(|need| matches!(need, Need::GraphicsDriver(driver) if alone(driver)))
}

/// The device behind the built-in screen.
pub(crate) struct Panel {
    pub key: DeviceKey,
    /// False: nothing says how the screen is connected, and this is the usual case.
    pub sure: bool,
}

/// `None` on a PC without a built-in screen, or without any graphics device.
pub(crate) fn panel(profile: &HardwareProfile, gpus: &[GpuView], screen: Screen) -> Option<Panel> {
    if screen != Screen::BuiltIn {
        return None;
    }
    let screens = profile.monitors.iter().filter(|monitor| pc::is_panel(monitor));
    let keys: BTreeSet<_> = screens.filter_map(|monitor| monitor.gpu.as_ref()).collect();
    let wired = |view: &&GpuView| keys.contains(view.key());
    let mut on_screen = gpus.iter().filter(wired);
    match (on_screen.next(), on_screen.next()) {
        (Some(view), None) => return Some(Panel { key: view.key().clone(), sure: true }),
        // Two devices claim the screen. Then the wiring is not known.
        (Some(_), Some(_)) | (None, _) => {}
    }
    let usual = gpus
        .iter()
        .find(|view| view.kind == GpuKind::Integrated)
        .or_else(|| gpus.iter().find(|view| view.gpu.boot_display.is_yes()))
        .or_else(|| gpus.first())?;
    Some(Panel { key: usual.key().clone(), sure: gpus.len() == 1 })
}

/// Nobody can make files that use one of these: some Lexa cards need another id, and we know none for them (05, DP-02).
/// So any other device comes first, and this one is off beside it.
fn can_not_be_set_up(view: &GpuView, release: MacRelease) -> bool {
    let open = |cell: &SupportCell| cell.needs.contains(&Need::GpuIdentity) && cell.evidence == Uncertain;
    view.gpu.vendor() == GpuVendor::Amd && view.cell(release).is_some_and(open)
}

/// Higher shows the better picture in this release. Without a cell, it shows none.
fn rank(view: &GpuView, release: MacRelease) -> impl Ord {
    let discrete = match view.kind {
        GpuKind::Discrete => 2,
        GpuKind::Unknown => 1,
        GpuKind::Integrated => 0,
    };
    // Between two devices of the same tier, one that can use Metal shows the better picture,
    // also if the other one is a card.
    let metal = view.cell(release).is_some_and(|cell| !cell.renderer_limited);
    (view.cell(release).map(|cell| (!can_not_be_set_up(view, release), !is_unproven(cell), tier(cell))), metal, discrete, view.has_monitor, std::cmp::Reverse(view.order))
}

/// More devices than any real PC has. A damaged report must not cost minutes.
const MOST_DISPLAYS: usize = 8;

/// The devices that may show the picture if `plan` had to do without its own choice, best
/// first. Beside a built-in screen with a known wire there are none.
pub(crate) fn other_displays(
    gpus: &[GpuView],
    panel: Option<&Panel>,
    release: MacRelease,
    plan: &GpuPlan,
) -> Vec<DeviceKey> {
    if panel.is_some_and(|panel| panel.sure) {
        return Vec::new();
    }
    let mut others: Vec<&GpuView> = gpus.iter().filter(|view| view.cell(release).is_some()).collect();
    others.sort_by_cached_key(|view| std::cmp::Reverse(rank(view, release)));
    // Two equal cards get the same answer, so one of them is enough.
    let look = |view: &GpuView| (view.gpu.id, view.gpu.kind.or_unknown(), view.gpu.family.or_unknown());
    let mut seen: Vec<_> = gpus.iter().filter(|view| view.key() == &plan.display).map(look).collect();
    let mut list = Vec::new();
    for view in others {
        if list.len() < MOST_DISPLAYS && !seen.contains(&look(view)) {
            seen.push(look(view));
            list.push(view.key().clone());
        }
    }
    list
}

/// The roles for one release. `wanted` is the user's own display device. `None` if no
/// device, or not the wanted one, may show the picture.
pub(crate) fn plan(
    gpus: &[GpuView],
    panel: Option<&Panel>,
    release: MacRelease,
    wanted: Option<&DeviceKey>,
) -> Option<GpuPlan> {
    let allowed = |view: &&GpuView| {
        let fits_panel = match (panel, wanted) {
            (None, _) => true,
            // Only the user can know better than our guess, and only when it is a guess.
            (Some(panel), Some(_)) if !panel.sure => true,
            (Some(panel), _) => &panel.key == view.key(),
        };
        fits_panel && wanted.is_none_or(|key| key == view.key()) && view.cell(release).is_some()
    };
    let display = gpus.iter().filter(allowed).max_by_key(|view| rank(view, release))?;
    let beside = display.cell(release).is_some_and(standard);

    let role = |view: &GpuView| {
        let works = view.cell(release).is_some_and(|cell| {
            let own = matches!(cell.path, SupportPath::Native | SupportPath::NativeTweaked);
            own && cell.stability != Stability::Experimental && standard(cell) && !can_not_be_set_up(view, release)
        });
        if view.key() == display.key() {
            GpuRole::Display
        } else if panel.is_some() || !beside || !works {
            GpuRole::Disabled
        } else if view.kind == GpuKind::Integrated {
            GpuRole::HelperNoScreen
        } else {
            GpuRole::Secondary
        }
    };
    let roles: BTreeMap<_, _> = gpus.iter().map(|view| (view.key().clone(), role(view))).collect();

    // A built-in screen has no cable, and its picture does not depend on other monitors.
    let dark = |view: &&GpuView| {
        let dark = matches!(roles.get(view.key()), Some(GpuRole::Disabled | GpuRole::HelperNoScreen));
        dark && view.has_monitor
    };
    let cable_move = match panel {
        Some(_) => None,
        None => gpus
            .iter()
            .find(dark)
            .map(|view| CableMove { from: view.key().clone(), to: display.key().clone() }),
    };
    Some(GpuPlan { display: display.key().clone(), roles, cable_move })
}

/// A second monitor on a laptop that will stay dark, because its device is switched off.
pub(crate) fn dark_monitor(gpus: &[GpuView], plan: &GpuPlan, panel: Option<&Panel>) -> Option<DeviceKey> {
    panel?;
    let off = |view: &&GpuView| view.has_monitor && plan.role(view.key()) == Some(GpuRole::Disabled);
    gpus.iter().filter(off).map(GpuView::key).min().cloned()
}

/// Every monitor that is known to hang on this old built-in graphics device uses VGA
/// (step 5.5). Without any known monitor, nothing is said.
pub(crate) fn only_vga(profile: &HardwareProfile, view: &GpuView) -> bool {
    let old = matches!(view.family, GpuFamily::SandyBridge | GpuFamily::IvyBridge | GpuFamily::Haswell);
    let mut own = profile.monitors.iter().filter(|monitor| monitor.gpu.as_ref() == Some(view.key())).peekable();
    old && view.kind == GpuKind::Integrated
        && own.peek().is_some()
        && own.all(|monitor| monitor.connector.or_unknown() == Connector::Vga)
}
