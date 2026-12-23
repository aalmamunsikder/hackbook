//! The catalogue: the only source of versions, addresses and hashes (07, 2.1 and 3.1).
//!
//! Reading is strict. An unknown field, a missing hash or a rule that does not hold
//! refuses the whole file, because a half-understood catalogue is worse than an old one.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Deref;
use std::str::FromStr;

use hackbook_types::{ComponentId, DarwinVersion, MacRelease, ParseError, RelPath, Sha256Hash};
use serde::{Deserialize, Serialize};

use crate::address::is_download_host;
use crate::{HttpsUrl, UtcTime};

/// The list of downloads that comes with the app, made by `tools/catalogue`. It is part of
/// the program and not signed yet, so [`crate::CatalogueStore`] doesn't take it.
pub const BUNDLED: &[u8] = include_bytes!("../catalogue/catalogue.json");

/// An empty catalogue, for an app that shall download nothing. See `CATALOGUE.md`.
pub const BUILT_IN: &[u8] = include_bytes!("../catalogue/template.json");

/// The only format that this app reads.
pub const FORMAT: u32 = 1;

/// 07, rule T3.
pub const MAX_CATALOGUE_BYTES: usize = 4 * 1024 * 1024;

/// The largest single download. OpenCore Legacy Patcher has almost this size. Hackbook only names it: it is
/// downloaded in macOS.
pub const MAX_COMPONENT_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CatalogueProblem {
    #[error("the catalogue is too large")]
    TooBig,
    #[error("the catalogue cannot be read: {0}")]
    Unreadable(String),
    #[error("the catalogue breaks a rule at {at}: {rule}")]
    Rule { at: String, rule: &'static str },
    #[error("the signature of the catalogue is not valid")]
    Signature,
    #[error("the catalogue is not newer than the one in use")]
    NotNewer,
    #[error("the catalogue needs a newer version of this app")]
    NeedsNewerApp,
    /// The app was built without a real catalogue.
    #[error("the catalogue is an empty template")]
    Template,
}

fn broken(at: impl fmt::Display, rule: &'static str) -> CatalogueProblem {
    CatalogueProblem::Rule { at: at.to_string(), rule }
}

/// A catalogue that passed every check. There is no other way to make one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalogue(CatalogueFile);

impl Deref for Catalogue {
    type Target = CatalogueFile;

    fn deref(&self) -> &CatalogueFile {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CatalogueStatus {
    /// Has no downloads and can't be used for a build.
    Template,
    Published,
}

/// The file as it is written. Use [`Catalogue`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogueFile {
    pub format: u32,
    pub status: CatalogueStatus,
    /// Goes up with every publication.
    pub sequence: u64,
    pub published_utc: UtcTime,
    pub min_app_version: AppVersion,
    /// The version that `config.plist` and `ocvalidate` have to match.
    pub opencore_version: String,
    /// The layout of `config.plist`. The config crate must support it.
    pub config_schema: String,
    pub components: Vec<Component>,
    /// How to ask Apple for each release (07, section 4.2). Used only with the
    /// feature `recovery`.
    pub recovery: Vec<RecoveryRow>,
    /// Never use these files again, even if they are in the cache.
    pub revoked_sha256: BTreeSet<Sha256Hash>,
}

/// One download.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Component {
    pub id: ComponentId,
    /// For people, for example `Lilu`.
    pub display_name: String,
    pub version: String,
    /// Evidence for reviewers. The addresses must agree with it.
    pub origin: Origin,
    /// Tried in this order. All must give the same bytes.
    pub urls: Vec<HttpsUrl>,
    /// The exact number of bytes.
    pub size: u64,
    /// Of the downloaded file. There is no component without it.
    pub sha256: Sha256Hash,
    pub payload: Payload,
    pub licence: LicenceInfo,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Origin {
    /// The project's own release on GitHub. `repo` is `owner/name`.
    OfficialRelease { repo: String, tag: String },
    /// A build by Dortania of one commit. `notes` must say why it is needed.
    DortaniaBuild { product: String, commit: String },
    /// One file of the original repository at a fixed commit.
    PinnedCommit { repo: String, commit: String, path: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Payload {
    ZipArchive {
        extract: Vec<ExtractRule>,
        /// What a maintainer read from the kexts inside, so that kexts can be planned
        /// before any download (00, B07).
        #[serde(default)]
        kexts: Vec<KextInfo>,
    },
    /// One file, used as it is. `output` is its name in a build plan.
    SingleFile {
        output: RelPath,
        /// Only if the file is the `Info.plist` of a kext without a program.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        kexts: Vec<KextInfo>,
    },
    /// Kernel patches that the config crate reads.
    PatchPlist { output: RelPath },
}

impl Payload {
    /// The names that a build plan can ask for.
    pub fn outputs(&self) -> Vec<&RelPath> {
        match self {
            Payload::ZipArchive { extract, .. } => extract.iter().map(|rule| &rule.output).collect(),
            Payload::SingleFile { output, .. } | Payload::PatchPlist { output } => vec![output],
        }
    }

    /// Facts about the kexts inside.
    pub fn kexts(&self) -> &[KextInfo] {
        match self {
            Payload::ZipArchive { kexts, .. } | Payload::SingleFile { kexts, .. } => kexts,
            Payload::PatchPlist { .. } => &[],
        }
    }
}

/// One file or folder to take out of a zip file. Nothing else is taken.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtractRule {
    /// A zip file inside the download that holds `source`. Deeper nesting can't be
    /// written down, and is not supported.
    #[serde(default)]
    pub nested_zip: Option<RelPath>,
    /// The exact path in the archive, for example `Kexts/Lilu.kext`.
    pub source: RelPath,
    /// The name in a build plan, for example `Lilu.kext`.
    pub output: RelPath,
    pub is_dir: bool,
    /// The tree hash of rule C6. Paths start below `output`. For a single file, the
    /// only path is the last part of `output`.
    pub tree_sha256: Sha256Hash,
}

/// Facts from the `Info.plist` of one kext in the archive, nested plug-ins included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KextInfo {
    /// Starts with the output that holds it: `VoodooPS2Controller.kext/Contents/PlugIns/VoodooInput.kext`.
    pub path: RelPath,
    pub identifier: String,
    pub bundle_version: String,
    /// Below the kext, for example `Contents/MacOS/Lilu`. `None` if it has no code.
    pub executable: Option<RelPath>,
    /// `OSBundleLibraries`: identifier and lowest version.
    pub libraries: BTreeMap<String, String>,
    /// The first kernel that it accepts: `LSMinimumSystemVersion` and the `com.apple.kpi`
    /// libraries, the stricter one. `None` if it doesn't say.
    #[serde(default)]
    pub lowest_kernel: Option<DarwinVersion>,
    /// `IOPCIMatch` and `IOPCIPrimaryMatch` as written.
    #[serde(default)]
    pub pci_matches: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LicenceInfo {
    /// `None` if we could not establish one. Then nobody may pass the file on.
    pub spdx: Option<String>,
    pub text_url: Option<HttpsUrl>,
    /// Only a reviewer may set this (07, rule L1).
    #[serde(default)]
    pub may_mirror: bool,
    pub notice: Option<String>,
}

/// What to ask Apple for. The values are public examples from the OpenCore project,
/// never those of a real Mac.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecoveryRow {
    pub macos: MacRelease,
    pub board_id: String,
    pub mlb: String,
    pub os_type: OsType,
    /// What the maintainers' tool got for this question. A published catalogue has it.
    #[serde(default)]
    pub seen: Option<SeenRecovery>,
}

/// One image of Apple. The answer does not name the macOS inside.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeenRecovery {
    /// Apple's own number, the field `AP`.
    pub product: String,
    /// Of the image, from the signed list.
    pub size: u64,
    /// The list has the hashes of the whole image, so the same list means the same image.
    pub chunklist_sha256: Sha256Hash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OsType {
    Default,
    Latest,
}

/// `major.minor.patch` of this app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AppVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl FromStr for AppVersion {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let bad = || ParseError::new("app version", text);
        let number = |part: &str| {
            let plain = (1..=5).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
            if plain { part.parse::<u16>().map_err(|_| bad()) } else { Err(bad()) }
        };
        match text.split('.').collect::<Vec<_>>()[..] {
            [major, minor, patch] => {
                Ok(AppVersion { major: number(major)?, minor: number(minor)?, patch: number(patch)? })
            }
            _ => Err(bad()),
        }
    }
}

impl TryFrom<String> for AppVersion {
    type Error = ParseError;

    fn try_from(text: String) -> Result<Self, ParseError> {
        text.parse()
    }
}

impl From<AppVersion> for String {
    fn from(version: AppVersion) -> String {
        version.to_string()
    }
}

impl fmt::Display for AppVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl Catalogue {
    /// The real list of downloads in the app itself.
    pub fn bundled() -> Result<Catalogue, CatalogueProblem> {
        Catalogue::parse(BUNDLED)
    }

    /// The empty template in the app itself.
    pub fn built_in() -> Result<Catalogue, CatalogueProblem> {
        Catalogue::parse(BUILT_IN)
    }

    /// Reads and checks a catalogue. This says nothing about who made it: see
    /// [`crate::CatalogueStore`].
    pub fn parse(json: &[u8]) -> Result<Catalogue, CatalogueProblem> {
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        if json.len() > MAX_CATALOGUE_BYTES {
            return Err(CatalogueProblem::TooBig);
        }
        let unreadable = |error: serde_json::Error| CatalogueProblem::Unreadable(error.to_string());
        // A later format may have other fields, so its number is looked at first.
        if serde_json::from_slice::<Format>(json).map_err(unreadable)?.format != FORMAT {
            return Err(CatalogueProblem::NeedsNewerApp);
        }
        let file: CatalogueFile = serde_json::from_slice(json).map_err(unreadable)?;
        file.check()?;
        Ok(Catalogue(file))
    }

    pub fn component(&self, id: &ComponentId) -> Option<&Component> {
        self.components.iter().find(|component| component.id == *id)
    }

    pub fn recovery_row(&self, macos: MacRelease) -> Option<&RecoveryRow> {
        self.recovery.iter().find(|row| row.macos == macos)
    }

    /// Older than 90 days: worth a quiet note (07, section 3.7).
    pub fn is_old(&self, now_unix_seconds: u64) -> bool {
        now_unix_seconds.saturating_sub(self.published_utc.unix_seconds()) > 90 * 24 * 60 * 60
    }
}

/// SHA-256 of nothing at all. A sure sign that a tool failed.
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn is_real_hash(hash: &Sha256Hash) -> bool {
    hash.0 != [0; 32] && hash.to_string() != EMPTY_SHA256
}

fn is_text(text: &str, longest: usize) -> bool {
    !text.trim().is_empty() && text.len() <= longest && !text.chars().any(char::is_control)
}

fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `inner` is `outer`, or lies in that folder. Upper and lower case are the same.
fn is_below(inner: &RelPath, outer: &RelPath) -> bool {
    let (inner, outer) = (inner.without_case(), outer.without_case());
    inner.strip_prefix(&outer).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl CatalogueFile {
    fn check(&self) -> Result<(), CatalogueProblem> {
        match self.status {
            CatalogueStatus::Template => {
                let empty = self.components.is_empty() && self.recovery.is_empty() && self.sequence == 0;
                return if empty { Ok(()) } else { Err(broken("status", "a template must be empty")) };
            }
            CatalogueStatus::Published if self.components.is_empty() || self.sequence == 0 => {
                return Err(broken("status", "a published catalogue needs downloads and a sequence number"));
            }
            CatalogueStatus::Published => {}
        }
        if !is_text(&self.opencore_version, 40) || !is_text(&self.config_schema, 40) {
            return Err(broken("opencoreVersion", "the OpenCore version and the config schema are needed"));
        }
        let mut ids = BTreeSet::new();
        for component in &self.components {
            let id = &component.id;
            // The id is also the name of a folder.
            if id.as_str().parse::<RelPath>().is_err() || !ids.insert(id.as_str().to_ascii_lowercase()) {
                return Err(broken(id, "the id is used twice or can't be a folder name"));
            }
            component.check().map_err(|rule| broken(id, rule))?;
            if self.revoked_sha256.contains(&component.sha256) {
                return Err(broken(id, "the file is revoked"));
            }
            if ["opencore", "opencore-debug"].contains(&id.as_str()) && component.version != self.opencore_version {
                return Err(broken(id, "opencoreVersion is another version"));
            }
        }
        let mut releases = Vec::new();
        for row in &self.recovery {
            row.check().map_err(|rule| broken(row.macos, rule))?;
            if !row.seen.as_ref().is_some_and(SeenRecovery::is_real) {
                return Err(broken(row.macos, "nobody has asked Apple for this image"));
            }
            if releases.contains(&row.macos) {
                return Err(broken(row.macos, "the release is used twice"));
            }
            releases.push(row.macos);
        }
        Ok(())
    }
}

impl Component {
    fn check(&self) -> Result<(), &'static str> {
        if !is_text(&self.display_name, 80) || !is_text(&self.version, 40) {
            return Err("a name and a version are needed");
        }
        if !(1..=MAX_COMPONENT_BYTES).contains(&self.size) {
            return Err("the size is zero or too large");
        }
        if !is_real_hash(&self.sha256) {
            return Err("this is not the hash of a file");
        }
        if self.urls.is_empty() {
            return Err("an address is needed");
        }
        self.urls.iter().try_for_each(|url| self.origin.check(url))?;
        if matches!(self.origin, Origin::DortaniaBuild { .. }) && !self.notes.iter().any(|note| is_text(note, 2000)) {
            return Err("the notes must say why the official release is not enough");
        }
        if self.licence.may_mirror && self.licence.spdx.is_none() {
            return Err("a file without a known licence can't be mirrored");
        }
        self.payload.check()
    }
}

impl Origin {
    /// The address must be one fixed file of the named origin (07, rule S2). A branch
    /// or "latest" would give other bytes on another day.
    fn check(&self, url: &HttpsUrl) -> Result<(), &'static str> {
        if !is_download_host(url.host()) {
            return Err("the host is not on the list of this app");
        }
        if url.as_str().contains(['?', '%']) || url.as_str().to_ascii_lowercase().contains("nightly") {
            return Err("the address has a query, coded characters or a nightly build");
        }
        let path = url.web().path().trim_start_matches('/');
        let github = url.host() == "github.com";
        let fits = match self {
            Origin::OfficialRelease { repo, tag } => {
                is_repo(repo)
                    && is_text(tag, 100)
                    && tag != "latest"
                    && github
                    && is_one_file(path.strip_prefix(&format!("{repo}/releases/download/{tag}/")))
            }
            Origin::DortaniaBuild { product, commit } => {
                let tag = path.strip_prefix("dortania/build-repo/releases/download/");
                is_text(product, 80)
                    && is_commit(commit)
                    && github
                    && tag.is_some_and(|tag| commit.get(..7).is_some_and(|short| tag.contains(short)))
            }
            Origin::PinnedCommit { repo, commit, path: file } => {
                let start = if github { format!("{repo}/raw/{commit}/") } else { format!("{repo}/{commit}/") };
                is_repo(repo) && is_commit(commit) && !file.is_empty() && path.strip_prefix(&start) == Some(file)
            }
        };
        if fits { Ok(()) } else { Err("the address does not fit the origin") }
    }
}

fn is_repo(repo: &str) -> bool {
    let good = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    repo.split('/').count() == 2 && repo.split('/').all(good)
}

fn is_one_file(rest: Option<&str>) -> bool {
    rest.is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
}

impl Payload {
    fn check(&self) -> Result<(), &'static str> {
        let (extract, kexts) = match self {
            Payload::ZipArchive { extract, kexts } => (extract, kexts),
            Payload::SingleFile { output, kexts } => {
                let fits = |kext: &KextInfo| {
                    let plist = output.as_str() == format!("{}/Contents/Info.plist", kext.path);
                    plist && kext.executable.is_none() && is_text(&kext.identifier, 200) && is_text(&kext.bundle_version, 40)
                };
                return if kexts.len() <= 1 && kexts.iter().all(fits) { Ok(()) } else { Err("a single file is not this kext") };
            }
            Payload::PatchPlist { .. } => return Ok(()),
        };
        if extract.is_empty() {
            return Err("a zip file needs a rule for what to take out");
        }
        for (at, rule) in extract.iter().enumerate() {
            if !is_real_hash(&rule.tree_sha256) {
                return Err("a tree hash is not the hash of files");
            }
            let others = extract.iter().take(at);
            if others.map(|other| &other.output).any(|o| is_below(&rule.output, o) || is_below(o, &rule.output)) {
                return Err("two outputs have the same place");
            }
        }
        let mut paths = BTreeSet::new();
        for kext in kexts {
            if !extract.iter().any(|rule| rule.is_dir && is_below(&kext.path, &rule.output)) {
                return Err("a kext is not in any output");
            }
            if !paths.insert(kext.path.without_case()) {
                return Err("a kext is named twice");
            }
            if !is_text(&kext.identifier, 200) || !is_text(&kext.bundle_version, 40) {
                return Err("a kext needs an identifier and a version");
            }
        }
        Ok(())
    }
}

impl SeenRecovery {
    /// FAT32 can't hold an image of 4 GiB.
    fn is_real(&self) -> bool {
        is_text(&self.product, 64)
            && (1..=u64::from(u32::MAX)).contains(&self.size)
            && is_real_hash(&self.chunklist_sha256)
    }
}

impl RecoveryRow {
    /// The serial part must begin with eleven zeros. So the number of a real Mac can
    /// never get in here by mistake.
    pub fn check(&self) -> Result<(), &'static str> {
        let upper_hex = |b: u8| b.is_ascii_digit() || (b'A'..=b'F').contains(&b);
        let board = self.board_id.strip_prefix("Mac-");
        if !board.is_some_and(|id| matches!(id.len(), 8 | 16) && id.bytes().all(upper_hex)) {
            return Err("the board identifier is not valid");
        }
        let model = self.mlb.strip_prefix("00000000000");
        if !model.is_some_and(|m| m.len() == 6 && m.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())) {
            return Err("the serial part is not one of the public examples");
        }
        Ok(())
    }
}
