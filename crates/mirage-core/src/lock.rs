//! The single-engine-per-data-directory guarantee: an exclusive OS file lock on
//! `<data-dir>/instance.lock`.
//!
//! The lock is advisory and released by the kernel when its holder exits, so a crash never leaves
//! a data directory locked. It is per open file (not per process): two engines of the same
//! process exclude each other as well.

use std::fs::{File, OpenOptions, TryLockError};

use crate::data_dir::DataDir;
use crate::error::{Error, Result};

/// Exclusive ownership of a data directory, released when dropped.
///
/// [`Engine::spawn`](crate::Engine::spawn) takes it for the lifetime of the engine, so two
/// engines (a `mirage run` daemon and the desktop app, say) can never announce from the same
/// data directory. Front-ends only need it to check for a running engine before touching files
/// an engine owns (see [`DataDir::is_locked`]).
#[derive(Debug)]
pub struct InstanceLock {
    file: File,
}

impl InstanceLock {
    /// Takes the lock of `data_dir` without waiting, creating the root directory and
    /// `instance.lock` if needed.
    ///
    /// Fails with [`Error::Conflict`] when another engine (of this or another process) holds it.
    pub fn try_acquire(data_dir: &DataDir) -> Result<Self> {
        crate::files::create_private_dir_all(data_dir.root())
            .map_err(|e| Error::io(format!("cannot create {}", data_dir.root().display()), e))?;
        let path = data_dir.lock_file();
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|e| Error::io(format!("cannot open {}", path.display()), e))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { file }),
            Err(TryLockError::WouldBlock) => Err(Error::Conflict(format!(
                "another Mirage engine is already running on {}",
                data_dir.root().display()
            ))),
            Err(TryLockError::Error(e)) => {
                Err(Error::io(format!("cannot lock {}", path.display()), e))
            }
        }
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // Closing the file releases the lock too; unlocking first makes the release immediate
        // even if another handle to the file were still open.
        let _ = self.file.unlock();
    }
}

/// See [`DataDir::is_locked`].
pub(crate) fn is_locked(data_dir: &DataDir) -> Result<bool> {
    if !data_dir.lock_file().exists() {
        return Ok(false);
    }
    match InstanceLock::try_acquire(data_dir) {
        // Free: released right away by the drop.
        Ok(_lock) => Ok(false),
        Err(Error::Conflict(_)) => Ok(true),
        Err(e) => Err(e),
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
        // Checking does not take the lock for good.
        drop(InstanceLock::try_acquire(&data).unwrap());
    }
}
