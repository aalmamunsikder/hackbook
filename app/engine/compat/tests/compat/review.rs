//! The cases of the two reviewers. Each one failed before its fix.

use std::time::{Duration, Instant};

use hackbook_compat::{assess, assess_with_models, resolve, texts, why_not, ResolveError};
use hackbook_data::PciGroup;
use hackbook_types::CpuCodename as C;
use hackbook_types::MacRelease::*;
use hackbook_types::*;

use crate::pcs::*;

fn desktop() -> Pc {
    Pc::desktop(C::CoffeeLakeS, "Intel Core i5-8400").igpu("8086-3E92")
}

/// Drives as the importer of reports gives them: a name, and neither an id nor a size.
fn imported(drives: &[(StorageMode, &str, &str)]) -> Pc {
    let mut pc = desktop().no_drives();
    for (number, (mode, controller, model)) in drives.iter().enumerate() {
        let bus = 2 + number as u8;
        pc = pc.behind(bus, *mode, model).edit(|p| {
            p.storage[number].id = Some(id(controller));
            p.drives[number].bytes = None;
            p.drives[number].external = Tri::Unknown;
        });
        pc.0.pci.push(PciFunction::new(pci(bus, 0), id(controller)));
    }
    pc
}

fn key_of<'a>(report: &'a CompatReport, bus: u8) -> &'a str {
    device(report, &drive_key(bus)).message.key.as_str()
}

// --- drives ------------------------------------------------------------------------

#[test]
fn a_bad_drive_is_known_by_name_behind_vmd_and_raid() {
    for name in ["Micron 2200S NVMe 512GB", "Micron_2200S_NVMe_1024GB"] {
        for (mode, controller) in [(StorageMode::Vmd, "8086-467F"), (StorageMode::RaidRst, "8086-2822")] {
            let pc = imported(&[(mode, controller, name), (StorageMode::Other, "8086-A382", "Example SATA SSD 1TB")]);
            let report = pc.assess();
            assert_eq!(codes(&report), [BlockerCode::ProblemDrivePresent], "{name}");
            assert_eq!(report.outcome, Outcome::NeedsUserFix);
            assert_eq!(report.blockers[0].devices, [drive_key(2)]);
            assert_eq!(key_of(&report, 2), "compat.device.driveNo");
            assert!(device(&report, &drive_key(2)).support.is_empty());
        }
    }
}

#[test]
fn a_bad_drive_is_not_a_target_even_if_its_size_is_known() {
    // No setting can help here, so nobody is sent to the BIOS.
    for bytes in [Some(512_110_190_592), None] {
        let pc = desktop().no_drives().behind(2, StorageMode::Vmd, "Micron 2200S NVMe 512GB");
        let report = pc.edit(|p| p.drives[0].bytes = bytes).assess();
        assert_eq!((codes(&report), report.outcome), (vec![BlockerCode::NoUsableDrive], Outcome::NotPossible));
    }
}

#[test]
fn a_name_is_never_a_yes_for_a_drive_that_is_hidden() {
    for mode in [StorageMode::Vmd, StorageMode::RaidRst] {
        let report = desktop().no_drives().behind(2, mode, "Example SSD 1TB").assess();
        let drive = device(&report, &drive_key(2));
        assert_eq!((drive.known, key_of(&report, 2)), (false, "compat.device.driveNameOnly"));
        assert!(drive.support.values().all(|cell| cell.evidence == Evidence::Uncertain));
        assert_eq!(report.outcome, Outcome::Ready);
    }
    // Several Optane drives share one id and one name, and only some of them are bad.
    let report = desktop().no_drives().behind(2, StorageMode::Vmd, "INTEL MEMPEK1J016GA").assess();
    assert_eq!(key_of(&report, 2), "compat.device.driveUnchecked");
}

#[test]
fn the_id_and_a_usb_case_count_more_than_the_name() {
    // Only whole words count.
    let report = desktop().no_drives().sata(2, "Example X2200SQ").assess();
    assert_eq!(key_of(&report, 2), "compat.device.driveYes");
    // macOS talks to the case.
    for name in ["Example PC711 case", "Samsung PM981 case", "Samsung MZVLB512"] {
        let report = in_a_case(name);
        assert_eq!(codes(&report), [], "{name}");
        let device = report.devices.iter().find(|device| device.device == drive_key(9)).unwrap();
        assert!(device.support.values().all(|cell| cell.evidence == Evidence::Verified && cell.needs.is_empty()), "{name}");
    }
}

fn in_a_case(name: &str) -> CompatReport {
    desktop()
        .edit(|p| {
            let usb = UsbController {
                key: pci(0, 0x14),
                name: "Example USB".into(),
                id: None,
                kind: UsbHostKind::Unknown,
                ports: vec![],
                all_ports_known: Tri::Unknown,
            };
            p.drives.push(Drive { controller: Some(usb.key.clone()), ..Drive::new(drive_key(9), name) });
            p.usb.push(usb);
        })
        .assess()
}

#[test]
fn an_unknown_drive_mode_is_a_question_and_not_a_no() {
    // A SATA chip of Intel. Its id does not say how it works.
    let pc = imported(&[(StorageMode::Other, "8086-A382", "Example SATA SSD 1TB")]);
    let report = pc.assess();
    assert_eq!((codes(&report), report.outcome), (vec![], Outcome::Ready));
    assert!(has_warning(&report, "compat.driveModeNotKnown") && !has_warning(&report, "compat.driveModeSeen"));
    assert!(!has_warning(&report, "compat.driveHidden") && !has_warning(&report, "compat.driveNotFullyRead"));
    assert_eq!(key_of(&report, 2), "compat.device.driveNameOnly");
    let mut asked = report.consents.iter().filter(|request| request.consent == Consent::DriveModeChange);
    assert_eq!(asked.next().unwrap().message.key.as_str(), "compat.consent.driveModeCheck");
    assert!(asked.next().is_none());

    let yes = [Consent::ExternalDrive];
    assert_eq!(pc.resolve(Sequoia, &yes), Err(ResolveError::ConsentRequired(Consent::DriveModeChange)));
    let plan = pc.resolve(Sequoia, &EVERY_CONSENT).unwrap();
    assert!(plan.pending_drive_mode_change, "the plan must not say that no change is needed");
    assert!(plan.decisions.iter().any(|decision| decision.reason.as_str() == "compat.decision.driveModeCheck"));

    // Nothing at all is known about how the drive is connected.
    let report = pc.clone().edit(|p| p.storage.clear()).assess();
    assert!(has_warning(&report, "compat.driveModeNotKnown") && codes(&report).is_empty());
    // A measured mode needs no question.
    assert!(!has_warning(&desktop().sata(5, "Example SATA SSD").assess(), "compat.driveModeNotKnown"));
}

#[test]
fn every_intel_raid_id_is_known() {
    for controller in ["8086-A286", "8086-A106", "8086-1E04", "8086-8C84", "8086-2826", "8086-282A"] {
        // An importer that does not know the id leaves the mode open.
        let pc = imported(&[(StorageMode::Other, controller, "Example SSD 1TB")]);
        assert_eq!(codes(&pc.assess()), [BlockerCode::IntelRaidOn], "{controller}");
        let pc = pc.edit(|p| p.drives[0].bytes = Some(1_000_204_886_016));
        let report = pc.assess();
        assert!(codes(&report).is_empty() && has_warning(&report, "compat.driveHidden"), "{controller}");
        assert!(pc.resolve(Sequoia, &EVERY_CONSENT).unwrap().pending_drive_mode_change);
    }
}

fn mode_questions(report: &CompatReport) -> Vec<&str> {
    let asked = report.consents.iter().filter(|request| request.consent == Consent::DriveModeChange);
    asked.map(|request| request.message.key.as_str()).collect()
}

/// Linux shows a drive behind VMD as if it were alone, so the importer leaves the answer open.
#[test]
fn a_linux_report_with_vmd_on_gets_the_question_about_the_drive_mode() {
    let vmd = PciFunction::new(pci(0, 14), id("8086-9A0B"));
    let pc = desktop().no_drives().nvme(2, "144D-A80A", "Example SSD 1TB").edit(|p| {
        p.pci.push(vmd);
        p.drives[0].bytes = None;
    });
    assert_eq!(pc.0.drives[0].behind_vmd_or_raid, Tri::Unknown);
    let report = pc.assess();
    assert_eq!((codes(&report), report.outcome), (vec![], Outcome::Ready));
    // The setting is on, so the calm words for "we saw nothing" would be wrong.
    assert!(has_warning(&report, "compat.driveModeSeen") && !has_warning(&report, "compat.driveModeNotKnown"));
    assert_eq!(mode_questions(&report), ["compat.consent.driveModeSeen"]);
    assert_eq!(pc.resolve(Sequoia, &[]), Err(ResolveError::ConsentRequired(Consent::DriveModeChange)));
    assert!(pc.resolve(Sequoia, &EVERY_CONSENT).unwrap().pending_drive_mode_change);

    // A live scan knows it, and without VMD there is nothing to ask.
    let known = pc.clone().edit(|p| p.drives[0].behind_vmd_or_raid = Tri::No).assess();
    assert!(mode_questions(&known).is_empty() && !has_warning(&known, "compat.driveModeSeen"));
    let without = pc.edit(|p| p.pci.retain(|function| function.id != id("8086-9A0B"))).assess();
    assert!(mode_questions(&without).is_empty());
}

#[test]
fn raid_on_amd_boards_is_a_setting_that_hides_drives() {
    let ids = &data().pci_groups[&PciGroup::AmdRaid];
    assert!(!ids.is_empty());
    let amd = |controller: PciId, behind, bytes| {
        let pc = Pc::desktop(C::Vermeer, "AMD Ryzen 5 5600X").card("1002-67DF").no_drives();
        pc.behind(2, StorageMode::Other, "Example SSD 1TB").edit(|p| {
            p.storage[0].id = Some(controller);
            p.drives[0].behind_vmd_or_raid = behind;
            p.drives[0].bytes = bytes;
        })
    };
    for controller in ids {
        for behind in [Tri::Yes, Tri::Unknown] {
            // An imported report has no sizes.
            let report = amd(*controller, behind, None).assess();
            assert_eq!(report.outcome, Outcome::NeedsUserFix, "{controller}");
            assert_eq!(report.blockers[0].message.key.as_str(), "compat.amdRaid");
            assert!(report.blockers.len() == 1 && report.blockers[0].user_fixable);
            let pc = amd(*controller, behind, Some(1_000_204_886_016));
            let report = pc.assess();
            assert!(codes(&report).is_empty() && has_warning(&report, "compat.driveHidden"), "{controller}");
            assert_eq!(pc.resolve(Sequoia, &[]), Err(ResolveError::ConsentRequired(Consent::DriveModeChange)));
        }
    }
    // Only the drive says that it is hidden. That is still no reason for a "not possible".
    let report = amd(id("1022-FFFE"), Tri::Yes, None).assess();
    assert_eq!((codes(&report), report.outcome), (vec![BlockerCode::IntelRaidOn], Outcome::NeedsUserFix));
}

// --- graphics ----------------------------------------------------------------------

#[test]
fn a_device_with_metal_wins_over_a_card_without() {
    let pc = Pc::desktop(C::Haswell, "Intel Core i7-4790K").igpu("8086-0412").card("10DE-13C2");
    let report = pc.assess();
    for release in MacRelease::ALL {
        assert_eq!(role(&report, release, &igpu()), Some(GpuRole::Display), "{release}");
        assert_eq!(role(&report, release, &card()), Some(GpuRole::Disabled), "{release}");
    }
    assert!(!has_problem(&report, Tahoe, "compat.release.slowGraphics"));
}

#[test]
fn unknown_graphics_and_unknown_wiring_have_their_own_codes() {
    let unknown = Pc::desktop(C::CoffeeLakeS, "Intel Core i5-8400").card("1002-FFFE").assess();
    assert_eq!((codes(&unknown), unknown.suggested), (vec![BlockerCode::GpuNotKnown], None));
    let laptop = Pc::laptop(C::IceLakeU, "Intel Core i7-1065G7").igpu("8086-5906").card("1002-67DF").assess();
    assert_eq!((codes(&laptop), laptop.suggested), (vec![BlockerCode::PanelWiringNotKnown], None));
}

// --- network -----------------------------------------------------------------------

/// The report says what the shared table says, whatever the scan calls the device.
#[test]
fn network_answers_come_from_the_shared_table() {
    for row in &data().network {
        for id in &row.devices {
            for kind in [NetKind::WiFi, NetKind::Ethernet, NetKind::Unknown] {
                let mut pc = desktop().no_network();
                pc.0.network.push(NetworkDevice::new(pci(4, 0), kind, *id));
                let report = pc.assess();
                let verdict = device(&report, &pci(4, 0));
                for release in MacRelease::ALL {
                    assert_eq!(verdict.network[&release], data().network_support(*id, release));
                    let intel = row.rule.starts_with("wifiIntel") && verdict.support.contains_key(&release);
                    let problems = &report.release(release).unwrap().problems;
                    let about = problems.iter().filter(|p| p.key.as_str().starts_with("compat.release.intelWifi"));
                    assert_eq!(about.count(), usize::from(intel), "{id:?}");
                }
            }
        }
    }
}

// --- two jobs, one key ---------------------------------------------------------------

#[test]
fn a_stick_with_two_jobs_has_two_verdicts() {
    let key = DeviceKey::usb(1, &[4]);
    let pc = desktop().bluetooth(0x0bda, 0xffff).edit(|p| {
        p.bluetooth[0].key = key.clone();
        let wifi = *data().network.iter().find(|row| row.rule == "wifiUsbSticks").unwrap().devices.first().unwrap();
        p.network.push(NetworkDevice::new(key.clone(), NetKind::WiFi, wifi));
    });
    let report = pc.assess();
    let known = |category| report.device(&key, category).map(|verdict| (verdict.category, verdict.known));
    assert_eq!(known(DeviceCategory::WiFi), Some((DeviceCategory::WiFi, true)));
    assert_eq!(known(DeviceCategory::Bluetooth), Some((DeviceCategory::Bluetooth, false)));
    assert_eq!(known(DeviceCategory::Audio), None);
    assert_eq!(report.verdicts(&key).len(), 2);
}

// --- no Mac model --------------------------------------------------------------------

const REASON: &str = "example.noModel";

/// The report when `fits` says for which release and display there is a Mac model.
fn with_models(pc: &Pc, fits: impl Fn(MacRelease, &DeviceKey) -> bool) -> CompatReport {
    let no_model = |plan: &ResolvedPlan| {
        let fits = fits(plan.target.release, &plan.gpu.display);
        (!fits).then(|| MessageKey::from_static(REASON))
    };
    assess_with_models(&pc.0, data(), &no_model).expect("a report")
}

#[test]
fn a_release_without_a_mac_model_is_not_possible() {
    let pc = Pc::desktop(C::Haswell, "Intel Core i7-4790K").igpu("8086-0412");
    let before = pc.assess();
    assert_eq!((states(&before).as_str(), before.suggested), ("WWWWWSSSX", Some(Monterey)));

    assert_eq!(with_models(&pc, |_, _| true), before, "nothing changes if every release has a model");
    let report = with_models(&pc, |release, _| release != Monterey);
    assert_eq!((states(&report).as_str(), report.suggested), ("WWWW-SSSX", Some(BigSur)));
    let gone = report.release(Monterey).unwrap();
    assert!(gone.score.is_none() && gone.gpu_plan.is_none() && !gone.can_build());
    let keys: Vec<_> = gone.problems.iter().map(|problem| problem.key.as_str()).collect();
    assert_eq!(keys, ["compat.noMacModel"]);
    assert_eq!(gone.problems[0].args["reason"], REASON);
    // Everything that names the suggestion or a release follows.
    let old = report.warnings.iter().find(|message| message.key.as_str() == "compat.suggestionHasNoUpdates").unwrap();
    assert_eq!(old.args["release"], BigSur.to_string());
    assert!(report.consents.iter().all(|request| !request.releases.contains(&Monterey)));
    // A release with another reason keeps it.
    let none = Pc::laptop(C::IceLakeU, "Intel Core i5-1035G1").igpu("8086-5906");
    assert_eq!(with_models(&none, |_, _| false), none.assess());
}

#[test]
fn without_any_mac_model_nothing_is_promised() {
    // First generation Core: the rules find releases, and the Mac models have none.
    let pc = Pc::desktop(C::Lynnfield, "Intel Core i7-860").no_avx2().card("1002-67DF");
    let report = pc.assess();
    assert_eq!((report.outcome, report.suggested), (Outcome::Ready, Some(Monterey)));
    let report = with_models(&pc, |_, _| false);
    assert_eq!((states(&report).as_str(), report.outcome), ("---------", Outcome::NotPossible));
    assert_eq!((report.suggested, report.suggestion_reasons.len(), report.consents.len()), (None, 0, 0));
    assert!(!has_warning(&report, "compat.notTested") && has_warning(&report, "compat.lastForPcs"));
    for release in MacRelease::ALL {
        assert!(has_problem(&report, release, "compat.noMacModel"));
        let answer = resolve(&pc.0, &report, &choices(release, &EVERY_CONSENT), data());
        assert_eq!(answer, Err(ResolveError::NotAvailable { release }));
    }
}

#[test]
fn a_lowered_report_still_leads_to_a_plan() {
    let pc = desktop();
    let mut report = with_models(&pc, |release, _| release != Tahoe);
    assert_eq!(resolve(&pc.0, &report, &choices(Sequoia, &[]), data()), pc.resolve(Sequoia, &[]));
    // Any other change is refused, as before.
    report.releases[1].status = ReleaseStatus::Experimental;
    let answer = resolve(&pc.0, &report, &choices(Sequoia, &[]), data());
    assert!(matches!(answer, Err(ResolveError::Internal(_))));
}

/// The PC of the first finding: the better graphics have no Mac model, and the card has one.
#[test]
fn another_display_with_a_mac_model_saves_the_release() {
    let pc = Pc::desktop(C::AlderLakeS, "Intel Core i5-12400").igpu("8086-4692").card("10DE-1C03");
    let pc = pc.monitor(igpu(), Connector::Hdmi);
    let report = with_models(&pc, |_, display| *display == card());
    assert_eq!(states(&report), "S--SSSSSX");
    let verdict = report.release(Sequoia).unwrap();
    let plan = verdict.gpu_plan.as_ref().unwrap();
    assert_eq!((&plan.display, plan.role(&igpu())), (&card(), Some(GpuRole::Disabled)));
    assert_eq!(plan.cable_move, Some(CableMove { from: igpu(), to: card() }));
    // Everything about the release is about the card.
    for key in ["cableMove", "rootPatch", "slowGraphics"] {
        assert!(has_problem(&report, Sequoia, &format!("compat.release.{key}")), "{key}");
    }
    assert!(!has_problem(&report, Sequoia, "compat.release.graphicsUntried"));
    assert_eq!(verdict.features.graphics, FeatureState::ExtraSteps);
    let asked = |consent| report.consents.iter().find(|request| request.consent == consent).unwrap().releases.clone();
    assert!(asked(Consent::RootPatching).contains(&Sequoia) && !asked(Consent::ExperimentalRelease).contains(&Sequoia));

    let made = resolve(&pc.0, &report, &choices(Sequoia, &EVERY_CONSENT), data()).unwrap();
    assert_eq!(&made.gpu, plan);
    assert!(made.decisions.iter().any(|decision| decision.reason.as_str() == "compat.decision.displayForModel"));
    // The user can still choose.
    let own = Choices { display: Some(igpu()), ..choices(Sequoia, &EVERY_CONSENT) };
    assert_eq!(resolve(&pc.0, &report, &own, data()).unwrap().gpu.display, igpu());

    // The best one with a model wins, and not simply another one.
    let two = pc.clone().card_at(5, "1002-67DF");
    let report = with_models(&two, |_, display| *display != pci(5, 0));
    assert_eq!(report.release(Sequoia).unwrap().gpu_plan.as_ref().unwrap().display, igpu());
    // A display that the rules do not allow is a changed report.
    let mut wrong = with_models(&pc, |_, _| true);
    wrong.releases[1].gpu_plan.as_mut().unwrap().display = card();
    let answer = resolve(&pc.0, &wrong, &choices(Sequoia, &EVERY_CONSENT), data());
    assert!(matches!(answer, Err(ResolveError::Internal(_))));
}

#[test]
fn a_built_in_screen_keeps_its_own_chip() {
    let laptop = Pc::laptop(C::KabyLakeR, "Intel Core i5-8250U").igpu("8086-5917").card("1002-67DF");
    let report = with_models(&laptop.clone().panel(igpu()), |_, display| *display == card());
    assert_eq!(states(&report), "---------");
    // Nothing says how the screen is connected. Then it is a chance, and it must say so.
    let report = with_models(&laptop, |_, display| *display == card());
    let verdict = report.release(Sequoia).unwrap();
    assert_ne!(verdict.status, ReleaseStatus::NotPossible);
    assert_eq!(verdict.evidence, Evidence::Uncertain);
    assert!(has_problem(&report, Sequoia, "compat.release.panelNotSure"));
    let plan = resolve(&laptop.0, &report, &choices(Sequoia, &EVERY_CONSENT), data()).unwrap();
    assert_eq!(plan.gpu.display, card());
    assert!(!has_problem(&laptop.assess(), Sequoia, "compat.release.panelNotSure"));
}

#[test]
fn the_question_does_not_need_a_healthy_pc() {
    // Nobody changes a setting, buys a drive or scans again if no Mac fits anyway.
    let hidden = imported(&[(StorageMode::Vmd, "8086-467F", "Example SSD 1TB")]);
    let small = desktop().edit(|p| p.drives[0].bytes = Some(32_000_000_000));
    let not_seen = desktop().no_drives();
    let codes_of = [BlockerCode::IntelVmdOn, BlockerCode::DriveTooSmall, BlockerCode::NoStorageInReport];
    for (pc, code) in [hidden, small, not_seen].iter().zip(codes_of) {
        assert_eq!(codes(&pc.assess()), [code]);
        assert_eq!(why_not(&pc.assess()), Some(&pc.assess().blockers[0].message));
        assert_eq!(with_models(pc, |_, _| true), pc.assess(), "a model changes nothing");
        // One release is enough to go on.
        assert_eq!(with_models(pc, |release, _| release == Sonoma).outcome, pc.assess().outcome);
        let report = with_models(pc, |_, _| false);
        assert_eq!((report.outcome, codes(&report)), (Outcome::NotPossible, vec![code]));
        let reason = why_not(&report).unwrap();
        assert_eq!((reason.key.as_str(), reason.args["reason"].as_str()), ("compat.noMacModel", REASON));
        let answer = resolve(&pc.0, &report, &choices(Sequoia, &EVERY_CONSENT), data());
        assert_eq!(answer, Err(ResolveError::NotAvailable { release: Sequoia }));
    }
    // An external drive is enough to ask.
    let external = desktop().edit(|p| p.drives[0].external = Tri::Yes);
    assert_eq!(with_models(&external, |_, _| false).outcome, Outcome::NotPossible);
    // Taking the bad drive out would not lead anywhere, so nobody is sent to do it.
    let bad = desktop().behind(6, StorageMode::Vmd, "Micron 2200S NVMe 512GB");
    assert_eq!(bad.assess().outcome, Outcome::NeedsUserFix);
    assert_eq!(with_models(&bad, |_, _| false).outcome, Outcome::NotPossible);
    // The scan itself is in doubt, so an answer about it would be a guess.
    let disguised = desktop().edit(|p| p.started_through_opencore = Tri::Yes);
    assert_eq!(with_models(&disguised, |_, _| false), disguised.assess());
}

/// The table does not know the card, so it may be the way out.
#[test]
fn an_unknown_card_keeps_a_pc_without_a_mac_model_open() {
    let pc = Pc::desktop(C::AlderLakeS, "Intel Core i5-12400").igpu("8086-4692").card("1002-FFFE");
    let report = with_models(&pc, |_, _| false);
    assert_eq!((codes(&report), report.outcome), (vec![BlockerCode::GpuNotKnown], Outcome::NeedsUserFix));
    assert_eq!(why_not(&report).unwrap().key.as_str(), "compat.gpuNotKnown");
    let answer = resolve(&pc.0, &report, &choices(Sequoia, &EVERY_CONSENT), data());
    assert_eq!(answer, Err(ResolveError::NotAvailable { release: Sequoia }));
    assert_eq!(codes(&with_models(&pc, |release, _| release == Sonoma)), []);
    // It changes nothing for the screen of a laptop.
    let laptop = Pc::laptop(C::TigerLakeUp3, "Intel Core i7-1165G7").igpu("8086-9A49").card("1002-FFFE");
    assert_eq!(with_models(&laptop, |_, _| false).outcome, Outcome::NotPossible);
}

/// Nobody buys a card and is refused afterwards.
#[test]
fn a_card_is_advised_only_if_a_mac_fits_then() {
    let pc = Pc::desktop(C::Clarkdale, "Intel Core i5-650").no_avx2().igpu("8086-0042");
    let next = |report: &CompatReport| texts::fill(why_not(report).unwrap()).unwrap().next;
    // Only the newer releases can use the card. One of them is enough.
    let helps = with_models(&pc, |release, display| release == Ventura && *display != igpu());
    assert_eq!(helps, pc.assess());
    assert!(next(&helps).contains("Radeon RX 6600"));

    let report = with_models(&pc, |_, _| false);
    assert_eq!((codes(&report), report.outcome), (vec![BlockerCode::NoSupportedGpu], Outcome::NotPossible));
    let reason = why_not(&report).unwrap();
    assert_eq!((reason.key.as_str(), reason.args["reason"].as_str()), ("compat.noMacModel", REASON));
    let blocker = texts::fill(&report.blockers[0].message).unwrap();
    assert!(blocker.next.starts_with("Don't buy a graphics card") && blocker.body.contains("8086-0042"));
    // The made-up card is nowhere in the report, and the plan step accepts it.
    assert!(!format!("{report:?}").contains("device.65535"));
    let answer = resolve(&pc.0, &report, &choices(Sequoia, &EVERY_CONSENT), data());
    assert_eq!(answer, Err(ResolveError::NotAvailable { release: Sequoia }));

    // The scan does not know enough about the processor, so it is too early to buy anything.
    let doubt = pc.edit(|p| p.cpu.features.sse4_2 = Tri::Unknown);
    let report = with_models(&doubt, |_, _| true);
    assert_eq!(why_not(&report).unwrap().key.as_str(), "compat.cpuNotKnown");
    assert!(!next(&report).contains("Radeon"));
    assert_eq!(report.blockers[1].message.key.as_str(), "compat.cardNotEnough");
}

/// We can't choose a Mac for a processor that we can't place, and nobody can tell us more.
#[test]
fn a_processor_that_is_not_in_the_list_is_open_and_not_possible_yet() {
    let pc = Pc::desktop(C::Haswell, "Intel Pentium G3258").card("10DE-1380");
    let pc = pc.edit(|p| p.cpu.codename = Fact::default());
    let report = with_models(&pc, |_, _| false);
    assert_eq!((states(&report).as_str(), report.suggested), ("---------", None));
    assert_eq!((codes(&report), report.outcome), (vec![BlockerCode::CpuFeaturesUnknown], Outcome::NeedsUserFix));
    assert_eq!(why_not(&report).unwrap().key.as_str(), "compat.cpuNotInList");
    let answer = resolve(&pc.0, &report, &choices(Sequoia, &EVERY_CONSENT), data());
    assert_eq!(answer, Err(ResolveError::NotAvailable { release: Sequoia }));
    // It comes before any advice to buy something.
    let bare = pc.edit(|p| p.gpus[0].id = id("1002-743F"));
    let report = with_models(&bare, |_, _| false);
    assert_eq!(why_not(&report).unwrap().key.as_str(), "compat.cpuNotInList");
    // A known processor without a Mac model gets a clear no.
    assert_eq!(with_models(&desktop(), |_, _| false).outcome, Outcome::NotPossible);
}

#[test]
fn the_reason_for_the_whole_pc_is_the_most_useful_one() {
    let key = |pc: &Pc| why_not(&pc.assess()).map(|message| message.key.to_string()).unwrap_or_default();
    assert_eq!(key(&desktop()), "");
    let hidden = |pc: Pc| pc.no_drives().behind(2, StorageMode::Vmd, "");
    assert_eq!(key(&hidden(desktop())), "compat.intelVmd");
    // No setting helps these.
    let laptop = Pc::laptop(C::IceLakeU, "Intel Core i5-1035G1").igpu("8086-5906");
    assert_eq!(key(&hidden(laptop.clone())), "compat.noSupportedGpuBuiltIn");
    assert_eq!(key(&hidden(desktop().edit(|p| p.cpu.features.sse4_2 = Tri::No))), "compat.cpuTooOld");
    // The scan may describe a disguise.
    assert_eq!(key(&laptop.edit(|p| p.started_through_opencore = Tri::Yes)), "compat.startedThroughOpenCore");
    // A new drive could be bought for nothing.
    let small = Pc::desktop(C::CoffeeLakeS, "Intel Core i5-8400").card("1002-FFFE");
    let small = small.edit(|p| p.drives[0].bytes = Some(32_000_000_000));
    assert_eq!(codes(&small.assess()), [BlockerCode::GpuNotKnown, BlockerCode::DriveTooSmall]);
    assert_eq!(key(&small), "compat.gpuNotKnown");
}

// --- time ----------------------------------------------------------------------------

/// The time grows with the size of the report and not with its square. Before the fix, this
/// took minutes. The limit is loose, because it also has to hold on a slow computer.
#[test]
fn a_huge_report_does_not_freeze_the_app() {
    let mut pc = desktop().no_drives().no_network().0;
    let many = 10_000;
    let key = |kind: u32, number: u32| {
        let (bus, device, function) = ((number >> 8) as u8, ((number >> 3) & 31) as u8, (number & 7) as u8);
        DeviceKey::pci(PciAddress { segment: kind, bus, device, function })
    };
    for number in 0..many {
        let controller = key(1, number);
        pc.pci.push(PciFunction::new(controller.clone(), id("8086-A382")));
        pc.storage.push(StorageController::new(controller.clone(), StorageMode::Nvme));
        let drive = DeviceKey::child(&controller, ChildKind::Drive, 0);
        pc.drives.push(Drive { controller: Some(controller), ..Drive::new(drive, "Example SSD") });
        pc.gpus.push(Gpu::new(key(2, number), id("1002-67DF")));
        pc.monitors.push(Monitor { gpu: Some(key(2, number)), ..Default::default() });
        pc.network.push(NetworkDevice::new(key(3, number), NetKind::Ethernet, HwId::Pci(id("10EC-8168"))));
    }
    let start = Instant::now();
    // The worst case: no device has a Mac model.
    let nothing = |_: &ResolvedPlan| Some(MessageKey::from_static(REASON));
    assert_eq!(assess_with_models(&pc, data(), &nothing).unwrap().outcome, Outcome::NotPossible);
    let report = assess(&pc, data()).unwrap();
    let wanted = Choices {
        install_drive: Some(DeviceKey::child(&key(1, 0), ChildKind::Drive, 0)),
        ..choices(Sequoia, &EVERY_CONSENT)
    };
    assert!(resolve(&pc, &report, &wanted, data()).is_ok());
    let time = start.elapsed();
    assert!(time < Duration::from_secs(60), "{time:?}");
    println!("{time:?}");
}
