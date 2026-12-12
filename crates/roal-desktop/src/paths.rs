//! Directories of the desktop app other than the data directory (which is shared with the CLI:
//! see [`roal_core::DataDir`]).
//!
//! An installed copy uses per-user directories named after the application identifier shared
//! with the installers (the NSIS uninstaller offers to delete them on Windows):
//!
//! | | Windows | macOS | Linux |
//! |---|---|---|---|
//! | logs | `%LOCALAPPDATA%\app.roal.desktop\logs` | `~/Library/Logs/app.roal.desktop` | `~/.local/share/app.roal.desktop/logs` |
//! | state (single-instance lock) | `%LOCALAPPDATA%\app.roal.desktop` | `~/Library/Application Support/app.roal.desktop` | `~/.local/share/app.roal.desktop` |
//!
//! A portable copy (see [`roal_core::DataDir::portable_root`]) keeps them in the `data` folder
//! next to its executable instead: logs in `data/logs`, state in `data`. It is therefore its
//! own single instance, independent of an installed copy and of other portable copies.

use std::path::{Path, PathBuf};

use roal_core::DataDir;

/// Application identifier (reverse DNS), shared with the installers.
pub(crate) const IDENTIFIER: &str = "app.roal.desktop";

/// Directory of the rotated log files.
pub(crate) fn log_dir() -> Option<PathBuf> {
    log_dir_for(DataDir::portable_default().as_deref())
}

/// Directory of the state (single-instance lock and endpoint).
pub(crate) fn state_dir() -> Option<PathBuf> {
    state_dir_for(DataDir::portable_default().as_deref())
}

/// [`log_dir`], `portable_data` being the data directory of a portable copy.
fn log_dir_for(portable_data: Option<&Path>) -> Option<PathBuf> {
    if let Some(data) = portable_data {
        return Some(data.join("logs"));
    }
    let base = directories::BaseDirs::new()?;
    if cfg!(target_os = "macos") {
        Some(base.home_dir().join("Library/Logs").join(IDENTIFIER))
    } else {
        Some(base.data_local_dir().join(IDENTIFIER).join("logs"))
    }
}

/// [`state_dir`], `portable_data` being the data directory of a portable copy.
fn state_dir_for(portable_data: Option<&Path>) -> Option<PathBuf> {
    if let Some(data) = portable_data {
        return Some(data.to_path_buf());
    }
    directories::BaseDirs::new().map(|base| base.data_local_dir().join(IDENTIFIER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portable_copy_keeps_logs_and_state_in_its_data_folder() {
        let data = Path::new("portable").join("data");
        assert_eq!(log_dir_for(Some(&data)), Some(data.join("logs")));
        assert_eq!(state_dir_for(Some(&data)), Some(data.clone()));

        // An installed copy uses the per-user directories.
        for dir in [log_dir_for(None), state_dir_for(None)]
            .into_iter()
            .flatten()
        {
            assert!(dir.is_absolute());
            assert!(dir.iter().any(|part| part == IDENTIFIER), "{dir:?}");
        }
    }
}
