//! Failures with a meaning for the exit status, and the final error report.

use std::fmt;

use hyper::StatusCode;
use roal_core::ErrorCode;
use roal_core::Escaped;

use crate::client::ClientError;
use crate::output::{self, Painter, style};

/// Exit status of a failure (see `roal --help`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Anything unexpected: 1.
    Failure,
    /// Invalid arguments or input: 2.
    Usage,
    /// No running instance, or unreachable: 3.
    NotRunning,
    /// Another instance holds the data directory: 4.
    AlreadyRunning,
}

impl Kind {
    pub(crate) fn exit_code(self) -> u8 {
        match self {
            Self::Failure => 1,
            Self::Usage => 2,
            Self::NotRunning => 3,
            Self::AlreadyRunning => 4,
        }
    }
}

/// An error raised by the CLI itself, with an optional hint for the user.
#[derive(Debug)]
pub(crate) struct Failure {
    kind: Kind,
    message: String,
    hint: Option<String>,
}

impl Failure {
    pub(crate) fn new(kind: Kind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            hint: None,
        }
    }

    pub(crate) fn usage(message: impl Into<String>) -> Self {
        Self::new(Kind::Usage, message)
    }

    pub(crate) fn not_running(message: impl Into<String>) -> Self {
        Self::new(Kind::NotRunning, message)
    }

    #[must_use]
    pub(crate) fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

/// The exit status for an error chain.
pub(crate) fn kind_of(error: &anyhow::Error) -> Kind {
    for cause in error.chain() {
        if let Some(failure) = cause.downcast_ref::<Failure>() {
            return failure.kind;
        }
        if let Some(client) = cause.downcast_ref::<ClientError>() {
            return match client {
                ClientError::Unreachable { .. } => Kind::NotRunning,
                ClientError::InvalidUrl { .. } => Kind::Usage,
                ClientError::Api { status, .. } => match *status {
                    StatusCode::BAD_REQUEST
                    | StatusCode::NOT_FOUND
                    | StatusCode::CONFLICT
                    | StatusCode::PAYLOAD_TOO_LARGE => Kind::Usage,
                    _ => Kind::Failure,
                },
                ClientError::Protocol(_) => Kind::Failure,
            };
        }
        if let Some(core) = cause.downcast_ref::<roal_core::Error>() {
            return match core.code() {
                ErrorCode::InvalidConfig
                | ErrorCode::InvalidTorrent
                | ErrorCode::NotFound
                | ErrorCode::Conflict
                | ErrorCode::PayloadTooLarge => Kind::Usage,
                ErrorCode::Internal => Kind::Failure,
            };
        }
    }
    Kind::Failure
}

/// Prints `error: ...`, its causes and the hint (if any) on stderr.
pub(crate) fn report(error: &anyhow::Error, painter: Painter) {
    // Messages may embed untrusted text (torrent names, server messages, file names): escape
    // control characters so that they cannot drive the terminal.
    output::eprintln(&format!(
        "{} {}",
        painter.paint("error:", style::ERROR),
        Escaped(&error.to_string())
    ));
    let mut hint = None;
    for (parent, cause) in error.chain().zip(error.chain().skip(1)) {
        // Messages that embed their source already (`a: b`) would print it twice.
        let cause = cause.to_string();
        if !parent.to_string().contains(&cause) {
            output::eprintln(&format!(
                "  {} {}",
                painter.paint("caused by:", style::DIM),
                Escaped(&cause)
            ));
        }
    }
    for cause in error.chain() {
        if let Some(failure) = cause.downcast_ref::<Failure>() {
            hint = failure.hint.as_deref();
            break;
        }
        if let Some(ClientError::Api { status, .. }) = cause.downcast_ref::<ClientError>() {
            hint = match *status {
                StatusCode::UNAUTHORIZED => {
                    Some("check the token (--token, --token-file or ROAL_TOKEN)")
                }
                StatusCode::TOO_MANY_REQUESTS => Some(
                    "too many wrong tokens were sent from this address; check the token and retry in a minute",
                ),
                _ => None,
            };
            break;
        }
    }
    if let Some(hint) = hint {
        output::eprintln(&format!("  {} {hint}", painter.paint("hint:", style::HINT)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context as _;

    #[test]
    fn exit_codes_follow_the_error_chain() {
        let usage = anyhow::Error::new(Failure::usage("bad")).context("while doing x");
        assert_eq!(kind_of(&usage).exit_code(), 2);
        let core: anyhow::Result<()> = Err(roal_core::Error::InvalidConfig("x".into()).into());
        assert_eq!(kind_of(&core.context("saving").unwrap_err()), Kind::Usage);
        let unreachable = anyhow::Error::new(ClientError::Unreachable {
            url: "u".into(),
            source: std::io::Error::other("refused"),
        });
        assert_eq!(kind_of(&unreachable).exit_code(), 3);
        let api = |status| {
            anyhow::Error::new(ClientError::Api {
                status,
                message: "m".into(),
            })
        };
        assert_eq!(kind_of(&api(StatusCode::CONFLICT)), Kind::Usage);
        assert_eq!(kind_of(&api(StatusCode::UNAUTHORIZED)), Kind::Failure);
        assert_eq!(
            kind_of(&api(StatusCode::SERVICE_UNAVAILABLE)),
            Kind::Failure
        );
        assert_eq!(kind_of(&anyhow::anyhow!("boom")).exit_code(), 1);
        assert_eq!(Kind::AlreadyRunning.exit_code(), 4);
    }
}
