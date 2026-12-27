//! The interrupts that the timer needs for sound on older laptops (06, 3.12), and Surface PCs.

use hackbook_types::*;

use super::fixtures::*;
use crate::aml::writer::*;

/// A range of ports and one interrupt item.
fn owns(own: &[u8; 4], id: &str, port: u8, interrupts: u16) -> Vec<u8> {
    let [low, high] = interrupts.to_le_bytes();
    let resources = buffer(&[0x47, 1, port, 0, port, 0, 1, 2, 0x22, low, high, 0x79, 0]);
    device(*own, join([hid(id), name(*b"_CRS", resources)]))
}

fn neighbours() -> Vec<Vec<u8>> {
    vec![
        owns(b"IPIC", "PNP0000", 0x20, 1 << 2),
        owns(b"RTC_", "PNP0B00", 0x70, 1 << 8),
        owns(b"TIMR", "PNP0100", 0x40, 1),
        // The keyboard keeps its interrupt, and another device the same one as the clock.
        owns(b"PS2K", "PNP0303", 0x60, 1 << 1),
        owns(b"FAN_", "PNP0C0B", 0x50, 1 << 8),
    ]
}

fn timer(extra: Vec<u8>) -> Vec<u8> {
    let memory = [0x86, 9, 0, 1, 0x00, 0x10, 0xD0, 0xFE, 0x00, 0x04, 0, 0, 0x79, 0];
    let answer = method(*b"_CRS", 0, give(b"BUF0".to_vec()));
    device(*b"HPET", join([hid("PNP0103"), name(*b"BUF0", buffer(&memory)), answer, extra]))
}

fn laptop(members: Vec<Vec<u8>>) -> TestPc {
    TestPc::laptop(CpuCodename::HaswellUlt, pci0([lpcb(members)]))
}

/// The tables as macOS and Windows see them.
fn patched(pc: &TestPc, plan: &AcpiPlan) -> Vec<u8> {
    let mut tables = [crate::table::Table::read(&pc.tables[0].0).unwrap()];
    plan.patches.iter().for_each(|patch| crate::simulate::apply(patch, &mut tables));
    tables[0].bytes.to_vec()
}

#[test]
fn the_timer_gets_the_interrupts_of_its_neighbours() {
    let status = method(*b"_STA", 0, give(int(0)));
    let pc = laptop(neighbours().into_iter().chain([timer(status), controller(None)]).collect());
    let plan = pc.plan();
    assert!(!plan.is_blocked(), "{:?}", plan.results);
    assert_eq!((outcome(&plan, "06.3.12"), notice(&plan, "06.3.12")), (AcpiOutcome::Generated, None));
    let ours = bytes(&plan, "HPET");
    // Interrupts 0, 8 and 11, at the address that the firmware gives.
    assert!(contains(ours, &[0x22, 0x01, 0x09, 0x86, 9, 0, 1, 0x00, 0x10, 0xD0, 0xFE, 0x00, 0x04, 0, 0, 0x79, 0]));
    assert!(contains(ours, b"HPETXCRS") && contains(ours, b"HPETXSTA"));

    let after = patched(&pc, &plan);
    let item = |port: u8, low: u8, high: u8| contains(&after, &[port, 0, 1, 2, 0x22, low, high, 0x79]);
    assert!(item(0x20, 0, 0) && item(0x70, 0, 0) && item(0x40, 0, 0), "all three gave up theirs");
    assert!(item(0x60, 2, 0) && item(0x50, 0, 1), "the others keep theirs");
    let changed = plan.patches.iter().filter(|patch| patch.comment.starts_with("Interrupts of")).count();
    assert_eq!(changed, 3);
}

/// Seen on laptops of ASUS and Acer: the status is a number and stands right beside the resources.
#[test]
fn status_and_resources_of_the_timer_can_stand_side_by_side() {
    let status = || name(*b"_STA", int(15));
    let resources = || name(*b"_CRS", buffer(&[0x86, 9, 0, 1, 0x00, 0x10, 0xD0, 0xFE, 0x00, 0x04, 0, 0, 0x79, 0]));
    for members in [[status(), resources()], [resources(), status()]] {
        let [first, second] = members;
        let pc = laptop(neighbours().into_iter().chain([device(*b"HPET", join([hid("PNP0103"), first, second]))]).collect());
        let plan = pc.plan();
        assert_eq!((outcome(&plan, "06.3.12"), notice(&plan, "06.3.12")), (AcpiOutcome::Generated, None));
        let after = patched(&pc, &plan);
        assert!(contains(&after, b"XCRS") && contains(&after, b"XSTA"));
    }
}

#[test]
fn a_laptop_without_a_timer_gets_one_for_macos() {
    let plan = laptop(neighbours()).plan();
    assert_eq!(outcome(&plan, "06.3.12"), AcpiOutcome::Generated);
    assert!(contains(bytes(&plan, "HPET"), &[0x22, 0x01, 0x09, 0x86, 9, 0, 1, 0x00, 0x00, 0xD0, 0xFE]));
}

/// Half a correction helps nobody, so the user hears about it and nothing changes.
#[test]
fn what_is_not_certain_stays_as_it_is() {
    let by_code = device(*b"RTC_", join([hid("PNP0B00"), method(*b"_CRS", 0, give(buffer(&[0x22, 0, 1, 0x79, 0])))]));
    let two = vec![timer(Vec::new()), device(*b"HPE2", hid("PNP0103"))];
    let maybe = when(int(1), name(*b"_STA", int(0)));
    for members in [vec![by_code, timer(Vec::new())], two, vec![timer(maybe)]] {
        let plan = laptop(members).plan();
        assert_eq!(notice(&plan, "06.3.12"), Some("acpi.oldLaptopSound"));
        assert!(!files(&plan).contains(&"HPET") && !plan.is_blocked());
    }
}

/// The final check knows the difference between taking an interrupt away and giving one.
#[test]
fn only_these_interrupts_can_be_taken() {
    use crate::rules::interrupts::{interrupt_items, without_taken};
    assert_eq!(without_taken([0x22, 0xFF, 0xFF, 0x79]), [0x22, 0xFA, 0xF6, 0x79]);
    assert_eq!(interrupt_items(&[0x47, 1, 0x22, 0, 0x22, 0, 1, 2, 0x22, 0, 1, 0x79, 0]), [8]);
    assert_eq!(interrupt_items(&[0x86, 9, 0, 1, 0x22, 0, 1, 0, 0, 0, 0, 0, 0x22, 1, 0, 0x79, 0]), [12]);
    for damaged in [&[0x22, 0][..], &[0x86, 9], &[0x86, 0xFF, 0xFF, 0], &[0x79, 0, 0x22, 0, 1], &[]] {
        assert_eq!(interrupt_items(damaged), [0; 0]);
    }
}

#[test]
fn a_surface_gets_what_its_driver_looks_for() {
    let surface = |extra| {
        let mut pc = TestPc::laptop(CpuCodename::IceLakeU, pci0([lpcb([clock(), controller(None)]), extra]));
        pc.profile.board.system_manufacturer = Some("Microsoft Corporation".into());
        pc.profile.board.system_model = Some("Surface Laptop 3".into());
        pc.igpu(GpuFamily::IceLake)
    };
    let plan = surface(Vec::new()).plan();
    assert!(files(&plan).contains(&"SURFACE") && !files(&plan).contains(&"ALS0"), "{:?}", files(&plan));
    let ours = bytes(&plan, "SURFACE");
    assert!([b"XPSR", b"XALI", b"BAT0", b"IPTS"].iter().all(|name| contains(ours, &name[..])));
    // The firmware has the controller already.
    let plan = surface(device(*b"HECI", adr(0x16_0004))).plan();
    assert!(!contains(bytes(&plan, "SURFACE"), b"IPTS"));
    // On any other laptop there is nothing of this.
    let other = TestPc::laptop(CpuCodename::IceLakeU, pci0([lpcb([clock(), controller(None)])])).plan();
    assert!(!files(&other).contains(&"SURFACE") && outcome(&other, "06.R5.15") == AcpiOutcome::NotNeeded);
}
