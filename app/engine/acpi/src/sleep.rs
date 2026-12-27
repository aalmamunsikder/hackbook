//! Whether the firmware offers the deep sleep that macOS uses.

use hackbook_types::{DeepSleep, Tri};

use crate::aml::{reader::read, Stop};
use crate::plan::patched;
use crate::table::{array, load, Loaded, RawTable, TableSource};

/// The object with the values for the sleep state S3. A PC has it only if it can do that.
/// Source: ACPI specification 6.5, section 7.4.2 (`\_Sx` states).
const S3: &[u8] = b"_S3_";
/// `LOW_POWER_S0_IDLE_CAPABLE`: bit 21 of the flags of the FADT, whose signature is `FACP`. "A one informs OSPM that the
/// platform is able to achieve power savings in S0 similar to or better than those typically achieved in S3."
/// Source: ACPI specification 6.5, table 5.9 (FADT format, `Flags` at byte 112) and table 5.10 (the flags).
const FLAGS: usize = 112;
const LOW_POWER_IDLE: u32 = 1 << 21;

/// `Unknown` as soon as anything is missing: a table that is damaged, an area in one that can't be read, no FADT, or tables
/// that somebody has changed for OpenCore. Such a build can have given `_S3_` another name.
///
/// `_S3_` counts wherever it stands, also under a condition: many BIOSes have a setting that switches it on. Names are
/// looked for in the bytes, so also in a place that no system would ever run.
pub fn deep_sleep(tables: &[RawTable]) -> DeepSleep {
    let Ok(Loaded { tables: all, bad_checksums: false }) = load(tables, TableSource::LivePc) else { return DeepSleep::Unknown };
    let whole = read(&all, &Stop::never()).is_ok_and(|ns| ns.is_whole() && patched(&ns, Tri::No) == Tri::No);
    let flags = all.iter().find(|table| table.signature == *b"FACP").filter(|table| table.checksum_ok()).and_then(|table| array(&table.bytes, FLAGS)).map(u32::from_le_bytes);
    let Some(flags) = flags.filter(|_| whole) else { return DeepSleep::Unknown };
    match all.iter().filter(|table| table.has_code()).any(|table| table.bytes.windows(S3.len()).any(|name| name == S3)) {
        false => DeepSleep::NotFound,
        true if flags & LOW_POWER_IDLE != 0 => DeepSleep::LightPreferred,
        true => DeepSleep::Found,
    }
}
