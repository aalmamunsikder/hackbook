//! How to ask Apple for an image (07, rules R2 to R4). The protocol is the one of
//! `macrecovery.py` in OpenCorePkg (BSD 3-Clause, see `LICENSE-OpenCorePkg.txt`),
//! described in the spec and written here from that description.

use std::fmt::Write;

use super::RandomSource;
use crate::tree::read_bytes;
use crate::{Cancel, FetchError, Http, HttpsUrl, Method, OsType, RecoveryRow, Reply, Request, WebUrl};

const HOST: &str = "https://osrecovery.apple.com/";
const PATH: &str = "InstallationPayload/RecoveryImage";
const USER_AGENT: &str = "InternetRecovery/1.0";
const MAX_ANSWER: u64 = 64 * 1024;

/// Worth another try. Every other problem with an answer is final.
pub(super) const TROUBLE: FetchError = FetchError::Apple("the server has a problem");

/// Where the image is. It has no `Debug`, because the tokens give access to it.
pub(super) struct Location {
    pub product: String,
    pub image: WebUrl,
    pub image_token: String,
    pub list: WebUrl,
    pub list_token: String,
}

/// Asks for a session and then for an image, both over `https`. The original uses `http`.
/// Apple's server took both requests this way on 22 December 2026.
pub(super) fn ask(
    http: &dyn Http,
    random: &dyn RandomSource,
    row: &RecoveryRow,
    cancel: &Cancel,
) -> Result<Location, FetchError> {
    let address = |path: &str| -> Result<HttpsUrl, FetchError> {
        format!("{HOST}{path}").parse().map_err(|_| FetchError::RefusedAddress)
    };
    let mut request = Request::get(address("")?.web());
    request.headers.push(("User-Agent", USER_AGENT.into()));
    let reply = check_status(http.send(&request)?)?;
    let session = reply.headers.all("set-cookie").find_map(|cookie| {
        let value = cookie.split(';').next().unwrap_or_default().trim();
        (value.starts_with("session=") && is_plain(value)).then(|| value.to_owned())
    });

    cancel.check()?;
    let body = question(random, row)?;
    let mut request = Request::get(address(PATH)?.web());
    request.method = Method::Post;
    request.body = body.as_bytes();
    request.headers.push(("User-Agent", USER_AGENT.into()));
    request.headers.push(("Content-Type", "text/plain".into()));
    request.headers.push(("Cookie", session.ok_or(FetchError::Apple("no session"))?));
    let mut reply = check_status(http.send(&request)?)?;
    let text = read_answer_bytes(&mut reply, MAX_ANSWER, cancel)?.ok_or(FetchError::Apple("the length of the answer"))?;
    read_answer(&text)
}

/// The whole body of an answer. `None` if it has more than `most` bytes.
pub(super) fn read_answer_bytes(reply: &mut Reply, most: u64, cancel: &Cancel) -> Result<Option<Vec<u8>>, FetchError> {
    let bytes = read_bytes(&mut reply.body, most.saturating_add(1), cancel).map_err(broken_off)?;
    Ok((bytes.len() as u64 <= most).then_some(bytes))
}

/// An error while reading an answer is the connection, not the disk.
pub(super) fn broken_off(error: FetchError) -> FetchError {
    if error == FetchError::Cancelled { error } else { FetchError::Interrupted }
}

/// The cookie for an image or a chunklist.
pub(super) fn asset(url: &WebUrl, token: &str) -> Request<'static> {
    let mut request = Request::get(url);
    request.headers.push(("User-Agent", USER_AGENT.into()));
    request.headers.push(("Cookie", format!("AssetToken={token}")));
    request
}

pub(super) fn check_status(reply: Reply) -> Result<Reply, FetchError> {
    match reply.status {
        200 | 206 => Ok(reply),
        // "Network Authentication Required": the hotel or café wants a login.
        511 => Err(FetchError::Portal),
        408 | 500..=599 => Err(TROUBLE),
        429 => {
            let seconds = reply.headers.get("retry-after").and_then(|text| text.parse().ok());
            Err(FetchError::Busy { retry_after_seconds: seconds })
        }
        _ => Err(FetchError::Apple("the server refused the request")),
    }
}

/// The text of the request (rule R3). Every request has new random numbers. Nothing
/// in it comes from the user's PC.
fn question(random: &dyn RandomSource, row: &RecoveryRow) -> Result<String, FetchError> {
    let hex = |bytes: &mut [u8]| {
        if !random.fill(bytes) {
            return Err(FetchError::Apple("no random numbers"));
        }
        Ok(bytes.iter().fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02X}");
            text
        }))
    };
    let (cid, k, fg) = (hex(&mut [0; 8])?, hex(&mut [0; 32])?, hex(&mut [0; 32])?);
    let os = match row.os_type {
        OsType::Default => "default",
        OsType::Latest => "latest",
    };
    Ok(format!("cid={cid}\nsn={}\nbid={}\nk={k}\nfg={fg}\nos={os}", row.mlb, row.board_id))
}

fn is_plain(text: &str) -> bool {
    !text.is_empty() && text.len() <= 4096 && text.bytes().all(|b| (b' '..=b'~').contains(&b))
}

/// Rule R4. `AH` and `CH` must be there, but nobody knows what they mean. They look like a
/// SHA-256, but not of the image and not of the list. Nothing in the answer names a macOS.
pub(super) fn read_answer(text: &[u8]) -> Result<Location, FetchError> {
    let bad = FetchError::Apple;
    let text = std::str::from_utf8(text).map_err(|_| bad("the answer is not text"))?;
    let field = |key: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(": "));
        line.map(str::trim).filter(|value| is_plain(value)).ok_or(bad("the answer is not complete"))
    };
    field("AH")?;
    field("CH")?;
    let url = |key| WebUrl::apple(field(key)?).ok_or(bad("the address is not at Apple"));
    let product = field("AP")?;
    // It becomes the name of a folder.
    let name = |b: u8| b.is_ascii_alphanumeric() || b"-_".contains(&b);
    let folder = product.parse::<hackbook_types::RelPath>();
    if product.len() > 64 || !product.bytes().all(name) || folder.is_err() {
        return Err(bad("the name of the product"));
    }
    Ok(Location {
        product: product.to_owned(),
        image: url("AU")?,
        image_token: field("AT")?.to_owned(),
        list: url("CU")?,
        list_token: field("CT")?.to_owned(),
    })
}
