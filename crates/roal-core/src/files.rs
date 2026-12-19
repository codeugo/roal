//! Files that may hold secrets: proxy credentials (`config.json`), API tokens (`instance.json`),
//! private trackers' passkeys (every `.torrent`).
//!
//! On Unix, the directories created here are `0700` and the files `0600`. A directory that already
//! exists keeps the permissions its owner gave it. Windows offers no ACL API to safe Rust: files
//! there inherit the permissions of their directory, which is private to the user inside the user
//! profile (the default data directory) but often readable by every local user elsewhere (a
//! `C:\joal-conf`, for instance).

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// Creates `path` and its missing parents, owner-only on Unix. Existing directories are left as
/// they are.
pub fn create_private_dir_all(path: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(path)
}

/// Creates a new file (failing if `path` exists), writable, owner-only on Unix.
pub(crate) fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

/// Writes `bytes` to a new hidden file of `dir` with a unique name ending in `suffix`, owner-only
/// on Unix, and returns its path. The data is flushed to disk before returning.
pub(crate) fn write_private_temp(dir: &Path, suffix: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    loop {
        let path = dir.join(format!(".{:016x}{suffix}", rand::random::<u64>()));
        let mut file = match create_private_file(&path) {
            Ok(file) => file,
            // 64 random bits: a collision is a stale file from an earlier crash, at most.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        return match written {
            Ok(()) => Ok(path),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(e)
            }
        };
    }
}

/// Replaces `path` with `bytes` atomically: a complete, owner-only temporary file next to it is
/// renamed over it, so readers see the old or the new content, never a mix, and a crash never
/// leaves a truncated file behind.
pub fn write_private_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let tmp = write_private_temp(dir, ".tmp", bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_writes_replace_and_leave_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        write_private_atomically(&path, b"one").unwrap();
        write_private_atomically(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn new_files_cannot_clobber() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x");
        drop(create_private_file(&path).unwrap());
        assert_eq!(
            create_private_file(&path).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
    }

    #[cfg(unix)]
    #[test]
    fn files_and_new_directories_are_owner_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("existing");
        std::fs::create_dir(&existing).unwrap();
        std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o755)).unwrap();
        let nested = existing.join("a").join("b");
        create_private_dir_all(&nested).unwrap();
        assert_eq!(
            mode(&existing),
            0o755,
            "an existing directory is left alone"
        );
        assert_eq!(mode(&existing.join("a")), 0o700);
        assert_eq!(mode(&nested), 0o700);
        let file = nested.join("state.json");
        write_private_atomically(&file, b"{}").unwrap();
        assert_eq!(mode(&file), 0o600);
        let temp = write_private_temp(&nested, ".part", b"x").unwrap();
        assert_eq!(mode(&temp), 0o600);
    }
}
