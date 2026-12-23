//! The whole way of the files: a catalogue, downloads, unpacking, and a finished build.
//! The server and all data are made up.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;

use hackbook_fetch::maintainer::{measure_file, measure_zip, Wanted};
use hackbook_fetch::{
    Cache, Cancel, Catalogue, Fetched, Fetcher, Headers, Http, NoProgress, Reply, Request, SendError, SystemClock,
    UnknownSpace,
};
use hackbook_types::*;
use serde_json::{json, Value};

use super::world::*;
use crate::*;

/// Has one file at each address.
struct Server(BTreeMap<String, Vec<u8>>);

impl Http for Server {
    fn send(&self, request: &Request<'_>) -> Result<Reply, SendError> {
        let body = self.0.get(request.url.as_str()).cloned();
        let status = if body.is_some() { 200 } else { 404 };
        Ok(Reply { status, headers: Headers::default(), body: Box::new(Cursor::new(body.unwrap_or_default())) })
    }
}

fn zip(files: &BTreeMap<RelPath, Vec<u8>>) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        // As in real releases, the wanted files are not at the top.
        zip.start_file(format!("Release/{name}"), zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Does what the maintainers' tool will do, with the downloads of `world`.
fn publish(world: &World, work: &Path) -> (Catalogue, Server) {
    let mut server = BTreeMap::new();
    let mut components: Vec<Value> = Vec::new();
    for (id, (version, files)) in &world.parts.parts {
        let (download, payload) = match id.as_str() {
            "hfs" | "amd-patches" => {
                let (output, bytes) = files.first_key_value().unwrap();
                let kind = if id.as_str() == "hfs" { "singleFile" } else { "patchPlist" };
                (bytes.clone(), json!({ "kind": kind, "output": output }))
            }
            _ => {
                // Each kext is one folder, and everything else is taken file by file.
                let mut wanted: Vec<Wanted> = Vec::new();
                for name in files.keys() {
                    let output = if name.as_str().contains(".kext/") { name.first_part() } else { name.as_str() };
                    if !output.ends_with(".dSYM") && !name.as_str().contains(".dSYM/") {
                        let (source, output) = (path(&format!("Release/{output}")), path(output));
                        let is_dir = output != *name;
                        wanted.push(Wanted { nested_zip: None, source, output, is_dir });
                    }
                }
                wanted.dedup();
                let bytes = zip(files);
                let archive = work.join(format!("{id}.zip"));
                fs::write(&archive, &bytes).unwrap();
                let rules = measure_zip(&archive, &wanted, &work.join(id.as_str())).unwrap();
                (bytes, json!({ "kind": "zipArchive", "extract": rules }))
            }
        };
        let file = work.join(format!("{id}.download"));
        fs::write(&file, &download).unwrap();
        let (size, sha256) = measure_file(&file).unwrap();
        let url = format!("https://github.com/example/{id}/releases/download/{version}/{id}");
        components.push(json!({
            "id": id,
            "displayName": id,
            "version": version,
            "origin": { "kind": "officialRelease", "repo": format!("example/{id}"), "tag": version },
            "urls": [url],
            "size": size,
            "sha256": sha256,
            "payload": payload,
            "licence": { "spdx": null, "textUrl": null, "notice": null },
        }));
        server.insert(url, download);
    }
    let catalogue = json!({
        "format": 1,
        "status": "published",
        "sequence": 7,
        "publishedUtc": "2026-12-22T00:00:00Z",
        "minAppVersion": "0.1.0",
        "opencoreVersion": world.plan.opencore_version,
        "configSchema": "test",
        "components": components,
        "recovery": [],
        "revokedSha256": [],
    });
    (Catalogue::parse(catalogue.to_string().as_bytes()).unwrap(), Server(server))
}

#[test]
fn from_the_catalogue_to_a_finished_build() {
    let world = World::new();
    let work = TestFolder::new();
    let (catalogue, http) = publish(&world, &work.0);
    let data = TestFolder::new();
    let cache = Cache::open(&data.0).unwrap();
    let clock = SystemClock::default();
    let fetcher = Fetcher { catalogue: &catalogue, cache: &cache, http: &http, clock: &clock, space: &UnknownSpace };

    let ids = world.plan.components();
    let fetched = fetcher.fetch(&ids, &NoProgress, &Cancel::new()).unwrap();
    assert_eq!(fetched, Fetched { from_cache: 0, downloaded: 5 });
    let downloads = TestFolder::new();
    let mut parts = UnpackedParts { catalogue_sequence: Some(catalogue.sequence), ..UnpackedParts::default() };
    for id in ids {
        let version = catalogue.component(&id).unwrap().version.clone();
        let unpacked = fetcher.unpack(&id, &downloads.0, &NoProgress, &Cancel::new()).unwrap();
        let part = Part { version, files: unpacked.files };
        parts.parts.insert(id, UnpackedPart { folder: unpacked.folder, part });
    }

    let build = || world.store().build(BuildInput { parts: &parts, ..world.input() }, &quiet_job());
    let result = build().unwrap().build;
    world.store().verify(&result).unwrap();
    // The same files as from the other source, which knows the content of every file.
    let expected = World::new().build().unwrap().build.info;
    assert_eq!((&result.info.tree, &result.info.components), (&expected.tree, &expected.components));
    assert_eq!(result.info.catalogue_sequence, Some(7));

    // A file that is changed after unpacking does not get into a build, even if the size
    // is the same.
    for (id, name) in [("lilu", "Lilu.kext/Contents/MacOS/Lilu"), ("opencore", "Shell.efi"), ("hfs", "HfsPlus.efi")] {
        let file = downloads.0.join(id).join(name);
        let good = fs::read(&file).unwrap();
        let mut bad = good.clone();
        bad[20] ^= 1;
        fs::write(&file, bad).unwrap();
        let error = build().unwrap_err().error;
        assert_eq!(error, BuildError::DamagedPart(ComponentId::from_static(id)));
        fs::write(&file, good).unwrap();
    }
    build().unwrap();
}
