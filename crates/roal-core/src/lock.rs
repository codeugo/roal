//! One engine per data directory: an OS file lock, per open file, released by the kernel on exit.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::time::{Duration, Instant};

use crate::data_dir::DataDir;
use crate::error::{Error, Result};

/// Exclusive ownership of a data directory, released when dropped.
#[derive(Debug)]
pub struct InstanceLock {
    file: File,
}

impl InstanceLock {
    /// Takes the lock without waiting; [`Error::Conflict`] if another engine holds it.
    pub fn try_acquire(data_dir: &DataDir) -> Result<Self> {
        let file = open(data_dir)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { file }),
            Err(TryLockError::WouldBlock) => Err(conflict(data_dir)),
            Err(TryLockError::Error(e)) => Err(lock_error(data_dir, e)),
        }
    }

    /// Blocking; retries briefly so a momentary probe is not taken for an engine.
    pub fn acquire(data_dir: &DataDir) -> Result<Self> {
        let deadline = Instant::now() + ACQUIRE_PATIENCE;
        loop {
            match Self::try_acquire(data_dir) {
                Err(Error::Conflict(_)) if Instant::now() < deadline => {
                    std::thread::sleep(ACQUIRE_RETRY_INTERVAL);
                }
                outcome => return outcome,
            }
        }
    }
}

const ACQUIRE_PATIENCE: Duration = Duration::from_millis(400);
const ACQUIRE_RETRY_INTERVAL: Duration = Duration::from_millis(20);

fn open(data_dir: &DataDir) -> Result<File> {
    crate::files::create_private_dir_all(data_dir.root())
        .map_err(|e| Error::io(format!("cannot create {}", data_dir.root().display()), e))?;
    let path = data_dir.lock_file();
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| Error::io(format!("cannot open {}", path.display()), e))
}

fn conflict(data_dir: &DataDir) -> Error {
    Error::Conflict(format!(
        "another ROAL engine is already running on {}",
        data_dir.root().display()
    ))
}

fn lock_error(data_dir: &DataDir, source: std::io::Error) -> Error {
    Error::io(
        format!("cannot lock {}", data_dir.lock_file().display()),
        source,
    )
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // Immediate release even if another handle to the file is still open.
        let _ = self.file.unlock();
    }
}

pub(crate) fn is_locked(data_dir: &DataDir) -> Result<bool> {
    let path = data_dir.lock_file();
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(Error::io(format!("cannot open {}", path.display()), e)),
    };
    // Shared, so two concurrent probes do not mistake each other for an engine.
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            Ok(false)
        }
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(lock_error(data_dir, e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_is_exclusive_and_released_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path().join("not-yet-created"));
        assert!(!data.is_locked().unwrap(), "no lock file: not locked");
        let lock = InstanceLock::try_acquire(&data).unwrap();
        assert!(data.lock_file().exists());
        let busy = InstanceLock::try_acquire(&data).unwrap_err();
        assert_eq!(busy.code(), crate::ErrorCode::Conflict);
        assert!(busy.to_string().contains("already running"), "{busy}");
        assert!(data.is_locked().unwrap());
        drop(lock);
        assert!(!data.is_locked().unwrap());
        drop(InstanceLock::try_acquire(&data).unwrap());
    }

    #[test]
    fn concurrent_probes_do_not_see_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        drop(InstanceLock::try_acquire(&data).unwrap());
        let probe = open(&data).unwrap();
        probe.try_lock_shared().unwrap();
        assert!(!data.is_locked().unwrap(), "a probe is not an engine");
        probe.unlock().unwrap();
    }

    #[test]
    fn acquire_outlasts_a_transient_holder() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        let probe = open(&data).unwrap();
        probe.try_lock_shared().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(ACQUIRE_RETRY_INTERVAL * 3);
            drop(probe);
        });
        let lock = InstanceLock::acquire(&data).unwrap();
        release.join().unwrap();
        assert!(data.is_locked().unwrap());
        drop(lock);
    }

    #[test]
    fn acquire_reports_a_lasting_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        let _engine = InstanceLock::try_acquire(&data).unwrap();
        let started = Instant::now();
        let busy = InstanceLock::acquire(&data).unwrap_err();
        assert_eq!(busy.code(), crate::ErrorCode::Conflict);
        assert!(started.elapsed() >= ACQUIRE_PATIENCE);
    }
}
