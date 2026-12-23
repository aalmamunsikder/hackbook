//! macOS releases, their public version numbers and their kernel versions.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::ParseError;

/// The macOS releases the app covers, oldest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MacRelease {
    HighSierra,
    Mojave,
    Catalina,
    BigSur,
    Monterey,
    Ventura,
    Sonoma,
    Sequoia,
    Tahoe,
}

impl MacRelease {
    pub const ALL: [MacRelease; 9] = [
        MacRelease::HighSierra,
        MacRelease::Mojave,
        MacRelease::Catalina,
        MacRelease::BigSur,
        MacRelease::Monterey,
        MacRelease::Ventura,
        MacRelease::Sonoma,
        MacRelease::Sequoia,
        MacRelease::Tahoe,
    ];

    /// The one table that links name, public version and Darwin major version.
    /// It is written out on purpose: the numbers follow no lasting formula.
    const fn row(self) -> (&'static str, u8, u8, u8) {
        match self {
            MacRelease::HighSierra => ("High Sierra", 10, 13, 17),
            MacRelease::Mojave => ("Mojave", 10, 14, 18),
            MacRelease::Catalina => ("Catalina", 10, 15, 19),
            MacRelease::BigSur => ("Big Sur", 11, 0, 20),
            MacRelease::Monterey => ("Monterey", 12, 0, 21),
            MacRelease::Ventura => ("Ventura", 13, 0, 22),
            MacRelease::Sonoma => ("Sonoma", 14, 0, 23),
            MacRelease::Sequoia => ("Sequoia", 15, 0, 24),
            MacRelease::Tahoe => ("Tahoe", 26, 0, 25),
        }
    }

    /// "High Sierra", without "macOS".
    pub const fn name(self) -> &'static str {
        self.row().0
    }

    /// The first public version: 10.13 or 26.
    pub const fn version(self) -> MacVersion {
        let (_, major, minor, _) = self.row();
        MacVersion { major, minor, patch: 0 }
    }

    pub const fn darwin_major(self) -> u8 {
        self.row().3
    }

    /// `None` for anything outside the table. Never guess a future release.
    pub fn from_darwin_major(major: u8) -> Option<MacRelease> {
        MacRelease::ALL.into_iter().find(|release| release.darwin_major() == major)
    }

    /// Every kernel of this release, whatever point version is installed.
    pub const fn kernel_range(self) -> KernelRange {
        let major = self.darwin_major();
        KernelRange {
            min: Some(DarwinVersion { major, minor: 0, patch: 0 }),
            max: Some(DarwinVersion { major, minor: 99, patch: 99 }),
        }
    }
}

/// "macOS Sequoia 15"
impl fmt::Display for MacRelease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "macOS {} {}", self.name(), self.version())
    }
}

/// Reads up to three numbers with dots between them. Each may have two digits.
fn numbers(text: &str, count: std::ops::RangeInclusive<usize>) -> Option<[u8; 3]> {
    let mut numbers = [0; 3];
    if !count.contains(&text.split('.').count()) {
        return None;
    }
    for (slot, part) in numbers.iter_mut().zip(text.split('.')) {
        if !(1..=2).contains(&part.len()) || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    Some(numbers)
}

/// A public macOS version: `10.15.4`, `12.1`, `26`. Used for text, for a version
/// the user pins, and for "needs at least" limits. Kernel limits use
/// [`DarwinVersion`]. The two number systems must never be mixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MacVersion {
    pub major: u8,
    pub minor: u8,
    pub patch: u8,
}

impl MacVersion {
    pub const fn new(major: u8, minor: u8, patch: u8) -> Self {
        MacVersion { major, minor, patch }
    }

    /// The release this version belongs to, if we cover it.
    pub fn release(self) -> Option<MacRelease> {
        MacRelease::ALL.into_iter().find(|release| {
            let first = release.version();
            first.major == self.major && (first.major != 10 || first.minor == self.minor)
        })
    }
}

impl fmt::Display for MacVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.major)?;
        if self.minor != 0 || self.patch != 0 {
            write!(f, ".{}", self.minor)?;
        }
        if self.patch != 0 {
            write!(f, ".{}", self.patch)?;
        }
        Ok(())
    }
}

impl FromStr for MacVersion {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let [major, minor, patch] = numbers(text, 1..=3).ok_or_else(|| ParseError::new("macOS version", text))?;
        Ok(MacVersion { major, minor, patch })
    }
}

/// Version of the macOS kernel: `24.0.0` is the first Sequoia.
/// Each part has at most two digits, because OpenCore reads no more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DarwinVersion {
    pub major: u8,
    pub minor: u8,
    pub patch: u8,
}

impl DarwinVersion {
    pub const fn new(major: u8, minor: u8, patch: u8) -> Self {
        DarwinVersion { major, minor, patch }
    }

    pub fn release(self) -> Option<MacRelease> {
        MacRelease::from_darwin_major(self.major)
    }
}

/// Always three parts, as `config.plist` needs it.
impl fmt::Display for DarwinVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl FromStr for DarwinVersion {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let [major, minor, patch] = numbers(text, 3..=3).ok_or_else(|| ParseError::new("Darwin version", text))?;
        Ok(DarwinVersion { major, minor, patch })
    }
}

serde_as_text!(MacVersion, DarwinVersion);

/// Kernel versions from `min` to `max`, both included. `None` means no limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KernelRange {
    #[serde(default, with = "limit")]
    pub min: Option<DarwinVersion>,
    #[serde(default, with = "limit")]
    pub max: Option<DarwinVersion>,
}

impl KernelRange {
    pub const ALL: KernelRange = KernelRange { min: None, max: None };

    pub fn contains(&self, version: DarwinVersion) -> bool {
        self.min.is_none_or(|min| min <= version) && self.max.is_none_or(|max| version <= max)
    }

    /// True if no version fits.
    pub fn is_empty(&self) -> bool {
        matches!((self.min, self.max), (Some(min), Some(max)) if min > max)
    }

    /// The versions that are in both ranges. The result can be empty.
    pub fn intersect(&self, other: &KernelRange) -> KernelRange {
        KernelRange {
            // `None` sorts below every version, so `max` picks the stricter lower limit.
            min: self.min.max(other.min),
            max: match (self.max, other.max) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
        }
    }

    pub fn overlaps(&self, other: &KernelRange) -> bool {
        !self.is_empty() && !other.is_empty() && !self.intersect(other).is_empty()
    }
}

/// OpenCore writes "no limit" as an empty text. Bad text is an error: OpenCore
/// itself would silently drop such a limit.
mod limit {
    use serde::{Deserialize, Deserializer, Serializer};

    use super::DarwinVersion;

    pub fn serialize<S: Serializer>(value: &Option<DarwinVersion>, serializer: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(version) => serializer.collect_str(version),
            None => serializer.serialize_str(""),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<DarwinVersion>, D::Error> {
        match Option::<String>::deserialize(deserializer)?.as_deref() {
            None | Some("") => Ok(None),
            Some(text) => text.parse().map(Some).map_err(serde::de::Error::custom),
        }
    }
}

/// What we build for. It covers a whole release, because Apple's installer
/// downloads the newest point version and the user will update later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacTarget {
    pub release: MacRelease,
    /// The lowest kernel this stick may start.
    pub first_boot: DarwinVersion,
    /// The version the user will most likely end up with.
    pub assumed_latest: DarwinVersion,
    /// Only if the user asked for an exact version in the advanced settings.
    pub pinned: Option<MacVersion>,
}

impl MacTarget {
    /// The usual target: any version of the release, up to the newest we know.
    pub const fn whole(release: MacRelease, assumed_latest: DarwinVersion) -> Self {
        let first_boot = DarwinVersion::new(release.darwin_major(), 0, 0);
        MacTarget { release, first_boot, assumed_latest, pinned: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn darwin(text: &str) -> DarwinVersion {
        text.parse().unwrap()
    }

    #[test]
    fn the_darwin_table() {
        let majors: Vec<_> = MacRelease::ALL.iter().map(|r| r.darwin_major()).collect();
        assert_eq!(majors, [17, 18, 19, 20, 21, 22, 23, 24, 25]);
        for release in MacRelease::ALL {
            assert_eq!(MacRelease::from_darwin_major(release.darwin_major()), Some(release));
            assert_eq!(release.version().release(), Some(release));
        }
        assert_eq!(MacRelease::from_darwin_major(16), None);
        assert_eq!(MacRelease::from_darwin_major(26), None);
        assert!(MacRelease::ALL.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn release_names() {
        assert_eq!(MacRelease::HighSierra.to_string(), "macOS High Sierra 10.13");
        assert_eq!(MacRelease::Tahoe.to_string(), "macOS Tahoe 26");
        assert_eq!(serde_json::to_string(&MacRelease::BigSur).unwrap(), r#""bigSur""#);
        assert!(serde_json::from_str::<MacRelease>(r#""elCapitan""#).is_err());
    }

    #[test]
    fn public_versions() {
        let version = |text: &str| text.parse::<MacVersion>().unwrap();
        for text in ["10.13", "10.15.4", "12.1", "12.0.1", "26"] {
            assert_eq!(version(text).to_string(), text);
        }
        assert_eq!(version("10.13.0"), version("10.13"));
        assert!(version("10.9") < version("10.13") && version("12.0.1") < version("12.1"));
        assert_eq!(version("10.14.6").release(), Some(MacRelease::Mojave));
        assert_eq!(version("15.5").release(), Some(MacRelease::Sequoia));
        for unknown in ["10.12", "10.16", "16", "25", "27"] {
            assert_eq!(version(unknown).release(), None, "{unknown}");
        }
        for bad in ["", ".", "10.", "10.13.6.1", "10.x", "+10", "100", "10,13", " 10"] {
            assert!(bad.parse::<MacVersion>().is_err(), "{bad}");
        }
    }

    #[test]
    fn kernel_versions_need_three_parts() {
        assert_eq!(darwin("24.0.0").to_string(), "24.0.0");
        assert_eq!(darwin("24.0.0").release(), Some(MacRelease::Sequoia));
        assert!(darwin("9.99.99") < darwin("20.0.0"));
        for bad in ["", "24", "24.0", "24.0.0.0", "24.0.100", "24.0.-1", "24..0"] {
            assert!(bad.parse::<DarwinVersion>().is_err(), "{bad}");
        }
    }

    #[test]
    fn ranges_include_both_ends() {
        let range = MacRelease::Sonoma.kernel_range();
        assert!(range.contains(darwin("23.0.0")) && range.contains(darwin("23.99.99")));
        assert!(!range.contains(darwin("22.99.99")) && !range.contains(darwin("24.0.0")));
        assert!(KernelRange::ALL.contains(darwin("1.0.0")));
    }

    #[test]
    fn ranges_intersect() {
        let from = |text| KernelRange { min: Some(darwin(text)), max: None };
        let to = |text| KernelRange { min: None, max: Some(darwin(text)) };
        let both = from("20.0.0").intersect(&to("22.99.99"));
        assert_eq!((both.min, both.max), (Some(darwin("20.0.0")), Some(darwin("22.99.99"))));
        assert_eq!(both.intersect(&KernelRange::ALL), both);
        assert!(from("23.0.0").intersect(&both).is_empty());
        assert!(!from("23.0.0").overlaps(&both));
        assert!(both.overlaps(&MacRelease::Monterey.kernel_range()));
    }

    #[test]
    fn a_missing_limit_is_empty_text() {
        let range = KernelRange { min: Some(darwin("21.0.0")), max: None };
        let json = serde_json::to_string(&range).unwrap();
        assert_eq!(json, r#"{"min":"21.0.0","max":""}"#);
        assert_eq!(serde_json::from_str::<KernelRange>(&json).unwrap(), range);
        assert_eq!(serde_json::from_str::<KernelRange>("{}").unwrap(), KernelRange::ALL);
        // A broken limit must not turn into "no limit".
        assert!(serde_json::from_str::<KernelRange>(r#"{"max":"22"}"#).is_err());
    }

    #[test]
    fn a_target_covers_the_whole_release() {
        let target = MacTarget::whole(MacRelease::Tahoe, darwin("25.1.0"));
        assert_eq!(target.first_boot, darwin("25.0.0"));
        assert!(target.release.kernel_range().contains(target.assumed_latest));
        let json = serde_json::to_string(&target).unwrap();
        assert_eq!(serde_json::from_str::<MacTarget>(&json).unwrap(), target);
    }
}
