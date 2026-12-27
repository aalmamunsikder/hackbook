//! The rules that came later: the second graphics chip, brightness on old laptops, the small bus,
//! clocks of HP and sensors of Lenovo.

use hackbook_types::*;

use super::compare::loaded;
use super::fixtures::*;
use crate::aml::writer::*;
use crate::simulate::apply;
use AcpiOutcome::*;

const POWER: &str = "06.R5.19";
const PANEL: &str = "06.R5.6";
const KEYS: &str = "06.R5.6.keys";
const SENSOR: &str = "06.R5.7";

/// A laptop with a second graphics chip that macOS does not use.
fn two_chips(members: Vec<u8>) -> TestPc {
    let chip = device(*b"PEG0", join([adr(0x1_0000), device(*b"PEGP", join([adr(0), members]))]));
    let mut pc = TestPc::laptop(CpuCodename::KabyLakeR, pci0([lpcb([clock()]), device(*b"GFX0", adr(0x2_0000)), chip]))
        .igpu(GpuFamily::KabyLake);
    let mut function = function("0000:01:00.0", 0x10DE, 0x1C8D, 0x03_0200);
    function.acpi = Some(AcpiLocation { path: "\\_SB.PCI0.PEG0".parse().unwrap(), below: vec![(0, 0)] });
    let mut gpu = Gpu::new(function.key.clone(), function.id);
    gpu.kind = Fact::measured(GpuKind::Discrete, "test");
    pc.resolved.gpu.roles.insert(gpu.key.clone(), GpuRole::Disabled);
    pc.profile.gpus.push(gpu);
    pc.with(function)
}

fn does(own: [u8; 4], arguments: u8) -> Vec<u8> {
    method(own, arguments, if arguments == 0 { vec![0xA3] } else { give(int(0)) })
}

#[test]
fn unused_graphics_of_a_laptop_lose_their_power() {
    let plan = two_chips(does(*b"_OFF", 0)).plan();
    assert_eq!((outcome(&plan, POWER), result(&plan, POWER).evidence), (Generated, Evidence::ReferenceOnly));
    assert_eq!(plan.hints.powered_off.iter().cloned().collect::<Vec<_>>(), [key("0000:01:00.0")]);
    assert!(contains(bytes(&plan, "DGPU"), b"PEGP_OFF") && !contains(bytes(&plan, "DGPU"), b"_PS3"));
    // `_OFF` is the better way if there are both.
    let plan = two_chips(join([does(*b"_PS3", 0), does(*b"_OFF", 0)])).plan();
    assert!(!contains(bytes(&plan, "DGPU"), b"_PS3"));
    let plan = two_chips(join([does(*b"_PS3", 0), does(*b"_DSM", 4)])).plan();
    let table = bytes(&plan, "DGPU");
    let place = |part: &[u8]| table.windows(part.len()).position(|bytes| bytes == part).unwrap();
    assert!(place(b"PEGP_DSM") < place(b"PEGP_PS3"));
    // Nothing to call, or a method that wants something from us.
    for members in [Vec::new(), does(*b"_OFF", 1), when(int(1), does(*b"_OFF", 0))] {
        let plan = two_chips(members).plan();
        assert_eq!((outcome(&plan, POWER), plan.hints.powered_off.len()), (NotNeeded, 0));
    }
}

#[test]
fn graphics_in_use_or_of_a_desktop_keep_their_power() {
    let mut used = two_chips(does(*b"_OFF", 0));
    used.resolved.gpu.roles.insert(key("0000:01:00.0"), GpuRole::Secondary);
    assert_eq!(outcome(&used.plan(), POWER), NotNeeded);
    let mut desktop = two_chips(does(*b"_OFF", 0));
    desktop.profile.form_factor = Fact::measured(FormFactor::Desktop, "test");
    assert_eq!(outcome(&desktop.plan(), POWER), NotNeeded);
}

fn old_laptop(more: Vec<u8>, members: Vec<u8>) -> TestPc {
    let gpu = device(*b"GFX0", join([adr(0x2_0000), members]));
    TestPc::laptop(CpuCodename::IvyBridge, join([more, pci0([lpcb([clock()]), gpu])])).igpu(GpuFamily::IvyBridge)
}

#[test]
fn an_old_panel_gets_the_steps_that_macos_counts() {
    let plan = old_laptop(Vec::new(), Vec::new()).plan();
    let table = bytes(&plan, "PNLF");
    assert!(contains(table, b"HKPC\x02\x00\x0A\x14"));
    // From bit 0x80 on, 32 bits.
    assert!(contains(table, b"HKPC\x03\x00\x40\x08HKBR\x20"));
    // 0x48254 bytes are 0x2412A0 bits, and 0xC8254 - 0x48258 bytes are 0x3FFFE0.
    assert!(contains(table, b"HKMM\x03\x00\xC0\x2A\x41\x02HKLV\x20\x00\xC0\xFE\xFF\x03HKMX\x20"));
    // Newer ones have no need for it.
    let mut newer = old_laptop(Vec::new(), Vec::new());
    newer.profile.gpus[0].family = Fact::measured(GpuFamily::Haswell, "test");
    assert!(!contains(bytes(&newer.plan(), "PNLF"), b"_INI"));
    // The names are taken: the panel still works, only not as well.
    let plan = old_laptop(Vec::new(), name(*b"HKPC", int(1))).plan();
    assert!(!contains(bytes(&plan, "PNLF"), b"_INI"));
    assert_eq!(notice(&plan, PANEL), Some("acpi.brightnessLimited"));
}

#[test]
fn brightness_of_the_firmware_makes_room_for_ours() {
    let plan = old_laptop(Vec::new(), device(*b"PNLF", name(*b"_HID", text("TEST")))).plan();
    assert_eq!((outcome(&plan, PANEL), plan.patches.len()), (Generated, 1), "{:?}", plan.results);
    assert_eq!((&plan.patches[0].find.0[..], &plan.patches[0].replace.0[..]), (&b"PNLF"[..], &b"XNLF"[..]));
    // The letters stand in a text as well.
    let plan = old_laptop(name(*b"ABCD", text("PNLF")), device(*b"PNLF", Vec::new())).plan();
    assert_eq!((outcome(&plan, PANEL), plan.patches.len()), (SkippedOptional, 0));
}

#[test]
fn brightness_keys_are_reported() {
    let changed = |value: Vec<u8>| {
        let pc = old_laptop(name(*b"NBCF", value), Vec::new());
        let plan = pc.plan();
        let mut tables = loaded(&pc.tables);
        plan.patches.iter().for_each(|patch| apply(patch, &mut tables));
        (outcome(&plan, KEYS), plan.patches.len(), tables[0].bytes[36..43].to_vec())
    };
    assert_eq!(changed(int(0)), (Generated, 1, b"\x08NBCF\x01\x10".to_vec()));
    assert_eq!(changed(vec![0x0A, 0x00]), (Generated, 1, b"\x08NBCF\x0A\x01".to_vec()));
    assert_eq!(changed(int(1)), (NotNeeded, 0, b"\x08NBCF\x01\x10".to_vec()));
}

#[test]
fn a_light_sensor_that_is_off_does_not_count() {
    let with = |status: Vec<u8>| {
        let sensor = device(*b"ALSD", join([name(*b"_HID", text("ACPI0008")), status]));
        old_laptop(switch(), sensor).plan()
    };
    assert_eq!(outcome(&with(Vec::new()), SENSOR), AlreadyPresent);
    let off = with(constant_status(0));
    assert!(contains(bytes(&off, "ALS0"), b"smc-als") && off.patches.is_empty());
    let unclear = with(status_by_switch(1));
    assert!(contains(bytes(&unclear, "ALS0"), b"ALSDXSTA") && unclear.patches.len() == 1);
}

#[test]
fn an_older_pc_gets_usb_power_if_its_mac_asks_for_it() {
    let has = |codename, model: Option<&str>| {
        let mut pc = TestPc::desktop(codename, pci0([lpcb([clock()])]));
        pc.model = model.map(|model| model.parse().unwrap());
        files(&pc.plan()).contains(&"USBX")
    };
    use CpuCodename::{Haswell, KabyLake};
    assert_eq!([has(Haswell, None), has(Haswell, Some("iMac15,1")), has(Haswell, Some("MacPro7,1"))], [false, false, true]);
    assert_eq!([has(KabyLake, None), has(KabyLake, Some("iMac18,3")), has(KabyLake, Some("iMac14,4"))], [true, true, false]);
    assert!(has(Haswell, Some("iMacPro1,1")) && !has(Haswell, Some("MacPro6,1")));
}

#[test]
fn the_small_bus_gets_its_device() {
    let with = |members: Vec<u8>| {
        let bus = device(*b"SBUS", join([adr(0x1F_0004), members]));
        let pc = TestPc::desktop(CpuCodename::Skylake, pci0([lpcb([clock()]), bus]));
        pc.with(function("0000:00:1f.4", 0x8086, 0xA123, 0x0C_0500)).plan()
    };
    let plan = with(Vec::new());
    assert!(contains(bytes(&plan, "BUS0"), b"_SB_PCI0SBUS") && contains(bytes(&plan, "BUS0"), b"smbus"));
    assert_eq!(outcome(&with(device(*b"BUS0", adr(0))), "06.R5.16"), AlreadyPresent);
    assert_eq!(outcome(&with(device(*b"BLA0", adr(0))), "06.R5.16"), AlreadyPresent);
    let without = TestPc::desktop(CpuCodename::Skylake, pci0([lpcb([clock()])])).plan();
    assert_eq!(outcome(&without, "06.R5.16"), NotNeeded);
}

/// The drivers for touchpads on this bus want nothing of ours there.
#[test]
fn a_touchpad_keeps_the_small_bus_for_itself() {
    let with = |codename, hid: &str, transport, smbus_capable| {
        let bus = device(*b"SBUS", adr(0x1F_0004));
        let mut pc = TestPc::laptop(codename, pci0([lpcb([clock()]), bus])).with(function("0000:00:1f.4", 0x8086, 0x9D23, 0x0C_0500));
        pc.profile.input.push(InputDevice {
            key: DeviceKey::numbered(ChildKind::Input, 0),
            name: "Example touchpad".into(),
            kind: InputKind::Touchpad,
            transport,
            acpi_hid: Some(hid.into()),
            id: None,
            acpi_path: None,
            internal: Tri::Yes,
            smbus_capable,
        });
        outcome(&pc.plan(), "06.R5.16")
    };
    use CpuCodename::{KabyLakeR, HaswellUlt};
    // T480, a T440s that gets the driver only if somebody asks, an HP, and one by ELAN.
    assert_eq!(with(KabyLakeR, "LEN0071", Bus::Ps2, Tri::Unknown), NotNeeded);
    assert_eq!(with(HaswellUlt, "LEN0039", Bus::Ps2, Tri::Unknown), NotNeeded);
    assert_eq!(with(KabyLakeR, "SYN3052", Bus::Ps2, Tri::Yes), NotNeeded);
    assert_eq!(with(KabyLakeR, "ELAN001D", Bus::Ps2, Tri::Yes), NotNeeded);
    // All others as before.
    assert_eq!(with(KabyLakeR, "SYN3052", Bus::Ps2, Tri::No), Generated);
    assert_eq!(with(KabyLakeR, "SYNA2B33", Bus::I2c, Tri::No), Generated);
    assert_eq!(with(KabyLakeR, "ETD0001", Bus::Ps2, Tri::Unknown), Generated);
}

/// Each of the two works alone with interrupts, but one of them can stay dead beside the other.
#[test]
fn two_touch_devices_are_polled() {
    let gpio = |status: Vec<Vec<u8>>| {
        let line = name(*b"_CRS", buffer(&[0x8C, 0x20, 0x00, 0x01, 0x00, 0x01, 0x00, 0x79, 0x00]));
        let touch = status.into_iter().zip([*b"TPD0", *b"TPL1"]).map(|(status, own)| device(own, join([hid("PNP0C50"), line.clone(), status])));
        let body = [lpcb([clock()]), device(*b"GPI0", hid("INT0001"))].into_iter().chain(touch);
        let hints = TestPc::laptop(CpuCodename::KabyLakeR, join([switch(), pci0(body)])).plan().hints;
        (hints.gpio_trackpad_ready, hints.gpio_trackpad_shared)
    };
    assert_eq!(gpio(vec![Vec::new()]), (Tri::Yes, false));
    assert_eq!(gpio(vec![Vec::new(), Vec::new()]), (Tri::Unknown, true));
    // Perhaps there, and certainly not.
    assert_eq!(gpio(vec![Vec::new(), status_by_switch(1)]), (Tri::Unknown, true));
    assert_eq!(gpio(vec![Vec::new(), constant_status(0)]), (Tri::Yes, false));
}

#[test]
fn a_clock_of_hp_keeps_its_settings() {
    let resources = [0x47, 1, 0x70, 0, 0x70, 0, 1, 8, 0x22, 0, 1, 0x79, 0];
    let body = pci0([lpcb([device(*b"RTC_", join([hid("PNP0B00"), name(*b"_CRS", buffer(&resources))]))])]);
    let pc = |maker: &str, codename| TestPc::desktop(codename, body.clone()).board(maker);
    let hp = pc("HP", CpuCodename::CoffeeLakeS);
    let plan = hp.plan();
    assert_eq!((outcome(&plan, "06.R5.17"), plan.patches.len()), (Generated, 1), "{:?}", plan.results);
    let mut tables = loaded(&hp.tables);
    apply(&plan.patches[0], &mut tables);
    assert!(contains(&tables[0].bytes, &[0x47, 1, 0x70, 0, 0x70, 0, 1, 2, 0x22]));
    for other in [pc("HPE", CpuCodename::CoffeeLakeS), pc("Dell", CpuCodename::CoffeeLakeS)] {
        assert_eq!((outcome(&other.plan(), "06.R5.17"), other.plan().patches.len()), (NotNeeded, 0));
    }
}

#[test]
fn sensors_of_a_yoga_answer() {
    let with = |code: Vec<u8>| {
        let real = scope(&p("\\_TZ"), method(*b"WQBI", 1, give(int(5))));
        let broken = scope(&p("\\_SB"), device(*b"WMIS", method(*b"WQBI", 1, code)));
        TestPc::laptop(CpuCodename::KabyLakeR, join([real, broken, pci0([lpcb([clock()])])])).plan()
    };
    let call = || [path(&p("\\_TZ.WQBI")), vec![arg(0)]].concat();
    let plan = with(call());
    assert_eq!((outcome(&plan, "06.R5.18"), plan.patches.len()), (Generated, 1), "{:?}", plan.results);
    assert!(contains(bytes(&plan, "WMIS"), b"\xA4\x5C\x2E_TZ_WQBI\x68"));
    assert_eq!(outcome(&with(give(call())), "06.R5.18"), NotNeeded);
}

const WAKE: &str = "06.R5.20";
const HUB: &str = "06.R5.11";

/// `GPRW` answers with its own arguments, as in the tables of many mainboards.
fn wakes(name: [u8; 4]) -> Vec<u8> {
    method(name, 2, give(package(vec![int(1), int(4)])))
}

#[test]
fn a_pc_that_wakes_up_at_once_can_stay_asleep() {
    let body = join([wakes(*b"GPRW"), wakes(*b"UPRW"), pci0([lpcb([clock()])])]);
    let mut pc = TestPc::desktop(CpuCodename::CoffeeLakeS, body);
    let plan = pc.plan();
    assert_eq!((outcome(&plan, WAKE), plan.hints.can_stay_asleep), (NotNeeded, true), "nobody has asked");
    pc.asked.stay_asleep = true;
    let plan = pc.plan();
    assert_eq!((outcome(&plan, WAKE), plan.hints.can_stay_asleep), (Generated, true));
    let table = bytes(&plan, "PRW");
    for name in [b"GPRW", b"UPRW", b"XPRW", b"YPRW"] {
        assert!(contains(table, name));
    }
    let mut tables = loaded(&pc.tables);
    plan.patches.iter().for_each(|patch| apply(patch, &mut tables));
    assert!(contains(&tables[0].bytes, b"XPRW") && !contains(&tables[0].bytes, b"GPRW"));
}

/// Some firmware has a switch in its memory instead.
#[test]
fn a_switch_of_the_firmware_is_turned_off() {
    let memory = join([area(*b"GNVS", 0, int(0x8000_0000), int(0x100)), words(*b"GNVS", &[(0x10, *b"USWE")])]);
    let mut pc = TestPc::laptop(CpuCodename::CoffeeLakeH, join([memory, pci0([lpcb([clock()])])]));
    pc.asked.stay_asleep = true;
    let plan = pc.plan();
    assert_eq!(outcome(&plan, WAKE), Generated);
    let table = bytes(&plan, "PRW");
    assert!(contains(table, b"USWE") && !contains(table, b"WOLE") && !contains(table, b"XPRW"));
}

#[test]
fn a_pc_without_such_events_gets_no_offer() {
    for body in [pci0([lpcb([clock()])]), join([method(*b"GPRW", 1, give(int(0))), pci0([lpcb([clock()])])])] {
        let mut pc = TestPc::desktop(CpuCodename::CoffeeLakeS, body);
        assert!(!pc.plan().hints.can_stay_asleep);
        pc.asked.stay_asleep = true;
        let plan = pc.plan();
        assert_eq!((outcome(&plan, WAKE), plan.hints.can_stay_asleep), (NotNeeded, false));
    }
}

#[test]
fn any_usb_hub_can_be_hidden_on_request() {
    let hub = device(*b"RHUB", adr(0));
    let body = pci0([lpcb([clock()]), device(*b"XHC_", join([adr(0x14_0000), hub]))]);
    let mut pc = TestPc::desktop(CpuCodename::CoffeeLakeS, body).with(function("0000:00:14.0", 0x8086, 0xA36D, 0x0C_0330));
    let plan = pc.plan();
    assert_eq!((outcome(&plan, HUB), plan.hints.can_hide_hub, plan.hints.rhub_disabled), (NotNeeded, true, false));
    pc.asked.usb_hub_off = true;
    let plan = pc.plan();
    assert_eq!((outcome(&plan, HUB), plan.hints.can_hide_hub, plan.hints.rhub_disabled), (Generated, true, true));
}

/// Startup files that are finished: only this one change, from the tables of the running macOS.
#[test]
fn a_finished_pc_can_stay_asleep_too() {
    let pc = TestPc::desktop(CpuCodename::CoffeeLakeS, join([wakes(*b"GPRW"), pci0([lpcb([clock()])])]));
    let plan = crate::stay_asleep(&pc.tables).unwrap().unwrap();
    assert_eq!((plan.tables.len(), plan.patches.len()), (1, 1));
    // OpenCore has renamed it already, so there is nothing left to do.
    let mut changed = loaded(&pc.tables);
    plan.patches.iter().for_each(|patch| apply(patch, &mut changed));
    let changed: Vec<_> = changed.iter().map(|table| crate::RawTable(table.bytes.clone())).collect();
    assert_eq!(crate::stay_asleep(&changed), Ok(None));
    assert_eq!(crate::stay_asleep(&TestPc::desktop(CpuCodename::CoffeeLakeS, pci0([lpcb([clock()])])).tables), Ok(None));
    // Nobody has read any tables, so nobody can say what is in them.
    assert_eq!(crate::stay_asleep(&[]), Err(crate::NotRead::Missing));
    assert_eq!(crate::stay_asleep(&[ssdt("Cpu", wakes(*b"GPRW"))]), Err(crate::NotRead::Missing));
    // There are tables, and a build refuses them too.
    let cut = crate::RawTable(pc.tables[0].0[..40].to_vec());
    let second = dsdt(wakes(*b"UPRW"));
    for tables in [vec![cut], vec![pc.tables[0].clone(), second]] {
        assert_eq!(crate::stay_asleep(&tables), Err(crate::NotRead::Damaged));
        let pc = TestPc { tables, ..TestPc::desktop(CpuCodename::CoffeeLakeS, Vec::new()) };
        assert!(pc.plan().is_blocked());
    }
}

/// What waits in the files and is switched on later is the same repair as the one of a build for a person who asked.
#[test]
fn the_repair_for_sleep_waits_until_somebody_needs_it() {
    let memory = join([area(*b"GNVS", 0, int(0x8000_0000), int(0x100)), words(*b"GNVS", &[(0x10, *b"USWE")])]);
    let both = || join([wakes(*b"GPRW"), wakes(*b"UPRW"), pci0([lpcb([clock()])])]);
    for (body, patches) in [(both(), 2), (join([memory, pci0([lpcb([clock()])])]), 0)] {
        let mut pc = TestPc::desktop(CpuCodename::CoffeeLakeS, body);
        let plan = pc.plan();
        let repair = plan.waiting.clone().unwrap();
        assert_eq!((repair.table.file_name.as_str(), repair.patches.len()), ("SSDT-PRW.aml", patches));
        // It is not in use, and nothing else knows about it.
        assert!(plan.tables.iter().all(|table| table.file_name != repair.table.file_name));
        assert!(plan.patches.iter().all(|patch| !repair.patches.iter().any(|own| own.find == patch.find)));
        assert!(repair.table.comment.contains("wakes up by itself") && repair.patches.iter().all(|patch| patch.comment.contains(" to ") && patch.comment.ends_with("only together with SSDT-PRW.aml")));

        pc.asked.stay_asleep = true;
        let asked = pc.plan();
        assert_eq!(asked.waiting, None);
        assert_eq!(bytes(&asked, "PRW"), &repair.table.bytes.0[..]);
        let others: Vec<_> = asked.tables.iter().filter(|table| table.file_name != repair.table.file_name).collect();
        assert!(others.iter().all(|table| plan.tables.contains(table)));
        let changes = |patches: &[AcpiPatch]| {
            let mut tables = loaded(&pc.tables);
            patches.iter().for_each(|patch| apply(patch, &mut tables));
            tables.into_iter().map(|table| table.bytes).collect::<Vec<_>>()
        };
        assert_eq!(changes(&asked.patches), changes(&[&plan.patches[..], &repair.patches].concat()));
    }
}

#[test]
fn nothing_waits_where_it_is_not_needed_or_not_sure() {
    // No events, or a method that is another one.
    for body in [pci0([lpcb([clock()])]), join([method(*b"GPRW", 1, give(int(0))), pci0([lpcb([clock()])])])] {
        assert_eq!(TestPc::desktop(CpuCodename::CoffeeLakeS, body).plan().waiting, None);
    }
    // The new name is taken, so there is no safe change. The build goes on all the same.
    let taken = join([wakes(*b"UPRW"), method(*b"YPRW", 1, give(int(0))), pci0([lpcb([clock()])])]);
    let plan = TestPc::desktop(CpuCodename::CoffeeLakeS, taken).plan();
    assert!(!plan.is_blocked() && plan.waiting.is_none() && !plan.tables.is_empty());
    // A plan that is refused.
    let mut pc = TestPc::desktop(CpuCodename::CoffeeLakeS, join([wakes(*b"GPRW"), pci0([lpcb([clock()])])]));
    pc.profile.started_through_opencore = Tri::Yes;
    let plan = pc.plan();
    assert!(plan.is_blocked() && plan.waiting.is_none() && !plan.hints.can_stay_asleep);
}

const NETWORK: &str = "06.R5.26";

#[test]
fn a_pretended_network_port_has_the_address_of_the_mac() {
    let mut pc = TestPc::laptop(CpuCodename::IceLakeU, pci0([lpcb([clock()])]));
    let plan = pc.plan();
    assert_eq!((outcome(&plan, NETWORK), plan.hints.pretend_network), (NotNeeded, false));
    pc.pretend_network = Some([0x02, 0x4B, 0xA1, 0x00, 0xFF, 0x7E]);
    let plan = pc.plan();
    assert_eq!((outcome(&plan, NETWORK), plan.hints.pretend_network), (Generated, true));
    let table = bytes(&plan, "NETWORK");
    assert!(contains(table, b"NULE0000") && contains(table, &[0x02, 0x4B, 0xA1, 0x00, 0xFF, 0x7E]));
    // Only macOS sees it.
    assert!(contains(table, b"Darwin"));
    // Something of the PC has our name already.
    let mut taken = TestPc::laptop(CpuCodename::IceLakeU, join([pci0([lpcb([clock()])]), scope(&crate::aml::Path(vec![*b"_SB_"]), device(*b"HKNE", adr(0)))]));
    taken.pretend_network = pc.pretend_network;
    assert!(!taken.plan().hints.pretend_network);
}
