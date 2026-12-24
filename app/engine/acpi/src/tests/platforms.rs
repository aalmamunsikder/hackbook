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
    let plan = check(&haswell, &["EC", "PLUG", "PNLF", "ALS0", "XOSI", "HPET"]);
    assert_eq!(notice(&plan, "06.3.12"), None);
    assert_eq!((plan.hints.ec_has_wide_fields, plan.hints.i2c_hid_devices.len()), (Tri::Yes, 1));
    assert_eq!(plan.hints.igpu, Some("\\_SB.PCI0.GFX0".parse().unwrap()));

    // The first two generations of Core laptops need it too, their desktops don't. These have no tables for it.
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
    let plan = check(&old, &["EC", "PNLF", "ALS0", "XOSI", "HPET"]);
    assert_eq!((notice(&plan, "06.R5.6"), result(&plan, "06.R5.6").evidence), (None, Evidence::ReferenceOnly));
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
fn an_unknown_processor_is_refused() {
    let plan = desktop(CpuCodename::Unknown, vec![clock()], processors(4)).plan();
    assert_eq!(notice(&plan, "06.8.1"), Some("acpi.processorNotKnown"));
}

/// A clock with these port ranges and interrupt 8.
fn clock_with(ranges: &[(u8, u8)], more: Vec<u8>) -> Vec<u8> {
    let range = |(start, length): &(u8, u8)| vec![0x47, 1, *start, 0, *start, 0, 1, *length];
    let resources = [ranges.iter().flat_map(range).collect(), vec![0x22, 0, 1, 0x79, 0]].concat();
    device(*b"RTC_", join([hid("PNP0B00"), name(*b"_CRS", buffer(&resources)), more]))
}

/// The bridges of processor sockets, and the variable behind them.
fn sockets(more: Vec<u8>) -> Vec<u8> {
    let bridge = device(*b"UNC0", join([hid("PNP0A03"), more]));
    join([region(*b"PSYS", 0, 0x7B00_0000, &[(*b"PRBM", 32)]), scope(&p("\\_SB"), bridge)])
}

/// Boards with X99 and X299: macOS from Big Sur on needs every port of the clock.
#[test]
fn a_clock_with_a_gap_gets_a_whole_one() {
    use CpuCodename::*;
    let gap = || clock_with(&[(0x70, 2), (0x74, 4)], Vec::new());
    let whole = || clock_with(&[(0x70, 8)], Vec::new());
    let with = |codename, clock| desktop(codename, vec![clock], processors(8));
    for codename in [HaswellE, BroadwellE] {
        let plan = check(&with(codename, gap()), &["EC", "PLUG", "RTC0"]);
        assert!(contains(bytes(&plan, "RTC0"), b"RTC_") && contains(bytes(&plan, "RTC0"), b"RTC0"));
        assert!(plan.patches.is_empty());
        check(&with(codename, whole()), &["EC", "PLUG"]);
    }
    for codename in [SkylakeX, CascadeLakeX, CascadeLakeW] {
        check(&with(codename, gap()), &["EC", "USBX", "PLUG", "RTC0"]);
        check(&with(codename, whole()), &["EC", "USBX", "PLUG"]);
    }
    // The two parts of a whole range may stand apart.
    check(&with(SkylakeX, clock_with(&[(0x70, 4), (0x74, 4)], Vec::new())), &["EC", "USBX", "PLUG"]);
    // Older releases don't mind.
    check(&with(SkylakeX, gap()).target(MacRelease::Catalina), &["EC", "USBX", "PLUG"]);
    // Other boards rarely have the mistake. Fewer ports without a gap between them are fine there.
    let plan = check(&with(Skylake, gap()), &["EC", "USBX", "PLUG", "RTC0"]);
    assert_eq!(result(&plan, "06.R5.4").evidence, Evidence::ReferenceOnly);
    for ranges in [vec![(0x70, 2)], vec![(0x70, 8)], vec![(0x72, 2), (0x74, 2)]] {
        check(&with(Skylake, clock_with(&ranges, Vec::new())), &["EC", "USBX", "PLUG"]);
    }
    check(&with(SandyBridgeE, gap()).target(MacRelease::Monterey), &["EC", "RTC0"]);

    // A status of its own stays for the other systems.
    let own = method(*b"_STA", 0, give(int(15)));
    let plan = check(&with(SkylakeX, clock_with(&[(0x70, 2)], own)), &["EC", "USBX", "PLUG", "RTC0"]);
    assert_eq!(plan.patches.len(), 1);
    assert!(contains(bytes(&plan, "RTC0"), b"XSTA"));
    // Beside the new clock, the old one is off already.
    let plan = check(&desktop(SkylakeX, two_clocks(), processors(8)), &["EC", "USBX", "PLUG", "RTC0"]);
    assert!(plan.patches.is_empty());
}

#[test]
fn sockets_that_are_not_there_are_hidden() {
    use CpuCodename::*;
    let with = |codename, more| desktop(codename, vec![clock_with(&[(0x70, 8)], Vec::new())], join([processors(8), sockets(more)]));
    let plan = check(&with(HaswellE, Vec::new()), &["EC", "PLUG", "UNC"]);
    assert!(contains(bytes(&plan, "UNC"), b"\\PRBM"));
    check(&with(IvyBridgeE, Vec::new()), &["EC", "UNC"]);
    check(&with(HaswellE, Vec::new()).target(MacRelease::Catalina), &["EC", "PLUG"]);
    // A start routine of its own can't be replaced.
    let plan = with(HaswellE, method(*b"_INI", 0, Vec::new())).plan();
    assert!(plan.is_blocked());
    assert_eq!(notice(&plan, "06.R5.14"), Some("acpi.sockets"));
}
