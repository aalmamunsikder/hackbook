//! Writes the few AML constructs that our tables need. The same input always gives
//! the same bytes: shortest numbers, shortest lengths, no `External` records.

use super::{Path, Seg};
use crate::table::{checksum, HEADER, OUR_CREATOR_ID, OUR_OEM_ID};

/// Who a table says it comes from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Maker {
    pub oem_id: [u8; 6],
    pub creator_id: [u8; 4],
}

impl Maker {
    pub const OURS: Maker = Maker { oem_id: OUR_OEM_ID, creator_id: OUR_CREATOR_ID };
    /// The placeholder of the golden tables in 06, section 4.5.
    #[cfg(test)]
    pub const SAMPLE: Maker = Maker { oem_id: *b"EFIAPP", creator_id: *b"EFIA" };
}

/// The longest thing that AML can describe.
const MAX_PACKAGE: usize = 0x0FFF_FFFF;

/// The length bytes for `body` bytes. The length counts itself. A body that is too
/// long gets a wrong length, which the plan check then refuses.
pub(crate) fn package_length(body: usize) -> Vec<u8> {
    if body < 63 {
        return vec![(body + 1) as u8];
    }
    let extra = if body + 2 < 1 << 12 {
        1
    } else if body + 3 < 1 << 20 {
        2
    } else {
        3
    };
    let length = body.saturating_add(1 + extra).min(MAX_PACKAGE);
    let mut out = vec![(extra << 6 | length & 0x0f) as u8];
    out.extend((length >> 4).to_le_bytes().iter().take(extra));
    out
}

fn sized(op: &[u8], body: Vec<u8>) -> Vec<u8> {
    [op, &package_length(body.len()), &body].concat()
}

/// Joins parts.
pub(crate) fn join(parts: impl IntoIterator<Item = Vec<u8>>) -> Vec<u8> {
    parts.into_iter().flatten().collect()
}

pub(crate) fn path(path: &Path) -> Vec<u8> {
    let count = path.0.len();
    let mut out = vec![b'\\'];
    match count {
        0 => out.push(0),
        1 => {}
        2 => out.push(0x2E),
        _ => out.extend([0x2F, count.min(255) as u8]),
    }
    out.extend(path.0.iter().flatten());
    out
}

pub(crate) fn int(value: u64) -> Vec<u8> {
    let bytes = value.to_le_bytes();
    let (op, size) = match value {
        0 | 1 => return vec![value as u8],
        0..=0xFF => (0x0A, 1),
        0..=0xFFFF => (0x0B, 2),
        0..=0xFFFF_FFFF => (0x0C, 4),
        _ => (0x0E, 8),
    };
    std::iter::once(op).chain(bytes.into_iter().take(size)).collect()
}

/// ASCII only: other characters become `?`.
pub(crate) fn text(value: &str) -> Vec<u8> {
    let ascii = value.chars().map(|c| if c.is_ascii() && c != '\0' { c as u8 } else { b'?' });
    std::iter::once(0x0D).chain(ascii).chain([0]).collect()
}

/// A packed id such as `PNP0B00`. Anything else is written as text.
pub(crate) fn eisa(id: &str) -> Vec<u8> {
    super::eisa_id(id).map_or_else(|| text(id), |value| int(value.into()))
}

pub(crate) fn buffer(data: &[u8]) -> Vec<u8> {
    sized(&[0x11], [int(data.len() as u64), data.to_vec()].concat())
}

pub(crate) fn package(items: Vec<Vec<u8>>) -> Vec<u8> {
    let count = items.len().min(255) as u8;
    sized(&[0x12], [vec![count], items.concat()].concat())
}

pub(crate) fn scope(at: &Path, body: Vec<u8>) -> Vec<u8> {
    sized(&[0x10], [path(at), body].concat())
}

pub(crate) fn device(name: Seg, body: Vec<u8>) -> Vec<u8> {
    sized(&[0x5B, 0x82], [name.to_vec(), body].concat())
}

pub(crate) fn processor(name: Seg, id: u8, address: u32, length: u8, body: Vec<u8>) -> Vec<u8> {
    let head = [&name[..], &[id], &address.to_le_bytes(), &[length]].concat();
    sized(&[0x5B, 0x83], [head, body].concat())
}

pub(crate) fn name(name: Seg, value: Vec<u8>) -> Vec<u8> {
    [&[0x08], &name[..], &value].concat()
}

pub(crate) fn method(name: Seg, arguments: u8, body: Vec<u8>) -> Vec<u8> {
    sized(&[0x14], [&name[..], &[arguments & 7], &body].concat())
}

pub(crate) fn when(condition: Vec<u8>, body: Vec<u8>) -> Vec<u8> {
    sized(&[0xA0], [condition, body].concat())
}

pub(crate) fn otherwise(body: Vec<u8>) -> Vec<u8> {
    sized(&[0xA1], body)
}

/// `Store (value, target)`
pub(crate) fn store(value: Vec<u8>, target: Vec<u8>) -> Vec<u8> {
    [vec![0x70], value, target].concat()
}

/// `And (a, b)`
pub(crate) fn and(a: Vec<u8>, b: Vec<u8>) -> Vec<u8> {
    [vec![0x7B], a, b, vec![0x00]].concat()
}

/// `OperationRegion`: 0 is memory, 2 the settings of a PCI device.
pub(crate) fn area(name: Seg, space: u8, start: Vec<u8>, length: Vec<u8>) -> Vec<u8> {
    [vec![0x5B, 0x80], name.to_vec(), vec![space], start, length].concat()
}

/// `Field` with values of 32 bits: the place in bytes, from low to high, and the name.
pub(crate) fn words(region: Seg, members: &[(usize, Seg)]) -> Vec<u8> {
    // Read and written as 32 bits. Everything around a value stays.
    let mut body = [&region[..], &[0x03]].concat();
    let mut at = 0;
    for (place, name) in members {
        let skipped = place.saturating_sub(at) * 8;
        if skipped > 0 {
            body.push(0);
            body.extend(bits(skipped));
        }
        body.extend(name);
        body.extend(bits(32));
        at = place + 4;
    }
    sized(&[0x5B, 0x81], body)
}

/// A number of bits in the form of a length, which does not count itself here.
fn bits(count: usize) -> Vec<u8> {
    let extra = match count {
        0..=0x3F => return vec![count as u8],
        ..=0xFFF => 1,
        ..=0xF_FFFF => 2,
        _ => 3,
    };
    let mut out = vec![(extra << 6 | count & 0x0F) as u8];
    out.extend((count >> 4).to_le_bytes().iter().take(extra));
    out
}

pub(crate) fn give(value: Vec<u8>) -> Vec<u8> {
    [vec![0xA4], value].concat()
}

/// `Arg0` to `Arg6`.
pub(crate) const fn arg(number: u8) -> u8 {
    0x68 + number
}

/// `_OSI ("Darwin")`: true in macOS only.
pub(crate) fn in_macos() -> Vec<u8> {
    [b"_OSI".to_vec(), text("Darwin")].concat()
}

/// `_STA` with one answer for macOS and another one for every other system.
pub(crate) fn status(macos: Vec<u8>, others: Vec<u8>) -> Vec<u8> {
    method(*b"_STA", 0, join([when(in_macos(), give(macos)), otherwise(give(others))]))
}

/// The status of a device that only exists for macOS.
pub(crate) fn macos_only(status_bits: u64) -> Vec<u8> {
    status(int(status_bits), int(0))
}

/// The first part of a `_DSM`: function 0 says that functions 0 and 1 exist.
pub(crate) fn dsm_query() -> Vec<u8> {
    when(vec![0x92, arg(2)], give(buffer(&[3])))
}

/// A `_DSM` that hands device properties to macOS and says "nothing here" to others.
pub(crate) fn macos_properties(properties: Vec<Vec<u8>>) -> Vec<u8> {
    properties_or(properties, give(buffer(&[0])))
}

/// The same with another end for the other systems.
pub(crate) fn properties_or(properties: Vec<Vec<u8>>, others: Vec<u8>) -> Vec<u8> {
    let macos = when(in_macos(), join([dsm_query(), give(package(properties))]));
    method(*b"_DSM", 4, join([macos, others]))
}

/// The whole table with a correct length and checksum. Never a `DSDT`.
pub(crate) fn table(maker: Maker, id: &str, revision: u32, body: Vec<u8>) -> Vec<u8> {
    let mut oem_table_id = [0; 8];
    oem_table_id.iter_mut().zip(id.bytes()).for_each(|(to, from)| *to = from);
    let length = u32::try_from(HEADER + body.len()).unwrap_or(u32::MAX);
    let mut out = [
        &b"SSDT"[..],
        &length.to_le_bytes(),
        &[2, 0],
        &maker.oem_id,
        &oem_table_id,
        &revision.to_le_bytes(),
        &maker.creator_id,
        &1u32.to_le_bytes(),
        &body,
    ]
    .concat();
    let sum = checksum(&out);
    if let Some(byte) = out.get_mut(9) {
        *byte = sum.wrapping_neg();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_count_themselves() {
        assert_eq!(package_length(62), [0x3F]);
        assert_eq!(package_length(63), [0x41, 0x04]);
        assert_eq!(package_length(0), [0x01]);
        assert_eq!(package_length(0xFFD), [0x4F, 0xFF]);
        assert_eq!(package_length(0xFFE), [0x81, 0x00, 0x01]);
        assert_eq!(package_length(0xF_FFFC), [0x8F, 0xFF, 0xFF]);
        assert_eq!(package_length(0xF_FFFD), [0xC1, 0x00, 0x00, 0x01]);
    }

    #[test]
    fn numbers_use_the_shortest_form() {
        assert_eq!((int(0), int(1), int(2)), (vec![0], vec![1], vec![0x0A, 2]));
        assert_eq!(int(0x100), [0x0B, 0, 1]);
        assert_eq!(int(0x1_0000), [0x0C, 0, 0, 1, 0]);
        assert_eq!(int(1 << 32).len(), 9);
    }

    #[test]
    fn names_have_four_forms() {
        let p = |text: &str| path(&Path::from(&text.parse().unwrap()));
        assert_eq!(path(&Path::default()), b"\\\0");
        assert_eq!(p("\\_SB"), b"\\_SB_");
        assert_eq!(p("\\_SB.EC"), b"\\._SB_EC__");
        assert_eq!(p("\\_SB.PCI0.LPC"), b"\\/\x03_SB_PCI0LPC_");
    }
}
