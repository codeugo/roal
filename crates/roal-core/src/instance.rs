//! `instance.json`: how other commands reach a running `roal run`; trusted only under the lock.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::data_dir::DataDir;
use crate::error::{Error, Result};
use crate::files::write_private_atomically;
use crate::types::Timestamp;

/// Contents of `<data-dir>/instance.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceInfo {
    /// Process id of `roal run`.
    pub pid: u32,
    /// Base URL of the server, ending with `/`.
    pub url: String,
    /// API token.
    pub token: String,
    /// When the instance started.
    pub started_at: Timestamp,
    /// ROAL version of the instance.
    pub version: String,
    /// Whether the web UI is served at `url`.
    pub web_ui: bool,
}

impl InstanceInfo {
    /// Reads `instance.json`, if present and well-formed.
    pub fn read(data_dir: &DataDir) -> Option<Self> {
        read_file(&data_dir.instance_file())
    }
}

/// This process's `instance.json`, removed when dropped; publish only under the lock.
#[derive(Debug)]
pub struct InstanceFile {
    path: PathBuf,
    info: InstanceInfo,
}

impl InstanceFile {
    /// Writes `instance.json` atomically, replacing a stale one.
    ///
    /// # Panics
    ///
    /// Never: [`InstanceInfo`] always serializes to JSON.
    pub fn publish(data_dir: &DataDir, info: InstanceInfo) -> Result<Self> {
        let path = data_dir.instance_file();
        let mut json = serde_json::to_vec_pretty(&info).expect("InstanceInfo serializes to JSON");
        json.push(b'\n');
        write_private_atomically(&path, &json)
            .map_err(|e| Error::io(format!("cannot write {}", path.display()), e))?;
        Ok(Self { path, info })
    }

    /// Removes `instance.json`, which is stale for the lock holder.
    pub fn remove_stale(data_dir: &DataDir) {
        match std::fs::remove_file(data_dir.instance_file()) {
            Ok(()) => tracing::info!("removed a stale instance.json (the instance is gone)"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(%error, "cannot remove the stale instance.json"),
        }
    }
}

impl Drop for InstanceFile {
    fn drop(&mut self) {
        // A newer instance may have published its own file since: only remove ours.
        if read_file(&self.path).as_ref() != Some(&self.info) {
            return;
        }
        if let Err(error) = std::fs::remove_file(&self.path) {
            tracing::warn!(%error, "cannot remove {}", self.path.display());
        }
    }
}

fn read_file(path: &Path) -> Option<InstanceInfo> {
    let bytes = std::fs::read(path).ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(info) => Some(info),
        Err(error) => {
            tracing::warn!(%error, "ignoring malformed {}", path.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> InstanceInfo {
        InstanceInfo {
            pid: 42,
            url: "http://127.0.0.1:1234/".into(),
            token: "t".into(),
            started_at: Timestamp::from_unix_seconds(0),
            version: "0.1.0".into(),
            web_ui: false,
        }
    }

    #[test]
    fn published_file_is_read_back_and_removed_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        let file = InstanceFile::publish(&data, info()).unwrap();
        assert_eq!(InstanceInfo::read(&data), Some(info()));
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(data.instance_file()).unwrap()).unwrap();
        assert_eq!(json["startedAt"], "1970-01-01T00:00:00Z");
        assert_eq!(json["webUi"], false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(data.instance_file())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(file);
        assert_eq!(InstanceInfo::read(&data), None);
    }

    #[test]
    fn only_our_own_file_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        let ours = InstanceFile::publish(&data, info()).unwrap();
        let theirs = InstanceInfo { pid: 43, ..info() };
        std::fs::write(data.instance_file(), serde_json::to_vec(&theirs).unwrap()).unwrap();
        drop(ours);
        assert_eq!(InstanceInfo::read(&data), Some(theirs));
    }

    #[test]
    fn malformed_files_are_ignored_and_stale_ones_removed() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        std::fs::write(data.instance_file(), "garbage").unwrap();
        assert_eq!(InstanceInfo::read(&data), None);
        InstanceFile::remove_stale(&data);
        assert!(!data.instance_file().exists());
        InstanceFile::remove_stale(&data);
    }
}
