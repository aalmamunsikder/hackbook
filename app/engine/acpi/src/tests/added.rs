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
    let plan = crate::stay_asleep(&pc.tables).unwrap();
    assert_eq!((plan.tables.len(), plan.patches.len()), (1, 1));
    // OpenCore has renamed it already, so there is nothing left to do.
    let mut changed = loaded(&pc.tables);
    plan.patches.iter().for_each(|patch| apply(patch, &mut changed));
    let changed: Vec<_> = changed.iter().map(|table| crate::RawTable(table.bytes.clone())).collect();
    assert!(crate::stay_asleep(&changed).is_none());
    assert!(crate::stay_asleep(&TestPc::desktop(CpuCodename::CoffeeLakeS, pci0([lpcb([clock()])])).tables).is_none());
    assert!(crate::stay_asleep(&[]).is_none());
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
