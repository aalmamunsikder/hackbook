//! Damaged and hostile tables (T-27). Nothing here may panic, hang or grow without limit.

use hackbook_types::*;

use super::fixtures::*;
use crate::aml::reader::read;
use crate::aml::Stop;
use crate::aml::writer::*;
use crate::table::{load, RawTable, TableSource};

/// A PC that makes as many rules as possible look at the tables.
pub fn busy_pc() -> TestPc {
    let hub = device(*b"RHUB", join([adr(0), method(*b"_STA", 0, give(int(15)))]));
    let touch = device(*b"TPD0", join([name(*b"_HID", text("TEST0001")), name(*b"_CID", eisa("PNP0C50"))]));
    let init = method(*b"_INI", 0, join([asks_for("Windows 2015"), asks_for("Windows 2013")]));
    let bridge = lpcb(two_clocks().into_iter().chain([
        controller(None),
        region(*b"ECOR", 3, 0, &[(*b"BATT", 16), (*b"FAN0", 8)]),
    ]));
    let members = [
        bridge,
        init,
        touch,
        device(*b"GFX0", adr(0x2_0000)),
        device(*b"XHC_", join([adr(0x14_0000), hub])),
        name(*b"PKG_", package(vec![int(1), text("text"), package(vec![b"LPCB".to_vec()])])),
    ];
    let maybe = when(equal(b"STAS", int(1)), scope(&p("\\_SB"), device(*b"MAY0", adr(5))));
    let mut pc = TestPc::laptop(CpuCodename::IceLakeU, join([switch(), processors(3), pci0(members), maybe]));
    pc = pc.igpu(GpuFamily::IceLake).bridge(0xA30D).with(function("0000:00:14.0", 0x8086, 0x34ED, 0x0C_0330));
    pc.with_table(madt(&[(1, true), (0, false)]))
}

#[test]
fn the_sample_uses_most_rules() {
    let plan = busy_pc().plan();
    assert!(!plan.is_blocked(), "{:?}", plan.results);
    let all = ["EC", "USBX", "PLUG", "AWAC", "PMC", "PNLF", "ALS0", "XOSI", "USBRHUB"];
    assert_eq!(files(&plan), all);
    assert_eq!((plan.patches.len(), plan.hints.ec_has_wide_fields), (2, Tri::Yes));
}

#[test]
fn a_table_may_end_at_every_byte() {
    let mut pc = busy_pc();
    let whole = pc.tables[0].0.clone();
    for length in 0..whole.len() {
        // As it was read: the header still tells the old length.
        pc.tables[0] = RawTable(whole[..length].to_vec());
        assert!(pc.plan().is_blocked(), "{length}");
        // With a header that fits, so that the reader has to deal with it.
        if length >= 36 {
            let mut cut = whole[..length].to_vec();
            cut[4..8].copy_from_slice(&(length as u32).to_le_bytes());
            fix_checksum(&mut cut);
            pc.tables[0] = RawTable(cut);
            check_basics(&pc);
        }
    }
}

/// The same laptop, but the main table opens scopes too early, with nearly everything in them that our
/// other rules change. OpenCore changes only the firmware's tables, so our own one has to have it already.
fn early_pc() -> TestPc {
    let hub = device(*b"RHUB", join([adr(0), method(*b"_STA", 0, give(int(15)))]));
    let touch = device(*b"TPD0", join([name(*b"_HID", text("TEST0001")), name(*b"_CID", eisa("PNP0C50"))]));
    let init = method(*b"_INI", 0, join([asks_for("Windows 2015"), asks_for("Windows 2013")]));
    let does = |parent: &str, device: Vec<u8>| when(int(1), join([scope(&p(parent), device), vec![0x70, 0x01, 0x5B, 0x31]]));
    let body = join([
        switch(),
        processors(3),
        pci0([device(*b"GFX0", adr(0x2_0000)), lpcb(two_clocks().into_iter().chain([controller(None)]))]),
        does("\\_SB.PCI0", device(*b"I2C0", adr(0x15_0000))),
        does("\\_SB.PCI0", device(*b"XHC_", adr(0x14_0000))),
        scope(&p("\\_SB.PCI0.I2C0"), join([touch, init])),
        scope(&p("\\_SB.PCI0.XHC_"), hub),
    ]);
    let mut pc = busy_pc();
    pc.tables[0] = dsdt(body);
    pc
}

#[test]
fn what_moves_into_our_table_gets_the_other_changes_too() {
    let plan = early_pc().plan();
    assert!(!plan.is_blocked(), "{:?}", plan.results);
    let table = plan.tables.iter().find(|table| table.file_name.as_str() == "SSDT-SCOPES.aml").unwrap();
    let count = |seg: &[u8; 4]| table.bytes.windows(4).filter(|four| four == seg).count();
    assert_eq!((count(b"_OSI"), count(b"XOSI")), (0, 2), "{:?} {:?}", files(&plan), plan.results);
    assert!(files(&plan).contains(&"XOSI"));
    // No change that OpenCore could not make.
    assert!(plan.patches.iter().all(|patch| patch.table.oem_table_id != *b"SCOPES\0\0"));
}

#[test]
fn random_changes_do_no_harm() {
    let mut random = Random(0x4841_434B_424F_4F4B);
    let clean = busy_pc();
    for round in 0..4500 {
        let mut pc = if round % 3 == 2 { early_pc() } else { busy_pc() };
        let bytes = &mut pc.tables[0].0;
        for _ in 0..1 + round % 8 {
            let at = 36 + random.next(bytes.len() - 36);
            // Every second change uses a byte with a meaning, which gets further.
            let special = [0x5B, 0x10, 0x14, 0x82, 0xA0, 0x2F, 0x5E, 0x5C, 0xFF, 0x3F, 0x00, 0x86];
            bytes[at] = if random.next(2) == 0 { special[random.next(12)] } else { random.next(256) as u8 };
        }
        fix_checksum(bytes);
        check_basics(&pc);
    }
    assert_eq!(clean.plan(), busy_pc().plan());
}

/// Another table opens scopes of what the main table moves. Whatever it holds, the repair of the main table stays.
#[test]
fn another_table_never_stops_the_repair() {
    let mut random = Random(0x5C09E5);
    let touch = scope(&p("\\_SB.PCI0.I2C0.TPD0"), join([region(*b"AREA", 0, 0x1000, &[(*b"BITS", 8)]), method(*b"_STA", 0, give(int(15)))]));
    let hub = scope(&p("\\_SB.PCI0.XHC.RHUB"), join([device(*b"HS01", adr(1)), when(int(1), device(*b"HS02", adr(2)))]));
    let port = scope(&p("\\_SB.PCI0.XHC.RHUB.HS01"), name(*b"_UPC", package(vec![int(255), int(3), int(0), int(0)])));
    let body = join([touch, hub, port]);
    let repair = |other: RawTable| {
        let plan = early_pc().with_table(other).plan();
        let result = result(&plan, "06.R3");
        (result.outcome, plan.patches.iter().filter(|patch| patch.comment.ends_with("is read later")).count(), result.reason.clone())
    };
    assert_eq!((repair(ssdt("MORE", Vec::new())).1, repair(ssdt("MORE", body.clone())).1), (2, 5));
    for round in 0..1500 {
        let mut other = ssdt("MORE", body.clone());
        for _ in 0..1 + round % 4 {
            let at = 36 + random.next(body.len());
            let special = [0x5B, 0x10, 0x14, 0x82, 0xA0, 0x2F, 0x5E, 0x5C, 0x08, 0x06, 0x00, 0x81];
            other.0[at] = if random.next(2) == 0 { special[random.next(12)] } else { random.next(256) as u8 };
        }
        fix_checksum(&mut other.0);
        let found = repair(other.clone());
        assert!(found.0 == AcpiOutcome::Generated && found.1 >= 2, "{round}: {found:?} {:02X?}", other.0);
    }
}

#[test]
fn pure_noise_does_no_harm() {
    let mut random = Random(7);
    for round in 0..500 {
        let body = (0..random.next(3000)).map(|_| random.next(256) as u8).collect();
        let mut pc = busy_pc().with_table(ssdt("NOISE", body));
        check_basics(&pc);
        if round % 5 == 0 {
            pc.tables.swap_remove(0);
            assert!(pc.plan().is_blocked());
        }
    }
}

/// What must hold for every plan, whatever the tables contain.
fn check_basics(pc: &TestPc) {
    let plan = pc.plan();
    if plan.is_blocked() {
        assert!(plan.tables.is_empty() && plan.patches.is_empty() && plan.deletes.is_empty());
        return;
    }
    assert!(!plan.tables.is_empty());
    for table in &plan.tables {
        assert_eq!((&table.bytes[..4], crate::table::checksum(&table.bytes)), (&b"SSDT"[..], 0));
    }
    assert!(plan.patches.iter().all(|patch| !patch.find.is_empty() && patch.find.len() == patch.replace.len()));
    // The table and its rename only ever come together.
    let renames_osi = plan.patches.iter().any(|patch| *patch.replace == *b"XOSI");
    assert_eq!(renames_osi, files(&plan).contains(&"XOSI"));
}

#[test]
fn deep_and_wide_tables_stay_within_limits() {
    let start = work();
    // 5000 blocks inside each other. Only the last bytes are real blocks of code.
    let deep = (0..5000).fold(Vec::new(), |body, _| when(int(1), body));
    let calls = [vec![0x92; 100_000], vec![1]].concat();
    let long_name = [vec![0x08, 0x2F, 0xFF], b"ABCD".repeat(255), vec![0]].concat();
    let up = [vec![0x10, 0x4F, 0xFF], vec![b'^'; 4094]].concat();
    let many = join((0..200_000u32).map(|n| {
        let letter = |shift: u32| b'A' + (n / shift % 26) as u8;
        name([letter(17_576), letter(676), letter(26), letter(1)], int(1))
    }));
    // A scope that climbs up from the deepest place, again and again.
    let climbing = (0..45).fold(b"NONE".repeat(50_000), |body, _| {
        [vec![0x5B, 0x82], package_length(body.len() + 4), b"DEEP".to_vec(), body].concat()
    });
    for body in [deep, calls, long_name, up, many, climbing, vec![0xFF; 1 << 20], vec![0; 1 << 20]] {
        check_basics(&busy_pc().with_table(ssdt("BIG", body)));
    }
    if let (Some(start), Some(end)) = (start, work()) {
        assert!((end - start).as_secs() < 40, "{:?}", end - start);
    }
}

/// How long this thread has really worked. The time on the clock also counts the waiting on a
/// busy computer. `None` where the system does not say.
fn work() -> Option<std::time::Duration> {
    let text = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    text.split(' ').next()?.parse().ok().map(std::time::Duration::from_nanos)
}

#[test]
fn too_much_or_too_little_is_refused() {
    let reason = |tables: Vec<RawTable>| {
        let mut pc = busy_pc();
        pc.tables = tables;
        let plan = pc.plan();
        assert!(plan.is_blocked());
        plan.results[0].reason.as_str().to_owned()
    };
    let main = || dsdt(pci0([]));
    assert_eq!(reason(vec![]), "acpi.reason.noMainTable");
    assert_eq!(reason(vec![main(), dsdt(vec![])]), "acpi.reason.severalMainTables");
    assert_eq!(reason(vec![main(), RawTable(vec![1, 2, 3])]), "acpi.reason.tableCutOff");
    assert_eq!(reason(vec![main(), RawTable(vec![0; 17 << 20])]), "acpi.reason.tablesTooLarge");
}

#[test]
fn unread_areas_are_never_taken_for_empty() {
    // `NOPE` is declared nowhere, so nobody knows how many arguments follow.
    let hidden = [b"NOPE".to_vec(), device(*b"EC__", hid("PNP0C09")), hid("PNP0B00")].concat();
    let tables = [dsdt(pci0([lpcb([])])), ssdt("DARK", scope(&p("\\_SB.PCI0.LPCB"), hidden))];
    let tables = load(&tables, TableSource::LivePc).unwrap().tables;
    let stop = Stop::never();
    let ns = read(&tables, &stop).unwrap();
    assert_eq!(ns.exists(&p("\\_SB.PCI0.LPCB.EC")), Tri::Unknown);
    assert_eq!(ns.exists(&p("\\_SB.PCI0.LPCB.ABC")), Tri::No);
    assert_eq!(ns.exists(&p("\\_SB.PCI0.LPCB")), Tri::Yes);
    assert!(ns.may_mention("PNP0C09") && ns.may_mention("PNP0B00") && !ns.may_mention("ACPI000E"));
}
