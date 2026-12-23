//! The lowest macOS of each kext. On an older one it stays off without a word, so the table
//! of the planner must not name it there.

use std::collections::{BTreeMap, BTreeSet};

use hackbook_fetch::KextInfo;
use hackbook_kexts::plist::Plist;
use hackbook_types::{ComponentId, DarwinVersion, KernelRange, MacRelease, MacVersion};
use serde::Deserialize;

use crate::inspect::parts;
use crate::{Naming, Stop};

/// The first kernel that the planner's table allows, for each kext of each download.
#[derive(Debug)]
pub struct Limits {
    first: BTreeMap<(String, String), DarwinVersion>,
    /// Parts of a kext that no plan ever loads.
    never: BTreeSet<(String, String)>,
}

/// The parts of `kexts.json` that matter here.
#[derive(Deserialize)]
struct Table {
    kexts: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    #[serde(default)]
    kernel: KernelRange,
    builds: Vec<Build>,
}

#[derive(Deserialize)]
struct Build {
    component: Option<String>,
    #[serde(default)]
    kernel: KernelRange,
    bundles: Vec<Bundle>,
}

#[derive(Deserialize)]
struct Bundle {
    path: String,
    #[serde(rename = "use")]
    used: Option<String>,
}

impl Limits {
    pub fn bundled() -> Result<Limits, Stop> {
        Limits::read(include_str!("../../../engine/kexts/data/kexts.json"))
    }

    pub fn read(json: &str) -> Result<Limits, Stop> {
        let table: Table = serde_json::from_str(json).named("kexts.json")?;
        let mut limits = Limits { first: BTreeMap::new(), never: BTreeSet::new() };
        for row in table.kexts {
            for build in row.builds {
                let Some(component) = build.component else { continue };
                let first = DarwinVersion::new(MacRelease::HighSierra.darwin_major(), 0, 0);
                let first = row.kernel.intersect(&build.kernel).min.map_or(first, |min| min.max(first));
                for bundle in build.bundles {
                    let place = (component.clone(), bundle.path);
                    if bundle.used.as_deref() == Some("never") {
                        limits.never.insert(place.clone());
                    }
                    limits.first.insert(place, first);
                }
            }
        }
        Ok(limits)
    }

    /// What such a kext needs does not matter, because macOS never loads it.
    pub fn is_never_used(&self, id: &ComponentId, kext: &KextInfo) -> bool {
        self.never.contains(&(id.to_string(), kext.path.to_string()))
    }

    /// A kext that the table does not have can't get into a plan.
    pub fn check(&self, id: &ComponentId, kext: &KextInfo) -> Result<(), Stop> {
        let first = self.first.get(&(id.to_string(), kext.path.to_string()));
        match (first, kext.lowest_kernel) {
            (Some(first), Some(lowest)) if *first < lowest => {
                Err(Stop(format!("{}: needs kernel {lowest}, and kexts.json has it from {first} on", kext.path)))
            }
            _ => Ok(()),
        }
    }
}

/// The first kernel that a kext accepts, from its `Info.plist`. `None` if it doesn't say.
pub fn lowest_kernel(info: &Plist, libraries: &BTreeMap<String, String>) -> Result<Option<DarwinVersion>, Stop> {
    let macos = info.get("LSMinimumSystemVersion").and_then(Plist::text).map(first_kernel).transpose()?.flatten();
    let mut lowest = macos;
    for (_, version) in libraries.iter().filter(|(name, _)| name.starts_with("com.apple.kpi.")) {
        let number = |at: usize| parts(version).get(at).copied().unwrap_or(0).try_into().named(version);
        lowest = lowest.max(Some(DarwinVersion::new(number(0)?, number(1)?, number(2)?)));
    }
    Ok(lowest)
}

/// Only the release counts: `10.14.4` gives the first kernel of 10.14. `None` for a macOS
/// before the ones that we cover.
fn first_kernel(macos: &str) -> Result<Option<DarwinVersion>, Stop> {
    let number = |at: usize| parts(macos).get(at).copied().unwrap_or(0).try_into().named(macos);
    let version = MacVersion::new(number(0)?, number(1)?, 0);
    let release = version.release();
    if release.is_none() && version > MacRelease::HighSierra.version() {
        return Err(Stop(format!("asks for macOS {macos}, which we don't know")));
    }
    Ok(release.map(|release| DarwinVersion::new(release.darwin_major(), 0, 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lowest(macos: &str, kpi: &str) -> Result<String, Stop> {
        let info = Plist::Dict(vec![("LSMinimumSystemVersion".into(), Plist::Text(macos.into()))]);
        let libraries = BTreeMap::from([("com.apple.kpi.iokit".into(), kpi.into()), ("org.example.Bus".into(), "99".into())]);
        lowest_kernel(&info, &libraries).map(|kernel| kernel.unwrap().to_string())
    }

    #[test]
    fn the_stricter_of_two_limits() {
        assert_eq!(lowest("10.6", "8.0.0b1").unwrap(), "8.0.0");
        assert_eq!(lowest("10.13.6", "8.10").unwrap(), "17.0.0");
        assert_eq!(lowest("10.14", "18.5").unwrap(), "18.5.0");
        assert_eq!(lowest("11.0", "8").unwrap(), "20.0.0");
        assert_eq!(lowest("26.1", "8").unwrap(), "25.0.0");
        for (macos, kpi) in [("16", "8"), ("99.0", "8"), ("10.14", "999")] {
            assert!(lowest(macos, kpi).is_err(), "{macos} {kpi}");
        }
        assert_eq!(lowest_kernel(&Plist::Dict(vec![]), &BTreeMap::new()).unwrap(), None);
    }
}
