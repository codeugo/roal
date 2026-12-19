//! Untrusted text on its way to terminals, logs and the UI: tracker messages, torrent names.
//!
//! Control characters (C0, DEL, C1) can move the cursor, rewrite earlier lines or change a
//! terminal's settings, and Unicode bidirectional formatting characters can make text read
//! differently than it is. Tracker messages are cleaned where they enter the engine
//! ([`clean_remote_text`]); torrent names are kept as they are in the model and escaped where they
//! are printed or logged ([`Escaped`]).

use std::borrow::Cow;
use std::fmt;

/// Longest remote message kept by [`clean_remote_text`], in bytes (plus an ellipsis).
pub(crate) const MAX_REMOTE_TEXT_LEN: usize = 300;

/// Whether `c` is a control character (C0, DEL, C1) or a Unicode bidirectional formatting or
/// line/paragraph separator character.
pub(crate) fn is_unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{2028}'
                | '\u{2029}'
        )
}

/// Displays a string with every [unsafe character](is_unsafe_char) escaped as `\u{…}`.
#[derive(Debug, Clone, Copy)]
pub struct Escaped<'a>(pub &'a str);

impl fmt::Display for Escaped<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut rest = self.0;
        while let Some(index) = rest.find(is_unsafe_char) {
            f.write_str(&rest[..index])?;
            let mut chars = rest[index..].chars();
            if let Some(c) = chars.next() {
                write!(f, "\\u{{{:x}}}", u32::from(c))?;
            }
            rest = chars.as_str();
        }
        f.write_str(rest)
    }
}

/// `text` with every [unsafe character](is_unsafe_char) escaped as `\u{…}` (borrowed when there
/// is none).
pub fn escape(text: &str) -> Cow<'_, str> {
    if text.contains(is_unsafe_char) {
        Cow::Owned(Escaped(text).to_string())
    } else {
        Cow::Borrowed(text)
    }
}

/// Text supplied by a remote party (a tracker's failure reason or warning, a proxy's refusal),
/// made fit for display anywhere: unsafe characters become spaces, runs of whitespace one space,
/// and the result is trimmed and cut to [`MAX_REMOTE_TEXT_LEN`] bytes (`…` added when cut).
pub(crate) fn clean_remote_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(MAX_REMOTE_TEXT_LEN + 4));
    let mut pending_space = false;
    for c in text.chars() {
        if c.is_whitespace() || is_unsafe_char(c) {
            pending_space = !out.is_empty();
            continue;
        }
        if out.len() + c.len_utf8() + usize::from(pending_space) > MAX_REMOTE_TEXT_LEN {
            out.push('…');
            return out;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(c);
    }
    out
}

/// [`clean_remote_text`] for raw bytes (decoded as UTF-8, invalid sequences replaced).
pub(crate) fn clean_remote_bytes(bytes: &[u8]) -> String {
    clean_remote_text(&String::from_utf8_lossy(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_controls_and_bidi_characters() {
        assert_eq!(escape("plain name.iso"), "plain name.iso");
        assert!(matches!(escape("plain"), Cow::Borrowed(_)));
        assert_eq!(
            escape("evil\x1b]0;pwned\x07\r\nname"),
            "evil\\u{1b}]0;pwned\\u{7}\\u{d}\\u{a}name"
        );
        assert_eq!(escape("\u{202e}gpj.exe"), "\\u{202e}gpj.exe");
        assert_eq!(escape("c1\u{9b}31m"), "c1\\u{9b}31m");
        assert_eq!(escape("日本語 é"), "日本語 é");
        assert_eq!(Escaped("a\tb").to_string(), "a\\u{9}b");
    }

    #[test]
    fn cleans_remote_text() {
        assert_eq!(
            clean_remote_text("unregistered torrent"),
            "unregistered torrent"
        );
        assert_eq!(
            clean_remote_text("  bad\x1b[2J\r\n\x1b]8;;http://x\x07passkey \u{202e} "),
            "bad [2J ]8;;http://x passkey"
        );
        assert_eq!(clean_remote_bytes(b"\xffok\0\0"), "\u{fffd}ok");
        let long = clean_remote_text(&"é".repeat(400));
        assert!(long.len() <= MAX_REMOTE_TEXT_LEN + '…'.len_utf8());
        assert!(long.ends_with('…'));
        assert_eq!(clean_remote_text("\x1b\x1b"), "");
    }
}
