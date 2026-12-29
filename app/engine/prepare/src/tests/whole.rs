//! From a checked PC to a finished folder, for three kinds of PC.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use hackbook_config::check::referenced_files;
use hackbook_config::plist;
use hackbook_config::schema::{Node, OcConfig};
use hackbook_config::variants::VariantId;
use hackbook_types::*;

use super::world::*;
use crate::*;

fn files_below(folder: &Path, prefix: &str, found: &mut BTreeSet<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().into_string().unwrap());
        if entry.file_type().unwrap().is_dir() {
            files_below(&entry.path(), &format!("{name}/"), found);
        } else {
            found.insert(name);
        }
    }
}

fn config(bytes: &[u8]) -> OcConfig {
    OcConfig::from_value(&plist::read(bytes).unwrap(), "").unwrap()
}

/// The private values as text, and in the other forms in which they could leak.
fn secrets(pc: &TestPc) -> Vec<String> {
    let identity = pc.identity();
    let rom = identity.rom();
    let hex = |separator: &str| rom.map(|byte| format!("{byte:02X}")).join(separator);
    let own = [identity.serial(), identity.board_serial(), identity.uuid()].map(str::to_owned);
    own.into_iter().chain([hex(""), hex(":"), hex(", "), format!("{rom:?}")]).collect()
}

fn has_secret(text: &str, secrets: &[String]) -> bool {
    let text = text.to_uppercase();
    secrets.iter().any(|secret| text.contains(&secret.to_uppercase()))
}

#[test]
fn a_drive_that_crashes_macos_is_hidden_in_the_finished_folder() {
    let net = Net::new();
    let prepared = TestPc::with_a_crashing_drive(false).plan_as(&net, &Run::quiet()).unwrap_or_else(|error| panic!("{:?}", error.details()));
    let hides = |table: &[u8]| [&b"RP05PXSX"[..], b"_DSM", b"class-code"].iter().all(|part| table.windows(part.len()).any(|at| at == *part));
    assert_eq!(prepared.plan().tables.iter().filter(|table| hides(&table.bytes)).count(), 1);
    // The maker's own method gets another name, and other systems still use it.
    let own = TestPc::with_a_crashing_drive(true).plan_as(&net, &Run::quiet()).unwrap_or_else(|error| panic!("{:?}", error.details()));
    let table = own.plan().tables.iter().find(|table| hides(&table.bytes)).unwrap();
    assert!(table.bytes.windows(4).any(|part| part == b"XDSM"));
}

/// macOS doesn't give out the tables, so the repair for a PC that wakes up by itself is in the files before anybody needs it.
#[test]
fn the_repair_for_sleep_waits_in_the_finished_folder() {
    const TABLE: &str = "EFI/OC/ACPI/SSDT-PRW.aml";
    let net = Net::new();
    let build = |pc: &TestPc| {
        let prepared = pc.plan_as(&net, &Run::quiet()).unwrap_or_else(|error| panic!("{:?}", error.details()));
        let result = net.build(&prepared, &Run::quiet()).unwrap_or_else(|stopped| panic!("{:?}", stopped.error.details()));
        let settings = config(&fs::read(result.build.folder.join(BuildPlan::CONFIG_PATH)).unwrap());
        let table = fs::read(result.build.folder.join(TABLE)).ok();
        let offered = prepared.summary().variants.iter().any(|variant| variant.id == VariantId::StayAsleep);
        (settings, table, offered)
    };
    let named = |settings: &OcConfig| {
        let tables = settings.ACPI.Add.iter().filter(|table| table.Path == "SSDT-PRW.aml").map(|table| table.Enabled);
        let patches = settings.ACPI.Patch.iter().filter(|patch| patch.Find.windows(4).any(|part| part == b"GPRW"));
        (tables.collect::<Vec<_>>(), patches.map(|patch| patch.Enabled).collect::<Vec<_>>())
    };
    let mut pc = TestPc::intel_desktop();
    let (usual, table, offered) = build(&pc);
    assert_eq!((named(&usual), table, offered), ((vec![], vec![]), None, false), "nothing wakes this one");

    pc.tables = super::firmware::intel_desktop_that_wakes();
    let (waits, prepared, offered) = build(&pc);
    assert_eq!((named(&waits), offered), ((vec![false], vec![false]), true));
    // Nothing else is another one because of it.
    let mut same = waits.clone();
    same.ACPI = usual.ACPI.clone();
    assert!(same == usual);
    assert_eq!(waits.ACPI.Add.iter().filter(|table| table.Enabled).collect::<Vec<_>>(), usual.ACPI.Add.iter().collect::<Vec<_>>());

    pc.extras.variants = vec![VariantId::StayAsleep];
    let (asked, table, offered) = build(&pc);
    assert_eq!((named(&asked), offered), ((vec![true], vec![true]), false));
    assert!(table.is_some() && table == prepared, "it is the same table");
}

#[test]
fn three_pcs_get_a_finished_folder() {
    for (name, pc) in TestPc::all() {
        let net = Net::new();
        let (run, events) = watched();
        let prepared = pc.plan_as(&net, &run).unwrap_or_else(|error| panic!("{name}: {:?}", error.details()));
        assert!(net.target.is_empty(), "a plan writes nothing");
        let secrets = secrets(&pc);
        let result = net.build(&prepared, &run);
        let result = result.unwrap_or_else(|stopped| panic!("{name}: {stopped:?} {:?}", stopped.error.details()));

        // Every file that the finished settings name is there, with exactly this spelling.
        let mut there = BTreeSet::new();
        files_below(&result.build.folder, "", &mut there);
        let bytes = fs::read(result.build.folder.join(BuildPlan::CONFIG_PATH)).unwrap();
        let named = referenced_files(&config(&bytes));
        assert!(named.len() > 10, "{name}: {named:?}");
        for file in &named {
            assert!(there.contains(&format!("EFI/OC/{file}")), "{name}: {file} is missing");
        }
        for file in ["EFI/BOOT/BOOTx64.efi", "EFI/OC/OpenCore.efi", "START HERE.html", "Licences/OpenCore.txt"] {
            assert!(there.contains(file), "{name}: {file} is missing");
        }
        // OpenCore's own start program is not in its menu. No line break and no space, or OpenCore ignores it.
        assert_eq!(fs::read(result.build.folder.join("EFI/BOOT/.contentVisibility")).unwrap(), b"Disabled");
        let entry = fs::read_to_string(result.build.folder.join("com.apple.recovery.boot/.contentDetails")).unwrap();
        assert_eq!(entry, "Install macOS Sonoma");
        assert_eq!(bytes, *prepared.plan().config.expose());
        assert_eq!(result.build.info.components.keys().cloned().collect::<BTreeSet<_>>(), prepared.components());
        assert!(net.is_tidy(), "{name}");
        // Our own tables are in it, so the next scan can tell that it ran through OpenCore.
        assert!(!prepared.plan().tables.is_empty(), "{name}");

        // The numbers are in the file, and nowhere else.
        assert!(has_secret(&String::from_utf8(bytes).unwrap(), &secrets[..3]), "{name}");
        let events = events.lock().unwrap();
        let json = serde_json::to_string(&*events).unwrap();
        for text in [format!("{prepared:?}"), format!("{result:?}"), format!("{events:?}"), json] {
            assert!(!has_secret(&text, &secrets), "{name}");
        }
        let home = net.target.0.to_str().unwrap();
        assert!(!format!("{events:?}").contains(home), "{name}: a path in the progress");
        check_events(name, &events);
    }
}

fn check_events(name: &str, events: &[StepEvent]) {
    // Each step starts, never goes back, and ends once.
    let mut finished = BTreeSet::new();
    let mut last: Option<&StepEvent> = None;
    for event in events {
        assert!(!finished.contains(&event.step) || event.step == Step::Choices || event.step == Step::MacModel
            || event.step == Step::Download, "{name}: {event:?}");
        if let Some(last) = last.filter(|last| last.step == event.step && last.state == StepState::Running) {
            assert!(event.done >= last.done, "{name}: {last:?} {event:?}");
        } else {
            assert_eq!(event.state, StepState::Running, "{name}: {event:?}");
        }
        assert!(event.total.is_none_or(|total| event.done <= total), "{name}: {event:?}");
        if event.state == StepState::Done {
            finished.insert(event.step);
        }
        last = Some(event);
    }
    let mut expected: BTreeSet<Step> = Step::ALL.into();
    if name != "amd" {
        expected.remove(&Step::AmdPatches);
    }
    assert_eq!(finished, expected, "{name}");
}

#[test]
fn planning_twice_gives_the_same_bytes() {
    for (name, pc) in TestPc::all() {
        let net = Net::new();
        let (first, second) = (pc.plan(&net).unwrap(), pc.plan(&net).unwrap());
        assert_eq!(first.plan(), second.plan(), "{name}");
        assert_eq!(first.summary(), second.summary(), "{name}");
        // The order of the lists of the scan does not matter.
        let mut other = pc;
        other.profile.pci.reverse();
        let third = other.plan(&net).unwrap();
        assert_eq!(first.plan(), third.plan(), "{name}");
    }
}

#[test]
fn the_plans_fit_the_pcs() {
    let net = Net::new();
    let plan = |pc: &TestPc| pc.plan(&net).unwrap();
    let kexts = |prepared: &Prepared| -> Vec<String> {
        prepared.plan().kexts.iter().map(|kext| kext.id.to_string()).collect()
    };
    let has = |prepared: &Prepared, id: &str| kexts(prepared).iter().any(|own| own == id);

    let intel = plan(&TestPc::intel_desktop());
    assert!(["Lilu", "VirtualSMC", "WhateverGreen", "RealtekRTL8111"].iter().all(|id| has(&intel, id)));
    assert!(!has(&intel, "VoodooPS2Controller") && intel.plan().other_components.is_empty());

    let amd = plan(&TestPc::amd_desktop());
    assert_eq!(amd.plan().other_components, [ComponentId::from_static("amd-vanilla")].into());
    // The patches hold the six real cores.
    let patches = config(amd.plan().config.expose()).Kernel.Patch;
    assert!(patches.iter().any(|patch| patch.Replace.0 == [0xba, 6, 0, 0, 0]));

    let laptop = plan(&TestPc::ice_lake_laptop());
    assert!(has(&laptop, "VoodooPS2Controller"));

    // An Aquantia card brings its own patches, on both kinds of processor.
    for (mut pc, others) in [(TestPc::intel_desktop(), 1), (TestPc::amd_desktop(), 2)] {
        pc.network(7, NetKind::Ethernet, "1D6A-07B1");
        let with_card = plan(&pc);
        let names = &with_card.plan().other_components;
        assert!(names.len() == others && names.contains(&ComponentId::from_static("aquantia-patches")));
        let config = config(with_card.plan().config.expose());
        assert_eq!(config.Kernel.Patch.iter().filter(|patch| patch.Identifier.ends_with("Aqtion") && patch.Enabled).count(), 9);
        assert!(!with_card.summary().notices.iter().any(|notice| notice.key.as_str() == "config.networkNeedsVtd"));
    }
    assert!(laptop.plan().tables.iter().any(|table| table.file_name.as_str().contains("PNLF")));
}

#[test]
fn a_second_build_needs_no_network() {
    let (pc, net) = (TestPc::intel_desktop(), Net::new());
    let prepared = pc.plan(&net).unwrap();
    let first = net.build(&prepared, &Run::quiet()).unwrap();
    let requests = net.requests();
    let second = net.build(&prepared, &Run::quiet()).unwrap();
    assert_eq!(net.requests(), requests);
    assert_eq!(first.build.info.tree, second.build.info.tree);
    assert_ne!(first.build.folder, second.build.folder);
}

#[test]
fn a_finished_mac_gets_no_installer() {
    let (mut pc, net) = (TestPc::intel_desktop(), Net::new());
    pc.build = BuildProfile::Daily;
    pc.papers.guide = None;
    let result = net.build(&pc.plan(&net).unwrap(), &Run::quiet()).unwrap();
    assert!(!result.build.folder.join("com.apple.recovery.boot").exists());
}

/// The file of this driver has networks inside that nobody asked for.
#[test]
fn example_networks_do_not_get_on_the_stick() {
    let (mut pc, net) = (TestPc::ice_lake_laptop(), Net::new());
    pc.network(4, NetKind::WiFi, "8086-34F0");
    pc.extras.kexts.add.insert(KextId::from_static("itlwm"));
    let prepared = pc.plan(&net).unwrap();
    assert!(prepared.plan().kexts.iter().any(|kext| kext.id.as_str() == "itlwm"), "{:?}", prepared.plan().kexts);
    let result = net.build(&prepared, &Run::quiet()).unwrap();
    let kext = result.build.folder.join("EFI/OC/Kexts/itlwm.kext/Contents");
    let plist = fs::read_to_string(kext.join("Info.plist")).unwrap();
    assert!(plist.contains("WiFiConfig") && !plist.contains("EXAMPLE NETWORK"), "{plist}");
    assert!(kext.join("MacOS/itlwm").is_file());
    assert!(result.build.info.components.keys().any(|id| id.as_str() == "itlwm"), "the version is recorded");
}

/// Another program changes the file after it was unpacked. The part that we write ourselves
/// must not carry that into the folder, and the build can't notice it any more.
#[test]
fn a_change_after_unpacking_does_not_get_on_the_stick() {
    use hackbook_build::BuildError;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let (mut pc, net) = (TestPc::ice_lake_laptop(), Net::new());
    pc.network(4, NetKind::WiFi, "8086-34F0");
    pc.extras.kexts.add.insert(KextId::from_static("itlwm"));
    let prepared = pc.plan(&net).unwrap();
    for (step, state) in [
        (Step::CheckDownloads, StepState::Running),
        (Step::CheckDownloads, StepState::Done),
        (Step::BuildStart, StepState::Done),
    ] {
        let (unpacked, changed) = (net.data.0.join("unpacked"), Arc::new(AtomicBool::new(false)));
        let seen = Arc::clone(&changed);
        let run = Run::new("test", move |event| {
            if (event.step, event.state) == (step, state) {
                let own = fs::read_dir(&unpacked).unwrap().next().unwrap().unwrap().path();
                let file = own.join("itlwm/itlwm.kext/Contents/Info.plist");
                let text = fs::read_to_string(&file).unwrap();
                assert!(text.contains("0x34F08086"));
                fs::write(&file, text.replace("0x34F08086", "0xDEADBEEF")).unwrap();
                seen.store(true, Ordering::Relaxed);
            }
        });
        let result = net.build(&prepared, &run);
        assert!(changed.load(Ordering::Relaxed), "{step:?} {state:?}");
        if (step, state) == (Step::CheckDownloads, StepState::Running) {
            let damaged = PrepareError::Build(BuildError::DamagedPart(ComponentId::from_static("itlwm")));
            assert_eq!(result.unwrap_err().error, damaged);
            assert!(net.target.is_empty());
        } else {
            // We had read it by then, and what we read was right.
            let plist = result.unwrap().build.folder.join("EFI/OC/Kexts/itlwm.kext/Contents/Info.plist");
            assert!(fs::read_to_string(plist).unwrap().contains("0x34F08086"), "{step:?} {state:?}");
        }
    }
}

#[test]
fn the_menu_with_pictures_has_our_look_and_no_download() {
    let (mut pc, net) = (TestPc::intel_desktop(), Net::new());
    pc.extras.settings.menu = hackbook_config::StartMenu::Pictures;
    let prepared = pc.plan(&net).unwrap();
    let resources: Vec<_> = prepared.plan().files.iter().filter(|file| file.kind == FileKind::Resource).collect();
    assert_eq!(resources.len(), hackbook_menu::files().count());
    assert!(resources.iter().all(|file| matches!(file.source, FileSource::Generated(_))));
    let folder = net.build(&prepared, &Run::quiet()).unwrap().build.folder;
    for (name, bytes) in hackbook_menu::files() {
        assert!(fs::read(folder.join("EFI/OC").join(&name)).unwrap() == bytes, "{name}");
    }
    let config = fs::read_to_string(folder.join("EFI/OC/config.plist")).unwrap();
    assert!(config.contains("<key>PickerVariant</key>\n\t\t\t<string>Hackbook</string>"), "{config}");
    // The installer has the number of its macOS in the menu. Another look takes the picture without a number.
    assert_eq!(fs::read(folder.join("com.apple.recovery.boot/.contentFlavour")).unwrap(), b"AppleRecv14:AppleRecv");
}

#[test]
fn linux_in_the_menu_brings_its_files() {
    let (mut pc, net) = (TestPc::intel_desktop(), Net::new());
    let mut other = pc.profile.drives[0].clone();
    other.key = DeviceKey::child(&pc.profile.storage[0].key, ChildKind::Drive, 1);
    (other.holds_linux, other.has_start_area, other.controller) = (Tri::Yes, Tri::Yes, None);
    pc.profile.drives.push(other);
    let prepared = pc.plan(&net).unwrap();
    let folder = net.build(&prepared, &Run::quiet()).unwrap().build.folder.join("EFI/OC/Tools");
    assert!(folder.join(hackbook_config::SHELL).is_file());
    assert_eq!(fs::read(folder.join(hackbook_config::LINUX.0)).unwrap(), hackbook_config::LINUX.1);
}

/// The name that the menu looks for is the name of a picture that is there.
#[test]
fn the_installer_of_every_macos_has_a_picture() {
    let there: Vec<String> = hackbook_menu::files().map(|(name, _)| name).collect();
    for release in MacRelease::ALL {
        for name in crate::plan::installer_pictures(release).split(':') {
            assert!(there.contains(&format!("Resources/Image/Hackbook/Ext{name}.icns")), "{release}: {name}");
        }
    }
}

/// Every part of OpenCore comes from the variant that writes logs, or from the other one.
#[test]
fn start_logs_decide_which_opencore_it_is() {
    let (mut pc, net) = (TestPc::intel_desktop(), Net::new());
    for (logs, id) in [(hackbook_config::StartLogs::On, "opencore-debug"), (hackbook_config::StartLogs::Off, "opencore")] {
        pc.extras.settings.logs = logs;
        let prepared = pc.plan(&net).unwrap();
        let used: Vec<String> = prepared.plan.components().iter().map(ToString::to_string).filter(|id| id.starts_with("opencore")).collect();
        assert_eq!(used, [id]);
        let result = net.build(&prepared, &Run::quiet()).unwrap();
        let bytes = fs::read(result.build.folder.join("EFI/OC/OpenCore.efi")).unwrap();
        assert_eq!(bytes.ends_with(b" with logs"), id == "opencore-debug");
        let config = fs::read_to_string(result.build.folder.join("EFI/OC/config.plist")).unwrap();
        assert_eq!(config.contains("<key>Target</key>\n\t\t\t<integer>67</integer>"), id == "opencore-debug", "{config}");
    }
}

/// The map of the USB ports is a kext that we write ourselves.
#[test]
fn the_usb_map_of_the_user_gets_into_the_folder() {
    use hackbook_kexts::{ControllerMatch, UsbMap, UsbMapController, UsbMapPort, UsbPlug};
    let (mut pc, net) = (TestPc::intel_desktop(), Net::new());
    let port = |index| UsbMapPort { index, speed: UsbSpeed::High, plug: UsbPlug::TypeAUsb2, used_in_check: true };
    let matcher = ControllerMatch::PciId { id: "8086-A2AF".parse().unwrap(), subsystem: None };
    let controller = UsbMapController { matcher, xhci: true, ports: vec![port(1), port(2)] };
    pc.extras.usb_map = Some(UsbMap { controllers: vec![controller], ..UsbMap::default() });
    let result = net.build(&pc.plan(&net).unwrap(), &Run::quiet()).unwrap();
    assert!(result.build.folder.join("EFI/OC/Kexts/HackbookUSB.kext/Contents/Info.plist").is_file());
}

/// One try after the other, as the app does it: the settings, the plan of the drivers and the
/// next tries always speak of the same sound layout.
#[test]
fn the_sound_layouts_can_be_tried_one_after_the_other() {
    use hackbook_config::variants::VariantId as V;
    let (mut pc, net) = (TestPc::intel_desktop(), Net::new());
    let layouts = |prepared: &Prepared| -> Vec<u16> {
        let sound = |variant: &hackbook_config::variants::Variant| if let V::SoundLayout(layout) = variant.id { Some(layout) } else { None };
        prepared.summary().variants.iter().filter_map(sound).collect()
    };
    let in_use = |prepared: &Prepared| {
        let layout = prepared.summary().kexts.audio.as_ref().unwrap().layout;
        let shown = format!("{:02X}{:02X}0000", layout & 255, layout >> 8);
        let setting = prepared.summary().settings.iter().find(|decision| decision.key_path.ends_with("/layout-id")).unwrap();
        assert!(setting.value.contains(&shown), "{} is not {layout}", setting.value);
        layout
    };
    let first = pc.plan(&net).unwrap();
    let (usual, others) = (in_use(&first), layouts(&first));
    assert!(others.len() > 2 && !others.contains(&usual));

    // The new one replaces the one before, also if the app keeps both in its list. Everything
    // else that helped stays.
    pc.extras.variants = vec![V::FlipVirtualMap];
    for layout in &others[..3] {
        pc.extras.variants.push(V::SoundLayout(*layout));
        let next = pc.plan(&net).unwrap();
        assert_eq!(in_use(&next), *layout);
        let left = layouts(&next);
        assert!(!left.contains(layout) && left.contains(&usual) && left.len() == others.len(), "{left:?}");
        assert!(!next.summary().variants.iter().any(|variant| variant.id == V::FlipVirtualMap));
    }
    // From the advanced settings, and then a try.
    pc.extras.kexts.audio_layout = Some(others[1]);
    pc.extras.variants = vec![];
    assert_eq!(in_use(&pc.plan(&net).unwrap()), others[1]);
    pc.extras.variants = vec![V::SoundLayout(others[1])];
    assert_eq!(in_use(&pc.plan(&net).unwrap()), others[1]);
    pc.extras.variants = vec![V::SoundLayout(usual)];
    assert_eq!(in_use(&pc.plan(&net).unwrap()), usual);
    // One of another PC.
    pc.extras.variants = vec![V::SoundLayout(65_000)];
    assert_eq!(pc.plan(&net).unwrap_err().user_error().message.key.as_str(), "prepare.variantDoesNotFit");
}
