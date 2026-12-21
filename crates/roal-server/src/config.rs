use std::fmt;
use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::Arc;

/// Configuration of a [`Server`](crate::Server).
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Address to listen on; port 0 picks a free port.
    pub bind: SocketAddr,
    /// Secret every API request must present.
    pub token: SecretToken,
    /// Serve the embedded web UI.
    pub serve_ui: bool,
    /// Allow the UI inside frames of other origins.
    pub allow_iframe: bool,
    /// Largest accepted `POST /torrents` body, in bytes.
    pub max_upload_bytes: usize,
    /// Simultaneous connections per client; a reverse proxy counts as one client.
    pub max_connections_per_ip: usize,
    /// Simultaneous authenticated WebSocket sessions.
    pub max_event_streams: usize,
    /// Host names answered besides localhost and IPs (DNS-rebinding guard).
    pub allowed_hosts: Vec<AllowedHost>,
}

impl ServerConfig {
    /// A configuration with production defaults.
    pub fn new(bind: SocketAddr, token: SecretToken) -> Self {
        Self {
            bind,
            token,
            serve_ui: true,
            allow_iframe: false,
            max_upload_bytes: 10 * 1024 * 1024,
            max_connections_per_ip: 64,
            max_event_streams: 64,
            allowed_hosts: Vec::new(),
        }
    }
}

/// A host name the server answers to, optionally with a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedHost {
    /// Lowercase, no trailing dot, IPv6 without brackets.
    name: Arc<str>,
    port: Option<u16>,
}

/// Why a string is not an acceptable [`AllowedHost`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a host name like roal.example.org or roal.example.org:8443")]
pub struct InvalidAllowedHost(String);

impl AllowedHost {
    /// Parses `name` or `name:port` (IPv6 addresses in brackets).
    pub fn new(text: &str) -> Result<Self, InvalidAllowedHost> {
        let invalid = || InvalidAllowedHost(text.to_owned());
        let (name, port) = split_authority(text.trim()).ok_or_else(invalid)?;
        let valid_name = name.parse::<std::net::IpAddr>().is_ok()
            || (!name.is_empty()
                && name.len() <= 253
                && name.split('.').all(|label| {
                    !label.is_empty()
                        && label.len() <= 63
                        && label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                }));
        if !valid_name || port == Some(0) {
            return Err(invalid());
        }
        Ok(Self {
            name: Arc::from(name),
            port,
        })
    }

    pub(crate) fn matches(&self, name: &str, port: Option<u16>) -> bool {
        *self.name == *name && self.port.is_none_or(|wanted| Some(wanted) == port)
    }
}

impl FromStr for AllowedHost {
    type Err = InvalidAllowedHost;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl fmt::Display for AllowedHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name: &str = &self.name;
        if name.contains(':') {
            write!(f, "[{name}]")?;
        } else {
            f.write_str(name)?;
        }
        if let Some(port) = self.port {
            write!(f, ":{port}")?;
        }
        Ok(())
    }
}

/// The host comes lowercase, without a trailing dot.
pub(crate) fn split_authority(authority: &str) -> Option<(String, Option<u16>)> {
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, rest) = rest.split_once(']')?;
        match rest {
            "" => (host, None),
            _ => (host, Some(rest.strip_prefix(':')?)),
        }
    } else {
        match authority.rsplit_once(':') {
            // A bare IPv6 address has several colons and no port.
            Some((host, _)) if host.contains(':') => (authority, None),
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if host.is_empty() {
        return None;
    }
    let port = match port {
        None => None,
        Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
            Some(digits.parse::<u16>().ok()?)
        }
        Some(_) => return None,
    };
    let host = host.strip_suffix('.').unwrap_or(host);
    Some((host.to_ascii_lowercase(), port))
}

/// The API secret, redacted in `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretToken(Arc<str>);

/// Why a string is not an acceptable [`SecretToken`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidToken {
    /// The token is empty.
    #[error("the token must not be empty")]
    Empty,
    /// The token is too long.
    #[error("the token must be at most {} characters long", SecretToken::MAX_LEN)]
    TooLong,
    /// The token contains whitespace, control or non-ASCII characters.
    #[error("the token may only contain printable ASCII characters without spaces")]
    InvalidCharacter,
}

impl SecretToken {
    /// Longest accepted token, in bytes.
    pub const MAX_LEN: usize = 512;

    /// Validates a user-provided token: printable ASCII, no whitespace.
    pub fn new(token: &str) -> Result<Self, InvalidToken> {
        if token.is_empty() {
            return Err(InvalidToken::Empty);
        }
        if token.len() > Self::MAX_LEN {
            return Err(InvalidToken::TooLong);
        }
        if !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(InvalidToken::InvalidCharacter);
        }
        Ok(Self(Arc::from(token)))
    }

    /// A fresh random 256-bit token, as hex.
    pub fn generate() -> std::io::Result<Self> {
        let mut bytes = [0_u8; 32];
        getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
        let mut hex = String::with_capacity(64);
        for byte in bytes {
            hex.push(char::from(HEX[usize::from(byte >> 4)]));
            hex.push(char::from(HEX[usize::from(byte & 0xf)]));
        }
        Ok(Self(Arc::from(hex)))
    }

    /// The secret value.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// The token percent-encoded for a URL fragment.
    pub fn to_fragment_value(&self) -> String {
        let mut out = String::with_capacity(self.0.len());
        for byte in self.0.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                out.push(char::from(byte));
            } else {
                out.push('%');
                out.push(char::from(HEX_UPPER[usize::from(byte >> 4)]));
                out.push(char::from(HEX_UPPER[usize::from(byte & 0xf)]));
            }
        }
        out
    }

    /// Constant-time in the content; the length is not secret.
    pub(crate) fn matches(&self, candidate: &[u8]) -> bool {
        use subtle::ConstantTimeEq as _;
        bool::from(self.0.as_bytes().ct_eq(candidate))
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";
const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

impl fmt::Debug for SecretToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretToken(<redacted>)")
    }
}

impl FromStr for SecretToken {
    type Err = InvalidToken;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_validated_and_redacted() {
        assert_eq!(SecretToken::new(""), Err(InvalidToken::Empty));
        assert_eq!(
            SecretToken::new("has space"),
            Err(InvalidToken::InvalidCharacter)
        );
        assert_eq!(SecretToken::new("é"), Err(InvalidToken::InvalidCharacter));
        assert_eq!(
            SecretToken::new(&"x".repeat(513)),
            Err(InvalidToken::TooLong)
        );
        let token = SecretToken::new("s3cr3t!").unwrap();
        assert_eq!(token.expose(), "s3cr3t!");
        assert_eq!(format!("{token:?}"), "SecretToken(<redacted>)");
        assert!(token.matches(b"s3cr3t!"));
        assert!(!token.matches(b"s3cr3t?"));
        assert!(!token.matches(b"s3cr3t"));
        assert_eq!(token.to_fragment_value(), "s3cr3t%21");
    }

    #[test]
    fn generated_tokens_are_256_bit_hex() {
        let a = SecretToken::generate().unwrap();
        let b = SecretToken::generate().unwrap();
        assert_eq!(a.expose().len(), 64);
        assert!(a.expose().bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(a, b);
        assert_eq!(a.to_fragment_value(), a.expose());
    }

    #[test]
    fn allowed_hosts_are_validated_and_normalized() {
        let host = AllowedHost::new("ROAL.Example.org.").unwrap();
        assert_eq!(host.to_string(), "roal.example.org");
        assert!(host.matches("roal.example.org", None));
        assert!(host.matches("roal.example.org", Some(8443)));
        assert!(!host.matches("other.example.org", None));
        let with_port: AllowedHost = "roal.lan:8443".parse().unwrap();
        assert!(with_port.matches("roal.lan", Some(8443)));
        assert!(!with_port.matches("roal.lan", Some(8080)));
        assert!(!with_port.matches("roal.lan", None));
        assert_eq!(
            AllowedHost::new("[::1]:80").unwrap().to_string(),
            "[::1]:80"
        );
        for bad in [
            "",
            ":80",
            "a b",
            "host:x",
            "host:0",
            "host:99999",
            "http://host",
            "a/b",
        ] {
            assert!(AllowedHost::new(bad).is_err(), "{bad}");
        }
        assert_eq!(split_authority("::1"), Some(("::1".to_owned(), None)));
        assert_eq!(
            split_authority("[::1]:8080"),
            Some(("::1".to_owned(), Some(8080)))
        );
        assert_eq!(split_authority("H.:1"), Some(("h".to_owned(), Some(1))));
        assert_eq!(split_authority("h:"), None);
    }
}
