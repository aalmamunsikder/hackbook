//! Windows as we think that it answers. No table is from a real PC.

use std::cell::{Cell, RefCell};

use hackbook_prepare::TablesError;

use crate::windows::{collect, Source};
use crate::AdminError;

fn table(name: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0u8; 36];
    bytes[..4].copy_from_slice(name);
    bytes[4..8].copy_from_slice(&(36 + content.len() as u32).to_le_bytes());
    bytes.extend(content);
    bytes
}

struct Fake {
    names: Vec<[u8; 4]>,
    tables: Vec<Vec<u8>>,
    saved: Vec<(&'static str, Vec<u8>)>,
    asked: RefCell<Vec<[u8; 4]>>,
}

impl Source for Fake {
    fn names(&self) -> Option<Vec<[u8; 4]>> {
        Some(self.names.clone()).filter(|names| !names.is_empty())
    }

    fn table(&self, name: [u8; 4]) -> Option<Vec<u8>> {
        self.asked.borrow_mut().push(name);
        self.tables.iter().find(|table| table.starts_with(&name)).cloned()
    }

    fn saved(&self, key: &str) -> Option<Vec<Vec<u8>>> {
        Some(self.saved.iter().filter(|(own, _)| *own == key).map(|(_, table)| table.clone()).collect())
    }
}

/// A PC with three SSDTs. The list of the firmware has seven lines.
fn pc() -> Fake {
    let names = [*b"FACP", *b"APIC", *b"SSDT", *b"SSDT", *b"MSDM", *b"HPET", *b"SSDT"];
    let list: Vec<u8> = (1..=7u64).chain([0]).flat_map(u64::to_le_bytes).collect();
    let ssdt = |number: u8| table(b"SSDT", &[number]);
    Fake {
        names: names.to_vec(),
        tables: vec![table(b"XSDT", &list), table(b"DSDT", b"d"), table(b"FACP", b"f"), table(b"APIC", b"a"), table(b"HPET", b"h"), ssdt(1), table(b"MSDM", b"SECRET")],
        saved: vec![("SSDT", ssdt(1)), ("SSD1", ssdt(2)), ("SSD2", ssdt(3)), ("DSDT", table(b"DSDT", b"d"))],
        asked: RefCell::default(),
    }
}

fn read(pc: &Fake) -> Result<Vec<Vec<u8>>, AdminError> {
    Ok(collect(pc, &|| false)?.into_iter().map(|table| table.0).collect())
}

fn without(pc: &mut Fake, name: &[u8; 4]) {
    pc.tables.retain(|table| !table.starts_with(name));
}

#[test]
fn all_tables_from_both_places() {
    let pc = pc();
    let expected = [
        table(b"DSDT", b"d"), table(b"SSDT", &[1]), table(b"SSDT", &[2]), table(b"SSDT", &[3]), table(b"FACP", b"f"), table(b"APIC", b"a"), table(b"HPET", b"h"),
    ];
    assert_eq!(read(&pc).unwrap(), expected);
}

#[test]
fn private_tables_are_never_asked_for() {
    let mut pc = pc();
    pc.names.extend([*b"SLIC", *b"BGRT", *b"TPM2"]);
    read(&pc).unwrap();
    assert!(pc.asked.borrow().iter().all(|name| ![*b"MSDM", *b"SLIC", *b"BGRT", *b"TPM2"].contains(name)));
}

#[test]
fn a_part_is_never_enough() {
    let broken = |change: &dyn Fn(&mut Fake)| {
        let mut pc = pc();
        change(&mut pc);
        assert_eq!(read(&pc), Err(AdminError::Incomplete));
    };
    // The registry has too few or too many, or tables of another start.
    broken(&|pc| pc.saved.truncate(2));
    broken(&|pc| pc.saved.push(("SSD3", table(b"SSDT", &[4]))));
    broken(&|pc| pc.saved[0].1 = table(b"SSDT", &[9]));
    broken(&|pc| pc.saved[1].1.push(0));
    broken(&|pc| pc.saved.clear());
    // Windows does not give what it has named, or gives something that is cut off.
    for name in [b"DSDT", b"SSDT", b"HPET", b"XSDT"] {
        broken(&|pc| without(pc, name));
    }
    broken(&|pc| pc.tables[4].truncate(36));
    broken(&|pc| pc.names.clear());
    // More tables than names, and nothing in the registry explains it.
    broken(&|pc| {
        pc.names.pop();
        pc.names.pop();
        pc.saved.pop();
        pc.saved.pop();
    });
    // Two of a kind that the plan looks into.
    broken(&|pc| pc.names.push(*b"APIC"));
}

/// Nobody knows yet whether Windows repeats equal names.
#[test]
fn names_that_come_only_once() {
    let mut pc = pc();
    pc.names = vec![*b"DSDT", *b"FACP", *b"FACS", *b"APIC", *b"SSDT", *b"MSDM", *b"HPET"];
    assert_eq!(read(&pc).unwrap().len(), 7);
    pc.saved.retain(|(key, _)| *key != "SSD2");
    assert_eq!(read(&pc), Err(AdminError::Incomplete));
}

#[test]
fn a_pc_with_one_ssdt_needs_no_registry() {
    let list: Vec<u8> = (1..=2u32).flat_map(u32::to_le_bytes).collect();
    let mut pc = Fake {
        names: vec![*b"FACP", *b"SSDT"],
        // Very old firmware has only the short list.
        tables: vec![table(b"RSDT", &list), table(b"DSDT", b"d"), table(b"SSDT", b"s"), table(b"FACP", b"f")],
        saved: vec![],
        asked: RefCell::default(),
    };
    assert_eq!(read(&pc).unwrap().len(), 3);
    pc.names.pop();
    pc.tables[0] = table(b"RSDT", &1u32.to_le_bytes());
    assert_eq!(read(&pc).unwrap().len(), 2);
}

#[test]
fn stopping_and_limits() {
    let left = Cell::new(3);
    let stopped = || {
        left.set(left.get() - 1);
        left.get() <= 0
    };
    assert_eq!(collect(&pc(), &stopped).unwrap_err(), AdminError::Stopped);
    let mut pc = pc();
    without(&mut pc, b"HPET");
    pc.tables.push(table(b"HPET", &vec![0; 9 << 20]));
    assert_eq!(read(&pc), Err(AdminError::Tables(TablesError::TooLarge)));
    assert_eq!(TablesError::from(AdminError::Incomplete), TablesError::Disk(std::io::ErrorKind::InvalidData));
}
