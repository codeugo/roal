//! `.torrent` (metainfo) parsing: info hash, name, total size and tracker tiers.

use std::collections::HashSet;
use std::path::Path;

use sha1::{Digest, Sha1};

use crate::bencode::{self, DecodeError, Dict, Value};
use crate::types::InfoHash;

/// Largest `.torrent` file accepted, in bytes.
pub const MAX_TORRENT_FILE_SIZE: usize = 64 * 1024 * 1024;

/// Tracker URLs kept per torrent (all tiers together); further ones are ignored.
pub const MAX_TRACKERS: usize = 200;

/// Longest tracker URL kept, in bytes; longer ones are ignored.
pub const MAX_TRACKER_URL_LEN: usize = 2048;

/// The parts of a `.torrent` file Mirage cares about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metainfo {
    info_hash: InfoHash,
    name: String,
    size: u64,
    piece_length: u64,
    piece_count: u64,
    private: bool,
    trackers: Vec<Vec<String>>,
}

/// Why a `.torrent` file was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MetainfoError {
    /// The file is not valid bencode.
    #[error("not a valid bencoded file: {0}")]
    Bencode(#[from] DecodeError),
    /// The file exceeds [`MAX_TORRENT_FILE_SIZE`].
    #[error("file is larger than {MAX_TORRENT_FILE_SIZE} bytes")]
    TooLarge,
    /// A required field is missing or has the wrong type.
    #[error("missing or invalid `{0}` field")]
    InvalidField(&'static str),
    /// Pieces and sizes are inconsistent.
    #[error("torrent size does not match the number of pieces and the piece size")]
    InconsistentSize,
    /// BitTorrent v2-only torrents have no v1 info hash.
    #[error("BitTorrent v2-only torrents are not supported")]
    V2Only,
}

impl Metainfo {
    /// Parses and validates a `.torrent` file.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, MetainfoError> {
        if bytes.len() > MAX_TORRENT_FILE_SIZE {
            return Err(MetainfoError::TooLarge);
        }
        let (root, _) = bencode::decode_prefix(bytes)?;
        let root = root.as_dict().ok_or(MetainfoError::InvalidField("root"))?;
        let info = root
            .get(b"info")
            .and_then(Value::as_dict)
            .ok_or(MetainfoError::InvalidField("info"))?;

        let pieces = info.get(b"pieces");
        if pieces.is_none() && info.get(b"meta version").and_then(Value::as_integer) == Some(2) {
            return Err(MetainfoError::V2Only);
        }
        let pieces = pieces
            .and_then(Value::as_bytes)
            .ok_or(MetainfoError::InvalidField("pieces"))?;
        if pieces.len() % 20 != 0 {
            return Err(MetainfoError::InvalidField("pieces"));
        }
        let piece_length = positive(info.get(b"piece length"))
            .ok_or(MetainfoError::InvalidField("piece length"))?;
        let name = text(info.get(b"name.utf-8"))
            .or_else(|| text(info.get(b"name")))
            .ok_or(MetainfoError::InvalidField("name"))?;
        let size = total_size(info)?;
        let piece_count = (pieces.len() / 20) as u64;
        if piece_count
            .checked_mul(piece_length)
            .is_none_or(|capacity| capacity < size)
        {
            return Err(MetainfoError::InconsistentSize);
        }
        let private = info.get(b"private").and_then(Value::as_integer) == Some(1);
        let digest: [u8; 20] = Sha1::digest(info.raw()).into();

        Ok(Self {
            info_hash: InfoHash::new(digest),
            name,
            size,
            piece_length,
            piece_count,
            private,
            trackers: trackers(root),
        })
    }

    /// Reads and parses a `.torrent` file from disk.
    pub fn from_file(path: impl AsRef<Path>) -> crate::Result<Self> {
        let path = path.as_ref();
        let len = std::fs::metadata(path)
            .map_err(|e| crate::Error::io(format!("cannot read {}", path.display()), e))?
            .len();
        if len > MAX_TORRENT_FILE_SIZE as u64 {
            return Err(MetainfoError::TooLarge.into());
        }
        let bytes = std::fs::read(path)
            .map_err(|e| crate::Error::io(format!("cannot read {}", path.display()), e))?;
        Ok(Self::from_bytes(&bytes)?)
    }

    /// The v1 info hash (SHA-1 of the raw `info` dictionary).
    pub fn info_hash(&self) -> InfoHash {
        self.info_hash
    }

    /// Display name (`info.name.utf-8`, else `info.name`, lossily decoded).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Total payload size in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Piece size in bytes.
    pub fn piece_length(&self) -> u64 {
        self.piece_length
    }

    /// Number of pieces.
    pub fn piece_count(&self) -> u64 {
        self.piece_count
    }

    /// Whether the torrent is flagged private (BEP 27).
    pub fn is_private(&self) -> bool {
        self.private
    }

    /// Tracker URLs grouped in tiers (BEP 12), deduplicated, in file order.
    ///
    /// `announce-list` takes precedence over `announce` when present, as in BEP 12. At most
    /// [`MAX_TRACKERS`] URLs are kept (the first ones), none longer than [`MAX_TRACKER_URL_LEN`].
    pub fn trackers(&self) -> &[Vec<String>] {
        &self.trackers
    }

    /// All tracker URLs, tier by tier.
    pub fn tracker_urls(&self) -> impl Iterator<Item = &str> {
        self.trackers.iter().flatten().map(String::as_str)
    }
}

/// The bytes of a `.torrent` file together with their [`Metainfo`]: parse once, then hand both to
/// [`EngineHandle::add_parsed_torrent`](crate::EngineHandle::add_parsed_torrent).
#[derive(Debug, Clone)]
pub struct ParsedTorrent {
    bytes: Vec<u8>,
    metainfo: Metainfo,
}

impl ParsedTorrent {
    /// Parses and validates `bytes`.
    ///
    /// Parsing is CPU-bound (and a large torrent takes a while): on an async runtime, use
    /// [`ParsedTorrent::parse_blocking_task`] or call it from `spawn_blocking`.
    pub fn parse(bytes: Vec<u8>) -> Result<Self, MetainfoError> {
        let metainfo = Metainfo::from_bytes(&bytes)?;
        Ok(Self { bytes, metainfo })
    }

    /// [`ParsedTorrent::parse`] on Tokio's blocking thread pool, off the async workers.
    pub async fn parse_blocking_task(bytes: Vec<u8>) -> crate::Result<Self> {
        tokio::task::spawn_blocking(move || Self::parse(bytes))
            .await
            .map_err(|e| crate::Error::io("cannot parse the torrent", std::io::Error::other(e)))?
            .map_err(Into::into)
    }

    /// The parsed metainfo.
    pub fn metainfo(&self) -> &Metainfo {
        &self.metainfo
    }

    /// The file content.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The file content and its metainfo.
    pub fn into_parts(self) -> (Vec<u8>, Metainfo) {
        (self.bytes, self.metainfo)
    }
}

fn positive(value: Option<&Value<'_>>) -> Option<u64> {
    value
        .and_then(Value::as_integer)
        .and_then(|i| u64::try_from(i).ok())
        .filter(|&i| i > 0)
}

fn non_negative(value: Option<&Value<'_>>) -> Option<u64> {
    value
        .and_then(Value::as_integer)
        .and_then(|i| u64::try_from(i).ok())
}

fn text(value: Option<&Value<'_>>) -> Option<String> {
    value
        .and_then(Value::as_bytes)
        .map(|b| String::from_utf8_lossy(b).into_owned())
}

fn total_size(info: &Dict<'_>) -> Result<u64, MetainfoError> {
    if let Some(files) = info.get(b"files") {
        let files = files
            .as_list()
            .ok_or(MetainfoError::InvalidField("files"))?;
        files.iter().try_fold(0_u64, |total, file| {
            let file = file.as_dict().ok_or(MetainfoError::InvalidField("files"))?;
            let length = non_negative(file.get(b"length"))
                .ok_or(MetainfoError::InvalidField("files.length"))?;
            total
                .checked_add(length)
                .ok_or(MetainfoError::InvalidField("files.length"))
        })
    } else {
        non_negative(info.get(b"length")).ok_or(MetainfoError::InvalidField("length"))
    }
}

fn trackers<'a>(root: &Dict<'a>) -> Vec<Vec<String>> {
    let mut seen: HashSet<&'a str> = HashSet::new();
    let mut tiers: Vec<Vec<String>> = Vec::new();
    // Real clients use a handful of trackers and ignore the rest of absurd lists: so does this,
    // which also bounds the work of every later pass over the trackers. Returns `false` once the
    // limit is reached.
    let mut push = |url: &'a str, tier: &mut Vec<String>| -> bool {
        let url = url.trim();
        if seen.len() >= MAX_TRACKERS {
            return false;
        }
        if !url.is_empty() && url.len() <= MAX_TRACKER_URL_LEN && seen.insert(url) {
            tier.push(url.to_owned());
        }
        true
    };
    if let Some(list) = root.get(b"announce-list").and_then(Value::as_list) {
        'tiers: for tier_value in list {
            let mut tier = Vec::new();
            for url in tier_value.as_list().unwrap_or_default() {
                if let Some(url) = url.as_str()
                    && !push(url, &mut tier)
                {
                    if !tier.is_empty() {
                        tiers.push(tier);
                    }
                    break 'tiers;
                }
            }
            if !tier.is_empty() {
                tiers.push(tier);
            }
        }
    }
    if tiers.is_empty()
        && let Some(url) = root.get(b"announce").and_then(Value::as_str)
    {
        let mut tier = Vec::new();
        push(url, &mut tier);
        if !tier.is_empty() {
            tiers.push(tier);
        }
    }
    tiers
}

/// Builders for synthetic `.torrent` files, used by tests across the crate.
#[cfg(test)]
pub(crate) mod testing {
    use crate::bencode::Value;

    /// A single-file torrent with the given name, size and trackers (one tier per URL).
    pub(crate) fn torrent_bytes(name: &str, size: i64, trackers: &[&str]) -> Vec<u8> {
        let piece_length: i64 = 16_384;
        let pieces = vec![0xab_u8; usize::try_from((size / piece_length + 1) * 20).unwrap()];
        let info = Value::dict(vec![
            (&b"length"[..], Value::Integer(size)),
            (&b"name"[..], Value::Bytes(name.as_bytes())),
            (&b"piece length"[..], Value::Integer(piece_length)),
            (&b"pieces"[..], Value::Bytes(&pieces)),
        ]);
        let tiers: Vec<Value<'_>> = trackers
            .iter()
            .map(|t| Value::list(vec![Value::Bytes(t.as_bytes())]))
            .collect();
        let mut entries = vec![(&b"info"[..], info)];
        if let Some(first) = trackers.first() {
            entries.push((&b"announce"[..], Value::Bytes(first.as_bytes())));
            entries.push((&b"announce-list"[..], Value::list(tiers)));
        }
        Value::dict(entries).encode()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::torrent_bytes;
    use super::*;

    #[test]
    fn parses_single_file_torrent() {
        let bytes = torrent_bytes(
            "ubuntu.iso",
            100_000,
            &["http://a.example/announce", "udp://b.example:80"],
        );
        let meta = Metainfo::from_bytes(&bytes).unwrap();
        assert_eq!(meta.name(), "ubuntu.iso");
        assert_eq!(meta.size(), 100_000);
        assert_eq!(meta.piece_length(), 16_384);
        assert_eq!(meta.trackers().len(), 2);
        assert_eq!(
            meta.tracker_urls().collect::<Vec<_>>(),
            ["http://a.example/announce", "udp://b.example:80"]
        );
        assert!(!meta.is_private());

        // The info hash is the SHA-1 of the exact info bytes.
        let root = bencode::decode(&bytes).unwrap();
        let raw_info = root
            .as_dict()
            .unwrap()
            .get(b"info")
            .unwrap()
            .as_dict()
            .unwrap()
            .raw();
        let expected: [u8; 20] = Sha1::digest(raw_info).into();
        assert_eq!(meta.info_hash(), InfoHash::new(expected));
    }

    #[test]
    fn known_info_hash() {
        // d4:infod6:lengthi1e4:name1:a12:piece lengthi1e6:pieces20:<20 x 'a'>ee
        let mut bytes = b"d4:infod6:lengthi1e4:name1:a12:piece lengthi1e6:pieces20:".to_vec();
        bytes.extend_from_slice(&[b'a'; 20]);
        bytes.extend_from_slice(b"ee");
        let meta = Metainfo::from_bytes(&bytes).unwrap();
        let expected: [u8; 20] = Sha1::digest(&bytes[7..bytes.len() - 1]).into();
        assert_eq!(meta.info_hash().as_bytes(), &expected);
        assert_eq!(meta.trackers().len(), 0);
    }

    #[test]
    fn multi_file_size_and_announce_list_precedence() {
        let pieces = [0_u8; 40];
        let file = |len: i64| {
            Value::dict(vec![
                (&b"length"[..], Value::Integer(len)),
                (&b"path"[..], Value::list(vec![Value::Bytes(b"f")])),
            ])
        };
        let info = Value::dict(vec![
            (&b"files"[..], Value::list(vec![file(10), file(20)])),
            (&b"name"[..], Value::Bytes(b"dir")),
            (&b"name.utf-8"[..], Value::Bytes("répertoire".as_bytes())),
            (&b"piece length"[..], Value::Integer(16)),
            (&b"pieces"[..], Value::Bytes(&pieces)),
            (&b"private"[..], Value::Integer(1)),
        ]);
        let bytes = Value::dict(vec![
            (&b"announce"[..], Value::Bytes(b"http://ignored.example/")),
            (
                &b"announce-list"[..],
                Value::list(vec![
                    Value::list(vec![Value::Bytes(b"http://a/"), Value::Bytes(b"http://b/")]),
                    Value::list(vec![Value::Bytes(b"http://a/"), Value::Integer(3)]),
                    Value::list(vec![Value::Bytes(b" http://c/ ")]),
                ]),
            ),
            (&b"info"[..], info),
        ])
        .encode();
        let meta = Metainfo::from_bytes(&bytes).unwrap();
        assert_eq!(meta.size(), 30);
        assert_eq!(meta.name(), "répertoire");
        assert!(meta.is_private());
        assert_eq!(
            meta.trackers(),
            &[
                vec!["http://a/".to_owned(), "http://b/".to_owned()],
                vec!["http://c/".to_owned()]
            ]
        );
    }

    #[test]
    fn rejects_inconsistent_or_incomplete_torrents() {
        let ok = torrent_bytes("a", 100, &[]);
        assert!(Metainfo::from_bytes(&ok).is_ok());

        let too_big =
            b"d4:infod6:lengthi99999e4:name1:a12:piece lengthi1e6:pieces20:aaaaaaaaaaaaaaaaaaaaee";
        assert_eq!(
            Metainfo::from_bytes(too_big),
            Err(MetainfoError::InconsistentSize)
        );

        let no_info = b"d8:announce3:urle";
        assert_eq!(
            Metainfo::from_bytes(no_info),
            Err(MetainfoError::InvalidField("info"))
        );

        let bad_pieces = b"d4:infod6:lengthi1e4:name1:a12:piece lengthi1e6:pieces3:abcee";
        assert_eq!(
            Metainfo::from_bytes(bad_pieces),
            Err(MetainfoError::InvalidField("pieces"))
        );

        let zero_piece_length =
            b"d4:infod6:lengthi1e4:name1:a12:piece lengthi0e6:pieces20:aaaaaaaaaaaaaaaaaaaaee";
        assert_eq!(
            Metainfo::from_bytes(zero_piece_length),
            Err(MetainfoError::InvalidField("piece length"))
        );

        let v2 = b"d4:infod9:file treede12:meta versioni2e4:name1:a12:piece lengthi16384eee";
        assert_eq!(Metainfo::from_bytes(v2), Err(MetainfoError::V2Only));

        assert!(matches!(
            Metainfo::from_bytes(b""),
            Err(MetainfoError::Bencode(_))
        ));
        assert!(matches!(
            Metainfo::from_bytes(b"i1e"),
            Err(MetainfoError::InvalidField("root"))
        ));
    }

    /// A torrent whose `announce-list` is `tiers`.
    fn with_tiers(tiers: &[Vec<String>]) -> Vec<u8> {
        let pieces = [0_u8; 20];
        let info = Value::dict(vec![
            (&b"length"[..], Value::Integer(1)),
            (&b"name"[..], Value::Bytes(b"t")),
            (&b"piece length"[..], Value::Integer(16)),
            (&b"pieces"[..], Value::Bytes(&pieces)),
        ]);
        let tiers = tiers
            .iter()
            .map(|tier| Value::list(tier.iter().map(|u| Value::Bytes(u.as_bytes())).collect()))
            .collect();
        Value::dict(vec![
            (&b"announce-list"[..], Value::list(tiers)),
            (&b"info"[..], info),
        ])
        .encode()
    }

    #[test]
    fn huge_tracker_lists_are_capped_and_parsed_quickly() {
        // Regression: deduplication used to scan every URL kept so far (20k URLs: seconds).
        let urls: Vec<String> = (0..20_000)
            .map(|i| format!("http://h{i}.example/announce"))
            .collect();
        let mut tier = urls.clone();
        tier.extend(urls.iter().cloned());
        let bytes = with_tiers(&[tier, urls.clone()]);
        let started = std::time::Instant::now();
        let meta = Metainfo::from_bytes(&bytes).unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert_eq!(meta.trackers().len(), 1);
        assert_eq!(meta.tracker_urls().count(), MAX_TRACKERS);
        assert!(
            meta.tracker_urls()
                .eq(urls.iter().take(MAX_TRACKERS).map(String::as_str))
        );

        // Many tiers: the cap applies across tiers, in order; overlong URLs are skipped.
        let long = format!("http://t.example/{}", "x".repeat(MAX_TRACKER_URL_LEN));
        let mut tiers = vec![vec![long, "http://first.example/".to_owned()]];
        tiers.extend(urls.iter().map(|u| vec![u.clone()]));
        let meta = Metainfo::from_bytes(&with_tiers(&tiers)).unwrap();
        assert_eq!(meta.trackers().len(), MAX_TRACKERS);
        assert_eq!(meta.trackers()[0], ["http://first.example/"]);
        assert_eq!(meta.tracker_urls().count(), MAX_TRACKERS);
    }

    #[test]
    fn parsed_torrents_keep_their_bytes() {
        let bytes = torrent_bytes("p", 10, &["http://t/"]);
        let parsed = ParsedTorrent::parse(bytes.clone()).unwrap();
        assert_eq!(parsed.bytes(), bytes);
        assert_eq!(parsed.metainfo().name(), "p");
        let (raw, meta) = parsed.into_parts();
        assert_eq!((raw, meta.name()), (bytes, "p"));
        assert!(ParsedTorrent::parse(b"nope".to_vec()).is_err());
    }

    #[test]
    fn same_content_same_hash_different_content_different_hash() {
        let a1 = Metainfo::from_bytes(&torrent_bytes("a", 10, &["http://t/"])).unwrap();
        let a2 = Metainfo::from_bytes(&torrent_bytes("a", 10, &["http://other/"])).unwrap();
        let b = Metainfo::from_bytes(&torrent_bytes("b", 10, &["http://t/"])).unwrap();
        assert_eq!(
            a1.info_hash(),
            a2.info_hash(),
            "trackers are outside the info dict"
        );
        assert_ne!(a1.info_hash(), b.info_hash());
    }
}
