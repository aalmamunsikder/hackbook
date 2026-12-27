//! Names a processor from raw CPUID values (spec 01, section 3.6). Pure functions.
//!
//! The code name comes from family, model and stepping, then from the parsed model
//! number. Never search for single letters in the name: every `(TM)` contains an M.

use hackbook_types::{
    CpuCodename, CpuFeatures, CpuGeneration, CpuInfo, CpuSegment, CpuSignature, CpuSku, CpuVendor, Fact, GpuFamily, SkuLine, Tri,
    UnknownReason,
};

/// The four registers that one CPUID call returns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuidRegisters {
    pub eax: u32,
    pub ebx: u32,
    pub ecx: u32,
    pub edx: u32,
}

/// Raw CPUID values. Whoever reads them does not interpret them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawCpuid {
    /// Leaf 0: highest leaf in `eax`, name of the maker in `ebx`, `edx`, `ecx`.
    pub leaf0: CpuidRegisters,
    pub leaf1: CpuidRegisters,
    /// Leaf 7, subleaf 0. `None` if it was not read. If `leaf0.eax` is below 7, the
    /// processor does not have it, and AVX2 is a clear no.
    pub leaf7: Option<CpuidRegisters>,
    /// Leaf 0x80000001, or `None` if it was not read.
    pub extended1: Option<CpuidRegisters>,
    /// Leaves 0x80000002 to 0x80000004: 48 characters with the name of the processor.
    pub brand: Option<[CpuidRegisters; 3]>,
}

/// Asks the processor of this PC. `None` on another kind of processor.
pub(crate) fn ask_processor() -> Option<RawCpuid> {
    #[cfg(target_arch = "x86_64")]
    {
        // Newer compilers call this instruction safe, older ones do not.
        #[allow(unused_unsafe)]
        let ask = |leaf: u32| {
            // SAFETY: every 64-bit x86 processor has CPUID, and it only returns values.
            let r = unsafe { std::arch::x86_64::__cpuid_count(leaf, 0) };
            CpuidRegisters { eax: r.eax, ebx: r.ebx, ecx: r.ecx, edx: r.edx }
        };
        let leaf0 = ask(0);
        let highest_extended = ask(0x8000_0000).eax;
        let extended = |leaf: u32| (highest_extended >= leaf).then(|| ask(leaf));
        Some(RawCpuid {
            leaf0,
            leaf1: ask(1),
            leaf7: (leaf0.eax >= 7).then(|| ask(7)),
            extended1: extended(0x8000_0001),
            brand: extended(0x8000_0004).map(|last| [ask(0x8000_0002), ask(0x8000_0003), last]),
        })
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        None
    }
}

/// Family, model and stepping from register `eax` of leaf 1.
pub const fn decode_signature(eax: u32) -> CpuSignature {
    let base_family = (eax >> 8) & 0xf;
    let base_model = (eax >> 4) & 0xf;
    let family = if base_family == 15 { base_family + ((eax >> 20) & 0xff) } else { base_family };
    let extends_model = base_family == 6 || base_family == 15;
    let model = if extends_model { base_model + (((eax >> 16) & 0xf) << 4) } else { base_model };
    CpuSignature { family: family as u16, model: model as u16, stepping: (eax & 0xf) as u8 }
}

/// Everything that CPUID tells about the processor. `topology` stays unknown, because
/// CPUID counts threads and not cores.
///
/// `igpu` is the family of the built-in graphics, if known. It separates Kaby Lake-R
/// from Coffee Lake-U, which have the same signature.
pub fn decode(raw: &RawCpuid, igpu: Option<GpuFamily>) -> CpuInfo {
    let maker = registers_to_text(&[raw.leaf0.ebx, raw.leaf0.edx, raw.leaf0.ecx]);
    let brand = raw.brand.map(|leaves| {
        let values: Vec<u32> = leaves.iter().flat_map(|r| [r.eax, r.ebx, r.ecx, r.edx]).collect();
        registers_to_text(&values)
    });
    let bit = |register: Option<u32>, bit: u32| Tri::from(register.map(|value| value >> bit & 1 == 1));
    // An all-zero leaf 1 means that nobody read it: every real processor has a family.
    let leaf1 = (raw.leaf1.eax != 0).then_some(raw.leaf1);
    let (c1, d1) = (leaf1.map(|r| r.ecx), leaf1.map(|r| r.edx));
    let ext_c = raw.extended1.map(|r| r.ecx);
    let ext_d = raw.extended1.map(|r| r.edx);
    // Without leaf 7 there is no AVX2. Reading a missing leaf would give nonsense.
    let leaf7 = match raw.leaf7 {
        _ if leaf1.is_some() && raw.leaf0.eax < 7 => Some(0),
        read => read.map(|r| r.ebx),
    };
    let features = CpuFeatures {
        x86_64: bit(ext_d, 29),
        sse: bit(d1, 25),
        sse2: bit(d1, 26),
        sse3: bit(c1, 0),
        ssse3: bit(c1, 9),
        sse4_1: bit(c1, 19),
        sse4_2: bit(c1, 20),
        sse4a: bit(ext_c, 6),
        avx: bit(c1, 28),
        avx2: bit(leaf7, 5),
        avx512f: bit(leaf7, 16),
        hypervisor: bit(c1, 31),
    };
    let signature = leaf1.map(|r| decode_signature(r.eax));
    let mut cpu = describe(&maker, brand.as_deref().unwrap_or(""), signature, features, igpu, "cpuid");
    // Without the flag for more than one thread (`edx` bit 28), the field means nothing and there is one.
    cpu.topology.thread_numbers = leaf1.map(|r| if r.edx >> 28 & 1 == 1 { (r.ebx >> 16) as u8 } else { 1 });
    cpu
}

/// The same from the text of `/proc/cpuinfo`, for the Linux scan. Its `flags` line
/// lists only what is present, so a missing flag is a no if the line exists at all.
/// Topology stays unknown here too.
pub fn decode_cpuinfo(text: &str, igpu: Option<GpuFamily>) -> CpuInfo {
    // Every thread has its own block. The first one is enough.
    let value = |name: &str| {
        let lines = text.trim_start().lines().take_while(|line| !line.trim().is_empty());
        lines.filter_map(|line| line.split_once(':')).find(|(key, _)| key.trim() == name).map(|(_, value)| value.trim())
    };
    let signature = (|| {
        Some(CpuSignature {
            family: value("cpu family")?.parse().ok()?,
            model: value("model")?.parse().ok()?,
            stepping: value("stepping")?.parse().ok()?,
        })
    })();
    let flags: Option<Vec<&str>> = value("flags").map(|line| line.split_whitespace().collect());
    let has = |flag: &str| Tri::from(flags.as_ref().map(|list| list.contains(&flag)));
    let features = CpuFeatures {
        x86_64: has("lm"),
        sse: has("sse"),
        sse2: has("sse2"),
        // Linux calls SSE3 by its old name.
        sse3: has("pni"),
        ssse3: has("ssse3"),
        sse4_1: has("sse4_1"),
        sse4_2: has("sse4_2"),
        sse4a: has("sse4a"),
        avx: has("avx"),
        avx2: has("avx2"),
        avx512f: has("avx512f"),
        hypervisor: has("hypervisor"),
    };
    describe(value("vendor_id").unwrap_or(""), value("model name").unwrap_or(""), signature, features, igpu, "cpuinfo")
}

fn describe(
    maker: &str,
    brand: &str,
    signature: Option<CpuSignature>,
    features: CpuFeatures,
    igpu: Option<GpuFamily>,
    source: &'static str,
) -> CpuInfo {
    let vendor = match maker {
        "" => Fact::unknown(UnknownReason::ReadFailed),
        "GenuineIntel" => Fact::measured(CpuVendor::Intel, source),
        "AuthenticAMD" => Fact::measured(CpuVendor::Amd, source),
        _ => Fact::measured(CpuVendor::Other, source),
    };
    let brand = crate::clean::text(brand);
    let identity = match signature {
        Some(signature) => identify(vendor.or_unknown(), signature, &brand, igpu),
        None => CpuIdentity::default(),
    };
    CpuInfo {
        vendor,
        display_name: display_name(&brand),
        signature,
        codename: identity.codename,
        segment: identity.segment,
        sku: parse_sku(&brand),
        features,
        brand_raw: brand,
        ..CpuInfo::default()
    }
}

/// CPUID stores text as little-endian bytes in registers, filled up with zeros.
fn registers_to_text(values: &[u32]) -> String {
    let bytes = values.iter().flat_map(|value| value.to_le_bytes()).take_while(|byte| *byte != 0);
    bytes.map(|byte| if (b' '..=b'~').contains(&byte) { byte as char } else { ' ' }).collect::<String>().trim().to_owned()
}

/// What signature and name together say about the processor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CpuIdentity {
    /// Unknown with reason `NotInTable` for a model that we do not have. Never the
    /// nearest one.
    pub codename: Fact<CpuCodename>,
    pub segment: Fact<CpuSegment>,
}

/// The two tables of spec 01, section 3.6.3.
pub fn identify(vendor: CpuVendor, signature: CpuSignature, brand: &str, igpu: Option<GpuFamily>) -> CpuIdentity {
    let sku = parse_sku(brand);
    let name = SkuView::new(sku.as_ref(), brand);
    let found = match vendor {
        CpuVendor::Intel => intel_codename(signature, &name, igpu),
        CpuVendor::Amd => amd_codename(signature, &name),
        CpuVendor::Other => None,
    };
    let codename = match found {
        // Without a model number the row was picked by its default.
        Some(codename) if sku.is_none() => Fact::inferred(codename, "cpu.signature"),
        Some(codename) => Fact::measured(codename, "cpu.signature"),
        None => Fact::unknown(UnknownReason::NotInTable),
    };
    CpuIdentity { segment: segment_fact(found, &name), codename }
}

fn segment_fact(codename: Option<CpuCodename>, name: &SkuView) -> Fact<CpuSegment> {
    match segment_of(codename, name) {
        CpuSegment::Unknown => Fact::unknown(UnknownReason::NotInTable),
        segment => Fact::inferred(segment, "cpu.sku"),
    }
}

/// The parts of the name in a form that the tables below can ask short questions.
struct SkuView<'a> {
    line: SkuLine,
    prefix: &'a str,
    suffix: &'a str,
    digits: &'a str,
    number: u32,
    version: u8,
    /// AMD writes this word into the name, the model number does not show it.
    embedded: bool,
}

impl<'a> SkuView<'a> {
    fn new(sku: Option<&'a CpuSku>, brand: &str) -> Self {
        let digits = sku.map_or("", |sku| sku.number.as_str());
        SkuView {
            line: sku.map_or(SkuLine::Other, |sku| sku.line),
            prefix: sku.and_then(|sku| sku.prefix.as_deref()).unwrap_or(""),
            suffix: sku.and_then(|sku| sku.suffix.as_deref()).unwrap_or(""),
            digits,
            number: digits.trim_start_matches('N').parse().unwrap_or(0),
            version: sku.and_then(|sku| sku.version).unwrap_or(0),
            embedded: brand.contains("Embedded"),
        }
    }

    fn is_xeon(&self) -> bool {
        self.line == SkuLine::Xeon
    }

    fn is_core(&self) -> bool {
        matches!(self.line, SkuLine::Core | SkuLine::CoreNew | SkuLine::CoreUltra | SkuLine::CoreY)
    }

    fn suffix_in(&self, list: &[&str]) -> bool {
        list.contains(&self.suffix)
    }

    fn prefix_in(&self, list: &[&str]) -> bool {
        list.contains(&self.prefix)
    }
}

fn intel_codename(cpu: CpuSignature, name: &SkuView, igpu: Option<GpuFamily>) -> Option<CpuCodename> {
    use CpuCodename as C;
    if cpu.family != 6 {
        return None;
    }
    let xeon = name.is_xeon();
    let xeon_w = xeon && name.prefix.starts_with('W');
    let xeon_e = xeon && name.prefix == "E";
    let hx = name.suffix == "HX";
    let pick = |test: bool, yes: C, no: C| if test { yes } else { no };
    Some(match cpu.model {
        23 | 29 => C::Penryn,
        26 => pick(xeon && name.number / 100 != 35, C::Gainestown, C::Bloomfield),
        30 if cpu.stepping == 4 => C::JasperForest,
        30 => pick(name.prefix_in(&["Q", "X"]) && name.is_core() || name.suffix_in(&["QM", "XM"]), C::Clarksfield, C::Lynnfield),
        37 => {
            let core = name.is_core() && (name.prefix_in(&["M", "U", "L", "E"]) || name.suffix_in(&["M", "UM", "LM", "E"]));
            let small = name.line == SkuLine::PentiumCeleron && name.prefix_in(&["P", "U"]);
            pick(core || small, C::Arrandale, C::Clarkdale)
        }
        44 => pick(xeon && name.number / 100 != 36, C::WestmereEp, C::Gulftown),
        46 => C::Beckton,
        47 => C::WestmereEx,
        42 => C::SandyBridge,
        45 => C::SandyBridgeE,
        58 => C::IvyBridge,
        62 => C::IvyBridgeE,
        60 => pick(name.suffix_in(&["H", "HQ", "MQ", "MX", "M", "EQ"]), C::HaswellH, C::Haswell),
        69 => pick(name.suffix == "Y", C::HaswellUlx, C::HaswellUlt),
        70 => C::HaswellH,
        63 => pick(cpu.stepping == 4, C::HaswellEx, C::HaswellEp),
        61 => pick(name.suffix == "Y", C::BroadwellY, C::BroadwellU),
        71 => pick(name.suffix_in(&["HQ", "H"]), C::BroadwellH, C::Broadwell),
        79 => C::BroadwellE,
        86 => C::BroadwellD,
        78 | 94 => C::Skylake,
        85 => match cpu.stepping {
            0..=4 => C::SkylakeX,
            5..=7 if xeon_w => C::CascadeLakeW,
            5..=7 => pick(name.is_core(), C::CascadeLakeX, C::CascadeLakeP),
            10 | 11 => C::CooperLake,
            _ => return None,
        },
        142 => match cpu.stepping {
            9 => pick(name.digits.starts_with('8') && name.suffix == "Y", C::AmberLakeY, C::KabyLake),
            10 => {
                let coffee = igpu.map_or(is_coffee_lake_u(name.number), |family| family == GpuFamily::CoffeeLake);
                pick(coffee, C::CoffeeLakeU, C::KabyLakeR)
            }
            11 => C::WhiskeyLakeU,
            12 if name.digits.starts_with("10") && name.suffix == "Y" => C::AmberLakeY,
            12 => pick(name.digits.starts_with('8'), C::WhiskeyLakeU, C::CometLakeU),
            _ => return None,
        },
        158 => match cpu.stepping {
            9 if name.suffix == "G" && name.is_core() => C::KabyLakeG,
            9 if name.suffix_in(&["H", "HQ", "HK"]) => C::KabyLakeH,
            9 => pick(matches!(name.number, 7640 | 7740) && name.suffix == "X", C::KabyLakeX, C::KabyLake),
            10..=13 if name.suffix_in(&["H", "HK", "HF", "HQ", "M"]) => C::CoffeeLakeH,
            10..=13 => pick(xeon_e, C::CoffeeLakeE, C::CoffeeLakeS),
            _ => return None,
        },
        102 => C::CannonLakeU,
        125 | 126 => C::IceLakeU,
        106 | 108 => C::IceLakeSp,
        165 if name.suffix_in(&["H", "HK", "HF", "HX", "M"]) => C::CometLakeH,
        165 => pick(xeon_w, C::CometLakeW, C::CometLakeS),
        166 => C::CometLakeU,
        167 => pick(xeon_e, C::RocketLakeE, C::RocketLakeS),
        138 => C::Lakefield,
        140 if name.suffix == "H" => C::TigerLakeH35,
        140 => pick(is_tiger_lake_up4(name), C::TigerLakeUp4, C::TigerLakeUp3),
        141 => pick(name.suffix_in(&["B", "KB"]), C::TigerLakeB, C::TigerLakeH),
        151 => pick(hx, C::AlderLakeHx, C::AlderLakeS),
        154 => mobile_kind(name, C::AlderLakeH, C::AlderLakeP, C::AlderLakeU),
        190 => C::AlderLakeN,
        183 if hx => C::RaptorLakeHx,
        183 => pick(xeon_e, C::RaptorLakeE, C::RaptorLakeS),
        191 => pick(hx, C::RaptorLakeHx, C::RaptorLakeS),
        186 => mobile_kind(name, C::RaptorLakeH, C::RaptorLakeP, C::RaptorLakeU),
        170 | 172 => pick(name.suffix.starts_with('H'), C::MeteorLakeH, C::MeteorLakeU),
        198 => pick(hx, C::ArrowLakeHx, C::ArrowLakeS),
        197 => C::ArrowLakeH,
        181 => C::ArrowLakeU,
        189 => C::LunarLake,
        204 => C::PantherLake,
        143 => C::SapphireRapids,
        207 => C::EmeraldRapids,
        173 | 174 => C::GraniteRapids,
        55 => C::BayTrail,
        76 => C::CherryTrail,
        92 => C::ApolloLake,
        122 => C::GeminiLake,
        150 => C::ElkhartLake,
        156 => C::JasperLake,
        _ => return None,
    })
}

fn mobile_kind(name: &SkuView, h: CpuCodename, p: CpuCodename, u: CpuCodename) -> CpuCodename {
    match name.suffix.chars().next() {
        Some('H') => h,
        Some('P') => p,
        _ => u,
    }
}

/// `1160G7` and its relatives: the number ends in 0 and graphics letters follow.
fn is_tiger_lake_up4(name: &SkuView) -> bool {
    name.digits.ends_with('0') && name.suffix.starts_with('G')
}

/// The 28 watt models. Used only when the graphics id is not known.
fn is_coffee_lake_u(number: u32) -> bool {
    matches!(number, 8109 | 8257 | 8259 | 8260 | 8269 | 8279 | 8557 | 8559 | 8569)
}

fn amd_codename(cpu: CpuSignature, name: &SkuView) -> Option<CpuCodename> {
    use CpuCodename as C;
    let threadripper = name.line == SkuLine::Threadripper;
    let epyc = name.line == SkuLine::Epyc;
    let embedded = |start: &str| name.embedded && format!("{}{}", name.prefix, name.digits).starts_with(start);
    let ends = |list: &[&str]| name.digits.len() == 4 && list.iter().any(|end| name.digits.ends_with(end));
    let pick = |test: bool, yes: C, no: C| if test { yes } else { no };
    Some(match (cpu.family, cpu.model) {
        (21, _) => C::AmdFamily15h,
        (22, _) => C::AmdFamily16h,
        (23, 1) if threadripper => C::Whitehaven,
        (23, 1) => pick(epyc, C::Naples, C::SummitRidge),
        (23, 8) => pick(threadripper, C::Colfax, C::PinnacleRidge),
        (23, 17) => pick(embedded("V1"), C::GreatHornedOwl, C::RavenRidge),
        (23, 24) if embedded("R1") => C::BandedKestrel,
        (23, 24) if embedded("R2") => C::RiverHawk,
        (23, 24) => pick(matches!(name.number, 3200 | 3250) || name.line == SkuLine::Athlon, C::Dali, C::Picasso),
        (23, 32) => pick(name.embedded, C::BandedKestrel, C::Dali),
        (23, 49) => pick(epyc, C::Rome, C::CastlePeak),
        (23, 96) => pick(embedded("V2"), C::GreyHawk, C::Renoir),
        (23, 104) => C::Lucienne,
        (23, 113) => C::Matisse,
        (23, 144 | 145) => C::VanGogh,
        (23, 160) => C::Mendocino,
        (25, 1) => C::Milan,
        (25, 8) => C::Chagall,
        (25, 33) => C::Vermeer,
        (25, 80) if ends(&["25", "75"]) => C::Barcelo,
        (25, 80) => pick(ends(&["30"]), C::BarceloR, C::Cezanne),
        (25, 68) if embedded("V3") => C::V3000,
        (25, 68) => pick(ends(&["35", "36"]), C::RembrandtR, C::Rembrandt),
        (25, 97) => pick(name.suffix.starts_with("HX"), C::DragonRange, C::Raphael),
        (25, 17) => C::Genoa,
        (25, 24) => C::StormPeak,
        (25, 116 | 117 | 120 | 124) => {
            pick(name.number / 1000 == 8 || name.number / 100 == 2, C::HawkPoint, C::Phoenix)
        }
        (26, 68) => pick(name.suffix.starts_with("HX"), C::FireRange, C::GraniteRidge),
        (26, 36) => C::StrixPoint,
        (26, 96) => C::KrackanPoint,
        (26, 112) => C::StrixHalo,
        (26, 2) => C::Turin,
        (26, 8) => C::ShimadaPeak,
        _ => return None,
    })
}

/// The segment by code name where that decides it, otherwise by model number.
fn segment_of(codename: Option<CpuCodename>, name: &SkuView) -> CpuSegment {
    use {CpuCodename as C, CpuSegment as S};
    let known = name.line != SkuLine::Other;
    match codename {
        Some(codename) if codename.segment() != S::Unknown => codename.segment(),
        // The big platforms: Core models went into workstations, Xeon models into servers.
        Some(C::SkylakeX) if name.is_xeon() && name.prefix.starts_with('W') => S::Hedt,
        Some(codename) if codename.is_hedt() && known => if name.is_core() { S::Hedt } else { S::Server },
        Some(C::HaswellH) if known => if name.suffix == "R" { S::Desktop } else { S::Mobile },
        _ => segment_from_sku(name),
    }
}

fn segment_from_sku(name: &SkuView) -> CpuSegment {
    use CpuSegment as S;
    let desktop_unless = |mobile: bool| if mobile { S::Mobile } else { S::Desktop };
    match name.line {
        SkuLine::Threadripper => S::Hedt,
        SkuLine::Epyc => S::Server,
        SkuLine::Xeon if name.prefix == "E3" => desktop_unless(name.suffix.starts_with('M')),
        SkuLine::Xeon if name.prefix.starts_with('W') => S::Hedt,
        SkuLine::Xeon => S::Server,
        SkuLine::CoreN | SkuLine::IntelN | SkuLine::CoreY | SkuLine::RyzenAi => S::Mobile,
        // G and E are the desktop models: G4560, E5200.
        SkuLine::PentiumCeleron => desktop_unless(!name.prefix_in(&["G", "E"])),
        _ if name.embedded => S::Embedded,
        SkuLine::Ryzen | SkuLine::Athlon => desktop_unless(name.suffix.starts_with(['U', 'H', 'C'])),
        SkuLine::Core | SkuLine::CoreNew | SkuLine::CoreUltra => desktop_unless(
            name.prefix_in(&["M", "U", "L", "Q", "E"])
                || name.suffix.starts_with(['H', 'U', 'M', 'Q', 'Y', 'P', 'G', 'N', 'V'])
                || name.suffix_in(&["LM", "XM", "EQ"]),
        ),
        SkuLine::Other => S::Unknown,
    }
}

/// For reports without a signature: works out the code name from the model number.
/// `reported` is the name in the report. It is kept, as `Imported`, only if the model
/// number cannot be read or does not contradict it (spec 01, section 3.15.3).
pub fn identify_from_name(vendor: CpuVendor, brand: &str, reported: Option<CpuCodename>) -> CpuIdentity {
    let sku = parse_sku(brand);
    let name = SkuView::new(sku.as_ref(), brand);
    let fits_vendor = |codename: &CpuCodename| vendor == CpuVendor::Other || codename.vendor() == vendor;
    let worked_out = codename_from_sku(&name).or(older_amd(brand).map(|(codename, _)| codename)).filter(fits_vendor);
    let reported = reported.filter(|codename| codename.is_known()).filter(fits_vendor);
    let codename = match (worked_out, reported) {
        (Some(own), Some(theirs)) if !contradict(own, theirs, &name) => Fact::imported(theirs, "report"),
        (Some(own), _) => Fact::inferred(own, "cpu.sku"),
        (None, Some(theirs)) => Fact::imported(theirs, "report"),
        (None, None) => Fact::unknown(UnknownReason::NotInTable),
    };
    let segment = segment_fact(codename.value().copied(), &name);
    CpuIdentity { codename, segment }
}

/// Rules depend on generation, platform and segment. A finer difference, such as
/// Raptor Lake-H against Raptor Lake-P, is not a contradiction.
fn contradict(own: CpuCodename, reported: CpuCodename, name: &SkuView) -> bool {
    let (ours, theirs) = (segment_of(Some(own), name), reported.segment());
    own.generation() != reported.generation()
        || own.is_hedt() != reported.is_hedt()
        || (ours != CpuSegment::Unknown && theirs != CpuSegment::Unknown && ours != theirs)
}

/// The code name by model number alone. `None` whenever the number does not decide it.
/// From general product knowledge: spec 01 has no table for this.
fn codename_from_sku(name: &SkuView) -> Option<CpuCodename> {
    use CpuCodename as C;
    let hx = name.suffix.starts_with("HX");
    let h = name.suffix.starts_with('H');
    let u = name.suffix.starts_with('U');
    let y = name.suffix == "Y";
    let pick = |test: bool, yes: C, no: C| if test { yes } else { no };
    let ending = name.number % 100;
    Some(match name.line {
        SkuLine::CoreUltra => match (name.number / 100, name.suffix.chars().next()) {
            (1, Some('H')) => C::MeteorLakeH,
            (1, Some('U')) => C::MeteorLakeU,
            (2, Some('V')) => C::LunarLake,
            (2, Some('H')) => pick(hx, C::ArrowLakeHx, C::ArrowLakeH),
            (2, Some('U')) => C::ArrowLakeU,
            (2, None | Some('K' | 'F' | 'T')) => C::ArrowLakeS,
            _ => return None,
        },
        SkuLine::CoreN | SkuLine::IntelN => C::AlderLakeN,
        SkuLine::CoreY => match name.number / 100 {
            5 => C::BroadwellY,
            6 => C::Skylake,
            7 => C::KabyLake,
            8 => C::AmberLakeY,
            _ => return None,
        },
        SkuLine::CoreNew if matches!(name.number / 100, 1 | 2) => match name.suffix.chars().next() {
            Some('H') => C::RaptorLakeH,
            Some('U') => C::RaptorLakeU,
            _ => return None,
        },
        // Three digits: the first generation, which has many names.
        SkuLine::Core if name.digits.len() == 3 => {
            let mobile = segment_from_sku(name) == CpuSegment::Mobile;
            match name.number {
                300..=699 => pick(mobile, C::Arrandale, C::Clarkdale),
                700..=899 => pick(mobile, C::Clarksfield, C::Lynnfield),
                970 | 980 | 990 => C::Gulftown,
                900..=999 => pick(mobile || name.suffix == "XM", C::Clarksfield, C::Bloomfield),
                _ => return None,
            }
        }
        SkuLine::Core => {
            // `i5-1035G4` is a 10th generation model, although it has four digits.
            let short = name.digits.len() == 4 && name.digits.starts_with('1');
            let generation = if short { name.number / 100 } else { name.number / 1000 };
            let extreme = name.suffix.starts_with('X');
            match generation {
                2 => C::SandyBridge,
                3 if matches!(name.number, 3820 | 3930 | 3960 | 3970) && !name.suffix.contains('M') => C::SandyBridgeE,
                3 => C::IvyBridge,
                4 if matches!(name.number, 4820 | 4930 | 4960) && matches!(name.suffix, "K" | "X") => C::IvyBridgeE,
                4 if y => C::HaswellUlx,
                4 if u => C::HaswellUlt,
                4 => pick(matches!(name.suffix, "H" | "HQ" | "MQ" | "MX" | "M" | "EQ" | "R"), C::HaswellH, C::Haswell),
                5 if matches!(name.number, 5820 | 5930 | 5960) => C::HaswellEp,
                5 if y => C::BroadwellY,
                5 if u => C::BroadwellU,
                5 => pick(h, C::BroadwellH, C::Broadwell),
                6 if matches!(name.number, 6800 | 6850 | 6900 | 6950) && matches!(name.suffix, "K" | "X") => C::BroadwellE,
                6 => C::Skylake,
                7 if matches!(name.number, 7640 | 7740) && extreme => C::KabyLakeX,
                7 if extreme => C::SkylakeX,
                7 => pick(h, C::KabyLakeH, C::KabyLake),
                8 if name.suffix == "G" => C::KabyLakeG,
                8 if y => C::AmberLakeY,
                8 if name.number == 8121 => C::CannonLakeU,
                8 if u && matches!(ending, 45 | 65) => C::WhiskeyLakeU,
                8 if u => pick(is_coffee_lake_u(name.number), C::CoffeeLakeU, C::KabyLakeR),
                8 => pick(h, C::CoffeeLakeH, C::CoffeeLakeS),
                9 if extreme => C::SkylakeX,
                9 => pick(h, C::CoffeeLakeH, C::CoffeeLakeS),
                10 if extreme => C::CascadeLakeX,
                10 if short => C::IceLakeU,
                10 if y => C::AmberLakeY,
                10 if u => C::CometLakeU,
                10 => pick(h, C::CometLakeH, C::CometLakeS),
                11 if short => pick(is_tiger_lake_up4(name), C::TigerLakeUp4, C::TigerLakeUp3),
                11 if h && name.number / 100 == 113 => C::TigerLakeH35,
                11 if h => C::TigerLakeH,
                11 => pick(matches!(name.suffix, "B" | "KB"), C::TigerLakeB, C::RocketLakeS),
                12 if hx => C::AlderLakeHx,
                12 if short || h => mobile_kind(name, C::AlderLakeH, C::AlderLakeP, C::AlderLakeU),
                12 => C::AlderLakeS,
                13 | 14 if hx => C::RaptorLakeHx,
                13 if short || h => mobile_kind(name, C::RaptorLakeH, C::RaptorLakeP, C::RaptorLakeU),
                13 | 14 if !h => C::RaptorLakeS,
                _ => return None,
            }
        }
        SkuLine::Xeon => match (name.prefix, name.number, name.version) {
            ("E3", 1200..=1299, 0) => C::SandyBridge,
            ("E3", _, 2) => C::IvyBridge,
            ("E3", _, 3) => C::Haswell,
            ("E3", _, 5) => C::Skylake,
            ("E3", _, 6) => C::KabyLake,
            ("E5", _, 0) => C::SandyBridgeE,
            ("E5", _, 2) => C::IvyBridgeE,
            ("E5", _, 3) => C::HaswellEp,
            ("E5", _, 4) => C::BroadwellE,
            ("E", 2100..=2299, 0) => pick(name.suffix.starts_with('M'), C::CoffeeLakeH, C::CoffeeLakeE),
            ("E", 2300..=2399, 0) => C::RocketLakeE,
            ("E", 2400..=2499, 0) => C::RaptorLakeE,
            ("W", 3500..=3599, 0) => C::Bloomfield,
            ("W", 3600..=3699, 0) => C::Gulftown,
            ("X" | "E" | "L", 5500..=5599, 0) => C::Gainestown,
            ("X" | "E" | "L", 5600..=5699, 0) => C::WestmereEp,
            ("W", 2100..=2199 | 3100..=3199, 0) => C::SkylakeX,
            ("W", 2200..=2299 | 3200..=3299, 0) => C::CascadeLakeW,
            _ => return None,
        },
        SkuLine::PentiumCeleron => match (name.prefix, name.number) {
            ("G", 1101 | 6950..=6960) => C::Clarkdale,
            ("G", 440..=870) => C::SandyBridge,
            ("G", 1610..=1630 | 2010..=2140) => C::IvyBridge,
            ("G", 1820..=1850 | 3220..=3470) => C::Haswell,
            // The Celeron G3900E is a laptop processor.
            ("G", 3900..=3920 | 4400..=4520) if name.suffix != "E" => C::Skylake,
            ("G", 3930 | 3950 | 4560..=4620) => C::KabyLake,
            ("G", 4900..=5620) => C::CoffeeLakeS,
            ("G", 5900..=6605) => C::CometLakeS,
            ("G", 6900 | 7400) => C::AlderLakeS,
            ("", 7300 | 7305 | 8500 | 8505) if name.suffix.is_empty() => C::AlderLakeU,
            _ => return None,
        },
        SkuLine::Threadripper => match name.number / 1000 {
            1 => C::Whitehaven,
            2 => C::Colfax,
            3 => C::CastlePeak,
            5 => C::Chagall,
            7 => C::StormPeak,
            9 => C::ShimadaPeak,
            _ => return None,
        },
        SkuLine::Epyc => match (name.number / 1000, name.number % 10) {
            (7, 1) => C::Naples,
            (7, 2) => C::Rome,
            (7, 3) => C::Milan,
            (9, 4) => C::Genoa,
            (9, 5) => C::Turin,
            _ => return None,
        },
        SkuLine::RyzenAi => match name.number {
            330..=350 => C::KrackanPoint,
            360..=375 => C::StrixPoint,
            380..=395 => C::StrixHalo,
            _ => return None,
        },
        SkuLine::Ryzen if name.embedded => return None,
        SkuLine::Ryzen => {
            let apu = u || h || name.suffix.starts_with('G');
            match name.number / 1000 {
                // Three digits: the 200 series of laptops.
                0 if name.number / 100 == 2 => C::HawkPoint,
                1 => C::SummitRidge,
                2 => pick(apu, C::RavenRidge, C::PinnacleRidge),
                3 if u && matches!(name.number, 3200 | 3250) => C::Dali,
                3 => pick(apu || name.suffix == "C", C::Picasso, C::Matisse),
                4 => C::Renoir,
                5 if ends_like(name, &[25, 75]) => C::Barcelo,
                5 if u && matches!(name.number, 5300 | 5500 | 5700) => C::Lucienne,
                5 if apu || (matches!(name.number, 5100 | 5500 | 5700) && name.suffix.is_empty()) => C::Cezanne,
                5 => C::Vermeer,
                6 if apu => C::Rembrandt,
                7 | 8 if hx => C::DragonRange,
                7 if apu || name.suffix == "C" => match ending {
                    20 => C::Mendocino,
                    30 => C::BarceloR,
                    35 | 36 => C::RembrandtR,
                    40 => C::Phoenix,
                    _ => return None,
                },
                7 => C::Raphael,
                8 => C::HawkPoint,
                9 => pick(hx, C::FireRange, C::GraniteRidge),
                _ => return None,
            }
        }
        SkuLine::Athlon | SkuLine::CoreNew | SkuLine::Other => return None,
    })
}

/// The AMD processors from between the Phenom and the Ryzen, by name, and whether they have AVX2. Family 15h
/// is the big one (`FX-8350`, `A10-7850K`), and 16h the small one (`A4-5000`, `Athlon 5350`). The older
/// ones with such names (Llano, Bobcat) lack SSE4.2 and get `None`. From the list of AMD processors with
/// graphics on Wikipedia, read on 2026-12-28.
fn older_amd(brand: &str) -> Option<(CpuCodename, Tri)> {
    use CpuCodename::{AmdFamily15h as Big, AmdFamily16h as Small};
    let text = normalise(brand).to_ascii_uppercase();
    let words: Vec<&str> = text.split_whitespace().take(24).collect();
    let after = |name: &str| words.iter().position(|word| *word == name).and_then(|at| words.get(at + 1..));
    let number = |word: &str, least| split_number(word, least, 4).and_then(|(digits, suffix)| Some((digits.parse::<u32>().ok()?, suffix.unwrap_or_default())));

    if let Some(word) = words.iter().find_map(|word| word.strip_prefix("FX-")) {
        // The last ones for laptops have AVX2. The first `FX-60` was another processor.
        return number(word, 3).map(|(_, suffix)| (Big, if suffix.starts_with('P') { Tri::Unknown } else { Tri::No }));
    }
    if let Some(rest) = after("ATHLON").or_else(|| after("SEMPRON")) {
        let athlon = words.contains(&"ATHLON");
        let kind = *rest.first()?;
        return match (kind, number(rest.get(1).copied().unwrap_or_default(), 3)) {
            ("X4", Some((530 | 550, _))) => Some((Small, Tri::No)),
            ("X4", Some((835 | 845 | 900..=999, _))) => Some((Big, Tri::Unknown)),
            ("X4", Some((730..=899, _))) | ("X2", Some((340 | 350 | 370 | 450, _))) if athlon => Some((Big, Tri::No)),
            ("X2", Some((240 | 250, _))) if !athlon => Some((Big, Tri::No)),
            _ => match number(kind, 4)?.0 {
                5150 | 5350 | 5370 if athlon => Some((Small, Tri::No)),
                2650 | 3850 if !athlon => Some((Small, Tri::No)),
                _ => None,
            },
        };
    }
    // `A10-7850K`, `PRO A10-8700B`, `A8 PRO-7600B` and `A10 MICRO-6700T`.
    let (at, series) = words.iter().enumerate().find_map(|(at, word)| {
        let series = word.split('-').next()?;
        matches!(series, "A4" | "A6" | "A8" | "A9" | "A10" | "A12" | "E1" | "E2").then_some((at, series))
    })?;
    let joined = if words[at].contains('-') { words[at] } else { words.get(at + 1)? };
    let (before, name) = joined.split_once('-')?;
    let (number, suffix) = number(name, 4)?;
    let tiny = series.starts_with('E');
    let small = match number / 1000 {
        1 if !tiny => true,
        2 if series == "E1" => true,
        3 if number == 3000 && tiny && suffix.is_empty() || number == 3800 && tiny => true,
        3 if matches!(number, 3340 | 3350) && suffix == "B" => true,
        5 => matches!(number, 5000 | 5050 | 5100 | 5200),
        6 => tiny || before == "MICRO" || matches!(number, 6210 | 6250 | 6310 | 6410),
        7 => tiny || matches!(number, 7210 | 7310 | 7410),
        4 | 8 | 9 => false,
        _ => return None,
    };
    let newest = number >= 8000 || matches!(number, 7480 | 7680);
    Some(if small { (Small, Tri::No) } else { (Big, if newest { Tri::Unknown } else { Tri::No }) })
}

/// What every processor of this family has: 64-bit mode, SSE4.2 and AVX2. The other features
/// stay unknown, and so does everything in which the members of a family differ. For reports,
/// which can leave features out. From general product knowledge, like the table above.
pub(crate) fn family_features(codename: CpuCodename, brand: &str) -> CpuFeatures {
    use CpuGeneration as G;
    let line = parse_sku(brand).map_or(SkuLine::Other, |sku| sku.line);
    // Up to Comet Lake, the small models lack what the others of their family have.
    let small = line == SkuLine::PentiumCeleron;
    let others = match line {
        SkuLine::Core | SkuLine::CoreY | SkuLine::CoreN | SkuLine::CoreNew | SkuLine::CoreUltra | SkuLine::IntelN | SkuLine::Xeon => Tri::Yes,
        _ => Tri::Unknown,
    };
    let generation = codename.generation();
    let (sse4_2, avx2) = match generation {
        G::Unknown if is_older_than_sse4_2(brand) => (Tri::No, Tri::No),
        G::Unknown => (Tri::Unknown, Tri::Unknown),
        G::Penryn => (Tri::No, Tri::No),
        G::Nehalem | G::Westmere | G::SandyBridge | G::IvyBridge | G::IntelAtom | G::AmdFamily16h => (Tri::Yes, Tri::No),
        // Only the last generation of this family has AVX2.
        G::AmdFamily15h => (Tri::Yes, older_amd(brand).map_or(Tri::Unknown, |(_, avx2)| avx2)),
        // A Pentium D is a small server and not a small processor.
        G::Haswell | G::Broadwell | G::Skylake | G::KabyLake | G::AmberLake | G::CoffeeLake | G::WhiskeyLake | G::CometLake
            if small && !codename.is_hedt() => (Tri::Yes, Tri::No),
        G::Haswell | G::Broadwell | G::Skylake | G::KabyLake | G::AmberLake | G::CoffeeLake | G::WhiskeyLake | G::CometLake
        | G::CascadeLake | G::CooperLake | G::CannonLake | G::IceLake | G::TigerLake | G::RocketLake | G::AlderLake | G::RaptorLake
        | G::MeteorLake | G::LunarLake | G::ArrowLake | G::PantherLake | G::SapphireRapidsOrNewer => (Tri::Yes, others),
        G::Lakefield => (Tri::Yes, Tri::Unknown),
        G::Zen | G::ZenPlus | G::Zen2 | G::Zen3 | G::Zen3Plus | G::Zen4 | G::Zen5 => (Tri::Yes, Tri::Yes),
    };
    // All in the list of code names are 64-bit processors, and so are the old ones that we know
    // by name, except some models of the Pentium 4.
    let x86_64 = if sse4_2.is_unknown() || old_name(brand).contains("pentium 4 ") { Tri::Unknown } else { Tri::Yes };
    CpuFeatures { x86_64, sse4_2, avx2, ..CpuFeatures::default() }
}

/// Processors that are older than our list of code names, or left out of it. All of them lack SSE4.2.
fn is_older_than_sse4_2(brand: &str) -> bool {
    let name = old_name(brand);
    let intel = ["core2 ", "pentium dual", "pentium 4 ", "celeron e1", "celeron e3", "xeon x32", "xeon x33"];
    // Semprons with other numbers can be newer. The A models with 3 are the first ones.
    let amd = ["phenom", "athlon ii ", "athlon 64", "sempron 1", "sempron x2", "a4-3", "a6-3", "a8-3"];
    intel.iter().chain(&amd).any(|old| name.contains(old))
}

/// `Celeron(R) CPU        E3400` to `celeron e3400`.
fn old_name(brand: &str) -> String {
    let name = brand.to_ascii_lowercase().replace("(r)", "").replace("(tm)", "");
    let words: Vec<&str> = name.split_whitespace().filter(|word| !matches!(*word, "cpu" | "processor")).collect();
    words.join(" ")
}

fn ends_like(name: &SkuView, endings: &[u32]) -> bool {
    endings.contains(&(name.number % 100))
}

/// The name for people: `Intel Core i7-8700K`.
pub(crate) fn display_name(brand: &str) -> String {
    let short = normalise(brand);
    if short.is_empty() { crate::clean::text(brand) } else { short }
}

/// Removes everything from the name that is not the name: marks, clock speed, core
/// counts, the generation and the graphics.
fn normalise(brand: &str) -> String {
    let mut text = brand.to_owned();
    for mark in ["(R)", "(r)", "(TM)", "(tm)", "(Tm)", "\u{ae}", "\u{2122}"] {
        text = text.replace(mark, "");
    }
    // ASCII lower case keeps every byte position, so the cuts below are safe.
    let lower = text.to_ascii_lowercase();
    let cut = ["@", " with radeon", " w/ radeon"].iter().filter_map(|end| lower.find(end)).min().unwrap_or(text.len());
    let words: Vec<&str> = text.get(..cut).unwrap_or(&text).split_whitespace().collect();
    let is_generation = |word: &str| {
        let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        !digits.is_empty() && digits.len() + 2 == word.len() && digits.bytes().all(|b| b.is_ascii_digit())
    };
    let mut kept = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let lower = word.to_ascii_lowercase();
        let filler = matches!(lower.as_str(), "cpu" | "processor" | "genuine")
            || lower.ends_with("-core")
            || lower.ends_with("-cores")
            || lower.ends_with("ghz")
            || (lower == "gen" && at > 0 && words.get(at - 1).is_some_and(|before| is_generation(before)))
            || (is_generation(word) && words.get(at + 1).is_some_and(|next| next.eq_ignore_ascii_case("gen")));
        if !filler {
            kept.push(*word);
        }
    }
    kept.join(" ")
}

/// Splits a processor name into its parts, by the table in spec 01, section 3.6.2.
/// `None` for names that fit no row, such as `Core(TM)2 Duo`.
pub fn parse_sku(brand: &str) -> Option<CpuSku> {
    let text = normalise(brand);
    let words: Vec<&str> = text.split_whitespace().take(24).collect();
    let after = |name: &str| words.iter().position(|word| word.eq_ignore_ascii_case(name)).and_then(|at| words.get(at + 1..));
    let sku = |line, number: String, prefix: Option<&str>, suffix: Option<String>| CpuSku {
        line,
        number,
        prefix: prefix.map(str::to_ascii_uppercase),
        suffix,
        version: None,
    };

    if let Some(rest) = after("Core") {
        return parse_core(rest, sku);
    }
    if let Some(rest) = after("Xeon") {
        return parse_xeon(rest);
    }
    if let Some(rest) = after("Pentium").or_else(|| after("Celeron")) {
        let word = rest.iter().find(|word| !matches!(**word, "Gold" | "Silver"))?;
        let (prefix, digits) = split_letters(word);
        let (number, suffix) = split_number(digits, 3, 4)?;
        return (prefix.len() <= 1).then(|| sku(SkuLine::PentiumCeleron, number, some(prefix), suffix));
    }
    if let Some(rest) = after("Intel") {
        // `Intel N100`, and nothing longer: Atom names look different.
        let word = rest.first()?;
        let digits = word.strip_prefix('N')?;
        return matches!(split_number(digits, 2, 3)?, (_, None)).then(|| sku(SkuLine::IntelN, (*word).to_owned(), None, None));
    }
    if let Some(rest) = after("Ryzen") {
        return parse_ryzen(rest, sku);
    }
    if let Some(rest) = after("EPYC") {
        let word = rest.iter().find(|word| **word != "Embedded")?;
        let number = word.get(..4).filter(|n| n.bytes().all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b)))?;
        let suffix = word.get(4..).filter(|s| s.len() <= 1 && s.bytes().all(|b| b.is_ascii_uppercase()))?;
        return Some(sku(SkuLine::Epyc, number.to_owned(), None, some(suffix).map(str::to_owned)));
    }
    if let Some(rest) = after("Athlon") {
        let (number, suffix) = rest.iter().find_map(|word| split_number(word, 3, 4)).unwrap_or_default();
        return Some(sku(SkuLine::Athlon, number, None, suffix));
    }
    None
}

fn parse_core(rest: &[&str], sku: impl Fn(SkuLine, String, Option<&str>, Option<String>) -> CpuSku) -> Option<CpuSku> {
    let tier = *rest.first()?;
    let is_tier = |text: &str| matches!(text, "3" | "5" | "7" | "9");
    let found = |line, prefix, (number, suffix)| Some(sku(line, number, prefix, suffix));
    if tier == "Ultra" {
        let own_tier = rest.get(1)?;
        // `X7` and `X9` are the names of the top models since Panther Lake.
        is_tier(own_tier.trim_start_matches('X')).then_some(())?;
        return found(SkuLine::CoreUltra, None, split_number(rest.get(2)?, 3, 3)?);
    }
    if is_tier(tier) {
        return found(SkuLine::CoreNew, None, split_number(rest.get(1)?, 3, 3)?);
    }
    let (name, joined) = tier.split_once('-').unwrap_or((tier, ""));
    if !matches!(name, "i3" | "i5" | "i7" | "i9" | "m3" | "m5" | "m7" | "M") {
        return None;
    }
    if joined.is_empty() {
        // The first generation puts spaces around the letters: `i7 Q 720`.
        let next = *rest.get(1)?;
        if let Some(number) = split_number(next, 3, 5) {
            return found(SkuLine::Core, None, number);
        }
        let letters = next.len() <= 2 && next.bytes().all(|b| b.is_ascii_uppercase());
        return letters.then(|| found(SkuLine::Core, Some(next), split_number(rest.get(2)?, 3, 5)?)).flatten();
    }
    if joined.starts_with('N') && matches!(split_number(joined.get(1..)?, 3, 3), Some((_, None))) {
        return found(SkuLine::CoreN, None, (joined.to_owned(), None));
    }
    // `8Y75`: the Y stands between generation and number.
    if let Some((generation, number)) = joined.split_once('Y') {
        let number = number.trim_end_matches('c');
        let digits = |text: &str, count| text.len() == count && text.bytes().all(|b| b.is_ascii_digit());
        if digits(generation, 1) && digits(number, 2) {
            return found(SkuLine::CoreY, None, (format!("{generation}{number}"), Some("Y".into())));
        }
    }
    found(SkuLine::Core, None, split_number(joined, 3, 5)?)
}

fn parse_xeon(rest: &[&str]) -> Option<CpuSku> {
    let first = *rest.first()?;
    let metal = matches!(first, "Gold" | "Silver" | "Bronze" | "Platinum" | "Max");
    let (prefix, joined) = match first.split_once('-') {
        // `E3-1230`, `W-2145`, `D-1541`. The number may be the next word: `E7- 4870`.
        Some((line, joined)) => (line, joined),
        None if metal => (first, ""),
        None => split_letters(first),
    };
    let (number, used) = if joined.is_empty() { (*rest.get(1)?, 2) } else { (joined, 1) };
    let (number, suffix) = split_number(number, 4, 5)?;
    let version = rest.get(used).and_then(|word| word.strip_prefix(['v', 'V'])).and_then(|digit| digit.parse().ok());
    let prefix = some(prefix).filter(|p| p.len() <= 8).map(|p| if metal { p.to_owned() } else { p.to_ascii_uppercase() });
    Some(CpuSku { line: SkuLine::Xeon, number, prefix, suffix, version })
}

fn parse_ryzen(rest: &[&str], sku: impl Fn(SkuLine, String, Option<&str>, Option<String>) -> CpuSku) -> Option<CpuSku> {
    let first = *rest.first()?;
    if first == "Embedded" {
        let (letter, digits) = split_letters(rest.get(1)?);
        let (number, suffix) = split_number(digits, 3, 4)?;
        return Some(sku(SkuLine::Ryzen, number, some(letter), suffix));
    }
    if first == "Threadripper" {
        let (number, suffix) = split_number(rest.iter().skip(1).find(|word| **word != "PRO")?, 4, 4)?;
        return Some(sku(SkuLine::Threadripper, number, None, suffix));
    }
    let ai = first == "AI";
    let tier = if ai { rest.get(1)? } else { &first };
    let known = matches!(*tier, "3" | "5" | "7" | "9") || (ai && tier.to_ascii_lowercase().starts_with("max"));
    let mut letters = None;
    for word in rest.iter().skip(1 + usize::from(ai)) {
        match *word {
            "PRO" => {}
            // `Ryzen AI 9 HX 370`, `Ryzen 7 H 255`.
            "HX" | "H" | "HS" => letters = Some(*word),
            word => {
                let (number, suffix) = split_number(word, 3, 4).filter(|_| known)?;
                let line = if ai { SkuLine::RyzenAi } else { SkuLine::Ryzen };
                return Some(sku(line, number, letters, suffix));
            }
        }
    }
    None
}

/// `8700K` to `8700` and `K`. The rest must be a short group that starts with a letter.
fn split_number(word: &str, min: usize, max: usize) -> Option<(String, Option<String>)> {
    let digits = word.bytes().take_while(u8::is_ascii_digit).count();
    let (number, suffix) = (word.get(..digits)?, word.get(digits..)?);
    let ok = (min..=max).contains(&digits) && suffix.len() <= 4 && suffix.bytes().all(|b| b.is_ascii_alphanumeric());
    ok.then(|| (number.to_owned(), some(suffix).map(str::to_ascii_uppercase)))
}

/// `X5690` to `X` and `5690`.
fn split_letters(word: &str) -> (&str, &str) {
    let letters = word.bytes().take_while(u8::is_ascii_alphabetic).count();
    word.split_at_checked(letters).unwrap_or(("", word))
}

fn some(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures() {
        for (eax, family, model, stepping) in [
            (0x0009_06ea, 6, 158, 10),
            (0x0001_06e5, 6, 30, 5),
            (0x000b_0671, 6, 183, 1),
            (0x00a2_0f12, 25, 33, 2),
            (0x0087_0f10, 23, 113, 0),
        ] {
            assert_eq!(decode_signature(eax), CpuSignature { family, model, stepping }, "{eax:#x}");
        }
        // No overflow at the largest value.
        assert_eq!(decode_signature(u32::MAX), CpuSignature { family: 270, model: 255, stepping: 15 });
    }

    fn sig(family: u16, model: u16, stepping: u8) -> CpuSignature {
        CpuSignature { family, model, stepping }
    }

    /// The table of spec 01, section 7.1.
    #[test]
    fn the_table_of_the_spec() {
        use {CpuCodename as C, CpuSegment as S};
        let intel = CpuVendor::Intel;
        let amd = CpuVendor::Amd;
        let kaby = Some(GpuFamily::KabyLake);
        let coffee = Some(GpuFamily::CoffeeLake);
        for (brand, vendor, (family, model, stepping), igpu, codename, segment) in [
            ("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz", intel, (6, 158, 10), None, C::CoffeeLakeS, S::Desktop),
            ("Intel(R) Core(TM) i9-9900K CPU @ 3.60GHz", intel, (6, 158, 13), None, C::CoffeeLakeS, S::Desktop),
            ("Intel(R) Core(TM) i7-9750H CPU @ 2.60GHz", intel, (6, 158, 13), None, C::CoffeeLakeH, S::Mobile),
            ("Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz", intel, (6, 142, 10), kaby, C::KabyLakeR, S::Mobile),
            ("Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz", intel, (6, 142, 10), None, C::KabyLakeR, S::Mobile),
            ("Intel(R) Core(TM) i5-8259U CPU @ 2.30GHz", intel, (6, 142, 10), coffee, C::CoffeeLakeU, S::Mobile),
            ("Intel(R) Core(TM) i5-8259U CPU @ 2.30GHz", intel, (6, 142, 10), None, C::CoffeeLakeU, S::Mobile),
            ("Intel(R) Core(TM) i7 CPU         860  @ 2.80GHz", intel, (6, 30, 5), None, C::Lynnfield, S::Desktop),
            ("Intel(R) Core(TM) i7 CPU       Q 720  @ 1.60GHz", intel, (6, 30, 5), None, C::Clarksfield, S::Mobile),
            ("Intel(R) Core(TM) i5 CPU         650  @ 3.20GHz", intel, (6, 37, 5), None, C::Clarkdale, S::Desktop),
            ("Intel(R) Core(TM) i5 CPU       M 520  @ 2.40GHz", intel, (6, 37, 5), None, C::Arrandale, S::Mobile),
            ("Intel(R) Pentium(R) CPU G4560 @ 3.50GHz", intel, (6, 158, 9), None, C::KabyLake, S::Desktop),
            ("Intel(R) Core(TM) i7-4930K CPU @ 3.40GHz", intel, (6, 62, 4), None, C::IvyBridgeE, S::Hedt),
            ("Intel(R) Core(TM) i7-3930K CPU @ 3.20GHz", intel, (6, 45, 7), None, C::SandyBridgeE, S::Hedt),
            ("Intel(R) Xeon(R) CPU E3-1230 v3 @ 3.30GHz", intel, (6, 60, 3), None, C::Haswell, S::Desktop),
            ("13th Gen Intel(R) Core(TM) i9-13980HX", intel, (6, 183, 1), None, C::RaptorLakeHx, S::Mobile),
            ("Intel(R) Core(TM) i5-1035G4 CPU @ 1.10GHz", intel, (6, 126, 5), None, C::IceLakeU, S::Mobile),
            ("Intel(R) Core(TM) i7-2640M CPU @ 2.80GHz", intel, (6, 42, 7), None, C::SandyBridge, S::Mobile),
            ("Intel(R) Core(TM) i5-6500 CPU @ 3.20GHz", intel, (6, 94, 3), None, C::Skylake, S::Desktop),
            ("AMD Ryzen 7 5800X3D 8-Core Processor", amd, (25, 33, 2), None, C::Vermeer, S::Desktop),
            ("AMD Ryzen 7 3700X 8-Core Processor", amd, (23, 113, 0), None, C::Matisse, S::Desktop),
            ("AMD Ryzen 5 3400G with Radeon Vega Graphics", amd, (23, 24, 1), None, C::Picasso, S::Desktop),
            ("AMD Ryzen 7 5825U with Radeon Graphics", amd, (25, 80, 0), None, C::Barcelo, S::Mobile),
            ("AMD Ryzen 7 5700G with Radeon Graphics", amd, (25, 80, 0), None, C::Cezanne, S::Desktop),
            ("AMD Ryzen 9 7945HX with Radeon Graphics", amd, (25, 97, 2), None, C::DragonRange, S::Mobile),
            ("AMD Ryzen Embedded V1605B with Radeon Vega Gfx", amd, (23, 17, 0), None, C::GreatHornedOwl, S::Embedded),
            ("Intel(R) Core(TM) Ultra 9 285K", intel, (6, 198, 2), None, C::ArrowLakeS, S::Desktop),
        ] {
            let identity = identify(vendor, sig(family, model, stepping), brand, igpu);
            assert_eq!(identity.codename.value(), Some(&codename), "{brand}");
            assert_eq!(identity.segment.value(), Some(&segment), "{brand}");
        }
    }

    #[test]
    fn unlisted_models_are_not_guessed() {
        let identity = identify(CpuVendor::Intel, sig(6, 250, 0), "Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz", None);
        assert_eq!(identity.codename.reason(), Some(UnknownReason::NotInTable));
        assert_eq!(identity.segment.value(), Some(&CpuSegment::Desktop));
        for (vendor, signature) in [
            (CpuVendor::Intel, sig(6, 158, 8)),
            (CpuVendor::Intel, sig(6, 142, 0)),
            (CpuVendor::Intel, sig(19, 1, 0)),
            (CpuVendor::Amd, sig(25, 250, 0)),
            (CpuVendor::Other, sig(6, 158, 10)),
        ] {
            let identity = identify(vendor, signature, "", None);
            assert_eq!(identity.codename.or_unknown(), CpuCodename::Unknown);
            assert_eq!(identity.segment.or_unknown(), CpuSegment::Unknown);
        }
        // A name that we cannot read makes the table row a weaker clue.
        let engineering = identify(CpuVendor::Intel, sig(6, 158, 10), "Genuine Intel(R) CPU 0000%@", None);
        assert_eq!(engineering.codename.confidence(), Some(hackbook_types::Confidence::Inferred));
    }

    #[test]
    fn names_are_split_into_parts() {
        for (brand, line, prefix, number, suffix, version) in [
            ("Intel(R) Xeon(R) CPU           X5690  @ 3.47GHz", SkuLine::Xeon, "X", "5690", "", 0),
            ("Intel(R) Xeon(R) CPU E5-2670 0 @ 2.60GHz", SkuLine::Xeon, "E5", "2670", "", 0),
            ("Intel(R) Xeon(R) CPU E3-1505M v5 @ 2.80GHz", SkuLine::Xeon, "E3", "1505", "M", 5),
            ("Intel(R) Xeon(R) CPU E7- 4870  @ 2.40GHz", SkuLine::Xeon, "E7", "4870", "", 0),
            ("Intel(R) Xeon(R) Gold 6130 CPU @ 2.10GHz", SkuLine::Xeon, "Gold", "6130", "", 0),
            ("Intel(R) Xeon(R) W-2145 CPU @ 3.70GHz", SkuLine::Xeon, "W", "2145", "", 0),
            ("AMD Ryzen Threadripper PRO 5995WX 64-Cores", SkuLine::Threadripper, "", "5995", "WX", 0),
            ("AMD Ryzen AI 9 HX 370 w/ Radeon 890M", SkuLine::RyzenAi, "HX", "370", "", 0),
            ("AMD RYZEN AI MAX+ 395 w/ Radeon 8060S", SkuLine::RyzenAi, "", "395", "", 0),
            ("AMD Ryzen AI Max+ 395 w/ Radeon 8060S", SkuLine::RyzenAi, "", "395", "", 0),
            ("AMD Ryzen 7 PRO 4750U with Radeon Graphics", SkuLine::Ryzen, "", "4750", "U", 0),
            ("AMD Ryzen 7 255 w/ Radeon 780M Graphics", SkuLine::Ryzen, "", "255", "", 0),
            ("AMD EPYC 9654P 96-Core Processor", SkuLine::Epyc, "", "9654", "P", 0),
            ("AMD Athlon 200GE with Radeon Vega Graphics", SkuLine::Athlon, "", "200", "GE", 0),
            ("Intel(R) N100", SkuLine::IntelN, "", "N100", "", 0),
            ("Intel(R) Core(TM) i3-N305", SkuLine::CoreN, "", "N305", "", 0),
            ("Intel(R) Core(TM) m3-7Y30 CPU @ 1.00GHz", SkuLine::CoreY, "", "730", "Y", 0),
            ("Intel(R) Core(TM) i7 CPU       X 980  @ 3.33GHz", SkuLine::Core, "X", "980", "", 0),
            ("Intel(R) Core(TM) i7-1165G7 CPU @ 2.80GHz", SkuLine::Core, "", "1165", "G7", 0),
            ("Intel(R) Core(TM) 7 150U", SkuLine::CoreNew, "", "150", "U", 0),
            ("Intel(R) Core(TM)2 Duo CPU     E8400  @ 3.00GHz", SkuLine::Other, "", "", "", 0),
            ("Intel(R) Atom(TM) CPU  N450   @ 1.66GHz", SkuLine::Other, "", "", "", 0),
            ("AMD FX(tm)-8350 Eight-Core Processor", SkuLine::Other, "", "", "", 0),
        ] {
            let sku = parse_sku(brand);
            let expected = (line != SkuLine::Other).then(|| CpuSku {
                line,
                number: number.into(),
                prefix: some(prefix).map(Into::into),
                suffix: some(suffix).map(Into::into),
                version: (version > 0).then_some(version),
            });
            assert_eq!(sku, expected, "{brand}");
        }
    }

    #[test]
    fn strange_names_do_not_crash() {
        let words = ["Core", "i7", "i7-", "-", "Xeon", "v", "é", "8é00", "Ultra", "9", "AMD", "Ryzen", "AI", "EPYC", "é000",
            "Athlon", "Pentium", "Gen", "13th", "th", "N", "N100", "A10", "A8-", "PRO-7600B", "E2-9000é", "FX-", "X4", "Sempron", "Intel", "Embedded", "99999999999999", "8Y75", "(TM)", "@"];
        for a in words {
            for b in words {
                for c in words {
                    let brand = format!("{a} {b} {c}");
                    let _ = (parse_sku(&brand), display_name(&brand));
                    let _ = identify_from_name(CpuVendor::Other, &brand, None);
                }
            }
        }
    }

    #[test]
    fn display_names_are_short() {
        for (brand, name) in [
            ("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz", "Intel Core i7-8700K"),
            ("13th Gen Intel(R) Core(TM) i9-13980HX", "Intel Core i9-13980HX"),
            ("AMD Ryzen 7 5800X3D 8-Core Processor           ", "AMD Ryzen 7 5800X3D"),
            ("AMD Ryzen 7 5700G with Radeon Graphics", "AMD Ryzen 7 5700G"),
            ("", ""),
        ] {
            assert_eq!(display_name(brand), name);
        }
    }

    #[test]
    fn reported_code_names_are_checked() {
        use CpuCodename as C;
        let check = |vendor, brand, reported| identify_from_name(vendor, brand, reported).codename;
        let intel = CpuVendor::Intel;
        // The known mistakes of the reference table (spec 01, section 3.6.3).
        for (brand, reported, correct) in [
            ("Intel(R) Core(TM) i9-9900K CPU @ 3.60GHz", C::CoffeeLakeU, C::CoffeeLakeS),
            ("Intel(R) Core(TM) i7-9750H CPU @ 2.60GHz", C::CoffeeLakeS, C::CoffeeLakeH),
            ("Intel(R) Core(TM) i7 CPU 860 @ 2.80GHz", C::Clarksfield, C::Lynnfield),
            ("Intel(R) Core(TM) i5 CPU 650 @ 3.20GHz", C::Arrandale, C::Clarkdale),
            ("Intel(R) Pentium(R) CPU G4560 @ 3.50GHz", C::KabyLakeG, C::KabyLake),
            ("Intel(R) Core(TM) i7-4930K CPU @ 3.40GHz", C::IvyBridge, C::IvyBridgeE),
            ("Intel(R) Core(TM) i7-3930K CPU @ 3.20GHz", C::SandyBridge, C::SandyBridgeE),
            ("Intel(R) Xeon(R) CPU E3-1230 v3 @ 3.30GHz", C::HaswellE, C::Haswell),
        ] {
            assert_eq!(check(intel, brand, Some(reported)), Fact::inferred(correct, "cpu.sku"), "{brand}");
        }
        // A finer split in the report is fine, and a name that we cannot read decides nothing.
        let kept = check(intel, "Intel(R) Core(TM) i7-1360P", Some(C::RaptorLakePx));
        assert_eq!(kept, Fact::imported(C::RaptorLakePx, "report"));
        assert_eq!(check(intel, "Intel(R) Celeron(R) N4020", Some(C::GeminiLake)), Fact::imported(C::GeminiLake, "report"));
        assert_eq!(check(CpuVendor::Amd, "AMD Ryzen 7 5800X 8-Core Processor", None).value(), Some(&C::Vermeer));
        // An Intel code name on an AMD processor is nonsense.
        assert_eq!(check(CpuVendor::Amd, "AMD Eng Sample", Some(C::CoffeeLakeS)).reason(), Some(UnknownReason::NotInTable));
    }

    #[test]
    fn small_processors_without_a_code_name() {
        use CpuCodename as C;
        for (brand, codename, segment) in [
            ("Intel(R) Pentium(R) CPU G6950 @ 2.80GHz", C::Clarkdale, CpuSegment::Desktop),
            ("Intel(R) Celeron(R) CPU G530 @ 2.40GHz", C::SandyBridge, CpuSegment::Desktop),
            ("Intel(R) Pentium(R) CPU G2020 @ 2.90GHz", C::IvyBridge, CpuSegment::Desktop),
            ("Intel(R) Pentium(R) CPU G3258 @ 3.20GHz", C::Haswell, CpuSegment::Desktop),
            ("Intel(R) Pentium(R) CPU G4400 @ 3.30GHz", C::Skylake, CpuSegment::Desktop),
            ("Intel(R) Celeron(R) CPU G3930 @ 2.90GHz", C::KabyLake, CpuSegment::Desktop),
            ("Intel(R) Pentium(R) Gold G5400 CPU @ 3.70GHz", C::CoffeeLakeS, CpuSegment::Desktop),
            ("Intel(R) Pentium(R) Gold G6400 CPU @ 4.00GHz", C::CometLakeS, CpuSegment::Desktop),
            ("12th Gen Intel(R) Celeron(R) G6900", C::AlderLakeS, CpuSegment::Desktop),
            ("12th Gen Intel(R) Pentium(R) Gold G7400", C::AlderLakeS, CpuSegment::Desktop),
            ("12th Gen Intel(R) Pentium(R) 8505", C::AlderLakeU, CpuSegment::Mobile),
        ] {
            let found = identify_from_name(CpuVendor::Intel, brand, None);
            assert_eq!((found.codename, found.segment.value()), (Fact::inferred(codename, "cpu.sku"), Some(&segment)), "{brand}");
        }
        // Here the number alone does not decide it.
        for brand in ["Intel(R) Celeron(R) CPU G3900E @ 2.40GHz", "Pentium(R) Dual-Core  CPU      E5400  @ 2.70GHz", "Intel(R) Pentium(R) CPU G9999"] {
            assert_eq!(identify_from_name(CpuVendor::Intel, brand, None).codename.value(), None, "{brand}");
        }
    }

    /// A report has no family number, and these names are not in the table by model number.
    #[test]
    fn amd_processors_from_before_ryzen() {
        use CpuCodename::{AmdFamily15h as Big, AmdFamily16h as Small};
        use Tri::{No, Unknown};
        for (brand, expected) in [
            ("AMD FX(tm)-8350 Eight-Core Processor", Some((Big, No))),
            ("AMD FX-9830P RADEON R7, 12 COMPUTE CORES 4C+8G", Some((Big, Unknown))),
            ("AMD FX-670K Quad-Core Processor", Some((Big, No))),
            ("AMD A10-7850K Radeon R7, 12 Compute Cores 4C+8G", Some((Big, No))),
            ("AMD A8-6600K APU with Radeon(tm) HD Graphics", Some((Big, No))),
            ("AMD A8 PRO-7600B Radeon R7, 10 Compute Cores 4C+6G", Some((Big, No))),
            ("AMD PRO A10-8700B R6, 10 Compute Cores 4C+6G", Some((Big, Unknown))),
            ("AMD A8-7680 Radeon R7, 10 Compute Cores 4C+6G", Some((Big, Unknown))),
            ("AMD A9-9425 RADEON R5, 5 COMPUTE CORES 2C+3G", Some((Big, Unknown))),
            ("AMD E2-9000e RADEON R2, 4 COMPUTE CORES 2C+2G", Some((Big, Unknown))),
            ("AMD A4-5300 APU with Radeon(tm) HD Graphics", Some((Big, No))),
            ("AMD A4-5000 APU with Radeon(TM) HD Graphics", Some((Small, No))),
            ("AMD A8-7410 APU with AMD Radeon R5 Graphics", Some((Small, No))),
            ("AMD A10 Micro-6700T APU with AMD Radeon R6 Graphics", Some((Small, No))),
            ("AMD A10-6700T APU with Radeon(tm) HD Graphics", Some((Big, No))),
            ("AMD E1-2100 APU with Radeon(TM) HD Graphics", Some((Small, No))),
            ("AMD E2-3000 APU with Radeon(TM) HD Graphics", Some((Small, No))),
            ("AMD Athlon(tm) X4 860K Quad Core Processor", Some((Big, No))),
            ("AMD Athlon(tm) X4 950", Some((Big, Unknown))),
            ("AMD Athlon(tm) X4 530 Quad Core Processor", Some((Small, No))),
            ("AMD Athlon(tm) 5350 APU with Radeon(tm) R3", Some((Small, No))),
            ("AMD Sempron(tm) 2650 APU with Radeon(tm) R3", Some((Small, No))),
            ("AMD Sempron(tm) X2 240 Dual Core Processor", Some((Big, No))),
            // Older ones, without SSE4.2.
            ("AMD E2-3000M APU with Radeon(tm) HD Graphics", None),
            ("AMD A8-3870 APU with Radeon(tm) HD Graphics", None),
            ("AMD E1-1200 APU with Radeon(tm) HD Graphics", None),
            ("AMD E2-1800 APU with Radeon(tm) HD Graphics", None),
            ("AMD Athlon(tm) II X4 750 Processor", None),
            ("AMD Athlon(tm) 64 X2 Dual Core Processor 5000+", None),
            ("AMD Athlon(tm) X2 Dual Core Processor BE-2350", None),
            ("AMD Sempron(tm) X2 198 Dual-Core Processor", None),
            ("AMD Sempron(tm) Processor 2650+", None),
            ("AMD Phenom(tm) II X4 965 Processor", None),
            ("AMD Athlon(tm) 64 FX-60 Dual Core Processor", None),
            // Newer ones.
            ("AMD Athlon 3000G with Radeon Vega Graphics", None),
            ("AMD Ryzen 7 5800X 8-Core Processor", None),
        ] {
            assert_eq!(older_amd(brand), expected, "{brand}");
            let named = identify_from_name(CpuVendor::Amd, brand, None).codename;
            if let Some((codename, avx2)) = expected {
                assert_eq!(named, Fact::inferred(codename, "cpu.sku"), "{brand}");
                let features = family_features(codename, brand);
                assert_eq!((features.sse4_2, features.avx2), (Tri::Yes, avx2), "{brand}");
            }
        }
    }

    #[test]
    fn both_ways_to_name_a_processor_agree() {
        for (brand, vendor, (family, model, stepping)) in [
            ("Intel(R) Core(TM) i5-1035G4 CPU @ 1.10GHz", CpuVendor::Intel, (6, 126, 5)),
            ("11th Gen Intel(R) Core(TM) i7-1160G7 @ 1.20GHz", CpuVendor::Intel, (6, 140, 1)),
            ("11th Gen Intel(R) Core(TM) i7-11370H @ 3.30GHz", CpuVendor::Intel, (6, 140, 1)),
            ("11th Gen Intel(R) Core(TM) i7-11800H @ 2.30GHz", CpuVendor::Intel, (6, 141, 1)),
            ("12th Gen Intel(R) Core(TM) i7-1260P", CpuVendor::Intel, (6, 154, 3)),
            ("12th Gen Intel(R) Core(TM) i5-12400F", CpuVendor::Intel, (6, 151, 2)),
            ("Intel(R) Core(TM) i5-8265U CPU @ 1.60GHz", CpuVendor::Intel, (6, 142, 11)),
            ("Intel(R) Core(TM) i5-10210U CPU @ 1.60GHz", CpuVendor::Intel, (6, 142, 12)),
            ("Intel(R) Core(TM) i9-10900X CPU @ 3.70GHz", CpuVendor::Intel, (6, 85, 7)),
            ("Intel(R) Core(TM) i7-4600U CPU @ 2.10GHz", CpuVendor::Intel, (6, 69, 1)),
            ("Intel(R) Core(TM) Ultra 7 155H", CpuVendor::Intel, (6, 170, 4)),
            ("AMD Ryzen 7 2700X Eight-Core Processor", CpuVendor::Amd, (23, 8, 2)),
            ("AMD Ryzen 5 4600H with Radeon Graphics", CpuVendor::Amd, (23, 96, 1)),
            ("AMD Ryzen 7 5800H with Radeon Graphics", CpuVendor::Amd, (25, 80, 0)),
            ("AMD Ryzen 5 7600X 6-Core Processor", CpuVendor::Amd, (25, 97, 2)),
            ("AMD Ryzen 7 7840U w/ Radeon 780M Graphics", CpuVendor::Amd, (25, 116, 1)),
            ("AMD Ryzen 9 9950X 16-Core Processor", CpuVendor::Amd, (26, 68, 0)),
            ("AMD Ryzen Threadripper 3970X 32-Core Processor", CpuVendor::Amd, (23, 49, 0)),
        ] {
            let measured = identify(vendor, sig(family, model, stepping), brand, None);
            let from_name = identify_from_name(vendor, brand, None);
            assert!(measured.codename.is_known(), "{brand}");
            assert_eq!(measured.codename.value(), from_name.codename.value(), "{brand}");
            assert_eq!(measured.segment.value(), from_name.segment.value(), "{brand}");
        }
    }

    #[test]
    fn features_from_registers() {
        let text = |text: &str| {
            let mut bytes = [0u8; 48];
            bytes.iter_mut().zip(text.bytes()).for_each(|(to, from)| *to = from);
            let word = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
            [0, 16, 32].map(|at| CpuidRegisters { eax: word(at), ebx: word(at + 4), ecx: word(at + 8), edx: word(at + 12) })
        };
        // A made-up AMD family 16h processor: SSE4a, but neither SSE4.1 nor SSE4.2.
        let raw = RawCpuid {
            leaf0: CpuidRegisters { eax: 13, ebx: 0x6874_7541, ecx: 0x444d_4163, edx: 0x6974_6e65 },
            leaf1: CpuidRegisters { eax: 0x0070_0f01, ecx: 1 | 1 << 9, edx: 1 << 25 | 1 << 26, ..Default::default() },
            leaf7: Some(CpuidRegisters::default()),
            extended1: Some(CpuidRegisters { ecx: 1 << 6, edx: 1 << 29, ..Default::default() }),
            brand: Some(text("AMD Athlon(tm) 5350 APU with Radeon(tm) R3      ")),
        };
        let cpu = decode(&raw, None);
        assert_eq!(cpu.vendor.value(), Some(&CpuVendor::Amd));
        assert_eq!(cpu.codename.value(), Some(&CpuCodename::AmdFamily16h));
        let f = cpu.features;
        assert_eq!((f.sse4a, f.sse4_1, f.sse4_2, f.avx, f.avx2), (Tri::Yes, Tri::No, Tri::No, Tri::No, Tri::No));
        assert_eq!((f.x86_64, f.sse3, f.ssse3, f.sse2), (Tri::Yes, Tri::Yes, Tri::Yes, Tri::Yes));

        // An old processor has no leaf 7. A leaf that nobody read tells nothing.
        let mut old = raw.clone();
        old.leaf7 = None;
        assert_eq!(decode(&old, None).features.avx2, Tri::Unknown);
        old.leaf0.eax = 5;
        assert_eq!(decode(&old, None).features.avx2, Tri::No);
        let nothing = decode(&RawCpuid::default(), None);
        assert_eq!((nothing.signature, nothing.features), (None, CpuFeatures::default()));
        assert!(!nothing.vendor.is_known() && !nothing.codename.is_known());
    }

    #[test]
    fn cpuinfo_text() {
        let text = "processor\t: 0\nvendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 158\n\
            model name\t: Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz\nstepping\t: 10\n\
            flags\t\t: fpu sse sse2 lm pni ssse3 sse4_1 sse4_2 avx avx2\n\nprocessor\t: 1\nvendor_id\t: AuthenticAMD\n";
        let cpu = decode_cpuinfo(text, None);
        assert_eq!(cpu.codename.value(), Some(&CpuCodename::CoffeeLakeS));
        assert_eq!(cpu.display_name, "Intel Core i7-8700K");
        assert_eq!((cpu.features.sse3, cpu.features.avx2, cpu.features.avx512f), (Tri::Yes, Tri::Yes, Tri::No));
        assert!(!cpu.topology.physical_cores.is_known());

        // Without the flags line nothing is known about features.
        let cpu = decode_cpuinfo("vendor_id : GenuineIntel\nmodel name : x\n", None);
        assert_eq!((cpu.features, cpu.signature), (CpuFeatures::default(), None));
        for junk in ["", ":", "\n\n", "cpu family : 99999999\nmodel : -1\nstepping : x"] {
            assert_eq!(decode_cpuinfo(junk, None).signature, None);
        }
    }
}
