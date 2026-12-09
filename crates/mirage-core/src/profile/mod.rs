//! Client emulation profiles (`*.client` files): parsing, validation and lookup.
//!
//! A profile describes how a real BitTorrent client talks to trackers: peer id and key
//! generators, URL encoding, the announce query template, HTTP headers and `numwant`. The JSON
//! format is JOAL's, unchanged. Everything that can be checked statically is checked when the
//! profile is loaded, so producing an announce never fails at run time.

mod bundled;
mod encoder;
mod generator;
mod pattern;
mod query;

use std::cmp::Ordering;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

pub use self::encoder::Casing;
pub use self::pattern::PatternError;

pub(crate) use self::encoder::UrlEncoder;
pub(crate) use self::generator::{
    Emulator, Key, KeyAlgorithm, PEER_ID_LENGTH, PeerIdAlgorithm, Refresh,
};
pub(crate) use self::query::{Placeholder, QueryTemplate, QueryValues};

use self::generator::MAX_KEY_LENGTH;
use self::pattern::Pattern;
use crate::error::{Error, Result};

/// Largest `.client` file accepted, in bytes.
const MAX_PROFILE_FILE_SIZE: u64 = 1024 * 1024;

/// Why a profile is invalid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ProfileError {
    /// Malformed JSON or missing/mistyped fields.
    #[error("malformed profile: {0}")]
    Json(String),
    /// A regular expression cannot be used.
    #[error("{field}: {source}")]
    Pattern {
        /// Which field holds the pattern.
        field: &'static str,
        /// The pattern problem.
        #[source]
        source: PatternError,
    },
    /// A `{placeholder}` that Mirage does not know.
    #[error("unrecognized placeholder {0}")]
    UnknownPlaceholder(String),
    /// Any other validation failure.
    #[error("{0}")]
    Invalid(String),
}

/// Values substituted into `{java}`, `{os}` and `{locale}` header placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderEnvironment {
    /// `{java}`: Java version reported by Java-based clients (Vuze).
    pub java_version: String,
    /// `{os}`: operating system name, as Java's `os.name` reports it.
    pub os_name: String,
    /// `{locale}`: BCP 47 language tag (`en-US`).
    pub locale: String,
}

impl HeaderEnvironment {
    /// Detects the values for the current machine.
    pub fn detect() -> Self {
        let os_name = match std::env::consts::OS {
            "windows" => "Windows 10".to_owned(),
            "linux" => "Linux".to_owned(),
            "macos" => "Mac OS X".to_owned(),
            "freebsd" => "FreeBSD".to_owned(),
            other => other.to_owned(),
        };
        let locale = sys_locale::get_locale()
            .and_then(|l| normalize_locale(&l))
            .unwrap_or_else(|| "en-US".to_owned());
        Self {
            java_version: "1.8.0_421".to_owned(),
            os_name,
            locale,
        }
    }
}

impl Default for HeaderEnvironment {
    fn default() -> Self {
        Self::detect()
    }
}

fn normalize_locale(raw: &str) -> Option<String> {
    let tag = raw.split(['.', '@']).next()?.replace('_', "-");
    let valid = !tag.is_empty()
        && tag != "C"
        && tag != "POSIX"
        && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    valid.then_some(tag)
}

/// One HTTP request header of a profile, placeholders resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Header {
    pub(crate) name: String,
    pub(crate) value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeerIdSpec {
    pub(crate) algorithm: PeerIdAlgorithm,
    pub(crate) refresh: Refresh,
    pub(crate) url_encode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeySpec {
    pub(crate) algorithm: KeyAlgorithm,
    pub(crate) refresh: Refresh,
    pub(crate) casing: Casing,
}

/// A validated client emulation profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientProfile {
    name: String,
    pub(crate) peer_id: PeerIdSpec,
    pub(crate) key: Option<KeySpec>,
    pub(crate) encoder: UrlEncoder,
    pub(crate) query: QueryTemplate,
    pub(crate) headers: Vec<Header>,
    numwant: u32,
    numwant_on_stop: u32,
}

impl ClientProfile {
    /// Parses a profile, resolving header placeholders for the current machine.
    pub fn parse(name: &str, json: &str) -> Result<Self, ProfileError> {
        Self::parse_with_env(name, json, &HeaderEnvironment::detect())
    }

    /// Parses a profile with explicit header placeholder values.
    pub fn parse_with_env(
        name: &str,
        json: &str,
        env: &HeaderEnvironment,
    ) -> Result<Self, ProfileError> {
        let raw: RawProfile =
            serde_json::from_str(json).map_err(|e| ProfileError::Json(e.to_string()))?;
        let peer_id = raw.peer_id_generator.validate()?;
        let key = raw
            .key_generator
            .map(RawKeyGenerator::validate)
            .transpose()?;
        let encoder = UrlEncoder::new(
            &raw.url_encoder.encoding_exclusion_pattern,
            raw.url_encoder.encoded_hex_case,
        )
        .map_err(|source| ProfileError::Pattern {
            field: "urlEncoder.encodingExclusionPattern",
            source,
        })?;
        let query = QueryTemplate::parse(&raw.query)?;
        if key.is_none() && query.uses(Placeholder::Key) {
            return Err(ProfileError::Invalid(
                "query string contains {key}, but no keyGenerator was found".into(),
            ));
        }
        let numwant = u32::try_from(raw.numwant)
            .ok()
            .filter(|&n| n >= 1)
            .ok_or_else(|| ProfileError::Invalid("numwant must be at least 1".into()))?;
        let numwant_on_stop = u32::try_from(raw.numwant_on_stop)
            .map_err(|_| ProfileError::Invalid("numwantOnStop must be at least 0".into()))?;
        let headers = raw
            .request_headers
            .into_iter()
            .map(|h| h.resolve(env))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            name: name.to_owned(),
            peer_id,
            key,
            encoder,
            query,
            headers,
            numwant,
            numwant_on_stop,
        })
    }

    /// The profile file name (e.g. `qbittorrent-5.0.0.client`).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The `User-Agent` header value, or `"Unknown"` when the profile sends none.
    pub fn user_agent(&self) -> &str {
        self.headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("user-agent"))
            .map_or("Unknown", |h| h.value.as_str())
    }

    /// The request headers, in declared order, placeholders resolved.
    pub fn headers(&self) -> impl Iterator<Item = (&str, &str)> {
        self.headers
            .iter()
            .map(|h| (h.name.as_str(), h.value.as_str()))
    }

    /// The announce query template (with `&` runs collapsed).
    pub fn query_template(&self) -> &str {
        self.query.source()
    }

    /// `numwant` for `started` / regular announces.
    pub fn numwant(&self) -> u32 {
        self.numwant
    }

    /// `numwant` for `stopped` announces.
    pub fn numwant_on_stop(&self) -> u32 {
        self.numwant_on_stop
    }

    /// Whether the query reports an IPv4 (`{ip}`) or IPv6 (`{ipv6}`) address.
    pub fn uses_ip_placeholders(&self) -> (bool, bool) {
        (
            self.query.uses(Placeholder::Ip),
            self.query.uses(Placeholder::Ipv6),
        )
    }

    pub(crate) fn numwant_for(&self, event: crate::model::AnnounceEvent) -> u32 {
        if event == crate::model::AnnounceEvent::Stopped {
            self.numwant_on_stop
        } else {
            self.numwant
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Raw JSON shapes (JOAL's Jackson model)
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawProfile {
    peer_id_generator: RawPeerIdGenerator,
    query: String,
    #[serde(default)]
    key_generator: Option<RawKeyGenerator>,
    url_encoder: RawUrlEncoder,
    request_headers: Vec<RawHeader>,
    numwant: i64,
    numwant_on_stop: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawUrlEncoder {
    encoding_exclusion_pattern: String,
    encoded_hex_case: Casing,
}

#[derive(Deserialize)]
struct RawHeader {
    name: String,
    value: String,
}

#[derive(Deserialize)]
#[serde(tag = "refreshOn", rename_all = "SCREAMING_SNAKE_CASE")]
enum RawRefresh {
    Never,
    Always,
    #[serde(rename_all = "camelCase")]
    Timed {
        refresh_every: i64,
    },
    #[serde(rename_all = "camelCase")]
    TimedOrAfterStartedAnnounce {
        refresh_every: i64,
    },
    TorrentVolatile,
    TorrentPersistent,
}

impl RawRefresh {
    fn validate(&self) -> Result<Refresh, ProfileError> {
        let seconds = |every: i64| {
            u64::try_from(every)
                .ok()
                .filter(|&s| s >= 1)
                .map(Duration::from_secs)
                .ok_or_else(|| ProfileError::Invalid("refreshEvery must be greater than 0".into()))
        };
        Ok(match *self {
            Self::Never => Refresh::Never,
            Self::Always => Refresh::Always,
            Self::Timed { refresh_every } => Refresh::Timed(seconds(refresh_every)?),
            Self::TimedOrAfterStartedAnnounce { refresh_every } => {
                Refresh::TimedOrAfterStarted(seconds(refresh_every)?)
            }
            Self::TorrentVolatile => Refresh::TorrentVolatile,
            Self::TorrentPersistent => Refresh::TorrentPersistent,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPeerIdGenerator {
    algorithm: RawPeerIdAlgorithm,
    should_url_encode: bool,
    #[serde(flatten)]
    refresh: RawRefresh,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
enum RawPeerIdAlgorithm {
    Regex {
        pattern: String,
    },
    #[serde(rename_all = "camelCase")]
    RandomPoolWithChecksum {
        prefix: String,
        characters_pool: String,
        base: i64,
    },
}

/// Bytes that can appear unencoded in a query value without changing its meaning.
fn is_query_safe(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~!$'()*,;:@/?".contains(&byte)
}

fn latin1_bytes(text: &str, field: &str) -> Result<Vec<u8>, ProfileError> {
    text.chars()
        .map(|c| u8::try_from(u32::from(c)))
        .collect::<Result<_, _>>()
        .map_err(|_| {
            ProfileError::Invalid(format!("{field} contains characters outside ISO-8859-1"))
        })
}

impl RawPeerIdGenerator {
    fn validate(self) -> Result<PeerIdSpec, ProfileError> {
        let refresh = self.refresh.validate()?;
        let algorithm = match self.algorithm {
            RawPeerIdAlgorithm::Regex { pattern } => {
                let pattern =
                    Pattern::compile(&pattern).map_err(|source| ProfileError::Pattern {
                        field: "peerIdGenerator.algorithm.pattern",
                        source,
                    })?;
                if pattern.length_bounds() != (PEER_ID_LENGTH as u64, PEER_ID_LENGTH as u64) {
                    let (min, max) = pattern.length_bounds();
                    return Err(ProfileError::Invalid(format!(
                        "peer id pattern `{}` must always produce {PEER_ID_LENGTH} bytes (produces {min} to {max})",
                        pattern.source()
                    )));
                }
                let unsafe_bytes = (0_u8..=255)
                    .zip(pattern.possible_bytes())
                    .any(|(byte, possible)| possible && !is_query_safe(byte));
                if !self.should_url_encode && unsafe_bytes {
                    return Err(ProfileError::Invalid(
                        "peer id can contain bytes that are unsafe in a URL, but shouldUrlEncode is false".into(),
                    ));
                }
                PeerIdAlgorithm::Regex(pattern)
            }
            RawPeerIdAlgorithm::RandomPoolWithChecksum {
                prefix,
                characters_pool,
                base,
            } => {
                let prefix_bytes = latin1_bytes(&prefix, "peer id prefix")?;
                let pool = latin1_bytes(&characters_pool, "peer id charactersPool")?;
                if prefix.trim().is_empty() {
                    return Err(ProfileError::Invalid(
                        "peerId algorithm prefix must not be null or empty".into(),
                    ));
                }
                if characters_pool.trim().is_empty() {
                    return Err(ProfileError::Invalid(
                        "peerId algorithm charactersPool must not be null or empty".into(),
                    ));
                }
                // JOAL accepts any prefix but only a prefix of at most 19 characters generates
                // (19 gives the prefix plus the checksum character, `charactersPool[0]`).
                if prefix_bytes.len() >= PEER_ID_LENGTH {
                    return Err(ProfileError::Invalid(format!(
                        "peer id prefix is too long (at most {} bytes)",
                        PEER_ID_LENGTH - 1
                    )));
                }
                let base = u8::try_from(base)
                    .ok()
                    .filter(|&b| b >= 1 && usize::from(b) <= pool.len())
                    .ok_or_else(|| {
                        ProfileError::Invalid(
                            "peer id base must be between 1 and the pool size".into(),
                        )
                    })?;
                let unsafe_bytes = prefix_bytes
                    .iter()
                    .chain(&pool[..usize::from(base)])
                    .any(|&b| !is_query_safe(b));
                if !self.should_url_encode && unsafe_bytes {
                    return Err(ProfileError::Invalid(
                        "peer id can contain bytes that are unsafe in a URL, but shouldUrlEncode is false".into(),
                    ));
                }
                PeerIdAlgorithm::RandomPool {
                    prefix: prefix_bytes,
                    pool,
                    base,
                }
            }
        };
        Ok(PeerIdSpec {
            algorithm,
            refresh,
            url_encode: self.should_url_encode,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawKeyGenerator {
    algorithm: RawKeyAlgorithm,
    key_case: Casing,
    #[serde(flatten)]
    refresh: RawRefresh,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
enum RawKeyAlgorithm {
    Hash {
        length: i64,
    },
    HashNoLeadingZero {
        length: i64,
    },
    Regex {
        pattern: String,
    },
    #[serde(
        rename = "DIGIT_RANGE_TRANSFORMED_TO_HEX_WITHOUT_LEADING_ZEROES",
        rename_all = "camelCase"
    )]
    DigitRange {
        inclusive_lower_bound: i64,
        inclusive_upper_bound: i64,
    },
}

impl RawKeyGenerator {
    fn validate(self) -> Result<KeySpec, ProfileError> {
        let refresh = self.refresh.validate()?;
        let length = |length: i64| {
            usize::try_from(length)
                .ok()
                .filter(|l| (1..=MAX_KEY_LENGTH).contains(l))
                .ok_or_else(|| {
                    ProfileError::Invalid(format!(
                        "key length must be between 1 and {MAX_KEY_LENGTH}"
                    ))
                })
        };
        let algorithm = match self.algorithm {
            RawKeyAlgorithm::Hash { length: l } => KeyAlgorithm::Hash { length: length(l)? },
            RawKeyAlgorithm::HashNoLeadingZero { length: l } => {
                KeyAlgorithm::HashNoLeadingZero { length: length(l)? }
            }
            RawKeyAlgorithm::Regex { pattern } => {
                if pattern.trim().is_empty() {
                    return Err(ProfileError::Invalid(
                        "key algorithm pattern must not be empty".into(),
                    ));
                }
                let pattern =
                    Pattern::compile(&pattern).map_err(|source| ProfileError::Pattern {
                        field: "keyGenerator.algorithm.pattern",
                        source,
                    })?;
                if pattern.length_bounds().1 > MAX_KEY_LENGTH as u64 {
                    return Err(ProfileError::Invalid(format!(
                        "key pattern can produce more than {MAX_KEY_LENGTH} bytes"
                    )));
                }
                KeyAlgorithm::Regex(pattern)
            }
            RawKeyAlgorithm::DigitRange {
                inclusive_lower_bound: lower,
                inclusive_upper_bound: upper,
            } => {
                if upper < lower {
                    return Err(ProfileError::Invalid(
                        "inclusiveUpperBound must be greater than inclusiveLowerBound".into(),
                    ));
                }
                KeyAlgorithm::DigitRange { lower, upper }
            }
        };
        Ok(KeySpec {
            algorithm,
            refresh,
            casing: self.key_case,
        })
    }
}

impl RawHeader {
    fn resolve(self, env: &HeaderEnvironment) -> Result<Header, ProfileError> {
        let is_token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
        if self.name.is_empty() || !self.name.bytes().all(is_token) {
            return Err(ProfileError::Invalid(format!(
                "invalid header name {:?}",
                self.name
            )));
        }
        if ["host", "content-length", "transfer-encoding"]
            .iter()
            .any(|h| self.name.eq_ignore_ascii_case(h))
        {
            return Err(ProfileError::Invalid(format!(
                "header {} is managed by Mirage and cannot be declared",
                self.name
            )));
        }
        let value = self
            .value
            .replace("{java}", &env.java_version)
            .replace("{os}", &env.os_name)
            .replace("{locale}", &env.locale);
        if let Some(start) = value.find('{')
            && let Some(end) = value[start..].find('}')
        {
            return Err(ProfileError::UnknownPlaceholder(
                value[start..=start + end].to_owned(),
            ));
        }
        if value.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
            return Err(ProfileError::Invalid(format!(
                "invalid value for header {}",
                self.name
            )));
        }
        Ok(Header {
            name: self.name,
            value,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Lookup: bundled profiles + `<data-dir>/clients`
// ---------------------------------------------------------------------------------------------

/// Whether `name` is an acceptable profile file name (a bare `*.client` name, no path).
pub fn is_valid_client_name(name: &str) -> bool {
    name.len() > ".client".len()
        && name.ends_with(".client")
        && !name.contains(['/', '\\', '\0', ':'])
        && !name.starts_with('.')
        && name.trim() == name
}

/// The profiles embedded in the binary: `(file name, JSON)`, sorted by file name.
pub fn bundled_profiles() -> impl ExactSizeIterator<Item = (&'static str, &'static str)> {
    bundled::BUNDLED.iter().copied()
}

/// Sorted union of bundled profile names and `*.client` files in `clients_dir`.
///
/// Sorting groups profiles by client and orders versions numerically
/// (`qbittorrent-4.10.0` after `qbittorrent-4.9.0`), like JOAL.
pub fn available_clients(clients_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = bundled_profiles()
        .map(|(name, _)| name.to_owned())
        .collect();
    if let Ok(entries) = std::fs::read_dir(clients_dir) {
        for entry in entries.flatten() {
            let is_file = entry
                .file_type()
                .is_ok_and(|t| t.is_file() || t.is_symlink());
            if let Some(name) = entry.file_name().to_str()
                && is_file
                && is_valid_client_name(name)
                && !names.iter().any(|n| n == name)
            {
                names.push(name.to_owned());
            }
        }
    }
    sort_client_names(&mut names);
    names
}

/// Sorts profile file names the way [`available_clients`] does.
pub fn sort_client_names(names: &mut [String]) {
    names.sort_by_cached_key(|name| client_sort_key(name));
}

/// Compares two profile file names (client name, then numeric version, then raw name).
pub fn compare_client_names(a: &str, b: &str) -> Ordering {
    client_sort_key(a).cmp(&client_sort_key(b))
}

fn client_sort_key(name: &str) -> (String, Vec<u64>, String) {
    let stem = name
        .strip_suffix(".client")
        .unwrap_or(name)
        .replace('_', ".");
    let parsed = stem.rsplit_once('-').and_then(|(client, version)| {
        let mut parts = version
            .split('.')
            .map(|p| p.parse::<u64>().ok())
            .collect::<Option<Vec<_>>>()?;
        while parts.last() == Some(&0) {
            parts.pop();
        }
        Some((client.to_lowercase(), parts))
    });
    let (client, version) = parsed.unwrap_or_else(|| (stem.to_lowercase(), Vec::new()));
    (client, version, name.to_owned())
}

/// Loads a profile: `<clients_dir>/<name>` if it exists, else the bundled profile of that name.
pub fn load_profile(
    clients_dir: &Path,
    name: &str,
    env: &HeaderEnvironment,
) -> Result<ClientProfile> {
    if !is_valid_client_name(name) {
        return Err(Error::ClientNotFound {
            name: name.to_owned(),
        });
    }
    let user_path = clients_dir.join(name);
    let json = match std::fs::metadata(&user_path) {
        Ok(meta) if meta.is_file() => {
            if meta.len() > MAX_PROFILE_FILE_SIZE {
                return Err(Error::InvalidProfile {
                    name: name.to_owned(),
                    source: ProfileError::Invalid("file is too large".into()),
                });
            }
            std::fs::read_to_string(&user_path)
                .map_err(|e| Error::io(format!("cannot read {}", user_path.display()), e))?
        }
        _ => bundled_profiles()
            .find(|(bundled, _)| *bundled == name)
            .map(|(_, json)| json.to_owned())
            .ok_or_else(|| Error::ClientNotFound {
                name: name.to_owned(),
            })?,
    };
    ClientProfile::parse_with_env(name, &json, env).map_err(|source| Error::InvalidProfile {
        name: name.to_owned(),
        source,
    })
}

/// The newest bundled qBittorrent profile, used for the default configuration.
pub(crate) fn default_client_name() -> String {
    let mut names: Vec<String> = bundled_profiles()
        .map(|(n, _)| n.to_owned())
        .filter(|n| n.starts_with("qbittorrent-"))
        .collect();
    sort_client_names(&mut names);
    names
        .pop()
        .unwrap_or_else(|| "qbittorrent-5.0.0.client".to_owned())
}

#[cfg(test)]
pub(crate) fn test_env() -> HeaderEnvironment {
    HeaderEnvironment {
        java_version: "1.8.0_421".into(),
        os_name: "Linux".into(),
        locale: "en-US".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AnnounceEvent;
    use crate::types::InfoHash;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    const AZUREUS: &str = r#"{
        "peerIdGenerator": {"algorithm": {"type": "REGEX", "pattern": "-AZ5750-[a-zA-Z0-9]{12}"}, "refreshOn": "TORRENT_VOLATILE", "shouldUrlEncode": false},
        "keyGenerator": {"algorithm": {"type": "REGEX", "pattern": "[A-Za-z0-9]{8}"}, "refreshOn": "TORRENT_VOLATILE", "keyCase": "none"},
        "urlEncoder": {"encodingExclusionPattern": "[A-Za-z0-9_~\\(\\)\\!\\.\\*-]", "encodedHexCase": "upper"},
        "query": "info_hash={infohash}&peer_id={peerid}&supportcrypto=1&port={port}&azudp={port}&uploaded={uploaded}&downloaded={downloaded}&left={left}&corrupt=0&event={event}&numwant={numwant}&no_peer_id=1&compact=1&key={key}&azver=3",
        "numwant": 100,
        "numwantOnStop": 0,
        "requestHeaders": [
            {"name": "User-Agent", "value": "Azureus 5.7.5.0;{os};Java {java}"},
            {"name": "Connection", "value": "close"},
            {"name": "Accept-Encoding", "value": "gzip"},
            {"name": "Accept-Language", "value": "{locale}"}
        ]
    }"#;

    #[test]
    fn parses_and_resolves_header_placeholders() {
        let profile =
            ClientProfile::parse_with_env("azureus.client", AZUREUS, &test_env()).unwrap();
        let headers: Vec<_> = profile.headers().collect();
        assert_eq!(
            headers,
            [
                ("User-Agent", "Azureus 5.7.5.0;Linux;Java 1.8.0_421"),
                ("Connection", "close"),
                ("Accept-Encoding", "gzip"),
                ("Accept-Language", "en-US"),
            ]
        );
        assert_eq!(profile.user_agent(), "Azureus 5.7.5.0;Linux;Java 1.8.0_421");
        assert_eq!(profile.numwant(), 100);
        assert_eq!(profile.numwant_on_stop(), 0);
        assert_eq!(profile.numwant_for(AnnounceEvent::Stopped), 0);
        assert_eq!(profile.numwant_for(AnnounceEvent::Started), 100);
        assert_eq!(profile.uses_ip_placeholders(), (false, false));
    }

    fn mutate(from: &str, to: &str) -> Result<ClientProfile, ProfileError> {
        assert!(AZUREUS.contains(from), "{from}");
        ClientProfile::parse_with_env("x.client", &AZUREUS.replace(from, to), &test_env())
    }

    #[test]
    fn rejects_invalid_profiles() {
        assert!(
            matches!(mutate(r#""numwant": 100"#, r#""numwant": 0"#), Err(ProfileError::Invalid(m)) if m.contains("numwant"))
        );
        assert!(matches!(
            mutate(r#""numwantOnStop": 0"#, r#""numwantOnStop": -1"#),
            Err(ProfileError::Invalid(_))
        ));
        assert!(
            matches!(mutate("{locale}", "{nope}"), Err(ProfileError::UnknownPlaceholder(p)) if p == "{nope}")
        );
        assert!(matches!(
            mutate("&azver=3", "&x={wat}"),
            Err(ProfileError::UnknownPlaceholder(_))
        ));
        assert!(
            matches!(mutate("[a-zA-Z0-9]{12}", "[a-zA-Z0-9]{11}"), Err(ProfileError::Invalid(m)) if m.contains("20 bytes"))
        );
        assert!(
            matches!(mutate("-AZ5750-[a-zA-Z0-9]{12}", r"-AZ5750-[\\u0001-\\u00ff]{12}"), Err(ProfileError::Invalid(m)) if m.contains("shouldUrlEncode"))
        );
        assert!(
            matches!(mutate(r#""refreshOn": "TORRENT_VOLATILE", "keyCase""#, r#""refreshOn": "TIMED", "refreshEvery": 0, "keyCase""#), Err(ProfileError::Invalid(m)) if m.contains("refreshEvery"))
        );
        assert!(matches!(
            mutate(
                r#""type": "REGEX", "pattern": "[A-Za-z0-9]{8}""#,
                r#""type": "DIGIT_RANGE_TRANSFORMED_TO_HEX_WITHOUT_LEADING_ZEROES", "inclusiveLowerBound": 100, "inclusiveUpperBound": 1"#
            ),
            Err(ProfileError::Invalid(_))
        ));
        assert!(matches!(
            mutate(r#""name": "Connection""#, r#""name": "Host""#),
            Err(ProfileError::Invalid(_))
        ));
        assert!(matches!(
            mutate(r#""name": "Connection""#, r#""name": "Bad Header""#),
            Err(ProfileError::Invalid(_))
        ));
        assert!(matches!(
            mutate(
                "\"REGEX\", \"pattern\": \"-AZ",
                "\"WHAT\", \"pattern\": \"-AZ"
            ),
            Err(ProfileError::Json(_))
        ));
        assert!(matches!(
            mutate(
                "\"TORRENT_VOLATILE\", \"shouldUrlEncode\"",
                "\"SOMETIMES\", \"shouldUrlEncode\""
            ),
            Err(ProfileError::Json(_))
        ));
    }

    #[test]
    fn accepts_what_joal_accepts_when_the_result_is_usable() {
        let mut rng = StdRng::seed_from_u64(3);
        let now = tokio::time::Instant::now();
        let identity = |profile: ClientProfile, rng: &mut StdRng| {
            Emulator::new(std::sync::Arc::new(profile)).identity(
                InfoHash::new([1; 20]),
                AnnounceEvent::Started,
                now,
                rng,
            )
        };

        // A 19-character RANDOM_POOL_WITH_CHECKSUM prefix: JOAL appends the checksum character
        // alone, which is charactersPool[0] (no random character, so the sum is 0).
        let random_pool = |prefix: &str| {
            mutate(
                r#"{"type": "REGEX", "pattern": "-AZ5750-[a-zA-Z0-9]{12}"}"#,
                &format!(
                    r#"{{"type": "RANDOM_POOL_WITH_CHECKSUM", "prefix": "{prefix}", "charactersPool": "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ", "base": 62}}"#
                ),
            )
        };
        let (peer_id, _) = identity(random_pool("-TR3000-ABCDEFGHIJK").unwrap(), &mut rng);
        assert_eq!(peer_id.as_bytes(), b"-TR3000-ABCDEFGHIJK0");
        // 20 characters leave no room for the checksum (JOAL fails at generation time).
        assert!(
            matches!(random_pool("-TR3000-ABCDEFGHIJKL"), Err(ProfileError::Invalid(m)) if m.contains("too long"))
        );

        // Keys longer than 32 bytes.
        let key = |algorithm: &str| {
            mutate(
                r#"{"type": "REGEX", "pattern": "[A-Za-z0-9]{8}"}"#,
                algorithm,
            )
        };
        let (_, hash_key) = identity(key(r#"{"type": "HASH", "length": 40}"#).unwrap(), &mut rng);
        let hash_key = hash_key.unwrap();
        assert_eq!(hash_key.as_bytes().len(), 40);
        assert!(hash_key.as_bytes().iter().all(u8::is_ascii_hexdigit));
        let (_, regex_key) = identity(
            key(r#"{"type": "REGEX", "pattern": "[a-f0-9]{64}"}"#).unwrap(),
            &mut rng,
        );
        assert_eq!(regex_key.unwrap().as_bytes().len(), 64);
        // Still rejected: an empty key, and keys no tracker would take in a request line.
        assert!(key(r#"{"type": "HASH", "length": 0}"#).is_err());
        assert!(key(r#"{"type": "HASH", "length": 256}"#).is_err());
        assert!(key(r#"{"type": "REGEX", "pattern": "[a-f]{300}"}"#).is_err());
    }

    #[test]
    fn key_placeholder_requires_a_key_generator() {
        let without_key = AZUREUS.replace(
            r#""keyGenerator": {"algorithm": {"type": "REGEX", "pattern": "[A-Za-z0-9]{8}"}, "refreshOn": "TORRENT_VOLATILE", "keyCase": "none"},"#,
            "",
        );
        let err = ClientProfile::parse_with_env("x.client", &without_key, &test_env()).unwrap_err();
        assert!(err.to_string().contains("no keyGenerator"));
        let without_both = without_key.replace("&key={key}", "");
        assert!(
            ClientProfile::parse_with_env("x.client", &without_both, &test_env())
                .unwrap()
                .key
                .is_none()
        );
    }

    #[test]
    fn every_bundled_profile_loads_and_generates_valid_identities() {
        let mut rng = StdRng::seed_from_u64(1);
        let now = tokio::time::Instant::now();
        assert!(
            bundled_profiles().len() >= 96,
            "found {} bundled profiles",
            bundled_profiles().len()
        );
        for (name, json) in bundled_profiles() {
            let profile = ClientProfile::parse_with_env(name, json, &test_env())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            // JOAL's BitTorrentClientTest#shouldBeDeserializable invariants.
            let query = profile.query_template();
            for needle in [
                "info_hash={infohash}",
                "peer_id={peerid}",
                "uploaded={uploaded}",
                "downloaded={downloaded}",
                "left={left}",
                "key={key}",
                "event={event}",
            ] {
                assert!(query.contains(needle), "{name}: {needle}");
            }
            if !name.contains("rtorrent") {
                assert!(query.contains("numwant={numwant}"), "{name}");
            }
            assert_ne!(profile.user_agent(), "Unknown", "{name}");
            let mut emulator = Emulator::new(std::sync::Arc::new(profile));
            for event in [
                AnnounceEvent::Started,
                AnnounceEvent::None,
                AnnounceEvent::Stopped,
            ] {
                let (peer_id, key) =
                    emulator.identity(InfoHash::new([7; 20]), event, now, &mut rng);
                assert_eq!(peer_id.as_bytes().len(), PEER_ID_LENGTH);
                assert!(key.is_some(), "{name}");
            }
        }
    }

    #[test]
    fn client_name_validation() {
        assert!(is_valid_client_name("qbittorrent-5.0.0.client"));
        for bad in [
            "",
            ".client",
            "../x.client",
            "a/b.client",
            "a\\b.client",
            "x.json",
            " x.client",
            ".hidden.client",
            "c:x.client",
        ] {
            assert!(!is_valid_client_name(bad), "{bad}");
        }
    }

    // Port of BitTorrentClientProviderTest#comparatorShouldSortSemantically.
    #[test]
    fn sorts_client_names_semantically() {
        let mut names: Vec<String> = [
            "bittorrent-1.0.10.client",
            "bittorrent-1.10.0.client",
            "bittorrent-1.1.50.client",
            "bittorrent-1.0.0.client",
            "zz-atorrent-1.10.0.client",
            "zz-atorrent-1.0.0.client",
            "aa-ztorrent-1.10.0.client",
            "aa-ztorrent-1.0.0.client",
            "deluge-0.1.0.client",
            "deluge-1.5.0.client",
            "deluge-1.5.0.client",
            "utorrent-3.5.0_44294.client",
            "utorrent-3.5.0_43916.client",
            "utorrent-3.5.0_44090.client",
            "weird.client",
            "qbittorrent-4.3.0.1.client",
            "qbittorrent-4.3.0.client",
        ]
        .map(String::from)
        .to_vec();
        sort_client_names(&mut names);
        assert_eq!(
            names,
            [
                "aa-ztorrent-1.0.0.client",
                "aa-ztorrent-1.10.0.client",
                "bittorrent-1.0.0.client",
                "bittorrent-1.0.10.client",
                "bittorrent-1.1.50.client",
                "bittorrent-1.10.0.client",
                "deluge-0.1.0.client",
                "deluge-1.5.0.client",
                "deluge-1.5.0.client",
                "qbittorrent-4.3.0.client",
                "qbittorrent-4.3.0.1.client",
                "utorrent-3.5.0_43916.client",
                "utorrent-3.5.0_44090.client",
                "utorrent-3.5.0_44294.client",
                "weird.client",
                "zz-atorrent-1.0.0.client",
                "zz-atorrent-1.10.0.client",
            ]
        );
        assert_eq!(
            compare_client_names("deluge-2.1.1.client", "deluge-2.0.3.client"),
            Ordering::Greater
        );
    }

    #[test]
    fn user_profiles_override_bundled_ones() {
        let dir = tempfile::tempdir().unwrap();
        let bundled_name = bundled_profiles().next().unwrap().0;
        std::fs::write(dir.path().join(bundled_name), AZUREUS).unwrap();
        std::fs::write(dir.path().join("custom-1.0.client"), AZUREUS).unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();

        let names = available_clients(dir.path());
        assert_eq!(names.len(), bundled_profiles().len() + 1);
        assert!(names.contains(&"custom-1.0.client".to_owned()));

        let overridden = load_profile(dir.path(), bundled_name, &test_env()).unwrap();
        assert!(overridden.user_agent().starts_with("Azureus"));
        assert!(load_profile(dir.path(), "custom-1.0.client", &test_env()).is_ok());
        assert!(matches!(
            load_profile(dir.path(), "missing.client", &test_env()),
            Err(Error::ClientNotFound { .. })
        ));
        assert!(matches!(
            load_profile(dir.path(), "../x.client", &test_env()),
            Err(Error::ClientNotFound { .. })
        ));

        std::fs::write(dir.path().join("broken.client"), "{").unwrap();
        assert!(matches!(
            load_profile(dir.path(), "broken.client", &test_env()),
            Err(Error::InvalidProfile { .. })
        ));
    }

    #[test]
    fn default_client_is_the_newest_qbittorrent() {
        let name = default_client_name();
        assert!(name.starts_with("qbittorrent-"));
        let mut all: Vec<String> = bundled_profiles()
            .map(|(n, _)| n.to_owned())
            .filter(|n| n.starts_with("qbittorrent-"))
            .collect();
        sort_client_names(&mut all);
        assert_eq!(all.last(), Some(&name));
    }

    #[test]
    fn locale_normalization() {
        assert_eq!(normalize_locale("fr_FR.UTF-8").as_deref(), Some("fr-FR"));
        assert_eq!(normalize_locale("en-US").as_deref(), Some("en-US"));
        assert_eq!(normalize_locale("C"), None);
        assert_eq!(normalize_locale("de_DE@euro").as_deref(), Some("de-DE"));
    }
}
