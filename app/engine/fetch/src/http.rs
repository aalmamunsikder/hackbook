//! Sending requests. [`Http`] is the only door to the network, so a test can stand
//! in for it.

use std::io::{self, Read};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

use crate::{AppVersion, Cancel, FetchError, WebUrl};

/// 07, rule D3.
const MAX_REDIRECTS: usize = 5;
/// 07, rule D5: for finding the server, and again for connecting to it.
const CONNECT: Duration = Duration::from_secs(15);
/// 07, rule D5: how long a server may say nothing at all.
const SILENCE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

/// One request to one address. It has no `Debug`, because headers can hold cookies.
#[derive(Clone)]
pub struct Request<'a> {
    pub method: Method,
    pub url: WebUrl,
    pub headers: Vec<(&'static str, String)>,
    /// Only for `Post`.
    pub body: &'a [u8],
    /// For everything, the body of the answer included. `None` has no limit, because
    /// some connections are slow. 30 seconds of silence always end a request.
    pub time_limit: Option<Duration>,
}

impl Request<'_> {
    pub fn get(url: &WebUrl) -> Self {
        Request { method: Method::Get, url: url.clone(), headers: Vec::new(), body: &[], time_limit: None }
    }
}

/// The start of an answer. A body that ends too early gives an error or a short read.
pub struct Reply {
    pub status: u16,
    pub headers: Headers,
    pub body: Box<dyn Read + Send>,
}

#[derive(Clone, Default)]
pub struct Headers(Vec<(String, String)>);

impl Headers {
    pub fn new(headers: impl IntoIterator<Item = (String, String)>) -> Self {
        Headers(headers.into_iter().collect())
    }

    /// The first value. Upper and lower case are the same in names.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.all(name).next()
    }

    pub fn all<'a, 'n>(&'a self, name: &'n str) -> impl Iterator<Item = &'a str> + use<'a, 'n> {
        self.0.iter().filter(move |(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim())
    }

    /// `ETag`, if it stands for exactly the same bytes. Weak ones do not.
    pub(crate) fn strong_etag(&self) -> Option<&str> {
        let ok = |tag: &&str| tag.len() >= 2 && tag.starts_with('"') && tag.ends_with('"') && tag.len() <= 256;
        self.get("etag").filter(ok)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SendError {
    /// The server was not found or not reached.
    #[error("no connection")]
    Offline,
    /// A connection was there, and then it broke or fell silent.
    #[error("the connection was interrupted")]
    Interrupted,
    #[error("no secure connection")]
    Tls,
    #[error("the address is not allowed")]
    RefusedAddress,
}

/// Sends one request and never follows a redirect: the caller checks each step.
pub trait Http: Sync {
    fn send(&self, request: &Request<'_>) -> Result<Reply, SendError>;
}

/// Follows up to five redirects, each to an address that `allowed` accepts and never
/// from `https` to `http`. Only for `Get`. Stops between two requests if cancelled.
pub(crate) fn send_and_follow(
    http: &dyn Http,
    mut request: Request<'_>,
    allowed: impl Fn(&WebUrl) -> bool,
    cancel: &Cancel,
) -> Result<Reply, FetchError> {
    for _ in 0..=MAX_REDIRECTS {
        cancel.check()?;
        let reply = http.send(&request)?;
        if !matches!(reply.status, 301 | 302 | 303 | 307 | 308) {
            return Ok(reply);
        }
        let next = reply.headers.get("location").and_then(|location| request.url.redirect(location));
        match next {
            Some(next) if request.method == Method::Get && allowed(&next) => request.url = next,
            _ => return Err(FetchError::RefusedAddress),
        }
    }
    Err(FetchError::RefusedAddress)
}

/// The real thing. It sends the name and version of the app, and nothing else that
/// the caller did not put into the request (07, rule D4).
///
/// Certificates are checked against Mozilla's list, which is built in. If that says no, the list
/// of the operating system counts too, because security programs and networks at work put
/// their own certificates there. Browsers do the same. What we load has a known hash anyway.
#[derive(Clone, Debug)]
pub struct UreqHttp {
    agent: ureq::Agent,
    /// Made when it is needed first. `None` if the system has no list.
    by_system: Arc<OnceLock<Option<ureq::Agent>>>,
    make: fn(AppVersion) -> Option<ureq::Agent>,
    app_version: AppVersion,
}

impl UreqHttp {
    pub fn new(app_version: AppVersion) -> Self {
        Self::with_proxy(app_version, crate::system::proxy())
    }

    fn with_proxy(app_version: AppVersion, proxy: Option<ureq::Proxy>) -> Self {
        let agent = Self::agent(app_version, proxy, ureq::tls::RootCerts::WebPki);
        UreqHttp { agent, by_system: Arc::default(), make: Self::with_system_list, app_version }
    }

    fn with_system_list(app_version: AppVersion) -> Option<ureq::Agent> {
        let list = crate::system::certificates();
        (!list.is_empty()).then(|| Self::agent(app_version, crate::system::proxy(), ureq::tls::RootCerts::new_with_certs(&list)))
    }

    fn agent(app_version: AppVersion, proxy: Option<ureq::Proxy>, roots: ureq::tls::RootCerts) -> ureq::Agent {
        let host = proxy.as_ref().map(|proxy| proxy.host().to_owned());
        let resolver = PublicOnly { inner: DefaultResolver::default(), proxy: host };
        let tls = ureq::tls::TlsConfig::builder().root_certs(roots).build();
        let config = Self::config(app_version, SILENCE).proxy(proxy).tls_config(tls).build();
        ureq::Agent::with_parts(config, DefaultConnector::default(), resolver)
    }

    fn config(
        app_version: AppVersion,
        silence: Duration,
    ) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
        let connect = Some(CONNECT);
        let silence = Some(silence);
        ureq::Agent::config_builder()
            .user_agent(format!("Hackbook/{app_version}"))
            // The size and the hash are for the bytes as the server stores them.
            .accept_encoding("identity")
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_resolve(connect)
            .timeout_connect(connect)
            .timeout_recv_response(silence)
            .timeout_per_read(silence)
            .timeout_per_write(silence)
    }

    /// For the server in the tests. It may use local addresses and no proxy.
    #[cfg(test)]
    pub fn for_tests(silence: Duration) -> Self {
        let app_version = AppVersion { major: 0, minor: 0, patch: 1 };
        let agent = Self::config(app_version, silence).proxy(None).build().new_agent();
        UreqHttp { agent, by_system: Arc::default(), make: |_| None, app_version }
    }

    /// `address` is the text of `request.url`, except in tests.
    pub(crate) fn send_to(&self, address: &str, request: &Request<'_>) -> Result<Reply, SendError> {
        if let Some(Some(agent)) = self.by_system.get() {
            // It has worked before, but Mozilla's list can know a server that the system does not.
            return Self::send_by(agent, address, request).or_else(|error| match error {
                SendError::Tls => Self::send_by(&self.agent, address, request),
                error => Err(error),
            });
        }
        match Self::send_by(&self.agent, address, request) {
            // Nothing was sent yet: the certificate comes first.
            Err(SendError::Tls) => match self.by_system.get_or_init(|| (self.make)(self.app_version)) {
                Some(agent) => Self::send_by(agent, address, request),
                None => Err(SendError::Tls),
            },
            result => result,
        }
    }

    fn send_by(agent: &ureq::Agent, address: &str, request: &Request<'_>) -> Result<Reply, SendError> {
        let refused = |_| SendError::RefusedAddress;
        let method = match request.method {
            Method::Get => ureq::http::Method::GET,
            Method::Post => ureq::http::Method::POST,
        };
        let limit = request.time_limit;
        let mut head = ureq::http::Request::builder().method(method).uri(address);
        for (name, value) in &request.headers {
            head = head.header(*name, value);
        }
        let reply = match request.method {
            Method::Get => {
                let request = agent.configure_request(head.body(()).map_err(refused)?);
                agent.run(request.timeout_global(limit).build())
            }
            Method::Post => {
                let request = agent.configure_request(head.body(request.body).map_err(refused)?);
                agent.run(request.timeout_global(limit).build())
            }
        };
        let (head, body) = reply.map_err(kind_of)?.into_parts();
        let text = |value: &ureq::http::HeaderValue| value.to_str().map(str::to_owned).ok();
        let headers = head.headers.iter().filter_map(|(name, value)| Some((name.to_string(), text(value)?)));
        Ok(Reply { status: head.status.as_u16(), headers: Headers::new(headers), body: Box::new(body.into_reader()) })
    }
}

impl Http for UreqHttp {
    fn send(&self, request: &Request<'_>) -> Result<Reply, SendError> {
        self.send_to(request.url.as_str(), request)
    }
}

fn kind_of(error: ureq::Error) -> SendError {
    use io::ErrorKind;
    match error {
        ureq::Error::Rustls(_) | ureq::Error::Tls(_) | ureq::Error::Pem(_) => SendError::Tls,
        ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::ConnectProxyFailed(_)
        | ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => SendError::Offline,
        ureq::Error::BadUri(_) | ureq::Error::Http(_) | ureq::Error::RequireHttpsOnly(_) => SendError::RefusedAddress,
        ureq::Error::Io(error) => match error.kind() {
            // rustls reports a certificate that it does not accept in this way.
            ErrorKind::InvalidData => SendError::Tls,
            ErrorKind::PermissionDenied if error.to_string() == LOCAL => SendError::RefusedAddress,
            ErrorKind::ConnectionRefused
            | ErrorKind::NetworkUnreachable
            | ErrorKind::HostUnreachable
            | ErrorKind::NetworkDown
            | ErrorKind::AddrNotAvailable => SendError::Offline,
            _ => SendError::Interrupted,
        },
        _ => SendError::Interrupted,
    }
}

const LOCAL: &str = "the name leads to a local address";

/// Refuses names that lead into the user's own network. A proxy that the user has
/// set up may be there.
#[derive(Debug)]
struct PublicOnly {
    inner: DefaultResolver,
    proxy: Option<String>,
}

impl Resolver for PublicOnly {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = self.inner.resolve(uri, config, timeout)?;
        let is_proxy = self.proxy.is_some() && uri.host() == self.proxy.as_deref();
        if !is_proxy && found.iter().any(|address| is_local(address.ip())) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, LOCAL).into());
        }
        Ok(found)
    }
}

/// Addresses of this PC, of private networks, and ones that lead nowhere.
fn is_local(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_multicast()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => is_local(IpAddr::V4(ip)),
            None => {
                ip.is_loopback()
                    || ip.is_unspecified()
                    || ip.is_multicast()
                    || ip.is_unique_local()
                    || ip.is_unicast_link_local()
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_addresses() {
        let v4 = ["127.0.0.1", "10.1.2.3", "192.168.0.1", "172.16.0.1", "169.254.1.1", "100.64.0.1", "0.0.0.0"];
        for ip in v4.into_iter().chain(["::1", "fe80::1", "fd00::1", "::ffff:10.0.0.1"]) {
            assert!(is_local(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "100.128.0.1", "2001:4860:4860::8888"] {
            assert!(!is_local(ip.parse().unwrap()), "{ip}");
        }
    }

    // `localhost` stands for any public name that leads into the local network.
    #[test]
    fn a_name_that_leads_to_a_local_address_is_refused() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://localhost:{}/", server.local_addr().unwrap().port());
        let http = UreqHttp::with_proxy("0.0.1".parse().unwrap(), None);
        let request = Request::get(&WebUrl::https("https://example.org/").unwrap());
        assert_eq!(http.send_to(&address, &request).err(), Some(SendError::RefusedAddress));
    }

    /// It gets the name and not an address, so it works where names are blocked. The feature of ureq has to be on:
    /// without it, a request ends with a panic.
    #[test]
    fn a_socks_proxy_is_used_and_gets_the_name() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let proxy = std::thread::spawn(move || {
            use std::io::Write;
            let (mut stream, _) = server.accept().unwrap();
            let mut hello = [0; 3];
            stream.read_exact(&mut hello).unwrap();
            stream.write_all(&[5, 0]).unwrap();
            let mut wanted = [0; 5 + 11 + 2];
            stream.read_exact(&mut wanted).unwrap();
            (hello, wanted)
        });
        let send = || {
            let proxy = crate::system::proxy_of(&format!("socks5://127.0.0.1:{port}"), "");
            let http = UreqHttp::with_proxy("0.0.1".parse().unwrap(), proxy);
            http.send(&Request::get(&WebUrl::https("https://example.org/").unwrap())).err()
        };
        assert_eq!(send(), Some(SendError::Interrupted));
        let (hello, wanted) = proxy.join().unwrap();
        assert_eq!(hello, [5, 1, 0]);
        assert_eq!(wanted[..], [&[5, 1, 0, 3, 11][..], b"example.org", &443_u16.to_be_bytes()].concat());
        // Nobody listens there any more.
        assert_eq!(send(), Some(SendError::Offline));
    }

    // Rule D5. That these limits work is tested with a silent server and a shorter time.
    #[test]
    fn the_time_limits_of_the_app() {
        let http = UreqHttp::new("0.0.1".parse().unwrap());
        let (limits, per_read) = (http.agent.config().timeouts(), http.agent.config().timeout_per_read());
        assert_eq!((limits.connect, limits.resolve), (Some(Duration::from_secs(15)), Some(Duration::from_secs(15))));
        assert_eq!((limits.recv_response, per_read), (Some(Duration::from_secs(30)), Some(Duration::from_secs(30))));
        assert_eq!((limits.global, limits.recv_body), (None, None));
    }

    #[test]
    fn strong_etags_only() {
        let tag = |value: &str| Headers::new([("ETag".into(), value.into())]).strong_etag().map(str::to_owned);
        assert_eq!(tag("\"a\"").as_deref(), Some("\"a\""));
        assert_eq!(tag("W/\"a\""), None);
        assert_eq!(tag("a"), None);
        assert_eq!(tag("\""), None);
    }
}
