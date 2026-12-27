//! One rule for two crates (00, C03): `kexts` adds RestrictEvents, and `config` writes the
//! name that this kext shows. A second copy of the rule would sooner or later give one
//! without the other.

use crate::{CpuGeneration, CpuInfo, CpuVendor, SkuLine};

/// macOS shows a wrong name for this processor, so ours has to be written (05, section
/// 3.12.4): every AMD processor, everything that is not sold as "Core", and every Intel
/// processor newer than the last ones that Apple used. Tiger Lake and Lakefield belong to
/// these: OpCore Simplify writes their names too.
///
/// A processor that we do not know counts as yes, because the kext and the name do no harm.
pub fn needs_processor_name(cpu: &CpuInfo) -> bool {
    let vendor = match cpu.vendor.or_unknown() {
        CpuVendor::Other => cpu.generation().vendor(),
        vendor => vendor,
    };
    vendor != CpuVendor::Intel || !is_sold_as_core(cpu) || !is_known_to_macos(cpu.generation())
}

/// Intel processors from before Haswell whose clocks run apart: in laptops of ASUS, and the ones for workstations.
pub fn has_old_clocks(cpu: &CpuInfo, asus_laptop: bool) -> bool {
    use crate::CpuGeneration as G;
    cpu.vendor.or_unknown() == CpuVendor::Intel
        && match cpu.generation() {
            G::SandyBridge | G::IvyBridge => asus_laptop || cpu.is_hedt().is_yes(),
            G::Penryn | G::Nehalem | G::Westmere => asus_laptop,
            _ => false,
        }
}

/// From macOS 13.3 on, the drawing part of macOS takes a processor with F16C for one with AVX2 and crashes on
/// these. RestrictEvents hides F16C with the word `f16c` (its README and pull request 12, about Ivy Bridge). The
/// AMD families are our conclusion: they have the same two features. The first of them has no F16C, which changes nothing.
pub fn is_taken_for_avx2(cpu: &CpuInfo) -> bool {
    use crate::CpuGeneration as G;
    !cpu.features.avx2.is_yes() && matches!(cpu.generation(), G::IvyBridge | G::AmdFamily15h | G::AmdFamily16h)
}

fn is_sold_as_core(cpu: &CpuInfo) -> bool {
    match cpu.sku.as_ref().map(|sku| sku.line) {
        // A name that we could not take apart. The words decide.
        Some(SkuLine::Other) | None => {
            let names = [&cpu.brand_raw, &cpu.display_name];
            let mut words = names.into_iter().flat_map(|name| name.split(|c: char| !c.is_ascii_alphanumeric()));
            words.any(|word| word.eq_ignore_ascii_case("core"))
        }
        // The other lines named "Core" are newer than every Mac with an Intel processor.
        Some(line) => matches!(line, SkuLine::Core | SkuLine::CoreY),
    }
}

/// Up to Comet Lake and Ice Lake, the last Intel processors in a Mac. No `_` here: a new
/// generation must be decided, not guessed.
const fn is_known_to_macos(generation: CpuGeneration) -> bool {
    use CpuGeneration as G;
    match generation {
        G::Penryn | G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::Haswell | G::Broadwell | G::Skylake
        | G::CascadeLake | G::CooperLake | G::KabyLake | G::AmberLake | G::CoffeeLake | G::WhiskeyLake | G::CometLake
        | G::CannonLake | G::IceLake => true,
        G::TigerLake | G::RocketLake | G::Lakefield | G::AlderLake | G::RaptorLake | G::MeteorLake | G::LunarLake
        | G::ArrowLake | G::PantherLake | G::SapphireRapidsOrNewer | G::IntelAtom => false,
        G::AmdFamily15h | G::AmdFamily16h | G::Zen | G::ZenPlus | G::Zen2 | G::Zen3 | G::Zen3Plus | G::Zen4 | G::Zen5
        | G::Unknown => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CpuCodename, CpuSku, Fact};

    fn cpu(codename: CpuCodename, brand: &str) -> CpuInfo {
        CpuInfo {
            vendor: Fact::measured(codename.vendor(), "test"),
            codename: Fact::measured(codename, "test"),
            brand_raw: brand.into(),
            ..CpuInfo::default()
        }
    }

    /// Every code name, with an ordinary "Core i7" name.
    #[test]
    fn every_code_name_is_decided() {
        use CpuCodename as C;
        let first = CpuCodename::ALL.iter().position(|c| *c == C::Penryn).unwrap();
        let last = CpuCodename::ALL.iter().position(|c| *c == C::IceLakeSp).unwrap();
        for (at, codename) in CpuCodename::ALL.iter().copied().enumerate() {
            let expected = !(first..=last).contains(&at);
            assert_eq!(needs_processor_name(&cpu(codename, "Intel(R) Core(TM) i7-1234")), expected, "{codename:?}");
        }
        for new in [C::TigerLakeH, C::TigerLakeUp3, C::TigerLakeB, C::Lakefield, C::RocketLakeS, C::AlderLakeN, C::Unknown] {
            assert!(needs_processor_name(&cpu(new, "Intel(R) Core(TM) i7-1234")), "{new:?}");
        }
        assert!(!needs_processor_name(&cpu(C::IceLakeU, "Intel(R) Core(TM) i7-1065G7")));
    }

    #[test]
    fn other_product_lines_need_a_name() {
        let comet = |brand| needs_processor_name(&cpu(CpuCodename::CometLakeS, brand));
        assert!(!comet("Intel(R) Core(TM) i5-10400 CPU @ 2.90GHz"));
        assert!(comet("Intel(R) Pentium(R) Gold G6400 CPU @ 4.00GHz") && comet("Intel(R) Xeon(R) W-1250"));
        // "Core" as a part of another word is no brand, and an empty name tells nothing.
        assert!(comet("Intel Hexacore") && comet(""));
        assert!(needs_processor_name(&cpu(CpuCodename::Vermeer, "AMD Ryzen 5 5600X 6-Core Processor")));
    }

    #[test]
    fn the_product_line_wins_over_the_words() {
        let mut cpu = cpu(CpuCodename::CometLakeS, "");
        let sku = |line| Some(CpuSku { line, number: "1".into(), prefix: None, suffix: None, version: None });
        for (line, expected) in [(SkuLine::Core, false), (SkuLine::CoreY, false), (SkuLine::Xeon, true), (SkuLine::PentiumCeleron, true)] {
            cpu.sku = sku(line);
            assert_eq!(needs_processor_name(&cpu), expected, "{line:?}");
        }
        // A line that we could not read says nothing. Then the words count.
        (cpu.sku, cpu.brand_raw) = (sku(SkuLine::Other), "Intel(R) Core(TM) i5-10400".into());
        assert!(!needs_processor_name(&cpu));
    }

    #[test]
    fn processors_that_macos_takes_for_newer_ones() {
        use CpuCodename as C;
        for (codename, expected) in [
            (C::IvyBridge, true), (C::IvyBridgeE, true), (C::AmdFamily15h, true), (C::AmdFamily16h, true),
            (C::SandyBridge, false), (C::Lynnfield, false), (C::Haswell, false), (C::SummitRidge, false),
        ] {
            let mut cpu = cpu(codename, "Example");
            assert_eq!(is_taken_for_avx2(&cpu), expected, "{codename:?}");
            // The last AMD processors of these families have both.
            cpu.features.avx2 = crate::Tri::Yes;
            assert!(!is_taken_for_avx2(&cpu), "{codename:?}");
        }
    }

    /// A report may leave out the vendor. The code name tells it.
    #[test]
    fn a_missing_vendor_follows_the_code_name() {
        let mut intel = cpu(CpuCodename::CometLakeS, "Intel(R) Core(TM) i5-10400");
        intel.vendor = Fact::default();
        assert!(!needs_processor_name(&intel));
        assert!(needs_processor_name(&CpuInfo::default()));
    }
}
