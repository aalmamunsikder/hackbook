//! What we know about each kext file: the metadata from the signed catalogue, and the
//! reader that checks a downloaded kext against it (04, section 3.11, and 00, B07).

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use hackbook_types::{ComponentId, ParseError, PciId, Private, RelPath};
use serde::{Deserialize, Serialize};

use crate::plist::{Plist, PlistError};
use crate::KextError;

/// The metadata of every kext in the signed catalogue. The maintainers' tool makes it
/// once with [`BundleMeta::read`], so that planning needs no download.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KextCatalogue {
    /// Each kext and each nested plug-in has its own entry.
    pub bundles: Vec<BundleMeta>,
}

impl KextCatalogue {
    pub fn get(&self, component: &ComponentId, path: &RelPath) -> Option<&BundleMeta> {
        self.bundles.iter().find(|bundle| bundle.component == *component && bundle.path == *path)
    }
}

/// What an `Info.plist` says, as far as planning needs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BundleMeta {
    pub component: ComponentId,
    /// Below `EFI/OC/Kexts`, such as `VoodooI2C.kext/Contents/PlugIns/VoodooGPIO.kext`.
    pub path: RelPath,
    /// `CFBundleIdentifier`
    pub identifier: String,
    /// `CFBundleVersion`
    pub version: String,
    /// Below the bundle, usually `Contents/Info.plist`.
    pub plist: RelPath,
    /// Below the bundle: `Contents/MacOS/Lilu`. `None` for a kext without code.
    pub executable: Option<RelPath>,
    /// `OSBundleLibraries`: identifier and lowest version.
    #[serde(default)]
    pub libraries: BTreeMap<String, String>,
    /// The PCI devices it takes. Empty if the file doesn't list any: then nothing is known.
    #[serde(default)]
    pub pci: Vec<PciMatch>,
}

impl BundleMeta {
    /// Reads one `Info.plist`. `plist` is its place inside the bundle, and `has_file`
    /// tells whether a path below the bundle exists.
    pub fn read(
        component: ComponentId,
        path: RelPath,
        plist: RelPath,
        bytes: &[u8],
        has_file: impl Fn(&RelPath) -> bool,
    ) -> Result<BundleMeta, KextError> {
        let broken = |problem: String| KextError::Broken { name: path.to_string(), problem };
        let info = Plist::read(bytes).map_err(|e| broken(e.to_string()))?;
        let text = |key: &str| info.get(key).and_then(Plist::text).map(str::trim).filter(|text| !text.is_empty());
        let identifier = text("CFBundleIdentifier").ok_or_else(|| broken("no CFBundleIdentifier".into()))?;
        // The file was packed before the build tool filled in the names.
        if identifier.contains("$(") || identifier.contains("${") {
            return Err(broken("the kext was not built completely".into()));
        }
        let executable = match text("CFBundleExecutable") {
            None => None,
            Some(name) if name.contains('/') => return Err(broken("a bad CFBundleExecutable".into())),
            Some(name) => {
                let file: RelPath = format!("Contents/MacOS/{name}").parse().map_err(|e: ParseError| broken(e.to_string()))?;
                has_file(&file).then_some(file)
            }
        };
        let libraries = match info.get("OSBundleLibraries") {
            None => BTreeMap::new(),
            Some(list) => {
                let list = list.dict().ok_or_else(|| broken("a bad OSBundleLibraries".into()))?;
                list.iter().map(|(name, version)| (name.clone(), version.text().unwrap_or_default().to_owned())).collect()
            }
        };
        Ok(BundleMeta {
            identifier: identifier.to_owned(),
            version: text("CFBundleVersion").unwrap_or_default().to_owned(),
            pci: pci_matches(&info),
            component,
            path,
            plist,
            executable,
            libraries,
        })
    }

    /// Compares a downloaded kext with the catalogue. Any difference means that the plan
    /// was made for another file, so the build has to stop.
    pub fn confirm(&self, downloaded: &BundleMeta) -> Result<(), KextError> {
        let differs = |what: &str| {
            Err(KextError::Broken { name: self.path.to_string(), problem: format!("{what} differs from the catalogue") })
        };
        if !self.identifier.eq_ignore_ascii_case(&downloaded.identifier) {
            return differs("the identifier");
        }
        if self.executable != downloaded.executable {
            return differs("the executable");
        }
        if self.libraries != downloaded.libraries {
            return differs("the list of libraries");
        }
        if self != downloaded {
            return differs("the Info.plist");
        }
        Ok(())
    }

    /// `None` if the kext doesn't say which PCI devices it takes.
    pub(crate) fn takes(&self, id: PciId) -> Option<bool> {
        (!self.pci.is_empty()).then(|| self.pci.iter().any(|entry| entry.matches(id)))
    }
}

/// One entry of `IOPCIMatch`: `0x43a014e4`, or with a mask `0x00008086&0x0000ffff`.
/// The low half is the vendor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PciMatch {
    pub value: u32,
    pub mask: u32,
}

impl PciMatch {
    pub fn matches(self, id: PciId) -> bool {
        let own = u32::from(id.device) << 16 | u32::from(id.vendor);
        own & self.mask == self.value & self.mask
    }
}

impl FromStr for PciMatch {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let hex = |part: &str| {
            let digits = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X"))?;
            let ok = (1..=8).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
            if ok { u32::from_str_radix(digits, 16).ok() } else { None }
        };
        let (value, mask) = text.split_once('&').unwrap_or((text, "0xffffffff"));
        match (hex(value), hex(mask)) {
            (Some(value), Some(mask)) => Ok(PciMatch { value, mask }),
            _ => Err(ParseError::new("PCI match", text)),
        }
    }
}

impl fmt::Display for PciMatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#010x}", self.value)?;
        if self.mask == u32::MAX { Ok(()) } else { write!(f, "&{:#010x}", self.mask) }
    }
}

impl Serialize for PciMatch {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PciMatch {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
    }
}

/// All PCI ids in the personalities. If one personality takes devices by class only, the
/// list would not be complete, so the answer is "nothing known".
fn pci_matches(info: &Plist) -> Vec<PciMatch> {
    let mut found = Vec::new();
    for (_, personality) in info.get("IOKitPersonalities").and_then(Plist::dict).unwrap_or_default() {
        let before = found.len();
        for key in ["IOPCIMatch", "IOPCIPrimaryMatch"] {
            let text = personality.get(key).and_then(Plist::text).unwrap_or_default();
            found.extend(text.split_whitespace().filter_map(|entry| entry.parse::<PciMatch>().ok()));
        }
        let names: Vec<&str> = match personality.get("IONameMatch") {
            Some(Plist::Text(name)) => vec![name],
            Some(Plist::Array(names)) => names.iter().filter_map(Plist::text).collect(),
            _ => Vec::new(),
        };
        // `pci14e4,43a0`
        found.extend(names.iter().filter_map(|name| {
            let (vendor, device) = name.strip_prefix("pci")?.split_once(',')?;
            let half = |text: &str| u16::from_str_radix(text, 16).ok();
            Some(PciMatch { value: u32::from(half(device)?) << 16 | u32::from(half(vendor)?), mask: u32::MAX })
        }));
        if personality.get("IOPCIClassMatch").is_some() && found.len() == before {
            return Vec::new();
        }
    }
    found.sort();
    found.dedup();
    found
}

/// One Wi-Fi network that the user agreed to save on the stick. Never store or log it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WifiLogin {
    pub ssid: Private<String>,
    pub password: Private<String>,
}

/// The networks that a person has written into the `Info.plist` of `itlwm`, in the file of a newer version.
/// `None` if one of the files is not as expected.
pub fn keep_itlwm_networks(old: &[u8], new: &[u8]) -> Option<Private<Vec<u8>>> {
    let place = |info: &mut Plist| match info.get_mut("IOKitPersonalities")?.get_mut("itlwm")?.get_mut("WiFiConfig")? {
        Plist::Dict(entries) => Some(std::mem::take(entries)),
        _ => None,
    };
    let is_network = |entry: &(String, Plist)| entry.0.starts_with("WiFi_");
    let kept: Vec<(String, Plist)> = place(&mut Plist::read(old).ok()?)?.into_iter().filter(is_network).collect();
    let mut info = Plist::read(new).ok()?;
    let mut entries: Vec<(String, Plist)> = place(&mut info)?.into_iter().filter(|entry| !is_network(entry)).collect();
    entries.extend(kept);
    *info.get_mut("IOKitPersonalities")?.get_mut("itlwm")?.get_mut("WiFiConfig")? = Plist::Dict(entries);
    Some(Private::new(info.to_xml().into_bytes()))
}

/// The `Info.plist` of `itlwm` ships with sample networks. This removes all of them, and
/// adds the one network that the user agreed to save. The password is then readable text
/// on the stick, so `login` needs its own consent (04, section 3.7).
pub fn clean_itlwm_plist(bytes: &[u8], login: Option<&WifiLogin>) -> Result<Private<Vec<u8>>, PlistError> {
    let mut info = Plist::read(bytes)?;
    let networks = info
        .get_mut("IOKitPersonalities")
        .and_then(|all| all.get_mut("itlwm"))
        .and_then(|driver| driver.get_mut("WiFiConfig"))
        .ok_or(PlistError::Missing("WiFiConfig"))?;
    let Plist::Dict(entries) = networks else { return Err(PlistError::Missing("WiFiConfig")) };
    entries.retain(|(name, _)| !name.starts_with("WiFi_"));
    if let Some(login) = login {
        let text = |value: &Private<String>| Plist::Text(value.expose().clone());
        let network = vec![("ssid".to_owned(), text(&login.ssid)), ("password".to_owned(), text(&login.password))];
        entries.push(("WiFi_1".to_owned(), Plist::Dict(network)));
    }
    Ok(Private::new(info.to_xml().into_bytes()))
}
