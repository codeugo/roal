//! Bencoded HTTP announce responses.

use super::{AnnounceResponse, TrackerError};
use crate::bencode::{self, Value};
use crate::text::clean_remote_bytes;

/// Parses an HTTP tracker response body.
///
/// `failure reason` becomes [`TrackerError::Failure`]. `interval` is required unless
/// `require_interval` is false (answers to `stopped` often omit it). `complete`/`incomplete`
/// default to 0 like JOAL; peers are ignored (Mirage never connects to peers).
pub(crate) fn parse(body: &[u8], require_interval: bool) -> Result<AnnounceResponse, TrackerError> {
    let (value, _) = bencode::decode_prefix(body)
        .map_err(|e| TrackerError::InvalidResponse(format!("invalid bencode: {e}")))?;
    let dict = value
        .as_dict()
        .ok_or_else(|| TrackerError::InvalidResponse("response is not a dictionary".into()))?;
    if let Some(reason) = dict.get(b"failure reason") {
        let reason = reason
            .as_bytes()
            .map(clean_remote_bytes)
            .filter(|reason| !reason.is_empty())
            .unwrap_or_else(|| "unknown failure".into());
        return Err(TrackerError::Failure(reason));
    }
    let seconds = |key: &[u8]| -> Option<u32> {
        dict.get(key)
            .and_then(Value::as_integer)
            .map(|v| u32::try_from(v.max(0)).unwrap_or(u32::MAX))
    };
    let interval = match seconds(b"interval") {
        Some(interval) => interval,
        None if require_interval => {
            return Err(TrackerError::InvalidResponse(
                "response has no interval".into(),
            ));
        }
        None => 0,
    };
    Ok(AnnounceResponse {
        interval,
        min_interval: seconds(b"min interval"),
        complete: seconds(b"complete").unwrap_or(0),
        incomplete: seconds(b"incomplete").unwrap_or(0),
        warning: dict
            .get(b"warning message")
            .and_then(Value::as_bytes)
            .map(clean_remote_bytes)
            .filter(|warning| !warning.is_empty()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_regular_responses() {
        let r = parse(
            b"d8:completei12e10:incompletei3e8:intervali1800e12:min intervali60e5:peers0:e",
            true,
        )
        .unwrap();
        assert_eq!(
            r,
            AnnounceResponse {
                interval: 1800,
                min_interval: Some(60),
                complete: 12,
                incomplete: 3,
                warning: None
            }
        );
        let r = parse(b"d8:intervali900e15:warning message4:slowe\n", true).unwrap();
        assert_eq!(
            (r.complete, r.incomplete, r.warning.as_deref()),
            (0, 0, Some("slow"))
        );
    }

    #[test]
    fn failures_and_invalid_responses() {
        assert_eq!(
            parse(b"d14:failure reason12:unregisterede", true),
            Err(TrackerError::Failure("unregistered".into()))
        );
        assert!(matches!(
            parse(b"d5:peers0:e", true),
            Err(TrackerError::InvalidResponse(_))
        ));
        assert_eq!(parse(b"d5:peers0:e", false).unwrap().interval, 0);
        assert!(matches!(
            parse(b"<html>", true),
            Err(TrackerError::InvalidResponse(_))
        ));
        assert!(matches!(
            parse(b"li1ee", true),
            Err(TrackerError::InvalidResponse(_))
        ));
        assert_eq!(parse(b"d8:intervali-5ee", true).unwrap().interval, 0);
        assert_eq!(
            parse(b"d8:intervali99999999999ee", true).unwrap().interval,
            u32::MAX
        );
    }

    #[test]
    fn tracker_text_is_cleaned_and_bounded() {
        // Regression: tracker text reached terminals and logs raw (escape sequences included).
        let mut body = b"d14:failure reason".to_vec();
        let reason = format!("x\x1b]0;owned\x07\r\n\u{202e}{}", "é".repeat(400));
        body.extend(format!("{}:{reason}e", reason.len()).as_bytes());
        let Err(TrackerError::Failure(text)) = parse(&body, true) else {
            panic!("expected a failure");
        };
        assert!(text.starts_with("x ]0;owned é"), "{text}");
        assert!(!text.contains(crate::text::is_unsafe_char), "{text}");
        assert!(text.len() <= 304 && text.ends_with('…'));

        let r = parse(b"d8:intervali60e15:warning message6:a\x1b[2Jbe", true).unwrap();
        assert_eq!(r.warning.as_deref(), Some("a [2Jb"));
        assert_eq!(
            parse(b"d14:failure reason2:\x1b\x1be", true),
            Err(TrackerError::Failure("unknown failure".into()))
        );
    }
}
