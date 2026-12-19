//! `state.json`: engine memory across restarts, kept out of the JOAL-compatible `config.json`.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::write_atomically;
use crate::error::{Error, Result};
use crate::types::InfoHash;

/// Not read yet: tells a later version which format it finds.
const VERSION: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    /// Reused across starts, as real clients keep one listening port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) peer_port: Option<u16>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) paused: BTreeSet<InfoHash>,
    /// Keys written by other versions, preserved.
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

impl State {
    /// A missing or malformed file is an empty state.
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

    pub(crate) fn save(&self, path: &Path) -> Result<()> {
        let mut state = self.clone();
        state.extra.insert("version".to_owned(), VERSION.into());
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
        assert_eq!(State::load(&path).peer_port, state.peer_port);

        std::fs::write(&path, r#"{"version":7,"peerPort":50000,"future":{"x":1}}"#).unwrap();
        let mut state = State::load(&path);
        assert_eq!(state.peer_port, Some(50000));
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
