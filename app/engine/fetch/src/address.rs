//! Web addresses, checked before anything is sent to them.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

const MAX_LENGTH: usize = 4096;

/// A web address on a public host. It has no user name, no port, no fragment and no
/// `..`. The host is a real domain name, never a number and never a local name.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WebUrl {
    text: String,
    host: String,
    /// Where the path starts in `text`.
    path_at: usize,
    secure: bool,
}

impl WebUrl {
    /// An `https` address.
    pub fn https(text: &str) -> Option<WebUrl> {
        Self::read(text).filter(|url| url.secure)
    }

    /// An image address from Apple. The only place where plain `http` is allowed,
    /// because the signature of the image is checked afterwards (07, rule R5).
    #[cfg(feature = "recovery")]
    pub fn apple(text: &str) -> Option<WebUrl> {
        Self::read(text).filter(|url| url.host.ends_with(".apple.com"))
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// In lower case.
    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn is_secure(&self) -> bool {
        self.secure
    }

    /// From the first `/`, without the query.
    pub fn path(&self) -> &str {
        let rest = self.text.get(self.path_at..).unwrap_or_default();
        rest.split('?').next().unwrap_or_default()
    }

    /// Where a `Location` header leads to. `None` if it is not an address we accept,
    /// or if it goes from `https` to `http`.
    pub(crate) fn redirect(&self, location: &str) -> Option<WebUrl> {
        let scheme = if self.secure { "https:" } else { "http:" };
        let text = if location.starts_with("//") {
            format!("{scheme}{location}")
        } else if location.starts_with('/') {
            format!("{scheme}//{}{location}", self.host)
        } else {
            location.to_owned()
        };
        Self::read(&text).filter(|url| url.secure || !self.secure)
    }

    fn read(text: &str) -> Option<WebUrl> {
        let plain = |b: u8| b.is_ascii_graphic() && !b"\"<>\\^`{|}#".contains(&b);
        if text.len() > MAX_LENGTH || !text.bytes().all(plain) {
            return None;
        }
        let (secure, rest) = match text.strip_prefix("https://") {
            Some(rest) => (true, rest),
            None => (false, text.strip_prefix("http://")?),
        };
        let (host, path) = rest.split_once('/')?;
        let host = host.to_ascii_lowercase();
        let dots = |part: &str| matches!(part.to_ascii_lowercase().replace("%2e", ".").as_str(), "." | "..");
        if !is_public_host(&host) || path.split('?').next().is_some_and(|path| path.split('/').any(dots)) {
            return None;
        }
        let scheme = if secure { "https://" } else { "http://" };
        let path_at = scheme.len().checked_add(host.len())?;
        Some(WebUrl { text: format!("{scheme}{host}/{path}"), host, path_at, secure })
    }
}

/// Shows no query, because the addresses of storage servers have keys in there.
impl fmt::Debug for WebUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WebUrl({}{})", self.host, self.path())
    }
}

/// A domain name with at least two parts. Numbers such as `127.0.0.1` or `0x7f.1`
/// and names of local networks are refused.
fn is_public_host(host: &str) -> bool {
    const LOCAL: &[&str] = &[
        "arpa", "corp", "home", "internal", "intranet", "invalid", "lan", "local", "localdomain", "localhost", "mail",
        "onion", "private", "test",
    ];
    let good = |label: &str| {
        (1..=63).contains(&label.len())
            && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    let last = host.rsplit('.').next().unwrap_or_default();
    host.len() <= 253
        && host.contains('.')
        && host.split('.').all(good)
        && last.bytes().any(|b| b.is_ascii_lowercase())
        && !last.starts_with("0x")
        && !LOCAL.contains(&last)
}

/// An address in the catalogue. It is always `https`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct HttpsUrl(WebUrl);

impl HttpsUrl {
    pub fn web(&self) -> &WebUrl {
        &self.0
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn host(&self) -> &str {
        self.0.host()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a public https address")]
pub struct BadUrl;

impl FromStr for HttpsUrl {
    type Err = BadUrl;

    fn from_str(text: &str) -> Result<Self, BadUrl> {
        WebUrl::https(text).map(HttpsUrl).ok_or(BadUrl)
    }
}

impl TryFrom<String> for HttpsUrl {
    type Error = BadUrl;

    fn try_from(text: String) -> Result<Self, BadUrl> {
        text.parse()
    }
}

impl From<HttpsUrl> for String {
    fn from(url: HttpsUrl) -> String {
        url.0.text
    }
}

/// Hosts that files may come from. This list is part of the program, so that even a
/// signed catalogue can't send users to another place.
pub(crate) fn is_download_host(host: &str) -> bool {
    matches!(host, "github.com" | "raw.githubusercontent.com")
}

/// Where a server may send us on (07, rule D3). `github.com` keeps its files on
/// storage servers. Every other host has to answer by itself.
pub(crate) fn may_redirect(first: &str, next: &str) -> bool {
    let github = |host: &str| host == "github.com" || host.ends_with(".githubusercontent.com");
    next == first || (github(first) && github(next))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_https_addresses() {
        let good = "https://GitHub.com/a/b.zip?x=1";
        let url: HttpsUrl = good.parse().unwrap();
        assert_eq!(url.as_str(), "https://github.com/a/b.zip?x=1");
        assert_eq!((url.host(), url.web().path()), ("github.com", "/a/b.zip"));
        for bad in [
            "",
            "http://github.com/a",
            "HTTPS//github.com/a",
            "file:///etc/hosts",
            "https://github.com",
            "https://localhost/a",
            "https://printer/a",
            "https://nas.local/a",
            "https://a.localhost/a",
            "https://127.0.0.1/a",
            "https://127.1/a",
            "https://0x7f.0x1/a",
            "https://10.0.0.1/a",
            "https://[::1]/a",
            "https://github.com:8443/a",
            "https://user@github.com/a",
            "https://github.com@example.org/a",
            "https://github.com/a/../b",
            "https://github.com/a/%2E%2e/b",
            "https://github.com/a b",
            "https://github.com/a#b",
            "https://github.com\\@example.org/a",
            "https://github.com./a",
            "https://gith\u{fc}b.com/a",
        ] {
            assert!(bad.parse::<HttpsUrl>().is_err(), "{bad}");
        }
    }

    #[test]
    fn redirects() {
        let from = WebUrl::https("https://github.com/a/b").unwrap();
        let to = |location| from.redirect(location).map(|url| url.text);
        assert_eq!(to("/c?d").as_deref(), Some("https://github.com/c?d"));
        assert_eq!(to("//example.org/c").as_deref(), Some("https://example.org/c"));
        assert_eq!(to("https://example.org/c").as_deref(), Some("https://example.org/c"));
        for bad in ["http://github.com/a", "http://127.0.0.1/a", "c", "", "ftp://example.org/a"] {
            assert_eq!(to(bad), None, "{bad}");
        }
        assert!(may_redirect("github.com", "release-assets.githubusercontent.com"));
        assert!(may_redirect("example.org", "example.org"));
        assert!(!may_redirect("github.com", "githubusercontent.com.example.org"));
        assert!(!may_redirect("github.com", "evilgithubusercontent.com"));
        assert!(!may_redirect("example.org", "github.com"));
    }

    #[test]
    fn debug_hides_the_query() {
        let url = WebUrl::https("https://github.com/a?key=secret").unwrap();
        assert!(!format!("{url:?}").contains("secret"));
    }
}
