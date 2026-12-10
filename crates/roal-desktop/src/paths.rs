//! Per-user directories of the desktop app (not the data directory, which is shared with the
//! CLI: see [`roal_core::DataDir`]), named after the application identifier shared with the
//! installers (the NSIS uninstaller offers to delete it on Windows):
//!
//! | | Windows | macOS | Linux |
//! |---|---|---|---|
//! | logs | `%LOCALAPPDATA%\app.roal.desktop\logs` | `~/Library/Logs/app.roal.desktop` | `~/.local/share/app.roal.desktop/logs` |
//! | state (single-instance lock) | `%LOCALAPPDATA%\app.roal.desktop` | `~/Library/Application Support/app.roal.desktop` | `~/.local/share/app.roal.desktop` |

use std::path::PathBuf;

/// Application identifier (reverse DNS), shared with the installers.
pub(crate) const IDENTIFIER: &str = "app.roal.desktop";

/// Directory of the rotated log files.
pub(crate) fn log_dir() -> Option<PathBuf> {
    let base = directories::BaseDirs::new()?;
    if cfg!(target_os = "macos") {
        Some(base.home_dir().join("Library/Logs").join(IDENTIFIER))
    } else {
        Some(base.data_local_dir().join(IDENTIFIER).join("logs"))
    }
}

/// Directory of the per-user state (single-instance lock and endpoint).
pub(crate) fn state_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|base| base.data_local_dir().join(IDENTIFIER))
}
