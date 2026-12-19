//! The single-engine-per-data-directory guarantee: an exclusive OS file lock on
//! `<data-dir>/instance.lock`.
//!
//! The lock is advisory and released by the kernel when its holder exits, so a crash never leaves
//! a data directory locked. It is per open file (not per process): two engines of the same
//! process exclude each other as well.

use std::fs::{File, OpenOptions, TryLockError};
use std::time::{Duration, Instant};

use crate::data_dir::DataDir;
use crate::error::{Error, Result};

/// Exclusive ownership of a data directory, released when dropped.
///
/// [`EngineHandle::spawn`](crate::EngineHandle::spawn) takes it for the lifetime of the engine,
/// so two engines (a `roal run` daemon and the desktop app, say) can never announce from the
/// same data directory. Front-ends only need it to check for a running engine before touching files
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
        let file = open(data_dir)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { file }),
            Err(TryLockError::WouldBlock) => Err(conflict(data_dir)),
            Err(TryLockError::Error(e)) => Err(lock_error(data_dir, e)),
        }
    }

    /// Takes the lock like [`try_acquire`](Self::try_acquire), but keeps trying for a short
    /// moment ([`ACQUIRE_PATIENCE`]) before reporting a conflict. Blocking: call it off the async
    /// executor.
    ///
    /// This is what an engine uses to start: other processes hold the lock for an instant when
    /// they probe it ([`DataDir::is_locked`]) or tidy a stale `instance.json`, and such a probe
    /// must not make a starting engine believe that another engine owns the directory.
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

/// How long [`InstanceLock::acquire`] waits for a transient holder to let go.
const ACQUIRE_PATIENCE: Duration = Duration::from_millis(400);
/// Pause between two attempts of [`InstanceLock::acquire`].
const ACQUIRE_RETRY_INTERVAL: Duration = Duration::from_millis(20);

/// Opens (creating it, and the data directory, if needed) the lock file of `data_dir`.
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
    // A shared probe: it conflicts with an engine's exclusive lock, but two concurrent probes do
    // not mistake each other for a running engine.
    let file = open(data_dir)?;
    match file.try_lock_shared() {
        Ok(()) => {
            // Free. Closing the file would release the probe too; unlocking makes it immediate.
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
        // Checking does not take the lock for good.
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
