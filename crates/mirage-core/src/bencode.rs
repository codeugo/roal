//! A small, strict, zero-copy bencode decoder (and encoder).
//!
//! The decoder borrows from its input: byte strings are slices of it, and every dictionary
//! remembers the raw bytes it was decoded from, which is how the info hash is computed (SHA-1 of
//! the exact `info` bytes, never of a re-encoding).
//!
//! Inputs are untrusted (torrent files, tracker responses), so decoding is defensive:
//! nesting is bounded by [`MAX_DEPTH`], lengths are checked against the remaining input before any
//! allocation, integers must be canonical (`i0e`, no leading zeros, no `-0`) and fit in an `i64`,
//! and dictionary keys must be unique. Key *order* is not enforced: many real-world torrents have
//! unsorted dictionaries and the info hash is computed over the raw bytes anyway.

use std::collections::HashSet;
use std::fmt;

/// Maximum nesting depth of lists/dictionaries accepted by the decoder.
pub const MAX_DEPTH: usize = 64;

/// Maximum number of tokens (values, dictionary keys included) one decode may produce.
///
/// A token costs memory out of proportion to its input (`le`, an empty list, is two bytes of
/// input for a 24-byte [`Value`]), so their number is capped. Like libtorrent's default
/// `max_decode_tokens`: 3 million, room for torrents of several hundred thousand files (about six
/// tokens each), while a crafted input costs at most about 150 MB.
pub const MAX_TOKENS: usize = 3_000_000;

/// A decoded bencode value borrowing from the input buffer.
///
/// Lists are boxed slices and dictionaries boxes, so that a value is three words: decoded
/// structures can hold millions of nodes, and every word per node counts.
#[derive(Clone, PartialEq, Eq)]
pub enum Value<'a> {
    /// `i<digits>e`
    Integer(i64),
    /// `<len>:<bytes>`
    Bytes(&'a [u8]),
    /// `l...e`
    List(Box<[Value<'a>]>),
    /// `d...e`
    Dict(Box<Dict<'a>>),
}

impl<'a> Value<'a> {
    /// A list value.
    pub fn list(items: Vec<Value<'a>>) -> Self {
        Self::List(items.into_boxed_slice())
    }

    /// A dictionary value built with [`Dict::from_entries`] (keys sorted and deduplicated).
    pub fn dict(entries: Vec<(&'a [u8], Value<'a>)>) -> Self {
        Self::Dict(Box::new(Dict::from_entries(entries)))
    }

    /// The integer, if this is an integer.
    pub fn as_integer(&self) -> Option<i64> {
        match *self {
            Self::Integer(i) => Some(i),
            _ => None,
        }
    }

    /// The byte string, if this is a byte string.
    pub fn as_bytes(&self) -> Option<&'a [u8]> {
        match *self {
            Self::Bytes(b) => Some(b),
            _ => None,
        }
    }

    /// The byte string as UTF-8 text, if this is a valid UTF-8 byte string.
    pub fn as_str(&self) -> Option<&'a str> {
        self.as_bytes().and_then(|b| std::str::from_utf8(b).ok())
    }

    /// The list items, if this is a list.
    pub fn as_list(&self) -> Option<&[Value<'a>]> {
        match self {
            Self::List(items) => Some(&**items),
            _ => None,
        }
    }

    /// The dictionary, if this is a dictionary.
    pub fn as_dict(&self) -> Option<&Dict<'a>> {
        match self {
            Self::Dict(d) => Some(&**d),
            _ => None,
        }
    }

    /// Appends the canonical encoding of this value to `out`.
    ///
    /// Dictionary entries are written in their stored order; build dictionaries with
    /// [`Dict::from_entries`] to get the canonical sorted order.
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        match self {
            Self::Integer(i) => {
                out.push(b'i');
                out.extend_from_slice(i.to_string().as_bytes());
                out.push(b'e');
            }
            Self::Bytes(b) => encode_bytes(b, out),
            Self::List(items) => {
                out.push(b'l');
                for item in items {
                    item.encode_into(out);
                }
                out.push(b'e');
            }
            Self::Dict(dict) => {
                out.push(b'd');
                for (key, value) in &dict.entries {
                    encode_bytes(key, out);
                    value.encode_into(out);
                }
                out.push(b'e');
            }
        }
    }

    /// The encoding of this value as a new buffer.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode_into(&mut out);
        out
    }
}

impl fmt::Debug for Value<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Integer(i) => write!(f, "{i}"),
            Self::Bytes(b) => write!(f, "b\"{}\"", b.escape_ascii()),
            Self::List(items) => f.debug_list().entries(items).finish(),
            Self::Dict(d) => f
                .debug_map()
                .entries(
                    d.entries
                        .iter()
                        .map(|(k, v)| (k.escape_ascii().to_string(), v)),
                )
                .finish(),
        }
    }
}

fn encode_bytes(bytes: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(bytes.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(bytes);
}

/// A bencode dictionary: entries in input order plus the raw bytes it was decoded from.
#[derive(Clone)]
pub struct Dict<'a> {
    entries: Vec<(&'a [u8], Value<'a>)>,
    raw: &'a [u8],
}

impl<'a> Dict<'a> {
    /// Builds a dictionary from entries, sorted by key as the specification requires.
    ///
    /// The result has no raw span ([`Dict::raw`] is empty) since it was not decoded.
    pub fn from_entries(mut entries: Vec<(&'a [u8], Value<'a>)>) -> Self {
        entries.sort_by(|a, b| a.0.cmp(b.0));
        entries.dedup_by(|a, b| a.0 == b.0);
        Self { entries, raw: &[] }
    }

    /// Looks up a key.
    pub fn get(&self, key: &[u8]) -> Option<&Value<'a>> {
        self.entries.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    /// The entries, in the order they were decoded (or sorted, for [`Dict::from_entries`]).
    pub fn entries(&self) -> &[(&'a [u8], Value<'a>)] {
        &self.entries
    }

    /// The exact input bytes of this dictionary, `d` to `e` inclusive (empty if not decoded).
    pub fn raw(&self) -> &'a [u8] {
        self.raw
    }
}

impl PartialEq for Dict<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl Eq for Dict<'_> {}

/// Why some input is not valid bencode.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DecodeError {
    /// The input ended in the middle of a value.
    #[error("unexpected end of input at byte {0}")]
    UnexpectedEof(usize),
    /// A byte that cannot start or continue a value at this position.
    #[error("unexpected byte 0x{byte:02x} at byte {position}")]
    UnexpectedByte {
        /// The offending byte.
        byte: u8,
        /// Its offset in the input.
        position: usize,
    },
    /// An integer is not canonical or does not fit in an `i64`.
    #[error("invalid integer at byte {0}")]
    InvalidInteger(usize),
    /// A byte string length is not canonical or exceeds the input.
    #[error("invalid byte string length at byte {0}")]
    InvalidLength(usize),
    /// Nesting deeper than [`MAX_DEPTH`].
    #[error("nesting deeper than {MAX_DEPTH} levels")]
    TooDeep,
    /// More than [`MAX_TOKENS`] values and keys.
    #[error("more than {MAX_TOKENS} values")]
    TooManyValues,
    /// The same key appears twice in a dictionary.
    #[error("duplicate dictionary key at byte {0}")]
    DuplicateKey(usize),
    /// Bytes remain after the top-level value (only for [`decode`]).
    #[error("trailing data after byte {0}")]
    TrailingData(usize),
}

/// Decodes exactly one value spanning the whole input.
pub fn decode(input: &[u8]) -> Result<Value<'_>, DecodeError> {
    let (value, consumed) = decode_prefix(input)?;
    if consumed != input.len() {
        return Err(DecodeError::TrailingData(consumed));
    }
    Ok(value)
}

/// Decodes the value at the start of `input`, returning it with the number of bytes consumed.
///
/// Trailing bytes are tolerated (some trackers append a newline to their responses).
pub fn decode_prefix(input: &[u8]) -> Result<(Value<'_>, usize), DecodeError> {
    let mut decoder = Decoder {
        input,
        pos: 0,
        tokens_left: MAX_TOKENS,
    };
    let value = decoder.value(0)?;
    Ok((value, decoder.pos))
}

struct Decoder<'a> {
    input: &'a [u8],
    pos: usize,
    /// Tokens (values and keys) that may still be produced (see [`MAX_TOKENS`]).
    tokens_left: usize,
}

impl<'a> Decoder<'a> {
    fn peek(&self) -> Result<u8, DecodeError> {
        self.input
            .get(self.pos)
            .copied()
            .ok_or(DecodeError::UnexpectedEof(self.pos))
    }

    /// Accounts for one more token.
    fn token(&mut self) -> Result<(), DecodeError> {
        self.tokens_left = self
            .tokens_left
            .checked_sub(1)
            .ok_or(DecodeError::TooManyValues)?;
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Result<Value<'a>, DecodeError> {
        self.token()?;
        match self.peek()? {
            b'i' => self.integer().map(Value::Integer),
            b'0'..=b'9' => self.bytes().map(Value::Bytes),
            b'l' => {
                if depth >= MAX_DEPTH {
                    return Err(DecodeError::TooDeep);
                }
                self.pos += 1;
                let mut items = Vec::new();
                while self.peek()? != b'e' {
                    items.push(self.value(depth + 1)?);
                }
                self.pos += 1;
                Ok(Value::list(items))
            }
            b'd' => {
                if depth >= MAX_DEPTH {
                    return Err(DecodeError::TooDeep);
                }
                let start = self.pos;
                self.pos += 1;
                let mut entries: Vec<(&'a [u8], Value<'a>)> = Vec::new();
                // Keys are normally sorted, which makes duplicate detection O(1) per key; a set is
                // only built for (rare, possibly hostile) unsorted dictionaries to stay O(n).
                let mut unsorted_keys: Option<HashSet<&'a [u8]>> = None;
                while self.peek()? != b'e' {
                    let key_pos = self.pos;
                    if !self.peek()?.is_ascii_digit() {
                        return Err(DecodeError::UnexpectedByte {
                            byte: self.peek()?,
                            position: key_pos,
                        });
                    }
                    self.token()?;
                    let key = self.bytes()?;
                    let duplicate = match (&mut unsorted_keys, entries.last()) {
                        (Some(seen), _) => !seen.insert(key),
                        (None, Some((last, _))) if key > *last => false,
                        (None, Some((last, _))) if key == *last => true,
                        (None, Some(_)) => {
                            let mut seen: HashSet<&'a [u8]> =
                                entries.iter().map(|(k, _)| *k).collect();
                            let duplicate = !seen.insert(key);
                            unsorted_keys = Some(seen);
                            duplicate
                        }
                        (None, None) => false,
                    };
                    if duplicate {
                        return Err(DecodeError::DuplicateKey(key_pos));
                    }
                    let value = self.value(depth + 1)?;
                    entries.push((key, value));
                }
                self.pos += 1;
                Ok(Value::Dict(Box::new(Dict {
                    entries,
                    raw: &self.input[start..self.pos],
                })))
            }
            byte => Err(DecodeError::UnexpectedByte {
                byte,
                position: self.pos,
            }),
        }
    }

    fn integer(&mut self) -> Result<i64, DecodeError> {
        let start = self.pos;
        self.pos += 1; // 'i'
        let rest = &self.input[self.pos..];
        let end = rest
            .iter()
            .position(|&b| b == b'e')
            .ok_or(DecodeError::UnexpectedEof(self.input.len()))?;
        let text = &rest[..end];
        let (negative, digits) = match text.split_first() {
            Some((b'-', digits)) => (true, digits),
            _ => (false, text),
        };
        let canonical = !digits.is_empty()
            && digits.iter().all(u8::is_ascii_digit)
            && (digits.len() == 1 || digits[0] != b'0')
            && !(negative && digits == b"0");
        if !canonical {
            return Err(DecodeError::InvalidInteger(start));
        }
        // ASCII digits with an optional sign: always valid UTF-8; overflow is reported.
        let value = std::str::from_utf8(text)
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .ok_or(DecodeError::InvalidInteger(start))?;
        self.pos += end + 1;
        Ok(value)
    }

    fn bytes(&mut self) -> Result<&'a [u8], DecodeError> {
        let start = self.pos;
        let rest = &self.input[self.pos..];
        let colon = rest
            .iter()
            .take(21)
            .position(|&b| b == b':')
            .ok_or(if rest.len() <= 20 {
                DecodeError::UnexpectedEof(self.input.len())
            } else {
                DecodeError::InvalidLength(start)
            })?;
        let digits = &rest[..colon];
        if digits.is_empty()
            || !digits.iter().all(u8::is_ascii_digit)
            || (digits.len() > 1 && digits[0] == b'0')
        {
            return Err(DecodeError::InvalidLength(start));
        }
        let len = digits
            .iter()
            .try_fold(0_usize, |acc, &d| {
                acc.checked_mul(10)?.checked_add(usize::from(d - b'0'))
            })
            .ok_or(DecodeError::InvalidLength(start))?;
        let data_start = self.pos + colon + 1;
        let data_end = data_start
            .checked_add(len)
            .ok_or(DecodeError::InvalidLength(start))?;
        if data_end > self.input.len() {
            return Err(DecodeError::InvalidLength(start));
        }
        self.pos = data_end;
        Ok(&self.input[data_start..data_end])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::{RngExt, SeedableRng};

    #[test]
    fn decodes_scalars() {
        assert_eq!(decode(b"i42e").unwrap(), Value::Integer(42));
        assert_eq!(decode(b"i-7e").unwrap(), Value::Integer(-7));
        assert_eq!(decode(b"i0e").unwrap(), Value::Integer(0));
        assert_eq!(decode(b"4:spam").unwrap(), Value::Bytes(b"spam"));
        assert_eq!(decode(b"0:").unwrap(), Value::Bytes(b""));
        assert_eq!(
            decode(b"i9223372036854775807e").unwrap(),
            Value::Integer(i64::MAX)
        );
    }

    #[test]
    fn rejects_non_canonical_integers() {
        for bad in [
            &b"i-0e"[..],
            b"i03e",
            b"ie",
            b"i-e",
            b"i1x2e",
            b"i9223372036854775808e",
            b"i12",
        ] {
            assert!(decode(bad).is_err(), "{:?}", bad.escape_ascii().to_string());
        }
    }

    #[test]
    fn rejects_bad_lengths() {
        assert!(matches!(
            decode(b"5:abc"),
            Err(DecodeError::InvalidLength(0))
        ));
        assert!(matches!(
            decode(b"01:a"),
            Err(DecodeError::InvalidLength(0))
        ));
        assert!(decode(b"99999999999999999999999:a").is_err());
        assert!(decode(b"3").is_err());
    }

    #[test]
    fn decodes_nested_and_keeps_raw_dict_span() {
        let input = b"d4:infod4:name3:abc6:lengthi3ee4:listli1e1:xee";
        let value = decode(input).unwrap();
        let root = value.as_dict().unwrap();
        let info = root.get(b"info").unwrap().as_dict().unwrap();
        assert_eq!(info.raw(), b"d4:name3:abc6:lengthi3ee");
        assert_eq!(info.get(b"name").unwrap().as_str(), Some("abc"));
        assert_eq!(root.get(b"list").unwrap().as_list().unwrap().len(), 2);
        assert_eq!(root.raw(), input);
    }

    #[test]
    fn rejects_duplicate_keys_and_non_string_keys() {
        assert!(matches!(
            decode(b"d1:ai1e1:ai2ee"),
            Err(DecodeError::DuplicateKey(_))
        ));
        assert!(matches!(
            decode(b"di1ei2ee"),
            Err(DecodeError::UnexpectedByte { .. })
        ));
    }

    #[test]
    fn accepts_unsorted_keys() {
        assert!(decode(b"d1:bi1e1:ai2ee").is_ok());
    }

    #[test]
    fn bounds_nesting_depth() {
        let mut ok = vec![b'l'; MAX_DEPTH];
        ok.extend(std::iter::repeat_n(b'e', MAX_DEPTH));
        assert!(decode(&ok).is_ok());

        let mut bomb = vec![b'l'; 100_000];
        bomb.extend(std::iter::repeat_n(b'e', 100_000));
        assert_eq!(decode(&bomb), Err(DecodeError::TooDeep));
        let dict_bomb = b"d1:a".repeat(1000);
        assert!(decode(&dict_bomb).is_err());
    }

    #[test]
    fn bounds_the_number_of_values() {
        // A flat list of empty lists: two input bytes per value.
        let mut bomb = b"l".to_vec();
        bomb.extend(b"le".repeat(MAX_TOKENS));
        bomb.push(b'e');
        assert_eq!(decode(&bomb), Err(DecodeError::TooManyValues));
        // Just under the cap: fine (the outer list is a token too).
        let mut ok = b"l".to_vec();
        ok.extend(b"le".repeat(MAX_TOKENS - 1));
        ok.push(b'e');
        assert_eq!(
            decode(&ok).unwrap().as_list().unwrap().len(),
            MAX_TOKENS - 1
        );
        // Dictionary keys count as well.
        let mut keys = b"d".to_vec();
        for i in 0..MAX_TOKENS / 2 {
            let key = format!("{i:08}");
            keys.extend(format!("{}:{key}i0e", key.len()).as_bytes());
        }
        keys.push(b'e');
        assert_eq!(decode(&keys), Err(DecodeError::TooManyValues));
    }

    #[test]
    fn values_are_three_words() {
        assert!(std::mem::size_of::<Value<'_>>() <= 3 * std::mem::size_of::<usize>());
    }

    #[test]
    fn trailing_data() {
        assert_eq!(decode(b"i1ei2e"), Err(DecodeError::TrailingData(3)));
        let (value, used) = decode_prefix(b"d1:ai1ee\n").unwrap();
        assert_eq!(used, 8);
        assert!(value.as_dict().is_some());
    }

    #[test]
    fn truncated_inputs_never_panic() {
        let input = b"d8:announce31:http://tracker.example/announce4:infod6:lengthi10e4:name1:a12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee";
        assert!(decode(input).is_ok());
        for len in 0..input.len() {
            assert!(decode(&input[..len]).is_err());
        }
    }

    fn random_value<'a>(rng: &mut StdRng, pool: &'a [u8], depth: usize) -> Value<'a> {
        match rng.random_range(0..if depth > 3 { 2 } else { 4 }) {
            0 => Value::Integer(rng.random::<i64>() >> rng.random_range(0..63)),
            1 => {
                let start = rng.random_range(0..pool.len());
                let len = rng.random_range(0..=(pool.len() - start).min(40));
                Value::Bytes(&pool[start..start + len])
            }
            2 => Value::list(
                (0..rng.random_range(0..5))
                    .map(|_| random_value(rng, pool, depth + 1))
                    .collect(),
            ),
            _ => {
                let entries = (0..rng.random_range(0..5))
                    .map(|_| {
                        let start = rng.random_range(0..pool.len() - 8);
                        let len = rng.random_range(0..8);
                        (
                            &pool[start..start + len],
                            random_value(rng, pool, depth + 1),
                        )
                    })
                    .collect();
                Value::dict(entries)
            }
        }
    }

    #[test]
    fn property_encode_decode_round_trip() {
        let mut rng = StdRng::seed_from_u64(0x00b3_c0de);
        let pool: Vec<u8> = (0..=255_u8).cycle().take(1024).collect();
        for _ in 0..2_000 {
            let value = random_value(&mut rng, &pool, 0);
            let encoded = value.encode();
            let decoded = decode(&encoded).unwrap();
            assert_eq!(decoded, value);
            assert_eq!(decoded.encode(), encoded);
        }
    }

    #[test]
    fn property_random_garbage_never_panics() {
        let mut rng = StdRng::seed_from_u64(7);
        let alphabet = b"idle0123456789:-ab";
        for _ in 0..20_000 {
            let len = rng.random_range(0..64);
            let input: Vec<u8> = (0..len)
                .map(|_| alphabet[rng.random_range(0..alphabet.len())])
                .collect();
            let _ = decode(&input);
        }
    }
}
