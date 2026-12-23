//! Finds a byte pattern that changes one name at one place only (06, R6).

use std::ops::Range;

use hackbook_types::{AcpiPatch, Bytes, TableFilter};

use crate::aml::Seg;
use crate::rules::Rename;
use crate::simulate::matches;
use crate::table::{Table, HEADER};

const SHORTEST: usize = 8;
const LONGEST: usize = 48;

/// Renames the name at `place` of table `at`. `tables` must already contain all
/// earlier patches. `None` if no safe pattern exists.
pub(crate) fn targeted(
    tables: &[Table],
    at: usize,
    place: usize,
    to: &Seg,
    volatile: &[(usize, Range<usize>)],
    comment: &str,
) -> Option<Rename> {
    let table = tables.get(at)?;
    let fixed = |byte: usize| {
        (HEADER..table.bytes.len()).contains(&byte) && !volatile.iter().any(|(t, area)| *t == at && area.contains(&byte))
    };
    if !(place..place.checked_add(4)?).all(fixed) {
        return None;
    }
    let filter = TableFilter { signature: table.signature, oem_table_id: table.oem_table_id, length: 0 };
    // Another table with the same names in its header would be patched too, so it counts.
    let same_table = tables.iter().filter(|t| matches(&filter, t));
    let name = table.bytes.get(place..place + 4)?;
    // Every pattern contains the name, so only places with these letters can fit.
    let same_name: Vec<(&Table, usize)> = same_table
        .flat_map(|t| t.bytes.windows(4).enumerate().filter(|(_, four)| *four == name).map(move |(hit, _)| (t, hit)))
        .collect();
    let unique = |area: &Range<usize>| {
        let find = table.bytes.get(area.clone()).unwrap_or_default();
        let before = place - area.start;
        let fits = |(t, hit): &&(&Table, usize)| {
            let start = hit.checked_sub(before);
            start.and_then(|start| t.bytes.get(start..start + area.len())).is_some_and(|part| part == find)
        };
        same_name.iter().filter(fits).take(2).count() == 1
    };
    let mut area = place..place + 4;
    let good = |area: &Range<usize>| area.len() >= SHORTEST && unique(area);
    while !good(&area) && area.len() < LONGEST && fixed(area.end) {
        area.end += 1;
    }
    if !good(&area) {
        // To the right alone it does not work, so keep a short piece and go left.
        area.end = area.end.min(place + SHORTEST);
        while !good(&area) && area.len() < LONGEST && fixed(area.start.checked_sub(1)?) {
            area.start -= 1;
        }
        if !good(&area) {
            return None;
        }
    }
    let find = table.bytes.get(area.clone())?.to_vec();
    let name_at = place - area.start;
    let mut replace = find.clone();
    replace.get_mut(name_at..name_at + 4)?.copy_from_slice(to);
    let patch = AcpiPatch {
        comment: comment.to_owned(),
        table: filter,
        find: Bytes(find),
        replace: Bytes(replace),
        count: 1,
        ..AcpiPatch::default()
    };
    Some(Rename { patch, name_at, order: 1, replacement: None, interrupts: false })
}
