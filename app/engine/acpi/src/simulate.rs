//! Does to copies of the tables what OpenCore does at start-up (06, 2.3).

use hackbook_types::{AcpiDelete, AcpiPatch, TableFilter};

use crate::table::Table;

pub(crate) fn matches(filter: &TableFilter, table: &Table) -> bool {
    (filter.signature == [0; 4] || filter.signature == table.signature)
        && (filter.oem_table_id == [0; 8] || filter.oem_table_id == table.oem_table_id)
        && (filter.length == 0 || filter.length as usize == table.bytes.len())
}

/// Every place where the patch would change the table. OpenCore goes from left to
/// right and moves on by the length of the pattern after a hit. An entry that
/// OpenCore ignores, or that uses `base`, which we never write, gives no place.
pub(crate) fn places(patch: &AcpiPatch, table: &Table) -> Vec<usize> {
    let (find, size) = (&patch.find, patch.find.len());
    let mask_ok = |mask: &[u8]| mask.is_empty() || mask.len() == size;
    let usable = size > 0 && patch.replace.len() == size && mask_ok(&patch.mask) && mask_ok(&patch.replace_mask);
    if !usable || patch.base.is_some() || !matches(&patch.table, table) {
        return Vec::new();
    }
    let end = match patch.limit {
        0 => table.bytes.len(),
        limit => table.bytes.len().min(limit as usize),
    };
    let area = table.bytes.get(..end).unwrap_or_default();
    let fits = |part: &[u8]| {
        let wanted = |at: usize| patch.mask.get(at).copied().unwrap_or(0xFF);
        part.iter().zip(find.iter()).enumerate().all(|(at, (byte, find))| byte & wanted(at) == find & wanted(at))
    };
    let (mut found, mut skipped, mut at) = (Vec::new(), 0, 0);
    while let Some(part) = area.get(at..at + size) {
        if !fits(part) {
            at += 1;
            continue;
        }
        if skipped < patch.skip {
            skipped += 1;
        } else {
            found.push(at);
            if found.len() as u64 == u64::from(patch.count) {
                break;
            }
        }
        at += size;
    }
    found
}

/// Applies the patch to every table that it is for.
pub(crate) fn apply(patch: &AcpiPatch, tables: &mut [Table]) {
    for table in tables {
        for place in places(patch, table) {
            let target = table.bytes.iter_mut().skip(place).zip(patch.replace.iter()).enumerate();
            for (at, (byte, new)) in target {
                let mask = patch.replace_mask.get(at).copied().unwrap_or(0xFF);
                *byte = *byte & !mask | new & mask;
            }
        }
    }
}

/// Places of the tables that OpenCore removes.
pub(crate) fn deleted(delete: &AcpiDelete, tables: &[Table]) -> Vec<usize> {
    let hits = tables.iter().enumerate().filter(|(_, table)| matches(&delete.table, table)).map(|(at, _)| at);
    hits.take(if delete.all { usize::MAX } else { 1 }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aml::writer::{table, Maker};
    use hackbook_types::Bytes;

    fn sample(body: &[u8]) -> Table {
        Table::read(&table(Maker::SAMPLE, "TEST", 0, body.to_vec())).unwrap()
    }

    fn patch(find: &[u8], replace: &[u8]) -> AcpiPatch {
        AcpiPatch { find: Bytes::from(find), replace: Bytes::from(replace), ..AcpiPatch::default() }
    }

    #[test]
    fn search_goes_from_left_to_right_without_overlap() {
        let table = sample(b"aaaaaXaa");
        assert_eq!(places(&patch(b"aa", b"bb"), &table), [36, 38, 42]);
        let limited = AcpiPatch { skip: 1, count: 1, ..patch(b"aa", b"bb") };
        assert_eq!(places(&limited, &table), [38]);
        assert_eq!(places(&AcpiPatch { limit: 40, ..patch(b"aa", b"bb") }, &table), [36, 38]);
        // OpenCore ignores entries without a pattern or with different lengths.
        assert_eq!(places(&patch(b"", b""), &table), [0; 0]);
        assert_eq!(places(&patch(b"aa", b"b"), &table), [0; 0]);
    }

    #[test]
    fn masks_and_filters_count() {
        let mut tables = [sample(b"AB")];
        let mut masked = patch(b"A\0", b"\0C");
        masked.mask = Bytes::from([0xFF, 0]);
        masked.replace_mask = Bytes::from([0, 0xFF]);
        masked.table.signature = *b"DSDT";
        assert_eq!(places(&masked, &tables[0]), [0; 0]);
        masked.table.signature = *b"SSDT";
        apply(&masked, &mut tables);
        assert_eq!(&tables[0].bytes[36..], b"AC");
    }
}
