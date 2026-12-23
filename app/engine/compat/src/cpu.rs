//! The processor (spec 02, step 2).

use hackbook_types::{
    BlockerCode, CpuCodename, CpuGeneration, CpuInfo, CpuSegment, CpuVendor, Evidence, FormFactor, HardwareProfile,
    Need, SkuLine, Tri,
};

use crate::cells::{Cells, ALL, KX, NC, NS, NX, TC, TX};

pub(crate) struct Processor {
    pub cells: Cells,
    pub known: bool,
    pub blocker: Option<BlockerCode>,
}

pub(crate) fn check(profile: &HardwareProfile) -> Processor {
    let cpu = &profile.cpu;
    let blocked = |code, known| Processor { cells: Cells::none(), known, blocker: Some(code) };

    // A clear no decides, whatever else is missing.
    if is_64_bit(cpu).is_no() {
        return blocked(BlockerCode::CpuNotSupported, true);
    }
    if cpu.features.sse4_2.is_no() {
        return blocked(BlockerCode::CpuTooOld, true);
    }
    let vendor = vendor(cpu);
    let features = is_64_bit(cpu).and(cpu.features.sse4_2);
    if vendor == CpuVendor::Other || !features.is_yes() || cpu.features.avx2.is_unknown() {
        // Neither a yes nor a no. The careful cells let the user see the rest of the report,
        // and the blocker stops the build.
        let cells = Cells::new("02.1.3", Evidence::Uncertain, &[(ALL, NX)]);
        return Processor { cells, ..blocked(BlockerCode::CpuFeaturesUnknown, false) };
    }

    let mut cells = base(profile, vendor);
    if cpu.features.avx2.is_no() {
        // Ventura and newer need AVX2, or files that CryptexFixup brings back.
        let workaround = Cells::new("02.C3", Evidence::Verified, &[(22..=25, KX)]);
        for (release, mut cell) in workaround.need(22..=25, Need::CryptexFixup).0 {
            if let Some(old) = cells.0.get(&release) {
                cell.needs.extend(old.needs.iter().copied());
                cell.evidence = cell.evidence.min(old.evidence);
                cells.0.insert(release, cell);
            }
        }
    }
    Processor { cells, known: cpu.generation() != CpuGeneration::Unknown || family(cpu).is_some(), blocker: None }
}

/// Every processor with a code name in our list is a 64-bit one, and so is every one
/// with AVX2. Reports often leave the flag itself out.
fn is_64_bit(cpu: &CpuInfo) -> Tri {
    let implied = cpu.codename.or_unknown().is_known() || cpu.features.avx2.is_yes();
    if cpu.features.x86_64.is_unknown() && implied { Tri::Yes } else { cpu.features.x86_64 }
}

pub(crate) fn vendor(cpu: &CpuInfo) -> CpuVendor {
    match cpu.vendor.or_unknown() {
        CpuVendor::Other => cpu.codename.or_unknown().vendor(),
        vendor => vendor,
    }
}

/// The AMD family from the signature, for processors without a known code name.
fn family(cpu: &CpuInfo) -> Option<CpuGeneration> {
    let amd = vendor(cpu) == CpuVendor::Amd;
    match cpu.signature.filter(|_| amd)?.family {
        0x15 => Some(CpuGeneration::AmdFamily15h),
        0x16 => Some(CpuGeneration::AmdFamily16h),
        0x17 => Some(CpuGeneration::Zen),
        0x19 => Some(CpuGeneration::Zen3),
        0x1a => Some(CpuGeneration::Zen5),
        _ => None,
    }
}

/// An Intel processor that we can't place. No Mac model can be chosen for it, and the user can't
/// tell us more. The AMD models do not depend on the generation.
pub(crate) fn is_unplaced_intel(cpu: &CpuInfo) -> bool {
    vendor(cpu) != CpuVendor::Amd && cpu.codename.or_unknown().generation() == CpuGeneration::Unknown
}

/// Celeron, Pentium and Atom. Their built-in graphics never work (rule I2).
pub(crate) fn is_low_end(cpu: &CpuInfo) -> bool {
    let brand = format!("{} {}", cpu.brand_raw, cpu.display_name).to_ascii_lowercase();
    ["celeron", "pentium", "atom"].iter().any(|word| brand.contains(word))
        || cpu.sku.as_ref().is_some_and(|sku| sku.line == SkuLine::PentiumCeleron)
}

fn base(profile: &HardwareProfile, vendor: CpuVendor) -> Cells {
    use CpuGeneration as G;
    let cpu = &profile.cpu;
    let codename = cpu.codename.or_unknown();
    let segment = match cpu.segment.or_unknown() {
        CpuSegment::Unknown => codename.segment(),
        segment => segment,
    };
    let all = |evidence, kind| Cells::new("02.C4", evidence, &[(ALL, kind)]);
    let as_comet_lake = |evidence, kind| all(evidence, kind).need(ALL, Need::CometLakeCpuIdentity);
    // `Other` cannot happen here, and the Intel rows end in a careful default.
    if vendor == CpuVendor::Amd {
        let mobile = match segment {
            CpuSegment::Mobile | CpuSegment::Server | CpuSegment::Embedded => true,
            CpuSegment::Unknown => profile.form_factor.or_unknown() != FormFactor::Desktop,
            CpuSegment::Desktop | CpuSegment::Hedt => false,
        };
        let generation = match codename.generation() {
            G::Unknown => family(cpu).unwrap_or_default(),
            generation => generation,
        };
        let cells = match generation {
            G::AmdFamily15h | G::AmdFamily16h => all(Evidence::Verified, NC),
            G::Zen | G::ZenPlus | G::Zen2 | G::Zen3 | G::Zen3Plus | G::Zen4 if mobile => all(Evidence::Uncertain, NC),
            G::Zen | G::ZenPlus | G::Zen2 | G::Zen3 | G::Zen3Plus | G::Zen4 => all(Evidence::Verified, NS),
            _ => all(Evidence::Uncertain, NX),
        };
        return cells.need(ALL, Need::AmdKernelPatches);
    }

    let small = is_low_end(cpu) || cpu.sku.as_ref().is_some_and(|sku| sku.line == SkuLine::IntelN);
    if small && segment != CpuSegment::Desktop || codename == CpuCodename::AlderLakeN {
        let cells = all(Evidence::Uncertain, NX);
        // The newer ones need the same identity as their bigger relatives.
        return if poses_as_comet_lake(codename.generation()) {
            cells.need(ALL, Need::CometLakeCpuIdentity)
        } else {
            cells
        };
    }
    // Before Catalina, no source names an id for these that fits (config, rule 05.CE-09).
    let careful = |cells: Cells| cells.at_most(17..=18, Evidence::Uncertain);
    match codename.generation() {
        // macOS does not know a Pentium or Celeron from Haswell on. That the id we give it fits is
        // our conclusion (config, rule 05.CE-10). Before Catalina, Comet Lake has another one.
        G::CometLake if small => all(Evidence::Verified, NS).at_most(19..=25, Evidence::Uncertain),
        G::Haswell | G::Broadwell | G::Skylake | G::KabyLake | G::CoffeeLake if small => all(Evidence::Uncertain, NS),
        G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::Haswell | G::Broadwell | G::Skylake
        | G::CascadeLake | G::KabyLake | G::AmberLake | G::CoffeeLake | G::WhiskeyLake | G::CometLake => {
            all(Evidence::Verified, NS)
        }
        G::IceLake if codename != CpuCodename::IceLakeSp => careful(all(Evidence::Verified, NS)),
        G::RocketLake | G::AlderLake => careful(as_comet_lake(Evidence::Verified, TC)),
        G::TigerLake | G::RaptorLake => careful(as_comet_lake(Evidence::ReferenceOnly, TC)),
        G::MeteorLake | G::LunarLake | G::ArrowLake => careful(as_comet_lake(Evidence::ReferenceOnly, TX)),
        G::PantherLake | G::SapphireRapidsOrNewer => as_comet_lake(Evidence::Uncertain, TX),
        // Cooper Lake, Ice Lake servers, Cannon Lake, Lakefield, Atom, and what we do not know.
        _ => all(Evidence::Uncertain, NX),
    }
}

fn poses_as_comet_lake(generation: CpuGeneration) -> bool {
    use CpuGeneration as G;
    matches!(generation, G::TigerLake | G::RocketLake | G::AlderLake | G::RaptorLake)
}
