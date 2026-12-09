//! The rejection value of every IPC command: `{code, message}`, with the same codes as the HTTP
//! API (`invalid_config`, `invalid_torrent`, `not_found`, `conflict`, `payload_too_large`,
//! `internal`). The web UI's `ApiError.from` reads exactly this shape.

use std::fmt;

use mirage_core::ErrorCode;
use serde::Serialize;

/// A failed IPC command, serialized as `{"code": "...", "message": "..."}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct CommandError {
    code: &'static str,
    message: String,
}

impl CommandError {
    /// An error with one of the contract's codes.
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code: code.as_str(),
            message: message.into(),
        }
    }

    /// An `internal` error.
    pub(crate) fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    /// The machine-readable code.
    pub(crate) fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable message.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<mirage_core::Error> for CommandError {
    fn from(error: mirage_core::Error) -> Self {
        Self::new(error.code(), error.to_string())
    }
}

impl From<tauri::Error> for CommandError {
    fn from(error: tauri::Error) -> Self {
        Self::internal(error.to_string())
    }
}

/// Result type of the IPC commands.
pub(crate) type CommandResult<T> = Result<T, CommandError>;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn serializes_as_code_and_message() {
        let error = CommandError::new(ErrorCode::NotFound, "torrent abc not found");
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            json!({ "code": "not_found", "message": "torrent abc not found" })
        );
        assert_eq!(error.to_string(), "torrent abc not found");
    }

    #[test]
    fn core_errors_keep_their_code() {
        let cases = [
            (
                mirage_core::Error::InvalidConfig("bad".into()),
                "invalid_config",
            ),
            (
                mirage_core::Error::ClientNotFound {
                    name: "x.client".into(),
                },
                "invalid_config",
            ),
            (mirage_core::Error::NotFound("torrent".into()), "not_found"),
            (mirage_core::Error::Conflict("duplicate".into()), "conflict"),
            (
                mirage_core::Error::PayloadTooLarge { size: 2, limit: 1 },
                "payload_too_large",
            ),
            (mirage_core::Error::EngineStopped, "internal"),
        ];
        for (error, code) in cases {
            let message = error.to_string();
            let mapped = CommandError::from(error);
            assert_eq!(mapped.code(), code);
            assert_eq!(mapped.message(), message);
        }
    }

    #[test]
    fn invalid_torrents_map_to_invalid_torrent() {
        let error = mirage_core::Metainfo::from_bytes(b"not bencode").unwrap_err();
        let mapped = CommandError::from(mirage_core::Error::from(error));
        assert_eq!(mapped.code(), "invalid_torrent");
    }

    #[test]
    fn internal_errors() {
        assert_eq!(CommandError::internal("boom").code(), "internal");
        let tauri_error = tauri::Error::WindowNotFound;
        assert_eq!(CommandError::from(tauri_error).code(), "internal");
    }
}
