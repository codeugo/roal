//! `<data-dir>/state.json`: what the engine must remember across restarts that is not user
//! configuration (so it stays out of the JOAL-compatible `config.json`).
//!
//! ```json
//! { "version": 1, "peerPort": 51234, "paused": ["c12fe1c06bba254a9dc9f519b335aa7c1367a88a"] }
//! ```
//!
//! The file is optional and advisory: a missing or unreadable file is an empty state, and keys
//! unknown to this version are preserved when it is rewritten. It belongs to the engine holding
//! the data directory's lock; without an engine, it is only changed under that lock.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::write_atomically;
use crate::error::{Error, Result};
use crate::types::InfoHash;

/// Current format version.
const VERSION: u32 = 1;

/// Contents of `state.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    /// Format version of the file.
    #[serde(default = "current_version")]
    pub(crate) version: u32,
    /// The peer port chosen on the first start, reused by later starts (real clients keep one
    /// listening port).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) peer_port: Option<u16>,
    /// The torrents paused by the user, never picked for seeding until resumed. Only torrents of
    /// the list are kept: an entry goes when its torrent leaves the list.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) paused: BTreeSet<InfoHash>,
    /// Keys written by other versions, kept as they are.
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

const fn current_version() -> u32 {
    VERSION
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: VERSION,
            peer_port: None,
            paused: BTreeSet::new(),
            extra: serde_json::Map::new(),
        }
    }
}

impl State {
    /// Reads `path`; a missing or malformed file is an empty state (logged, never fatal).
    pub(crate) fn load(path: &Path) -> Self {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(error) => {
                tracing::warn!(%error, "cannot read {}; starting from an empty state", path.display());
                return Self::default();
            }
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(state) => state,
            Err(error) => {
                tracing::warn!(%error, "ignoring malformed {}", path.display());
                Self::default()
            }
        }
    }

    /// Atomically writes `path` with the current format version.
    pub(crate) fn save(&self, path: &Path) -> Result<()> {
        let state = Self {
            version: VERSION,
            ..self.clone()
        };
        let mut json = serde_json::to_string_pretty(&state)
            .map_err(|e| Error::io("cannot serialize the engine state", e.into()))?;
        json.push('\n');
        write_atomically(path, json.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_preserves_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        assert_eq!(State::load(&path), State::default());

        let state = State {
            peer_port: Some(51234),
            ..State::default()
        };
        state.save(&path).unwrap();
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(json, serde_json::json!({"version": 1, "peerPort": 51234}));
        assert_eq!(State::load(&path), state);

        std::fs::write(&path, r#"{"version":7,"peerPort":50000,"future":{"x":1}}"#).unwrap();
        let mut state = State::load(&path);
        assert_eq!((state.version, state.peer_port), (7, Some(50000)));
        state.peer_port = Some(50001);
        state.save(&path).unwrap();
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"version": 1, "peerPort": 50001, "future": {"x": 1}})
        );

        let hash: InfoHash = "c12fe1c06bba254a9dc9f519b335aa7c1367a88a".parse().unwrap();
        state.paused.insert(hash);
        state.save(&path).unwrap();
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(json["paused"], serde_json::json!([hash.to_string()]));
        assert_eq!(State::load(&path).paused, BTreeSet::from([hash]));

        for garbage in [
            "not json",
            r#"{"peerPort":0.5}"#,
            "[]",
            r#"{"paused":["x"]}"#,
        ] {
            std::fs::write(&path, garbage).unwrap();
            assert_eq!(State::load(&path), State::default(), "{garbage}");
        }
    }
}
