//! The few questions that the rules ask about a PC, answered once.

use hackbook_types::{
    Chipset, ChipsetClass, CpuCodename, CpuGeneration, CpuInfo, CpuSegment, CpuVendor, Evidence, FormFactor, HardwareProfile,
    SkuLine, Tri,
};

use crate::tables::{Maker, Shape};
use crate::ConfigError;

pub(crate) struct Pc<'a> {
    pub profile: &'a HardwareProfile,
    pub vendor: CpuVendor,
    pub codename: CpuCodename,
    pub generation: CpuGeneration,
    pub shape: Shape,
    /// Intel's own mini PC, or one that is called like it.
    pub nuc: bool,
    pub maker: Maker,
    /// Also one with the name of another maker.
    pub chromebook: bool,
    pub chipset: Option<&'a Chipset>,
    pub class: ChipsetClass,
    /// `Uncertain` when the class was only worked out from the processor.
    pub class_evidence: Evidence,
    /// A 9th generation Intel processor or newer.
    pub new_core: Tri,
}

impl<'a> Pc<'a> {
    pub fn new(profile: &'a HardwareProfile) -> Result<Self, ConfigError> {
        let codename = profile.cpu.codename.or_unknown();
        let generation = codename.generation();
        let vendor = generation.vendor();
        if vendor == CpuVendor::Other {
            return Err(ConfigError::UnknownProcessor);
        }
        let form = profile.form_factor.or_unknown();
        // Some makers call their mini PC a desktop. The names of these are well known.
        let nuc = matches!(form, FormFactor::Desktop | FormFactor::MiniPc) && profile.board.has_word_start("NUC");
        let shape = match form {
            _ if nuc => Shape::MiniPc,
            // A small case with the parts of a big one: the screens are connected like there.
            FormFactor::MiniPc if codename.segment() == CpuSegment::Desktop => Shape::Desktop,
            FormFactor::MiniPc => Shape::MiniPc,
            FormFactor::Desktop | FormFactor::AllInOne | FormFactor::Server => Shape::Desktop,
            FormFactor::Laptop | FormFactor::Tablet => Shape::Laptop,
            FormFactor::Unknown => return Err(ConfigError::MissingFact { fact: "shape of the PC" }),
        };
        let chipset = profile.board.chipset.value();
        let known = chipset.map(|chipset| chipset.class).unwrap_or_default();
        let (class, class_evidence) = match known {
            // Dortania's page for these goes by the processor, not by the board.
            ChipsetClass::Unknown | ChipsetClass::Unsupported if is_old_amd(generation) => (known, Evidence::Verified),
            ChipsetClass::Unknown | ChipsetClass::Unsupported => {
                (class_of(codename).ok_or(ConfigError::UnknownChipset)?, Evidence::Uncertain)
            }
            class if class_vendor(class) != vendor => {
                return Err(ConfigError::PlanMismatch { what: "processor and chipset" });
            }
            class => (class, Evidence::Verified),
        };
        Ok(Pc {
            profile,
            vendor,
            codename,
            generation,
            shape,
            nuc,
            maker: maker(profile),
            chromebook: has_google_chip(profile) || profile.board.has_word("Google"),
            chipset,
            class,
            class_evidence,
            new_core: new_core(&profile.cpu),
        })
    }

    pub fn is_laptop(&self) -> bool {
        self.shape == Shape::Laptop
    }

    pub fn is_amd(&self) -> bool {
        self.vendor == CpuVendor::Amd
    }

    /// Up to and including this Intel generation. Always false for AMD.
    pub fn is_intel_up_to(&self, last: CpuGeneration) -> bool {
        !self.is_amd() && intel_age(self.generation) <= intel_age(last)
    }

    pub fn physical_cores(&self) -> Option<u16> {
        self.profile.cpu.topology.physical_cores.value().copied().filter(|cores| *cores > 0)
    }

    /// Clearing the firmware's variables can leave some Lenovo laptops unable to start
    /// (05, 3.11.1). A laptop of an unknown maker counts as one of them (00, R11).
    pub fn must_keep_nvram(&self) -> bool {
        self.is_laptop() && matches!(self.maker, Maker::Lenovo | Maker::Unknown)
    }
}

/// Bulldozer, Jaguar and their relatives.
const fn is_old_amd(generation: CpuGeneration) -> bool {
    matches!(generation, CpuGeneration::AmdFamily15h | CpuGeneration::AmdFamily16h)
}

/// Oldest first. The order of the enum is close to it, but nobody promises that it stays.
const fn intel_age(generation: CpuGeneration) -> u8 {
    use CpuGeneration as G;
    match generation {
        G::Penryn | G::Nehalem | G::Westmere => 0,
        G::SandyBridge => 2,
        G::IvyBridge => 3,
        G::Haswell => 4,
        G::Broadwell => 5,
        G::Skylake => 6,
        G::KabyLake | G::AmberLake | G::CascadeLake | G::CooperLake => 7,
        G::CoffeeLake | G::WhiskeyLake | G::CannonLake => 8,
        G::CometLake | G::IceLake => 10,
        _ => 11,
    }
}

const fn class_vendor(class: ChipsetClass) -> CpuVendor {
    use ChipsetClass as C;
    match class {
        C::Amd300 | C::Amd400 | C::Amd500 | C::Trx40 | C::AmdHedtModern | C::Amd600 | C::Amd800 => CpuVendor::Amd,
        C::Unknown | C::Unsupported => CpuVendor::Other,
        _ => CpuVendor::Intel,
    }
}

/// The class of the boards that a processor usually sits on. Only for an unknown chipset.
fn class_of(codename: CpuCodename) -> Option<ChipsetClass> {
    use ChipsetClass as C;
    use CpuGeneration as G;
    let hedt = codename.is_hedt();
    Some(match codename.generation() {
        G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::Haswell | G::Broadwell if hedt => C::IntelHedtOld,
        G::Skylake | G::KabyLake | G::CascadeLake | G::CooperLake if hedt => C::IntelHedtModern,
        G::Penryn | G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::Haswell | G::Broadwell | G::Skylake
        | G::KabyLake | G::AmberLake => C::IntelOld,
        G::CoffeeLake | G::WhiskeyLake | G::CannonLake => C::Intel300,
        G::CometLake => C::Intel400,
        // The big core of Lakefield is that of Ice Lake. No source says more.
        G::IceLake | G::Lakefield if !hedt => C::IceLake,
        G::TigerLake | G::RocketLake => C::Intel500,
        G::AlderLake => C::Intel600,
        // OpCore Simplify gives the newest boards the same values.
        G::RaptorLake | G::MeteorLake | G::LunarLake | G::ArrowLake | G::PantherLake => C::Intel700,
        // The small processors have the parts of their bigger relatives from the same years.
        G::IntelAtom => match codename {
            CpuCodename::BayTrail | CpuCodename::CherryTrail | CpuCodename::ApolloLake => C::IntelOld,
            CpuCodename::GeminiLake => C::Intel300,
            _ => C::Intel500,
        },
        // Boards for these exist with several chipsets, but 400 to 500 series need the same values.
        G::Zen | G::ZenPlus | G::Zen2 | G::Zen3 | G::Zen3Plus if !hedt => C::Amd400,
        // X399 needs the values of the first Ryzen boards, and all later ones for these need those of TRX40.
        G::Zen | G::ZenPlus => C::Amd300,
        G::Zen2 | G::Zen3 => C::Trx40,
        G::Zen4 | G::Zen5 if !hedt => C::Amd600,
        _ => return None,
    })
}

/// The chips of a Chromebook carry Google's vendor id.
fn has_google_chip(profile: &HardwareProfile) -> bool {
    profile.pci.iter().filter_map(|f| f.subsystem).any(|subsystem| subsystem.vendor == 0x1ae0)
}

fn maker(profile: &HardwareProfile) -> Maker {
    let board = &profile.board;
    let any = |words: &[&str]| words.iter().any(|word| board.has_word(word));
    if any(&["Lenovo", "ThinkPad", "IdeaPad", "ThinkBook", "Yoga"]) {
        Maker::Lenovo
    } else if any(&["HP", "Hewlett"]) {
        Maker::Hp
    } else if any(&["ASUS", "ASUSTeK"]) {
        Maker::Asus
    } else if has_google_chip(profile) || any(&["Google"]) {
        Maker::Google
    } else if board.system_manufacturer.is_none() && board.board_manufacturer.is_none() {
        Maker::Unknown
    } else {
        Maker::Other
    }
}

/// 8th and 9th generation processors share a code name, so the model number has to tell.
fn new_core(cpu: &CpuInfo) -> Tri {
    use CpuGeneration as G;
    match cpu.generation() {
        G::CoffeeLake => {}
        G::Unknown => return Tri::Unknown,
        G::WhiskeyLake | G::CannonLake => return Tri::No,
        generation => return (intel_age(generation) >= 10).into(),
    }
    let number = cpu.sku.as_ref().map(|sku| (sku.line, sku.number.as_str()));
    match number {
        Some((SkuLine::Core, number)) if number.len() == 4 && number.starts_with('9') => Tri::Yes,
        Some((SkuLine::Core, number)) if number.len() == 4 && number.starts_with('8') => Tri::No,
        Some((SkuLine::Xeon, number)) if number.len() == 4 && number.starts_with("22") => Tri::Yes,
        Some((SkuLine::Xeon, number)) if number.len() == 4 && number.starts_with("21") => Tri::No,
        _ => Tri::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hackbook_types::{Board, CpuSku, Fact};

    fn board(maker: &str) -> HardwareProfile {
        let board = Board { system_manufacturer: Some(maker.into()), ..Board::default() };
        HardwareProfile { board, ..HardwareProfile::default() }
    }

    #[test]
    fn makers_are_recognised_by_whole_words() {
        for (name, expected) in [
            ("LENOVO", Maker::Lenovo), ("HP", Maker::Hp), ("Hewlett-Packard", Maker::Hp), ("HPE", Maker::Other),
            ("ASUSTeK COMPUTER INC.", Maker::Asus), ("ASRock", Maker::Other), ("Google", Maker::Google),
        ] {
            assert_eq!(maker(&board(name)), expected, "{name}");
        }
        assert_eq!(maker(&HardwareProfile::default()), Maker::Unknown);
    }

    #[test]
    fn only_the_number_tells_a_ninth_generation_processor() {
        let cpu = |number: &str| CpuInfo {
            codename: Fact::measured(CpuCodename::CoffeeLakeS, "test"),
            sku: Some(CpuSku { line: SkuLine::Core, number: number.into(), prefix: None, suffix: None, version: None }),
            ..CpuInfo::default()
        };
        assert_eq!(["9700", "8700", ""].map(|n| new_core(&cpu(n))), [Tri::Yes, Tri::No, Tri::Unknown]);
        let comet = CpuInfo { codename: Fact::measured(CpuCodename::CometLakeS, "test"), ..CpuInfo::default() };
        assert_eq!(new_core(&comet), Tri::Yes);
    }

    #[test]
    fn a_class_and_its_processors_have_the_same_maker() {
        for codename in CpuCodename::ALL.iter().copied() {
            if let Some(class) = class_of(codename) {
                assert_eq!(class_vendor(class), codename.vendor(), "{codename:?}");
            }
        }
    }
}
