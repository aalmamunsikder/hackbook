//! A new volume in the format HFS+ (Mac OS Extended), written once with all its files.
//!
//! Every recovery system of Apple opens it by itself. From macOS 14 on it does not do that with FAT32 and exFAT.
//! From Apple's Technical Note TN1150. Every file lies in one piece, so the whole layout is known before the first
//! byte is written.
//!
//! Only names in plain ASCII: the order of others needs Apple's table of letters. The installer has no others.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom};

const BLOCK: u64 = 4096;
const NODE: usize = 8192;
const ROOT: u32 = 2;
const FIRST_ID: u32 = 16;
/// From 1904, where the clock of these volumes begins, to 1970.
const EPOCH: u64 = 2_082_844_800;
const LONGEST_NAME: usize = 255;
/// Free nodes, so that macOS can add files.
const SPARE_NODES: usize = 64;

/// The content of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Bytes(Vec<u8>),
    /// A part of a file with this number in [`Volume::write`].
    Part { source: usize, from: u64, bytes: u64 },
}

impl Content {
    fn len(&self) -> u64 {
        match self {
            Content::Bytes(bytes) => bytes.len() as u64,
            Content::Part { bytes, .. } => *bytes,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File(Content),
    Link(String),
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LayoutError {
    #[error("a name can't be used: {0}")]
    Name(String),
    #[error("two files have the same name: {0}")]
    Twice(String),
    /// Bytes that it needs.
    #[error("the volume needs {0} bytes")]
    TooSmall(u64),
}

struct Item {
    id: u32,
    rights: u16,
    kind: Kind,
    /// Where the content begins, in blocks.
    start: u64,
}

/// The files of a new volume, before anybody knows its size.
#[derive(Default)]
pub struct Files(BTreeMap<String, (u16, Kind)>);

impl Files {
    /// Missing folders above it are made too.
    pub fn add(&mut self, path: &str, rights: u16, kind: Kind) -> Result<(), LayoutError> {
        for part in path.split('/') {
            let fits = (1..=LONGEST_NAME).contains(&part.len()) && part.bytes().all(|b| (0x20..0x7f).contains(&b) && b != b':') && part != "." && part != "..";
            if !fits {
                return Err(LayoutError::Name(path.into()));
            }
        }
        let above: Vec<&str> = path.match_indices('/').filter_map(|(at, _)| path.get(..at)).collect();
        for folder in above {
            match self.find(folder) {
                Some((_, Kind::Folder)) => {}
                Some(_) => return Err(LayoutError::Twice(folder.into())),
                None => drop(self.0.insert(folder.into(), (0o755, Kind::Folder))),
            }
        }
        match self.find(path) {
            Some((_, Kind::Folder)) if kind == Kind::Folder => {}
            Some(_) => return Err(LayoutError::Twice(path.into())),
            None => {}
        }
        self.0.insert(path.into(), (rights, kind));
        Ok(())
    }

    /// Large and small letters are the same on this volume.
    fn find(&self, path: &str) -> Option<&(u16, Kind)> {
        self.0.get(path).or_else(|| self.0.iter().find(|(known, _)| known.eq_ignore_ascii_case(path)).map(|(_, found)| found))
    }

    /// The bytes of a volume that holds them, with a little room for macOS.
    pub fn needs(&self) -> u64 {
        let content: u64 = self.0.values().map(|(_, kind)| blocks(content_len(kind))).sum();
        // The list of names has less than 1 KB for each file.
        (content + self.0.len() as u64 / 2 + 4096) * BLOCK
    }
}

fn content_len(kind: &Kind) -> u64 {
    match kind {
        Kind::Folder => 0,
        Kind::File(content) => content.len(),
        Kind::Link(target) => target.len() as u64,
    }
}

fn blocks(bytes: u64) -> u64 {
    bytes.div_ceil(BLOCK)
}

/// A finished layout.
pub struct Volume {
    size: u64,
    /// What stands where. In order, and every piece begins at a block.
    pieces: Vec<(u64, Content)>,
}

/// One part of the volume while it is written.
pub trait Sink {
    /// `bytes` begin at a multiple of 4096 and are a multiple of 4096 long.
    fn put(&mut self, at: u64, bytes: &[u8]) -> io::Result<()>;
}

impl<F: FnMut(u64, &[u8]) -> io::Result<()>> Sink for F {
    fn put(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self(at, bytes)
    }
}

/// Large pieces are faster on a stick.
const STEP: usize = 4 * 1024 * 1024;

pub trait Source: Read + Seek {}
impl<T: Read + Seek> Source for T {}

impl Volume {
    /// `size` is that of the partition. `now` counts the seconds from 1970.
    pub fn plan(name: &str, files: Files, size: u64, now: u64) -> Result<Volume, LayoutError> {
        if name.is_empty() || name.len() > 27 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ') {
            return Err(LayoutError::Name(name.into()));
        }
        let size = size / BLOCK * BLOCK;
        let needs = files.needs();
        let total = u32::try_from(size / BLOCK).map_err(|_| LayoutError::TooSmall(needs))?;
        if size < needs {
            return Err(LayoutError::TooSmall(needs));
        }
        let now = u32::try_from(now.saturating_add(EPOCH)).unwrap_or(u32::MAX);

        // Block 0 has the header. Then the map of used blocks, the two lists, and the files.
        let map_blocks = blocks(u64::from(total).div_ceil(8));
        let extents_at = 1 + map_blocks;
        let extents = tree(&[], 10, 0, 2, 0);
        let catalogue_at = extents_at + blocks(extents.len() as u64);
        let mut items = BTreeMap::new();
        for (id, (path, (rights, kind))) in (FIRST_ID..).zip(files.0) {
            items.insert(path, Item { id, rights, kind, start: 0 });
        }
        // The list has the same length wherever the files lie, so the first round finds out how long it is.
        let long = catalogue(name, &items, now).len() as u64;
        let mut next = catalogue_at + blocks(long);
        for item in items.values_mut() {
            item.start = next;
            next += blocks(content_len(&item.kind));
        }
        let list = catalogue(name, &items, now);

        // The copy of the header is in the last block.
        let used = next + 1;
        let free = u64::from(total).checked_sub(used).ok_or(LayoutError::TooSmall(needs))?;
        let mut map = vec![0_u8; usize::try_from(map_blocks * BLOCK).unwrap_or_default()];
        for block in (0..next).chain([u64::from(total) - 1]) {
            if let Some(byte) = usize::try_from(block / 8).ok().and_then(|at| map.get_mut(at)) {
                *byte |= 0x80 >> (block % 8);
            }
        }
        let count = |folder: bool| items.values().filter(|item| (item.kind == Kind::Folder) == folder).count() as u32;
        let mut head = Bytes::default();
        head.text(b"H+").u16(4).u32(0x100).text(b"10.0").u32(0);
        head.u32(now).u32(now).u32(0).u32(now).u32(count(false)).u32(count(true));
        head.u32(BLOCK as u32).u32(total).u32(free as u32).u32(next as u32).u32(65536).u32(65536);
        head.u32(FIRST_ID + items.len() as u32).u32(1).u64(1).fill(32);
        head.fork(map_blocks * BLOCK, 1).fork(extents.len() as u64, extents_at).fork(list.len() as u64, catalogue_at).fork(0, 0).fork(0, 0);
        let head = head.0;
        let block = |at: usize| {
            let mut block = vec![0; BLOCK as usize];
            block.iter_mut().skip(at).zip(&head).for_each(|(to, from)| *to = *from);
            Content::Bytes(block)
        };

        let mut pieces = vec![(0, block(1024)), (1, Content::Bytes(map)), (extents_at, Content::Bytes(extents)), (catalogue_at, Content::Bytes(list))];
        let mut contents: Vec<(u64, Content)> = items
            .into_values()
            .filter_map(|item| match item.kind {
                Kind::File(content) if content.len() > 0 => Some((item.start, content)),
                Kind::Link(target) => Some((item.start, Content::Bytes(target.into_bytes()))),
                _ => None,
            })
            .collect();
        contents.sort_by_key(|(start, _)| *start);
        pieces.extend(contents);
        // 1024 bytes before the end.
        pieces.push((u64::from(total) - 1, block(BLOCK as usize - 1024)));
        Ok(Volume { size, pieces: pieces.into_iter().map(|(start, content)| (start * BLOCK, content)).collect() })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// The bytes that [`Self::write`] hands over.
    pub fn bytes(&self) -> u64 {
        self.pieces.iter().map(|(_, content)| blocks(content.len()) * BLOCK).sum()
    }

    /// Hands over every piece from front to back. What lies between them is free and can hold anything.
    /// The same call again gives the same bytes, so it can also compare.
    pub fn write(&self, sources: &mut [&mut dyn Source], to: &mut dyn Sink) -> io::Result<()> {
        let mut buffer = vec![0_u8; STEP];
        for (at, content) in &self.pieces {
            let mut at = *at;
            let mut left = content.len();
            if let Content::Part { source, from, .. } = content {
                let source = sources.get_mut(*source).ok_or(io::ErrorKind::InvalidInput)?;
                source.seek(SeekFrom::Start(*from))?;
            }
            while left > 0 {
                let now = usize::try_from(left).unwrap_or(STEP).min(STEP);
                let padded = now.div_ceil(BLOCK as usize) * BLOCK as usize;
                let part = buffer.get_mut(..padded).ok_or(io::ErrorKind::InvalidInput)?;
                let (data, rest) = part.split_at_mut(now);
                match content {
                    Content::Bytes(bytes) => {
                        let from = bytes.len() - left as usize;
                        data.copy_from_slice(bytes.get(from..from + now).ok_or(io::ErrorKind::InvalidInput)?);
                    }
                    Content::Part { source, .. } => sources.get_mut(*source).ok_or(io::ErrorKind::InvalidInput)?.read_exact(data)?,
                }
                rest.fill(0);
                to.put(at, part)?;
                at += padded as u64;
                left -= now as u64;
            }
        }
        Ok(())
    }
}

/// Numbers are written with the largest part first.
#[derive(Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    fn text(&mut self, text: &[u8]) -> &mut Self {
        self.0.extend_from_slice(text);
        self
    }

    fn fill(&mut self, count: usize) -> &mut Self {
        self.0.resize(self.0.len() + count, 0);
        self
    }

    fn u16(&mut self, value: u16) -> &mut Self {
        self.text(&value.to_be_bytes())
    }

    fn u32(&mut self, value: u32) -> &mut Self {
        self.text(&value.to_be_bytes())
    }

    fn u64(&mut self, value: u64) -> &mut Self {
        self.text(&value.to_be_bytes())
    }

    /// Length and place of a content that lies in one piece.
    fn fork(&mut self, bytes: u64, start: u64) -> &mut Self {
        let count = blocks(bytes) as u32;
        self.u64(bytes).u32(0).u32(count).u32(if count == 0 { 0 } else { start as u32 }).u32(count).fill(56)
    }

    /// A name with its length.
    fn name(&mut self, name: &str) -> &mut Self {
        self.u16(name.len() as u16);
        for letter in name.bytes() {
            self.u16(u16::from(letter));
        }
        self
    }
}

fn key(parent: u32, name: &str) -> Vec<u8> {
    let mut key = Bytes::default();
    key.u16(6 + 2 * name.len() as u16).u32(parent).name(name);
    key.0
}

/// The list of all files and folders, as a tree that is sorted by the folder and then by the name.
fn catalogue(volume: &str, items: &BTreeMap<String, Item>, now: u32) -> Vec<u8> {
    let split = |path: &str| path.rsplit_once('/').map_or((String::new(), path.to_owned()), |(above, name)| (above.to_owned(), name.to_owned()));
    let id_of = |folder: &str| if folder.is_empty() { ROOT } else { items.iter().find(|(path, _)| path.eq_ignore_ascii_case(folder)).map_or(ROOT, |(_, item)| item.id) };
    let mut ids: BTreeMap<String, u32> = BTreeMap::new();
    let mut inside: BTreeMap<u32, u32> = BTreeMap::new();
    let mut records: Vec<((u32, String), Vec<u8>)> = Vec::new();

    let common = |record: &mut Bytes, id: u32, mode: u16| {
        // Owned by the system, as Apple's own installers are.
        record.u32(id).u32(now).u32(now).u32(now).u32(now).u32(0).u32(0).u32(0).u16(0).u16(mode).u32(1);
    };
    let thread = |kind: u16, parent: u32, name: &str| {
        let mut record = Bytes::default();
        record.u16(kind).u16(0).u32(parent).name(name);
        record.0
    };
    for path in items.keys() {
        let (above, _) = split(path);
        let parent = *ids.entry(above.clone()).or_insert_with(|| id_of(&above));
        *inside.entry(parent).or_default() += 1;
    }
    let folder = |id: u32, rights: u16| {
        let mut record = Bytes::default();
        record.u16(1).u16(0).u32(inside.get(&id).copied().unwrap_or_default());
        common(&mut record, id, 0o040000 | rights);
        record.fill(40);
        record.0
    };
    records.push(((1, volume.into()), folder(ROOT, 0o755)));
    records.push(((ROOT, String::new()), thread(3, 1, volume)));
    for (path, item) in items {
        let (above, name) = split(path);
        let parent = ids.get(&above).copied().unwrap_or(ROOT);
        let is_folder = item.kind == Kind::Folder;
        let record = if is_folder {
            folder(item.id, item.rights)
        } else {
            let link = matches!(item.kind, Kind::Link(_));
            let mut record = Bytes::default();
            // It has a thread record.
            record.u16(2).u16(2).u32(0);
            common(&mut record, item.id, if link { 0o120000 } else { 0o100000 } | item.rights);
            record.text(if link { b"slnkrhap" } else { &[0; 8] }).fill(32);
            record.fork(content_len(&item.kind), item.start).fill(80);
            record.0
        };
        records.push(((parent, name.clone()), record));
        records.push(((item.id, String::new()), thread(if is_folder { 3 } else { 4 }, parent, &name)));
    }
    records.sort_by_key(|((parent, name), _)| (*parent, name.to_ascii_lowercase()));
    let records: Vec<_> = records.into_iter().map(|((parent, name), record)| (key(parent, &name), record)).collect();
    tree(&records, 516, 0xCF, 6, SPARE_NODES)
}

/// A sorted list in Apple's form of a B-tree: a first node that describes it, the leaves, and the levels above them.
fn tree(records: &[(Vec<u8>, Vec<u8>)], longest_key: u16, compare: u8, attributes: u32, spare: usize) -> Vec<u8> {
    let mut nodes: Vec<Vec<u8>> = vec![Vec::new()];
    let mut level: Vec<(Vec<u8>, Vec<u8>)> = records.to_vec();
    let (mut height, mut last_leaf) = (0_u8, 0);
    let mut root = 0;
    while !level.is_empty() {
        height += 1;
        let mut groups: Vec<Vec<(Vec<u8>, Vec<u8>)>> = Vec::new();
        let mut room = 0;
        for (key, data) in level {
            // Two bytes for its place at the end of the node.
            let long = key.len() + data.len() + data.len() % 2 + 2;
            match groups.last_mut() {
                Some(group) if long <= room => group.push((key, data)),
                _ => {
                    groups.push(vec![(key, data)]);
                    room = NODE - 14 - 2;
                }
            }
            room -= long;
        }
        let first = nodes.len();
        let count = groups.len();
        level = Vec::new();
        for (i, group) in groups.into_iter().enumerate() {
            let number = first + i;
            let next = if i + 1 < count { number + 1 } else { 0 };
            let before = if i > 0 { number - 1 } else { 0 };
            level.push((group.first().map(|(key, _)| key.clone()).unwrap_or_default(), (number as u32).to_be_bytes().to_vec()));
            let parts: Vec<Vec<u8>> = group.into_iter().map(|(key, data)| [key, data].concat()).collect();
            nodes.push(node(next as u32, before as u32, if height == 1 { 0xFF } else { 0 }, height, &parts));
        }
        if height == 1 {
            last_leaf = nodes.len() - 1;
        }
        root = first;
        if count == 1 {
            break;
        }
    }
    let used = nodes.len();
    let total = used + spare;
    let mut head = Bytes::default();
    head.u16(u16::from(height)).u32(root as u32).u32(records.len() as u32).u32(u32::from(height > 0)).u32(last_leaf as u32);
    head.u16(NODE as u16).u16(longest_key).u32(total as u32).u32(spare as u32).u16(0).u32((total * NODE) as u32);
    head.text(&[0, compare]).u32(attributes).fill(64);
    let mut map = vec![0_u8; NODE - 256];
    for number in 0..used {
        if let Some(byte) = map.get_mut(number / 8) {
            *byte |= 0x80 >> (number % 8);
        }
    }
    let first = node(0, 0, 1, 0, &[head.0, vec![0; 128], map]);
    if let Some(place) = nodes.first_mut() {
        *place = first;
    }
    nodes.resize(total, vec![0; NODE]);
    nodes.concat()
}

fn node(next: u32, before: u32, kind: u8, height: u8, records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Bytes::default();
    out.u32(next).u32(before).text(&[kind, height]).u16(records.len() as u16).u16(0);
    let mut places = vec![out.0.len() as u16];
    for record in records {
        out.text(record).fill(record.len() % 2);
        places.push(out.0.len() as u16);
    }
    out.fill((NODE - 2 * places.len()).saturating_sub(out.0.len()));
    for place in places.iter().rev() {
        out.u16(*place);
    }
    out.0
}
