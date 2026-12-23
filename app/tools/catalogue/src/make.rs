//! From `sources.json` to a finished catalogue.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use hackbook_fetch::maintainer::{measure_zip, Wanted};
use hackbook_fetch::{
    Catalogue, CatalogueFile, CatalogueStatus, Component, Http, Payload, UtcTime, FORMAT,
};
use hackbook_types::ComponentId;

use crate::github::GitHub;
use crate::limits::Limits;
use crate::sources::{Download, Sources, State, Take};
use crate::store::{Bytes, Store};
use crate::{apple, inspect, Naming, Stop};

pub struct Job<'a> {
    pub sources: &'a Sources,
    /// The data folder of an app: the downloads go into its cache.
    pub data: &'a Path,
    /// The last catalogue, if there is one. Its addresses must still give the same files.
    pub last: Option<&'a Catalogue>,
    pub published: UtcTime,
    pub http: &'a dyn Http,
    /// What the planner thinks of the kexts.
    pub limits: &'a Limits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Digest {
    /// The file has the hash that GitHub publishes.
    Same,
    /// GitHub publishes none, so nobody but us vouches for this hash.
    NonePublished,
}

/// What happened to one download.
#[derive(Clone, Debug)]
pub struct Measured {
    pub id: ComponentId,
    pub bytes: u64,
    pub digest: Digest,
    /// False if the file was in the cache already.
    pub downloaded: bool,
}

#[derive(Debug)]
pub struct Made {
    pub catalogue: Catalogue,
    /// The text of the file. The same as before if nothing has changed.
    pub json: String,
    pub changed: bool,
    pub measured: Vec<Measured>,
    /// What a person should look at.
    pub remarks: Vec<String>,
}

/// Makes the catalogue. Any doubt is an error, and then there is none.
pub fn make(job: &Job<'_>) -> Result<Made, Stop> {
    let answers = job.data.join("answers");
    let github = GitHub { http: job.http, answers: answers.clone() };
    let mut store = Store::open(job.data, &answers)?;
    let work = Work::new(job.data)?;
    let (mut components, mut measured, mut remarks) = (Vec::new(), Vec::new(), Vec::new());
    for item in job.sources.downloads.iter().filter(|item| item.state == State::Measure) {
        let (component, about) = one(item, job, &github, &mut store, &work, &mut remarks).named(&item.id)?;
        components.push(component);
        measured.push(about);
    }
    for item in &components {
        item.payload.kexts().iter().try_for_each(|kext| job.limits.check(&item.id, kext))?;
    }
    let used = |item: &Component| -> Vec<_> {
        item.payload.kexts().iter().filter(|kext| !job.limits.is_never_used(&item.id, kext)).cloned().collect()
    };
    let kexts: Vec<_> = components.iter().map(used).collect();
    inspect::check_libraries(&kexts.iter().map(Vec::as_slice).collect::<Vec<_>>())?;

    let mut recovery = Vec::new();
    for row in &job.sources.recovery {
        let row = apple::answered(row, &answers, job.http)?;
        // Rule R9: a new image may hold another version of macOS.
        let last = job.last.and_then(|last| last.recovery_row(row.macos)).and_then(|old| old.seen.as_ref());
        if last.is_some() && last != row.seen.as_ref() {
            remarks.push(format!("{}: Apple has another image than last time. Find out which version it is", row.macos));
        }
        recovery.push(row);
    }

    let opencore = components.iter().find(|item| item.id.as_str() == "opencore");
    let mut file = CatalogueFile {
        format: FORMAT,
        status: CatalogueStatus::Published,
        sequence: job.last.map_or(0, |last| last.sequence).saturating_add(1),
        published_utc: job.published,
        min_app_version: job.sources.min_app_version,
        opencore_version: opencore.named("a download with the id opencore is needed")?.version.clone(),
        config_schema: job.sources.config_schema.clone(),
        components,
        recovery,
        revoked_sha256: job.last.map_or_else(BTreeSet::new, |last| last.revoked_sha256.clone()),
    };
    let mut changed = true;
    if let Some(last) = job.last {
        let new = (file.sequence, file.published_utc);
        (file.sequence, file.published_utc) = (last.sequence, last.published_utc);
        changed = file != **last;
        if changed {
            (file.sequence, file.published_utc) = new;
        }
    }
    let mut json = serde_json::to_string_pretty(&file).named("the catalogue")?;
    json.push('\n');
    let catalogue = Catalogue::parse(json.as_bytes()).named("the new catalogue")?;
    Ok(Made { catalogue, json, changed, measured, remarks })
}

fn one(
    item: &Download,
    job: &Job<'_>,
    github: &GitHub<'_>,
    store: &mut Store,
    work: &Work,
    remarks: &mut Vec<String>,
) -> Result<(Component, Measured), Stop> {
    let url = item.from.url()?;
    let published = match item.from.release() {
        Some((repo, tag, asset)) => Some(github.asset(&repo, &tag, asset)?),
        None => None,
    };
    let last = job.last.and_then(|last| last.components.iter().find(|old| old.urls.contains(&url)));
    let last = last.map(|old| Bytes { size: old.size, sha256: old.sha256 });
    let (bytes, path, downloaded) = store.file(&url, published, last, github)?;
    let payload = match &item.take {
        Take::File { output } => Payload::SingleFile { output: output.clone(), kexts: inspect::lone(&item.id, output, &path)? },
        Take::Patches { output } => Payload::PatchPlist { output: output.clone() },
        Take::Zip { files } => {
            let folder = work.0.join(item.id.as_str());
            let wanted: Vec<_> = files
                .iter()
                .map(|file| Wanted {
                    nested_zip: file.nested_zip.clone(),
                    source: file.source.clone(),
                    output: file.output.clone(),
                    is_dir: file.is_kext(),
                })
                .collect();
            let extract = measure_zip(&path, &wanted, &folder).named("unpacking")?;
            Payload::ZipArchive { extract, kexts: inspect::kexts(&item.id, &folder, files, remarks)? }
        }
    };
    let digest = match published.and_then(|asset| asset.sha256) {
        Some(_) => Digest::Same,
        None => Digest::NonePublished,
    };
    let component = Component {
        id: item.id.clone(),
        display_name: item.display_name.clone(),
        version: item.version.clone(),
        origin: item.from.origin(),
        urls: vec![url],
        size: bytes.size,
        sha256: bytes.sha256,
        payload,
        licence: item.licence.clone(),
        notes: item.notes.clone(),
    };
    Ok((component, Measured { id: item.id.clone(), bytes: bytes.size, digest, downloaded }))
}

/// A new folder for the unpacked files. It goes away at the end.
struct Work(std::path::PathBuf);

impl Work {
    fn new(data: &Path) -> Result<Work, Stop> {
        let folder = data.join(format!("unpacked-{}", std::process::id()));
        // Fails if it exists, so what is removed later is always ours.
        fs::create_dir(&folder).named("the folder for unpacked files")?;
        Ok(Work(folder))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
