//! A short mark for "are these still the same tables?" (06, R0.7).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::aml::reader::read;
use crate::aml::Stop;
use crate::table::{load, RawTable, TableSource};

/// Changes when names or nesting in the tables change, for example with a BIOS update.
/// Memory addresses, which the firmware writes anew at every start, do not count.
///
/// It can tell PCs apart, so it does not print. Keep it with the saved build only,
/// never in logs, reports or messages.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StructureId(String);

impl fmt::Debug for StructureId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StructureId([hidden])")
    }
}

/// `None` if the tables can't be read.
pub fn structure_id(tables: &[RawTable]) -> Option<StructureId> {
    let loaded = load(tables, TableSource::LivePc).ok()?;
    let stop = Stop::never();
    let ns = read(&loaded.tables, &stop).ok()?;
    // FNV-1a with 64 bits. This is no protection against forgery and needs none.
    let mut sum: u64 = 0xcbf2_9ce4_8422_2325;
    let mut add = |bytes: &[u8]| bytes.iter().for_each(|b| sum = (sum ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
    for table in loaded.tables.iter().filter(|table| table.has_code()) {
        add(&table.signature);
        add(&table.oem_table_id);
    }
    for node in &ns.nodes {
        add(&[node.table as u8]);
        add(ns.path_of(node.path).0.concat().as_slice());
    }
    Some(StructureId(format!("{sum:016x}")))
}
