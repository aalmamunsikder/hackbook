//! `InstallAssistant.pkg` is an archive of the kind xar: a header, a packed list in XML, and then the files.

use std::io::{Read, Seek, SeekFrom};

use crate::Unreadable;

/// The list of a real one has 9 KB.
const MAX_LIST: u64 = 1024 * 1024;

/// Where a file lies in the package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub from: u64,
    pub bytes: u64,
}

/// The two parts that matter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Package {
    /// The installer app, packed.
    pub payload: Place,
    /// `SharedSupport.dmg`, stored as it is. Not in the packages before macOS 11, which have several files.
    pub support: Option<Place>,
}

pub fn read(file: &mut (impl Read + Seek)) -> Result<Package, Unreadable> {
    let bad = Unreadable;
    let whole = file.seek(SeekFrom::End(0)).map_err(|_| bad("its length"))?;
    file.seek(SeekFrom::Start(0)).map_err(|_| bad("its beginning"))?;
    let mut head = [0; 28];
    file.read_exact(&mut head).map_err(|_| bad("its beginning"))?;
    let number = |from: usize, to: usize| head.get(from..to).unwrap_or_default().iter().fold(0_u64, |sum, byte| (sum << 8) | u64::from(*byte));
    let (header, packed, open) = (number(4, 6), number(8, 16), number(16, 24));
    if !head.starts_with(b"xar!") || header < 28 || packed > MAX_LIST || open > MAX_LIST {
        return Err(bad("it is no package"));
    }
    file.seek(SeekFrom::Start(header)).map_err(|_| bad("its list"))?;
    let mut list = String::new();
    flate2::read::ZlibDecoder::new(file.take(packed)).take(MAX_LIST).read_to_string(&mut list).map_err(|_| bad("its list"))?;

    let heap = header + packed;
    let (mut payload, mut support) = (None, None);
    for entry in list.split("<file ").skip(1) {
        // Extended attributes have the same words, and stand before or after the data.
        let data = inside(entry, "data");
        let place = data.and_then(|data| Some(Place { from: heap.checked_add(word(data, "offset")?)?, bytes: word(data, "length")? }));
        let as_it_is = data.is_some_and(|data| word(data, "length") == word(data, "size") && !data.contains("gzip") && !data.contains("bzip"));
        let place = place.filter(|place| as_it_is && place.from.checked_add(place.bytes).is_some_and(|end| end <= whole));
        // The name of the file is the last one: the attributes before it have names too.
        match entry.rsplit("<name>").next().and_then(|rest| rest.split("</name>").next()) {
            Some("Payload") => payload = place,
            Some("SharedSupport.dmg") => support = place,
            _ => {}
        }
    }
    Ok(Package { payload: payload.ok_or(bad("it has no installer app"))?, support })
}

/// The package is a disk image as well: behind everything else it has the end of an image, 512 bytes, which counts from
/// the beginning of the package. So Apple's installer opens the image without taking it out. Seen in the packages of
/// all versions from macOS 11 to 26.
pub fn is_image_too(file: &mut (impl Read + Seek), support: Place) -> std::io::Result<bool> {
    file.seek(SeekFrom::End(-512))?;
    let mut end = [0; 512];
    file.read_exact(&mut end)?;
    let begins = end.get(24..32).unwrap_or_default().iter().fold(0_u64, |sum, byte| (sum << 8) | u64::from(*byte));
    Ok(end.starts_with(b"koly") && begins == support.from)
}

fn inside<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let from = text.find(&format!("<{tag}>"))? + tag.len() + 2;
    text.get(from..)?.split(&format!("</{tag}>")).next()
}

fn word(text: &str, tag: &str) -> Option<u64> {
    inside(text, tag)?.trim().parse().ok()
}
