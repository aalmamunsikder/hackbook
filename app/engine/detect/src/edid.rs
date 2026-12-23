//! The two things we want to know from a screen's EDID: its name and its resolution.
//! The serial numbers in it are never looked at.

use hackbook_types::Resolution;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Edid {
    pub name: Option<String>,
    pub resolution: Option<Resolution>,
}

/// `None` if the block is damaged.
pub(crate) fn parse(bytes: &[u8]) -> Option<Edid> {
    let block = bytes.get(..128)?;
    let header = [0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0];
    let sum = block.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
    if !block.starts_with(&header) || sum != 0 {
        return None;
    }
    // Four descriptors of 18 bytes: timings, or texts that start with zeros and a tag.
    let mut edid = Edid::default();
    for descriptor in block.get(54..126)?.chunks_exact(18) {
        let at = |index: usize| u32::from(descriptor.get(index).copied().unwrap_or(0));
        if at(0) != 0 || at(1) != 0 {
            let resolution = Resolution { width: at(2) + ((at(4) >> 4) << 8), height: at(5) + ((at(7) >> 4) << 8) };
            if edid.resolution.is_none() && resolution.width > 0 && resolution.height > 0 {
                edid.resolution = Some(resolution);
            }
        } else if at(3) == 0xfc {
            // 0xfc is the name of the model. 0xff would be the serial number.
            let text = descriptor.get(5..).unwrap_or_default().iter().take_while(|byte| **byte != b'\n');
            let text: String = text.filter(|byte| (b' '..=b'~').contains(*byte)).map(|byte| *byte as char).collect();
            edid.name = Some(crate::clean::text(&text)).filter(|name| !name.is_empty());
        }
    }
    Some(edid)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up block with a serial number that must never show up.
    pub(crate) fn sample(width: u32, height: u32, name: &str) -> Vec<u8> {
        let mut block = vec![0u8; 128];
        block[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
        block[54] = 1;
        block[56] = width as u8;
        block[58] = ((width >> 8) as u8) << 4;
        block[59] = height as u8;
        block[61] = ((height >> 8) as u8) << 4;
        for (at, tag, text) in [(72, 0xff, "SERIAL0000001"), (90, 0xfc, name)] {
            block[at + 3] = tag;
            let text = format!("{text}\n");
            block[at + 5..at + 18].iter_mut().zip(text.bytes()).for_each(|(to, from)| *to = from);
        }
        block[127] = block.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)).wrapping_neg();
        block
    }

    #[test]
    fn name_and_resolution() {
        let edid = parse(&sample(2560, 1440, "Example 27Q")).unwrap();
        assert_eq!(edid.name.as_deref(), Some("Example 27Q"));
        assert_eq!(edid.resolution, Some(Resolution { width: 2560, height: 1440 }));
    }

    #[test]
    fn damaged_blocks_are_refused() {
        let good = sample(1920, 1080, "x");
        let mut bad_sum = good.clone();
        bad_sum[60] ^= 1;
        assert_eq!(parse(&bad_sum), None);
        assert_eq!(parse(&good[..127]), None);
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[0; 128]), None);
    }
}
