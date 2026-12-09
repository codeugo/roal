//! Per-user directories of the desktop app (not the data directory, which is shared with the
//! CLI: see [`mirage_core::DataDir`]). The locations are the ones the previous (Tauri) desktop
//! app used, under its identifier, so existing logs stay together:
//!
//! | | Windows | macOS | Linux |
//! |---|---|---|---|
//! | logs | `%LOCALAPPDATA%\app.mirage.desktop\logs` | `~/Library/Logs/app.mirage.desktop` | `~/.local/share/app.mirage.desktop/logs` |
//! | state (single-instance lock) | `%LOCALAPPDATA%\app.mirage.desktop` | `~/Library/Application Support/app.mirage.desktop` | `~/.local/share/app.mirage.desktop` |

use std::path::PathBuf;

/// Application identifier (reverse DNS), shared with the installers.
pub(crate) const IDENTIFIER: &str = "app.mirage.desktop";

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
