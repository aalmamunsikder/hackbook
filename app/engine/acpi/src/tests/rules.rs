//! The test table of 06, section 7, and the rules that it does not cover. T-01, T-02
//! and T-09 are beside the code they test; the golden and hostile ones have own files.

use hackbook_types::*;

use super::compare::loaded;
use super::fixtures::*;
use crate::aml::eval::is_present;
use crate::aml::reader::{read, Kind};
use crate::aml::{Seg, Stop};
use crate::aml::writer::*;
use crate::plan::{keep_only_good, started_through_opencore};
use crate::rules::{Change, Part, Rename};
use crate::simulate::apply;
use crate::table::{RawTable, Table, TableSource};
use AcpiOutcome::*;

const EC: &str = "06.R5.1";
const USBX: &str = "06.R5.2";
const PLUG: &str = "06.R5.3";
const CLOCK: &str = "06.R5.4";
const PMC: &str = "06.R5.5";
const XOSI: &str = "06.R5.10";
const HUB: &str = "06.R5.11";
const HIDE: &str = "06.R5.12";

fn simple(codename: CpuCodename, parts: impl IntoIterator<Item = Vec<u8>>) -> TestPc {
    TestPc::desktop(codename, pci0([lpcb([clock()].into_iter().chain(parts))]))
}

// --- embedded controller and USB power ---------------------------------------

#[test]
fn t05_a_laptop_keeps_its_controller() {
    let body = pci0([lpcb([clock(), controller(None)])]);
    let plan = TestPc::laptop(CpuCodename::KabyLake, body.clone()).plan();
    assert_eq!(bytes(&plan, "EC").len(), 104);
    // An unknown shape follows the laptop rules, and so does anything with a battery.
    let unknown = TestPc::new(CpuCodename::KabyLake, FormFactor::Unknown, vec![dsdt(body.clone())]);
    assert_eq!(bytes(&unknown.plan(), "EC").len(), 104);
    let mut battery = TestPc::desktop(CpuCodename::KabyLake, body);
    battery.profile.has_battery = Tri::Yes;
    assert_eq!(bytes(&battery.plan(), "EC").len(), 104);
}

#[test]
fn t06_a_controller_with_its_own_status_is_off_in_macos_only() {
    let plan = simple(CpuCodename::KabyLake, [controller(Some(constant_status(15)))]).plan();
    assert!(contains(bytes(&plan, "EC"), b"H_ECXSTA"));
    assert_eq!((result(&plan, EC).evidence, plan.patches.len()), (Evidence::Verified, 1));
    // Off already.
    let plan = simple(CpuCodename::KabyLake, [controller(Some(constant_status(0)))]).plan();
    assert_eq!((bytes(&plan, "EC").len(), plan.patches.len()), (104, 0));
    // No safe way: then macOS sees it, and we say that we don't know.
    let taken = join([constant_status(15), name(*b"XST_", int(1)), name(*b"XSTA", int(1))]);
    let mut plan = simple(CpuCodename::KabyLake, [controller(Some(taken))]);
    plan.confirmed = true;
    assert!(plan.plan().is_blocked(), "XSTA means that the tables are patched already");
}

#[test]
fn t07_a_controller_named_ec_is_enough_for_a_laptop() {
    let own = || device(*b"EC__", hid("PNP0C09"));
    let plan = TestPc::laptop(CpuCodename::Skylake, pci0([lpcb([clock(), own()])])).plan();
    assert_eq!((outcome(&plan, EC), files(&plan)), (AlreadyPresent, vec!["USBX"]));
    // On a desktop, Apple's driver must not get it, so ours stands elsewhere.
    let plan = simple(CpuCodename::Skylake, [own()]).plan();
    assert_eq!((outcome(&plan, EC), files(&plan)), (Generated, vec!["EC", "USBX"]));
    assert!(contains(bytes(&plan, "EC"), b"LPCBEC__\x14") && contains(bytes(&plan, "EC"), b"\x5C_SB_\x5B\x82"));
}

#[test]
fn t08_a_taken_name_moves_the_fake_controller() {
    let plan = simple(CpuCodename::Haswell, [region(*b"EC__", 1, 0x62, &[])]).plan();
    assert!(contains(bytes(&plan, "EC"), b"\x5C_SB_\x5B\x82"));
    // Both places taken: nothing is left to do.
    let body = join([scope(&p("\\_SB"), name(*b"EC__", int(1))), pci0([lpcb([region(*b"EC__", 1, 0x62, &[])])])]);
    let plan = TestPc::desktop(CpuCodename::Haswell, body).plan();
    assert_eq!((outcome(&plan, EC), plan.is_blocked()), (Blocked, true));
}

#[test]
fn usb_power_follows_the_mac_model() {
    let mut pc = simple(CpuCodename::Skylake, []);
    let mut with = |model: &str| {
        pc.model = Some(model.parse().unwrap());
        let plan = pc.plan();
        (bytes(&plan, "USBX").to_vec(), result(&plan, USBX).evidence)
    };
    let (default, evidence) = with("iMac19,1");
    assert!(contains(&default, &[0x0B, 0xEC, 0x13]) && evidence == Evidence::Verified);
    let (mini, evidence) = with("Macmini8,1");
    assert!(contains(&mini, &[0x0B, 0x80, 0x0C]) && evidence == Evidence::ReferenceOnly);
    let (book, _) = with("MacBookPro15,2");
    assert!(contains(&book, &[0x0B, 0xB8, 0x0B]) && !contains(&book, b"PowerSupply"));
    assert_eq!(with("MacPro7,1").0, default);
}

// --- processors ------------------------------------------------------------

#[test]
fn the_first_thread_that_is_on_gets_the_property() {
    let body = join([processors(4), pci0([lpcb([clock()])])]);
    let pc = TestPc::desktop(CpuCodename::CoffeeLakeS, body);
    assert!(contains(bytes(&pc.plan(), "PLUG"), b"_SB_PR00"));
    let pc = pc.with_table(madt(&[(0, false), (2, true), (3, true)]));
    assert!(contains(bytes(&pc.plan(), "PLUG"), b"_SB_PR02"));
}

#[test]
fn missing_processors_only_matter_for_older_macos() {
    let pc = simple(CpuCodename::CoffeeLakeS, []);
    assert_eq!(outcome(&pc.plan(), PLUG), SkippedOptional);
    let pc = pc.target(MacRelease::HighSierra);
    assert_eq!(outcome(&pc.plan(), PLUG), Blocked);
    // 12.0 to 12.2 still need it, and the target covers the whole release.
    assert_eq!(outcome(&pc.target(MacRelease::Monterey).plan(), PLUG), Blocked);
}

#[test]
fn t15_processor_devices_become_objects() {
    let body = join([processor_devices(16), pci0([lpcb([clock()])])]);
    let plan = TestPc::desktop(CpuCodename::AlderLakeS, body.clone()).plan();
    let table = bytes(&plan, "PLUG-ALT");
    assert_eq!(table.windows(2).filter(|part| part == b"\x5B\x83").count(), 16);
    assert_eq!(table.windows(4).filter(|part| part == b"_DSM").count(), 1);
    // `C000` to `C00F` belong to the firmware, `CP00` is free.
    assert!(contains(table, b"CP00") && contains(table, b"CP0F") && !contains(table, b"CP10"));
    let first = table.windows(4).position(|part| part == b"CP01").unwrap();
    assert!(contains(&table[..first], b"_DSM"));
    // The next family is used if one single name is taken.
    let taken = join([body.clone(), scope(&p("\\_SB"), name(*b"CP05", int(0)))]);
    let plan = TestPc::desktop(CpuCodename::AlderLakeS, taken).plan();
    assert!(contains(bytes(&plan, "PLUG-ALT"), b"PR00"));
    // AMD gets the objects without the property, and as an experiment.
    let plan = TestPc::desktop(CpuCodename::Vermeer, body).plan();
    assert!(!contains(bytes(&plan, "PLUG-ALT"), b"_DSM"));
    assert_eq!(result(&plan, PLUG).evidence, Evidence::Uncertain);
    assert_eq!(notice(&plan, PLUG), Some("acpi.processorsExperimental"));
}

#[test]
fn t16_an_unclear_processor_number_blocks() {
    let read_field = method(*b"_UID", 0, give(b"STAS".to_vec()));
    let odd = device(*b"C0FF", join([name(*b"_HID", text("ACPI0007")), read_field]));
    let body = join([switch(), processor_devices(15), scope(&p("\\_SB"), odd), pci0([lpcb([clock()])])]);
    let plan = TestPc::desktop(CpuCodename::AlderLakeS, body).plan();
    assert_eq!((outcome(&plan, PLUG), notice(&plan, PLUG)), (Blocked, Some("acpi.processors")));
    // Two equal numbers are just as unclear.
    let double = device(*b"C0FF", join([name(*b"_HID", text("ACPI0007")), name(*b"_UID", int(3))]));
    let body = join([processor_devices(15), scope(&p("\\_SB"), double), pci0([lpcb([clock()])])]);
    assert_eq!(outcome(&TestPc::desktop(CpuCodename::AlderLakeS, body).plan(), PLUG), Blocked);
}

// --- clock -----------------------------------------------------------------

#[test]
fn t11_a_used_init_gives_a_fake_clock() {
    let used = scope(&p("\\"), method(*b"_INI", 0, vec![0xA3]));
    let body = join([switch(), used, pci0([lpcb(two_clocks().into_iter().chain([name(*b"RTC0", int(0))]))])]);
    let plan = TestPc::desktop(CpuCodename::CoffeeLakeS, body).plan();
    assert!(files(&plan).contains(&"RTC0") && !files(&plan).contains(&"AWAC"));
    assert!(contains(bytes(&plan, "RTC0"), b"RTC1"));
    assert_eq!(notice(&plan, CLOCK), Some("acpi.clockAdded"));
}

#[test]
fn t12_a_working_clock_needs_nothing() {
    let new = device(*b"AWAC", name(*b"_HID", text("ACPI000E")));
    assert_eq!(outcome(&simple(CpuCodename::CoffeeLakeS, [new]).plan(), CLOCK), NotNeeded);
}

#[test]
fn t13_no_clock_and_no_place_for_one_blocks() {
    let plan = TestPc::desktop(CpuCodename::CoffeeLakeS, pci0([])).plan();
    assert_eq!((outcome(&plan, CLOCK), notice(&plan, CLOCK)), (Blocked, Some("acpi.clock")));
    assert!(plan.is_blocked() && plan.tables.is_empty());
}

#[test]
fn a_clock_with_an_unclear_status_and_no_other_is_switched_on() {
    let unclear = method(*b"_STA", 0, give(b"STAS".to_vec()));
    let body = join([switch(), pci0([lpcb([device(*b"RTC_", join([hid("PNP0B00"), unclear]))])])]);
    let plan = TestPc::desktop(CpuCodename::Haswell, body).plan();
    assert_eq!((outcome(&plan, CLOCK), result(&plan, CLOCK).evidence), (Generated, Evidence::ReferenceOnly));
    assert!(contains(bytes(&plan, "RTC0"), b"RTC_XSTA") && plan.patches.len() == 1);
}

#[test]
fn the_evaluator_answers_only_what_it_knows() {
    let status = |body: Vec<u8>| {
        let main = dsdt(join([switch(), scope(&p("\\_SB"), device(*b"DEV0", method(*b"_STA", 0, body)))]));
        let tables = [crate::table::Table::read(&main.0).unwrap()];
        let stop = Stop::never();
        let ns = read(&tables, &stop).unwrap();
        is_present(&ns, ns.id(&p("\\_SB.DEV0")).unwrap(), &[])
    };
    let unknown = b"STAS".to_vec();
    assert_eq!(status(give(int(15))), Tri::Yes);
    assert_eq!(status(give(int(0))), Tri::No);
    assert_eq!(status(give(int(1))), Tri::No);
    assert_eq!(status(Vec::new()), Tri::Unknown);
    assert_eq!(status(give(unknown.clone())), Tri::Unknown);
    // Both sides agree on the answer, although the numbers differ.
    assert_eq!(status(join([when(unknown.clone(), give(int(11))), give(int(15))])), Tri::Yes);
    assert_eq!(status(join([when(unknown.clone(), give(int(0))), give(int(15))])), Tri::Unknown);
    // `Darwin` is true, every Windows is not.
    let osi = |system: &str| [b"_OSI".to_vec(), text(system)].concat();
    assert_eq!(status(join([when(osi("Darwin"), give(int(0))), give(int(15))])), Tri::No);
    assert_eq!(status(join([when(osi("Windows 2015"), give(int(0))), give(int(15))])), Tri::Yes);
    // One known side of LAnd and LOr can be enough.
    let and = [vec![0x90], unknown.clone(), vec![0]].concat();
    assert_eq!(status(join([when(and, give(int(0))), give(int(15))])), Tri::Yes);
    let or = [vec![0x91], unknown, vec![1]].concat();
    assert_eq!(status(join([when(or, give(int(0))), give(int(15))])), Tri::No);
    // A store may change anything, so the answer is open.
    assert_eq!(status(join([vec![0x70, 1, 0x60], give(int(15))])), Tri::Unknown);
}

// --- chipset, old processors, graphics -------------------------------------

#[test]
fn t14_the_bridge_id_decides_about_pmc() {
    let plan = |id| simple(CpuCodename::CoffeeLakeS, []).bridge(id).plan();
    assert_eq!(outcome(&plan(0xA305), PMC), Generated);
    assert_eq!(outcome(&plan(0xA2C9), PMC), NotNeeded);
    // Sources disagree on B365, and the result says so.
    assert_eq!((outcome(&plan(0xA2CC), PMC), result(&plan(0xA2CC), PMC).evidence), (NotNeeded, Evidence::Uncertain));
    let unknown = simple(CpuCodename::CoffeeLakeS, []).plan();
    assert_eq!((outcome(&unknown, PMC), notice(&unknown, PMC)), (SkippedOptional, Some("acpi.nvram")));
    let present = simple(CpuCodename::CoffeeLakeS, [device(*b"PMCR", Vec::new())]).bridge(0xA305).plan();
    assert_eq!(outcome(&present, PMC), AlreadyPresent);
}

#[test]
fn t21_old_processor_tables_are_removed() {
    let pc = simple(CpuCodename::IvyBridge, []).with_table(ssdt("CpuPm", processors(1)));
    let plan = pc.plan();
    let filter = TableFilter { signature: *b"SSDT", oem_table_id: *b"CpuPm\0\0\0", length: 0 };
    assert_eq!(plan.deletes.iter().map(|d| (d.table, d.all)).collect::<Vec<_>>(), [(filter, true)]);
    assert_eq!(notice(&plan, "06.R5.9"), Some("acpi.oldProcessorTables"));
}

#[test]
fn the_management_engine_is_added_for_mixed_boards_only() {
    let heci = |id| function("0000:00:16.0", 0x8086, id, 0x07_8000);
    let rule = "06.R5.8";
    assert_eq!(outcome(&simple(CpuCodename::IvyBridge, []).with(heci(0x1C3A)).plan(), rule), Generated);
    assert_eq!(outcome(&simple(CpuCodename::IvyBridge, []).with(heci(0x1E3A)).plan(), rule), NotNeeded);
    let body = pci0([lpcb([clock()]), device(*b"ABCD", adr(0x16_0000))]);
    let plan = TestPc::desktop(CpuCodename::SandyBridge, body).with(heci(0x1E3A)).plan();
    assert_eq!(outcome(&plan, rule), AlreadyPresent);
}

#[test]
fn brightness_follows_the_plan_and_not_the_monitors() {
    let body = pci0([lpcb([clock()]), device(*b"GFX0", adr(0x2_0000))]);
    let mut pc = TestPc::laptop(CpuCodename::CoffeeLakeH, body).igpu(GpuFamily::CoffeeLake);
    assert_eq!(outcome(&pc.plan(), "06.R5.6"), Generated);
    pc.resolved.gpu.display = key("0000:01:00.0");
    assert_eq!((outcome(&pc.plan(), "06.R5.6"), outcome(&pc.plan(), "06.R5.7")), (NotNeeded, NotNeeded));
}

// --- XOSI ------------------------------------------------------------------

fn touch() -> Vec<u8> {
    device(*b"TPD0", join([name(*b"_HID", text("TEST0001")), name(*b"_CID", eisa("PNP0C50"))]))
}

fn touch_laptop(extra: Vec<u8>) -> TestPc {
    let ask = method(*b"OSYS", 0, asks_for("Windows 2015"));
    let body = join([ask, pci0([lpcb([clock()]), touch()]), extra]);
    let other = scope(&p("\\_SB"), method(*b"ASK2", 0, asks_for("Windows 2013")));
    TestPc::laptop(CpuCodename::CometLakeU, body).with_table(ssdt("OTHER", other))
}

#[test]
fn t17_the_firmware_hears_what_it_asks_for() {
    let plan = touch_laptop(Vec::new()).plan();
    let table = bytes(&plan, "XOSI");
    let count = table.windows(8).filter(|part| part == b"Windows ").count();
    assert!(contains(table, b"Windows 2015\0") && contains(table, b"Windows 2013\0") && count == 2);
    let [patch] = &plan.patches[..] else { panic!("{:?}", plan.patches) };
    assert_eq!((patch.find.to_string(), patch.replace.to_string()), ("5F4F5349".into(), "584F5349".into()));
    assert_eq!((patch.count, patch.table), (0, TableFilter::default()));
    // Nobody can promise that the touchpad works now.
    assert_eq!(notice(&plan, XOSI), Some("acpi.touchpadNotSure"));
    // A desktop with the same tables is left alone.
    let mut desktop = touch_laptop(Vec::new());
    desktop.profile.form_factor = Fact::measured(FormFactor::Desktop, "test");
    assert_eq!(outcome(&desktop.plan(), XOSI), NotNeeded);
}

#[test]
fn t18_a_question_outside_a_method_stops_the_rename() {
    let plan = touch_laptop(asks_for("Windows 2012")).plan();
    assert_eq!((outcome(&plan, XOSI), notice(&plan, XOSI)), (SkippedOptional, Some("acpi.touchpadLater")));
    assert!(plan.patches.is_empty() && !plan.is_blocked());
}

#[test]
fn names_that_run_into_each_other_are_renamed_first() {
    // `ABC_.OSID` contains the letters `_OSI` across two names.
    let own = scope(&p("\\_SB"), device(*b"ABC_", method(*b"OSID", 0, give(int(1)))));
    let used = method(*b"USE1", 0, vec![vec![0x70], path(&p("\\_SB.ABC.OSID")), vec![0x60]].concat());
    let plan = touch_laptop(join([own, used])).plan();
    let found: Vec<_> = plan.patches.iter().map(|patch| patch.comment.as_str()).collect();
    assert_eq!(found, ["OSID to XSID", "_OSI to XOSI"]);
}

#[test]
fn letters_outside_a_name_stop_the_rename() {
    // The same bytes in a text would change as well.
    let plan = touch_laptop(name(*b"TEXT", text("see _OSI"))).plan();
    assert_eq!((outcome(&plan, XOSI), plan.patches.len()), (SkippedOptional, 0));
}

/// A plan with one part that somebody has spoiled.
fn check_spoiled(part: Part) -> Part {
    let pc = touch_laptop(Vec::new());
    let tables: Vec<_> = pc.tables.iter().map(|t| crate::table::Table::read(&t.0).unwrap()).collect();
    let mut parts = [part];
    keep_only_good(&read(&tables, &Stop::never()).unwrap(), &mut parts);
    let [part] = parts;
    part
}

/// A rename of `_OSI`-like letters with its table.
fn spoilable(find: &[u8], replace: &[u8], table: Option<Vec<u8>>) -> Part {
    let patch = AcpiPatch { find: find.into(), replace: replace.into(), ..AcpiPatch::default() };
    let rename = Rename { patch, name_at: 0, order: 2, replacement: Some(p("\\XOSI")), change: Change::Name };
    let table = table.map(|bytes| GeneratedTable {
        file_name: "SSDT-XOSI.aml".parse().unwrap(),
        comment: String::new(),
        bytes: Bytes(bytes),
    });
    Part { table, renames: vec![rename], ..Part::made(XOSI, "acpi.reason.test", Evidence::Verified) }
}

#[test]
fn t19_a_failed_table_takes_its_renames_with_it() {
    let good = table(Maker::SAMPLE, "XOSI", 0, method(*b"XOSI", 1, give(int(1))));
    let part = check_spoiled(spoilable(b"_OSI", b"XOSI", Some(good.clone())));
    assert_eq!((part.result.outcome, part.renames.len(), part.table.is_some()), (Generated, 1, true));
    let mut broken = good.clone();
    broken[40] ^= 1;
    let without_method = table(Maker::SAMPLE, "XOSI", 0, method(*b"ABCD", 1, give(int(1))));
    let no_parent = table(Maker::SAMPLE, "XOSI", 0, scope(&p("\\_SB.NONE"), method(*b"XOSI", 1, give(int(1)))));
    for bad in [None, Some(broken), Some(without_method), Some(no_parent)] {
        let part = check_spoiled(spoilable(b"_OSI", b"XOSI", bad));
        assert_eq!(part.result.outcome, SkippedOptional);
        assert!(part.renames.is_empty() && part.table.is_none());
    }
    // A pattern that is nowhere, and one that hits something else than a whole name.
    for (find, replace) in [(b"NONE", b"XONE"), (b"SI\x0DW", b"XI\x0DW")] {
        assert_eq!(check_spoiled(spoilable(find, replace, Some(good.clone()))).result.outcome, SkippedOptional);
    }
}

#[test]
fn t09_a_hit_across_two_names_is_refused() {
    // `HEC_._STA` contains `EC__`.
    let device = scope(&p("\\_SB"), device(*b"HEC_", method(*b"_STA", 0, give(int(15)))));
    let used = method(*b"USE1", 0, [vec![0x70, 0x2E], b"HEC__STA".to_vec(), vec![0x60]].concat());
    let main = dsdt(join([device, scope(&p("\\_SB"), used)]));
    let tables = [crate::table::Table::read(&main.0).unwrap()];
    let mut part = spoilable(b"EC__", b"EC0_", None);
    part.renames[0].replacement = None;
    let mut parts = [part];
    keep_only_good(&read(&tables, &Stop::never()).unwrap(), &mut parts);
    assert_eq!(parts[0].result.outcome, SkippedOptional);
}

// --- USB hub and drives ----------------------------------------------------

fn hub_pc(maker: &str, status: Option<Vec<u8>>) -> TestPc {
    let hub = device(*b"RHUB", join([adr(0)].into_iter().chain(status)));
    let body = pci0([lpcb([clock()]), device(*b"XHC_", join([adr(0x14_0000), hub]))]);
    let pc = TestPc::desktop(CpuCodename::CometLakeS, body).chipset(ChipsetClass::Intel400).board(maker);
    pc.with(function("0000:00:14.0", 0x8086, 0x06ED, 0x0C_0330))
}

#[test]
fn t25_one_place_gets_one_patch() {
    let plan = hub_pc("ASUSTeK COMPUTER INC.", Some(constant_status(15))).plan();
    let [patch] = &plan.patches[..] else { panic!("{:?}", plan.patches) };
    assert_eq!((patch.count, patch.table.signature, patch.table.oem_table_id), (1, *b"DSDT", *b"MAIN\0\0\0\0"));
    let main = hub_pc("", Some(constant_status(15))).tables[0].0.clone();
    assert_eq!(main.windows(patch.find.len()).filter(|part| **part == *patch.find).count(), 1);
    assert!((8..=48).contains(&patch.find.len()) && plan.hints.rhub_disabled);
    // Other makers do not need it, and a hub that is off already does not either.
    assert_eq!(outcome(&hub_pc("Gigabyte", None).plan(), HUB), NotNeeded);
    assert_eq!(outcome(&hub_pc("ASUS", Some(constant_status(0))).plan(), HUB), NotNeeded);
    assert!(!hub_pc("Gigabyte", None).plan().hints.rhub_disabled);
}

#[test]
fn a_missing_hub_blocks_where_the_installer_needs_it() {
    let mut pc = hub_pc("ASUS", None);
    pc.tables = vec![dsdt(pci0([lpcb([clock()])]))];
    assert_eq!((outcome(&pc.plan(), HUB), notice(&pc.plan(), HUB)), (Blocked, Some("acpi.usbPorts")));
}

/// A PC with an NVMe drive below a bridge that macOS must not see.
fn drive_pc(members: Vec<u8>) -> TestPc {
    let slot = device(*b"RP05", join([adr(0x1D_0000), device(*b"PXSX", join([adr(0), members]))]));
    let mut pc = TestPc::desktop(CpuCodename::CoffeeLakeS, pci0([lpcb([clock()]), slot])).bridge(0xA2C9);
    let mut drive = function("0000:03:00.0", 0x144D, 0xA808, 0x01_0802);
    let acpi = AcpiLocation { path: "\\_SB.PCI0.RP05".parse().unwrap(), below: vec![(0, 0)] };
    drive.acpi = Some(acpi);
    pc.resolved.disable.push(DisableRequest {
        device: drive.key.clone(),
        why: MessageKey::from_static("test"),
        mandatory: true,
        carried_out_by: Carrier::Acpi,
    });
    pc.with(drive)
}

#[test]
fn every_drive_to_hide_is_hidden_or_the_plan_stops() {
    let plan = drive_pc(Vec::new()).plan();
    assert!(contains(bytes(&plan, "HIDE-NVME"), b"_SB_PCI0RP05PXSX"));
    assert_eq!(plan.hints.switched_off.iter().cloned().collect::<Vec<_>>(), [key("0000:03:00.0")]);
    assert_eq!(result(&plan, HIDE).evidence, Evidence::ReferenceOnly);

    // Other systems still get the properties of the firmware.
    let own = drive_pc(method(*b"_DSM", 4, give(int(0)))).plan();
    assert_eq!((outcome(&own, HIDE), own.hints.switched_off.len(), own.patches.len()), (Generated, 1, 1));
    assert!(contains(bytes(&own, "HIDE-NVME"), b"PXSXXDSM\x68\x69\x6A\x6B"));
    let taken = drive_pc(name(*b"_DSM", int(0))).plan();
    assert_eq!((outcome(&taken, HIDE), taken.hints.switched_off.len()), (Blocked, 0));
    // The firmware knows the slot, but no device in it.
    let mut empty = drive_pc(Vec::new());
    empty.tables[0] = dsdt(pci0([lpcb([clock()]), device(*b"RP05", adr(0x1D_0000))]));
    let empty = empty.plan();
    assert_eq!(outcome(&empty, HIDE), Generated, "{:?}", empty.results);
    assert!(contains(bytes(&empty, "HIDE-NVME"), b"_SB_PCI0RP05\x5B\x82"));
    let mut no_path = drive_pc(Vec::new());
    no_path.profile.pci.last_mut().unwrap().acpi = None;
    assert_eq!(notice(&no_path.plan(), HIDE), Some("acpi.driveNotHidden"));
    let mut target = drive_pc(Vec::new());
    target.resolved.install_drive = key("0000:03:00.0");
    assert_eq!(outcome(&target.plan(), HIDE), Blocked);
    // Only NVMe drives can be hidden like this.
    let mut wifi = drive_pc(Vec::new());
    wifi.profile.pci.last_mut().unwrap().class = Some(PciClass(0x02_8000));
    assert_eq!(outcome(&wifi.plan(), HIDE), Blocked);
    // Requests for the config crate are not ours.
    let mut other = drive_pc(Vec::new());
    other.resolved.disable[0].carried_out_by = Carrier::Config;
    assert_eq!(outcome(&other.plan(), HIDE), NotNeeded);
}

#[test]
fn drives_behind_one_controller_are_hidden_once() {
    // Sorted by key, the drive of the other controller stands between the two.
    let slot = |at: u8| device([b'R', b'P', b'0', b'0' + at], join([adr(u64::from(at)), device(*b"PXSX", adr(0))]));
    let body = pci0([lpcb([clock()]), slot(1), slot(2)]);
    let mut pc = TestPc::desktop(CpuCodename::CoffeeLakeS, body).bridge(0xA2C9);
    for (drive, at) in [("0000:09:00.1", 1), ("0000:09:00.2", 2), ("0000:09:00.3", 1)] {
        let mut controller = function(&format!("0000:0{at}:00.0"), 0x144D, 0xA808, 0x01_0802);
        let acpi = AcpiLocation { path: format!("\\_SB.PCI0.RP0{at}").parse().unwrap(), below: vec![(0, 0)] };
        controller.acpi = Some(acpi);
        let mut drive = Drive::new(key(drive), "Test drive");
        drive.controller = Some(controller.key.clone());
        pc.resolved.disable.push(DisableRequest {
            device: drive.key.clone(),
            why: MessageKey::from_static("test"),
            mandatory: true,
            carried_out_by: Carrier::Acpi,
        });
        pc.profile.drives.push(drive);
        pc = pc.with(controller);
    }
    let plan = pc.plan();
    assert_eq!(outcome(&plan, HIDE), Generated, "{:?}", plan.results);
    assert_eq!(bytes(&plan, "HIDE-NVME").windows(4).filter(|part| part == b"_DSM").count(), 2);
    assert_eq!(plan.hints.switched_off.len(), 3);
}

// --- the tables as a whole -------------------------------------------------

#[test]
fn t22_patched_tables_are_refused_for_every_known_maker() {
    for maker in crate::table::KNOWN_TABLE_MAKERS {
        let mut oem_id = [0; 6];
        oem_id[..maker.len()].copy_from_slice(maker.as_bytes());
        let table = RawTable(table(Maker { oem_id, creator_id: *b"TEST" }, "EC", 0, name(*b"ABCD", int(1))));
        let pc = simple(CpuCodename::Haswell, []).with_table(table);
        let plan = pc.plan();
        assert_eq!(notice(&plan, "06.R0.5"), Some("acpi.alreadyPatched"), "{maker}");
        assert!(plan.is_blocked());
        assert_eq!(started_through_opencore(&pc.tables, Tri::No), Tri::Yes);
    }
    let renamed = simple(CpuCodename::Haswell, [method(*b"XPRW", 0, give(int(0)))]);
    assert!(renamed.plan().is_blocked());
}

#[test]
fn an_unknown_start_is_never_taken_for_a_clean_one() {
    let mut pc = simple(CpuCodename::Haswell, []);
    assert_eq!(started_through_opencore(&pc.tables, Tri::Unknown), Tri::Unknown);
    pc.profile.started_through_opencore = Tri::Unknown;
    assert_eq!(notice(&pc.plan(), "06.R0.5"), Some("acpi.confirmDirectStart"));
    pc.confirmed = true;
    assert!(!pc.plan().is_blocked());
    pc.profile.started_through_opencore = Tri::Yes;
    assert!(pc.plan().is_blocked());
}

#[test]
fn a_build_always_contains_a_table_of_ours() {
    let plug = scope(&p("\\_SB.PR00"), method(*b"_DSM", 4, give(int(0))));
    let body = join([processors(1), plug, pci0([lpcb([clock(), device(*b"EC__", hid("PNP0C09"))])])]);
    let mut pc = TestPc::laptop(CpuCodename::KabyLake, body);
    pc.model = Some("MacBookPro12,1".parse().unwrap());
    let plan = pc.plan_by(Maker::OURS);
    assert_eq!(files(&plan), ["HACKBOOK"]);
    let ours = RawTable(plan.tables[0].bytes.0.clone());
    assert_eq!(started_through_opencore(&[dsdt(pci0([])), ours], Tri::Unknown), Tri::Yes);
}

/// The main table, and how it is after the patches of the plan.
fn main_table(body: Vec<u8>) -> (AcpiPlan, Vec<u8>, Vec<u8>) {
    let pc = TestPc::desktop(CpuCodename::Haswell, join([body, pci0([lpcb([clock()])])]));
    let plan = pc.plan();
    let mut tables = loaded(&pc.tables);
    let before = tables[0].bytes.clone();
    plan.patches.iter().for_each(|patch| apply(patch, &mut tables));
    (plan, before, tables.remove(0).bytes)
}

fn opens(name: &str, body: Vec<u8>) -> Vec<u8> {
    scope(&p(name), body)
}

#[test]
fn t23_a_scope_of_something_that_nobody_declares_is_switched_off() {
    let inside = name(*b"XYZW", int(5));
    let (plan, before, after) = main_table(opens("\\_SB.ABCD", inside.clone()));
    assert_eq!((outcome(&plan, "06.R3"), plan.is_blocked(), plan.patches.len()), (Generated, false, 1), "{:?}", plan.results);
    assert_eq!(result(&plan, "06.R3").evidence, Evidence::Uncertain);
    // `If (Zero)`, as long as before. The name was nine letters and a sign for the root.
    assert_eq!(after[36..], [&[0xA3, 0xA0, before[37] - 1, 0], &[0xA3; 8][..], &before[48..]].concat());
    // Nobody has ever seen what is in it.
    assert!(moved(&plan).is_none());
    let (plan, ..) = main_table(join([device_at_system(), opens("\\_SB.ABCD", Vec::new())]));
    assert_eq!((outcome(&plan, "06.R3"), plan.is_blocked()), (NotNeeded, false));
    // Declared, but only afterwards. Our table is read when all of it is there, and asks.
    let (plan, _, after) = main_table(join([opens("\\_SB.ABCD", inside.clone()), when(int(1), device_at_system())]));
    assert!(!plan.is_blocked() && after[36..38] == [0xA3, 0xA0]);
    assert_eq!(moved(&plan), Some(asks(inside)));
    // The same mistake in another table only loses that table.
    let other = simple(CpuCodename::Haswell, []).with_table(ssdt("OTHER", scope(&p("\\_SB.ABCD"), Vec::new())));
    assert!(!other.plan().is_blocked());
}

/// What is in our table with the scopes that macOS reads too early.
fn moved(plan: &AcpiPlan) -> Option<Vec<u8>> {
    let table = plan.tables.iter().find(|table| table.file_name.as_str() == "SSDT-SCOPES.aml")?;
    Some(table.bytes[36..].to_vec())
}

/// `If (CondRefOf (\_SB.ABCD)) { Scope (\_SB.ABCD) { … } }`, and a byte that does nothing.
fn asks(inside: Vec<u8>) -> Vec<u8> {
    let question = join([vec![0x5B, 0x12], b"\\._SB_ABCD\0".to_vec()]);
    join([when(question, opens("\\_SB.ABCD", inside)), vec![0xA3]])
}

/// What a laptop can have: many scopes of devices that are there only under a condition, one in the other,
/// used by a second table, and with things in them that other rules look for.
#[test]
fn many_scopes_that_come_too_early_go_into_our_table() {
    let does = |body: Vec<u8>| when(int(1), join([body, vec![0x70, 0x01, 0x5B, 0x31]]));
    let there = |name: Seg| does(scope(&p("\\_SB"), device(name, Vec::new())));
    let first = join([method(*b"ASKS", 0, give(int(1))), device(*b"DEEP", adr(7))]);
    let body = join([
        there(*b"ABCD"),
        there(*b"EFGH"),
        opens("\\_SB.ABCD", first.clone()),
        opens("\\_SB.ABCD.DEEP", name(*b"XYZW", int(5))),
        opens("\\_SB.EFGH", name(*b"XYZW", int(6))),
        opens("\\_SB.NONE", name(*b"XYZW", int(7))),
    ]);
    let pc = simple(CpuCodename::RaptorLakeP, []).with_table(ssdt("OTHER", opens("\\_SB.ABCD.DEEP", name(*b"MORE", int(1)))));
    let pc = TestPc { tables: std::iter::once(dsdt(join([body, pci0([lpcb([clock()])])]))).chain(pc.tables.iter().skip(1).cloned()).collect(), ..pc };
    let plan = pc.plan();
    assert_eq!((outcome(&plan, "06.R3"), plan.is_blocked()), (Generated, false), "{:?}", plan.results);
    let own = moved(&plan).unwrap();
    assert!(own.starts_with(&asks(first)));
    // The scope of a device in the first one, and the third. What was never there is not.
    assert_eq!(own.windows(4).filter(|seg| seg == b"XYZW").count(), 2);
}

/// The scope kept the conditions around it apart, and so does what it becomes. Its name is as short as names get.
#[test]
fn a_scope_that_is_switched_off_joins_nothing() {
    let first = opens("\\_SB", join([device(*b"ABCD", Vec::new()), when(int(1), name(*b"AAAA", int(1)))]));
    let early = vec![0x10, 11, b'N', b'O', b'N', b'E', 0x08, b'X', b'Y', b'Z', b'W', 0x01];
    let next = when(int(1), name(*b"BBBB", int(1)));
    let (plan, _, after) = main_table(join([first.clone(), early, next.clone()]));
    assert_eq!((outcome(&plan, "06.R3"), plan.is_blocked(), plan.patches.len()), (Generated, false, 1), "{:?}", plan.results);
    let off = [0xA3, 0xA0, 10, 0, 0xA3, 0xA3, 0x08, b'X', b'Y', b'Z', b'W', 0x01];
    assert!(after[36..].starts_with(&join([first, off.to_vec(), next])), "{after:02X?}");
}

/// If it can't be repaired, the message says where the mistake is.
#[test]
fn a_mistake_that_stays_says_its_place() {
    // What is in the scope is no code, so it does not go into our table.
    let unread = vec![0x5B, 0xEE, 0x02];
    let does = when(int(1), join([device_at_system(), vec![0x70, 0x01, 0x5B, 0x31]]));
    let (plan, ..) = main_table(join([does, name(*b"ZZZZ", int(1)), opens("\\_SB.ABCD", unread)]));
    assert_eq!((outcome(&plan, "06.R3"), notice(&plan, "06.R3")), (Blocked, Some("acpi.firmwareFault")));
    let notice = result(&plan, "06.R3").notice.as_ref().unwrap();
    assert_eq!(notice.args["place"], "\\_SB.ABCD");
}

#[test]
fn a_scope_right_after_the_condition_moves_into_it() {
    let maybe = |scopes: Vec<u8>| when(int(1), join([device_at_system(), scopes]));
    let one = opens("\\_SB.ABCD", name(*b"XYZW", int(5)));
    let (plan, _, after) = main_table(join([maybe(Vec::new()), one.clone()]));
    assert_eq!((outcome(&plan, "06.R3"), plan.is_blocked()), (Generated, false), "{:?}", plan.results);
    assert_eq!(result(&plan, "06.R3").evidence, Evidence::ReferenceOnly);
    assert!(after[36..].starts_with(&maybe(one.clone())));
    // Two in a row need one change only.
    let (plan, _, after) = main_table(join([maybe(Vec::new()), one.clone(), opens("\\_SB.ABCD", Vec::new())]));
    assert_eq!((outcome(&plan, "06.R3"), plan.patches.len()), (Generated, 1));
    assert!(after[36..].starts_with(&maybe(join([one.clone(), opens("\\_SB.ABCD", Vec::new())]))));
    // The condition is the last thing in another scope, which then has to grow as well.
    let nested = |more: Vec<u8>| opens("\\_SB", when(int(1), join([device(*b"ABCD", Vec::new()), more])));
    let (plan, _, after) = main_table(join([nested(Vec::new()), one.clone()]));
    assert_eq!((outcome(&plan, "06.R3"), plan.is_blocked()), (Generated, false), "{:?}", plan.results);
    assert_eq!(result(&plan, "06.R3").evidence, Evidence::ReferenceOnly);
    assert!(after[36..].starts_with(&nested(one)));
}

#[test]
fn a_condition_that_cannot_grow_is_opened() {
    // One byte of length is not enough for all of it.
    let long = opens("\\_SB.ABCD", join((0..9).map(|n| name([b'X', b'Y', b'0', b'0' + n], int(5)))));
    let (plan, before, after) = main_table(join([when(int(1), device_at_system()), long.clone()]));
    assert_eq!((outcome(&plan, "06.R3"), plan.is_blocked()), (Generated, false), "{:?}", plan.results);
    assert_eq!(result(&plan, "06.R3").evidence, Evidence::Uncertain);
    assert_eq!((&after[36..39], &after[39..]), (&[0xA3; 3][..], &before[39..]));
    // Something stands between the two.
    let between = |first: Vec<u8>| main_table(join([first, name(*b"ZZZZ", int(1)), long.clone()])).0;
    assert_eq!(outcome(&between(when(int(1), device_at_system())), "06.R3"), Generated);
    // With an `Else`, both are opened, if they have nothing in common.
    let other = |name: Seg| otherwise(scope(&p("\\_SB"), device(name, Vec::new())));
    let plan = between(join([when(int(1), device_at_system()), other(*b"EFGH")]));
    assert_eq!((outcome(&plan, "06.R3"), plan.patches.len()), (Generated, 2));
    // Two conditions with the same device, or a condition that does something, stay as they are. The scope
    // goes into our own table. One of the two is always true, but macOS asks only after the scope.
    let both = join([when(int(1), device_at_system()), other(*b"ABCD")]);
    let twice = join([when(int(1), device_at_system()), when(int(0), device_at_system())]);
    let does = when(int(1), join([device_at_system(), vec![0x70, 0x01, 0x5B, 0x31]]));
    let inside = join((0..9).map(|n| name([b'X', b'Y', b'0', b'0' + n], int(5))));
    for first in [both.clone(), twice.clone(), does] {
        let plan = between(first);
        assert_eq!((plan.is_blocked(), plan.patches.len(), moved(&plan)), (false, 1, Some(asks(inside.clone()))));
    }
    // The second condition could grow over the scope, but perhaps the first one is true.
    for first in [both, twice] {
        let (plan, ..) = main_table(join([first, opens("\\_SB.ABCD", name(*b"XYZW", int(5)))]));
        assert_eq!((plan.patches.len(), moved(&plan)), (1, Some(asks(name(*b"XYZW", int(5))))));
    }
}

/// The plan of a PC with this main table and these others, and how all of them are after its patches. macOS
/// can open every scope then, and nothing has a name that another thing has.
fn whole_pc(main: Vec<u8>, others: &[Vec<u8>]) -> (AcpiPlan, Vec<Vec<u8>>) {
    let main = join([main, pci0([lpcb([clock()])])]);
    let mut pc = TestPc::desktop(CpuCodename::Haswell, main);
    for (at, body) in others.iter().enumerate() {
        pc = pc.with_table(ssdt(&format!("OTHER{at}"), body.clone()));
    }
    let plan = pc.plan();
    let mut tables = loaded(&pc.tables);
    plan.patches.iter().for_each(|patch| apply(patch, &mut tables));
    let own = tables.len();
    tables.extend(plan.tables.iter().filter(|table| table.file_name.as_str() == "SSDT-SCOPES.aml").map(|table| Table::read(&table.bytes).unwrap()));
    let stop = Stop::never();
    let ns = read(&tables, &stop).unwrap();
    for node in ns.nodes.iter().filter(|node| node.kind != Kind::Scope && node.table == own) {
        assert_eq!(ns.objects(node.path), 1, "{:?}", ns.acpi_path(node.path));
    }
    (plan, tables.into_iter().map(|table| table.bytes[36..].to_vec()).collect())
}

/// Two devices with the same condition, and what else it does.
fn two_devices(more: Vec<u8>) -> Vec<u8> {
    when(int(1), join([scope(&p("\\_SB"), join([device(*b"ABCD", Vec::new()), device(*b"EFGH", Vec::new())])), more]))
}

/// A second table opens a scope of something that has the same condition, or is in a scope that moves. macOS
/// starts without it, but then everything in that table is missing.
#[test]
fn scopes_of_other_tables_move_with_what_they_need() {
    let first = opens("\\_SB.ABCD", device(*b"DEEP", adr(7)));
    let asks = |path: &str, inside: Vec<u8>| {
        let name = crate::aml::writer::path(&p(path));
        join([when(join([vec![0x5B, 0x12], name, vec![0]]), opens(path, inside)), vec![0xA3]])
    };
    let value = |own: &[u8; 4]| name(*own, int(5));
    // The other device of the same condition, which grows.
    let (plan, tables) = whole_pc(join([two_devices(Vec::new()), first.clone()]), &[join([opens("\\_SB.EFGH", value(b"XYZW")), value(b"AFTR")])]);
    assert_eq!((outcome(&plan, "06.R3"), plan.patches.len(), moved(&plan)), (Generated, 2, Some(asks("\\_SB.EFGH", value(b"XYZW")))));
    assert!(tables[0].starts_with(&two_devices(first.clone())));
    assert!(tables[1].starts_with(&[0xA3, 0xA0]) && tables[1].ends_with(&value(b"AFTR")));
    // Something in the scope that moves, and something in that, in two more tables.
    let others = [opens("\\_SB.ABCD.DEEP", device(*b"LAST", adr(1))), opens("\\_SB.ABCD.DEEP.LAST", value(b"XYZW"))];
    let (plan, _) = whole_pc(join([two_devices(does()), value(b"ZZZZ"), first.clone()]), &others);
    let wanted = [asks("\\_SB.ABCD", device(*b"DEEP", adr(7))), asks("\\_SB.ABCD.DEEP", device(*b"LAST", adr(1))), asks("\\_SB.ABCD.DEEP.LAST", value(b"XYZW"))];
    assert_eq!((plan.is_blocked(), plan.patches.len(), moved(&plan)), (false, 3, Some(join(wanted))));
    // The condition is gone, so all of them are there.
    let (plan, tables) = whole_pc(join([two_devices(Vec::new()), value(b"ZZZZ"), first.clone()]), &others);
    assert_eq!((plan.patches.len(), moved(&plan), &tables[1]), (1, None, &others[0]));
    // Without a mistake in the main table macOS starts, and nothing changes.
    let (plan, tables) = whole_pc(two_devices(Vec::new()), &[opens("\\_SB.EFGH", value(b"XYZW"))]);
    assert_eq!((outcome(&plan, "06.R3"), plan.patches.len(), &tables[1]), (NotNeeded, 0, &opens("\\_SB.EFGH", value(b"XYZW"))));
}

/// macOS loses only that table, as before. The rest of the repair stays.
#[test]
fn a_scope_of_another_table_that_cannot_move_stays() {
    let first = opens("\\_SB.ABCD", device(*b"DEEP", adr(7)));
    let region = |path: &[u8]| join([vec![0x5B, 0x80], path.to_vec(), vec![0], int(0x1000), int(0x10)]);
    let field = |path: &[u8]| join([vec![0x5B, 0x81, path.len() as u8 + 7], path.to_vec(), vec![1], b"BITS".to_vec(), vec![8]]);
    let unread = opens("\\_SB.EFGH", vec![0x5B, 0xEE, 0x02]);
    let nowhere = opens("\\_SB.NONE", name(*b"XYZW", int(5)));
    let used = join([opens("\\_SB.EFGH", region(b"AREA")), field(b"\\/\x03_SB_EFGHAREA")]);
    let named = join([opens("\\_SB.EFGH", name(*b"XYZW", int(5))), vec![0x06], b"\\/\x03_SB_EFGHXYZWNEXT".to_vec()]);
    let within = join([opens("\\_SB.EFGH", device(*b"XYZW", Vec::new())), vec![0x08], b"\\/\x04_SB_EFGHXYZWNEXT\x01".to_vec()]);
    for other in [unread, nowhere, used, named, within] {
        let (plan, tables) = whole_pc(join([two_devices(Vec::new()), first.clone()]), &[other.clone()]);
        assert_eq!((outcome(&plan, "06.R3"), plan.is_blocked(), plan.patches.len()), (Generated, false, 1), "{:?}", plan.results);
        assert_eq!((moved(&plan), &tables[1]), (None, &other));
    }
    // In two scopes of the same device both move, and the field finds its region.
    let two = join([opens("\\_SB.EFGH", region(b"AREA")), opens("\\_SB.EFGH", field(b"AREA"))]);
    let (plan, _) = whole_pc(join([two_devices(Vec::new()), first.clone()]), &[two]);
    assert_eq!((plan.is_blocked(), plan.patches.len()), (false, 3));
    // The same in the main table stops macOS, so the fields move as well. The other two kinds of fields need fields.
    let banks = || join([region(b"AREA"), vec![0x5B, 0x81, 16], b"AREA\x01INDX\x08DATA\x08".to_vec()]);
    let index = [&[0x5B, 0x86, 37][..], b"\\/\x03_SB_EFGHINDX\\/\x03_SB_EFGHDATA\x01BITS\x08"].concat();
    let bank = [&[0x5B, 0x87, 27][..], b"PLAC\\/\x03_SB_EFGHINDX\x01\x01BITS\x08"].concat();
    for (inside, outside) in [(region(b"AREA"), field(b"\\/\x03_SB_EFGHAREA")), (banks(), index), (banks(), join([region(b"PLAC"), bank]))] {
        let main = join([two_devices(does()), name(*b"ZZZZ", int(1)), opens("\\_SB.EFGH", inside), outside]);
        let (plan, _) = whole_pc(main, &[]);
        assert_eq!((outcome(&plan, "06.R3"), plan.is_blocked(), plan.patches.len()), (Generated, false, 2), "{:?}", plan.results);
        assert!(moved(&plan).unwrap().windows(4).any(|four| four == b"BITS" || four == b"BIT2"));
    }
}

fn does() -> Vec<u8> {
    vec![0x70, 0x01, 0x5B, 0x31]
}

/// Where a scope stands in its table, and how long it is, makes no difference.
#[test]
fn a_scope_of_another_table_moves_from_every_place() {
    let first = opens("\\_SB.ABCD", name(*b"XYZW", int(5)));
    let main = join([two_devices(does()), name(*b"ZZZZ", int(1)), first]);
    let short = |inside: Vec<u8>| {
        let size = inside.len() + 5;
        let length = if size < 0x40 { vec![size as u8] } else { vec![0x40 | (size as u8 + 1) & 15, (size as u8 + 1) >> 4] };
        opens("\\_SB", join([vec![0x10], length, b"EFGH".to_vec(), inside]))
    };
    let many = |count: u8| join((0..count).map(|n| name([b'X', b'Y', b'0', b'A' + n], int(5))));
    for (count, own) in [(1, short(many(1))), (12, short(many(12))), (1, opens("\\_SB.EFGH", many(1))), (12, opens("\\_SB.EFGH", many(12)))] {
        for before in 0..150 {
            let (plan, _) = whole_pc(main.clone(), &[join([vec![0xA3; before], own.clone()])]);
            assert_eq!((plan.is_blocked(), plan.patches.len()), (false, 2), "{count} {before} {:?}", result(&plan, "06.R3"));
            let inside = moved(&plan).unwrap();
            assert_eq!(inside.windows(3).filter(|name| name == b"XY0").count(), count as usize);
        }
    }
}

/// The scope of a device in a place where it is not looked for any more once that device has moved. The
/// final check would refuse everything, so the main table is repaired without this other one.
#[test]
fn another_table_that_would_change_is_left_alone() {
    let main = join([two_devices(does()), name(*b"ZZZZ", int(1)), opens("\\_SB.ABCD", name(*b"XYZW", int(5)))]);
    let hub = opens("\\_SB.EFGH", device(*b"HUB0", Vec::new()));
    let relative = [&[0x10, 11][..], b"HUB0\x08XYZW\x01"].concat();
    let strange = join([hub.clone(), opens("\\_SB.EFGH.NOPE", relative)]);
    let good = opens("\\_SB.EFGH", name(*b"GOOD", int(5)));
    // Only the final check sees this one: a scope under a condition in the next table gets another meaning.
    let next = when(int(1), opens("\\_SB.EFGH.NOPE", b"\x10\x05HUB0".to_vec()));
    let (plan, _) = whole_pc(main.clone(), &[hub, next]);
    assert_eq!((plan.is_blocked(), plan.patches.len()), (false, 1), "{:?}", result(&plan, "06.R3"));
    let (plan, tables) = whole_pc(main, &[strange.clone(), good]);
    assert_eq!((outcome(&plan, "06.R3"), plan.is_blocked(), plan.patches.len()), (Generated, false, 2), "{:?}", result(&plan, "06.R3"));
    let inside = moved(&plan).unwrap();
    assert!(tables[1] == strange && inside.windows(4).any(|four| four == b"GOOD") && !inside.windows(4).any(|four| four == b"HUB0"));
}

/// macOS loses a whole table because of one scope, so a part of it alone would be new to every system. That
/// is also so if something else would not find what has moved.
#[test]
fn another_table_moves_whole_or_not_at_all() {
    let main = join([two_devices(does()), name(*b"ZZZZ", int(1)), opens("\\_SB.ABCD", device(*b"DEEP", adr(7)))]);
    let status = opens("\\_SB.EFGH", method(*b"_STA", 0, give(int(15))));
    let hub = opens("\\_SB.EFGH", device(*b"HUB0", Vec::new()));
    let value = || name(*b"XYZW", int(5));
    let there = || when([&[0x5B, 0x12][..], b"\\/\x03_SB_EFGHHUB0\0"].concat(), value());
    let alone: [&[Vec<u8>]; 8] = [
        &[join([status.clone(), opens("\\_SB.NONE", value())])],
        &[join([status.clone(), opens("\\_SB.EFGH", vec![0x5B, 0xEE, 0x02])])],
        &[join([status.clone(), vec![0x5B, 0xEE, 0x02]])],
        // Asked for in the same table or in the next one, or opened there under a condition.
        &[join([hub.clone(), there()])],
        &[hub.clone(), there()],
        &[hub.clone(), when(int(1), opens("\\_SB.EFGH.HUB0", value()))],
        // The next one needs it and can't move.
        &[hub.clone(), join([opens("\\_SB.EFGH.HUB0", value()), opens("\\_SB.NONE", value())])],
        // It needs what has moved out of the main table.
        &[join([status.clone(), vec![0x08], b"\\/\x04_SB_ABCDDEEPNEXT\x01".to_vec()])],
    ];
    for others in alone {
        let (plan, tables) = whole_pc(main.clone(), others);
        assert_eq!((outcome(&plan, "06.R3"), plan.is_blocked(), plan.patches.len()), (Generated, false, 1), "{others:02X?}");
        assert!(tables[1..].starts_with(others) && !moved(&plan).unwrap().windows(4).any(|four| four == b"EFGH"));
    }
    // A question inside a method is asked much later, and one about something else does not matter.
    let later = join([method(*b"ASKS", 0, there()), when([&[0x5B, 0x12][..], b"\\._SB_EFGH\0"].concat(), value())]);
    let (plan, _) = whole_pc(main, &[hub, later]);
    assert_eq!((plan.is_blocked(), plan.patches.len()), (false, 2));
}

/// macOS would run the second condition inside `_SB` as well, where `_SB.ABCD` is not found.
#[test]
fn two_conditions_that_touch_each_other_are_kept_apart() {
    let first = opens("\\_SB", join([device(*b"ABCD", Vec::new()), when(int(1), name(*b"AAAA", int(1)))]));
    let short = b".._SB_ABCD"[1..].to_vec();
    let there = |root: &[u8]| join([vec![0x5B, 0x12], root.to_vec(), short.clone(), vec![0]]);
    let inside = || {
        let body = join([short.clone(), name(*b"XYZW", int(5))]);
        join([vec![0x10, body.len() as u8 + 1], body])
    };
    let (plan, before, after) = main_table(join([first.clone(), when(there(b"\\"), inside())]));
    assert_eq!((outcome(&plan, "06.R3"), plan.patches.len()), (Generated, 1), "{:?}", plan.results);
    let wanted = join([first.clone(), vec![0xA3], when(there(b""), inside())]);
    assert!(after[36..].starts_with(&wanted) && after.len() == before.len(), "{after:02X?}");
    // A byte that does nothing is there already, only in the wrong place.
    let padded = when(there(b"\\"), join([vec![0xA3], inside()]));
    let (_, _, after) = main_table(join([first.clone(), padded]));
    assert!(after[36..].starts_with(&join([first.clone(), vec![0xA3], when(there(b"\\"), inside())])));
    // Something between them, a full name, or a first condition outside of everything: no mistake.
    let between = join([first.clone(), name(*b"ZZZZ", int(1)), when(there(b"\\"), inside())]);
    let full = join([first, when(there(b"\\"), opens("\\_SB.ABCD", Vec::new()))]);
    let outside = join([device_at_system(), when(int(1), name(*b"AAAA", int(1))), when(there(b"\\"), inside())]);
    for body in [between, full, outside] {
        assert_eq!(outcome(&main_table(body).0, "06.R3"), NotNeeded);
    }
}

fn device_at_system() -> Vec<u8> {
    scope(&p("\\_SB"), device(*b"ABCD", Vec::new()))
}

#[test]
fn a_known_double_name_is_repaired_and_an_unknown_one_reported() {
    // MSI: a second PTXH in GPP1.
    let first = device(*b"PTXH", adr(1));
    // The pattern wants `_ADR` 0 and then a method whose length byte is 0x0F.
    let long = device(*b"PTXH", join([adr(0), method(*b"ABCD", 0, join([vec![0xA3; 7], give(int(0))]))]));
    let body = |twice: Vec<u8>| pci0([lpcb([clock()]), device(*b"GPP1", join([adr(9), first.clone(), twice]))]);
    let plan = TestPc::desktop(CpuCodename::Vermeer, body(long)).plan();
    let rule = "06.R3.repair";
    assert_eq!((outcome(&plan, rule), plan.patches.len()), (Generated, 1), "{:?}", plan.results);
    assert_eq!(result(&plan, rule).evidence, Evidence::ReferenceOnly);
    let plan = TestPc::desktop(CpuCodename::Vermeer, body(device(*b"PTXH", adr(7)))).plan();
    assert_eq!((outcome(&plan, rule), plan.patches.len()), (SkippedOptional, 0));
}

#[test]
fn t26_a_wrong_checksum_of_a_live_pc_only_warns() {
    let mut pc = simple(CpuCodename::Haswell, []).with_table(ssdt("OTHER", name(*b"ABCD", int(1))));
    pc.tables[1].0[9] ^= 1;
    let plan = pc.plan();
    assert_eq!((outcome(&plan, "06.R0"), plan.is_blocked()), (SkippedOptional, false));
    // In an imported folder a wrong sum of the main table stops the plan.
    pc.tables[0].0[9] ^= 1;
    pc.source = TableSource::ImportedFolder { same_pc: Tri::Yes };
    assert!(pc.plan().is_blocked());
}

#[test]
fn tables_of_another_pc_are_refused() {
    let mut pc = simple(CpuCodename::Haswell, []);
    pc.source = TableSource::ImportedFolder { same_pc: Tri::No };
    assert_eq!(notice(&pc.plan(), "06.R0"), Some("acpi.otherComputer"));
    pc.source = TableSource::ImportedFolder { same_pc: Tri::Unknown };
    assert_eq!((notice(&pc.plan(), "06.R0"), pc.plan().is_blocked()), (Some("acpi.checkComputer"), false));
}

#[test]
fn t28_the_same_input_gives_the_same_plan() {
    let pc = touch_laptop(Vec::new());
    assert_eq!(pc.plan(), pc.plan());
    let json = serde_json::to_string(&pc.plan()).unwrap();
    assert_eq!(serde_json::from_str::<AcpiPlan>(&json).unwrap(), pc.plan());
}

#[test]
fn battery_hint_has_three_answers() {
    let hint = |fields: Vec<u8>| simple(CpuCodename::Haswell, [fields]).plan().hints.ec_has_wide_fields;
    assert_eq!(hint(region(*b"ECOR", 3, 0, &[(*b"AAAA", 8), (*b"BBBB", 1)])), Tri::No);
    assert_eq!(hint(region(*b"ECOR", 3, 0, &[(*b"AAAA", 8), (*b"BBBB", 16)])), Tri::Yes);
    // Wide fields in main memory are normal.
    assert_eq!(hint(region(*b"MEMO", 0, 0, &[(*b"AAAA", 32)])), Tri::No);
    let unread = [b"NOPE".to_vec(), region(*b"ECOR", 3, 0, &[(*b"AAAA", 16)])].concat();
    assert_eq!(hint(device(*b"DARK", unread)), Tri::Unknown);
}

/// Only batteries that are certainly there count. Many laptops describe a second one and
/// switch it off while they run.
#[test]
fn two_batteries_are_told_only_if_they_are_there() {
    let battery = |place: &[u8; 4], status: Vec<u8>| device(*place, join([hid("PNP0C0A"), status]));
    let told = |second: Vec<u8>, laptop: bool| {
        let body = join([battery(b"BAT0", name(*b"_STA", int(0x1F))), second]);
        let pc = if laptop { TestPc::laptop(CpuCodename::CometLakeU, body) } else { TestPc::desktop(CpuCodename::CometLakeS, body) };
        notice(&pc.plan(), "06.R5.13").map(str::to_owned)
    };
    assert_eq!(told(battery(b"BAT1", vec![]), true).as_deref(), Some("acpi.twoBatteries"));
    assert_eq!(told(vec![], true), None);
    assert_eq!(told(battery(b"BAT1", name(*b"_STA", int(0))), true), None);
    let asks = join([region(*b"ECOR", 3, 0, &[(*b"BATP", 8)]), battery(b"BAT1", method(*b"_STA", 0, give(b"BATP".to_vec())))]);
    assert_eq!(told(asks, true), None);
    assert_eq!(told(battery(b"BAT1", vec![]), false), None);
}

#[test]
fn nothing_private_prints() {
    let pc = simple(CpuCodename::Haswell, []);
    assert!(format!("{:?}", pc.tables[0]).starts_with("RawTable("));
    let id = crate::structure_id(&pc.tables).unwrap();
    assert_eq!(format!("{id:?}"), "StructureId([hidden])");
    // Another memory address is the same structure, another device is not.
    let id = |address, extra: Vec<u8>| {
        let body = join([region(*b"GNVS", 0, address, &[(*b"STAS", 8)]), extra]);
        crate::structure_id(&[dsdt(body)]).unwrap()
    };
    assert_eq!(id(0x7000_0000, vec![]), id(0x7100_0000, vec![]));
    assert_ne!(id(0x7000_0000, vec![]), id(0x7000_0000, name(*b"ABCD", int(1))));
}
