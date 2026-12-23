//! Is there a newer Hackbook? One question to GitHub, without anything about the person or the PC.
//!
//! The page of the newest version answers with the address of that version, so nothing has to be downloaded or read.

use std::time::Duration;

use hackbook_fetch::{AppVersion, Http, Request, WebUrl};

/// Where people get Hackbook. The browser opens it.
pub const PAGE: &str = "https://github.com/aalmamunsikder/hackbook/releases/latest";
/// Nobody waits for this answer.
const PATIENCE: Duration = Duration::from_secs(15);

/// The number of the newest version, if it is newer than this one. No connection, or an answer that makes no sense, is
/// the same as no news: it is asked again on another day.
pub fn newer(http: &dyn Http) -> Option<String> {
    let mut request = Request::get(&WebUrl::https(PAGE)?);
    request.time_limit = Some(PATIENCE);
    let reply = http.send(&request).ok()?;
    let to = (300..400).contains(&reply.status).then(|| reply.headers.get("location"))??;
    is_newer(to, env!("CARGO_PKG_VERSION").parse().ok()?).map(|version| version.to_string())
}

/// `known` is what an earlier question found. It is news until that version is installed.
pub fn still_newer(known: &str) -> Option<String> {
    let known: AppVersion = known.parse().ok()?;
    (known > env!("CARGO_PKG_VERSION").parse().ok()?).then(|| known.to_string())
}

/// Reads `https://github.com/.../releases/tag/v1.2.3`.
fn is_newer(address: &str, here: AppVersion) -> Option<AppVersion> {
    let ours = PAGE.strip_suffix("latest")?;
    let found: AppVersion = address.strip_prefix(ours)?.strip_prefix("tag/v")?.parse().ok()?;
    (found > here).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hackbook_fetch::{Headers, Reply, SendError};

    #[test]
    fn only_a_higher_number_of_our_own_is_news() {
        let here = "1.2.3".parse().unwrap();
        let at = |end: &str| is_newer(&format!("https://github.com/aalmamunsikder/hackbook/releases/{end}"), here).map(|v| v.to_string());
        for (end, news) in [("tag/v1.2.4", "1.2.4"), ("tag/v1.10.0", "1.10.0"), ("tag/v2.0.0", "2.0.0")] {
            assert_eq!(at(end).as_deref(), Some(news));
        }
        for end in ["tag/v1.2.3", "tag/v1.2.2", "tag/v0.9.9", "", "tag/2.0.0", "tag/v2.0", "tag/v2.0.0-beta", "tag/v2.0.0?x", "tag/v2.0.0/../v3.0.0"] {
            assert_eq!(at(end), None, "{end}");
        }
        assert_eq!(is_newer("https://example.com/releases/tag/v9.0.0", here), None);
    }

    #[test]
    fn an_installed_version_is_no_news_any_more() {
        assert_eq!(still_newer("99.0.0").as_deref(), Some("99.0.0"));
        for old in [env!("CARGO_PKG_VERSION"), "0.0.1", "", "<b>99.0.0</b>"] {
            assert_eq!(still_newer(old), None, "{old}");
        }
    }

    struct Answers(Option<(u16, &'static str)>);

    impl Http for Answers {
        fn send(&self, request: &Request<'_>) -> Result<Reply, SendError> {
            assert_eq!((request.url.as_str(), request.headers.len(), request.body.len()), (PAGE, 0, 0));
            let (status, to) = self.0.ok_or(SendError::Offline)?;
            Ok(Reply { status, headers: Headers::new([("Location".to_owned(), to.to_owned())]), body: Box::new(std::io::empty()) })
        }
    }

    #[test]
    fn everything_but_a_clear_answer_is_no_news() {
        const NEW: &str = "https://github.com/aalmamunsikder/hackbook/releases/tag/v99.0.0";
        assert_eq!(newer(&Answers(Some((302, NEW)))).as_deref(), Some("99.0.0"));
        for answer in [None, Some((200, NEW)), Some((404, "")), Some((302, "https://hotel.example/login")), Some((302, PAGE))] {
            assert_eq!(newer(&Answers(answer)), None, "{answer:?}");
        }
    }
}
