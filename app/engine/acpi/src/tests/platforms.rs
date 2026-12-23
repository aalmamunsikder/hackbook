//! One made-up PC for each row of 06, section 8.1. It shows which tables come out.
//! It does not show that macOS starts: no real PC was used.

use hackbook_types::*;

use super::fixtures::*;
use crate::aml::writer::*;

fn desktop(codename: CpuCodename, clocks: Vec<Vec<u8>>, extra: Vec<u8>) -> TestPc {
    let members = pci0([lpcb(clocks.into_iter().chain([controller(None)]))]);
    TestPc::desktop(codename, join([switch(), extra, members]))
}

fn laptop(codename: CpuCodename, family: GpuFamily) -> TestPc {
    let hub = device(*b"RHUB", adr(0));
    let touch = device(*b"TPD0", join([name(*b"_HID", text("TEST0001")), name(*b"_CID", eisa("PNP0C50"))]));
    let ask = method(*b"ASK1", 0, asks_for("Windows 2015"));
    let fields = region(*b"ECOR", 3, 0, &[(*b"BATT", 16)]);
    let members = [
        lpcb([clock(), controller(None), fields]),
        device(*b"GFX0", adr(0x2_0000)),
        device(*b"XHC_", join([adr(0x14_0000), hub])),
        touch,
        ask,
    ];
    TestPc::laptop(codename, join([processors(4), pci0(members)])).igpu(family)
}

fn check(pc: &TestPc, expected: &[&str]) -> AcpiPlan {
    let plan = pc.plan();
    let cpu = pc.profile.cpu.codename.or_unknown();
    assert!(!plan.is_blocked(), "{cpu:?}: {:?}", plan.results);
    assert_eq!(files(&plan), expected, "{cpu:?}");
    assert_eq!(plan.quirks, AcpiQuirks::default());
    // Nothing was tested, so nothing may say so.
    assert!(plan.results.iter().all(|result| result.evidence < Evidence::HardwareTested));
    plan
}

#[test]
fn desktops_with_intel_processors() {
    use CpuCodename::*;
    for codename in [Haswell, Broadwell] {
        check(&desktop(codename, vec![clock()], processors(4)), &["EC", "PLUG"]);
    }
    for codename in [Skylake, KabyLake] {
        check(&desktop(codename, vec![clock()], processors(4)), &["EC", "USBX", "PLUG"]);
    }
    let coffee = desktop(CoffeeLakeS, two_clocks(), processors(4)).bridge(0xA305);
    check(&coffee, &["EC", "USBX", "PLUG", "AWAC", "PMC"]);
    let no_clock = desktop(CoffeeLakeS, vec![], processors(4)).bridge(0xA305);
    check(&no_clock, &["EC", "USBX", "PLUG", "RTC0", "PMC"]);
    let comet = desktop(CometLakeS, two_clocks(), processors(4)).chipset(ChipsetClass::Intel400).board("MSI");
    check(&comet, &["EC", "USBX", "PLUG", "AWAC"]);
    for codename in [AlderLakeS, RaptorLakeS] {
        check(&desktop(codename, two_clocks(), processor_devices(8)), &["EC", "USBX", "PLUG-ALT", "AWAC"]);
    }
}

#[test]
fn old_desktops_lose_two_firmware_tables() {
    let old = desktop(CpuCodename::SandyBridge, vec![clock()], processors(4))
        .with(function("0000:00:16.0", 0x8086, 0x1E3A, 0x07_8000))
        .with_table(ssdt("CpuPm", scope(&p("\\_SB"), name(*b"AAAA", int(1)))))
        .with_table(ssdt("Cpu0Ist", scope(&p("\\_SB"), name(*b"BBBB", int(1)))))
        .target(MacRelease::HighSierra);
    assert_eq!(check(&old, &["EC", "IMEI"]).deletes.len(), 2);
    assert!(check(&desktop(CpuCodename::IvyBridge, vec![clock()], processors(4)), &["EC"]).deletes.is_empty());
}

#[test]
fn desktops_with_amd_processors() {
    let at_amd_place = |clocks: Vec<Vec<u8>>, extra| {
        let bridge = device(*b"SBRG", join([adr(0x14_0003)].into_iter().chain(clocks)));
        let pc = TestPc::desktop(CpuCodename::Vermeer, join([extra, pci0([bridge])]));
        pc.with(function("0000:00:14.3", 0x1022, 0x790E, 0x06_0100))
    };
    let plan = check(&at_amd_place(vec![clock()], processors(8)), &["EC", "USBX"]);
    assert_eq!(plan.hints.lpc, Some("\\_SB.PCI0.SBRG".parse().unwrap()));
    check(&at_amd_place(vec![], processors(8)), &["EC", "USBX", "RTC0"]);
    // B550 and A520 describe their processors as devices.
    check(&at_amd_place(vec![clock()], processor_devices(8)), &["EC", "USBX", "PLUG-ALT"]);
}

#[test]
fn laptops() {
    use CpuCodename as C;
    let haswell = laptop(C::HaswellUlt, GpuFamily::Haswell);
    let plan = check(&haswell, &["EC", "PLUG", "PNLF", "ALS0", "XOSI"]);
    assert_eq!(notice(&plan, "06.3.12"), Some("acpi.oldLaptopSound"));
    assert_eq!((plan.hints.ec_has_wide_fields, plan.hints.i2c_hid_devices.len()), (Tri::Yes, 1));
    assert_eq!(plan.hints.igpu, Some("\\_SB.PCI0.GFX0".parse().unwrap()));

    // The first two generations of Core laptops need the same correction, their desktops don't.
    for codename in [C::Clarksfield, C::Arrandale] {
        let plan = TestPc::laptop(codename, Vec::new()).plan();
        assert_eq!(notice(&plan, "06.3.12"), Some("acpi.oldLaptopSound"), "{codename:?}");
    }
    assert_eq!(notice(&TestPc::desktop(C::Clarkdale, Vec::new()).plan(), "06.3.12"), None);
    assert_eq!(notice(&TestPc::laptop(C::KabyLakeR, Vec::new()).plan(), "06.3.12"), None);

    let newer = ["EC", "USBX", "PLUG", "PNLF", "ALS0", "XOSI"];
    check(&laptop(C::KabyLakeR, GpuFamily::KabyLake), &newer);
    check(&laptop(C::WhiskeyLakeU, GpuFamily::CoffeeLake).bridge(0x9D84), &newer);
    let coffee = laptop(C::CoffeeLakeH, GpuFamily::CoffeeLake).bridge(0xA30D);
    check(&coffee, &["EC", "USBX", "PLUG", "PMC", "PNLF", "ALS0", "XOSI"]);
    let ice = laptop(C::IceLakeU, GpuFamily::IceLake);
    let plan = check(&ice, &["EC", "USBX", "PLUG", "PNLF", "ALS0", "XOSI", "USBRHUB"]);
    assert!(plan.hints.rhub_disabled);

    let old = laptop(C::IvyBridge, GpuFamily::IvyBridge);
    let plan = check(&old, &["EC", "PNLF", "ALS0", "XOSI"]);
    assert_eq!(notice(&plan, "06.R5.6"), Some("acpi.brightnessLimited"));
}

#[test]
fn every_release_gets_a_plan_and_older_ones_are_stricter() {
    for release in MacRelease::ALL {
        let pc = desktop(CpuCodename::CoffeeLakeS, two_clocks(), processors(4)).bridge(0xA305).target(release);
        check(&pc, &["EC", "USBX", "PLUG", "AWAC", "PMC"]);
        let without = desktop(CpuCodename::CoffeeLakeS, two_clocks(), vec![]).bridge(0xA305).target(release);
        assert_eq!(without.plan().is_blocked(), release <= MacRelease::Monterey, "{release}");
    }
}

#[test]
fn platforms_that_need_more_are_refused() {
    let notice_for = |codename| notice(&desktop(codename, vec![clock()], processors(4)).plan(), "06.8.1").map(str::to_owned);
    assert_eq!(notice_for(CpuCodename::SkylakeX).as_deref(), Some("acpi.highEndDesktop"));
    assert_eq!(notice_for(CpuCodename::Unknown).as_deref(), Some("acpi.processorNotKnown"));
}
