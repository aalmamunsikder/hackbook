//! Asks GitHub: what it says about the file of one release, and the files themselves.

use std::fs;
use std::io::Read;
use std::path::PathBuf;

use hackbook_fetch::{Http, HttpsUrl, Reply, Request, WebUrl, MAX_COMPONENT_BYTES};
use hackbook_types::Sha256Hash;
use serde::Deserialize;

use crate::{Naming, Stop};

/// Says nothing about the person who runs the tool.
const USER_AGENT: &str = "catalogue-tool/1.0";
const MAX_ANSWER: u64 = 8 * 1024 * 1024;

pub struct GitHub<'a> {
    pub http: &'a dyn Http,
    /// Answers are kept here, because GitHub allows only 60 questions an hour. To ask
    /// again, delete the file.
    pub answers: PathBuf,
}

/// What GitHub says about one file of a release.
#[derive(Clone, Copy, Debug)]
pub struct Asset {
    pub size: u64,
    /// GitHub has none for files that were uploaded before June 2025.
    pub sha256: Option<Sha256Hash>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    assets: Vec<ReleaseAsset>,
}

#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    size: u64,
    digest: Option<String>,
}

impl GitHub<'_> {
    pub fn asset(&self, repo: &str, tag: &str, name: &str) -> Result<Asset, Stop> {
        let file = self.answers.join(format!("{}-{tag}.json", repo.replace('/', "-")));
        let answer = match fs::read(&file) {
            Ok(answer) => answer,
            Err(_) => {
                let url: HttpsUrl =
                    format!("https://api.github.com/repos/{repo}/releases/tags/{tag}").parse().named("the address")?;
                let mut answer = Vec::new();
                self.get(&url)?.body.take(MAX_ANSWER).read_to_end(&mut answer).named("the answer of GitHub")?;
                answer
            }
        };
        let release: Release = serde_json::from_slice(&answer).named("the answer of GitHub")?;
        if release.tag_name != tag || release.draft {
            return Err(Stop("GitHub answered with another release".into()));
        }
        let mut found = release.assets.into_iter().filter(|asset| asset.name == name);
        let (Some(asset), None) = (found.next(), found.next()) else {
            return Err(Stop(format!("the release {tag} has no file {name}")));
        };
        let sha256 = match asset.digest.as_deref().map(|digest| digest.strip_prefix("sha256:")) {
            None => None,
            Some(digest) => Some(digest.and_then(|hash| hash.parse().ok()).named("GitHub gives a hash of a new kind")?),
        };
        if !file.exists() {
            fs::write(&file, &answer).named("the answers")?;
        }
        Ok(Asset { size: asset.size, sha256 })
    }

    /// Follows a few redirects, only from github.com to its own storage servers.
    pub fn get(&self, url: &HttpsUrl) -> Result<Reply, Stop> {
        let mut at = url.web().clone();
        for _ in 0..5 {
            let mut request = Request::get(&at);
            request.headers.push(("User-Agent", USER_AGENT.into()));
            let reply = self.http.send(&request).named(url.as_str())?;
            match reply.status {
                200 => return Ok(reply),
                301 | 302 | 303 | 307 | 308 => {
                    let next = reply.headers.get("location").and_then(WebUrl::https);
                    let ours = |next: &WebUrl| {
                        url.host() == "github.com"
                            && (next.host() == "github.com" || next.host().ends_with(".githubusercontent.com"))
                    };
                    at = next.filter(ours).named(format!("{}: sent to another place", url.as_str()))?;
                }
                403 | 429 if reply.headers.get("x-ratelimit-remaining") == Some("0") => {
                    let when = reply.headers.get("x-ratelimit-reset").unwrap_or("later");
                    return Err(Stop(format!("GitHub wants a pause until {when} (Unix time). Then start again")));
                }
                status => return Err(Stop(format!("{}: status {status}", url.as_str()))),
            }
        }
        Err(Stop(format!("{}: too many redirects", url.as_str())))
    }

    pub fn download(&self, url: &HttpsUrl) -> Result<impl Read, Stop> {
        Ok(self.get(url)?.body.take(MAX_COMPONENT_BYTES.saturating_add(1)))
    }
}
