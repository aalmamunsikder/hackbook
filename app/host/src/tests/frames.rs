use std::fs;
use std::io::{self, ErrorKind, Write};

use hackbook_acpi::RawTable;
use hackbook_prepare::{AcpiTables, PcTables, TableFolder, TablesError};

use super::TestFolder;
use crate::frames::{read_start, read_tables, write_error, write_start, write_tables, FrameError};
use crate::helper::{asked, nobody_listens, serve, Asked, HELPER_ARGUMENT};

fn read(mut bytes: &[u8]) -> Result<Vec<RawTable>, FrameError> {
    read_start(&mut bytes)?;
    read_tables(&mut bytes)
}

fn table(name: &[u8; 4], more: usize) -> RawTable {
    RawTable([name.as_slice(), &vec![7; more]].concat())
}

fn answer(tables: &[RawTable]) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_start(&mut bytes).unwrap();
    write_tables(&mut bytes, tables).unwrap();
    bytes
}

#[test]
fn tables_arrive_as_they_were_sent() {
    let tables = vec![table(b"DSDT", 5000), table(b"SSDT", 40), table(b"SSDT", 0)];
    assert_eq!(read(&answer(&tables)), Ok(tables));
}

#[test]
fn errors_arrive() {
    let known = [TablesError::NeedsRights, TablesError::NoFolder, TablesError::Empty, TablesError::TooLarge];
    for error in known.into_iter().chain([TablesError::Disk(ErrorKind::Other)]) {
        let mut bytes = Vec::new();
        write_start(&mut bytes).unwrap();
        write_error(&mut bytes, error).unwrap();
        assert_eq!(read(&bytes), Err(FrameError::Tables(error)));
        bytes.push(0);
        assert_eq!(read(&bytes), Err(FrameError::Broken));
    }
}

#[test]
fn a_cut_answer_is_never_used() {
    let whole = answer(&[table(b"DSDT", 60), table(b"SSDT", 9)]);
    assert_eq!(read(&[]), Err(FrameError::NothingCame));
    for end in 1..whole.len() {
        assert_eq!(read(&whole[..end]), Err(FrameError::Broken), "{end}");
    }
}

#[test]
fn the_reader_does_not_trust_what_it_reads() {
    let start = || b"HKBKTBL1".to_vec();
    let broken = |bytes: Vec<u8>, why: &str| assert_eq!(read(&bytes), Err(FrameError::Broken), "{why}");
    broken(b"HKBKTBL2.".to_vec(), "another start");
    broken([start(), b"T\xff\xff\xff\xffDSDT".to_vec()].concat(), "a length of 4 GB");
    broken([start(), b"T\x01\x00\x80\x00DSDT".to_vec()].concat(), "one byte more than allowed");
    broken([start(), b"T\x02\x00\x00\x00DS.\x01\0\0\0".to_vec()].concat(), "too short for a table");
    broken([start(), b".\0\0\0\0".to_vec()].concat(), "no tables");
    broken([start(), b"!\x09".to_vec()].concat(), "an unknown error");
    broken([start(), b"?".to_vec()].concat(), "an unknown part");
    broken([answer(&[table(b"DSDT", 1)]), b"T".to_vec()].concat(), "more after the end");

    let mut wrong_count = answer(&[table(b"DSDT", 1)]);
    let at = wrong_count.len() - 4;
    wrong_count[at] = 2;
    broken(wrong_count, "another number of tables");

    for name in [b"MSDM", b"SLIC", b"BGRT", b"TPM2"] {
        broken(answer(&[table(b"DSDT", 1), table(name, 1)]), "a table that is never sent");
    }
    broken(answer(&vec![table(b"SSDT", 0); 513]), "too many");
    assert_eq!(read(&answer(&vec![table(b"SSDT", 0); 512])).unwrap().len(), 512);
    let large = 6 << 20;
    broken(answer(&[table(b"DSDT", large), table(b"SSDT", large), table(b"SSDT", large)]), "too much");
}

/// The helper as it runs with rights, but on a made-up folder.
#[test]
fn the_helper_sends_what_it_may_read() {
    let folder = TestFolder::new();
    for (name, text) in [
        ("DSDT", "DSDT main"),
        ("SSDT10", "SSDT ten"),
        ("SSDT2", "SSDT two"),
        ("MSDM", "MSDM made-up-licence"),
        ("SLIC", "SLIC made-up-licence"),
        ("BGRT", "BGRT made-up-picture"),
        ("TPM2", "TPM2 made-up-log"),
        ("notes", "nothing"),
    ] {
        fs::write(folder.0.join(name), text).unwrap();
    }
    fs::create_dir(folder.0.join("dynamic")).unwrap();
    fs::write(folder.0.join("dynamic/SSDT99"), "SSDT dynamic").unwrap();

    let source = TableFolder::live(&folder.0);
    let mut out = Vec::new();
    serve(&source, &mut out, &|| false).unwrap();
    assert!(!String::from_utf8_lossy(&out).contains("made-up"));
    let tables = read(&out).unwrap();
    assert_eq!(tables, [b"DSDT main".to_vec(), b"SSDT two".to_vec(), b"SSDT ten".to_vec()].map(RawTable));
    // The same as reading the folder without the detour.
    assert_eq!(tables, source.read(&|| false).unwrap().tables);

    let mut out = Vec::new();
    serve(&TableFolder::live(folder.0.join("missing")), &mut out, &|| false).unwrap();
    assert_eq!(read(&out), Err(FrameError::Tables(TablesError::NoFolder)));
}

#[test]
fn the_helper_ends_when_nobody_listens() {
    struct Closed;
    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    struct NotRead;
    impl AcpiTables for NotRead {
        fn read(&self, _: &dyn Fn() -> bool) -> Result<PcTables, TablesError> {
            panic!("it must end before it reads anything")
        }
    }
    assert_eq!(serve(&NotRead, &mut Closed, &|| false).unwrap_err().kind(), ErrorKind::BrokenPipe);

    let (listener, out) = io::pipe().unwrap();
    assert!(!nobody_listens(&out));
    drop(listener);
    assert!(nobody_listens(&out));

    let folder = TestFolder::new();
    fs::write(folder.0.join("DSDT"), "DSDT main").unwrap();
    let mut out = Vec::new();
    serve(&TableFolder::live(&folder.0), &mut out, &|| true).unwrap();
    assert_eq!(out, b"HKBKTBL1");
}

#[test]
fn only_the_one_argument_starts_the_helper() {
    let ask = |arguments: &[&str]| asked(arguments.iter().map(Into::into));
    assert_eq!(ask(&[HELPER_ARGUMENT]), Asked::Yes);
    for normal in [&[][..], &["--help"], &["file.txt", "--hackbook-read-table"]] {
        assert_eq!(ask(normal), Asked::No);
    }
    for wrong in [&[HELPER_ARGUMENT, "/etc"][..], &["/etc", HELPER_ARGUMENT], &[HELPER_ARGUMENT, HELPER_ARGUMENT]] {
        assert_eq!(ask(wrong), Asked::Wrongly);
    }
}
