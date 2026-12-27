//! The cases of spec 03, section 7.1. All PCs are made up.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_data::{HardwareData, PointRelease, ReleaseFacts};
use hackbook_types::{
    CpuCodename as C, CpuSku, CpuVendor, DarwinVersion, DeviceKey, Fact, FormFactor, Gpu, GpuFamily, GpuKind, GpuPlan,
    GpuRole, InternetPlan, MacRelease::*, Monitor, Offer, PciId, SkuLine, SupportMatrix, Tri,
};

use super::*;
use crate::ladders as l;

fn id(text: &str) -> MacModelId {
    text.parse().unwrap()
}

/// First version, last release, Apple's T2 name and Touch ID. The first two columns come from
/// OpenCorePkg AppleModels, commit f2b0aba8; the two 2018 MacBook Pros start at 10.14 (03, 3.5).
const MODELS: &[(&str, &str, MacRelease, &str, bool)] = &[
    ("MacBookAir9,1", "10.15.3", Sequoia, "j230k", true),
    ("MacBookPro10,1", "10.8.2", Catalina, "", false),
    ("MacBookPro10,2", "10.8.2", Catalina, "", false),
    ("MacBookPro11,1", "10.9.4", BigSur, "", false),
    ("MacBookPro11,4", "10.10.3", Monterey, "", false),
    ("MacBookPro12,1", "10.10.2", Monterey, "", false),
    ("MacBookPro13,1", "10.12", Monterey, "", false),
    ("MacBookPro13,3", "10.12.1", Monterey, "", true),
    ("MacBookPro14,1", "10.12.5", Ventura, "", false),
    ("MacBookPro14,3", "10.12.5", Ventura, "", true),
    ("MacBookPro15,1", "10.14", Sequoia, "j680", true),
    ("MacBookPro15,2", "10.14", Sequoia, "j132", true),
    ("MacBookPro16,1", "10.15.1", Tahoe, "j152f", true),
    ("MacBookPro16,2", "10.15.4", Tahoe, "j214k", true),
    ("MacBookPro16,3", "10.15.4", Sequoia, "j223", true),
    ("MacBookPro8,1", "10.7.2", HighSierra, "", false),
    ("MacBookPro8,2", "10.7.2", HighSierra, "", false),
    ("MacPro6,1", "10.9.1", Monterey, "", false),
    ("MacPro7,1", "10.15.1", Tahoe, "j160", false),
    ("Macmini5,1", "10.7", HighSierra, "", false),
    ("Macmini5,3", "10.7", HighSierra, "", false),
    ("Macmini6,1", "10.8.1", Catalina, "", false),
    ("Macmini6,2", "10.8.2", Catalina, "", false),
    ("Macmini7,1", "10.10", Monterey, "", false),
    ("Macmini8,1", "10.14", Sequoia, "j174", false),
    ("iMac12,2", "10.6.6", HighSierra, "", false),
    ("iMac13,1", "10.8.2", Catalina, "", false),
    ("iMac13,2", "10.8.2", Catalina, "", false),
    ("iMac14,4", "10.9.3", BigSur, "", false),
    ("iMac15,1", "10.10.2", BigSur, "", false),
    ("iMac16,1", "10.11", Monterey, "", false),
    ("iMac16,2", "10.11", Monterey, "", false),
    ("iMac17,1", "10.11", Monterey, "", false),
    ("iMac18,1", "10.12.4", Ventura, "", false),
    ("iMac18,3", "10.12.4", Ventura, "", false),
    ("iMac19,1", "10.14.4", Sequoia, "", false),
    ("iMac20,1", "10.15.6", Tahoe, "j185", false),
    ("iMac20,2", "10.15.6", Tahoe, "j185f", false),
    ("iMacPro1,1", "10.13.2", Sequoia, "j137", false),
];

/// The point versions only have to be late ones.
const LATEST: [&str; 9] = ["10.13.6", "10.14.6", "10.15.7", "11.7", "12.7", "13.7", "14.7", "15.6", "26.1"];

const TAHOE_MODELS: [&str; 6] =
    ["MacBookPro16,1", "MacBookPro16,2", "MacBookPro16,4", "MacPro7,1", "iMac20,1", "iMac20,2"];

fn data() -> HardwareData {
    let releases = MacRelease::ALL.into_iter().zip(LATEST).map(|(release, version)| {
        let darwin = DarwinVersion::new(release.darwin_major(), 6, 0);
        let latest = PointRelease { macos: version.parse().unwrap(), darwin };
        (release, ReleaseFacts { latest, gets_security_updates: false, evidence: Evidence::Verified })
    });
    let models = MODELS.iter().map(|(name, min, max_release, t2, has_touch_id)| {
        let model = MacModel {
            min_macos: min.parse().unwrap(),
            max_release: *max_release,
            has_touch_id: *has_touch_id,
            secure_boot_model: (!t2.is_empty()).then(|| t2.to_string()),
            board_ids: vec![format!("Mac-of-{name}")],
            evidence: Evidence::Verified,
        };
        (id(name), model)
    });
    HardwareData { releases: releases.collect(), mac_models: models.collect(), ..HardwareData::default() }
}

/// Graphics devices for the tests: vendor, kind and family.
type Card = (u16, GpuKind, GpuFamily);
const fn intel(family: GpuFamily) -> Card {
    (0x8086, GpuKind::Integrated, family)
}
const fn radeon(family: GpuFamily) -> Card {
    (0x1002, GpuKind::Discrete, family)
}
const UHD630: Card = intel(GpuFamily::CoffeeLake);
const RX580: Card = radeon(GpuFamily::Polaris10);
const VEGA_APU: Card = (0x1002, GpuKind::Integrated, GpuFamily::VegaApu);
const GTX1060: Card = (0x10de, GpuKind::Discrete, GpuFamily::Pascal);

const SCREEN: GpuRole = GpuRole::Display;
const HELPER: GpuRole = GpuRole::HelperNoScreen;
const SECOND: GpuRole = GpuRole::Secondary;
const OFF: GpuRole = GpuRole::Disabled;

#[derive(Clone)]
struct Pc {
    profile: HardwareProfile,
    roles: BTreeMap<DeviceKey, GpuRole>,
    display: DeviceKey,
}

/// `sku` is the part after `i7-` or `Ryzen 5`.
fn pc(form: FormFactor, codename: C, sku: &str, cores: u16, gpus: &[(Card, GpuRole)]) -> Pc {
    let mut profile = HardwareProfile { form_factor: Fact::measured(form, "test"), ..HardwareProfile::default() };
    let digits = sku.bytes().take_while(u8::is_ascii_digit).count();
    let (number, suffix) = sku.split_at(digits);
    profile.cpu.vendor = Fact::measured(codename.vendor(), "test");
    profile.cpu.codename = Fact::measured(codename, "test");
    profile.cpu.segment = Fact::inferred(codename.segment(), "test");
    profile.cpu.topology.physical_cores = Fact::measured(cores, "test");
    profile.cpu.sku = Some(CpuSku {
        line: if codename.vendor() == CpuVendor::Amd { SkuLine::Ryzen } else { SkuLine::Core },
        number: number.to_owned(),
        prefix: None,
        suffix: (!suffix.is_empty()).then(|| suffix.to_owned()),
        version: None,
    });
    let mut roles = BTreeMap::new();
    let mut display = DeviceKey::imported(99);
    for (at, ((vendor, kind, family), role)) in gpus.iter().enumerate() {
        let key = DeviceKey::imported(at as u16);
        let mut gpu = Gpu::new(key.clone(), PciId::new(*vendor, 0x1000 + at as u16));
        gpu.kind = Fact::measured(*kind, "test");
        gpu.family = Fact::measured(*family, "test");
        profile.gpus.push(gpu);
        if *role == SCREEN {
            display = key.clone();
        }
        roles.insert(key, *role);
    }
    Pc { profile, roles, display }
}

fn desktop(codename: C, sku: &str, cores: u16, gpus: &[(Card, GpuRole)]) -> Pc {
    pc(FormFactor::Desktop, codename, sku, cores, gpus)
}

fn laptop(codename: C, sku: &str, cores: u16, gpus: &[(Card, GpuRole)]) -> Pc {
    pc(FormFactor::Laptop, codename, sku, cores, gpus)
}

impl Pc {
    fn plan(&self, release: MacRelease) -> ResolvedPlan {
        ResolvedPlan {
            target: MacTarget::whole(release, DarwinVersion::new(release.darwin_major(), 6, 0)),
            offer: Offer::NotYet { reason: SupportMatrix::NOT_LISTED },
            gpu: GpuPlan { display: self.display.clone(), roles: self.roles.clone(), cable_move: None },
            install_drive: DeviceKey::imported(50),
            disable: Vec::new(),
            internet: InternetPlan::NotSolved,
            pending_drive_mode_change: false,
            needs: Default::default(),
            not_working: Vec::new(),
            decisions: Vec::new(),
        }
    }

    fn choose(&self, release: MacRelease) -> Result<SmbiosDecision, SmbiosError> {
        choose_model(&self.profile, &self.plan(release), &data(), None)
    }

    fn pinned(&self, version: &str) -> Result<SmbiosDecision, SmbiosError> {
        let version: MacVersion = version.parse().unwrap();
        let mut plan = self.plan(version.release().unwrap());
        plan.target.pinned = Some(version);
        choose_model(&self.profile, &plan, &data(), None)
    }

    fn wanted(&self, release: MacRelease, model: &str) -> Result<SmbiosDecision, SmbiosError> {
        choose_model(&self.profile, &self.plan(release), &data(), Some(&id(model)))
    }

    /// Ladder and model, such as `P7 iMac19,1`.
    #[track_caller]
    fn gives(&self, release: MacRelease, expected: &str) -> SmbiosDecision {
        let decision = self.choose(release).unwrap();
        assert_eq!(short(&decision), expected, "{release}");
        decision
    }
}

fn short(decision: &SmbiosDecision) -> String {
    format!("{} {}", decision.rule.as_str().trim_start_matches("03."), decision.model)
}

fn has_notice(decision: &SmbiosDecision, key: &str) -> bool {
    decision.notices.iter().any(|notice| notice.key.as_str() == key)
}

#[test]
fn desktops_with_a_card() {
    let i5_9400f = desktop(C::CoffeeLakeS, "9400F", 6, &[(RX580, SCREEN)]);
    let decision = i5_9400f.gives(Sequoia, "D2 iMacPro1,1");
    assert_eq!(decision.evidence, Evidence::ReferenceOnly);
    assert!(!decision.hints.needs_restrict_events && decision.hints.expects_no_igpu);
    assert_eq!(decision.hints.secure_boot_model.as_deref(), Some("j137"));
    let decision = i5_9400f.gives(Tahoe, "D2 MacPro7,1");
    assert!(decision.hints.needs_restrict_events);
    assert_eq!(decision.evidence, Evidence::Uncertain);

    let both = [(UHD630, HELPER), (RX580, SCREEN)];
    let i7_9700k = desktop(C::CoffeeLakeS, "9700K", 8, &both);
    let decision = i7_9700k.gives(Sonoma, "P7 iMac19,1");
    assert_eq!((decision.source, decision.evidence), (ChoiceSource::Automatic, Evidence::Verified));
    assert!(!decision.hints.expects_no_igpu && decision.notices.is_empty());
    i7_9700k.gives(HighSierra, "P7 iMac18,3");
    // iMac19,1 starts at 10.14.4.
    assert_eq!(short(&i7_9700k.pinned("10.14").unwrap()), "P7 iMac18,3");
    assert_eq!(short(&i7_9700k.pinned("10.14.4").unwrap()), "P7 iMac19,1");

    let navi23 = radeon(GpuFamily::Navi23);
    let i9_10900k = desktop(C::CometLakeS, "10900K", 10, &[(intel(GpuFamily::CometLake), HELPER), (navi23, SCREEN)]);
    assert!(has_notice(&i9_10900k.gives(Ventura, "P9 iMac20,2"), "smbios.placeholderBoardCode"));

    let xe = intel(GpuFamily::IntelXeLp);
    let i9_12900k = desktop(C::AlderLakeS, "12900K", 16, &[(xe, OFF), (radeon(GpuFamily::Navi21), SCREEN)]);
    i9_12900k.gives(Sequoia, "D2 iMacPro1,1");

    let i7_6950x = desktop(C::BroadwellE, "6950X", 10, &[(RX580, SCREEN)]);
    assert_eq!(i7_6950x.gives(Ventura, "D2 iMacPro1,1").evidence, Evidence::Verified);
}

#[test]
fn amd_processors_and_old_cards() {
    let ryzen = desktop(C::Matisse, "3600", 6, &[(RX580, SCREEN)]);
    ryzen.gives(Monterey, "D3 MacPro7,1");
    ryzen.gives(Mojave, "D3 iMacPro1,1");
    let old_card = desktop(C::Matisse, "3600", 6, &[(radeon(GpuFamily::Gcn1), SCREEN)]);
    assert_eq!(old_card.gives(Monterey, "D4 MacPro6,1").evidence, Evidence::Verified);
    let kepler = desktop(C::Matisse, "3600", 6, &[((0x10de, GpuKind::Discrete, GpuFamily::Kepler), SCREEN)]);
    assert_eq!(kepler.gives(BigSur, "D4 MacPro6,1").evidence, Evidence::Uncertain);
    // One newer card is enough.
    let mixed = [(radeon(GpuFamily::Gcn1), SECOND), (RX580, SCREEN)];
    desktop(C::Matisse, "3600", 6, &mixed).gives(Monterey, "D3 MacPro7,1");
    desktop(C::Cezanne, "5600G", 6, &[(VEGA_APU, SCREEN)]).gives(Ventura, "D5 iMacPro1,1");
    laptop(C::Lucienne, "5500U", 6, &[(VEGA_APU, SCREEN)]).gives(Ventura, "L16 MacBookPro16,2");
}

#[test]
fn older_desktops() {
    let haswell = [(intel(GpuFamily::Haswell), HELPER), (radeon(GpuFamily::Gcn2), SCREEN)];
    let i7_4790k = desktop(C::Haswell, "4790K", 4, &haswell);
    i7_4790k.gives(BigSur, "P3 iMac15,1");
    i7_4790k.gives(Monterey, "P3 iMac17,1");
    // From macOS 13 on, the model expects the built-in graphics to be off.
    let decision = i7_4790k.gives(Sonoma, "P3 iMacPro1,1");
    assert!(decision.hints.expects_no_igpu && has_notice(&decision, "smbios.builtInGraphicsOff"));

    let i7_3770 = desktop(C::IvyBridge, "3770", 4, &[(intel(GpuFamily::IvyBridge), SCREEN)]);
    i7_3770.gives(BigSur, "I2 iMac14,4");
    // OpenCore Legacy Patcher brings the driver back there.
    assert_eq!(i7_3770.gives(Monterey, "I2 iMac18,1").evidence, Evidence::Uncertain);
    i7_3770.gives(Tahoe, "I2 iMac20,1");

}

#[test]
fn desktops_without_a_card() {
    let comet = intel(GpuFamily::CometLake);
    assert_eq!(
        desktop(C::CometLakeS, "10400", 6, &[(comet, SCREEN)]).gives(Tahoe, "I8 iMac20,1").evidence,
        Evidence::Uncertain
    );
    // Eight cores do not make it a mini PC.
    desktop(C::CoffeeLakeS, "9700K", 8, &[(UHD630, SCREEN)]).gives(Sequoia, "I7 iMac19,1");
}

#[test]
fn laptops() {
    let kaby = intel(GpuFamily::KabyLake);
    let i5_8250u = laptop(C::KabyLakeR, "8250U", 4, &[(kaby, SCREEN)]);
    i5_8250u.gives(Ventura, "L9 MacBookPro14,1");
    i5_8250u.gives(Sonoma, "L9 MacBookPro15,2");

    let i7_8750h = laptop(C::CoffeeLakeH, "8750H", 6, &[(UHD630, SCREEN), (GTX1060, OFF)]);
    i7_8750h.gives(Sequoia, "L12 MacBookPro15,1");
    i7_8750h.gives(Tahoe, "L12 MacBookPro16,1");
    laptop(C::CoffeeLakeH, "9750H", 6, &[(UHD630, SCREEN)]).gives(Mojave, "L14 MacBookPro15,1");
    // Without a model number we take the models that cover more releases.
    laptop(C::CoffeeLakeH, "", 6, &[(UHD630, SCREEN)]).gives(Sequoia, "L12 MacBookPro15,1");

    let i5_10210u = laptop(C::CometLakeU, "10210U", 4, &[(UHD630, SCREEN)]);
    assert!(has_notice(&i5_10210u.gives(Sequoia, "L13 MacBookPro16,3"), "smbios.placeholderBoardCode"));

    let ice = laptop(C::IceLakeU, "1035G1", 4, &[(intel(GpuFamily::IceLake), SCREEN)]);
    ice.gives(Sonoma, "L15 MacBookAir9,1");
    ice.gives(Tahoe, "L15 MacBookPro16,2");

    let i7_6700hq = laptop(C::Skylake, "6700HQ", 4, &[(intel(GpuFamily::Skylake), SCREEN)]);
    assert!(i7_6700hq.gives(Mojave, "L8 MacBookPro13,3").hints.needs_no_touch_id);
    assert!(!i7_6700hq.gives(Catalina, "L8 MacBookPro13,3").hints.needs_no_touch_id);
    assert!(i7_6700hq.pinned("10.15.4").unwrap().hints.needs_no_touch_id);
    assert!(!i7_6700hq.pinned("10.13.3").unwrap().hints.needs_no_touch_id);
    // A fast laptop processor with two cores suits the small models.
    laptop(C::Haswell, "4310H", 2, &[(intel(GpuFamily::Haswell), SCREEN)]).gives(BigSur, "L4 MacBookPro11,1");
}

#[test]
fn mini_pcs() {
    let coffee = [(UHD630, SCREEN)];
    let mut nuc = desktop(C::CoffeeLakeU, "8259U", 4, &coffee);
    let generic = nuc.gives(Ventura, "M7 Macmini8,1");
    assert_eq!(generic.evidence, Evidence::Uncertain, "a mobile processor is only a hint");
    nuc.profile.board.board_model = Some("NUC8i5BEH".into());
    assert_eq!(nuc.gives(Ventura, "M7 Macmini8,1").evidence, Evidence::ReferenceOnly);
    let known = pc(FormFactor::MiniPc, C::CoffeeLakeU, "8259U", 4, &coffee);
    assert_eq!(known.gives(Ventura, "M7 Macmini8,1").evidence, Evidence::Verified);
    // An all-in-one PC with the same processor has a screen, so it is no mini PC.
    pc(FormFactor::AllInOne, C::CoffeeLakeU, "8259U", 4, &coffee).gives(Ventura, "I7 iMac19,1");
    pc(FormFactor::MiniPc, C::SandyBridge, "2400", 4, &[(intel(GpuFamily::SandyBridge), SCREEN)])
        .gives(HighSierra, "M1 Macmini5,3");
}

#[test]
fn a_macos_older_than_every_model_has_its_own_answer() {
    let ice = laptop(C::IceLakeU, "1035G1", 4, &[(intel(GpuFamily::IceLake), SCREEN)]);
    let rule = RuleId::from_static("03.L15");
    assert_eq!(ice.choose(Mojave), Err(SmbiosError::ReleaseTooOld { rule, release: Mojave }));
    let sandy = laptop(C::SandyBridge, "2520M", 2, &[(intel(GpuFamily::SandyBridge), SCREEN)]);
    sandy.gives(Mojave, "L1 MacBookPro11,4");
}

/// 00, B05: only the plan decides which device shows the picture.
#[test]
fn the_plan_decides_about_graphics_and_monitors_do_not() {
    let with = |igpu, card| desktop(C::CoffeeLakeS, "9700K", 8, &[(UHD630, igpu), (RX580, card)]);
    with(HELPER, SCREEN).gives(Sequoia, "P7 iMac19,1");
    with(SCREEN, SECOND).gives(Sequoia, "P7 iMac19,1");
    with(SCREEN, OFF).gives(Sequoia, "I7 iMac19,1");
    with(OFF, SCREEN).gives(Sequoia, "D2 iMacPro1,1");

    let mut pc = with(OFF, SCREEN);
    let before = pc.choose(Sequoia);
    // The cable is still in the motherboard.
    let igpu = pc.profile.gpus[0].key.clone();
    pc.profile.monitors.push(Monitor { gpu: Some(igpu), active: Tri::Yes, ..Monitor::default() });
    assert_eq!(pc.choose(Sequoia), before);

    // The iMac Pro needs the Intel graphics off, but here they show the picture.
    let gpus = [(intel(GpuFamily::Haswell), SCREEN), (RX580, SECOND)];
    let error = desktop(C::Haswell, "4790K", 4, &gpus).choose(Sonoma).unwrap_err();
    let rule = RuleId::from_static("03.P3");
    assert_eq!(error, SmbiosError::PictureFromIntelGraphics { rule, release: Sonoma });
}

/// The Macs of that time had both kinds of graphics too. Nobody has told us how it goes.
#[test]
fn laptops_whose_screen_hangs_on_the_card() {
    let navi14 = radeon(GpuFamily::Navi14);
    for pc in [
        laptop(C::CoffeeLakeH, "8750H", 6, &[(UHD630, OFF), (RX580, SCREEN)]),
        laptop(C::Cezanne, "5800H", 8, &[(VEGA_APU, OFF), (navi14, SCREEN)]),
        laptop(C::Rembrandt, "6800H", 8, &[(radeon(GpuFamily::Navi23), SCREEN)]),
        laptop(C::AlderLakeH, "12700H", 14, &[(intel(GpuFamily::IntelXeLp), OFF), (radeon(GpuFamily::Navi23), SCREEN)]),
    ] {
        assert_eq!(pc.gives(Sequoia, "L17 MacBookPro16,1").evidence, Evidence::Uncertain);
        pc.gives(Mojave, "L17 MacBookPro15,1");
        pc.gives(Tahoe, "L17 MacBookPro16,1");
    }
}

/// Their own Macs have an older serial number format, so the next ones have to do.
#[test]
fn the_first_core_processors() {
    let polaris = [(RX580, SCREEN)];
    for pc in [
        desktop(C::Bloomfield, "920", 4, &polaris),
        desktop(C::Gulftown, "980X", 6, &polaris),
        desktop(C::Lynnfield, "860", 4, &polaris),
        desktop(C::Clarkdale, "650", 2, &polaris),
    ] {
        pc.gives(HighSierra, "D0 MacPro6,1");
        pc.gives(Monterey, "D0 MacPro6,1");
        pc.gives(Ventura, "D0 iMacPro1,1");
        pc.gives(Tahoe, "D0 MacPro7,1");
    }
    let arrandale = laptop(C::Arrandale, "540M", 2, &[(intel(GpuFamily::IronLake), SCREEN)]);
    assert_eq!(arrandale.gives(HighSierra, "L0 MacBookPro8,1").evidence, Evidence::Uncertain);
    arrandale.gives(Monterey, "L0 MacBookPro11,4");
    let penryn = desktop(C::Penryn, "9550", 4, &polaris);
    assert_eq!(penryn.gives(HighSierra, "D0 MacPro6,1").evidence, Evidence::Uncertain);
    // No Mac fits one that shows the picture with its own graphics.
    for old in [desktop(C::Clarkdale, "650", 2, &[(intel(GpuFamily::IronLake), SCREEN)]), laptop(C::Penryn, "9550", 2, &[(intel(GpuFamily::IronLake), SCREEN)])] {
        assert_eq!(old.choose(HighSierra), Err(SmbiosError::GenerationUnsupported));
    }
}

#[test]
fn nothing_is_guessed() {
    let coffee = [(UHD630, SCREEN)];
    let error = |pc: Pc| pc.choose(Sequoia).unwrap_err();
    let xe = (intel(GpuFamily::IntelXeLp), OFF);
    assert_eq!(error(laptop(C::TigerLakeUp3, "1165G7", 4, &[xe])), SmbiosError::NoUsableGpu);
    assert_eq!(error(laptop(C::CoffeeLakeH, "8750H", 6, &[])), SmbiosError::NoUsableGpu);

    let missing = |pc: Pc| matches!(pc.choose(Sequoia), Err(SmbiosError::MissingFact { .. }));
    assert!(missing(pc(FormFactor::Unknown, C::CoffeeLakeS, "9700K", 8, &coffee)));
    assert!(missing(desktop(C::Unknown, "9700K", 8, &coffee)));
    assert!(missing(laptop(C::CoffeeLakeH, "8750H", 0, &coffee)));
    let no_kind = (0x8086, GpuKind::Unknown, GpuFamily::CoffeeLake);
    assert!(missing(desktop(C::CoffeeLakeS, "9700K", 8, &[(no_kind, SCREEN)])));
    assert!(missing(desktop(C::Matisse, "3600", 6, &[(radeon(GpuFamily::Unknown), SCREEN)])));
    // A battery alone does not make a laptop. It can be a backup power unit.
    let mut battery = pc(FormFactor::Unknown, C::CoffeeLakeS, "9700K", 8, &coffee);
    battery.profile.has_battery = Tri::Yes;
    assert!(missing(battery));

    // A plan for another PC.
    let mut other = desktop(C::CoffeeLakeS, "9700K", 8, &coffee);
    other.profile.gpus.clear();
    assert_eq!(error(other), SmbiosError::PlanMismatch);
    let mut twice = desktop(C::CoffeeLakeS, "9700K", 8, &[(UHD630, SCREEN), (RX580, SCREEN)]);
    twice.display = twice.profile.gpus[0].key.clone();
    assert_eq!(error(twice), SmbiosError::PlanMismatch);
}

#[test]
fn versions_that_do_not_fit() {
    let amd = laptop(C::Lucienne, "5500U", 6, &[(VEGA_APU, SCREEN)]);
    let needs = MacVersion::new(10, 15, 4);
    assert_eq!(amd.pinned("10.15.1"), Err(SmbiosError::PinnedVersionTooOld { model: id("MacBookPro16,2"), needs }));
    let mut plan = amd.plan(Sequoia);
    let pinned = MacVersion::new(14, 1, 0);
    plan.target.pinned = Some(pinned);
    let wrong = SmbiosError::PinnedVersionMismatch { pinned, release: Sequoia };
    assert_eq!(choose_model(&amd.profile, &plan, &data(), None), Err(wrong));

    // Holes in the tables stop the choice. They must not lead to a worse model.
    let mut no_release = data();
    no_release.releases.remove(&Sequoia);
    let plan = amd.plan(Sequoia);
    let error = choose_model(&amd.profile, &plan, &no_release, None).unwrap_err();
    assert_eq!(error, SmbiosError::ReleaseDataMissing { release: Sequoia });
    let mut no_model = data();
    no_model.mac_models.remove(&id("MacBookPro16,2"));
    let error = choose_model(&amd.profile, &plan, &no_model, None).unwrap_err();
    assert_eq!(error, SmbiosError::ModelDataMissing { model: "MacBookPro16,2".into() });
}

#[test]
fn the_user_can_pick_another_model_that_fits() {
    let pc = desktop(C::CoffeeLakeS, "9700K", 8, &[(UHD630, HELPER), (RX580, SCREEN)]);
    let automatic = pc.gives(Sequoia, "P7 iMac19,1");
    let mut others = ["Macmini8,1", "iMac20,1", "iMac20,2", "iMacPro1,1", "MacPro7,1"].map(id);
    others.sort();
    assert_eq!(automatic.alternatives, others);
    let own = pc.wanted(Sequoia, "iMac20,1").unwrap();
    assert_eq!((own.source, own.evidence), (ChoiceSource::UserOverride, Evidence::Uncertain));
    assert!(own.alternatives.contains(&automatic.model) && !own.alternatives.contains(&own.model));
    // Every model on offer can be chosen.
    for model in &automatic.alternatives {
        assert_eq!(pc.wanted(Sequoia, model.as_str()).unwrap().model, *model);
    }
    // The recommended one keeps its evidence when the user picks it.
    assert_eq!(pc.wanted(Sequoia, "iMac19,1").unwrap().evidence, Evidence::Verified);
    let refused = |pc: &Pc, release, model| {
        assert_eq!(pc.wanted(release, model), Err(SmbiosError::ModelNotAllowed { model: id(model) }));
    };
    refused(&pc, Sequoia, "MacBookPro16,1");
    refused(&pc, Tahoe, "iMac19,1");
    let card_only = desktop(C::CoffeeLakeS, "9400F", 6, &[(RX580, SCREEN)]);
    refused(&card_only, Sequoia, "iMac19,1");
    let missing = SmbiosError::ModelDataMissing { model: "iMac99,1".into() };
    assert_eq!(pc.wanted(Sequoia, "iMac99,1"), Err(missing));
}

/// The matrix of 03, section 3.5, oldest release first. `5*` means five releases in a row,
/// and `-` that no model fits.
#[rustfmt::skip]
const MATRIX: &[(&l::Ladder, &str)] = &[
    (&l::D0, "5*MacPro6,1 3*iMacPro1,1 1*MacPro7,1"),
    (&l::D1, "5*MacPro6,1 3*iMacPro1,1 1*MacPro7,1"),
    (&l::D4, "5*MacPro6,1 3*iMacPro1,1 1*MacPro7,1"),
    (&l::D2, "8*iMacPro1,1 1*MacPro7,1"),
    (&l::D5, "8*iMacPro1,1 1*MacPro7,1"),
    (&l::D3, "2*iMacPro1,1 7*MacPro7,1"),
    (&l::P1, "1*iMac12,2 4*MacPro6,1 3*iMacPro1,1 1*MacPro7,1"),
    (&l::P2, "3*iMac13,2 1*iMac15,1 1*MacPro6,1 3*iMacPro1,1 1*MacPro7,1"),
    (&l::P3, "4*iMac15,1 1*iMac17,1 3*iMacPro1,1 1*MacPro7,1"),
    (&l::P4, "5*iMac17,1 3*iMacPro1,1 1*MacPro7,1"),
    (&l::P5, "5*iMac17,1 1*iMac18,3 2*iMac19,1 1*iMac20,1"),
    (&l::P6, "6*iMac18,3 2*iMac19,1 1*iMac20,1"),
    (&l::P7, "1*iMac18,3 7*iMac19,1 1*iMac20,1"),
    (&l::I7, "1*iMac18,3 7*iMac19,1 1*iMac20,1"),
    (&l::P8, "1*iMac18,3 1*iMac19,1 7*iMac20,1"),
    (&l::I8, "1*iMac18,3 1*iMac19,1 7*iMac20,1"),
    (&l::P9, "1*iMac18,3 1*iMac19,1 7*iMac20,2"),
    (&l::I9, "1*iMac18,3 1*iMac19,1 7*iMac20,2"),
    (&l::I1, "1*iMac12,2 3*iMac14,4 2*iMac18,1 2*iMac19,1 1*iMac20,1"),
    (&l::I2, "3*iMac13,1 1*iMac14,4 2*iMac18,1 2*iMac19,1 1*iMac20,1"),
    (&l::I3, "4*iMac14,4 1*iMac16,2 1*iMac18,1 2*iMac19,1 1*iMac20,1"),
    (&l::I4, "5*iMac16,2 1*iMac18,1 2*iMac19,1 1*iMac20,1"),
    (&l::I5, "5*iMac17,1 1*iMac18,1 2*iMac19,1 1*iMac20,1"),
    (&l::I6, "6*iMac18,1 2*iMac19,1 1*iMac20,1"),
    (&l::M1_TWO_CORES, "1*Macmini5,1 4*Macmini7,1 1*iMac18,1 2*Macmini8,1 1*iMac20,1"),
    (&l::M1_FOUR_CORES, "1*Macmini5,3 4*Macmini7,1 1*iMac18,1 2*Macmini8,1 1*iMac20,1"),
    (&l::M2_TWO_CORES, "3*Macmini6,1 2*Macmini7,1 1*iMac18,1 2*Macmini8,1 1*iMac20,1"),
    (&l::M2_FOUR_CORES, "3*Macmini6,2 2*Macmini7,1 1*iMac18,1 2*Macmini8,1 1*iMac20,1"),
    (&l::M3, "5*Macmini7,1 1*iMac18,1 2*Macmini8,1 1*iMac20,1"),
    (&l::M4, "5*iMac16,1 1*iMac18,1 2*Macmini8,1 1*iMac20,1"),
    (&l::M5, "5*iMac17,1 1*iMac18,1 2*Macmini8,1 1*iMac20,1"),
    (&l::M6, "6*iMac18,1 2*Macmini8,1 1*iMac20,1"),
    (&l::M7, "1*iMac18,1 7*Macmini8,1 1*iMac20,1"),
    (&l::M8, "2*- 6*MacBookAir9,1 1*MacBookPro16,2"),
    (&l::L15, "2*- 6*MacBookAir9,1 1*MacBookPro16,2"),
    (&l::L0, "1*MacBookPro8,1 4*MacBookPro11,4 1*MacBookPro14,1 2*MacBookPro15,2 1*MacBookPro16,2"),
    (&l::L1_LOW, "1*MacBookPro8,1 4*MacBookPro11,4 1*MacBookPro14,1 2*MacBookPro15,2 1*MacBookPro16,2"),
    (&l::L1_HIGH, "1*MacBookPro8,2 4*MacBookPro11,4 1*MacBookPro14,1 2*MacBookPro15,1 1*MacBookPro16,1"),
    (&l::L2, "3*MacBookPro10,2 1*MacBookPro11,1 1*MacBookPro11,4 1*MacBookPro14,1 2*MacBookPro15,2 1*MacBookPro16,2"),
    (&l::L3, "3*MacBookPro10,1 2*MacBookPro11,4 1*MacBookPro14,1 2*MacBookPro15,1 1*MacBookPro16,1"),
    (&l::L4, "4*MacBookPro11,1 1*MacBookPro11,4 1*MacBookPro14,1 2*MacBookPro15,2 1*MacBookPro16,2"),
    (&l::L5, "5*MacBookPro11,4 1*MacBookPro14,1 2*MacBookPro15,1 1*MacBookPro16,1"),
    (&l::L6_LOW, "5*MacBookPro12,1 1*MacBookPro14,1 2*MacBookPro15,2 1*MacBookPro16,2"),
    (&l::L6_HIGH, "5*MacBookPro11,4 1*MacBookPro14,1 2*MacBookPro15,1 1*MacBookPro16,1"),
    (&l::L7, "5*MacBookPro13,1 1*MacBookPro14,1 2*MacBookPro15,2 1*MacBookPro16,2"),
    (&l::L8, "5*MacBookPro13,3 1*MacBookPro14,1 2*MacBookPro15,1 1*MacBookPro16,1"),
    (&l::L9, "6*MacBookPro14,1 2*MacBookPro15,2 1*MacBookPro16,2"),
    (&l::L10, "6*MacBookPro14,3 2*MacBookPro15,1 1*MacBookPro16,1"),
    (&l::L11, "1*MacBookPro14,1 7*MacBookPro15,2 1*MacBookPro16,2"),
    (&l::L12, "1*MacBookPro14,3 7*MacBookPro15,1 1*MacBookPro16,1"),
    (&l::L13, "1*MacBookPro14,1 1*MacBookPro15,2 6*MacBookPro16,3 1*MacBookPro16,2"),
    (&l::L14, "1*MacBookPro14,3 1*MacBookPro15,1 7*MacBookPro16,1"),
    (&l::X1, "8*iMacPro1,1 1*MacPro7,1"),
    (&l::X2, "2*- 7*MacBookPro16,2"),
    (&l::L16, "2*- 7*MacBookPro16,2"),
    (&l::L17, "1*MacBookPro14,3 1*MacBookPro15,1 7*MacBookPro16,1"),
    (&l::D2_HEDT, "8*iMacPro1,1 1*MacPro7,1"),
];

#[test]
fn every_ladder_gives_the_matrix_of_the_spec() {
    let data = data();
    for (ladder, expected) in MATRIX {
        let expected = expected.split(' ').flat_map(|run| {
            let (times, model) = run.split_once('*').unwrap();
            vec![model; times.parse().unwrap()]
        });
        let expected: Vec<_> = expected.collect();
        let found = MacRelease::ALL.map(|release| {
            let target = MacTarget::whole(release, DarwinVersion::new(release.darwin_major(), 0, 0));
            let version = latest(release, &data).unwrap();
            walk(ladder, &target, version, &data, Screen::Card).map_or("-", |rung| rung.id.as_str())
        });
        assert_eq!(found.as_slice(), expected, "{}", ladder.rule);
    }
    for ladder in l::ALL.iter() {
        assert!(MATRIX.iter().any(|(known, _)| std::ptr::eq(*known, *ladder)), "{} is not tested", ladder.rule);
    }
}

#[test]
fn every_model_in_use_can_get_an_identity() {
    for model in l::ALL.iter().flat_map(|ladder| ladder.models) {
        let ports = [];
        let random = std::array::from_fn(|at| at as u8);
        assert!(identity::MacIdentity::create(&id(model), &random, &ports).is_ok(), "{model}");
    }
}

/// Many made-up PCs, also senseless ones. Nothing panics, and some things never happen.
#[test]
fn rules_that_hold_for_every_pc() {
    let data = data();
    let igpus = [UHD630, intel(GpuFamily::Haswell), VEGA_APU];
    let cards = [RX580, GTX1060, radeon(GpuFamily::Gcn1), radeon(GpuFamily::Unknown)];
    let mut sets = vec![vec![]];
    for role in [SCREEN, HELPER, OFF] {
        sets.extend(igpus.map(|igpu| vec![(igpu, role)]));
        sets.extend(cards.map(|card| vec![(card, SCREEN), (UHD630, role)]));
    }
    sets.push(vec![(RX580, SECOND), (UHD630, SCREEN)]);
    sets.push(vec![(RX580, SECOND), (VEGA_APU, SCREEN)]);

    let mut chosen = 0;
    for form in FormFactor::ALL.iter().copied() {
        for codename in C::ALL.iter().copied() {
            for (sku, cores) in [("4600U", 2), ("9750H", 6), ("9900K", 10), ("", 0)] {
                for gpus in &sets {
                    let one = pc(form, codename, sku, cores, gpus);
                    let mut other = one.clone();
                    other.profile.gpus.reverse();
                    for release in [HighSierra, Catalina, Ventura, Tahoe] {
                        let plan = one.plan(release);
                        let decision = choose_model(&one.profile, &plan, &data, None);
                        assert_eq!(decision, choose_model(&other.profile, &plan, &data, None));
                        let Ok(decision) = decision else { continue };
                        chosen += 1;
                        let (model, rule) = (&decision.model, short(&decision));
                        let table = &data.mac_models[model];
                        assert!(supports(table, release, latest(release, &data).unwrap()), "{rule}");
                        assert!(release != Tahoe || TAHOE_MODELS.contains(&model.as_str()), "{rule}");
                        assert!(decision.evidence <= Evidence::Verified, "nobody tested anything");
                        assert!(release != Tahoe || decision.evidence == Evidence::Uncertain, "{rule}");
                        assert!(!decision.alternatives.contains(model));
                        let igpu_runs = one.profile.gpus.iter().any(|gpu| {
                            gpu.id.vendor == 0x8086 && one.roles[&gpu.key] != OFF
                        });
                        if !igpu_runs && !form.is_portable() {
                            assert!(decision.hints.expects_no_igpu, "{rule}");
                        }
                        if !form.is_portable() {
                            assert!(!model.is_laptop() || rule.starts_with("M8 "), "{rule}");
                        } else {
                            assert!(model.is_laptop(), "{rule}");
                        }
                    }
                }
            }
        }
    }
    assert!(chosen > 10_000, "only {chosen}");
}

fn real_tables() -> &'static HardwareData {
    HardwareData::bundled().unwrap_or_else(|error| panic!("{error}"))
}

/// The made-up table above and the real one must agree about every model in use.
#[test]
fn the_real_table_has_the_same_models() {
    let real = &real_tables().mac_models;
    for (name, model) in &data().mac_models {
        let found = &real[name];
        assert_eq!((found.min_macos, found.max_release), (model.min_macos, model.max_release), "{name}");
        assert_eq!((&found.secure_boot_model, found.has_touch_id), (&model.secure_boot_model, model.has_touch_id), "{name}");
        assert!(found.evidence == Evidence::Verified && !found.board_ids.is_empty(), "{name}");
    }
    let pc = desktop(C::CoffeeLakeS, "9700K", 8, &[(UHD630, HELPER), (RX580, SCREEN)]);
    let decision = choose_model(&pc.profile, &pc.plan(Sonoma), real_tables(), None).unwrap();
    assert_eq!((short(&decision).as_str(), decision.evidence), ("P7 iMac19,1", Evidence::Verified));
    assert_eq!(decision.hints.board_ids, ["Mac-AA95B1DDAB278B95"]);
}

const GTX1660: Card = (0x10de, GpuKind::Discrete, GpuFamily::Turing);
const XE: Card = intel(GpuFamily::IntelXeLp);

/// PCs that reports called possible although they have no Mac model.
#[test]
fn known_gaps_have_their_own_errors() {
    let key = |pc: &Pc, release| {
        let answer = choose_model(&pc.profile, &pc.plan(release), real_tables(), None);
        answer.unwrap_err().no_model().unwrap().as_str().trim_start_matches("smbios.noModel.").to_owned()
    };
    let alone = |family| [(intel(family), SCREEN)];
    let ice = laptop(C::IceLakeU, "1035G1", 4, &alone(GpuFamily::IceLake));
    assert_eq!(key(&ice, Mojave), "macosTooOld");
    let screen_on_board = desktop(C::Haswell, "4790K", 4, &[(intel(GpuFamily::Haswell), SCREEN), (RX580, SECOND)]);
    assert_eq!(key(&screen_on_board, Sonoma), "screenOnIntelGraphics");
}

/// Their driver is WhateverXe. The models are those that people run it with.
#[test]
fn intel_xe_graphics() {
    let arc = (0x8086, GpuKind::Discrete, GpuFamily::IntelArc);
    for (release, model) in [(BigSur, "X1 iMacPro1,1"), (Sequoia, "X1 iMacPro1,1"), (Tahoe, "X1 MacPro7,1")] {
        desktop(C::RaptorLakeS, "13600K", 14, &[(XE, SCREEN)]).gives(release, model);
        desktop(C::AlderLakeS, "12400", 6, &[(XE, SCREEN), (arc, OFF)]).gives(release, model);
        pc(FormFactor::MiniPc, C::AlderLakeN, "100", 4, &[(XE, SCREEN)]).gives(release, model);
        pc(FormFactor::AllInOne, C::TigerLakeUp3, "1135G7", 4, &[(XE, SCREEN)]).gives(release, model);
        laptop(C::TigerLakeUp3, "1165G7", 4, &[(XE, SCREEN)]).gives(release, "X2 MacBookPro16,2");
        let decision = laptop(C::AlderLakeH, "12700H", 14, &[(XE, SCREEN), (GTX1660, OFF)]).gives(release, "X2 MacBookPro16,2");
        assert!(decision.evidence <= Evidence::ReferenceOnly);
    }
}

/// Every kind of PC, with the real tables: a model, or a reason from the list in NOTES.md.
/// All facts are there, so there is no other excuse.
#[test]
fn every_pc_gets_a_model_or_a_listed_reason() {
    let notes = include_str!("../NOTES.md");
    let listed: BTreeSet<&str> =
        notes.split('`').filter(|text| text.starts_with("smbios.noModel.") && *text != "smbios.noModel.").collect();
    let data = real_tables();

    let nvidia_chipset = (0x10de, GpuKind::Integrated, GpuFamily::NvidiaPreTesla);
    let mut sets = vec![vec![(nvidia_chipset, SCREEN)], vec![(VEGA_APU, SCREEN)]];
    for igpu in [UHD630, XE] {
        sets.push(vec![(igpu, SCREEN)]);
        for (igpu_role, card_role) in [(HELPER, SCREEN), (OFF, SCREEN), (SCREEN, SECOND), (SCREEN, OFF)] {
            sets.push(vec![(igpu, igpu_role), (RX580, card_role)]);
        }
    }
    sets.push(vec![(VEGA_APU, OFF), (radeon(GpuFamily::Navi14), SCREEN)]);
    sets.push(vec![(radeon(GpuFamily::Gcn1), SCREEN)]);

    let (mut models, mut reasons) = (0, BTreeSet::new());
    let known = |codename: &C| codename.is_known() && codename.generation() != hackbook_types::CpuGeneration::Unknown;
    for codename in C::ALL.iter().copied().filter(known) {
        for form in FormFactor::ALL.iter().copied().filter(|form| *form != FormFactor::Unknown) {
            for (sku, cores) in [("4600U", 2), ("9750H", 6), ("9900K", 10), ("", 4)] {
                for gpus in &sets {
                    let pc = pc(form, codename, sku, cores, gpus);
                    for release in MacRelease::ALL {
                        let what = || format!("{codename:?} {form:?} {sku} {gpus:?} {release}");
                        let error = match choose_model(&pc.profile, &pc.plan(release), data, None) {
                            Ok(_) => {
                                models += 1;
                                continue;
                            }
                            Err(error) => error,
                        };
                        let reason = error.no_model().unwrap_or_else(|| panic!("{error}: {}", what()));
                        assert!(listed.contains(reason.as_str()), "{reason} is not in NOTES.md: {}", what());
                        // The last row of the list must not hide a real kind of PC.
                        if error == SmbiosError::NoRule {
                            let no_graphics = codename.is_hedt() || codename.vendor() == CpuVendor::Amd;
                            let intel_runs = pc.profile.gpus.iter().any(|gpu| gpu.id.vendor == 0x8086 && pc.roles[&gpu.key] != OFF);
                            assert!(no_graphics && intel_runs, "{}", what());
                        }
                        reasons.insert(reason.as_str().to_owned());
                    }
                }
            }
        }
    }
    assert!(models > 50_000, "only {models}");
    // Nothing is in the list without a PC that needs it. Every ladder reaches the newest macOS now, so this one waits
    // for the next.
    assert!(reasons.insert("smbios.noModel.macosTooNew".to_owned()));
    assert_eq!(reasons.iter().map(String::as_str).collect::<BTreeSet<_>>(), listed);
}

/// Every error, once.
fn all_errors() -> Vec<SmbiosError> {
    use SmbiosError as E;
    let rule = RuleId::from_static("03.P3");
    let version: MacVersion = "12.7".parse().unwrap();
    let mut errors = vec![
        E::NoUsableGpu,
        E::NoNativeModel { rule: rule.clone(), release: Sonoma },
        E::ReleaseTooOld { rule: rule.clone(), release: Mojave },
        E::PictureFromIntelGraphics { rule, release: Sonoma },
        E::PinnedVersionTooOld { model: id("iMac19,1"), needs: version },
        E::PinnedVersionMismatch { pinned: version, release: Sonoma },
        E::GenerationUnsupported,
        E::BuiltInGraphicsTooNew,
        E::GraphicsCannotChange,
        E::AtomUnsupported,
        E::ChipsetGraphics,
        E::NoRule,
        E::PlanMismatch,
        E::ModelNotAllowed { model: id("iMac19,1") },
        E::ModelDataMissing { model: "iMac19,1".into() },
        E::ReleaseDataMissing { release: Sonoma },
    ];
    let facts = [
        classify::SHAPE,
        "kind of a graphics device",
        "family of the graphics card",
        "generation of the processor",
        "number of processor cores",
        "a fact without its own text",
    ];
    errors.extend(facts.map(|fact| E::MissingFact { fact }));
    errors
}

#[test]
fn every_message_has_a_text() {
    let full = |message: &Message| {
        let filled = texts::fill(message).unwrap_or_else(|| panic!("no text for {}", message.key));
        let all = format!("{} {} {}", filled.title, filled.body, filled.next);
        assert!(!all.contains(['?', '{', '}']) || message.key.as_str().starts_with("smbios.missing."), "{all}");
    };
    let mut keys = BTreeSet::new();
    for error in all_errors() {
        let message = error.message();
        full(&message);
        assert!(!texts::text(&message.key).unwrap().next.is_empty(), "{} has no next step", message.key);
        if let Some(key) = error.no_model() {
            assert_eq!(message.key, key);
            // The report carries only the release.
            assert!(message.args.keys().all(|name| name == "release"), "{key}");
        }
        keys.insert(message.key.to_string());
    }
    // What the decisions say, in this file's source.
    let source = include_str!("lib.rs");
    let said = source.split('"').filter(|part| part.starts_with("smbios.") && !part.contains(' '));
    for key in said {
        let text = texts::TEXTS.iter().find(|text| text.key == key).unwrap_or_else(|| panic!("no text for {key}"));
        for part in [text.title, text.body, text.next] {
            let notes = ["smbios.uncertain", "smbios.placeholderBoardCode", "smbios.builtInGraphicsOff"];
            assert!(!notes.contains(&key) || !part.replace("{model}", "").contains('{'), "{key}");
        }
        keys.insert(key.to_owned());
    }
    let written: BTreeSet<_> = texts::TEXTS.iter().map(|text| text.key.to_owned()).collect();
    assert_eq!(keys, written, "no text is left over");
    assert_eq!(written.iter().filter(|key| key.starts_with("smbios.noModel.")).count(), 9);
    assert_eq!(texts::fill(&Message::info("other.key")), None);
}

#[test]
fn the_texts_are_plain() {
    let jargon = ["kext", "smbios", "acpi", "pci", "codename", "ladder", "igpu", "gpu", "uuid", "tested"];
    for text in texts::TEXTS {
        assert!(!text.title.is_empty() && text.title.len() <= 70 && !text.body.is_empty(), "{}", text.key);
        let all = format!("{} {} {}", text.title, text.body, text.next);
        assert!(all.is_ascii() && !all.contains("  "), "{}", text.key);
        let lower = all.to_lowercase();
        for word in jargon {
            assert!(!lower.split(|c: char| !c.is_alphanumeric()).any(|part| part == word), "{} says {word}", text.key);
        }
        for part in [text.body, text.next] {
            assert!(part.is_empty() || part.ends_with(['.', '?']), "{}", text.key);
        }
    }
}

/// No tip about a card, and no hope for a later version if the hardware is the reason.
#[test]
fn a_laptop_gets_no_advice_that_can_not_help() {
    let next = |error: &SmbiosError| texts::fill(&error.message()).unwrap().next;
    let end = "This PC can't run macOS. You need another one for it.";
    for error in [SmbiosError::GraphicsCannotChange, SmbiosError::AtomUnsupported, SmbiosError::GenerationUnsupported] {
        assert_eq!(next(&error), end);
    }
    for error in all_errors() {
        let next = next(&error);
        let (tip, only_with_slot) = (next.contains("Radeon"), next.starts_with("If your PC has a slot"));
        assert_eq!(tip, only_with_slot, "{next}");
        assert_eq!(tip, matches!(error, SmbiosError::BuiltInGraphicsTooNew | SmbiosError::ChipsetGraphics), "{next}");
        assert!(!next.contains("In a desktop"), "{next}");
    }
}

/// The report asks with a card that nobody has. That must never become a real choice.
#[test]
fn a_made_up_card_gives_a_reason_and_never_a_model() {
    let ask = |codename, sku, form| {
        let mut pc = pc(form, codename, sku, 4, &[(UHD630, OFF)]);
        pc.display = Gpu::made_up_card().key;
        pc.roles.insert(pc.display.clone(), SCREEN);
        pc.choose(Sequoia).unwrap_err()
    };
    for form in [FormFactor::Desktop, FormFactor::MiniPc] {
        assert_eq!(ask(C::AlderLakeS, "12400", form), SmbiosError::PlanMismatch);
        assert_eq!(ask(C::Penryn, "9550", form), SmbiosError::PlanMismatch);
        assert_eq!(ask(C::AlderLakeS, "12400", form).no_model(), None, "a card would help");
    }
}

/// Only the questions that nobody can answer are a reason in the report.
#[test]
fn a_missing_fact_is_a_reason_only_if_nobody_can_tell() {
    let key = |fact| SmbiosError::MissingFact { fact }.no_model().map(|key| key.to_string());
    assert_eq!(key(classify::PROCESSOR).as_deref(), Some("smbios.missing.processor"));
    assert_eq!((key(classify::SHAPE), key(classify::CORES)), (None, None));
    let next = |fact| texts::fill(&SmbiosError::MissingFact { fact }.message()).unwrap().next;
    assert!(next(classify::CORES).starts_with("Please tell us the number."));
    for fact in [classify::PROCESSOR, classify::CORES] {
        assert!(!next(fact).contains("scan again"), "{fact}");
    }
}

#[test]
fn the_cores_are_asked_only_if_it_matters() {
    let choose = |codename, sku, release| {
        laptop(codename, sku, 0, &[(intel(GpuFamily::SandyBridge), SCREEN)]).choose(release).unwrap_err()
    };
    let question = SmbiosError::MissingFact { fact: classify::CORES };
    assert_eq!(choose(C::SandyBridge, "2670QM", HighSierra), question);
    assert_eq!(choose(C::SandyBridge, "2670QM", Tahoe), question);
    assert_eq!(choose(C::CometLakeU, "10210U", Sequoia), question);
    // If the shape is open too, the same holds for every shape.
    let mut open = laptop(C::SandyBridge, "2670QM", 0, &[(intel(GpuFamily::SandyBridge), SCREEN)]);
    open.profile.form_factor = Fact::default();
    assert_eq!(open.choose(HighSierra).unwrap_err(), SmbiosError::MissingFact { fact: classify::SHAPE });
}

/// A question is only worth it if an answer can help.
#[test]
fn the_shape_is_asked_only_if_it_matters() {
    let unknown = |codename, sku, gpus: &[(Card, GpuRole)]| {
        pc(FormFactor::Unknown, codename, sku, 4, gpus).choose(Sequoia).unwrap_err()
    };
    let question = SmbiosError::MissingFact { fact: classify::SHAPE };
    assert_eq!(unknown(C::TigerLakeUp3, "1165G7", &[(XE, SCREEN)]), question);
    // A mini PC and a laptop have a model, a desktop has none.
    assert_eq!(unknown(C::IceLakeU, "1065G7", &[(intel(GpuFamily::IceLake), SCREEN)]), question);
    assert_eq!(unknown(C::CoffeeLakeS, "8400", &[(UHD630, SCREEN)]), question);
}
