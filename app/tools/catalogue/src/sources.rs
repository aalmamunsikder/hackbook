//! `sources.json`: what the catalogue shall contain. People write it, so it has no hashes
//! and no sizes. A field that we don't know is refused, and so is a hash.

use hackbook_fetch::{AppVersion, HttpsUrl, LicenceInfo, Origin, RecoveryRow};
use hackbook_types::{ComponentId, RelPath};
use serde::Deserialize;

use crate::{Naming, Stop};

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sources {
    pub about: String,
    pub min_app_version: AppVersion,
    /// The layout of `config.plist`: the OpenCore version that the config crate writes for.
    pub config_schema: String,
    /// The questions to Apple, one for each macOS. The tool adds what Apple answers.
    #[serde(default)]
    pub recovery: Vec<RecoveryRow>,
    pub downloads: Vec<Download>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Download {
    pub id: ComponentId,
    pub display_name: String,
    pub version: String,
    #[serde(default)]
    pub state: State,
    pub from: From,
    pub take: Take,
    pub licence: LicenceInfo,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    Measure,
    /// Known, but nobody has downloaded it yet. The tool doesn't touch it.
    NotMeasured,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum From {
    /// One file of a release on GitHub.
    Release { repo: String, tag: String, asset: String },
    /// One file of a repository at a fixed commit.
    Commit { repo: String, commit: String, path: String },
    /// What Dortania's build server made from one commit of `product`. Not an official
    /// release, so the notes must say why we take it.
    Dortania { product: String, commit: String, asset: String },
}

const DORTANIA: &str = "dortania/build-repo";

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Take {
    Zip { files: Vec<TakeFile> },
    /// The download itself is the file.
    File { output: RelPath },
    /// The list of kernel patches for AMD processors.
    Patches { output: RelPath },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TakeFile {
    #[serde(default)]
    pub nested_zip: Option<RelPath>,
    pub source: RelPath,
    /// The name in a build plan. A name that ends in `.kext` is a folder.
    pub output: RelPath,
    /// For a kext: the `CFBundleIdentifier` that we expect.
    #[serde(default)]
    pub identifier: Option<String>,
}

impl TakeFile {
    pub fn is_kext(&self) -> bool {
        self.output.as_str().ends_with(".kext")
    }
}

impl Sources {
    pub fn read(json: &[u8]) -> Result<Sources, Stop> {
        let sources: Sources = serde_json::from_slice(json).named("sources.json")?;
        for (at, item) in sources.downloads.iter().enumerate() {
            item.from.url().named(&item.id)?;
            if matches!(item.from, From::Dortania { .. }) && item.notes.is_empty() {
                return Err(Stop(format!("{}: say in the notes why this is no official release", item.id)));
            }
            if sources.downloads.iter().take(at).any(|other| other.id == item.id) {
                return Err(Stop(format!("{}: the id is used twice", item.id)));
            }
        }
        for row in &sources.recovery {
            row.check().named(row.macos)?;
            if row.seen.is_some() {
                return Err(Stop(format!("{}: only the tool may write what Apple answers", row.macos)));
            }
        }
        Ok(sources)
    }
}

impl From {
    pub fn origin(&self) -> Origin {
        match self.clone() {
            From::Release { repo, tag, .. } => Origin::OfficialRelease { repo, tag },
            From::Commit { repo, commit, path } => Origin::PinnedCommit { repo, commit, path },
            From::Dortania { product, commit, .. } => Origin::DortaniaBuild { product, commit },
        }
    }

    /// Repository, tag and file of a release on GitHub.
    pub fn release(&self) -> Option<(String, String, &str)> {
        match self {
            From::Release { repo, tag, asset } => Some((repo.clone(), tag.clone(), asset)),
            From::Commit { .. } => None,
            From::Dortania { product, commit, asset } => {
                Some((DORTANIA.into(), format!("{product}-{}", commit.get(..7)?), asset))
            }
        }
    }

    /// Always one fixed file. `Catalogue::parse` checks the address again.
    pub fn url(&self) -> Result<HttpsUrl, Stop> {
        let one = |text: &str| !matches!(text, "" | "." | "..") && !text.contains('/') && !text.eq_ignore_ascii_case("latest");
        // Some projects have tags such as `Releases/v9.0`.
        let fixed = |tag: &str| tag.split('/').all(one);
        let whole = match self {
            From::Release { .. } => true,
            From::Commit { commit, .. } | From::Dortania { commit, .. } => {
                commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit())
            }
        };
        let url = match (self, self.release()) {
            (From::Commit { repo, commit, path }, _) if whole => {
                format!("https://raw.githubusercontent.com/{repo}/{commit}/{path}")
            }
            (_, Some((repo, tag, asset))) if whole && fixed(&tag) && one(asset) => {
                format!("https://github.com/{repo}/releases/download/{tag}/{asset}")
            }
            _ => return Err(Stop("a fixed tag or a whole commit is needed, never \"latest\" or a branch".into())),
        };
        url.parse().named("the address")
    }
}
