//! Properties that hold for every PC (spec 02, section 7.3). The PCs come from a small
//! generator with a fixed start, so each run sees the same ones.

use hackbook_compat::{assess, assess_with_models, resolve, texts, why_not};
use hackbook_types::*;

use crate::pcs::*;

/// SplitMix64.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }

    fn one_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }

    fn pick<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.below(list.len())]
    }

    fn shuffle<T>(&mut self, list: &mut [T]) {
        for at in (1..list.len()).rev() {
            list.swap(at, self.below(at + 1));
        }
    }

    /// Mostly the good value, sometimes the other two.
    fn tri(&mut self, usual: Tri) -> Tri {
        if self.one_in(5) { self.pick(&[Tri::Yes, Tri::No, Tri::Unknown]) } else { usual }
    }
}

const NAMES: [&str; 8] = [
    "",
    "Example part",
    "Example {gpu} {unclosed",
    "PM981 MZVLB512",
    "Samsung SSD 970 EVO Plus 1TB",
    "Größe \u{202e}\u{0} 😀",
    "Intel Pentium Celeron Atom",
    "NVIDIA GK106",
];

fn random_pc(dice: &mut Dice) -> HardwareProfile {
    let data = data();
    let gpu_ids: Vec<PciId> = data.gpus.exact.keys().copied().collect();
    let nets: Vec<HwId> = data.network.iter().flat_map(|row| row.devices.iter().copied()).collect();
    let nvme: Vec<PciId> = data.unsupported_nvme.keys().copied().collect();
    let codename = dice.pick(CpuCodename::ALL);
    let mut pc = Pc::new(dice.pick(FormFactor::ALL), codename, dice.pick(&NAMES)).no_network().no_drives().0;
    pc.has_internal_panel = dice.tri(pc.has_internal_panel);
    pc.has_battery = dice.tri(Tri::Unknown);
    pc.started_through_opencore = dice.tri(Tri::No);
    pc.cpu.features.x86_64 = dice.tri(Tri::Yes);
    pc.cpu.features.sse4_2 = dice.tri(Tri::Yes);
    pc.cpu.features.avx2 = dice.tri(Tri::Yes);

    let kinds = [GpuKind::Integrated, GpuKind::Discrete, GpuKind::Unknown];
    for bus in 0..dice.below(4) as u8 {
        let id = if dice.one_in(8) {
            PciId::new(dice.pick(&[0x8086, 0x1002, 0x10de, 7]), dice.next() as u16)
        } else {
            dice.pick(&gpu_ids)
        };
        let known = data.gpus.lookup(id).map(|facts| facts.kind).unwrap_or(dice.pick(&kinds));
        let family = if dice.one_in(4) { Fact::imported(dice.pick(GpuFamily::ALL), "test") } else { Fact::default() };
        let name = dice.pick(&NAMES).into();
        pc.gpus.push(Gpu { name, family, kind: Fact::inferred(known, "test"), ..Gpu::new(pci(20 + bus, 0), id) });
        if dice.one_in(2) {
            pc.monitors.push(Monitor {
                gpu: (!dice.one_in(4)).then(|| pci(20 + dice.below(4) as u8, 0)),
                connector: Fact::measured(dice.pick(Connector::ALL), "test"),
                internal_panel: dice.pick(&[Tri::Yes, Tri::No, Tri::Unknown]),
                ..Default::default()
            });
        }
    }
    for bus in 0..dice.below(4) as u8 {
        let controller = pci(40 + bus, 0);
        let mode = if dice.one_in(2) { StorageMode::Nvme } else { dice.pick(StorageMode::ALL) };
        let id = match dice.below(3) {
            0 => Some(PciId::new(0x15b7, 0x5006)),
            1 if dice.one_in(3) => Some(dice.pick(&nvme)),
            _ => None,
        };
        pc.storage.push(StorageController { id, ..StorageController::new(controller.clone(), mode) });
        if !dice.one_in(6) {
            pc.drives.push(Drive {
                controller: (!dice.one_in(6)).then_some(controller),
                bytes: dice.pick(&[None, Some(0), Some(32_000_000_000), Some(500_000_000_000), Some(u64::MAX)]),
                pci: id.filter(|_| dice.one_in(2)),
                subsystem: dice.one_in(3).then(|| SubsystemId::new(0x144d, 0xa811)),
                external: dice.tri(Tri::No),
                behind_vmd_or_raid: dice.pick(&[Tri::Unknown, Tri::Unknown, Tri::No, Tri::Yes]),
                ..Drive::new(drive_key(40 + bus), dice.pick(&NAMES))
            });
        }
    }
    for bus in 0..dice.below(3) as u8 {
        let id = if dice.one_in(5) { HwId::Pci(PciId::new(1, dice.next() as u16)) } else { dice.pick(&nets) };
        let device = NetworkDevice::new(pci(60 + bus, 0), dice.pick(NetKind::ALL), id);
        pc.network.push(NetworkDevice { link: dice.tri(Tri::Unknown), name: dice.pick(&NAMES).into(), ..device });
    }
    if dice.one_in(3) {
        pc = Pc(pc).bluetooth(0x8087, 0x0a2b).0;
    }
    if dice.one_in(6) {
        pc.pci.push(PciFunction::new(pci(0, 14), PciId::new(0x8086, 0x467f)));
    }
    if dice.one_in(6) {
        pc.audio.clear();
    }
    pc
}

const ROUNDS: usize = 3000;

fn each_pc(mut check: impl FnMut(&mut Dice, HardwareProfile, CompatReport)) {
    let mut dice = Dice(26);
    for _ in 0..ROUNDS {
        let pc = random_pc(&mut dice);
        let report = assess(&pc, data()).expect("a report");
        check(&mut dice, pc, report);
    }
}

#[test]
fn reports_keep_their_promises() {
    let mut seen = std::collections::BTreeMap::new();
    each_pc(|_, pc, report| {
        *seen.entry(format!("{:?}", report.outcome)).or_insert(0) += 1;
        let order: Vec<_> = report.releases.iter().map(|verdict| verdict.release).collect();
        assert!(order.iter().eq(MacRelease::ALL.iter().rev()));
        if let Some(suggested) = report.suggested {
            let best = report.release(suggested).unwrap();
            assert_ne!(best.status, ReleaseStatus::NotPossible);
            let never = |verdict: &ReleaseVerdict| matches!(verdict.offer, Offer::Never { .. });
            assert!(!never(best) && report.releases.iter().all(|other| never(other) || other.score <= best.score));
        }
        for verdict in &report.releases {
            let possible = verdict.status != ReleaseStatus::NotPossible;
            assert_eq!(possible, verdict.score.is_some());
            assert!(verdict.evidence <= Evidence::Verified);
            if possible {
                let plan = verdict.gpu_plan.as_ref().expect("a display");
                assert!(plan.is_consistent() && plan.roles.len() == pc.gpus.len());
                let display = device(&report, &plan.display);
                assert!(display.support.contains_key(&verdict.release));
            } else {
                assert!(!verdict.problems.is_empty(), "an impossible release needs a reason");
                assert!(!verdict.can_build());
            }
            // Whatever the graphics are: everybody with an AMD processor learns that Tahoe is an experiment there.
            let patched = device(&report, &DeviceKey::cpu()).support.get(&verdict.release).is_some_and(|cell| cell.needs.contains(&Need::AmdKernelPatches));
            if possible && verdict.release == MacRelease::Tahoe && patched {
                assert!(verdict.problems.iter().any(|note| note.key.as_str() == "compat.release.tahoeProcessor"), "{:?}", verdict.gpu_plan);
            }
            if verdict.release == MacRelease::Tahoe {
                assert!(matches!(verdict.status, ReleaseStatus::Experimental | ReleaseStatus::NotPossible));
            }
        }
        for device in &report.devices {
            assert!(device.known || device.support.values().all(|cell| cell.evidence == Evidence::Uncertain));
            assert!(device.support.values().all(|cell| cell.evidence <= Evidence::Verified));
        }
        match report.outcome {
            Outcome::NeedsUserFix => assert!(report.blockers.iter().all(|blocker| blocker.user_fixable)),
            Outcome::Ready | Outcome::ExperimentalOnly => assert!(report.blockers.is_empty()),
            Outcome::NotPossible => assert!(!report.blockers.is_empty(), "the user gets a reason"),
        }
        let json = serde_json::to_string(&report).unwrap();
        assert_eq!(serde_json::from_str::<CompatReport>(&json).unwrap(), report);
    });
    // The generator is useless if it makes only one kind of PC.
    assert!(seen.len() == 4 && seen.values().all(|count| *count > 10), "{seen:?}");
}

#[test]
fn small_parts_never_decide_about_a_release() {
    each_pc(|_, mut pc, report| {
        pc.network.clear();
        pc.audio.clear();
        pc.bluetooth.clear();
        pc.other.clear();
        let bare = assess(&pc, data()).unwrap();
        assert_eq!(states(&bare), states(&report));
    });
}

#[test]
fn the_order_in_the_scan_never_matters() {
    each_pc(|dice, mut pc, report| {
        dice.shuffle(&mut pc.gpus);
        dice.shuffle(&mut pc.drives);
        dice.shuffle(&mut pc.storage);
        dice.shuffle(&mut pc.network);
        dice.shuffle(&mut pc.pci);
        dice.shuffle(&mut pc.monitors);
        assert_eq!(assess(&pc, data()).unwrap(), report);
    });
}

#[test]
fn plans_never_switch_off_what_they_need() {
    let mut made = 0;
    each_pc(|dice, pc, report| {
        // Mostly a release that has a chance, so that enough plans come out.
        let any = dice.pick(&MacRelease::ALL);
        let release = report.suggested.filter(|_| !dice.one_in(3)).unwrap_or(any);
        let good = pc.drives.iter().find(|drive| drive.bytes == Some(500_000_000_000)).filter(|_| !dice.one_in(3));
        let drive = good.or((!pc.drives.is_empty()).then(|| &pc.drives[dice.below(pc.drives.len())]));
        let drive = drive.map(|drive| drive.key.clone());
        let display = (dice.one_in(4) && !pc.gpus.is_empty()).then(|| pc.gpus[dice.below(pc.gpus.len())].key.clone());
        let consents = if dice.one_in(5) { &EVERY_CONSENT[..2] } else { &EVERY_CONSENT[..] };
        let choices = Choices { install_drive: drive, display, ..choices(release, consents) };
        let plan = match resolve(&pc, &report, &choices, data()) {
            Ok(plan) => plan,
            Err(error) => {
                assert!(!matches!(error, hackbook_compat::ResolveError::Internal(_)), "{error}");
                assert!(texts::fill(&error.message(&pc)).is_some());
                return;
            }
        };
        made += 1;
        assert!(plan.is_consistent());
        let disabled: Vec<_> = plan.disable.iter().map(|request| &request.device).collect();
        assert!(!disabled.contains(&&plan.gpu.display) && !disabled.contains(&&plan.install_drive));
        let path = device(&report, &plan.gpu.display).support[&release].path;
        assert_eq!(path == SupportPath::RootPatch, plan.needs.contains(&Need::RootPatcher));
        assert!(path != SupportPath::RootPatch || choices.consents.contains(&Consent::RootPatching));
        // Community drivers tolerate nothing beside them.
        let drivers = plan.needs.iter().filter(|need| matches!(need, Need::GraphicsDriver(_))).count();
        assert!(drivers <= 1);
        assert_eq!(resolve(&pc, &report, &choices, data()), Ok(plan));
    });
    assert!(made > 200, "only {made} plans");
}

/// Refuses some displays in some releases, always the same ones.
fn picky(plan: &ResolvedPlan) -> Option<MessageKey> {
    let sum: usize = plan.gpu.display.as_str().bytes().map(usize::from).sum();
    let release = usize::from(plan.target.release.darwin_major());
    ((sum + release) % 3 != 0).then(|| MessageKey::from_static("example.noModel"))
}

#[test]
fn what_is_possible_has_a_plan_with_a_mac_model() {
    let (mut kept, mut moved, mut lowered) = (0, 0, 0);
    each_pc(|dice, mut pc, plain| {
        let report = assess_with_models(&pc, data(), &picky).unwrap();
        for (new, old) in report.releases.iter().zip(&plain.releases) {
            let possible = |verdict: &ReleaseVerdict| verdict.status != ReleaseStatus::NotPossible;
            let only_drive = old.problems.iter().all(|problem| problem.key.as_str() == "compat.release.noDrive");
            assert!(possible(old) || new == old || (only_drive && !possible(new)), "an impossible release never comes back");
            assert_eq!(new.score.is_some(), possible(new));
            lowered += usize::from(possible(old) && !possible(new));
            if !possible(new) || !report.blockers.is_empty() {
                continue;
            }
            let made: Vec<_> = pc.drives.iter().filter_map(|drive| {
                let choices = Choices { install_drive: Some(drive.key.clone()), ..choices(new.release, &EVERY_CONSENT) };
                match resolve(&pc, &report, &choices, data()) {
                    Err(hackbook_compat::ResolveError::Internal(what)) => panic!("{what}"),
                    plan => plan.ok(),
                }
            }).collect();
            assert!(!made.is_empty(), "no drive has a plan for {}", new.release);
            for plan in made {
                assert_eq!(picky(&plan), None);
                assert_eq!(Some(&plan.gpu), new.gpu_plan.as_ref());
            }
            kept += 1;
            moved += usize::from(new.gpu_plan != old.gpu_plan);
        }
        for (report, stopped) in [(&report, report.outcome), (&plain, plain.outcome)] {
            let stopped = matches!(stopped, Outcome::NotPossible | Outcome::NeedsUserFix);
            assert_eq!(why_not(report).is_some(), stopped, "a reason exactly if something stops the PC");
        }
        let json = serde_json::to_string(&report).unwrap();
        assert_eq!(serde_json::from_str::<CompatReport>(&json).unwrap(), report);
        dice.shuffle(&mut pc.gpus);
        dice.shuffle(&mut pc.drives);
        assert_eq!(assess_with_models(&pc, data(), &picky).unwrap(), report);
    });
    assert!(kept > 500 && moved > 50 && lowered > 500, "{kept} {moved} {lowered}");
}

#[test]
fn every_message_has_a_full_text() {
    each_pc(|dice, pc, report| {
        let report = if dice.one_in(2) { report } else { assess_with_models(&pc, data(), &picky).unwrap() };
        let messages = (report.blockers.iter().map(|blocker| &blocker.message))
            .chain(&report.warnings)
            .chain(report.devices.iter().map(|device| &device.message))
            .chain(report.consents.iter().map(|request| &request.message))
            .chain(report.releases.iter().flat_map(|verdict| &verdict.problems));
        for message in messages {
            let text = texts::text(&message.key).unwrap_or_else(|| panic!("no text for {}", message.key));
            for part in [text.title, text.body, text.next] {
                for gap in part.split('{').skip(1) {
                    let name = gap.split('}').next().unwrap_or_default();
                    assert!(message.args.contains_key(name), "{} has no {name}", message.key);
                }
            }
        }
        for key in &report.suggestion_reasons {
            assert!(texts::text(key).is_some(), "{key}");
        }
    });
}
