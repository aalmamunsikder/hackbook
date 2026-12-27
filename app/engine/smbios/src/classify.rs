//! Turns the profile and the graphics plan into one ladder (spec 03, sections 3.2 to 3.5).

use hackbook_types::{
    CpuGeneration, CpuInfo, CpuSegment, CpuVendor, Evidence, FormFactor, Gpu, GpuFamily, GpuKind, GpuPlan, GpuRole,
    GpuVendor, HardwareProfile, SkuLine, Tri,
};

use crate::ladders::{self as l, Ladder};
use crate::SmbiosError;

/// The shapes that the ladders know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Desktop,
    MiniPc,
    Laptop,
}

/// Which graphics macOS will use, from the plan only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Graphics {
    IntelOnly,
    IntelAndCard,
    CardOnly,
    AmdBuiltIn,
}

/// The device that shows the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    Card,
    /// A model that expects Intel graphics to be off would leave the screen black.
    IntelBuiltIn,
    AmdBuiltIn,
    /// Its driver comes from volunteers and works with any model.
    XeBuiltIn,
}

/// What the ladder choice and the later checks need to know.
pub(crate) struct Class {
    pub shape: Shape,
    pub graphics: Graphics,
    pub screen: Screen,
    /// The weakest rule used on the way to the ladder.
    pub evidence: Evidence,
    pub ladder: &'static Ladder,
}

pub(crate) const SHAPE: &str = "shape of the PC";
const GRAPHICS_KIND: &str = "kind of a graphics device";
const GRAPHICS_FAMILY: &str = "family of the graphics card";
pub(crate) const PROCESSOR: &str = "generation of the processor";
pub(crate) const CORES: &str = "number of processor cores";

/// The text about a missing fact.
pub(crate) fn missing_key(fact: &str) -> &'static str {
    match fact {
        SHAPE => "smbios.missing.shape",
        GRAPHICS_KIND => "smbios.missing.graphicsKind",
        GRAPHICS_FAMILY => "smbios.missing.graphicsFamily",
        PROCESSOR => "smbios.missing.processor",
        CORES => "smbios.missing.cores",
        _ => "smbios.missing.other",
    }
}

fn missing<T>(fact: &'static str) -> Result<T, SmbiosError> {
    Err(SmbiosError::MissingFact { fact })
}

/// `known_shape` is an answer to try out. Usually the profile says it.
pub(crate) fn classify(
    profile: &HardwareProfile,
    plan: &GpuPlan,
    known_shape: Option<Shape>,
) -> Result<Class, SmbiosError> {
    use SmbiosError::{BuiltInGraphicsTooNew, ChipsetGraphics, GraphicsCannotChange};
    let form = profile.form_factor.or_unknown();
    let no_room = form.is_portable() || form == FormFactor::AllInOne || profile.has_internal_panel.is_yes();
    class(profile, plan, known_shape).map_err(|error| match error {
        // The other PCs can get a card.
        BuiltInGraphicsTooNew | ChipsetGraphics if no_room => GraphicsCannotChange,
        error => error,
    })
}

fn class(
    profile: &HardwareProfile,
    plan: &GpuPlan,
    known_shape: Option<Shape>,
) -> Result<Class, SmbiosError> {
    let gpus = enabled_gpus(profile, plan)?;
    let cpu = &profile.cpu;
    let family = Family::of(cpu)?;
    let (graphics, screen) = graphics(&gpus, plan)?;
    let (shape, shape_evidence) = known_shape.map_or_else(|| shape(profile), |known| Ok((known, Evidence::Uncertain)))?;
    // A laptop uses the device that its built-in screen hangs on. Other graphics do not count.
    let graphics = match (shape, screen) {
        (Shape::Laptop, Screen::IntelBuiltIn | Screen::XeBuiltIn) => Graphics::IntelOnly,
        (Shape::Laptop, Screen::AmdBuiltIn) => Graphics::AmdBuiltIn,
        _ => graphics,
    };
    let (ladder, evidence) = match (shape, graphics) {
        // A card beside them stays off or without a screen, so the model follows the screen.
        (Shape::Laptop, _) if screen == Screen::XeBuiltIn => (&l::X2, Evidence::Verified),
        _ if screen == Screen::XeBuiltIn => (&l::X1, Evidence::Verified),
        (Shape::Laptop, _) if screen == Screen::Card => (&l::L17, Evidence::Verified),
        (Shape::Laptop, Graphics::AmdBuiltIn) => (&l::L16, Evidence::Verified),
        (Shape::Laptop, _) => (laptop_ladder(family, cpu)?, Evidence::Verified),
        (Shape::Desktop, Graphics::IntelOnly) => (desktop_ladder(family, cpu)?, Evidence::Verified),
        (Shape::MiniPc, Graphics::IntelOnly) => (mini_ladder(family, cpu)?, Evidence::Verified),
        (_, Graphics::AmdBuiltIn) => (&l::D5, Evidence::Verified),
        (_, Graphics::CardOnly) => card_ladder(family, &profile.cpu, &gpus)?,
        (_, Graphics::IntelAndCard) => match paired_ladder(family, cpu)? {
            Some(ladder) => (ladder, Evidence::Verified),
            None => card_ladder(family, &profile.cpu, &gpus)?,
        },
    };
    let evidence = Evidence::weakest([shape_evidence, evidence]);
    Ok(Class { shape, graphics, screen, evidence, ladder })
}

/// The devices that stay on. A device with the role `Disabled` counts as absent.
fn enabled_gpus<'a>(profile: &'a HardwareProfile, plan: &GpuPlan) -> Result<Vec<&'a Gpu>, SmbiosError> {
    let enabled: Vec<_> = plan.roles.iter().filter(|(_, role)| **role != GpuRole::Disabled).collect();
    if enabled.is_empty() {
        return Err(SmbiosError::NoUsableGpu);
    }
    let gpus: Option<Vec<_>> = enabled.into_iter().map(|(key, _)| profile.gpu(key)).collect();
    match gpus {
        Some(gpus) if plan.is_consistent() => Ok(gpus),
        _ => Err(SmbiosError::PlanMismatch),
    }
}

/// The graphics role, and the device that shows the picture.
fn graphics(gpus: &[&Gpu], plan: &GpuPlan) -> Result<(Graphics, Screen), SmbiosError> {
    let mut kinds = Vec::new();
    let mut shows = None;
    for gpu in gpus {
        let kind = match (gpu.kind.or_unknown(), gpu.vendor()) {
            (GpuKind::Unknown, _) => return missing(GRAPHICS_KIND),
            (GpuKind::Discrete, _) => Screen::Card,
            (GpuKind::Integrated, GpuVendor::Intel) if gpu.family.or_unknown() == GpuFamily::IntelXeLp => Screen::XeBuiltIn,
            (GpuKind::Integrated, GpuVendor::Intel) => Screen::IntelBuiltIn,
            (GpuKind::Integrated, GpuVendor::Amd) => Screen::AmdBuiltIn,
            (GpuKind::Integrated, _) => return Err(SmbiosError::ChipsetGraphics),
        };
        kinds.push(kind);
        if gpu.key == plan.display {
            shows = Some(kind);
        }
    }
    let intel = |kind: &Screen| matches!(kind, Screen::IntelBuiltIn | Screen::XeBuiltIn);
    let graphics = match (kinds.iter().any(intel), kinds.contains(&Screen::Card)) {
        (true, true) => Graphics::IntelAndCard,
        (true, false) => Graphics::IntelOnly,
        (false, true) => Graphics::CardOnly,
        (false, false) => Graphics::AmdBuiltIn,
    };
    Ok((graphics, shows.ok_or(SmbiosError::PlanMismatch)?))
}

/// Section 3.2. All-in-one PCs count as desktops, whatever processor they have.
fn shape(profile: &HardwareProfile) -> Result<(Shape, Evidence), SmbiosError> {
    Ok(match profile.form_factor.or_unknown() {
        FormFactor::Laptop | FormFactor::Tablet => (Shape::Laptop, Evidence::Verified),
        FormFactor::MiniPc => (Shape::MiniPc, Evidence::Verified),
        FormFactor::AllInOne | FormFactor::Server => (Shape::Desktop, Evidence::Verified),
        FormFactor::Desktop if profile.has_internal_panel.is_yes() => (Shape::Desktop, Evidence::Verified),
        // Only the reference knows mini PCs by this name.
        FormFactor::Desktop if profile.board.has_word_start("NUC") => (Shape::MiniPc, Evidence::ReferenceOnly),
        // Our own extension: a mobile processor without a built-in screen.
        FormFactor::Desktop if is_mobile(&profile.cpu) => (Shape::MiniPc, Evidence::Uncertain),
        FormFactor::Desktop => (Shape::Desktop, Evidence::Verified),
        FormFactor::Unknown => return missing(SHAPE),
    })
}

/// Processor families of section 3.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Amd,
    /// Nehalem and Westmere.
    FirstCore,
    Sandy,
    Ivy,
    /// Sandy Bridge-E and Ivy Bridge-E.
    OldHedt,
    ModernHedt,
    Haswell,
    Broadwell,
    Skylake,
    Kaby,
    Coffee,
    Comet,
    IceMobile,
    /// Atom and its relatives.
    Atom,
    /// Everything newer.
    OtherIntel,
}

impl Family {
    fn of(cpu: &CpuInfo) -> Result<Family, SmbiosError> {
        use CpuGeneration as G;
        let codename = cpu.codename.or_unknown();
        let vendor = match cpu.vendor.or_unknown() {
            CpuVendor::Other => codename.vendor(),
            vendor => vendor,
        };
        if vendor == CpuVendor::Amd {
            return Ok(Family::Amd);
        }
        let generation = codename.generation();
        let big = cpu.is_hedt() == Tri::Yes;
        Ok(match generation {
            G::Unknown => return missing(PROCESSOR),
            G::Penryn | G::Nehalem | G::Westmere => Family::FirstCore,
            G::SandyBridge | G::IvyBridge if big => Family::OldHedt,
            G::SandyBridge => Family::Sandy,
            G::IvyBridge => Family::Ivy,
            G::Haswell | G::Broadwell | G::Skylake | G::KabyLake | G::IceLake if big => Family::ModernHedt,
            G::CascadeLake | G::CooperLake => Family::ModernHedt,
            G::Haswell => Family::Haswell,
            G::Broadwell => Family::Broadwell,
            G::Skylake => Family::Skylake,
            G::KabyLake | G::AmberLake => Family::Kaby,
            G::CoffeeLake | G::CannonLake | G::WhiskeyLake => Family::Coffee,
            G::CometLake => Family::Comet,
            G::IceLake => Family::IceMobile,
            G::IntelAtom => Family::Atom,
            _ => Family::OtherIntel,
        })
    }
}

/// Real cores, never threads.
fn cores(cpu: &CpuInfo) -> Result<u16, SmbiosError> {
    match cpu.topology.physical_cores.value() {
        Some(cores) if *cores > 0 => Ok(*cores),
        _ => missing(CORES),
    }
}

fn suffix(cpu: &CpuInfo) -> String {
    let suffix = cpu.sku.as_ref().and_then(|sku| sku.suffix.as_deref());
    suffix.unwrap_or_default().trim().to_ascii_uppercase()
}

const HIGH_SUFFIXES: [&str; 9] = ["H", "HQ", "HK", "QM", "MQ", "QE", "EQ", "XM", "MX"];
const LOW_SUFFIXES: [&str; 6] = ["U", "Y", "M", "G1", "G4", "G7"];

/// A processor for laptops. The core count is no clue: a desktop i7-9700K has eight.
fn is_mobile(cpu: &CpuInfo) -> bool {
    let codename = cpu.codename.or_unknown();
    if codename.is_hedt() || codename.vendor() == CpuVendor::Amd || cpu.vendor.or_unknown() == CpuVendor::Amd {
        return false;
    }
    match (cpu.segment.or_unknown(), codename.segment()) {
        (CpuSegment::Mobile, _) | (CpuSegment::Unknown, CpuSegment::Mobile) => true,
        (CpuSegment::Unknown, CpuSegment::Unknown) | (CpuSegment::Embedded, _) => {
            let suffix = suffix(cpu);
            HIGH_SUFFIXES.contains(&suffix.as_str()) || LOW_SUFFIXES.contains(&suffix.as_str())
        }
        _ => false,
    }
}

/// Whether a laptop processor belongs with the faster MacBook Pro models. Apart from Coffee
/// Lake and Comet Lake, the power class counts more than the number of cores: a four-core
/// i5-8250U is a 15 W processor and suits the small models.
fn is_high_tier(cpu: &CpuInfo, family: Family) -> Result<bool, SmbiosError> {
    if matches!(family, Family::Coffee | Family::Comet) {
        return Ok(cores(cpu)? >= 6);
    }
    let suffix = suffix(cpu);
    if cpu.sku.as_ref().is_some_and(|sku| sku.line == SkuLine::CoreY) || LOW_SUFFIXES.contains(&suffix.as_str()) {
        return Ok(false);
    }
    // A fast processor with two cores suits the small models too.
    let needed = if HIGH_SUFFIXES.contains(&suffix.as_str()) { 3 } else { 4 };
    Ok(cores(cpu)? >= needed)
}

/// Cards that the iMac Pro and the 2019 Mac Pro do not suit.
fn is_old_card(family: GpuFamily) -> bool {
    use GpuFamily as F;
    family.is_older_gcn() || matches!(family, F::Kepler | F::Fermi | F::Tesla | F::NvidiaPreTesla | F::AmdPreGcn)
}

/// Rows D1 to D4: a card and no running Intel graphics.
fn card_ladder(family: Family, cpu: &CpuInfo, gpus: &[&Gpu]) -> Result<(&'static Ladder, Evidence), SmbiosError> {
    if family == Family::FirstCore {
        // No source names a model for High Sierra on a Core 2 with a newer card.
        let known = cpu.generation() != CpuGeneration::Penryn;
        return Ok((&l::D0, if known { Evidence::Verified } else { Evidence::Uncertain }));
    }
    if matches!(family, Family::Sandy | Family::Ivy | Family::OldHedt) {
        return Ok((&l::D1, Evidence::Verified));
    }
    let cards = || gpus.iter().filter(|gpu| gpu.kind.or_unknown() == GpuKind::Discrete);
    if cards().any(|gpu| gpu.family.or_unknown() == GpuFamily::Unknown) {
        return missing(GRAPHICS_FAMILY);
    }
    if cards().all(|gpu| is_old_card(gpu.family.or_unknown())) {
        // The guide names this model for old GCN cards only.
        let known = cards().all(|gpu| gpu.family.or_unknown().is_older_gcn());
        return Ok((&l::D4, if known { Evidence::Verified } else { Evidence::Uncertain }));
    }
    let ladder = match family {
        Family::Amd => &l::D3,
        Family::ModernHedt => &l::D2_HEDT,
        _ => &l::D2,
    };
    Ok((ladder, Evidence::Verified))
}

/// Rows P1 to P9: a card next to running Intel graphics. `None` if no iMac fits.
fn paired_ladder(family: Family, cpu: &CpuInfo) -> Result<Option<&'static Ladder>, SmbiosError> {
    Ok(Some(match family {
        Family::Sandy => &l::P1,
        Family::Ivy => &l::P2,
        Family::Haswell => &l::P3,
        Family::Broadwell => &l::P4,
        Family::Skylake => &l::P5,
        Family::Kaby => &l::P6,
        Family::Coffee => &l::P7,
        Family::Comet if cores(cpu)? < 10 => &l::P8,
        Family::Comet => &l::P9,
        _ => return Ok(None),
    }))
}

/// Why no Mac fits a processor that shows the picture with its own Intel graphics.
fn no_ladder(family: Family, cpu: &CpuInfo) -> SmbiosError {
    match family {
        Family::Atom => SmbiosError::AtomUnsupported,
        Family::FirstCore => SmbiosError::GenerationUnsupported,
        // The big ones have no graphics of their own, so the scan contradicts itself.
        Family::OtherIntel if cpu.is_hedt() != Tri::Yes => SmbiosError::BuiltInGraphicsTooNew,
        _ => SmbiosError::NoRule,
    }
}

fn desktop_ladder(family: Family, cpu: &CpuInfo) -> Result<&'static Ladder, SmbiosError> {
    Ok(match family {
        Family::Sandy => &l::I1,
        Family::Ivy => &l::I2,
        Family::Haswell => &l::I3,
        Family::Broadwell => &l::I4,
        Family::Skylake => &l::I5,
        Family::Kaby => &l::I6,
        Family::Coffee => &l::I7,
        Family::Comet if cores(cpu)? < 10 => &l::I8,
        Family::Comet => &l::I9,
        // A processor for laptops in a desktop is built like a mini PC.
        Family::IceMobile => &l::M8,
        _ => return Err(no_ladder(family, cpu)),
    })
}

fn mini_ladder(family: Family, cpu: &CpuInfo) -> Result<&'static Ladder, SmbiosError> {
    Ok(match family {
        Family::Sandy if cores(cpu)? < 4 => &l::M1_TWO_CORES,
        Family::Sandy => &l::M1_FOUR_CORES,
        Family::Ivy if cores(cpu)? < 4 => &l::M2_TWO_CORES,
        Family::Ivy => &l::M2_FOUR_CORES,
        Family::Haswell => &l::M3,
        Family::Broadwell => &l::M4,
        Family::Skylake => &l::M5,
        Family::Kaby => &l::M6,
        Family::Coffee | Family::Comet => &l::M7,
        Family::IceMobile => &l::M8,
        _ => return Err(no_ladder(family, cpu)),
    })
}

fn laptop_ladder(family: Family, cpu: &CpuInfo) -> Result<&'static Ladder, SmbiosError> {
    let (low, high) = match family {
        Family::IceMobile => return Ok(&l::L15),
        // Clarksfield has no graphics of its own.
        Family::FirstCore if cpu.generation() == CpuGeneration::Westmere => return Ok(&l::L0),
        Family::Sandy => (&l::L1_LOW, &l::L1_HIGH),
        Family::Ivy => (&l::L2, &l::L3),
        Family::Haswell => (&l::L4, &l::L5),
        Family::Broadwell => (&l::L6_LOW, &l::L6_HIGH),
        Family::Skylake => (&l::L7, &l::L8),
        Family::Kaby => (&l::L9, &l::L10),
        Family::Coffee if !is_ninth_gen(cpu) => (&l::L11, &l::L12),
        // Ninth generation Coffee Lake, and Comet Lake.
        Family::Coffee | Family::Comet => (&l::L13, &l::L14),
        Family::Amd | Family::FirstCore | Family::OldHedt | Family::ModernHedt | Family::Atom | Family::OtherIntel => {
            return Err(no_ladder(family, cpu));
        }
    };
    Ok(if is_high_tier(cpu, family)? { high } else { low })
}

/// Coffee Lake sold as 9th generation. If the number is missing, the answer is "no",
/// because the older models cover more macOS releases.
fn is_ninth_gen(cpu: &CpuInfo) -> bool {
    cpu.generation() == CpuGeneration::CoffeeLake
        && cpu.sku.as_ref().is_some_and(|sku| {
            sku.line == SkuLine::Core
                && sku.number.len() == 4
                && sku.number.starts_with('9')
                && sku.number.bytes().all(|b| b.is_ascii_digit())
        })
}
