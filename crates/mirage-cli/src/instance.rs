//! The running instance of a data directory: the discovery file (`instance.json`) other commands
//! use to reach its control endpoint.
//!
//! Whether an instance is running is decided by the engine's own lock on the data directory
//! ([`mirage_core::InstanceLock`], taken by `Engine::spawn`): it is released by the kernel when
//! the process dies, so a stale `instance.json` left by a crash is recognised as such (nobody
//! holds the lock) and replaced or ignored.

use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use mirage_core::{DataDir, InstanceLock, Timestamp};
use serde::{Deserialize, Serialize};

/// Contents of `<data-dir>/instance.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InstanceInfo {
    /// Process id of `mirage run`.
    pub(crate) pid: u32,
    /// Base URL of the server (UI root, ends with `/`); the API is under `api/v1/`.
    pub(crate) url: String,
    /// API token.
    pub(crate) token: String,
    /// When the instance started.
    pub(crate) started_at: Timestamp,
    /// Mirage version of the instance.
    pub(crate) version: String,
    /// Whether the web UI is served at `url`.
    pub(crate) web_ui: bool,
}

/// The `instance.json` of this process, removed when dropped.
///
/// Publish it only while this process's engine holds the data directory's lock.
#[derive(Debug)]
pub(crate) struct InstanceFile {
    path: PathBuf,
    info: InstanceInfo,
}

impl InstanceFile {
    /// Writes `instance.json` atomically (owner-only permissions where supported), replacing a
    /// stale one.
    pub(crate) fn publish(data_dir: &DataDir, info: InstanceInfo) -> anyhow::Result<Self> {
        let path = data_dir.instance_file();
        let mut json = serde_json::to_vec_pretty(&info)?;
        json.push(b'\n');
        let tmp = path.with_file_name(".instance.json.tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options
            .open(&tmp)
            .with_context(|| format!("cannot create {}", tmp.display()))?;
        file.write_all(&json)
            .and_then(|()| file.sync_all())
            .with_context(|| format!("cannot write {}", tmp.display()))?;
        drop(file);
        std::fs::rename(&tmp, &path).with_context(|| {
            let _ = std::fs::remove_file(&tmp);
            format!("cannot write {}", path.display())
        })?;
        Ok(Self { path, info })
    }
}

impl Drop for InstanceFile {
    fn drop(&mut self) {
        // The engine may already have released the data directory, and a new instance may have
        // published its own file since: only remove ours.
        if read_file(&self.path).as_ref() != Some(&self.info) {
            return;
        }
        if let Err(error) = std::fs::remove_file(&self.path) {
            tracing::warn!(%error, "cannot remove {}", self.path.display());
        }
    }
}

/// Reads `instance.json`, if present and well-formed.
pub(crate) fn read(data_dir: &DataDir) -> Option<InstanceInfo> {
    read_file(&data_dir.instance_file())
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

/// Whether an engine currently holds the lock of `data_dir`.
pub(crate) fn is_running(data_dir: &DataDir) -> bool {
    match data_dir.is_locked() {
        Ok(locked) => locked,
        // Cannot tell (e.g. read-only directory): assume the file speaks the truth.
        Err(_) => data_dir.instance_file().exists(),
    }
}

/// Removes a stale `instance.json` (only while no engine holds the lock: taking it for the
/// duration of the removal keeps an instance from starting meanwhile).
pub(crate) fn remove_stale(data_dir: &DataDir) {
    if let Ok(_lock) = InstanceLock::try_acquire(data_dir) {
        remove_stale_file(data_dir);
    }
}

/// Removes `instance.json` unconditionally: for the holder of the lock, to whom any existing
/// file is stale.
pub(crate) fn remove_stale_file(data_dir: &DataDir) {
    match std::fs::remove_file(data_dir.instance_file()) {
        Ok(()) => tracing::info!("removed a stale instance.json (the instance is gone)"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(%error, "cannot remove the stale instance.json"),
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
    fn instance_file_follows_the_engine_lock() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        assert!(!is_running(&data));
        let lock = InstanceLock::try_acquire(&data).unwrap();
        assert!(is_running(&data));
        let file = InstanceFile::publish(&data, info()).unwrap();
        assert_eq!(read(&data), Some(info()));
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
        // A running instance's file is never taken for a stale one.
        remove_stale(&data);
        assert_eq!(read(&data), Some(info()));
        drop(file);
        assert_eq!(read(&data), None);
        drop(lock);
        assert!(!is_running(&data));
    }

    #[test]
    fn only_our_own_file_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        let ours = InstanceFile::publish(&data, info()).unwrap();
        // Another instance took over the directory and published its own file.
        let theirs = InstanceInfo { pid: 43, ..info() };
        std::fs::write(data.instance_file(), serde_json::to_vec(&theirs).unwrap()).unwrap();
        drop(ours);
        assert_eq!(read(&data), Some(theirs));
    }

    #[test]
    fn stale_files_are_detected_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        std::fs::write(data.instance_file(), serde_json::to_vec(&info()).unwrap()).unwrap();
        assert!(!is_running(&data));
        remove_stale(&data);
        assert!(!data.instance_file().exists());
    }
}
