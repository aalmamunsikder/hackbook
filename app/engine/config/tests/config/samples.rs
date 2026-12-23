//! Whole files for three PCs, read back and compared line by line with a saved copy, so
//! that a change of any setting is seen in review. After a wanted change, run the tests with
//! `HACKBOOK_UPDATE_SAMPLES=1` and read the difference. The PCs and serial numbers are made up.

use std::path::Path;

use hackbook_config::plist;
use hackbook_config::schema::OcConfig;

use crate::pcs::*;

fn compare(name: &str, case: &Case) {
    let output = case.ok();
    let bytes = output.plist.expose();
    let read = plist::read(bytes).unwrap();
    let config = OcConfig::read(&read).unwrap();
    assert_eq!(config, output.config);
    // All eight sections, and nothing that OpenCore would call unknown at the top.
    let sections: Vec<_> = read.as_dict().unwrap().keys().map(String::as_str).collect();
    assert_eq!(sections, ["ACPI", "Booter", "DeviceProperties", "Kernel", "Misc", "NVRAM", "PlatformInfo", "UEFI"]);

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples").join(name);
    if std::env::var_os("HACKBOOK_UPDATE_SAMPLES").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
    }
    let saved = std::fs::read_to_string(&path).unwrap();
    let made = String::from_utf8(bytes.clone()).unwrap();
    let difference = saved.lines().zip(made.lines()).position(|(old, new)| old != new);
    assert!(saved == made, "{name} differs from the saved copy at line {:?}", difference.map(|line| line + 1));
}

#[test]
fn intel_desktop() {
    compare("intel-desktop.plist", &comet_lake_desktop());
}

#[test]
fn ryzen_pc() {
    compare("ryzen-desktop.plist", &ryzen_desktop());
}

#[test]
fn ice_lake_portable() {
    compare("ice-lake-laptop.plist", &ice_lake_laptop());
}
