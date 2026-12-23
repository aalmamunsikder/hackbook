//! Reads the PC that the tests run on, on Windows. The answers differ from PC to PC, so this checks only what is true for
//! each of them, and prints the rest. No made-up value is in here.
#![cfg(windows)]

use hackbook_host::AdminTables;
use std::path::Path;

#[test]
fn the_check_and_the_hardware_tables_work_here() {
    let pc = hackbook_core::pc::check(Path::new("/")).unwrap();
    let profile = &pc.detection.profile;
    println!("processor: {:?}", profile.cpu);
    println!("shape: {:?}, start: {:?}, safe start: {:?}", profile.form_factor, profile.firmware.boot_mode, profile.firmware.secure_boot);
    println!("{} drives, {} graphics, {} USB controllers, {} PCI", profile.drives.len(), profile.gpus.len(), profile.usb.len(), profile.pci.len());
    println!("questions {:?}, problems {:?}", pc.detection.questions, pc.detection.issues);
    assert!(!profile.drives.is_empty(), "Windows runs from somewhere");

    // Without administrator rights and without a part missing.
    let read = AdminTables::of_this_app().unwrap().ask(&|| false).expect("the hardware tables are read");
    let names: Vec<_> = read.tables.iter().map(|t| String::from_utf8_lossy(&t.0[..4]).into_owned()).collect();
    println!("tables: {names:?}");
    assert_eq!(names[0], "DSDT");
    for table in &read.tables {
        assert_eq!(table.0.len(), u32::from_le_bytes(table.0[4..8].try_into().unwrap()) as usize);
    }

    // The names of a person and of the PC never get into the report.
    let text = serde_json::to_string(&pc.detection).unwrap();
    for name in ["USERNAME", "COMPUTERNAME"] {
        let value = std::env::var(name).unwrap();
        assert!(!text.contains(&value), "{name} is in the report");
    }
}
