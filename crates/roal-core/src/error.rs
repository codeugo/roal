use std::fmt;

use crate::metainfo::MetainfoError;
use crate::profile::ProfileError;

/// Convenient alias for `Result<T, roal_core::Error>`.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong in `roal-core`.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The configuration is malformed or violates a validation rule.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    /// A `.torrent` file could not be parsed or failed validation.
    #[error("invalid torrent: {0}")]
    InvalidTorrent(#[from] MetainfoError),

    /// The configured client profile does not exist.
    #[error("client profile `{name}` not found")]
    ClientNotFound {
        /// File name of the requested profile.
        name: String,
    },

    /// A client profile was found but is not a valid emulation profile.
    #[error("invalid client profile `{name}`: {source}")]
    InvalidProfile {
        /// File name of the profile.
        name: String,
        /// What is wrong with it.
        #[source]
        source: ProfileError,
    },

    /// The requested entity does not exist.
    #[error("{0} not found")]
    NotFound(String),

    /// The operation conflicts with the current state.
    #[error("{0}")]
    Conflict(String),

    /// An input exceeds a hard size limit.
    #[error("payload of {size} bytes exceeds the limit of {limit} bytes")]
    PayloadTooLarge {
        /// Size of the rejected input, in bytes.
        size: usize,
        /// Maximum accepted size, in bytes.
        limit: usize,
    },

    /// A filesystem or network I/O error.
    #[error("{context}: {source}")]
    Io {
        /// What was being done when the error happened.
        context: String,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// The engine actor is no longer running.
    #[error("the engine is not running")]
    EngineStopped,
}

impl Error {
    /// The stable, machine-readable code of this error.
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::InvalidConfig(_) | Self::ClientNotFound { .. } | Self::InvalidProfile { .. } => {
                ErrorCode::InvalidConfig
            }
            Self::InvalidTorrent(_) => ErrorCode::InvalidTorrent,
            Self::NotFound(_) => ErrorCode::NotFound,
            Self::Conflict(_) => ErrorCode::Conflict,
            Self::PayloadTooLarge { .. } => ErrorCode::PayloadTooLarge,
            Self::Io { .. } | Self::EngineStopped => ErrorCode::Internal,
        }
    }

    pub(crate) fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

/// Stable machine-readable error categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// `invalid_config`.
    InvalidConfig,
    /// `invalid_torrent`.
    InvalidTorrent,
    /// `not_found`.
    NotFound,
    /// `conflict`.
    Conflict,
    /// `payload_too_large`.
    PayloadTooLarge,
    /// `internal`: I/O, engine not running, anything else.
    Internal,
}

impl ErrorCode {
    /// The `snake_case` wire representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidConfig => "invalid_config",
            Self::InvalidTorrent => "invalid_torrent",
            Self::NotFound => "not_found",
            Self::Conflict => "conflict",
            Self::PayloadTooLarge => "payload_too_large",
            Self::Internal => "internal",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        assert_eq!(
            Error::InvalidConfig("x".into()).code().as_str(),
            "invalid_config"
        );
        assert_eq!(
            Error::ClientNotFound { name: "a".into() }.code(),
            ErrorCode::InvalidConfig
        );
        assert_eq!(
            Error::NotFound("torrent".into()).code().as_str(),
            "not_found"
        );
        assert_eq!(Error::Conflict("dup".into()).code().as_str(), "conflict");
        assert_eq!(
            Error::PayloadTooLarge { size: 2, limit: 1 }.code().as_str(),
            "payload_too_large"
        );
        assert_eq!(Error::EngineStopped.code().as_str(), "internal");
        assert_eq!(ErrorCode::InvalidTorrent.to_string(), "invalid_torrent");
    }
}
