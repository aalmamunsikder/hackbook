//! Builds support maps from short rows, so that the code reads like the tables in spec 02.

use std::ops::RangeInclusive;

use hackbook_types::{
    Evidence, MacRelease, MacVersion, Need, RuleId, Stability, SupportCell, SupportMap, SupportPath,
};

/// Path, stability, and whether the device works without Metal only.
pub(crate) type Kind = (SupportPath, Stability, bool);

use Stability::{Community, Experimental, Stable};
use SupportPath::{InjectedKext, Native, NativeTweaked, PostInstall, RootPatch};

// The codes of spec 02, step 3: path (N T K P O), stability (S C X), then `N` for no Metal.
pub(crate) const NS: Kind = (Native, Stable, false);
pub(crate) const NC: Kind = (Native, Community, false);
pub(crate) const NX: Kind = (Native, Experimental, false);
pub(crate) const TS: Kind = (NativeTweaked, Stable, false);
pub(crate) const TC: Kind = (NativeTweaked, Community, false);
pub(crate) const TX: Kind = (NativeTweaked, Experimental, false);
pub(crate) const KS: Kind = (InjectedKext, Stable, false);
pub(crate) const KC: Kind = (InjectedKext, Community, false);
pub(crate) const KX: Kind = (InjectedKext, Experimental, false);
pub(crate) const PC: Kind = (PostInstall, Community, false);
pub(crate) const PX: Kind = (PostInstall, Experimental, false);
pub(crate) const OC: Kind = (RootPatch, Community, false);
pub(crate) const OX: Kind = (RootPatch, Experimental, false);
pub(crate) const OCN: Kind = (RootPatch, Community, true);
pub(crate) const OXN: Kind = (RootPatch, Experimental, true);

/// Kernel major versions, as in the spec: 17 is High Sierra, 25 is Tahoe.
pub(crate) type Majors = RangeInclusive<u8>;
pub(crate) const ALL: Majors = 17..=25;

/// The support of one device while it is being worked out. Empty means "works nowhere".
#[derive(Clone, Debug, Default)]
pub(crate) struct Cells(pub SupportMap);

impl Cells {
    pub fn none() -> Self {
        Cells::default()
    }

    pub fn new(rule: &'static str, evidence: Evidence, rows: &[(Majors, Kind)]) -> Self {
        let mut map = SupportMap::new();
        for (majors, (path, stability, renderer_limited)) in rows {
            for release in releases(majors) {
                map.insert(
                    release,
                    SupportCell {
                        path: *path,
                        stability: *stability,
                        minimum: None,
                        renderer_limited: *renderer_limited,
                        needs: (*path == RootPatch).then_some(Need::RootPatcher).into_iter().collect(),
                        evidence,
                        rule: RuleId::from_static(rule),
                    },
                );
            }
        }
        Cells(map)
    }

    fn change(mut self, majors: Majors, change: impl Fn(&mut SupportCell)) -> Self {
        for release in releases(&majors) {
            if let Some(cell) = self.0.get_mut(&release) {
                change(cell);
            }
        }
        self
    }

    pub fn need(self, majors: Majors, need: Need) -> Self {
        self.change(majors, |cell| {
            cell.needs.insert(need);
        })
    }

    /// Lowers the evidence. It never raises it.
    pub fn at_most(self, majors: Majors, evidence: Evidence) -> Self {
        self.change(majors, |cell| cell.evidence = cell.evidence.min(evidence))
    }

    pub fn rule(self, majors: Majors, rule: &'static str) -> Self {
        self.change(majors, |cell| cell.rule = RuleId::from_static(rule))
    }

    /// The lowest point version within one release.
    pub fn minimum(self, major: u8, minor: u8, patch: u8) -> Self {
        let version = MacVersion::new(major, minor, patch);
        match version.release() {
            Some(release) => {
                let darwin = release.darwin_major();
                self.change(darwin..=darwin, |cell| cell.minimum = Some(version))
            }
            None => self,
        }
    }
}

pub(crate) fn releases(majors: &Majors) -> impl Iterator<Item = MacRelease> {
    let majors = majors.clone();
    MacRelease::ALL.into_iter().filter(move |release| majors.contains(&release.darwin_major()))
}
