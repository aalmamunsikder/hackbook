//! `hackbook-compat` and this crate together, with the real tables: what a report calls possible
//! has a Mac model. All PCs are made up, and none was ever installed.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_compat::{assess, assess_with_models, resolve, texts as compat_texts, why_not};
use hackbook_data::HardwareData;
use hackbook_smbios::{choose_model, texts, SmbiosError};
use hackbook_types::MacRelease::*;
use hackbook_types::*;

fn data() -> &'static HardwareData {
    HardwareData::bundled().expect("the bundled tables can be read")
}

fn id(text: &str) -> PciId {
    text.parse().expect("an id")
}

const IGPU: u8 = 0;
const CARD: u8 = 1;

fn pci(bus: u8) -> DeviceKey {
    DeviceKey::pci(PciAddress { segment: 0, bus, device: 2, function: 0 })
}

/// Processor, its number, real cores, AVX2, and its own graphics or "".
type Cpu = (CpuCodename, &'static str, u16, bool, &'static str);

fn pc(form: FormFactor, cpu: &Cpu, cards: &[&str]) -> HardwareProfile {
    let (codename, number, cores, avx2, igpu) = *cpu;
    let digits = number.bytes().take_while(u8::is_ascii_digit).count();
    let (number, suffix) = number.split_at(digits);
    let amd = codename.vendor() == CpuVendor::Amd;
    let mut pc = HardwareProfile {
        form_factor: Fact::measured(form, "test"),
        has_internal_panel: match form {
            FormFactor::Unknown => Tri::Unknown,
            _ => matches!(form, FormFactor::Laptop | FormFactor::AllInOne).into(),
        },
        started_through_opencore: Tri::No,
        cpu: CpuInfo {
            vendor: Fact::measured(codename.vendor(), "test"),
            brand_raw: format!("Example {number}{suffix}"),
            display_name: format!("Example {number}{suffix}"),
            codename: Fact::measured(codename, "test"),
            segment: Fact::inferred(codename.segment(), "test"),
            features: CpuFeatures { x86_64: Tri::Yes, sse4_2: Tri::Yes, avx2: avx2.into(), ..Default::default() },
            sku: Some(CpuSku {
                line: if amd { SkuLine::Ryzen } else { SkuLine::Core },
                number: number.into(),
                prefix: None,
                suffix: (!suffix.is_empty()).then(|| suffix.into()),
                version: None,
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    pc.cpu.topology.physical_cores = Fact::measured(cores, "test");
    let own = (!igpu.is_empty()).then_some((IGPU, igpu));
    for (bus, text) in own.into_iter().chain((CARD..).zip(cards.iter().copied())) {
        let facts = data().gpus.lookup(id(text)).expect("the graphics are in the table");
        pc.gpus.push(Gpu {
            name: format!("Example graphics {text}"),
            kind: Fact::measured(if bus == IGPU { GpuKind::Integrated } else { GpuKind::Discrete }, "test"),
            family: Fact::measured(facts.family, "test"),
            ..Gpu::new(pci(bus), id(text))
        });
    }
    drive(pc, 40, "15B7-5006", Tri::No)
}

fn drive(mut pc: HardwareProfile, bus: u8, nvme: &str, external: Tri) -> HardwareProfile {
    let controller = pci(bus);
    let known = StorageController::new(controller.clone(), StorageMode::Nvme);
    pc.storage.push(StorageController { id: Some(id(nvme)), ..known });
    pc.drives.push(Drive {
        controller: Some(controller.clone()),
        bytes: Some(500_107_862_016),
        pci: Some(id(nvme)),
        external,
        ..Drive::new(DeviceKey::child(&controller, ChildKind::Drive, 0), "Example SSD 500GB")
    });
    pc
}

/// As the README says, and as the app does it.
fn report(pc: &HardwareProfile) -> CompatReport {
    let no_model = |plan: &ResolvedPlan| choose_model(pc, plan, data(), None).err().and_then(|error| error.no_model());
    assess_with_models(pc, data(), &no_model).expect("a report")
}

/// The plan for the first drive that has one.
fn plan(pc: &HardwareProfile, report: &CompatReport, release: MacRelease, display: Option<DeviceKey>) -> Option<ResolvedPlan> {
    let consents = [
        Consent::ExperimentalRelease,
        Consent::RootPatching,
        Consent::NoSecurityUpdates,
        Consent::ExternalDrive,
        Consent::RiskyDrive,
        Consent::DriveModeChange,
    ];
    pc.drives.iter().find_map(|drive| {
        let install_drive = Some(drive.key.clone());
        let choices = Choices { release, pinned: None, install_drive, display: display.clone(), consents: consents.into() };
        resolve(pc, report, &choices, data()).ok()
    })
}

/// One letter for each release, from High Sierra to Tahoe: Works, extra Steps, eXperimental, - not possible.
fn states(report: &CompatReport) -> String {
    let letter = |release: MacRelease| match report.release(release).expect("all nine").status {
        ReleaseStatus::Works => 'W',
        ReleaseStatus::ExtraSteps => 'S',
        ReleaseStatus::Experimental => 'X',
        ReleaseStatus::NotPossible => '-',
    };
    MacRelease::ALL.map(letter).into_iter().collect()
}

/// `C` if the card shows the picture, `i` for the built-in graphics, and the model.
fn shown(pc: &HardwareProfile, report: &CompatReport, release: MacRelease) -> String {
    let plan = plan(pc, report, release, None).expect("a plan");
    let model = choose_model(pc, &plan, data(), None).expect("a Mac model").model;
    format!("{} {model}", if plan.gpu.display == pci(IGPU) { 'i' } else { 'C' })
}

/// The reviewer's first finding: these PCs lost releases because the built-in graphics, which
/// have Metal but no Mac model, showed the picture instead of the card.
#[test]
fn old_cards_beside_intel_graphics_keep_every_release_with_a_model() {
    use CpuCodename as C;
    let i5_12400: Cpu = (C::AlderLakeS, "12400", 6, true, "8086-4692");
    let i5_13600k: Cpu = (C::RaptorLakeS, "13600K", 14, true, "8086-A780");
    for (cpu, card) in [(i5_12400, "10DE-1C03"), (i5_13600k, "10DE-1C82"), (i5_12400, "10DE-13C2")] {
        let pc = pc(FormFactor::Desktop, &cpu, &[card]);
        let report = report(&pc);
        assert_eq!(states(&report), "S--SSSSSX", "{card}");
        assert_eq!(report.outcome, Outcome::Ready);
        for release in [HighSierra, BigSur, Monterey, Ventura, Sonoma, Sequoia] {
            assert_eq!(shown(&pc, &report, release), "C iMacPro1,1", "{card} {release}");
        }
        assert_eq!(shown(&pc, &report, Tahoe), "C MacPro7,1", "{card}");
        // High Sierra is the only one with a full driver for these cards.
        assert_eq!(report.suggested, Some(best_by_hand(&report)));
    }

    let i7_4790k: Cpu = (C::Haswell, "4790K", 4, true, "8086-0412");
    let pc = pc(FormFactor::Desktop, &i7_4790k, &["10DE-13C2"]);
    let report = report(&pc);
    assert_eq!(states(&report), "WWWWWSSSX");
    // The built-in graphics have Metal, so they win as long as a Mac fits them.
    for (release, expected) in [(BigSur, "i iMac14,4"), (Monterey, "i iMac16,2"), (Ventura, "i iMac18,1")] {
        assert_eq!(shown(&pc, &report, release), expected);
    }
    for (release, expected) in [(Sonoma, "C iMacPro1,1"), (Sequoia, "C iMacPro1,1"), (Tahoe, "C MacPro7,1")] {
        assert_eq!(shown(&pc, &report, release), expected);
        let problems = &report.release(release).unwrap().problems;
        assert!(problems.iter().any(|problem| problem.key.as_str() == "compat.release.slowGraphics"));
    }
    assert_eq!(report.suggested, Some(Monterey));
}

fn best_by_hand(report: &CompatReport) -> MacRelease {
    report.releases.iter().max_by_key(|verdict| verdict.score).unwrap().release
}

#[test]
fn without_a_card_the_reason_is_in_the_report() {
    use CpuCodename as C;
    let pc = pc(FormFactor::Laptop, &(C::TigerLakeUp3, "1165G7", 4, true, "8086-9A49"), &[]);
    let before = assess(&pc, data()).unwrap();
    assert_ne!(before.outcome, Outcome::NotPossible, "the rules alone would say yes");
    let report = report(&pc);
    assert_eq!((states(&report).as_str(), report.outcome, report.suggested), ("---------", Outcome::NotPossible, None));
    let problem = &report.release(Sequoia).unwrap().problems[0];
    assert_eq!(problem.args["reason"], "smbios.noModel.graphicsCannotChange");
    assert_eq!(why_not(&report), Some(problem));
    let reason = Message::new(Severity::Blocker, problem.args["reason"].parse().unwrap());
    assert!(texts::fill(&reason).unwrap().title.starts_with("No Mac has graphics"));
}

/// Laptops and all-in-one PCs whose graphics no Mac has: a clear end, without a card or a wait.
#[test]
fn without_room_for_a_card_the_answer_is_final() {
    use CpuCodename as C;
    let laptop = |cpu: Cpu, cards: &[&str]| pc(FormFactor::Laptop, &cpu, cards);
    for pc in [
        laptop((C::TigerLakeUp3, "1135G7", 4, true, "8086-9A49"), &[]),
        laptop((C::TigerLakeH, "11800H", 8, true, "8086-9A60"), &["10DE-2520"]),
        laptop((C::AlderLakeH, "12700H", 14, true, "8086-46A6"), &[]),
        pc(FormFactor::AllInOne, &(C::TigerLakeUp3, "1135G7", 4, true, "8086-9A49"), &[]),
    ] {
        let report = report(&pc);
        assert_eq!(report.outcome, Outcome::NotPossible, "{}", pc.cpu.brand_raw);
        let message = why_not(&report).unwrap();
        let reason = Message::new(Severity::Blocker, message.args["reason"].parse().unwrap());
        let reason = texts::fill(&reason).unwrap();
        assert_eq!(reason.next, "This PC can't run macOS. You need another one for it.");
        let general = compat_texts::fill(message).unwrap();
        for all in [format!("{reason:?}"), format!("{general:?}")] {
            assert!(!all.contains("newer version of this app") && !all.contains(" card") && !all.contains(" yet"), "{all}");
        }
    }
    let desktop = report(&pc(FormFactor::Desktop, &(C::AlderLakeS, "12400", 6, true, "8086-4692"), &[]));
    assert_eq!(why_not(&desktop).unwrap().args["reason"], "smbios.noModel.newGraphics");
}

#[test]
fn nobody_buys_a_card_if_their_own_works_in_a_newer_macos() {
    use CpuCodename as C;
    let reason = |pc: &HardwareProfile, release| {
        let report = report(pc);
        assert_eq!(report.outcome, Outcome::Ready);
        report.release(release).unwrap().problems[0].args["reason"].clone()
    };
    let i5_14600k: Cpu = (C::RaptorLakeS, "14600K", 14, true, "8086-A780");
    for card in ["1002-73EF", "1002-73DF"] {
        let pc = pc(FormFactor::Desktop, &i5_14600k, &[card]);
        assert_eq!(reason(&pc, BigSur), "compat.release.cardNeedsNewer", "{card}");
        // The plan accepts the report as it is.
        assert!(plan(&pc, &report(&pc), Sequoia, None).is_some());
    }
    let text = compat_texts::text(&"compat.release.cardNeedsNewer".parse().unwrap()).unwrap();
    assert_eq!(text.next, "Choose a newer macOS. Your graphics card should work there.");
}

/// A setting that hides the drives, a drive that is too small, or none in the scan: if no Mac
/// fits, that is the answer, and nobody changes or buys something first.
#[test]
fn the_answer_about_the_mac_does_not_wait_for_a_drive() {
    let changes: [fn(&mut HardwareProfile); 3] = [
        |pc| {
            pc.storage[0] = StorageController::new(pc.storage[0].key.clone(), StorageMode::Vmd);
            (pc.drives[0].pci, pc.drives[0].bytes) = (None, None);
        },
        |pc| pc.drives[0].bytes = Some(32_000_000_000),
        |pc| {
            pc.drives.clear();
            pc.storage.clear();
        },
    ];
    let (mut never, mut open) = (0, 0);
    for cpu in CPUS.iter().filter(|cpu| !cpu.4.is_empty()) {
        for form in [FormFactor::Desktop, FormFactor::Laptop, FormFactor::Unknown] {
            let healthy = pc(form, cpu, &[]);
            let expected = report(&healthy);
            for change in changes {
                let mut pc = healthy.clone();
                change(&mut pc);
                let report = report(&pc);
                let same = why_not(&report) == why_not(&expected);
                assert_eq!(same, expected.outcome == Outcome::NotPossible, "{} {form:?}", pc.cpu.brand_raw);
                if same {
                    assert_eq!(report.outcome, Outcome::NotPossible);
                    never += 1;
                } else {
                    assert!(resolve_later(&report), "{} {form:?}", pc.cpu.brand_raw);
                    open += 1;
                }
            }
        }
    }
    assert!(never > 20 && open > 50, "{never} {open}");
}

/// The message is about a drive, which the user can do something about.
fn resolve_later(report: &CompatReport) -> bool {
    why_not(report).is_some_and(|message| message == &report.blockers[0].message)
}

#[rustfmt::skip]
const CPUS: &[Cpu] = &[
    (CpuCodename::Lynnfield, "860", 4, false, ""),
    (CpuCodename::Arrandale, "540M", 2, false, "8086-0046"),
    (CpuCodename::SandyBridge, "2500K", 4, false, "8086-0112"),
    (CpuCodename::SandyBridge, "2520M", 2, false, "8086-0126"),
    (CpuCodename::SandyBridgeE, "3930K", 6, false, ""),
    (CpuCodename::IvyBridge, "3770", 4, false, "8086-0162"),
    (CpuCodename::IvyBridge, "3520M", 2, false, "8086-0166"),
    (CpuCodename::Haswell, "4790K", 4, true, "8086-0412"),
    (CpuCodename::HaswellUlt, "4200U", 2, true, "8086-0A16"),
    (CpuCodename::BroadwellU, "5200U", 2, true, "8086-1616"),
    (CpuCodename::BroadwellE, "6950X", 10, true, ""),
    (CpuCodename::Skylake, "6700K", 4, true, "8086-1912"),
    (CpuCodename::Skylake, "6700HQ", 4, true, "8086-191B"),
    (CpuCodename::KabyLakeR, "8250U", 4, true, "8086-5917"),
    (CpuCodename::CoffeeLakeS, "8400", 6, true, "8086-3E92"),
    (CpuCodename::CoffeeLakeS, "9400F", 6, true, ""),
    (CpuCodename::CoffeeLakeH, "9750H", 6, true, "8086-3E9B"),
    (CpuCodename::CometLakeS, "10400", 6, true, "8086-9BC8"),
    (CpuCodename::CometLakeS, "10900K", 10, true, "8086-9BC5"),
    (CpuCodename::CometLakeU, "10210U", 4, true, "8086-9B41"),
    (CpuCodename::IceLakeU, "1035G1", 4, true, "8086-8A56"),
    (CpuCodename::IceLakeU, "1065G7", 4, true, "8086-8A52"),
    (CpuCodename::TigerLakeUp3, "1165G7", 4, true, "8086-9A49"),
    (CpuCodename::AlderLakeS, "12400", 6, true, "8086-4692"),
    (CpuCodename::AlderLakeS, "12400F", 6, true, ""),
    (CpuCodename::RaptorLakeS, "13600K", 14, true, "8086-A780"),
    (CpuCodename::Matisse, "3600", 6, true, ""),
    (CpuCodename::Vermeer, "5600X", 6, true, ""),
    (CpuCodename::Cezanne, "5600G", 6, true, "1002-1638"),
];

#[rustfmt::skip]
const CARDS: &[&[&str]] = &[
    &[],
    &["10DE-1C03"], // GTX 1060
    &["10DE-13C2"], // GTX 970
    &["10DE-1004"], // GTX 780
    &["10DE-1201"], // GTX 560
    &["10DE-2184"], // GTX 1660
    &["1002-6798"], // HD 7970
    &["1002-67DF"], // RX 580
    &["1002-7340"], // RX 5500
    &["1002-73FF"], // RX 6600
    &["1002-73DF"], // RX 6700 XT
    &["1002-743F"], // RX 6500 XT
    &["10DE-1C03", "1002-67DF"],
];

/// Both crates know the same made-up card, and the advice to buy one holds to the end.
#[test]
fn who_buys_the_advised_card_has_a_mac_then() {
    #[rustfmt::skip]
    let more: &[Cpu] = &[
        (CpuCodename::Clarkdale, "650", 2, false, "8086-0042"),
        (CpuCodename::Rembrandt, "6800H", 8, true, "1002-1681"),
        (CpuCodename::GeminiLake, "4125", 4, false, "8086-3185"),
        (CpuCodename::Unknown, "3258", 2, false, "8086-0402"),
        (CpuCodename::Unknown, "7400", 2, true, ""),
    ];
    let next = |message: &Message| {
        let key = message.args.get("reason").map_or(message.key.clone(), |reason| reason.parse().unwrap());
        let message = Message { key, ..message.clone() };
        compat_texts::fill(&message).map(|t| t.next).or(texts::fill(&message).map(|t| t.next)).expect("a text")
    };
    let (mut advised, mut refused) = (BTreeSet::new(), BTreeSet::new());
    for cpu in CPUS.iter().chain(more) {
        for cards in [&[][..], &["1002-743F"], &["10DE-2520"]] {
            for form in [FormFactor::Desktop, FormFactor::MiniPc, FormFactor::AllInOne, FormFactor::Laptop, FormFactor::Unknown] {
                for avx2 in [cpu.3.into(), Tri::Unknown] {
                    let mut own = pc(form, cpu, cards);
                    own.cpu.vendor = Fact::measured(if cpu.0.vendor() == CpuVendor::Amd { CpuVendor::Amd } else { CpuVendor::Intel }, "test");
                    own.cpu.features.avx2 = avx2;
                    let before = report(&own);
                    let mut bought = own.clone();
                    bought.gpus.push(Gpu {
                        kind: Fact::measured(GpuKind::Discrete, "test"),
                        family: Fact::measured(GpuFamily::Navi23, "test"),
                        ..Gpu::new(pci(9), id("1002-73FF"))
                    });
                    let helps = report(&bought).blockers.is_empty() && states(&report(&bought)) != "---------";
                    let what = format!("{} {cards:?} {form:?} {avx2:?}", own.cpu.brand_raw);
                    let tip = why_not(&before).is_some_and(|message| next(message).contains("Radeon"));
                    assert!(!tip || helps, "bought for nothing: {what}");
                    for blocker in &before.blockers {
                        assert!(helps || !next(&blocker.message).contains("Radeon"), "{what}");
                    }
                    if tip {
                        advised.insert(cpu.1);
                    } else if !before.blockers.is_empty() && !helps {
                        refused.insert(cpu.1);
                    }
                }
            }
        }
    }
    assert!(advised.len() > 10 && ["650", "860", "3258", "7400"].iter().all(|number| refused.contains(number)), "{advised:?} {refused:?}");

    let first_core = report(&pc(FormFactor::Desktop, &more[0], &[]));
    assert_eq!(why_not(&first_core).unwrap().args["reason"], "smbios.noModel.firstGeneration");
    let mini = report(&pc(FormFactor::MiniPc, &more[1], &[]));
    assert_eq!(why_not(&mini).unwrap().key.as_str(), "compat.noSupportedGpu");
}

/// Without the code name, no Mac can be chosen. The person can't tell us more about it, but can
/// tell the shape and the number of cores.
#[test]
fn only_questions_with_an_answer_keep_a_release_possible() {
    let unknown: Cpu = (CpuCodename::Unknown, "3258", 2, false, "");
    let mut own = pc(FormFactor::Desktop, &unknown, &["10DE-1380"]);
    own.cpu.vendor = Fact::measured(CpuVendor::Intel, "test");
    assert_ne!(states(&assess(&own, data()).unwrap()), "---------", "the rules alone would say yes");
    let open = report(&own);
    assert_eq!((states(&open).as_str(), open.outcome), ("---------", Outcome::NeedsUserFix));
    assert_eq!(why_not(&open).unwrap().key.as_str(), "compat.cpuNotInList");

    let comet: Cpu = (CpuCodename::CometLakeU, "10210U", 4, true, "8086-9B41");
    let mut own = pc(FormFactor::Laptop, &comet, &[]);
    let known = report(&own);
    own.cpu.topology.physical_cores = Fact::default();
    let asks = report(&own);
    assert_eq!((states(&asks), asks.outcome), (states(&known), Outcome::Ready));

    // Whatever the number is, this laptop has no Mac after High Sierra.
    let sandy: Cpu = (CpuCodename::SandyBridge, "2670QM", 4, false, "8086-0116");
    let mut own = pc(FormFactor::Laptop, &sandy, &[]);
    own.cpu.topology.physical_cores = Fact::default();
    assert_eq!(states(&report(&own)), "W--------");
}

/// Every combination, in several cases and with different drives. "Yes" must hold to the end.
#[test]
fn what_a_report_calls_possible_really_has_a_mac() {
    let forms = [FormFactor::Desktop, FormFactor::MiniPc, FormFactor::AllInOne, FormFactor::Laptop, FormFactor::Unknown];
    let (mut pcs, mut models, mut questions) = (0, 0, 0);
    let (mut saved, mut lowered) = (0, BTreeMap::new());
    for cpu in CPUS {
        for cards in CARDS {
            if cpu.4.is_empty() && cards.is_empty() {
                continue;
            }
            for form in forms {
                pcs += 1;
                let mut pc = pc(form, cpu, cards);
                match pcs % 4 {
                    // A second drive, a drive outside the case only, or one that may be outside.
                    1 => pc = drive(pc, 41, "144D-A808", Tri::No),
                    2 => pc.drives[0].external = Tri::Yes,
                    3 => pc.drives[0].external = Tri::Unknown,
                    _ => {}
                }
                let plain = assess(&pc, data()).unwrap();
                let report = report(&pc);
                if let Some(reason) = why_not(&report).and_then(|message| message.args.get("reason")) {
                    // "Choose another macOS" is no answer if there is none.
                    let about_release = ["macosTooNew", "macosTooOld", "screenOnIntelGraphics", "cardNeedsNewer"];
                    assert!(!about_release.iter().any(|end| reason.ends_with(end)), "{} {cards:?} {form:?}: {reason}", pc.cpu.brand_raw);
                }
                for verdict in &report.releases {
                    let release = verdict.release;
                    let what = || format!("{} {cards:?} {form:?} {release}", pc.cpu.brand_raw);
                    if verdict.status == ReleaseStatus::NotPossible {
                        let Some(reason) = verdict.problems.iter().find_map(|problem| problem.args.get("reason")) else {
                            assert_eq!(Some(verdict), plain.release(release), "{}", what());
                            continue;
                        };
                        let key = reason.parse().unwrap();
                        assert!(texts::text(&key).is_some() || compat_texts::text(&key).is_some(), "{reason}");
                        *lowered.entry(reason.clone()).or_insert(0) += 1;
                        // No display that the user could pick by hand has a model either.
                        for gpu in &pc.gpus {
                            let by_hand = plan(&pc, &plain, release, Some(gpu.key.clone()));
                            let model = by_hand.map(|plan| choose_model(&pc, &plan, data(), None));
                            assert!(!matches!(model, Some(Ok(_))), "{} would work with {}", what(), gpu.name);
                        }
                        continue;
                    }
                    if !report.blockers.is_empty() {
                        continue;
                    }
                    let plan = plan(&pc, &report, release, None).unwrap_or_else(|| panic!("no plan: {}", what()));
                    assert_eq!(Some(&plan.gpu), verdict.gpu_plan.as_ref(), "{}", what());
                    saved += usize::from(verdict.gpu_plan != plain.release(release).unwrap().gpu_plan);
                    match choose_model(&pc, &plan, data(), None) {
                        Ok(_) => models += 1,
                        // The only thing that is missing here is the shape, and the user knows it.
                        Err(SmbiosError::MissingFact { .. }) => {
                            assert_eq!(form, FormFactor::Unknown, "{}", what());
                            let answers = [FormFactor::Desktop, FormFactor::MiniPc, FormFactor::Laptop].map(|form| {
                                let form_factor = Fact::measured(form, "test");
                                let pc = HardwareProfile { form_factor, ..pc.clone() };
                                choose_model(&pc, &plan, data(), None).is_ok()
                            });
                            assert!(answers.contains(&true), "no answer helps: {}", what());
                            questions += 1;
                        }
                        Err(error) => panic!("{error}: {}", what()),
                    }
                }
            }
        }
    }
    println!("{pcs} PCs, {models} models, {questions} questions, {saved} saved, {lowered:?}");
    assert!(pcs > 1000 && models > 4000 && questions > 500 && saved > 100, "{pcs} {models} {questions} {saved}");
    assert!(lowered.len() >= 5, "{lowered:?}");
}

/// A key belongs to one crate, so the app can ask both for a text.
#[test]
fn both_lists_of_texts_go_together() {
    let compat: BTreeSet<_> = compat_texts::TEXTS.iter().map(|text| text.key).collect();
    assert!(texts::TEXTS.iter().all(|text| !compat.contains(text.key)));
}
