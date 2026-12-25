//! What a driver says about itself.

use crate::{below, text, way, Spot};
use hackbook_plist::{Document, Entry, Kind};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kext {
    /// Below `Kexts`: `VoodooPS2Controller.kext/Contents/PlugIns/VoodooInput.kext`.
    pub path: String,
    pub identifier: String,
    /// Empty if it does not say.
    pub version: String,
    /// `Contents/MacOS/Lilu`. `None` if it has no program.
    pub executable: Option<String>,
    /// The drivers that have to be there first.
    pub libraries: Vec<String>,
    /// `Contents/Info.plist`
    pub plist: String,
    /// What is in that file, if it is a map of the USB ports.
    pub(crate) map: Option<Arc<[u8]>>,
}

impl Kext {
    /// `Lilu`
    pub fn name(&self) -> &str {
        let last = self.path.rsplit('/').next().unwrap_or(&self.path);
        last.strip_suffix(".kext").unwrap_or(last)
    }

    /// The driver that holds this one.
    pub fn parent(&self) -> Option<&str> {
        parent(&self.path)
    }

    pub(crate) fn read(path: &str, plist: &str, bytes: Vec<u8>) -> Option<Kext> {
        let doc = Document::read(bytes).ok()?;
        let word = |key: &str| doc.get(&way(key)).ok().flatten().and_then(text).unwrap_or_default();
        let list = doc.get(&way("OSBundleLibraries")).ok().flatten().filter(|list| list.kind() == Kind::Dict);
        let program = word("CFBundleExecutable");
        let executable = (!program.is_empty()).then(|| match plist.strip_suffix("Info.plist") {
            Some("") | None => program.clone(),
            Some(folder) => format!("{folder}MacOS/{program}"),
        });
        Some(Kext {
            path: path.to_owned(),
            identifier: word("CFBundleIdentifier"),
            version: [word("CFBundleVersion"), word("CFBundleShortVersionString")].into_iter().find(|v| !v.is_empty()).unwrap_or_default(),
            map: (executable.is_none() && crate::usb::is_map(&doc)).then(|| Arc::from(doc.bytes())),
            executable,
            libraries: list.into_iter().flat_map(Entry::keys).map(str::to_owned).collect(),
            plist: plist.to_owned(),
        })
    }
}

/// The driver that holds the one at this path.
pub(crate) fn parent(path: &str) -> Option<&str> {
    let inner = path.trim_end_matches('/').rfind('/')?;
    let end = path[..inner].to_ascii_lowercase().find(".kext/")? + ".kext".len();
    path.get(..end)
}

/// Every `Info.plist` of a driver in these names: the driver, and the file below it.
pub(crate) fn plists(files: impl Iterator<Item = String>) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = files.filter_map(|file| {
        let lower = file.to_ascii_lowercase();
        ["/contents/info.plist", "/info.plist"].iter().find_map(|end| {
            let bundle = lower.strip_suffix(end).filter(|bundle| bundle.ends_with(".kext"))?;
            Some((file.get(..bundle.len())?.to_owned(), file.get(bundle.len() + 1..)?.to_owned()))
        })
    }).collect();
    found.sort();
    found
}

pub(crate) fn all(spot: &Spot, read: impl Fn(&str) -> Option<Vec<u8>>) -> Vec<Kext> {
    let folder = spot.inside("Kexts", "");
    let inside = spot.files.iter().filter_map(|file| file.strip_prefix(&folder)).map(str::to_owned);
    plists(inside).into_iter().filter_map(|(path, plist)| Kext::read(&path, &plist, read(&format!("{folder}{path}/{plist}"))?)).collect()
}

/// `1.10.0` is newer than `1.9.9`. `None` if one of them is not made of numbers.
pub(crate) fn is_older(version: &str, than: &str) -> Option<bool> {
    let numbers = |text: &str| text.trim().split('.').map(|part| part.parse::<u64>().ok()).collect::<Option<Vec<_>>>();
    let (mut a, mut b) = (numbers(version)?, numbers(than)?);
    let most = a.len().max(b.len());
    a.resize(most, 0);
    b.resize(most, 0);
    Some(a < b)
}

/// `Kernel/Add` entry number.
pub(crate) fn entry_path(index: usize) -> Vec<hackbook_plist::Step> {
    below(&way("Kernel/Add"), index)
}
