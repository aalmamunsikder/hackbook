//! Reads a volume again, on its own terms: nothing here is shared with the writer. Every rule of the format that a
//! check of macOS (`fsck_hfs`) looks at is a check here.

use std::collections::{BTreeMap, BTreeSet};

pub struct Reader {
    /// Path, kind with rights, and content.
    pub files: BTreeMap<String, (u16, Vec<u8>)>,
    pub height: usize,
}

fn number(bytes: &[u8], at: usize, long: usize) -> usize {
    bytes[at..at + long].iter().fold(0, |sum, byte| (sum << 8) | usize::from(*byte))
}

struct Disk<'a> {
    bytes: &'a [u8],
    used: BTreeSet<usize>,
}

impl Disk<'_> {
    /// The content that a description of 80 bytes stands for.
    fn content(&mut self, fork: &[u8]) -> Vec<u8> {
        let (long, blocks, start, count) = (number(fork, 0, 8), number(fork, 12, 4), number(fork, 16, 4), number(fork, 20, 4));
        assert_eq!((blocks, count), (long.div_ceil(4096), long.div_ceil(4096)));
        for block in start..start + count {
            assert!(self.used.insert(block), "block {block} is used twice");
        }
        self.bytes[start * 4096..start * 4096 + long].to_vec()
    }
}

type Record = ((usize, String), Vec<u8>);

fn node(tree: &[u8], at: usize) -> (usize, usize, u8, usize, Vec<Vec<u8>>) {
    let node = &tree[at * 8192..(at + 1) * 8192];
    let count = number(node, 10, 2);
    let place = |n: usize| number(node, 8192 - 2 * (n + 1), 2);
    let records = (0..count).map(|n| node[place(n)..place(n + 1)].to_vec()).collect();
    assert!(place(count) <= 8192 - 2 * (count + 1));
    (number(node, 0, 4), number(node, 4, 4), node[8], number(node, 9, 1), records)
}

fn text(bytes: &[u8]) -> String {
    let units: Vec<u16> = (0..number(bytes, 0, 2)).map(|n| number(bytes, 2 + 2 * n, 2) as u16).collect();
    String::from_utf16(&units).unwrap()
}

fn split(record: &[u8]) -> Record {
    let key = number(record, 0, 2);
    assert_eq!(key, 6 + 2 * number(record, 6, 2));
    ((number(record, 2, 4), text(&record[6..])), record[2 + key..].to_vec())
}

fn small(key: &(usize, String)) -> (usize, String) {
    (key.0, key.1.to_lowercase())
}

fn found(tree: &[u8], root: usize, want: &(usize, String)) -> bool {
    let mut at = root;
    loop {
        let (.., kind, _, records) = node(tree, at);
        let last = records.iter().map(|record| split(record)).take_while(|(key, _)| small(key) <= small(want)).last();
        let Some((key, data)) = last else { return false };
        if kind == 0xFF {
            return key == *want;
        }
        at = number(&data, 0, 4);
    }
}

impl Reader {
    pub fn check(bytes: &[u8]) -> Reader {
        let head = &bytes[1024..1536];
        assert_eq!(head, &bytes[bytes.len() - 1024..bytes.len() - 512], "the copy of the header");
        assert_eq!((&head[..4], number(head, 40, 4), number(head, 44, 4) * 4096), (&b"H+\0\x04"[..], 4096, bytes.len()));
        let total = bytes.len() / 4096;
        let mut disk = Disk { bytes, used: BTreeSet::from([0, total - 1]) };
        let map = disk.content(&head[112..192]);
        disk.content(&head[192..272]);
        let tree = disk.content(&head[272..352]);

        let first = &node(&tree, 0).4[0];
        let (height, root, count, leaf, last) = (number(first, 0, 2), number(first, 2, 4), number(first, 6, 4), number(first, 10, 4), number(first, 14, 4));
        assert_eq!((number(first, 22, 4) * 8192, node(&tree, root).3), (tree.len(), height));
        let (mut at, mut before) = (leaf, 0);
        let mut records: Vec<Record> = Vec::new();
        while at != 0 {
            let (next, back, kind, level, found) = node(&tree, at);
            assert_eq!((back, kind, level), (before, 0xFF, 1));
            records.extend(found.iter().map(|record| split(record)));
            (before, at) = (at, next);
        }
        assert_eq!((before, records.len()), (last, count));
        assert!(records.windows(2).all(|two| small(&two[0].0) < small(&two[1].0)), "the order");
        assert!(records.iter().all(|(key, _)| found(&tree, root, key)), "the way from the top");

        let (mut threads, mut items, mut inside) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::<usize, usize>::new());
        for ((parent, name), data) in records {
            match number(&data, 0, 2) {
                kind @ 1..=2 => {
                    *inside.entry(parent).or_default() += 1;
                    items.insert(number(&data, 8, 4), (kind, parent, name, data));
                }
                kind => drop(threads.insert(parent, (kind - 2, number(&data, 4, 4), text(&data[8..])))),
            }
        }
        let mut files = BTreeMap::new();
        let mut counts = [0, 0];
        for (id, (kind, parent, name, data)) in &items {
            assert_eq!(threads.remove(id), Some((*kind, *parent, name.clone())));
            if *id == 2 {
                assert_eq!((*parent, name.as_str()), (1, "Hackbook"));
                continue;
            }
            assert!(*id >= 16 && *id < number(head, 64, 4));
            counts[kind - 1] += 1;
            let (mut path, mut above) = (name.clone(), *parent);
            while above != 2 {
                path = format!("{}/{path}", items[&above].2);
                above = items[&above].1;
            }
            let mode = number(data, 42, 2) as u16;
            assert_eq!(mode >> 12 == 0o12, *kind == 2 && &data[48..56] == b"slnkrhap");
            let content = if *kind == 2 { disk.content(&data[88..168]) } else { Vec::new() };
            assert!(*kind == 2 || number(data, 4, 4) == inside.get(id).copied().unwrap_or_default());
            files.insert(path, (mode, content));
        }
        assert!(threads.is_empty());
        assert_eq!((number(head, 36, 4), number(head, 32, 4)), (counts[0], counts[1]));
        assert_eq!(number(head, 48, 4), total - disk.used.len(), "the free blocks");
        assert!((0..map.len() * 8).all(|block| (map[block / 8] & (0x80 >> (block % 8)) != 0) == disk.used.contains(&block)), "the map");
        Reader { files, height }
    }
}
