//! For the maintainers' catalogue tool, which is described in `CATALOGUE.md`. The app
//! never uses this. It makes no requests: the tool does that.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::Path;

use hackbook_types::{RelPath, Sha256Hash};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::tree::{hash_reader, tree_hash};
use crate::unpack::{extract, tree_of};
use crate::{Cancel, ExtractRule, FetchError, UnpackLimits};

/// Size and hash of a file that a maintainer has downloaded.
pub fn measure_file(path: &Path) -> Result<(u64, Sha256Hash), FetchError> {
    hash_reader(File::open(path)?, &Cancel::new())
}

/// What to take out of an archive, before the tree hash is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub nested_zip: Option<RelPath>,
    pub source: RelPath,
    pub output: RelPath,
    pub is_dir: bool,
}

/// Unpacks with the code and the limits of the app, and gives rules with real tree
/// hashes. `folder` must not exist yet. It is kept, for the checks of the kexts.
pub fn measure_zip(archive: &Path, wanted: &[Wanted], folder: &Path) -> Result<Vec<ExtractRule>, FetchError> {
    let cancel = Cancel::new();
    let mut rules: Vec<ExtractRule> = wanted
        .iter()
        .cloned()
        .map(|Wanted { nested_zip, source, output, is_dir }| {
            ExtractRule { nested_zip, source, output, is_dir, tree_sha256: Sha256Hash([0; 32]) }
        })
        .collect();
    fs::create_dir(folder)?;
    extract(&mut File::open(archive)?, &rules, folder, UnpackLimits::default(), &cancel, &mut |_| {})?;
    for rule in &mut rules {
        rule.tree_sha256 = tree_hash(&tree_of(rule, folder, &cancel)?);
    }
    Ok(rules)
}

/// One build in Dortania's `latest.json` or `config.json` (07, rule S4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DortaniaBuild {
    pub version: String,
    pub commit: String,
    pub date_built: Option<String>,
    pub release_url: String,
    /// As published. The tool compares it with its own hash of the download.
    pub release_sha256: Option<Sha256Hash>,
}

/// The builds by product, and the products that could not be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DortaniaList {
    pub products: BTreeMap<String, Vec<DortaniaBuild>>,
    pub unreadable: Vec<String>,
}

/// Reads Dortania's list. Keys that start with `_` are metadata and are skipped. A
/// product with a surprise in it is named in `unreadable`, and the others still count.
pub fn read_dortania(json: &[u8]) -> Result<DortaniaList, serde_json::Error> {
    #[derive(Deserialize)]
    struct Product {
        versions: Vec<Version>,
    }
    #[derive(Deserialize)]
    struct Version {
        version: String,
        commit: Commit,
        #[serde(default)]
        date_built: Option<String>,
        links: Links,
        #[serde(default)]
        hashes: Option<Hashes>,
    }
    #[derive(Deserialize)]
    struct Commit {
        sha: String,
    }
    #[derive(Deserialize)]
    struct Links {
        release: String,
    }
    #[derive(Deserialize)]
    struct Hashes {
        release: Release,
    }
    #[derive(Deserialize)]
    struct Release {
        sha256: Sha256Hash,
    }

    let all: Map<String, Value> = serde_json::from_slice(json)?;
    let mut list = DortaniaList::default();
    for (name, value) in all.into_iter().filter(|(name, _)| !name.starts_with('_')) {
        let Ok(product) = serde_json::from_value::<Product>(value) else {
            list.unreadable.push(name);
            continue;
        };
        let builds = product.versions.into_iter().map(|v| DortaniaBuild {
            version: v.version,
            commit: v.commit.sha,
            date_built: v.date_built,
            release_url: v.links.release,
            release_sha256: v.hashes.map(|hashes| hashes.release.sha256),
        });
        list.products.insert(name, builds.collect());
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 07, section 10.1, test 14. Made-up values.
    #[test]
    fn dortania_metadata_is_skipped() {
        let sha = "ab".repeat(32);
        let json = format!(
            r#"{{"_version": 4,
                "Lilu": {{"type": "Kext", "versions": [{{"version": "9.9.9", "commit": {{"sha": "0123", "x": 1}},
                    "links": {{"release": "https://example.org/a.zip", "debug": ""}},
                    "hashes": {{"release": {{"sha256": "{sha}"}}}}, "release": {{"id": 1}}}}]}},
                "Odd": {{"versions": 4}}}}"#
        );
        let list = read_dortania(json.as_bytes()).unwrap();
        assert_eq!(list.products["Lilu"][0].version, "9.9.9");
        assert_eq!(list.products["Lilu"][0].release_sha256.unwrap().to_string(), sha);
        assert_eq!((list.products.len(), list.unreadable), (1, vec!["Odd".to_owned()]));
        assert!(read_dortania(b"[]").is_err());
    }
}
