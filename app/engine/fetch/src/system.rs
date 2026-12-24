//! What the operating system knows about the network: certificates that the owner of this PC
//! trusts, and the proxy in the settings of Windows.

// The tests of Linux run its pure parts too.
#[cfg(any(windows, hackbook_check_windows))]
mod windows;

use ureq::tls::Certificate;

/// The certificates that this system trusts. Security programs and networks at work put their own
/// there. Empty if there is no list.
pub(crate) fn certificates() -> Vec<Certificate<'static>> {
    #[cfg(any(windows, hackbook_check_windows))]
    return windows::certificates().iter().map(|der| Certificate::from_der(der).to_owned()).collect();
    #[cfg(not(any(windows, hackbook_check_windows)))]
    from_files(&FILES.map(std::path::Path::new))
}

/// Where Debian, Fedora, openSUSE, Arch and Alpine have the list.
#[cfg(not(any(windows, hackbook_check_windows)))]
const FILES: [&str; 5] = [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/ca-bundle.pem",
    "/etc/ssl/cert.pem",
];

/// All certificates of the first file that has some. One that can't be read is left out.
#[cfg(not(any(windows, hackbook_check_windows)))]
fn from_files(files: &[&std::path::Path]) -> Vec<Certificate<'static>> {
    use ureq::tls::{parse_pem, PemItem};
    let read = |file: &&std::path::Path| {
        let bytes = std::fs::read(file).ok()?;
        let all: Vec<_> = parse_pem(&bytes).filter_map(|item| match item {
            Ok(PemItem::Certificate(certificate)) => Some(certificate),
            _ => None,
        }).collect();
        (!all.is_empty()).then_some(all)
    };
    files.iter().find_map(read).unwrap_or_default()
}

/// The proxy that the person has set up: in the environment, or in the settings of Windows.
pub(crate) fn proxy() -> Option<ureq::Proxy> {
    let from_environment = ureq::Proxy::try_from_env();
    #[cfg(any(windows, hackbook_check_windows))]
    return from_environment.or_else(|| {
        let (server, except) = windows::proxy()?;
        proxy_of(&server, &except)
    });
    #[cfg(not(any(windows, hackbook_check_windows)))]
    from_environment
}

/// `server`: "proxy.example:8080", or "http=a:80;https=b:8080" with one for each kind.
/// `except`: "*.example;10.*;<local>", the addresses that are reached without it.
#[cfg(any(windows, hackbook_check_windows, test))]
fn proxy_of(server: &str, except: &str) -> Option<ureq::Proxy> {
    let parts: Vec<_> = server.split(';').map(str::trim).filter(|part| !part.is_empty()).collect();
    let kind = |wanted: &str| parts.iter().find_map(|part| part.split_once('=').filter(|(kind, _)| kind.eq_ignore_ascii_case(wanted)).map(|(_, at)| at));
    let plain = parts.iter().find(|part| !part.contains('=')).copied();
    // Everything that we load comes over https.
    let at = kind("https").or(plain)?.trim();
    let address = if at.contains("://") { at.to_owned() } else { format!("http://{at}") };
    let given = ureq::Proxy::new(&address).ok()?;
    let mut built = ureq::Proxy::builder(given.protocol()).host(given.host()).port(given.port());
    for (name, set) in [(given.username(), 0), (given.password(), 1)] {
        let Some(name) = name else { continue };
        built = if set == 0 { built.username(name) } else { built.password(name) };
    }
    for one in except.split(';').map(str::trim).filter(|one| !one.is_empty() && *one != "<local>") {
        built = built.no_proxy(one);
    }
    built.build().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every system that Hackbook runs on has a list, also the ones that build it.
    #[test]
    fn this_system_trusts_somebody() {
        assert!(certificates().len() > 10);
        let _ = proxy();
    }

    #[test]
    fn the_proxy_of_windows_is_understood() {
        let read = |server, except| proxy_of(server, except).map(|proxy| (proxy.host().to_owned(), proxy.port()));
        let at = |host: &str, port| Some((host.to_owned(), port));
        assert_eq!(read("proxy.example:8080", ""), at("proxy.example", 8080));
        assert_eq!(read("http=a.example:80;https=b.example:8443;ftp=c.example:21", "<local>"), at("b.example", 8443));
        assert_eq!(read("HTTPS = b.example:8443", ""), None, "not the way that Windows writes it");
        assert_eq!(read("http://proxy.example:3128", ""), at("proxy.example", 3128));
        for nothing in ["", ";", "ftp=c.example:21", "http=a.example:80"] {
            assert_eq!(read(nothing, ""), None, "{nothing}");
        }
        let proxy = proxy_of("proxy.example:8080", "*.inside.example; github.com ;<local>").unwrap();
        let direct = |address: &str| proxy.is_no_proxy(&address.parse().unwrap());
        assert!(direct("https://github.com/x") && direct("https://a.inside.example/") && !direct("https://example.org/"));
    }

    #[cfg(not(any(windows, hackbook_check_windows)))]
    #[test]
    fn the_first_file_with_certificates_counts() {
        let folder = crate::testing::TempDir::new();
        let (none, empty) = (folder.path().join("none"), folder.path().join("empty"));
        std::fs::write(&empty, "no certificate").unwrap();
        assert!(from_files(&[&none, &empty]).is_empty());
        let some = folder.path().join("some");
        // Only the frame is looked at here. What is no real certificate, rustls leaves out later.
        std::fs::write(&some, "-----BEGIN CERTIFICATE-----\nAAEC\n-----END CERTIFICATE-----\n").unwrap();
        assert_eq!(from_files(&[&none, &empty, &some]).iter().map(|one| one.der().to_vec()).collect::<Vec<_>>(), [[0, 1, 2]]);
    }
}
