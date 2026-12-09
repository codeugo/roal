//! Server configuration: listening address, secret token, path prefix and limits.

use std::fmt;
use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

/// Configuration of a [`Server`](crate::Server).
///
/// Build it with [`ServerConfig::new`] and adjust the public fields; the defaults are suitable
/// for production.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ServerConfig {
    /// Address to listen on. Port 0 picks a free port (see
    /// [`RunningServer::local_addr`](crate::RunningServer::local_addr)).
    pub bind: SocketAddr,
    /// The secret every API request (and the WebSocket auth frame) must present.
    pub token: SecretToken,
    /// Optional obfuscation prefix: everything outside it gets a bare 404.
    pub path_prefix: Option<PathPrefix>,
    /// Serve the embedded web UI. When `false`, only the API is served.
    pub serve_ui: bool,
    /// Allow the UI to be embedded in frames of other origins (JOAL's `joal.iframe.enabled`).
    /// When `false`, `X-Frame-Options: DENY` and `frame-ancestors 'none'` are sent.
    pub allow_iframe: bool,
    /// Largest accepted `POST /torrents` body, in bytes (413 `payload_too_large` beyond).
    pub max_upload_bytes: usize,
    /// Largest accepted body of any other request, in bytes.
    pub max_body_bytes: usize,
    /// Deadline for handling one API request.
    pub request_timeout: Duration,
    /// Deadline for a client to send the request headers.
    pub header_read_timeout: Duration,
    /// Maximum number of simultaneous HTTP connections (further clients wait in the backlog).
    pub max_connections: usize,
    /// Maximum number of simultaneous WebSocket sessions (503 beyond).
    pub max_event_streams: usize,
    /// How long [`RunningServer::shutdown`](crate::RunningServer::shutdown) waits for in-flight
    /// requests and WebSocket sessions to finish.
    pub shutdown_grace: Duration,
}

impl ServerConfig {
    /// A configuration with production defaults: UI served, no prefix, frames denied, 10 MiB
    /// uploads.
    pub fn new(bind: SocketAddr, token: SecretToken) -> Self {
        Self {
            bind,
            token,
            path_prefix: None,
            serve_ui: true,
            allow_iframe: false,
            max_upload_bytes: 10 * 1024 * 1024,
            max_body_bytes: 64 * 1024,
            request_timeout: Duration::from_secs(60),
            header_read_timeout: Duration::from_secs(15),
            max_connections: 256,
            max_event_streams: 64,
            shutdown_grace: Duration::from_secs(5),
        }
    }
}

/// The API secret. Its `Debug` output is redacted and it has no `Display`: use
/// [`SecretToken::expose`] where the value is really needed.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretToken(Arc<str>);

/// Why a string is not an acceptable [`SecretToken`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InvalidToken {
    /// The token is empty.
    #[error("the token must not be empty")]
    Empty,
    /// The token is longer than [`SecretToken::MAX_LEN`].
    #[error("the token must be at most {} characters long", SecretToken::MAX_LEN)]
    TooLong,
    /// The token contains whitespace, control or non-ASCII characters.
    #[error("the token may only contain printable ASCII characters without spaces")]
    InvalidCharacter,
}

impl SecretToken {
    /// Longest accepted token, in bytes.
    pub const MAX_LEN: usize = 512;

    /// Validates a user-provided token: 1 to [`Self::MAX_LEN`] printable ASCII characters,
    /// without whitespace (it must fit in an HTTP header and a URL fragment unchanged).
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

    /// A fresh random token: 256 bits from the operating system's CSPRNG, as 64 hex digits.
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

    /// The token percent-encoded for a URL fragment such as `#token=...` (unreserved
    /// characters are kept, everything else is escaped).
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

    /// Constant-time comparison with a presented candidate.
    pub(crate) fn matches(&self, candidate: &[u8]) -> bool {
        use subtle::ConstantTimeEq as _;
        // The length is not secret (and `ct_eq` returns early on a length mismatch); the content
        // is compared without data-dependent branches.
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

/// An obfuscation path prefix such as `/s3cr3t` (JOAL's `joal.ui.path.prefix`): the UI is then
/// served at `/s3cr3t/` and the API at `/s3cr3t/api/v1`, and any other path gets a bare 404.
#[derive(Clone, PartialEq, Eq)]
pub struct PathPrefix(Arc<str>);

/// Why a string is not an acceptable [`PathPrefix`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "the path prefix must be a single path segment of 1 to {} characters among A-Z, a-z, 0-9, `-` and `_`",
    PathPrefix::MAX_LEN
)]
pub struct InvalidPathPrefix;

impl PathPrefix {
    /// Longest accepted prefix (without the leading `/`).
    pub const MAX_LEN: usize = 128;

    /// Parses `name` or `/name`, where `name` is 1 to [`Self::MAX_LEN`] characters among
    /// `A-Z a-z 0-9 - _` (a trailing `/` is tolerated).
    pub fn new(prefix: &str) -> Result<Self, InvalidPathPrefix> {
        let name = prefix.strip_prefix('/').unwrap_or(prefix);
        let name = name.strip_suffix('/').unwrap_or(name);
        let valid = !name.is_empty()
            && name.len() <= Self::MAX_LEN
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if valid {
            Ok(Self(Arc::from(format!("/{name}"))))
        } else {
            Err(InvalidPathPrefix)
        }
    }

    /// The prefix with its leading slash, e.g. `/s3cr3t`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The prefix without its leading slash, e.g. `s3cr3t`.
    pub fn name(&self) -> &str {
        &self.0[1..]
    }
}

impl fmt::Debug for PathPrefix {
    // The prefix is a weak secret too: keep it out of debug output.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PathPrefix(<redacted>)")
    }
}

impl FromStr for PathPrefix {
    type Err = InvalidPathPrefix;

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
    fn prefixes_are_single_segments() {
        assert_eq!(PathPrefix::new("abc").unwrap().as_str(), "/abc");
        assert_eq!(PathPrefix::new("/a-b_C9/").unwrap().as_str(), "/a-b_C9");
        assert_eq!(PathPrefix::new("/abc").unwrap().name(), "abc");
        for bad in ["", "/", "a/b", "a b", "../x", "é", &"x".repeat(129)] {
            assert!(PathPrefix::new(bad).is_err(), "{bad}");
        }
    }
}
