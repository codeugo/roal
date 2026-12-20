//! Liveness comes from the engine's lock, which the kernel releases on a crash.

use roal_core::{DataDir, InstanceFile, InstanceLock};

pub(crate) fn is_running(data_dir: &DataDir) -> bool {
    match data_dir.is_locked() {
        Ok(locked) => locked,
        // Cannot tell (e.g. read-only directory): assume the file speaks the truth.
        Err(_) => data_dir.instance_file().exists(),
    }
}

/// Holds the lock while removing, so no instance starts meanwhile; without a file, creates nothing.
pub(crate) fn remove_stale(data_dir: &DataDir) {
    if data_dir.instance_file().exists()
        && let Ok(_lock) = InstanceLock::try_acquire(data_dir)
    {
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
