//! Deep sleep: what the tables say, and when they say nothing.

use hackbook_types::DeepSleep::{self, *};

use super::fixtures::*;
use crate::aml::writer::*;
use crate::{deep_sleep, RawTable};

/// The FADT with its flags. `light`: bit 21, `LOW_POWER_S0_IDLE_CAPABLE`.
fn facp(light: bool) -> RawTable {
    let mut body = vec![0; 244 - 36];
    body[112 - 36..116 - 36].copy_from_slice(&(0x0000_84A5_u32 | u32::from(light) << 21).to_le_bytes());
    let mut bytes = table(FIRMWARE, "FACP", 6, body);
    bytes[..4].copy_from_slice(b"FACP");
    fix_checksum(&mut bytes);
    RawTable(bytes)
}

fn state(state: &[u8; 4]) -> Vec<u8> {
    name(*state, package(vec![int(5), int(0), int(0), int(0)]))
}

fn plain() -> RawTable {
    dsdt(join([state(b"_S0_"), state(b"_S4_"), state(b"_S5_")]))
}

fn with_s3() -> RawTable {
    dsdt(join([state(b"_S0_"), state(b"_S3_")]))
}

#[test]
fn the_tables_say_which_sleep_there_is() {
    let says = |tables: &[RawTable]| deep_sleep(tables);
    assert_eq!(says(&[plain(), ssdt("Cpu", state(b"XYZ3")), facp(true)]), NotFound);
    // Without the flag too: the sleep is missing all the same.
    assert_eq!(says(&[plain(), facp(false)]), NotFound);
    assert_eq!(says(&[with_s3(), facp(false)]), Found);
    assert_eq!(says(&[with_s3(), facp(true)]), LightPreferred);
    // In another table, and where only a setting of the BIOS brings it in.
    assert_eq!(says(&[plain(), ssdt("Sleep", state(b"_S3_")), facp(false)]), Found);
    let hidden = dsdt(join([name(*b"SS3_", int(0)), when(equal(b"SS3_", int(1)), state(b"_S3_"))]));
    assert_eq!(says(&[hidden, facp(true)]), LightPreferred);
}

/// Everything that is not certain stays silent.
#[test]
fn a_doubt_is_never_no_sleep() {
    let unknown = |tables: &[RawTable]| assert_eq!(deep_sleep(tables), DeepSleep::Unknown);
    unknown(&[]);
    unknown(&[plain()]);
    unknown(&[ssdt("Cpu", state(b"XYZ3")), facp(true)]);
    // A table that ends too early, one with a wrong sum, and one with an area that nobody can read.
    let mut short = ssdt("Cpu", state(b"XYZ3"));
    short.0.pop();
    unknown(&[plain(), short, facp(true)]);
    let mut wrong = ssdt("Cpu", state(b"XYZ3"));
    wrong.0[9] ^= 1;
    unknown(&[plain(), wrong, facp(true)]);
    unknown(&[plain(), ssdt("Odd", vec![0x5B, 0xFF, 1, 2, 3]), facp(true)]);
    let mut flags = facp(true);
    flags.0[9] ^= 1;
    unknown(&[plain(), flags]);
    // Somebody has changed the names for OpenCore.
    unknown(&[dsdt(join([state(b"_S0_"), state(b"XPRW")])), facp(true)]);
}
