//! Minimal, non-normalising URL handling for tracker announce URLs and proxy URLs.
//!
//! General-purpose URL libraries normalise paths and re-encode queries; trackers (private ones in
//! particular, with passkeys in the path or query) expect their announce URL back byte for byte.
//! This parser only splits a URL into scheme / host / port / request target, validates the host,
//! and percent-encodes the few bytes that can never appear on an HTTP request line.

use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

/// Supported tracker URL schemes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Scheme {
    Http,
    Https,
    Udp,
}

impl Scheme {
    pub(crate) const fn default_port(self) -> u16 {
        match self {
            Self::Http => 80,
            Self::Https => 443,
            // UDP trackers have no default port; a port is mandatory in practice.
            Self::Udp => 0,
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Udp => "udp",
        }
    }
}

/// A validated host: DNS name (lowercased) or IP literal.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Host {
    Domain(String),
    V4(Ipv4Addr),
    V6(Ipv6Addr),
}

impl Host {
    pub(crate) fn parse(text: &str) -> Result<Self, UrlError> {
        if let Some(inner) = text.strip_prefix('[') {
            let inner = inner.strip_suffix(']').ok_or(UrlError::InvalidHost)?;
            return inner
                .parse()
                .map(Self::V6)
                .map_err(|_| UrlError::InvalidHost);
        }
        if text.is_empty() || text.len() > 253 {
            return Err(UrlError::InvalidHost);
        }
        if let Ok(v4) = text.parse::<Ipv4Addr>() {
            return Ok(Self::V4(v4));
        }
        let valid_label = |label: &str| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        };
        let trimmed = text.strip_suffix('.').unwrap_or(text);
        if !trimmed.split('.').all(valid_label) {
            return Err(UrlError::InvalidHost);
        }
        Ok(Self::Domain(trimmed.to_ascii_lowercase()))
    }

    /// The host as needed for DNS resolution / socket APIs (IPv6 without brackets).
    pub(crate) fn to_connect_string(&self) -> String {
        match self {
            Self::Domain(d) => d.clone(),
            Self::V4(ip) => ip.to_string(),
            Self::V6(ip) => ip.to_string(),
        }
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(d) => f.write_str(d),
            Self::V4(ip) => write!(f, "{ip}"),
            Self::V6(ip) => write!(f, "[{ip}]"),
        }
    }
}

/// Why a URL was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum UrlError {
    #[error("missing `scheme://`")]
    MissingScheme,
    #[error("unsupported scheme `{0}`")]
    UnsupportedScheme(String),
    #[error("invalid host")]
    InvalidHost,
    #[error("invalid port")]
    InvalidPort,
    #[error("user credentials are not allowed here")]
    UnexpectedCredentials,
    #[error("a path is not allowed here")]
    UnexpectedPath,
}

/// A parsed tracker announce URL (`http`, `https` or `udp`). Its `Display` and `Debug` output is
/// redacted (no query, secret-looking path segments masked).
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct TrackerUrl {
    scheme: Scheme,
    host: Host,
    /// The host as spelled in the URL (case kept), for the `Host` header.
    host_text: String,
    port: u16,
    /// Path and query exactly as given (minus the fragment), always starting with `/`.
    target: String,
}

impl TrackerUrl {
    pub(crate) fn parse(text: &str) -> Result<Self, UrlError> {
        let text = text.trim();
        let (scheme_text, rest) = text.split_once("://").ok_or(UrlError::MissingScheme)?;
        let scheme = match scheme_text.to_ascii_lowercase().as_str() {
            "http" => Scheme::Http,
            "https" => Scheme::Https,
            "udp" => Scheme::Udp,
            other => return Err(UrlError::UnsupportedScheme(other.to_owned())),
        };
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(authority_end);
        if authority.contains('@') {
            return Err(UrlError::UnexpectedCredentials);
        }
        let (host, host_text, port) = split_host_port(authority)?;
        let port = match port {
            Some(port) => port,
            None if scheme == Scheme::Udp => return Err(UrlError::InvalidPort),
            None => scheme.default_port(),
        };
        let tail = tail.split('#').next().unwrap_or_default();
        let mut target = String::with_capacity(tail.len() + 1);
        if !tail.starts_with('/') {
            target.push('/');
        }
        sanitize_target(tail, &mut target);
        Ok(Self {
            scheme,
            host,
            host_text: host_text.to_owned(),
            port,
            target,
        })
    }

    pub(crate) const fn scheme(&self) -> Scheme {
        self.scheme
    }

    pub(crate) const fn host(&self) -> &Host {
        &self.host
    }

    pub(crate) const fn port(&self) -> u16 {
        self.port
    }

    /// Path and query (`/announce?passkey=...`), always starting with `/`.
    pub(crate) fn target(&self) -> &str {
        &self.target
    }

    pub(crate) fn is_http(&self) -> bool {
        matches!(self.scheme, Scheme::Http | Scheme::Https)
    }

    /// The request target with `query` appended: `?query`, or `&query` whenever the announce URL
    /// already has a query, even an empty one or one ending with `&` (`/a?` gives `/a?&query`),
    /// like JOAL, libtorrent and Transmission.
    pub(crate) fn target_with_query(&self, query: &str) -> String {
        let mut target = String::with_capacity(self.target.len() + query.len() + 1);
        target.push_str(&self.target);
        if !query.is_empty() {
            target.push(if self.target.contains('?') { '&' } else { '?' });
            target.push_str(query);
        }
        target
    }

    /// This URL with another request target (used for announce URLs with a query appended).
    pub(crate) fn with_target(&self, target: String) -> Self {
        Self {
            scheme: self.scheme,
            host: self.host.clone(),
            host_text: self.host_text.clone(),
            port: self.port,
            target,
        }
    }

    /// `host` or `host:port` when the port is not the scheme default, with the host spelled as in
    /// the announce URL: what real clients (JOAL, libtorrent, curl) send in the `Host` header.
    pub(crate) fn host_header(&self) -> String {
        if self.port == self.scheme.default_port() {
            self.host_text.clone()
        } else {
            format!("{}:{}", self.host_text, self.port)
        }
    }

    /// `scheme://host`, with `:port` when the port is not the scheme default: the part of the URL
    /// that never carries a secret (private trackers put passkeys in the path or the query).
    pub(crate) fn origin(&self) -> String {
        format!("{}://{}", self.scheme.as_str(), self.host_header())
    }

    /// Resolves a `Location` header value against this URL (absolute, scheme-relative,
    /// absolute-path and relative-path references).
    pub(crate) fn join(&self, location: &str) -> Result<Self, UrlError> {
        let location = location.trim();
        if has_scheme(location) {
            return Self::parse(location);
        }
        if let Some(rest) = location.strip_prefix("//") {
            return Self::parse(&format!("{}://{rest}", self.scheme.as_str()));
        }
        let base = self.origin();
        if location.starts_with('/') {
            return Self::parse(&format!("{base}{location}"));
        }
        let path = self.target.split('?').next().unwrap_or("/");
        if location.is_empty() || location.starts_with('?') {
            return Self::parse(&format!("{base}{path}{location}"));
        }
        let dir = &path[..=path.rfind('/').unwrap_or(0)];
        Self::parse(&format!("{base}{dir}{location}"))
    }
}

/// Whether a URI reference starts with a scheme (`scheme:`, RFC 3986 §3.1), i.e. is absolute. A
/// `://` further on (in a query, say) does not make a reference absolute.
fn has_scheme(reference: &str) -> bool {
    let Some((scheme, _)) = reference.split_once(':') else {
        return false;
    };
    let mut bytes = scheme.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

impl TrackerUrl {
    /// Whether following a redirect from `self` to `next` would send the request (and the
    /// passkey it may carry) in clear after it was protected by TLS.
    pub(crate) fn is_downgrade_to(&self, next: &Self) -> bool {
        self.scheme == Scheme::Https && next.scheme != Scheme::Https
    }
}

impl TrackerUrl {
    /// The complete URL, passkeys included: only for building requests and for tests. Everything
    /// that can leave the process (logs, events, errors) uses `Display`, which is redacted.
    #[cfg(test)]
    pub(crate) fn expose(&self) -> String {
        format!("{}{}", self.origin(), self.target)
    }
}

/// Redacted: scheme, host and port, then the path without its query and with every segment that
/// could be a secret replaced by `…` (`http://t.example:6969/…/announce`). Private trackers put
/// passkeys in the path or the query, and logs, events and error messages leave the process.
impl fmt::Display for TrackerUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.origin())?;
        let path = self.target.split('?').next().unwrap_or_default();
        let mut masked = false;
        for segment in path.split('/').skip(1) {
            // Plain words (`announce`, `announce.php`, `tracker`) are kept; anything with digits,
            // escapes or of some length could be a key.
            let plain = segment.len() <= 15
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphabetic() || matches!(b, b'.' | b'-' | b'_'));
            if plain {
                write!(f, "/{segment}")?;
                masked = false;
            } else if !masked {
                f.write_str("/…")?;
                masked = true;
            }
        }
        Ok(())
    }
}

impl fmt::Debug for TrackerUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TrackerUrl({self})")
    }
}

/// The host, its spelling in `authority`, and the port if any.
fn split_host_port(authority: &str) -> Result<(Host, &str, Option<u16>), UrlError> {
    let (host_text, port_text) = if authority.starts_with('[') {
        let end = authority.find(']').ok_or(UrlError::InvalidHost)?;
        let (host, rest) = authority.split_at(end + 1);
        match rest {
            "" => (host, None),
            _ => (
                host,
                Some(rest.strip_prefix(':').ok_or(UrlError::InvalidPort)?),
            ),
        }
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let host = Host::parse(host_text)?;
    let port = match port_text {
        None | Some("") => None,
        Some(digits) => {
            if !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(UrlError::InvalidPort);
            }
            match digits.parse::<u16>() {
                Ok(0) | Err(_) => return Err(UrlError::InvalidPort),
                Ok(port) => Some(port),
            }
        }
    };
    Ok((host, host_text, port))
}

/// Copies `tail` into `out`, percent-encoding bytes that cannot appear in a request target
/// (controls, space, DEL, non-ASCII). Everything else is kept verbatim.
fn sanitize_target(tail: &str, out: &mut String) {
    for &b in tail.as_bytes() {
        if b <= 0x20 || b >= 0x7f {
            out.push('%');
            out.push(char::from(b"0123456789ABCDEF"[usize::from(b >> 4)]));
            out.push(char::from(b"0123456789ABCDEF"[usize::from(b & 0x0f)]));
        } else {
            out.push(char::from(b));
        }
    }
}

/// Kind of outbound proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProxyKind {
    /// Plain HTTP proxy (absolute-form requests for `http://`, `CONNECT` for `https://`).
    Http,
    /// HTTP proxy reached over TLS.
    Https,
    /// SOCKS5 proxy (host names are resolved by the proxy).
    Socks5,
}

/// A parsed proxy URL from `config.proxy`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ProxyUrl {
    pub(crate) kind: ProxyKind,
    pub(crate) host: Host,
    pub(crate) port: u16,
    pub(crate) credentials: Option<(String, String)>,
}

impl fmt::Debug for ProxyUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyUrl")
            .field("kind", &self.kind)
            .field("host", &self.host)
            .field("port", &self.port)
            .field(
                "credentials",
                &self.credentials.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

impl ProxyUrl {
    /// Parses `http://`, `https://`, `socks5://` (or `socks5h://`) URLs with optional
    /// percent-encoded `user:pass@`. Default ports: 80, 443 and 1080.
    pub(crate) fn parse(text: &str) -> Result<Self, UrlError> {
        let text = text.trim();
        let (scheme, rest) = text.split_once("://").ok_or(UrlError::MissingScheme)?;
        let (kind, default_port) = match scheme.to_ascii_lowercase().as_str() {
            "http" => (ProxyKind::Http, 80),
            "https" => (ProxyKind::Https, 443),
            "socks5" | "socks5h" => (ProxyKind::Socks5, 1080),
            other => return Err(UrlError::UnsupportedScheme(other.to_owned())),
        };
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        if rest.contains(['/', '?', '#']) {
            return Err(UrlError::UnexpectedPath);
        }
        let (credentials, authority) = match rest.rsplit_once('@') {
            Some((userinfo, authority)) => {
                let (user, pass) = userinfo.split_once(':').unwrap_or((userinfo, ""));
                (
                    Some((percent_decode(user), percent_decode(pass))),
                    authority,
                )
            }
            None => (None, rest),
        };
        let (host, _, port) = split_host_port(authority)?;
        Ok(Self {
            kind,
            host,
            port: port.unwrap_or(default_port),
            credentials,
        })
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).and_then(|c| char::from(*c).to_digit(16)),
                bytes.get(i + 2).and_then(|c| char::from(*c).to_digit(16)),
            )
        {
            // Two hex digits always fit in a byte.
            out.push(u8::try_from(hi * 16 + lo).unwrap_or_default());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tracker_urls_without_normalising() {
        let url =
            TrackerUrl::parse("https://Tracker.Example.org/an%6Eounce.php?passkey=AbC&x=1#frag")
                .unwrap();
        assert_eq!(url.scheme(), Scheme::Https);
        assert_eq!(url.host(), &Host::Domain("tracker.example.org".into()));
        assert_eq!(url.port(), 443);
        assert_eq!(url.target(), "/an%6Eounce.php?passkey=AbC&x=1");
        // Resolution uses the normalised name; the `Host` header keeps the spelling.
        assert_eq!(url.host().to_connect_string(), "tracker.example.org");
        assert_eq!(url.host_header(), "Tracker.Example.org");
        assert_eq!(
            url.expose(),
            "https://Tracker.Example.org/an%6Eounce.php?passkey=AbC&x=1"
        );
        let moved = url.with_target("/x".into());
        assert_eq!(moved.host_header(), "Tracker.Example.org");
        let url = TrackerUrl::parse("http://T.Example:8080/a").unwrap();
        assert_eq!(url.host_header(), "T.Example:8080");
        assert_eq!(
            url.join("/b").unwrap().host_header(),
            "T.Example:8080",
            "kept across redirects"
        );

        let url = TrackerUrl::parse("http://10.0.0.1:6969?a=b").unwrap();
        assert_eq!(url.target(), "/?a=b");
        assert_eq!(url.host_header(), "10.0.0.1:6969");

        let url = TrackerUrl::parse("udp://[2001:db8::1]:1337/announce").unwrap();
        assert_eq!(url.host(), &Host::V6("2001:db8::1".parse().unwrap()));
        assert_eq!(url.host_header(), "[2001:db8::1]:1337");
        assert_eq!(url.expose(), "udp://[2001:db8::1]:1337/announce");
    }

    /// Regression: logs, events and errors showed announce URLs in full, passkeys included.
    #[test]
    fn display_is_redacted() {
        let shown = |text: &str| TrackerUrl::parse(text).unwrap().to_string();
        assert_eq!(
            shown("http://tracker.example:6969/0123456789abcdef0123456789abcdef/announce"),
            "http://tracker.example:6969/…/announce"
        );
        assert_eq!(
            shown("https://t.example/announce.php?passkey=0123456789abcdef"),
            "https://t.example/announce.php"
        );
        assert_eq!(
            shown("http://t.example/tracker/u1/pk/abcdefghijklmnopqrstuvwxyz/announce?x=1"),
            "http://t.example/tracker/…/pk/…/announce"
        );
        assert_eq!(shown("http://t.example/a%20b/x2/y3"), "http://t.example/…");
        assert_eq!(shown("udp://t.example:1337"), "udp://t.example:1337/");
        let url = TrackerUrl::parse("http://t.example/k3y/announce?passkey=secret").unwrap();
        assert!(!format!("{url:?}").contains("secret"));
        assert!(!format!("{url:?}").contains("k3y"));
    }

    #[test]
    fn origin_is_scheme_host_and_port_only() {
        let origin = |text: &str| TrackerUrl::parse(text).unwrap().origin();
        assert_eq!(
            origin("https://T.example:8443/0123456789abcdef/announce?passkey=secret"),
            "https://T.example:8443"
        );
        assert_eq!(origin("http://t.example:80/announce"), "http://t.example");
        assert_eq!(
            origin("udp://[2001:db8::1]:1337/announce"),
            "udp://[2001:db8::1]:1337"
        );
    }

    #[test]
    fn query_separator_matches_real_clients() {
        let target = |url: &str| TrackerUrl::parse(url).unwrap().target_with_query("X=1");
        assert_eq!(target("http://t/announce"), "/announce?X=1");
        assert_eq!(target("http://t/announce?pk=1"), "/announce?pk=1&X=1");
        // Like JOAL / libtorrent / Transmission: `&` whenever the URL has a `?`.
        assert_eq!(target("http://t/announce?"), "/announce?&X=1");
        assert_eq!(target("http://t/a?pk=1&"), "/a?pk=1&&X=1");
        assert_eq!(
            TrackerUrl::parse("http://t/a?pk=1")
                .unwrap()
                .target_with_query(""),
            "/a?pk=1"
        );
    }

    #[test]
    fn explicit_default_port_is_not_repeated_in_host_header() {
        let url = TrackerUrl::parse("http://t.example:80/announce").unwrap();
        assert_eq!(url.host_header(), "t.example");
    }

    #[test]
    fn rejects_bad_tracker_urls() {
        assert_eq!(
            TrackerUrl::parse("tracker/announce"),
            Err(UrlError::MissingScheme)
        );
        assert!(matches!(
            TrackerUrl::parse("wss://t/announce"),
            Err(UrlError::UnsupportedScheme(_))
        ));
        assert_eq!(
            TrackerUrl::parse("udp://t.example/announce"),
            Err(UrlError::InvalidPort)
        );
        assert_eq!(
            TrackerUrl::parse("http://t.example:0/"),
            Err(UrlError::InvalidPort)
        );
        assert_eq!(
            TrackerUrl::parse("http://t.example:99999/"),
            Err(UrlError::InvalidPort)
        );
        assert_eq!(
            TrackerUrl::parse("http:///announce"),
            Err(UrlError::InvalidHost)
        );
        assert_eq!(
            TrackerUrl::parse("http://bad host/"),
            Err(UrlError::InvalidHost)
        );
        assert_eq!(
            TrackerUrl::parse("http://u:p@t.example/"),
            Err(UrlError::UnexpectedCredentials)
        );
    }

    #[test]
    fn sanitizes_unsendable_bytes() {
        let url = TrackerUrl::parse("http://t.example/a b/é?q=\u{1}").unwrap();
        assert_eq!(url.target(), "/a%20b/%C3%A9?q=%01");
    }

    #[test]
    fn joins_redirect_locations() {
        let base = TrackerUrl::parse("http://t.example:8080/dir/announce?x=1").unwrap();
        assert_eq!(
            base.join("https://o.example/a").unwrap().expose(),
            "https://o.example/a"
        );
        assert_eq!(
            base.join("HTTP://o.example/a").unwrap().expose(),
            "http://o.example/a"
        );
        assert_eq!(
            base.join("//o.example/b").unwrap().expose(),
            "http://o.example/b"
        );
        assert_eq!(
            base.join("/c?d").unwrap().expose(),
            "http://t.example:8080/c?d"
        );
        assert_eq!(
            base.join("e").unwrap().expose(),
            "http://t.example:8080/dir/e"
        );
        assert_eq!(
            base.join("?y=2").unwrap().expose(),
            "http://t.example:8080/dir/announce?y=2"
        );
        // Regression: a relative reference with `://` in its query was taken for an absolute URL.
        assert_eq!(
            base.join("next?from=http://t.example/").unwrap().expose(),
            "http://t.example:8080/dir/next?from=http://t.example/"
        );
        assert_eq!(
            base.join("/go?to=https://o.example/x").unwrap().expose(),
            "http://t.example:8080/go?to=https://o.example/x"
        );
    }

    #[test]
    fn detects_tls_downgrades() {
        let https = TrackerUrl::parse("https://t.example/a").unwrap();
        let http = TrackerUrl::parse("http://t.example/a").unwrap();
        assert!(https.is_downgrade_to(&http));
        assert!(!https.is_downgrade_to(&https));
        assert!(!http.is_downgrade_to(&https));
        assert!(!http.is_downgrade_to(&http));
    }

    #[test]
    fn parses_proxy_urls() {
        let p = ProxyUrl::parse("socks5://user:p%40ss@127.0.0.1:9050").unwrap();
        assert_eq!(p.kind, ProxyKind::Socks5);
        assert_eq!(p.port, 9050);
        assert_eq!(p.credentials, Some(("user".into(), "p@ss".into())));
        assert!(!format!("{p:?}").contains("p@ss"));

        let p = ProxyUrl::parse("http://proxy.local/").unwrap();
        assert_eq!((p.kind, p.port, p.credentials), (ProxyKind::Http, 80, None));
        assert_eq!(ProxyUrl::parse("https://[::1]").unwrap().port, 443);
        assert_eq!(ProxyUrl::parse("socks5h://h").unwrap().port, 1080);

        assert!(ProxyUrl::parse("ftp://h").is_err());
        assert!(ProxyUrl::parse("http://h/path").is_err());
        assert!(ProxyUrl::parse("h:8080").is_err());
    }
}
