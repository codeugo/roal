//! Peer id and key generation with JOAL's refresh policies.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rand::{Rng, RngExt};
use tokio::time::Instant;

use super::ClientProfile;
use super::encoder::Casing;
use super::pattern::Pattern;
use crate::model::AnnounceEvent;
use crate::types::{InfoHash, PeerId};

/// Length of a peer id, in bytes.
pub(crate) const PEER_ID_LENGTH: usize = 20;
/// Longest key Mirage generates, in bytes. JOAL has no limit; real clients send 8 characters,
/// and a few hundred bytes is far more than any tracker expects in a request line.
pub(crate) const MAX_KEY_LENGTH: usize = 255;
/// `TORRENT_PERSISTENT` entries unused for this long are forgotten (JOAL: 120 minutes).
const PERSISTENT_EVICTION: Duration = Duration::from_secs(120 * 60);

/// A tracker `key`: a short byte string (in practice ASCII hex), stored inline.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    len: u8,
    bytes: [u8; MAX_KEY_LENGTH],
}

impl Key {
    /// Builds a key, truncating to [`MAX_KEY_LENGTH`] bytes.
    pub(crate) fn from_slice(bytes: &[u8]) -> Self {
        let len = bytes.len().min(MAX_KEY_LENGTH);
        let mut buf = [0_u8; MAX_KEY_LENGTH];
        buf[..len].copy_from_slice(&bytes[..len]);
        // len <= MAX_KEY_LENGTH (255) always fits in a u8.
        Self {
            len: u8::try_from(len).unwrap_or(u8::MAX),
            bytes: buf,
        }
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }

    /// The 32-bit key of the UDP announce (BEP 15): the key itself when it is up to eight hex
    /// digits (how libtorrent-style clients format it over HTTP), else a stable FNV-1a hash.
    pub(crate) fn udp_value(&self) -> u32 {
        let bytes = self.as_bytes();
        if (1..=8).contains(&bytes.len()) && bytes.iter().all(u8::is_ascii_hexdigit) {
            // At most 8 hex digits: always fits in a u32.
            if let Ok(value) = u32::from_str_radix(std::str::from_utf8(bytes).unwrap_or("0"), 16) {
                return value;
            }
        }
        bytes.iter().fold(0x811c_9dc5_u32, |hash, &b| {
            (hash ^ u32::from(b)).wrapping_mul(0x0100_0193)
        })
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Key(\"{}\")", self.as_bytes().escape_ascii())
    }
}

/// How a peer id is produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PeerIdAlgorithm {
    /// A pattern producing exactly 20 bytes (validated at load).
    Regex(Pattern),
    /// Transmission-style: prefix + random characters from a pool + a checksum character.
    RandomPool {
        prefix: Vec<u8>,
        pool: Vec<u8>,
        base: u8,
    },
}

impl PeerIdAlgorithm {
    pub(crate) fn generate(&self, rng: &mut impl Rng) -> PeerId {
        match self {
            Self::Regex(pattern) => {
                let mut out = Vec::with_capacity(PEER_ID_LENGTH);
                pattern.generate_into(rng, &mut out);
                let mut id = [0_u8; PEER_ID_LENGTH];
                // The pattern is validated to always produce exactly PEER_ID_LENGTH bytes.
                let n = out.len().min(PEER_ID_LENGTH);
                id[..n].copy_from_slice(&out[..n]);
                PeerId::new(id)
            }
            Self::RandomPool { prefix, .. } => {
                let mut random = [0_u8; PEER_ID_LENGTH];
                let random_len = PEER_ID_LENGTH - prefix.len() - 1;
                rng.fill(&mut random[..random_len]);
                self.random_pool_from(&random[..random_len])
            }
        }
    }

    /// The `RANDOM_POOL_WITH_CHECKSUM` construction from explicit random bytes.
    pub(crate) fn random_pool_from(&self, random: &[u8]) -> PeerId {
        let Self::RandomPool { prefix, pool, base } = self else {
            return PeerId::new([0; PEER_ID_LENGTH]);
        };
        let base = u32::from(*base);
        let mut id = [0_u8; PEER_ID_LENGTH];
        id[..prefix.len()].copy_from_slice(prefix);
        let suffix = &mut id[prefix.len()..];
        let (body, checksum) = suffix.split_at_mut(suffix.len() - 1);
        let mut total = 0_u32;
        for (slot, &byte) in body.iter_mut().zip(random) {
            let value = u32::from(byte) % base;
            total += value;
            *slot = pool[value as usize];
        }
        let remainder = total % base;
        checksum[0] = pool[if remainder == 0 {
            0
        } else {
            (base - remainder) as usize
        }];
        PeerId::new(id)
    }
}

/// How a key is produced (before casing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyAlgorithm {
    /// `length` uppercase hex digits.
    Hash { length: usize },
    /// Like `Hash`, with leading zeros stripped.
    HashNoLeadingZero { length: usize },
    /// A pattern.
    Regex(Pattern),
    /// A random integer in `[lower, upper]`, as lowercase hex (Java `Long.toHexString`).
    DigitRange { lower: i64, upper: i64 },
}

impl KeyAlgorithm {
    pub(crate) fn generate(&self, rng: &mut impl Rng, casing: Casing) -> Key {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut buf = [0_u8; MAX_KEY_LENGTH];
        let mut key = match self {
            Self::Hash { length } | Self::HashNoLeadingZero { length } => {
                let length = (*length).min(MAX_KEY_LENGTH);
                for slot in &mut buf[..length] {
                    *slot = HEX[rng.random_range(0..16)];
                }
                let start = if matches!(self, Self::HashNoLeadingZero { .. }) {
                    buf[..length]
                        .iter()
                        .position(|&b| b != b'0')
                        .unwrap_or(length)
                } else {
                    0
                };
                Key::from_slice(&buf[start..length])
            }
            Self::Regex(pattern) => {
                let mut out = Vec::with_capacity(MAX_KEY_LENGTH);
                pattern.generate_into(rng, &mut out);
                Key::from_slice(&out)
            }
            Self::DigitRange { lower, upper } => {
                let value = rng.random_range(*lower..=*upper);
                Key::from_slice(format!("{value:x}").as_bytes())
            }
        };
        casing.apply(&mut key.bytes[..usize::from(key.len)]);
        key
    }
}

/// When a generated value is replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refresh {
    /// One value for the whole session.
    Never,
    /// A new value for every announce.
    Always,
    /// Replaced once it is older than the period.
    Timed(Duration),
    /// Like `Timed`, and also replaced right after a `started` announce (the `started` announce
    /// itself still carries the previous value).
    TimedOrAfterStarted(Duration),
    /// One value per torrent, forgotten after its `stopped` announce.
    TorrentVolatile,
    /// One value per torrent, forgotten after two hours without use.
    TorrentPersistent,
}

/// The mutable state behind a [`Refresh`] policy.
#[derive(Debug)]
pub(crate) struct Refresher<T> {
    policy: Refresh,
    current: Option<(T, Instant)>,
    per_torrent: HashMap<InfoHash, (T, Instant)>,
}

impl<T: Copy> Refresher<T> {
    pub(crate) fn new(policy: Refresh) -> Self {
        Self {
            policy,
            current: None,
            per_torrent: HashMap::new(),
        }
    }

    pub(crate) fn get(
        &mut self,
        info_hash: InfoHash,
        event: AnnounceEvent,
        now: Instant,
        mut generate: impl FnMut() -> T,
    ) -> T {
        match self.policy {
            Refresh::Never => self.current.get_or_insert_with(|| (generate(), now)).0,
            Refresh::Always => generate(),
            Refresh::Timed(every) => self.timed(every, now, &mut generate),
            Refresh::TimedOrAfterStarted(every) => {
                let value = self.timed(every, now, &mut generate);
                if event == AnnounceEvent::Started
                    && let Some(current) = &mut self.current
                {
                    // JOAL replaces the value but keeps the last generation time.
                    current.0 = generate();
                }
                value
            }
            Refresh::TorrentVolatile => {
                let value = self
                    .per_torrent
                    .entry(info_hash)
                    .or_insert_with(|| (generate(), now))
                    .0;
                if event == AnnounceEvent::Stopped {
                    self.per_torrent.remove(&info_hash);
                }
                value
            }
            Refresh::TorrentPersistent => {
                let entry = self
                    .per_torrent
                    .entry(info_hash)
                    .or_insert_with(|| (generate(), now));
                entry.1 = now;
                let value = entry.0;
                self.per_torrent.retain(|_, (_, last_access)| {
                    now.duration_since(*last_access) < PERSISTENT_EVICTION
                });
                value
            }
        }
    }

    fn timed(&mut self, every: Duration, now: Instant, generate: &mut impl FnMut() -> T) -> T {
        match self.current {
            Some((value, at)) if now.duration_since(at) < every => value,
            _ => {
                let value = generate();
                self.current = Some((value, now));
                value
            }
        }
    }
}

/// Per-session emulation state: the profile plus its peer id / key generators.
#[derive(Debug)]
pub(crate) struct Emulator {
    profile: Arc<ClientProfile>,
    peer_ids: Refresher<PeerId>,
    keys: Option<Refresher<Key>>,
}

impl Emulator {
    pub(crate) fn new(profile: Arc<ClientProfile>) -> Self {
        let peer_ids = Refresher::new(profile.peer_id.refresh);
        let keys = profile
            .key
            .as_ref()
            .map(|spec| Refresher::new(spec.refresh));
        Self {
            profile,
            peer_ids,
            keys,
        }
    }

    /// The peer id and key to use for an announce of `info_hash` with `event`.
    pub(crate) fn identity(
        &mut self,
        info_hash: InfoHash,
        event: AnnounceEvent,
        now: Instant,
        rng: &mut impl Rng,
    ) -> (PeerId, Option<Key>) {
        let profile = &self.profile;
        let peer_id = self.peer_ids.get(info_hash, event, now, || {
            profile.peer_id.algorithm.generate(rng)
        });
        let key = match (&mut self.keys, &profile.key) {
            (Some(keys), Some(spec)) => Some(keys.get(info_hash, event, now, || {
                spec.algorithm.generate(rng, spec.casing)
            })),
            _ => None,
        };
        (peer_id, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;
    use std::cell::Cell;

    fn hash(byte: u8) -> InfoHash {
        InfoHash::new([byte; 20])
    }

    fn counter() -> (Cell<u32>, impl Fn(&Cell<u32>) -> u32) {
        (Cell::new(0), |c: &Cell<u32>| {
            c.set(c.get() + 1);
            c.get()
        })
    }

    #[test]
    fn random_pool_with_checksum_matches_joal_vectors() {
        let algo = PeerIdAlgorithm::RandomPool {
            prefix: b"-TR2820-".to_vec(),
            pool: b"0123456789abcdefghijklmnopqrstuvwxyz".to_vec(),
            base: 36,
        };
        let cases: [(&[u8], &[u8; 20]); 6] = [
            (&[250; 11], b"-TR2820-yyyyyyyyyyym"),
            (&[0; 11], b"-TR2820-000000000000"),
            (&[255; 11], b"-TR2820-333333333333"),
            (&[128; 11], b"-TR2820-kkkkkkkkkkkw"),
            (&[1; 11], b"-TR2820-11111111111p"),
            (
                &[26, 200, 124, 39, 84, 248, 3, 159, 64, 239, 0],
                b"-TR2820-qkg3cw3fsn02",
            ),
        ];
        for (random, expected) in cases {
            assert_eq!(algo.random_pool_from(random).as_bytes(), expected);
        }
        let mut rng = StdRng::seed_from_u64(1);
        let a = algo.generate(&mut rng);
        let b = algo.generate(&mut rng);
        assert_ne!(a, b);
        assert_eq!(&a.as_bytes()[..8], b"-TR2820-");
    }

    #[test]
    fn hash_keys() {
        let mut rng = StdRng::seed_from_u64(3);
        for _ in 0..200 {
            let key = KeyAlgorithm::Hash { length: 8 }.generate(&mut rng, Casing::Upper);
            assert_eq!(key.as_bytes().len(), 8);
            assert!(
                key.as_bytes()
                    .iter()
                    .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(b))
            );
            let lower = KeyAlgorithm::Hash { length: 8 }.generate(&mut rng, Casing::Lower);
            assert!(
                lower
                    .as_bytes()
                    .iter()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
            );
            let stripped =
                KeyAlgorithm::HashNoLeadingZero { length: 8 }.generate(&mut rng, Casing::Upper);
            assert_ne!(stripped.as_bytes().first(), Some(&b'0'));
        }
    }

    #[test]
    fn digit_range_keys_are_java_hex() {
        let mut rng = StdRng::seed_from_u64(5);
        for (lower, upper, expected) in [
            (150, 150, "96"),
            (190_946_470, 190_946_470, "b619ca6"),
            (4_294_967_295, 4_294_967_295, "ffffffff"),
            (-1, -1, "ffffffffffffffff"),
        ] {
            let key = KeyAlgorithm::DigitRange { lower, upper }.generate(&mut rng, Casing::None);
            assert_eq!(key.as_bytes(), expected.as_bytes());
        }
        let upper = KeyAlgorithm::DigitRange {
            lower: 190_946_470,
            upper: 190_946_470,
        }
        .generate(&mut rng, Casing::Upper);
        assert_eq!(upper.as_bytes(), b"B619CA6");
    }

    #[test]
    fn regex_keys() {
        let mut rng = StdRng::seed_from_u64(9);
        let key = KeyAlgorithm::Regex(Pattern::compile("[A-Za-z0-9]{8}").unwrap())
            .generate(&mut rng, Casing::None);
        assert_eq!(key.as_bytes().len(), 8);
        assert!(key.as_bytes().iter().all(u8::is_ascii_alphanumeric));
    }

    #[test]
    fn udp_key_value() {
        assert_eq!(Key::from_slice(b"A1B2C3D4").udp_value(), 0xA1B2_C3D4);
        assert_eq!(Key::from_slice(b"7f").udp_value(), 0x7f);
        let hashed = Key::from_slice(b"Zx9!aaaa").udp_value();
        assert_eq!(hashed, Key::from_slice(b"Zx9!aaaa").udp_value());
        assert_ne!(hashed, Key::from_slice(b"Zx9!aaab").udp_value());
    }

    #[test]
    fn never_refresh_generates_once() {
        let (count, next) = counter();
        let mut r = Refresher::new(Refresh::Never);
        let now = Instant::now();
        for event in [
            AnnounceEvent::Started,
            AnnounceEvent::None,
            AnnounceEvent::Stopped,
        ] {
            assert_eq!(r.get(hash(1), event, now, || next(&count)), 1);
            assert_eq!(
                r.get(hash(2), event, now + Duration::from_secs(99_999), || next(
                    &count
                )),
                1
            );
        }
    }

    #[test]
    fn always_refresh_generates_every_time() {
        let (count, next) = counter();
        let mut r = Refresher::new(Refresh::Always);
        let now = Instant::now();
        assert_eq!(
            r.get(hash(1), AnnounceEvent::Started, now, || next(&count)),
            1
        );
        assert_eq!(
            r.get(hash(1), AnnounceEvent::Started, now, || next(&count)),
            2
        );
    }

    #[test]
    fn timed_refresh() {
        let (count, next) = counter();
        let mut r = Refresher::new(Refresh::Timed(Duration::from_secs(10)));
        let t0 = Instant::now();
        assert_eq!(r.get(hash(1), AnnounceEvent::None, t0, || next(&count)), 1);
        assert_eq!(
            r.get(
                hash(2),
                AnnounceEvent::None,
                t0 + Duration::from_secs(9),
                || next(&count)
            ),
            1
        );
        assert_eq!(
            r.get(
                hash(1),
                AnnounceEvent::None,
                t0 + Duration::from_secs(10),
                || next(&count)
            ),
            2
        );
        assert_eq!(
            r.get(
                hash(1),
                AnnounceEvent::None,
                t0 + Duration::from_secs(19),
                || next(&count)
            ),
            2
        );
    }

    // Port of TimedOrAfterStartedAnnounceRefreshKeyGeneratorTest.
    #[test]
    fn timed_or_after_started_refresh() {
        let (count, next) = counter();
        let mut r = Refresher::new(Refresh::TimedOrAfterStarted(Duration::from_secs(1)));
        let t0 = Instant::now();
        let first = r.get(hash(1), AnnounceEvent::Stopped, t0, || next(&count));
        assert_eq!(
            r.get(hash(1), AnnounceEvent::Stopped, t0, || next(&count)),
            first
        );
        assert_eq!(count.get(), 1);
        // The started announce still carries the old key...
        assert_eq!(
            r.get(hash(1), AnnounceEvent::Started, t0, || next(&count)),
            first
        );
        // ...and the key changes right after it.
        let second = r.get(hash(1), AnnounceEvent::Stopped, t0, || next(&count));
        assert_ne!(second, first);
        assert_eq!(
            r.get(hash(1), AnnounceEvent::None, t0, || next(&count)),
            second
        );
        assert_eq!(count.get(), 2);
        // And it is still refreshed by time.
        assert_eq!(
            r.get(
                hash(1),
                AnnounceEvent::None,
                t0 + Duration::from_secs(2),
                || next(&count)
            ),
            3
        );
    }

    // Port of TorrentVolatileRefreshKeyGeneratorTest.
    #[test]
    fn torrent_volatile_refresh() {
        let (count, next) = counter();
        let mut r = Refresher::new(Refresh::TorrentVolatile);
        let now = Instant::now();
        let k1 = r.get(hash(1), AnnounceEvent::Started, now, || next(&count));
        assert_eq!(
            r.get(hash(1), AnnounceEvent::None, now, || next(&count)),
            k1
        );
        let k2 = r.get(hash(2), AnnounceEvent::Started, now, || next(&count));
        assert_ne!(k1, k2);
        assert_eq!(
            r.get(hash(1), AnnounceEvent::Stopped, now, || next(&count)),
            k1
        );
        let k3 = r.get(hash(1), AnnounceEvent::Started, now, || next(&count));
        assert_ne!(k3, k1);
        assert_eq!(count.get(), 3);
    }

    #[test]
    fn torrent_persistent_refresh_evicts_after_two_hours() {
        let (count, next) = counter();
        let mut r = Refresher::new(Refresh::TorrentPersistent);
        let t0 = Instant::now();
        let k1 = r.get(hash(1), AnnounceEvent::Started, t0, || next(&count));
        assert_eq!(
            r.get(hash(1), AnnounceEvent::Stopped, t0, || next(&count)),
            k1
        );
        assert_eq!(
            r.get(
                hash(1),
                AnnounceEvent::Started,
                t0 + Duration::from_secs(60 * 60),
                || next(&count)
            ),
            k1
        );
        // An access from another torrent much later evicts the stale entry.
        let _ = r.get(
            hash(2),
            AnnounceEvent::Started,
            t0 + Duration::from_secs(4 * 60 * 60),
            || next(&count),
        );
        assert_ne!(
            r.get(
                hash(1),
                AnnounceEvent::Started,
                t0 + Duration::from_secs(4 * 60 * 60),
                || next(&count)
            ),
            k1
        );
    }
}
