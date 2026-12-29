//! The whole engine on a made-up desktop: Core i7-8700K, Radeon RX 6600, one SSD with the
//! running system and one with Windows. `desktop.json` comes from `tests/made_up_pc.py`
//! through `cargo run -p hackbook-detect --example show <folder> -- --json`.

#[path = "../../engine/detect/tests/ordinary/mod.rs"]
mod ordinary;

use hackbook_core::pc::{from_detection, Pc, View};
use hackbook_core::report::{PartKind, StorageMode, Tone, Verdict};
use hackbook_core::Release;
use hackbook_detect::{Detection, QuestionCode};
use hackbook_types::{BluetoothDevice, Bus, CpuCodename, CpuSignature, DeepSleep, DeviceKey, Fact, FormFactor, Gpu, GpuKind, HwId, MacRelease, Message, NetKind, NetworkDevice, PciId, PeripheralDevice, PeripheralKind, StorageMode as Mode, Tri, UsbId};

fn desktop() -> Detection {
    serde_json::from_str(include_str!("desktop.json")).unwrap()
}

fn pc(change: impl FnOnce(&mut Detection)) -> Pc {
    let mut found = desktop();
    change(&mut found);
    let mut pc = from_detection(found).unwrap();
    // What today's downloads can't do has tests of its own.
    pc.not_yet.clear();
    pc
}

#[test]
fn a_common_desktop_gets_a_careful_yes() {
    let view = pc(|_| ()).view();
    assert_eq!(view.verdict, Verdict::Ready);
    assert_eq!(view.words.unwrap().title, "This PC should be able to run macOS");
    let kinds: Vec<_> = view.report.parts.iter().map(|p| p.kind).collect();
    use PartKind::*;
    assert_eq!(kinds, [Cpu, Gpu, Drive, Sound, Cable, Wifi]);
    let sure: Vec<_> = view.choices.iter().filter(|c| c.recommended).map(|c| c.id).collect();
    assert_eq!(sure, [Release::Sequoia]);
    assert_eq!(view.choices.len(), 9);
    assert_eq!(view.choices.iter().find(|c| c.id == Release::Tahoe).unwrap().label, "Experimental");
}

/// macOS runs without it, so the row stops nothing. Only a laptop has one, and only if its firmware says so.
#[test]
fn a_laptop_that_only_sleeps_lightly_is_told() {
    use PartKind::*;
    let look = |shape, sleep| pc(|found| {
        found.profile.form_factor = Fact::measured(shape, "test");
        found.profile.firmware.deep_sleep = Fact::measured(sleep, "test");
    }).view();
    let row = |view: &View| view.report.parts.iter().find(|part| part.kind == Sleep).cloned();
    let right = look(FormFactor::Laptop, DeepSleep::Found);
    assert!(row(&right).is_none() && row(&look(FormFactor::Laptop, DeepSleep::Unknown)).is_none() && row(&look(FormFactor::Desktop, DeepSleep::NotFound)).is_none());
    for (sleep, answer) in [(DeepSleep::NotFound, "With limits"), (DeepSleep::LightPreferred, "Not sure")] {
        let view = look(FormFactor::Laptop, sleep);
        assert_eq!(view.report.parts.iter().map(|part| part.kind).collect::<Vec<_>>(), [Cpu, Gpu, Drive, Sound, Cable, Wifi, Sleep]);
        assert!(view.report.is_complete());
        let sleep = row(&view).unwrap();
        assert_eq!((sleep.answer.as_str(), sleep.tone), (answer, Tone::Care));
        assert!(sleep.note.body.contains("instead of closing the lid") && sleep.note.body.contains("the guide shows you how"));
        assert_eq!((view.verdict, &view.choices), (right.verdict, &right.choices));
    }
    // A laptop without a socket for the cable keeps six rows.
    let view = pc(|found| {
        found.profile.form_factor = Fact::measured(FormFactor::Laptop, "test");
        found.profile.firmware.deep_sleep = Fact::measured(DeepSleep::NotFound, "test");
        for adapter in &mut found.profile.network {
            adapter.kind = NetKind::WiFi;
        }
    }).view();
    let kinds: Vec<_> = view.report.parts.iter().filter(|part| part.kind != Cable || part.model == "Not in this PC").map(|part| part.kind).collect();
    assert!(view.report.is_complete() && !kinds.contains(&Cable) && kinds.contains(&Sleep), "{kinds:?}");
}

#[test]
fn no_drive_is_suggested_and_none_is_called_empty() {
    let view = pc(|_| ()).view();
    assert_eq!(view.drive, None);
    assert_eq!(view.report.drives.len(), 2);
    assert!(view.report.drives.iter().all(|d| !d.empty));
    assert!(view.report.drives.iter().any(|d| d.running) && view.report.drives.iter().any(|d| d.has_windows));
}

#[test]
fn a_drive_that_could_not_be_read_is_called_unsure() {
    let view = pc(|d| d.profile.drives.iter_mut().for_each(|d| (d.holds_windows, d.holds_running_os) = (Tri::Unknown, Tri::Unknown))).view();
    assert!(view.report.drives.iter().all(|d| d.unsure && !d.running && !d.has_windows));
}

#[test]
fn every_offered_pair_can_be_planned() {
    let pc = pc(|_| ());
    let view = pc.view();
    for choice in view.choices.iter().filter(|c| c.possible) {
        for drive in &view.report.drives {
            let asked = pc.questions(choice.id, &drive.id).unwrap();
            assert_eq!(!asked.is_empty(), choice.tone == Tone::Care, "{}: {asked:?}", choice.name);
        }
    }
    let never = view.choices.iter().find(|c| !c.possible).unwrap();
    assert!(pc.questions(never.id, &view.report.drives[0].id).is_err());
    assert!(pc.questions(Release::Sequoia, "no such drive").is_err());
}

#[test]
fn a_pc_without_usable_graphics_is_stopped_with_the_reason() {
    let view = pc(|d| d.profile.gpus.clear()).view();
    assert_eq!((view.verdict, view.report.graphics.oldest), (Verdict::Blocked, None));
    assert!(view.choices.iter().all(|c| !c.possible && !c.recommended));
    assert!(view.words.unwrap().title.contains("graphics"));
}

#[test]
fn nothing_found_at_all_still_gives_a_page() {
    let view = from_detection(Detection { profile: Default::default(), questions: vec![], issues: vec![] }).unwrap().view();
    assert_eq!((view.verdict, view.report.parts.len()), (Verdict::Blocked, 6));
    assert!(view.focus < 6);
}

#[test]
fn raid_is_the_one_change_only_when_every_drive_needs_it() {
    let hide = |all: bool| {
        pc(|d| {
            let count = if all { 2 } else { 1 };
            d.profile.drives.iter_mut().take(count).for_each(|d| d.behind_vmd_or_raid = Tri::Yes);
        })
        .view()
    };
    assert_eq!((hide(true).verdict, hide(true).report.storage), (Verdict::OneChange, StorageMode::Raid));
    assert_eq!((hide(false).verdict, hide(false).report.storage), (Verdict::Ready, StorageMode::Ahci));
}

#[test]
fn a_drive_mode_that_nobody_saw_is_not_called_raid() {
    let view = pc(|d| d.profile.drives.iter_mut().for_each(|d| d.behind_vmd_or_raid = Tri::Unknown)).view();
    assert_eq!((view.verdict, view.report.storage), (Verdict::Ready, StorageMode::Ahci));
}

/// A Core i5-12400 on its own graphics. No Mac has those.
fn new_graphics() -> Pc {
    let mut detection = desktop();
    let mut built_in = Gpu::new(DeviceKey::imported(90), PciId::new(0x8086, 0x4692));
    built_in.kind = Fact::measured(GpuKind::Integrated, "test");
    let data = hackbook_data::HardwareData::bundled().unwrap();
    built_in.family = Fact::measured(data.gpus.lookup(built_in.id).unwrap().family, "test");
    detection.profile.cpu.codename = Fact::measured(CpuCodename::AlderLakeS, "test");
    detection.profile.gpus = vec![built_in];
    from_detection(detection).unwrap()
}

#[test]
fn a_yes_always_has_a_mac_model() {
    let pc = new_graphics();
    let view = pc.view();
    for choice in view.choices.iter().filter(|c| c.possible) {
        assert!(view.report.drives.iter().any(|d| pc.questions(choice.id, &d.id).is_ok()), "{} is offered and then refused", choice.name);
    }
}

#[test]
fn no_text_has_an_open_gap_or_claims_a_test() {
    let view = pc(|_| ()).view();
    let text = serde_json::to_string(&view).unwrap();
    for bad in ["Hackbook has no text", "?.", "{\\\"", "Tested", "\u{2014}"] {
        assert!(!text.contains(bad), "{bad}: {text}");
    }
    for part in &view.report.parts {
        assert!(!part.note.title.is_empty() && !part.note.body.contains('{'), "{part:?}");
    }
}

#[test]
fn both_pages_say_the_same_about_a_missing_sound_chip() {
    let view = pc(|d| d.profile.audio.clear()).view();
    assert_eq!(view.report.parts[3].model, "Chip not found");
    let sequoia = view.choices.iter().find(|c| c.id == Release::Sequoia).unwrap();
    assert_eq!(sequoia.facts.iter().find(|f| f.title == "Sound").unwrap().answer, "Not known");
}

/// The driver WhateverXe brings the newest built-in graphics to life, and nobody promises that it works.
#[test]
fn new_built_in_graphics_are_an_experiment() {
    let view = new_graphics().view();
    assert_eq!(view.verdict, Verdict::Ready);
    assert!(view.choices.iter().any(|choice| choice.possible && choice.not_yet.is_none()));
}

#[test]
fn a_new_gaming_laptop_is_an_experiment() {
    let view = ordinary_pc("Raptor Lake laptop with a card").view();
    assert_eq!((view.verdict, view.words.unwrap().title.as_str()), (Verdict::Ready, "macOS would be an experiment on this PC"));
    let possible: Vec<_> = view.choices.iter().filter(|c| c.possible).map(|c| (c.id, c.label.as_str())).collect();
    use Release::*;
    assert_eq!(possible, [Sequoia, Sonoma, Ventura, Monterey, BigSur, Tahoe].map(|r| (r, "Experimental")));
    assert_eq!(view.report.drives.len(), 2);
}

#[test]
fn one_bad_drive_says_nothing_about_the_others() {
    let look = |change: &dyn Fn(&mut Detection)| {
        let made_up = ordinary::PCS.iter().find(|pc| pc.name == "Raptor Lake laptop with a card").unwrap();
        let mut found = hackbook_detect::import_sniffer_report(made_up.report().to_string().as_bytes()).unwrap();
        change(&mut found);
        let view = from_detection(found).unwrap().view();
        let row = view.report.parts.iter().find(|p| p.kind == PartKind::Drive).unwrap().clone();
        (view.verdict, row, view.report.drives.len())
    };
    let one = |(verdict, row, count): (_, hackbook_core::report::Part, _), answer| {
        assert_eq!((verdict, row.answer.as_str(), row.tone, count), (Verdict::Ready, answer, Tone::Care, 1));
        assert!(format!("{:?}", row.note).contains("EXAMPLE NVME 1TB"), "{row:?}");
        row.note.title
    };
    let (verdict, row, count) = look(&|d| d.profile.storage.last_mut().unwrap().mode = Mode::SdCard);
    assert!(one((verdict, row, count), "One can't be used").starts_with("macOS can't use"));
    // This one can crash macOS, so Hackbook hides it.
    let (verdict, row, count) = look(&|d| d.profile.drives.last_mut().unwrap().pci = Some(PciId::new(0x1344, 0x5410)));
    assert!(one((verdict, row, count), "One stays hidden").starts_with("Hackbook keeps macOS away"));
    // Only if none is left is the answer no.
    let (verdict, row, count) = look(&|d| d.profile.storage.iter_mut().for_each(|s| s.mode = Mode::SdCard));
    assert_eq!((verdict, row.answer.as_str(), count), (Verdict::Blocked, "No macOS driver", 0));
}

#[test]
fn the_kind_of_pc_is_asked_when_the_scan_does_not_show_it() {
    assert!(!pc(|_| ()).view().asks_shape);
    let unknown = pc(|d| d.profile.form_factor = Fact::default());
    assert!(unknown.view().asks_shape && unknown.with_shape(FormFactor::Unknown).is_err());
    let told = unknown.with_shape(FormFactor::MiniPc).unwrap();
    assert!(!told.view().asks_shape);
    assert_eq!(told.detection.profile.form_factor.value(), Some(&FormFactor::MiniPc));
}

#[test]
fn a_mac_and_a_virtual_pc_get_no_yes() {
    let mac = pc(|d| d.profile.collection.real_mac = Tri::Yes).view();
    assert_eq!((mac.verdict, mac.words.unwrap().title.as_str()), (Verdict::Blocked, "This looks like a Mac"));
    assert!(mac.choices.iter().all(|c| !c.possible));
    let pretend = pc(|d| d.profile.collection.virtual_machine = Some("KVM".into())).view();
    assert_eq!((pretend.verdict, pretend.words.unwrap().title.as_str()), (Verdict::Blocked, "This looks like a virtual computer"));
}

#[test]
fn a_drive_that_is_used_now_says_so() {
    let view = pc(|d| d.profile.drives.iter_mut().for_each(|d| (d.in_use, d.holds_running_os, d.holds_windows) = (Tri::Yes, Tri::No, Tri::No))).view();
    assert!(view.report.drives.iter().all(|d| d.in_use && !d.unsure && !d.running && !d.empty));
}

#[test]
fn warnings_about_the_whole_pc_are_shown() {
    assert!(pc(|_| ()).view().notes.is_empty());
    let view = pc(|d| d.profile.firmware.boot_mode = Fact::measured(hackbook_types::BootMode::Legacy, "test")).view();
    assert_eq!(view.notes.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["Your PC starts in an older mode"]);
}

/// 29 made-up reports of ordinary PCs. Each gets a full page, with a reason if the answer is no.
#[test]
fn ordinary_pcs_get_a_clear_page() {
    for made_up in &ordinary::PCS {
        let found = hackbook_detect::import_sniffer_report(made_up.report().to_string().as_bytes()).unwrap();
        let pc = from_detection(found).unwrap();
        let view = pc.view();
        let text = serde_json::to_string(&view).unwrap();
        assert!(!text.contains("Hackbook has no text"), "{}: {text}", made_up.name);
        assert_ne!(view.words.as_ref().unwrap().title, "macOS can't run on this PC", "{} gets no reason", made_up.name);
        let hopeful = view.choices.iter().any(|c| c.possible && c.not_yet.is_none());
        assert_eq!(hopeful, view.verdict != Verdict::Blocked, "{}", made_up.name);
    }
}

/// Versions that Hackbook can't make files for, whatever its lists say today.
fn held_back(pc: &mut Pc, releases: &[MacRelease], key: &'static str) {
    pc.not_yet = releases.iter().map(|r| (*r, Message::blocker(key))).collect();
}

#[test]
fn a_version_that_hackbook_cannot_make_is_shown_and_not_recommended() {
    let mut pc = pc(|_| ());
    held_back(&mut pc, &[MacRelease::Sequoia], "prepare.graphicsNotReady");
    let view = pc.view();
    let choice = |id| view.choices.iter().find(|c| c.id == id).unwrap();
    let sequoia = choice(Release::Sequoia);
    assert_eq!((sequoia.label.as_str(), sequoia.possible, sequoia.recommended), ("Not in Hackbook yet", true, false));
    assert!(!sequoia.not_yet.as_ref().unwrap().body.is_empty() && sequoia.notes.is_empty());
    let first = &view.choices[0];
    assert!(first.recommended && first.id != Release::Sequoia && first.not_yet.is_none(), "{first:?}");
    assert_eq!(view.verdict, Verdict::Ready);
    let drive = &view.report.drives[0].id;
    assert!(pc.questions(Release::Sequoia, drive).is_err() && pc.questions(first.id, drive).is_ok());
    // The oldest one that can be made counts, not the oldest one that would run.
    held_back(&mut pc, &MacRelease::ALL[..7], "prepare.graphicsNotReady");
    assert_eq!(pc.view().report.graphics.oldest, Some(Release::Sequoia));
}

#[test]
fn a_pc_that_hackbook_cannot_set_up_yet_is_not_called_a_bad_pc() {
    let mut pc = pc(|d| d.profile.firmware.boot_mode = Fact::measured(hackbook_types::BootMode::Legacy, "test"));
    held_back(&mut pc, &MacRelease::ALL, "prepare.graphicsNotReady");
    let view = pc.view();
    assert_eq!((view.verdict, view.report.graphics.oldest), (Verdict::Blocked, None));
    let words = view.words.unwrap();
    assert_eq!(words.title, "Hackbook can't set up this PC yet");
    assert!(words.body.starts_with("Your PC may be fine for macOS.") && words.body.ends_with("newer version of Hackbook later."));
    assert!(view.choices.iter().all(|c| !c.recommended && c.possible == c.not_yet.is_some()));
    assert!(view.report.parts.iter().all(|p| p.note.title != "What you can do"));
    assert_eq!(view.notes.len(), 1);
    // The older way of starting is the reason itself, so it is not told a second time.
    held_back(&mut pc, &MacRelease::ALL, "prepare.oldBiosMode");
    let view = pc.view();
    assert!(view.notes.is_empty() && !view.words.unwrap().body.contains("newer version of Hackbook"));
    // A question that nobody can answer here is not asked.
    held_back(&mut pc, &MacRelease::ALL, "smbios.missing.cores");
    let words = pc.view().words.unwrap();
    assert!(!words.title.contains('?') && words.body.contains("Check the PC again."), "{words:?}");
}

#[test]
fn the_steps_of_the_build_are_asked_before_anybody_chooses() {
    let mut found = desktop();
    found.profile.firmware.boot_mode = Fact::measured(hackbook_types::BootMode::Legacy, "test");
    let pc = from_detection(found).unwrap();
    let view = pc.view();
    // No build works with the old way of starting, whatever the list of downloads has today.
    assert!(view.choices.iter().any(|c| c.possible) && view.choices.iter().all(|c| c.possible == c.not_yet.is_some()));
    assert_eq!((view.verdict, view.report.drives.len()), (Verdict::Blocked, 0));
}

#[test]
fn a_warning_about_a_drive_stands_beside_it() {
    // Two drives at a SATA port that macOS may not know.
    let view = pc(|d| d.profile.drives.iter_mut().for_each(|d| d.bytes = None)).view();
    let [one, two] = view.report.drives.as_slice() else { panic!("{:?}", view.report.drives) };
    let (first, second) = (&one.note.as_ref().unwrap().body, &two.note.as_ref().unwrap().body);
    // Each speaks of its own drive, and the page does not repeat it.
    assert!(first.contains(&one.name) && !first.contains(&two.name), "{first}");
    assert!(second.contains(&two.name) && !second.contains(&one.name), "{second}");
    assert!(view.notes.is_empty());
}

#[test]
fn each_version_has_its_own_notes() {
    let view = pc(|_| ()).view();
    let notes = |id| &view.choices.iter().find(|c| c.id == id).unwrap().notes;
    assert!(notes(Release::Tahoe).iter().any(|n| n.title.contains("stay silent")), "{:?}", notes(Release::Tahoe));
    assert!(notes(Release::Sequoia).iter().all(|n| !n.title.contains("stay silent")));
    // Newer than the recommended one, so it says why it is not first.
    let mut pc = pc(|_| ());
    for verdict in &mut pc.compat.releases {
        let Some(score) = verdict.score.as_mut() else { continue };
        (score.offered, score.safe) = (verdict.release == MacRelease::Ventura, verdict.release != MacRelease::Tahoe);
    }
    let view = pc.view();
    assert!(view.choices.iter().find(|c| c.id == Release::Sequoia).unwrap().notes.iter().any(|n| n.title == "A newer macOS may be possible"));
}

fn fingerprint_reader(id: Option<&str>) -> PeripheralDevice {
    PeripheralDevice {
        key: DeviceKey::imported(91),
        name: "Example reader".into(),
        kind: PeripheralKind::FingerprintReader,
        bus: Bus::Usb,
        id: id.map(|id| HwId::Usb(id.parse().unwrap())),
        subsystem: None,
        pci: None,
        acpi_hid: None,
    }
}

#[test]
fn what_will_not_work_is_told_once_and_only_if_known() {
    let reader = |id: Option<&str>| {
        pc(move |d| d.profile.other = vec![fingerprint_reader(id)])
    };
    let missing = reader(Some("06CB-00BD")).view().missing.unwrap();
    assert_eq!(missing.title, "What will not work");
    assert!(missing.body.starts_with("The fingerprint reader will not work in macOS Sequoia."), "{missing:?}");
    assert_eq!(pc(|_| ()).view().missing, None);
}

/// The README promises that Hackbook says it before the person chooses.
#[test]
fn bluetooth_that_is_an_experiment_is_told_on_the_first_page() {
    let notes = |ids: &'static [(u16, u16)]| {
        let view = pc(move |d| {
            let radio = |(at, (vendor, product)): (u8, &(u16, u16))| BluetoothDevice {
                key: DeviceKey::imported(94 + u16::from(at)),
                name: format!("Example radio {at}"),
                bus: Bus::Usb,
                id: Some(HwId::Usb(UsbId::new(*vendor, *product))),
                removable: Tri::No,
            };
            d.profile.bluetooth = (0..).zip(ids).map(radio).collect();
        })
        .view();
        view.notes.into_iter().filter(|n| n.title.contains("Bluetooth")).collect::<Vec<_>>()
    };
    let told = notes(&[(0x0bda, 0xc822)]);
    assert_eq!(told.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["Bluetooth with Example radio 0 is an experiment"]);
    assert!(told[0].body.contains("a mouse and a keyboard with a cable"), "{told:?}");
    // Nothing to say about a good chip, also beside the other one, and about none.
    assert!(notes(&[(0x8087, 0x0029)]).is_empty() && notes(&[(0x0bda, 0xc822), (0x8087, 0x0029)]).is_empty() && notes(&[]).is_empty());
}

/// In macOS there is nothing to set up: see `no_check`.
#[cfg(not(target_os = "macos"))]
#[test]
fn the_first_page_knows_what_works_on_this_system() {
    let here = hackbook_core::pc::here(true);
    assert_eq!((here.check, here.build, here.note), (true, true, None));
    let here = hackbook_core::pc::here(false);
    assert!(here.check && !here.build && here.note.unwrap().title.contains("only check"));
}

/// The SATA ports are not in the list of those that macOS may not know.
fn known_ports(d: &mut Detection) {
    d.profile.storage[0].id = None;
}

fn adapter(id: Option<(u16, u16)>, kind: NetKind) -> NetworkDevice {
    let mut adapter = desktop().profile.network[0].clone();
    (adapter.key, adapter.name, adapter.kind) = (DeviceKey::imported(92), "Example adapter".into(), kind);
    adapter.id = id.map(|(vendor, device)| HwId::Pci(PciId::new(vendor, device)));
    adapter
}

fn built_in_graphics(d: &mut Detection) {
    let mut gpu = Gpu::new(DeviceKey::imported(90), PciId::new(0x8086, 0x3e92));
    gpu.kind = Fact::measured(GpuKind::Integrated, "test");
    gpu.family = Fact::measured(hackbook_data::HardwareData::bundled().unwrap().gpus.lookup(gpu.id).unwrap().family, "test");
    d.profile.gpus = vec![gpu];
}

fn ordinary_pc(name: &str) -> Pc {
    let made_up = ordinary::PCS.iter().find(|pc| pc.name == name).unwrap();
    from_detection(hackbook_detect::import_sniffer_report(made_up.report().to_string().as_bytes()).unwrap()).unwrap()
}

#[test]
fn the_headline_says_that_all_parts_work_only_if_they_do() {
    const ALL: &str = "Every part in the list should work.";
    let headline = |view: &View| view.words.as_ref().unwrap().body.clone();
    let row = |view: &View, kind| view.report.parts.iter().find(|p| p.kind == kind).unwrap().clone();
    let good = ordinary_pc("Coffee Lake desktop with NVMe").view();
    let quiet = good.report.parts.iter().all(|p| p.tone == Tone::Good || p.model == "Not in this PC") && good.missing.is_none();
    assert_eq!(headline(&good).starts_with(ALL), quiet, "{:?}", good.report.parts);

    // macOS may not see the drives. The row names them.
    let doubt = pc(|_| ()).view();
    let drives = row(&doubt, PartKind::Drive);
    assert_eq!((drives.answer.as_str(), drives.tone), ("Not sure", Tone::Care));
    assert!(drives.note.caution && doubt.report.drives.iter().all(|d| drives.note.body.contains(&d.name)), "{drives:?}");
    assert!(headline(&doubt).starts_with("The drives need attention."), "{}", headline(&doubt));

    // Every part, every drive and what has no row of its own.
    for made_up in &ordinary::PCS {
        let view = ordinary_pc(made_up.name).view();
        let says_all = headline(&view).contains(ALL);
        let doubtful = view.report.parts.iter().any(|p| p.tone != Tone::Good && p.model != "Not in this PC");
        if doubtful || view.missing.is_some() || view.report.drives.iter().any(|d| d.note.is_some()) {
            assert!(!says_all, "{}: {:?}", made_up.name, view.report.parts);
        }
    }
    // Nobody knows the sound chip, so nobody can say that it works.
    let silent = pc(|d| d.profile.audio.clear()).view();
    assert!(headline(&silent).contains("We can't tell yet about the sound."), "{}", headline(&silent));
}

#[test]
fn a_small_drive_or_a_missing_part_changes_the_headline() {
    let view = pc(|d| {
        known_ports(d);
        d.profile.drives[0].bytes = Some(70_000_000_000);
    })
    .view();
    assert!(view.report.drives.iter().any(|d| d.note.is_some()), "{:?}", view.report.drives);
    assert_eq!(view.report.parts[2].tone, Tone::Care);
    assert!(view.words.unwrap().body.starts_with("The drives need attention."));

    let missing = pc(|d| {
        known_ports(d);
        d.profile.other = vec![fingerprint_reader(Some("06CB-00BD"))];
    })
    .view();
    assert_eq!(missing.missing.as_ref().unwrap().names, ["the fingerprint reader"]);
    assert_eq!(missing.words.unwrap().body, "The fingerprint reader will not work. This is a prediction, not a test result.");
}

#[test]
fn a_raid_setting_that_was_seen_is_not_called_fine() {
    let row = |mode| {
        let mut row = pc(|d| {
            known_ports(d);
            let Some(mode) = mode else { return };
            // The scan can't tell how this controller works.
            d.profile.drives.iter_mut().for_each(|d| d.behind_vmd_or_raid = Tri::Unknown);
            d.profile.storage[0].mode = Mode::Other;
            let mut other = d.profile.storage[0].clone();
            (other.key, other.mode) = (DeviceKey::imported(93), mode);
            d.profile.storage.push(other);
        })
        .view();
        row.report.parts.remove(2)
    };
    assert_eq!(row(None).tone, Tone::Good);
    let (open, seen) = (row(Some(Mode::Ahci)), row(Some(Mode::Vmd)));
    assert_eq!((open.answer.as_str(), open.tone, open.note.title.as_str()), ("Not sure", Tone::Care, "One BIOS setting to look at later"));
    assert_eq!((seen.answer.as_str(), seen.tone, seen.note.title.as_str()), ("Not sure", Tone::Care, "A BIOS setting may have to change later"));
    assert!(seen.note.body.contains("EXAMPLE SSD 500") && seen.note.body.contains("EXAMPLE DATA 1TB"));
}

#[test]
fn the_caution_about_a_drive_belongs_to_the_versions_that_it_is_about() {
    let pc = pc(built_in_graphics);
    let view = pc.view();
    for choice in view.choices.iter().filter(|c| c.possible) {
        let shown = choice.drives.values().any(|n| n.title == "macOS may not see a drive");
        assert_eq!(shown, choice.id >= Release::BigSur, "{}", choice.name);
        assert_eq!(choice.notes.iter().any(|n| n.title == "The installer may not show your drive"), shown, "{}", choice.name);
    }
    let sequoia = view.choices.iter().find(|c| c.id == Release::Sequoia).unwrap();
    assert!(sequoia.drives.values().all(|n| n.body.contains("macOS Catalina should see it")), "{:?}", sequoia.drives);
    // This card has no driver in Catalina, so Catalina is no way out.
    let card = crate::pc(|_| ()).view();
    assert!(card.choices.iter().flat_map(|c| c.drives.values()).all(|n| !n.body.contains("Catalina")));
}

#[test]
fn wifi_that_works_only_after_installing_is_told_everywhere() {
    let with = |card| pc(|d| d.profile.network.push(adapter(Some((0x8086, card)), NetKind::WiFi))).view();
    let (view, older) = (with(0x2723), with(0x24fd));
    let of = |view: &View, id| {
        let choice = view.choices.iter().find(|c| c.id == id).unwrap();
        let notes: Vec<_> = choice.notes.iter().map(|n| n.title.as_str()).filter(|t| t.contains("Wi-Fi")).collect();
        (choice.facts.iter().find(|f| f.title == "Wi-Fi").unwrap().answer.clone(), notes.join(", "))
    };
    let wifi = |id| of(&view, id);
    assert_eq!(wifi(Release::Sequoia), ("After installing".into(), "Wi-Fi works only after installing".into()));
    assert_eq!(wifi(Release::Sonoma), ("After installing".into(), "Wi-Fi may not work while installing".into()));
    assert_eq!(wifi(Release::Tahoe), ("After installing".into(), "Wi-Fi works only after installing".into()));
    // Nobody has reported this older card in Tahoe.
    assert_eq!(of(&older, Release::Tahoe), ("Not known".into(), "Wi-Fi may not work".into()));
    let row = &view.report.parts[5];
    assert_eq!((row.answer.as_str(), row.note.title.as_str()), ("After installing", "Wi-Fi works only after installing"));
}

#[test]
fn wifi_without_a_driver_is_a_no_and_the_advice_leads_somewhere() {
    let mut pc = pc(|d| d.profile.network.push(adapter(Some((0x14e4, 0x43a0)), NetKind::WiFi)));
    let wifi = |pc: &Pc| {
        let view = pc.view();
        let choice = view.choices.iter().find(|c| c.id == Release::Sequoia).unwrap();
        let note = choice.notes.iter().find(|n| n.title.contains("Wi-Fi")).unwrap().body.clone();
        (choice.facts.iter().find(|f| f.title == "Wi-Fi").unwrap().answer.clone(), view.report.parts[5].answer.clone(), note)
    };
    let (fact, row, note) = wifi(&pc);
    assert_eq!((fact.as_str(), row.as_str()), ("Will not work", "Will not work"));
    assert!(note.contains("Ventura or older"), "{note}");
    // Now Hackbook can't make any version that has the driver.
    held_back(&mut pc, &MacRelease::ALL[..6], "prepare.graphicsNotReady");
    let (_, _, note) = wifi(&pc);
    assert!(!note.contains("Ventura") && note.contains("network cable"), "{note}");
}

#[test]
fn an_adapter_that_nobody_knows_is_in_this_pc() {
    let view = pc(|d| d.profile.network = vec![adapter(None, NetKind::Unknown)]).view();
    for row in &view.report.parts[4..] {
        assert_eq!((row.model.as_str(), row.answer.as_str(), row.tone), ("Example adapter", "Not known", Tone::Plain), "{row:?}");
    }
    let sequoia = view.choices.iter().find(|c| c.id == Release::Sequoia).unwrap();
    let answers: Vec<_> = sequoia.facts.iter().map(|f| (f.title, f.answer.as_str())).collect();
    assert!(answers.contains(&("Wi-Fi", "Not known")) && answers.contains(&("Internet while installing", "Not known")), "{answers:?}");
    assert!(view.words.unwrap().body.contains("the network cable and Wi-Fi"));
}

#[test]
fn nothing_about_a_version_is_said_if_none_can_be_made() {
    let mut pc = pc(|d| d.profile.network.clear());
    for verdict in &mut pc.compat.releases {
        verdict.problems.push(Message::warning("compat.release.driverPackage").with("gpu", "Example card").with("release", verdict.release));
    }
    let notes = |pc: &Pc| pc.view().report.parts.iter().map(|p| p.note.title.clone()).collect::<Vec<_>>();
    let made = notes(&pc);
    held_back(&mut pc, &MacRelease::ALL, "prepare.graphicsNotReady");
    let held = notes(&pc);
    assert_ne!(made[1], held[1]);
    assert!(!held[1].contains("Example card") && pc.view().report.parts[4].answer != "Adapter needed", "{held:?}");
    assert!(pc.view().limit.is_none() && pc.view().missing.is_none());
}

#[test]
fn the_cores_are_asked_only_if_the_number_matters() {
    // An Intel laptop: the Mac model depends on it. A Ryzen: the changes for macOS do.
    for (name, model) in [("Comet Lake laptop", None), ("Comet Lake laptop", Some(0xa6)), ("Ryzen 7 5800X on Linux", None)] {
        // A saved report does not hold the model number.
        let mut found = ordinary_pc(name).detection;
        if let Some(model) = model {
            found.profile.cpu.signature = Some(CpuSignature { family: 6, model, stepping: 0 });
        }
        let pc = from_detection(found).unwrap();
        let view = pc.view();
        assert!(view.asks_cores && !view.asks_shape, "{name}: {:?}", pc.not_yet);
        if view.verdict == Verdict::Blocked {
            let words = view.words.unwrap();
            assert!(words.body.contains("Tell Hackbook how many it has.") && !words.body.contains("Check the PC again"), "{words:?}");
        }
        // More cores than threads, none, and more than any PC has.
        for wrong in [0, 9_999] {
            assert!(pc.with_cores(wrong).err().is_some_and(|e| e.contains("number of cores")), "{name}");
        }
        let told = pc.with_cores(if name.contains("Comet") { 4 } else { 8 }).unwrap();
        assert!(!told.view().asks_cores, "{name}");
        assert!(told.not_yet.values().all(|m| !m.key.as_str().contains("cores") && m.args.get("fact").is_none()), "{name}: {:?}", told.not_yet);
        assert!(told.not_yet.len() < pc.not_yet.len(), "{name}: {:?}", told.not_yet);
    }
    // The scan has counted them, or nobody needs them.
    assert!(!ordinary_pc("Coffee Lake desktop with SATA").view().asks_cores);
    let mut found = desktop();
    found.profile.cpu.topology.physical_cores = Fact::default();
    found.questions = ordinary_pc("Comet Lake laptop").detection.questions;
    assert!(!from_detection(found).unwrap().view().asks_cores);
}

/// Most wrong answers are the number of threads, and the number goes into the files.
#[test]
fn a_wrong_number_of_cores_is_asked_about_shown_and_changed() {
    let pc = ordinary_pc("Ryzen 7 5800X on Linux");
    assert_eq!((pc.view().cores, pc.doubt_about_cores(8)), (None, None));
    let doubt = pc.doubt_about_cores(16).unwrap();
    assert!(doubt.title.contains("Is 16 ") && doubt.body.contains("says 8 cores"), "{doubt:?}");
    // Without the yes, it is never used.
    assert!(pc.with_cores(16).err().unwrap().contains(&doubt.title));
    // That one is impossible, and a yes does not change it.
    assert!(pc.with_cores(17).err().unwrap().contains("can't have that many") && pc.with_confirmed_cores(17).is_err());

    let row = |pc: &Pc| pc.view().report.parts[0].clone();
    let wrong = pc.with_confirmed_cores(16).unwrap();
    let cores = wrong.view().cores.unwrap();
    assert_eq!((cores.count, cores.text.as_str()), (16, "16 cores, as you told us"));
    assert!(cores.doubt.is_some() && row(&wrong).note.body.contains("You told us that it has 16 cores. The name of this processor says 8 cores."));
    // The answer can be changed from here, and nothing of the first one stays.
    let right = wrong.with_cores(8).unwrap();
    assert_eq!(right.view(), pc.with_cores(8).unwrap().view());
    assert_eq!(right.view().cores.unwrap().doubt, None);
    assert!(row(&right).note.body.ends_with("You told us that it has 8 cores."));

    // No number in the name: the threads tell it.
    let laptop = ordinary_pc("Comet Lake laptop");
    let doubt = laptop.doubt_about_cores(8).unwrap();
    assert!(doubt.body.contains("has 8 threads") && doubt.body.contains("would be 4 cores"), "{doubt:?}");
    assert_eq!(laptop.doubt_about_cores(4), None);
}

/// Monterey and older wait only for the number, but Sequoia has a reason that nobody can solve.
#[test]
fn what_the_person_can_answer_comes_first() {
    let mut found = ordinary_pc("FX desktop").detection;
    found.profile.cpu.topology.physical_cores = Fact::default();
    found.questions = ordinary_pc("Ryzen 7 5800X on Linux").detection.questions;
    let pc = from_detection(found).unwrap();
    let view = pc.view();
    assert!(view.asks_cores && view.verdict == Verdict::Blocked);
    let words = view.words.unwrap();
    assert!(words.body.contains("Tell Hackbook how many it has.") && !words.body.contains("our side"), "{words:?}");
    assert_ne!(pc.with_cores(8).unwrap().view().verdict, Verdict::Blocked);
}

fn only(cable: (u16, u16)) -> impl FnOnce(&mut Detection) {
    move |d| d.profile.network = vec![adapter(Some(cable), NetKind::Ethernet)]
}

/// The driver AppleIGB can lose the connection, and the person needs an adapter before the build.
#[test]
fn an_unstable_network_cable_is_told_before_the_build() {
    let view = pc(only((0x8086, 0x1539))).view();
    let row = &view.report.parts[4];
    assert_eq!((row.answer.as_str(), row.tone), ("May be unstable", Tone::Care));
    assert!(row.note.body.contains("USB network adapter made for Mac"), "{:?}", row.note);
    let sequoia = view.choices.iter().find(|c| c.id == Release::Sequoia).unwrap();
    let internet = sequoia.facts.iter().find(|f| f.title == "Internet while installing").unwrap();
    assert_eq!(internet.answer, "May be unstable");
    assert!(sequoia.notes.iter().any(|n| n.title == "The network cable may lose its connection"));

    let good = pc(only((0x10ec, 0x8168))).view();
    assert_eq!((good.report.parts[4].answer.as_str(), good.report.parts[4].tone), ("Should work", Tone::Good));
}

#[test]
fn limits_of_old_parts_are_told_before_the_build() {
    let view = ordinary_pc("Kaby Lake Pentium desktop").view();
    assert_eq!((view.report.parts[0].answer.as_str(), view.report.parts[0].tone), ("Not sure", Tone::Care));
    assert!(view.words.unwrap().body.contains("attention"));
    let view = ordinary_pc("Haswell laptop").with_cores(2).unwrap().view();
    let sound = &view.report.parts[3];
    assert_eq!((view.verdict, sound.answer.as_str(), sound.tone), (Verdict::Ready, "Not sure", Tone::Care));
    let made = view.choices.iter().find(|c| c.not_yet.is_none() && c.possible).unwrap();
    assert_eq!(made.facts.iter().find(|f| f.title == "Sound").unwrap().answer, "Not sure");
    assert!(made.notes.iter().any(|n| n.title == "Sound may not work on this laptop"));
    assert_eq!(ordinary_pc("Haswell desktop").view().report.parts[3].tone, Tone::Good);
}

/// The headline names a part, so this part is selected, is not green and has the advice.
#[test]
fn a_no_stands_with_the_part_that_it_is_about() {
    let look = |view: View| {
        let focus = &view.report.parts[view.focus];
        assert_eq!(view.verdict, Verdict::Blocked);
        assert_eq!(focus.note.title, "What you can do", "{focus:?}");
        assert_eq!(view.report.parts.iter().filter(|p| p.note.title == "What you can do").count(), 1);
        (focus.kind, focus.answer.clone(), focus.tone)
    };
    // The screen of this laptop is on the card. That is an experiment now.
    let on_card = pc(|d| {
        d.profile.form_factor = Fact::measured(FormFactor::Laptop, "test");
        d.profile.has_internal_panel = Tri::Yes;
        d.profile.monitors.iter_mut().for_each(|m| m.internal_panel = Tri::Yes);
    });
    let view = on_card.view();
    assert_ne!(view.verdict, Verdict::Blocked);
    assert!(view.report.parts[1].model.contains("6600"), "{:?}", view.report.parts[1]);
    assert_ne!(ordinary_pc("First Core i7 desktop").view().verdict, Verdict::Blocked);
    let bad = pc(|d| d.profile.cpu.features.sse4_2 = Tri::No).view();
    assert_eq!(look(bad), (PartKind::Cpu, "Not supported".into(), Tone::Bad));
}

#[test]
fn an_rx_580_with_another_chip_is_explained_on_the_page() {
    let mut card = Gpu::new(DeviceKey::imported(91), PciId::new(0x1002, 0x6fdf));
    card.kind = Fact::measured(GpuKind::Discrete, "test");
    let view = pc(|d| d.profile.gpus = vec![card]).view();
    let words = view.words.unwrap();
    assert!(words.body.contains("sold as RX 580 or RX 590") && words.body.contains("the screen would stay black"), "{words:?}");
    assert!(view.report.parts[view.focus].note.body.contains("If your PC has a slot for a graphics card"));
}

/// "No driver" alone looks like a mistake, because the RX 6600 works.
#[test]
fn a_blocked_card_is_explained_by_its_chip() {
    let words = |id| {
        let mut card = Gpu::new(DeviceKey::imported(91), id);
        card.kind = Fact::measured(GpuKind::Discrete, "test");
        pc(|d| d.profile.gpus = vec![card]).view().words.unwrap().body
    };
    assert!(words(PciId::new(0x1002, 0x7480)).contains("end with the RX 6000 series"));
}

/// Nobody can open the list of versions if Hackbook can't make any.
#[test]
fn no_part_points_to_a_list_that_cannot_be_opened() {
    let card = |id| {
        let mut card = Gpu::new(DeviceKey::imported(91), id);
        card.kind = Fact::measured(GpuKind::Discrete, "test");
        let mut found = desktop();
        found.profile.gpus = vec![card];
        from_detection(found).unwrap()
    };
    let pc = card(PciId::new(0x10de, 0x2503));
    let view = pc.view();
    assert_eq!(view.verdict, Verdict::Blocked);
    let text = serde_json::to_string(&view.report).unwrap();
    assert!(text.contains("has no driver from Apple") && !text.contains("list of versions"), "{text}");
}

#[test]
fn drives_in_raid_mode_are_changed_first() {
    let hidden = |d: &mut Detection| {
        d.profile.drives.clear();
        d.profile.storage.iter_mut().for_each(|c| c.mode = Mode::RaidRst);
    };
    let view = pc(hidden).view();
    assert_eq!((view.verdict, view.report.parts[view.focus].kind), (Verdict::Blocked, PartKind::Drive));
    let note = &view.report.parts[view.focus].note;
    assert!(note.body.contains("set the SATA mode to AHCI") && !note.body.contains("guide"), "{note:?}");
    let seen = pc(|d| {
        d.profile.drives.iter_mut().for_each(|drive| (drive.behind_vmd_or_raid, drive.bytes, drive.model) = (Tri::Yes, None, String::new()));
        d.profile.storage.iter_mut().for_each(|c| c.mode = Mode::RaidRst);
    });
    let view = seen.view();
    assert_eq!((view.verdict, view.report.parts[2].answer.as_str()), (Verdict::Blocked, "Change first"));
}

#[test]
fn the_shape_and_the_cores_can_be_told_in_any_order() {
    let mut found = ordinary_pc("Comet Lake laptop").detection;
    found.profile.form_factor = Fact::default();
    let mut shape = found.questions[0].clone();
    shape.code = QuestionCode::FormFactor;
    found.questions.push(shape);
    let pc = from_detection(found).unwrap();
    let first = pc.with_cores(4).unwrap().with_shape(FormFactor::Laptop).unwrap();
    let second = pc.with_shape(FormFactor::Laptop).unwrap().with_cores(4).unwrap();
    assert_eq!(first.view(), second.view());
    assert_eq!(first.not_yet, second.not_yet);
    assert!(!first.view().asks_cores && !first.view().asks_shape);
}

/// It is told only where Hackbook can't make one: see the test beside `no_stick`.
#[cfg(not(target_os = "macos"))]
#[test]
fn nobody_is_told_that_the_stick_is_missing_where_hackbook_makes_it() {
    let here = hackbook_core::pc::here(true).limit;
    assert_eq!(here, None);
    assert_eq!(pc(|_| ()).view().limit, here);
    assert_eq!(hackbook_core::pc::here(false).limit, None);
    // The sample PCs show the step with the stick everywhere.
    assert_eq!(View::from(hackbook_core::sample::ready()).limit, None);
}

const CARD: &str = "pci:0000:01:00.0";

/// The built-in graphics of the processor, and a card.
fn two_graphics(id: PciId, name: &'static str) -> impl Fn(&mut Detection) {
    move |d| {
        // The card sits where the Radeon was, and the built-in graphics are where they always are.
        let place = d.profile.pci.iter().find(|one| one.key.as_str() == CARD).unwrap().key.clone();
        let mut intel = d.profile.pci.iter().find(|one| one.key.as_str() == "pci:0000:00:14.0").unwrap().clone();
        intel = serde_json::from_str(&serde_json::to_string(&intel).unwrap().replace("00:14.0", "00:02.0").replace("Pci(0x14,", "Pci(0x2,").replace("[20,0]", "[2,0]").replace("8086-A36D", "8086-3E92")).unwrap();
        built_in_graphics(d);
        d.profile.gpus[0].key = intel.key.clone();
        d.profile.pci.push(intel);
        let mut card = Gpu::new(place, id);
        card.kind = Fact::measured(GpuKind::Discrete, "test");
        card.family = Fact::measured(hackbook_data::HardwareData::bundled().unwrap().gpus.lookup(card.id).unwrap().family, "test");
        card.name = name.into();
        d.profile.gpus.push(card);
    }
}

/// Both can show macOS, so the person chooses.
#[test]
fn the_person_chooses_between_two_graphics() {
    let (inside, card, two) = ("pci:0000:00:02.0", CARD, two_graphics(PciId::new(0x10de, 0x2503), "GeForce RTX 3060"));
    let first = pc(two);
    let view = first.view();
    let now = |view: &View| view.displays.iter().filter(|one| one.now).map(|one| one.id.clone()).collect::<Vec<_>>();
    assert_eq!(view.displays.iter().map(|one| one.id.clone()).collect::<Vec<_>>(), [inside, card]);
    assert_eq!(now(&view), [inside], "what Apple has a driver for comes first");
    assert!(view.displays.iter().all(|one| one.text.starts_with("For macOS ")));

    let second = first.with_display(card).unwrap();
    assert_eq!(now(&second.view()), [card]);
    // The other choice stays, so the person can go back.
    assert_eq!(second.view().displays.len(), 2);
    assert!(!second.opened);
    let mut opened = second;
    opened.opened = true;
    assert!(opened.with_display(card).unwrap().opened);
    assert!(first.with_display("nobody").is_err());
    // One graphics chip is no choice.
    assert!(pc(built_in_graphics).view().displays.is_empty());
}

/// Our driver for it is only a test, so the other graphics show macOS. The reason is not a built-in screen that a desktop
/// doesn't have, and graphics without a name leave no hole in the sentence.
#[test]
fn a_card_with_a_test_driver_gets_the_true_reason() {
    let view = pc(two_graphics(PciId::new(0x1002, 0x73df), "AMD Radeon RX 6700 XT")).view();
    let missing = view.missing.unwrap();
    assert_eq!(missing.off, ["the AMD Radeon RX 6700 XT"]);
    assert!(missing.body.contains("because macOS uses the other graphics for the screen."), "{}", missing.body);
    assert!(!missing.body.contains("built-in screen"));
}
