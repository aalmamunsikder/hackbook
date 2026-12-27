//! The processor: names, generations, features and core counts.

use serde::{Deserialize, Serialize};

use crate::{Fact, PciId, Tri};

hw_enum! {
    CpuVendor { Intel, Amd } or Other
}

hw_enum! {
    /// Where a processor is sold. It does not tell the shape of the PC: many mini
    /// PCs have a mobile processor.
    CpuSegment { Mobile, Desktop, Hedt, Server, Embedded } or Unknown
}

hw_enum! {
    /// Groups of code names that most rules care about. Rules must use this or
    /// [`CpuCodename`], never the position in a list.
    CpuGeneration {
        Penryn,
        Nehalem,
        Westmere,
        SandyBridge,
        IvyBridge,
        Haswell,
        Broadwell,
        Skylake,
        CascadeLake,
        CooperLake,
        KabyLake,
        AmberLake,
        CoffeeLake,
        WhiskeyLake,
        CometLake,
        CannonLake,
        IceLake,
        TigerLake,
        RocketLake,
        Lakefield,
        AlderLake,
        RaptorLake,
        MeteorLake,
        LunarLake,
        ArrowLake,
        PantherLake,
        /// Sapphire Rapids and later server processors.
        SapphireRapidsOrNewer,
        /// Bay Trail to Jasper Lake: the small, slow Intel processors.
        IntelAtom,
        AmdFamily15h,
        AmdFamily16h,
        Zen,
        ZenPlus,
        Zen2,
        Zen3,
        Zen3Plus,
        Zen4,
        Zen5,
    } or Unknown
}

impl CpuGeneration {
    /// `Other` when the generation is unknown.
    pub const fn vendor(self) -> CpuVendor {
        use CpuGeneration as G;
        match self {
            G::Unknown => CpuVendor::Other,
            G::AmdFamily15h | G::AmdFamily16h | G::Zen | G::ZenPlus | G::Zen2 | G::Zen3 | G::Zen3Plus | G::Zen4
            | G::Zen5 => CpuVendor::Amd,
            _ => CpuVendor::Intel,
        }
    }

    /// Every processor of the generation has the random number command RDRAND, so it can run Apple's `HfsPlus.efi`.
    /// False if some have none, as with the i3 and Celeron of Ivy Bridge, or if the generation is unknown.
    pub const fn has_random_numbers(self) -> bool {
        use CpuGeneration as G;
        !matches!(
            self,
            G::Unknown | G::Penryn | G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::AmdFamily15h | G::AmdFamily16h
        )
    }
}

/// One table for everything that follows from the code name alone.
macro_rules! codenames {
    ($($variant:ident $name:literal $generation:ident $segment:ident $platform:ident;)+) => {
        hw_enum! {
            /// Code name of a processor. The spelling of [`CpuCodename::legacy_name`]
            /// is the one in OpCore Simplify and Hardware Sniffer.
            CpuCodename { $($variant,)+ } or Unknown
        }

        impl CpuCodename {
            const fn row(self) -> (&'static str, CpuGeneration, CpuSegment, bool) {
                match self {
                    $(CpuCodename::$variant => {
                        ($name, CpuGeneration::$generation, CpuSegment::$segment, codenames!(@$platform))
                    })+
                    CpuCodename::Unknown => ("Unknown", CpuGeneration::Unknown, CpuSegment::Unknown, false),
                }
            }
        }
    };
    (@big) => { true };
    (@normal) => { false };
}

// Variant, spelling in the reference, generation, segment, platform.
// The segment is Unknown where only the model number can tell.
// "big" marks high-end desktop and server platforms, which need their own rules.
codenames! {
    Penryn "Penryn" Penryn Unknown normal;
    Gainestown "Gainestown" Nehalem Server big;
    Bloomfield "Bloomfield" Nehalem Hedt big;
    JasperForest "Jasper Forest" Nehalem Server big;
    Clarksfield "Clarksfield" Nehalem Mobile normal;
    Lynnfield "Lynnfield" Nehalem Desktop normal;
    Beckton "Beckton" Nehalem Server big;
    Arrandale "Arrandale" Westmere Mobile normal;
    Clarkdale "Clarkdale" Westmere Desktop normal;
    WestmereEp "Westmere-EP" Westmere Server big;
    Gulftown "Gulftown" Westmere Hedt big;
    WestmereEx "Westmere-EX" Westmere Server big;
    SandyBridge "Sandy Bridge" SandyBridge Unknown normal;
    SandyBridgeE "Sandy Bridge-E" SandyBridge Unknown big;
    IvyBridge "Ivy Bridge" IvyBridge Unknown normal;
    IvyBridgeE "Ivy Bridge-E" IvyBridge Unknown big;
    Haswell "Haswell" Haswell Desktop normal;
    HaswellH "Haswell-H" Haswell Unknown normal;
    HaswellUlt "Haswell-ULT" Haswell Mobile normal;
    HaswellUlx "Haswell-ULX" Haswell Mobile normal;
    HaswellE "Haswell-E" Haswell Unknown big;
    HaswellEp "Haswell-EP" Haswell Unknown big;
    HaswellEx "Haswell-EX" Haswell Unknown big;
    Broadwell "Broadwell" Broadwell Desktop normal;
    BroadwellH "Broadwell-H" Broadwell Mobile normal;
    BroadwellU "Broadwell-U" Broadwell Mobile normal;
    BroadwellY "Broadwell-Y" Broadwell Mobile normal;
    BroadwellE "Broadwell-E" Broadwell Unknown big;
    BroadwellD "Broadwell-D" Broadwell Server big;
    Skylake "Skylake" Skylake Unknown normal;
    SkylakeX "Skylake-X" Skylake Unknown big;
    CascadeLakeX "Cascade Lake-X" CascadeLake Hedt big;
    CascadeLakeW "Cascade Lake-W" CascadeLake Hedt big;
    CascadeLakeP "Cascade Lake-P" CascadeLake Server big;
    CooperLake "Cooper Lake" CooperLake Server big;
    KabyLake "Kaby Lake" KabyLake Unknown normal;
    KabyLakeH "Kaby Lake-H" KabyLake Mobile normal;
    KabyLakeR "Kaby Lake-R" KabyLake Mobile normal;
    KabyLakeG "Kaby Lake-G" KabyLake Mobile normal;
    KabyLakeX "Kaby Lake-X" KabyLake Hedt big;
    AmberLakeY "Amber Lake-Y" AmberLake Mobile normal;
    CoffeeLakeS "Coffee Lake-S" CoffeeLake Desktop normal;
    CoffeeLakeE "Coffee Lake-E" CoffeeLake Server normal;
    CoffeeLakeH "Coffee Lake-H" CoffeeLake Mobile normal;
    CoffeeLakeU "Coffee Lake-U" CoffeeLake Mobile normal;
    WhiskeyLakeU "Whiskey Lake-U" WhiskeyLake Mobile normal;
    CometLakeS "Comet Lake-S" CometLake Desktop normal;
    CometLakeW "Comet Lake-W" CometLake Desktop normal;
    CometLakeH "Comet Lake-H" CometLake Mobile normal;
    CometLakeU "Comet Lake-U" CometLake Mobile normal;
    CannonLakeU "Cannon Lake-U" CannonLake Mobile normal;
    IceLakeU "Ice Lake-U" IceLake Mobile normal;
    IceLakeSp "Ice Lake-SP" IceLake Server big;
    TigerLakeH "Tiger Lake-H" TigerLake Mobile normal;
    TigerLakeH35 "Tiger Lake-H35" TigerLake Mobile normal;
    TigerLakeUp3 "Tiger Lake-UP3" TigerLake Mobile normal;
    TigerLakeUp4 "Tiger Lake-UP4" TigerLake Mobile normal;
    TigerLakeB "Tiger Lake-B" TigerLake Desktop normal;
    RocketLakeS "Rocket Lake-S" RocketLake Desktop normal;
    RocketLakeE "Rocket Lake-E" RocketLake Server normal;
    Lakefield "Lakefield" Lakefield Mobile normal;
    AlderLakeS "Alder Lake-S" AlderLake Desktop normal;
    AlderLakeHx "Alder Lake-HX" AlderLake Mobile normal;
    AlderLakeH "Alder Lake-H" AlderLake Mobile normal;
    AlderLakeP "Alder Lake-P" AlderLake Mobile normal;
    AlderLakeU "Alder Lake-U" AlderLake Mobile normal;
    AlderLakeN "Alder Lake-N" AlderLake Mobile normal;
    RaptorLakeS "Raptor Lake-S" RaptorLake Desktop normal;
    RaptorLakeE "Raptor Lake-E" RaptorLake Server normal;
    RaptorLakeHx "Raptor Lake-HX" RaptorLake Mobile normal;
    RaptorLakeH "Raptor Lake-H" RaptorLake Mobile normal;
    RaptorLakePx "Raptor Lake-PX" RaptorLake Mobile normal;
    RaptorLakeP "Raptor Lake-P" RaptorLake Mobile normal;
    RaptorLakeU "Raptor Lake-U" RaptorLake Mobile normal;
    MeteorLakeH "Meteor Lake-H" MeteorLake Mobile normal;
    MeteorLakeU "Meteor Lake-U" MeteorLake Mobile normal;
    LunarLake "Lunar Lake" LunarLake Mobile normal;
    ArrowLakeS "Arrow Lake-S" ArrowLake Desktop normal;
    ArrowLakeHx "Arrow Lake-HX" ArrowLake Mobile normal;
    ArrowLakeH "Arrow Lake-H" ArrowLake Mobile normal;
    ArrowLakeU "Arrow Lake-U" ArrowLake Mobile normal;
    PantherLake "Panther Lake" PantherLake Mobile normal;
    SapphireRapids "Sapphire Rapids" SapphireRapidsOrNewer Server big;
    EmeraldRapids "Emerald Rapids" SapphireRapidsOrNewer Server big;
    GraniteRapids "Granite Rapids" SapphireRapidsOrNewer Server big;
    BayTrail "Bay Trail" IntelAtom Mobile normal;
    CherryTrail "Cherry Trail" IntelAtom Mobile normal;
    ApolloLake "Apollo Lake" IntelAtom Mobile normal;
    GeminiLake "Gemini Lake" IntelAtom Mobile normal;
    ElkhartLake "Elkhart Lake" IntelAtom Mobile normal;
    JasperLake "Jasper Lake" IntelAtom Mobile normal;

    AmdFamily15h "AMD Family 15h" AmdFamily15h Unknown normal;
    AmdFamily16h "AMD Family 16h" AmdFamily16h Unknown normal;
    SummitRidge "Summit Ridge" Zen Desktop normal;
    Whitehaven "Whitehaven" Zen Hedt big;
    Naples "Naples" Zen Server big;
    RavenRidge "Raven Ridge" Zen Unknown normal;
    GreatHornedOwl "Great Horned Owl" Zen Embedded normal;
    Dali "Dali" Zen Unknown normal;
    BandedKestrel "Banded Kestrel" Zen Embedded normal;
    PinnacleRidge "Pinnacle Ridge" ZenPlus Desktop normal;
    Colfax "Colfax" ZenPlus Hedt big;
    Picasso "Picasso" ZenPlus Unknown normal;
    RiverHawk "River Hawk" ZenPlus Embedded normal;
    Matisse "Matisse" Zen2 Desktop normal;
    CastlePeak "Castle Peak" Zen2 Hedt big;
    Rome "Rome" Zen2 Server big;
    // Only a name in the reference list. Nothing we read says what it is.
    Cardinal "Cardinal" Unknown Unknown normal;
    Renoir "Renoir" Zen2 Unknown normal;
    GreyHawk "Grey Hawk" Zen2 Embedded normal;
    Lucienne "Lucienne" Zen2 Mobile normal;
    VanGogh "Van Gogh" Zen2 Mobile normal;
    Mendocino "Mendocino" Zen2 Mobile normal;
    Vermeer "Vermeer" Zen3 Desktop normal;
    Milan "Milan" Zen3 Server big;
    Chagall "Chagall" Zen3 Hedt big;
    Cezanne "Cezanne" Zen3 Unknown normal;
    Barcelo "Barcelo" Zen3 Mobile normal;
    BarceloR "Barcelo-R" Zen3 Mobile normal;
    Rembrandt "Rembrandt" Zen3Plus Mobile normal;
    RembrandtR "Rembrandt-R" Zen3Plus Mobile normal;
    V3000 "V3000" Zen3Plus Embedded normal;
    Raphael "Raphael" Zen4 Desktop normal;
    StormPeak "Storm Peak" Zen4 Hedt big;
    Genoa "Genoa" Zen4 Server big;
    Bergamo "Bergamo" Zen4 Server big;
    DragonRange "Dragon Range" Zen4 Mobile normal;
    Phoenix "Phoenix" Zen4 Unknown normal;
    HawkPoint "Hawk Point" Zen4 Unknown normal;
    GraniteRidge "Granite Ridge" Zen5 Desktop normal;
    ShimadaPeak "Shimada Peak" Zen5 Hedt big;
    Turin "Turin" Zen5 Server big;
    FireRange "Fire Range" Zen5 Mobile normal;
    StrixPoint "Strix Point" Zen5 Mobile normal;
    KrackanPoint "Krackan Point" Zen5 Mobile normal;
    StrixHalo "Strix Halo" Zen5 Mobile normal;
}

impl CpuCodename {
    /// The spelling that OpCore Simplify and Hardware Sniffer use.
    pub const fn legacy_name(self) -> &'static str {
        self.row().0
    }

    /// Reads that spelling, ignoring case and outer spaces. `None` if we do not know the name.
    pub fn from_legacy_name(name: &str) -> Option<CpuCodename> {
        let name = name.trim();
        CpuCodename::ALL
            .iter()
            .copied()
            .find(|codename| codename.is_known() && codename.legacy_name().eq_ignore_ascii_case(name))
    }

    pub const fn is_known(self) -> bool {
        !matches!(self, CpuCodename::Unknown)
    }

    pub const fn generation(self) -> CpuGeneration {
        self.row().1
    }

    /// The segment as far as the name decides it, otherwise `Unknown`.
    /// [`CpuInfo::segment`] also looks at the model number, so prefer that.
    pub const fn segment(self) -> CpuSegment {
        self.row().2
    }

    /// True for high-end desktop and server platforms of Intel and AMD, including
    /// the X58 generation. Small servers on a normal desktop socket are not in it.
    /// False for `Unknown`, so check [`CpuCodename::is_known`] first.
    pub const fn is_hedt(self) -> bool {
        self.row().3
    }

    pub const fn vendor(self) -> CpuVendor {
        self.generation().vendor()
    }
}

/// Everything about the processor that rules need.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CpuInfo {
    pub vendor: Fact<CpuVendor>,
    /// The name as the processor reports it.
    pub brand_raw: String,
    /// The same without `(R)`, `(TM)` and double spaces.
    pub display_name: String,
    /// Family, model and stepping are decoded and decimal. An imported report has none.
    pub signature: Option<CpuSignature>,
    pub codename: Fact<CpuCodename>,
    pub segment: Fact<CpuSegment>,
    pub sku: Option<CpuSku>,
    pub features: CpuFeatures,
    pub topology: CpuTopology,
}

impl CpuInfo {
    pub fn generation(&self) -> CpuGeneration {
        self.codename.or_unknown().generation()
    }

    /// Unknown when the code name is unknown.
    pub fn is_hedt(&self) -> Tri {
        let codename = self.codename.or_unknown();
        if codename.is_known() { codename.is_hedt().into() } else { Tri::Unknown }
    }
}

/// Display family, display model and stepping from CPUID leaf 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CpuSignature {
    pub family: u16,
    pub model: u16,
    pub stepping: u8,
}

/// The parts of a model name. `i5-8250U` has number `8250` and suffix `U`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuSku {
    pub line: SkuLine,
    /// Digits, or hex digits for some EPYC models. Kept as text: `9015` and `015` differ.
    pub number: String,
    /// Letters before the number: `G` in `Pentium G4560`, `Q` in `i7 Q 720`, `E3` in `Xeon E3-1230`.
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    /// `3` for `E3-1230 v3`.
    pub version: Option<u8>,
}

hw_enum! {
    /// The product line, one value for each row of the name table in spec 01.
    SkuLine {
        CoreUltra,
        CoreN,
        CoreY,
        /// Core i3, i5, i7, i9 and m3, m5, m7.
        Core,
        /// The names without an `i`: Core 3, 5, 7, 9.
        CoreNew,
        Xeon,
        PentiumCeleron,
        IntelN,
        RyzenAi,
        Threadripper,
        Ryzen,
        Epyc,
        Athlon,
    } or Other
}

/// Features from CPUID. Each is a [`Tri`], because a report can leave them out,
/// and "not mentioned" must not turn into "too old for macOS".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CpuFeatures {
    /// 64-bit mode.
    pub x86_64: Tri,
    pub sse: Tri,
    pub sse2: Tri,
    pub sse3: Tri,
    pub ssse3: Tri,
    pub sse4_1: Tri,
    pub sse4_2: Tri,
    /// An AMD feature that has nothing to do with SSE4.1 or SSE4.2.
    pub sse4a: Tri,
    pub avx: Tri,
    pub avx2: Tri,
    pub avx512f: Tri,
    /// Also set on normal PCs with Windows security features. Not a proof of a virtual machine.
    pub hypervisor: Tri,
}

/// Core counts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CpuTopology {
    pub packages: Fact<u16>,
    /// Real cores in all packages, never threads. The AMD kernel patches need the exact number.
    pub physical_cores: Fact<u16>,
    pub logical_processors: Option<u16>,
    /// Only on processors with two kinds of core.
    pub performance_cores: Option<u16>,
    pub efficiency_cores: Option<u16>,
    /// How many thread numbers the processor keeps free for itself (CPUID leaf 1, `ebx` bits 23
    /// to 16). macOS divides by it when it starts. `None` if nobody asked the processor.
    pub thread_numbers: Option<u8>,
}

hw_enum! {
    /// Chipsets that need the same settings (spec 05, section 4.1).
    ChipsetClass {
        /// 5 to 200 series, desktop and mobile.
        IntelOld,
        Intel300,
        Intel400,
        IceLake,
        Intel500,
        Intel600,
        Intel700,
        /// X79 and X99.
        IntelHedtOld,
        /// X299 and its server relatives.
        IntelHedtModern,
        Amd300,
        Amd400,
        Amd500,
        /// TRX40 and WRX80.
        Trx40,
        /// TRX50 and WRX90.
        AmdHedtModern,
        Amd600,
        Amd800,
        /// We know the chipset, and it is in none of the classes above.
        Unsupported,
    } or Unknown
}

/// The chipset of the motherboard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chipset {
    /// A name from the chipset table: `Z390`, `B550`, `500 Series`.
    pub name: String,
    pub class: ChipsetClass,
    pub precision: ChipsetPrecision,
    /// The bridge chip we recognised it by, if that was the clue.
    pub lpc_id: Option<PciId>,
}

hw_enum! {
    ChipsetPrecision {
        Exact,
        /// Only the family is known, such as "500 Series".
        SeriesOnly,
    } or Unknown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UnknownReason;

    #[test]
    fn legacy_names_are_unique_and_can_be_read_back() {
        for codename in CpuCodename::ALL.iter().copied().filter(|c| c.is_known()) {
            assert_eq!(CpuCodename::from_legacy_name(codename.legacy_name()), Some(codename));
        }
        assert_eq!(CpuCodename::from_legacy_name(" coffee lake-s "), Some(CpuCodename::CoffeeLakeS));
        for unknown in ["", "Unknown", "Coffee Lake", "Coffee Lake-S2"] {
            assert_eq!(CpuCodename::from_legacy_name(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn code_names_decide_the_generation() {
        assert_eq!(CpuCodename::CoffeeLakeS.generation(), CpuGeneration::CoffeeLake);
        assert_eq!(CpuCodename::Renoir.generation(), CpuGeneration::Zen2);
        assert_eq!(CpuCodename::Vermeer.vendor(), CpuVendor::Amd);
        assert_eq!(CpuCodename::Haswell.vendor(), CpuVendor::Intel);
        assert_eq!(CpuCodename::Unknown.vendor(), CpuVendor::Other);
    }

    #[test]
    fn a_generation_with_exceptions_has_no_random_numbers() {
        use CpuCodename as C;
        let has = |codename: C| codename.generation().has_random_numbers();
        for old in [C::Unknown, C::Cardinal, C::Penryn, C::Gulftown, C::SandyBridgeE, C::IvyBridge, C::IvyBridgeE, C::AmdFamily15h, C::AmdFamily16h] {
            assert!(!has(old), "{old:?}");
        }
        for new in [C::Haswell, C::BayTrail, C::CometLakeS, C::SummitRidge, C::GraniteRidge] {
            assert!(has(new), "{new:?}");
        }
    }

    #[test]
    fn high_end_platforms() {
        use CpuCodename as C;
        for big in [C::SandyBridgeE, C::HaswellEp, C::SkylakeX, C::CascadeLakeW, C::CastlePeak, C::Milan] {
            assert!(big.is_hedt(), "{big:?}");
        }
        // Haswell Xeon E3 and Coffee Lake Xeon E sit on normal desktop boards.
        for normal in [C::Haswell, C::CoffeeLakeE, C::RocketLakeE, C::Vermeer, C::Unknown] {
            assert!(!normal.is_hedt(), "{normal:?}");
        }
        // The segment and the flag must not contradict each other.
        for codename in C::ALL.iter().copied().filter(|c| c.segment() == CpuSegment::Hedt) {
            assert!(codename.is_hedt(), "{codename:?}");
        }
    }

    #[test]
    fn an_unknown_processor_stays_unknown() {
        let cpu = CpuInfo { codename: Fact::unknown(UnknownReason::NotInTable), ..CpuInfo::default() };
        assert_eq!(cpu.is_hedt(), Tri::Unknown);
        assert_eq!(cpu.generation(), CpuGeneration::Unknown);
        assert_eq!(cpu.vendor.or_unknown(), CpuVendor::Other);
        assert!(cpu.features.sse4_2.is_unknown() && cpu.features.avx2.is_unknown());
        assert_eq!(cpu.topology.physical_cores.value(), None);
    }

    #[test]
    fn missing_features_in_a_file_are_unknown() {
        let features: CpuFeatures = serde_json::from_str(r#"{"sse4a":"yes"}"#).unwrap();
        assert_eq!((features.sse4a, features.sse4_1, features.sse4_2), (Tri::Yes, Tri::Unknown, Tri::Unknown));
    }

    #[test]
    fn processor_facts_survive_a_round_trip() {
        let cpu = CpuInfo {
            vendor: Fact::measured(CpuVendor::Intel, "cpuid"),
            brand_raw: "Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz".into(),
            display_name: "Intel Core i7-8700K".into(),
            signature: Some(CpuSignature { family: 6, model: 158, stepping: 10 }),
            codename: Fact::measured(CpuCodename::CoffeeLakeS, "cpuid"),
            segment: Fact::inferred(CpuSegment::Desktop, "sku"),
            sku: Some(CpuSku {
                line: SkuLine::Core,
                number: "8700".into(),
                prefix: None,
                suffix: Some("K".into()),
                version: None,
            }),
            features: CpuFeatures { avx2: Tri::Yes, avx512f: Tri::No, ..CpuFeatures::default() },
            topology: CpuTopology { physical_cores: Fact::measured(6, "sysfs"), ..CpuTopology::default() },
        };
        let json = serde_json::to_string(&cpu).unwrap();
        assert_eq!(serde_json::from_str::<CpuInfo>(&json).unwrap(), cpu);
    }
}
