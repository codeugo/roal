//! Whether an instance runs on a data directory, and the tidying of a stale `instance.json` (the
//! file itself is [`roal_core::InstanceInfo`] / [`roal_core::InstanceFile`]).
//!
//! Whether an instance is running is decided by the engine's own lock on the data directory
//! ([`roal_core::InstanceLock`], taken by `EngineHandle::spawn`): it is released by the kernel
//! when the process dies, so a stale `instance.json` left by a crash is recognised as such
//! (nobody holds the lock) and replaced or ignored.

use roal_core::{DataDir, InstanceFile, InstanceLock};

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
        InstanceFile::remove_stale(data_dir);
    }
}

#[cfg(test)]
mod tests {
    use roal_core::{InstanceInfo, Timestamp};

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
        // A running instance's file is never taken for a stale one.
        remove_stale(&data);
        assert_eq!(InstanceInfo::read(&data), Some(info()));
        drop(file);
        drop(lock);
        assert!(!is_running(&data));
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
