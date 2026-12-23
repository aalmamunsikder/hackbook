//! `hackbook-catalogue-tool <sources.json> <data folder> <catalogue.json> <time> [--offline]`

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use hackbook_catalogue_tool::{make, Digest, Job, Limits, Sources, State, Stop};
use hackbook_fetch::{Catalogue, CatalogueStatus, Http, Reply, Request, SendError, UreqHttp};

const USAGE: &str = "hackbook-catalogue-tool <sources.json> <data folder> <catalogue.json> <time> [--offline]

Downloads what sources.json names, once, into the cache in the data folder, measures it and
writes catalogue.json. Asks Apple which images of macOS it has, and downloads none. The time is the time of publication, such as 2026-12-22T10:00:00Z.
With --offline, only files and answers that are here already are used.";

/// For `--offline`.
struct NoNetwork;

impl Http for NoNetwork {
    fn send(&self, _: &Request<'_>) -> Result<Reply, SendError> {
        Err(SendError::Offline)
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (args, offline) = match args.split_last() {
        Some((last, rest)) if last == "--offline" => (rest.to_vec(), true),
        _ => (args, false),
    };
    let [sources, data, catalogue, time] = args.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(Path::new(sources), Path::new(data), Path::new(catalogue), time, offline) {
        Ok(()) => ExitCode::SUCCESS,
        Err(stop) => {
            eprintln!("Stopped. No catalogue was written.\n{stop}");
            ExitCode::FAILURE
        }
    }
}

fn run(sources: &Path, data: &Path, target: &Path, time: &str, offline: bool) -> Result<(), Stop> {
    let stop = |what: &'static str| move |error: std::io::Error| Stop(format!("{what}: {error}"));
    let sources = Sources::read(&fs::read(sources).map_err(stop("sources.json"))?)?;
    let last = match fs::read(target) {
        Ok(json) => Some(Catalogue::parse(&json).map_err(|error| Stop(format!("the last catalogue: {error}")))?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(stop("the last catalogue")(error)),
    };
    let last = last.filter(|last| last.status == CatalogueStatus::Published);
    let online = UreqHttp::new(sources.min_app_version);
    let http: &dyn Http = if offline { &NoNetwork } else { &online };
    let published = time.parse().map_err(|error| Stop(format!("{time}: {error}")))?;
    let limits = Limits::bundled()?;
    let made = make(&Job { sources: &sources, data, last: last.as_ref(), published, http, limits: &limits })?;

    println!("{:<18} {:>10}  {:<16} from", "download", "bytes", "hash of GitHub");
    for item in &made.measured {
        let digest = match item.digest {
            Digest::Same => "the same",
            Digest::NonePublished => "NONE PUBLISHED",
        };
        let from = if item.downloaded { "the internet" } else { "the cache" };
        println!("{:<18} {:>10}  {digest:<16} {from}", item.id.as_str(), item.bytes);
    }
    for row in &made.catalogue.recovery {
        let (product, size) = row.seen.as_ref().map_or(("", 0), |seen| (seen.product.as_str(), seen.size));
        println!("{:<18} {size:>10}  product {product} of Apple, not downloaded", row.macos.to_string());
    }
    for remark in &made.remarks {
        println!("Look at this: {remark}");
    }
    for item in sources.downloads.iter().filter(|item| item.state == State::NotMeasured) {
        println!("Left out, not measured yet: {} {}", item.id, item.version);
    }
    if !made.changed {
        println!("Nothing has changed. The catalogue stays as it is, with number {}.", made.catalogue.sequence);
        return Ok(());
    }
    let new = target.with_extension("json.new");
    fs::write(&new, &made.json).and_then(|()| fs::rename(&new, target)).map_err(stop("catalogue.json"))?;
    println!("Written, with number {}. A person has to review and sign it.", made.catalogue.sequence);
    Ok(())
}
