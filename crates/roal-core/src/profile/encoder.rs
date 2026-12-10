//! The profile URL encoder: which bytes are left alone and the case of `%XX` escapes.

use std::fmt;

use super::pattern::{self, PatternError};

/// Case of the hexadecimal digits of percent escapes (and of generated keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Casing {
    /// `%AB`
    Upper,
    /// `%ab`
    Lower,
    /// Unchanged.
    None,
}

impl Casing {
    /// Applies the casing to ASCII letters in place (non-ASCII bytes are never touched).
    pub(crate) fn apply(self, bytes: &mut [u8]) {
        match self {
            Self::Upper => bytes.make_ascii_uppercase(),
            Self::Lower => bytes.make_ascii_lowercase(),
            Self::None => {}
        }
    }
}

/// Percent-encodes byte strings the way the emulated client does.
///
/// A byte is copied verbatim when its ISO-8859-1 character matches the profile's
/// `encodingExclusionPattern` (as a whole-string match, like Java's `Pattern.matches`); otherwise
/// it becomes `%xx`, with hex digits in `encodedHexCase` (JOAL formats lowercase, then applies the
/// casing, so `none` means lowercase). The decision is precomputed into a 256-entry table.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct UrlEncoder {
    keep: [bool; 256],
    hex: &'static [u8; 16],
}

impl fmt::Debug for UrlEncoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kept = self.keep.iter().filter(|k| **k).count();
        f.debug_struct("UrlEncoder")
            .field("kept_bytes", &kept)
            .field("upper", &(self.hex[10] == b'A'))
            .finish()
    }
}

impl UrlEncoder {
    pub(crate) fn new(exclusion_pattern: &str, casing: Casing) -> Result<Self, PatternError> {
        let hir = pattern::parse(exclusion_pattern)?;
        let mut keep = [false; 256];
        for (byte, slot) in (0_u8..=255).zip(keep.iter_mut()) {
            *slot = pattern::matches_single_char(&hir, char::from(byte));
        }
        let hex = match casing {
            Casing::Upper => b"0123456789ABCDEF",
            Casing::Lower | Casing::None => b"0123456789abcdef",
        };
        Ok(Self { keep, hex })
    }

    /// Whether `byte` is emitted verbatim.
    pub(crate) fn keeps(&self, byte: u8) -> bool {
        self.keep[usize::from(byte)]
    }

    /// Appends the encoding of `bytes` to `out`.
    pub(crate) fn encode_into(&self, bytes: &[u8], out: &mut String) {
        out.reserve(bytes.len() * 3);
        for &b in bytes {
            // Controls, space and non-ASCII bytes can never appear raw on a request line.
            if self.keeps(b) && b.is_ascii_graphic() {
                out.push(char::from(b));
            } else {
                out.push('%');
                out.push(char::from(self.hex[usize::from(b >> 4)]));
                out.push(char::from(self.hex[usize::from(b & 0x0f)]));
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn encode(&self, bytes: &[u8]) -> String {
        let mut out = String::new();
        self.encode_into(bytes, &mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from JOAL's UrlEncoderTest.
    #[test]
    fn encodes_every_byte_when_nothing_is_excluded() {
        let encoder = UrlEncoder::new("", Casing::None).unwrap();
        for (byte, expected) in [
            (0x00, "%00"),
            (0x01, "%01"),
            (0x10, "%10"),
            (0x1e, "%1e"),
            (0x32, "%32"),
            (0x7a, "%7a"),
            (0xff, "%ff"),
        ] {
            assert_eq!(encoder.encode(&[byte]), expected);
        }
    }

    #[test]
    fn dot_star_excludes_everything_printable() {
        let encoder = UrlEncoder::new(".*", Casing::None).unwrap();
        assert_eq!(encoder.encode(&[0x32, 0x6e, 0x7a]), "2nz");
    }

    #[test]
    fn excluded_chars_are_kept_and_never_recased() {
        let encoder = UrlEncoder::new("[a-zA-Z0-9]", Casing::Upper).unwrap();
        assert_eq!(encoder.encode(b"yY"), "yY");
        assert_eq!(encoder.encode(&[0xae]), "%AE");
        assert_eq!(
            encoder.encode(&[0x00, 0x10, 0x1e, 0x32, 0x7a, 0xff]),
            "%00%10%1E2z%FF"
        );
    }

    #[test]
    fn encodes_mixed_strings() {
        let lower = UrlEncoder::new("[a-zA-Z0-9]", Casing::Lower).unwrap();
        assert_eq!(lower.encode(&[b'a', 0x11, b'q', 0xf3]), "a%11q%f3");
        let upper = UrlEncoder::new("", Casing::Upper).unwrap();
        assert_eq!(upper.encode(&[0xa2, 0x11, 0xf3]), "%A2%11%F3");
    }

    #[test]
    fn latin1_high_bytes_are_never_emitted_raw() {
        // `.` matches U+00E9 in Java too, but a raw 0xE9 byte is not valid in a request line.
        let encoder = UrlEncoder::new(".*", Casing::Lower).unwrap();
        assert_eq!(encoder.encode(&[0xe9, b' ', 0x01]), "%e9%20%01");
    }
}
