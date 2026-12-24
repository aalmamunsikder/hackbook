//! Finds a byte pattern that changes something at one place only (06, R6).

use std::ops::Range;

use hackbook_types::{AcpiPatch, Bytes, TableFilter};

use crate::aml::Seg;
use crate::rules::{Change, Rename};
use crate::simulate::matches;
use crate::table::{Table, HEADER};

const SHORTEST: usize = 8;
const LONGEST: usize = 48;
/// So many bytes a pattern may have around those that change.
const AROUND: usize = LONGEST - 4;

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
    replaced(tables, at, place, to, volatile, comment)
}

/// The same for any number of bytes.
pub(crate) fn replaced(
    tables: &[Table],
    at: usize,
    place: usize,
    to: &[u8],
    volatile: &[(usize, Range<usize>)],
    comment: &str,
) -> Option<Rename> {
    let size = to.len();
    let longest = size + AROUND;
    let table = tables.get(at)?;
    let fixed = |byte: usize| {
        (HEADER..table.bytes.len()).contains(&byte) && !volatile.iter().any(|(t, area)| *t == at && area.contains(&byte))
    };
    if size == 0 || !(place..place.checked_add(size)?).all(fixed) {
        return None;
    }
    let filter = TableFilter { signature: table.signature, oem_table_id: table.oem_table_id, length: 0 };
    // Another table with the same names in its header would be patched too, so it counts.
    let same_table = tables.iter().filter(|t| matches(&filter, t));
    let name = table.bytes.get(place..place + size)?;
    // Every pattern contains these bytes, so only places that have them can fit.
    let same_name: Vec<(&Table, usize)> = same_table
        .flat_map(|t| t.bytes.windows(size).enumerate().filter(|(_, same)| *same == name).map(move |(hit, _)| (t, hit)))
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
    let mut area = place..place + size;
    let good = |area: &Range<usize>| area.len() >= SHORTEST && unique(area);
    while !good(&area) && area.len() < longest && fixed(area.end) {
        area.end += 1;
    }
    if !good(&area) {
        // To the right alone it does not work, so keep a short piece and go left.
        area.end = area.end.min(place + size.max(SHORTEST));
        while !good(&area) && area.len() < longest && fixed(area.start.checked_sub(1)?) {
            area.start -= 1;
        }
        if !good(&area) {
            return None;
        }
    }
    let find = table.bytes.get(area.clone())?.to_vec();
    let name_at = place - area.start;
    let mut replace = find.clone();
    replace.get_mut(name_at..name_at + size)?.copy_from_slice(to);
    let patch = AcpiPatch {
        comment: comment.to_owned(),
        table: filter,
        find: Bytes(find),
        replace: Bytes(replace),
        count: 1,
        ..AcpiPatch::default()
    };
    Some(Rename { patch, name_at, order: 1, replacement: None, change: Change::Name })
}
