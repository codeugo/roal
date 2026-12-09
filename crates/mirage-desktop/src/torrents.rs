//! Adding `.torrent` files given by path: OS drag-and-drop onto the window (through the
//! `add_torrent_paths` command), launch arguments, single-instance forwarding and the macOS
//! "open file" event.
//!
//! The webview can name any path, so reading is restricted to regular files with a `.torrent`
//! extension and at most [`MAX_TORRENT_FILE_SIZE`] bytes: the command cannot be turned into a
//! general file reader.

use std::path::{Path, PathBuf};

use mirage_core::metainfo::MAX_TORRENT_FILE_SIZE;
use mirage_core::model::Torrent;
use mirage_core::{EngineHandle, ErrorCode};
use tauri::{AppHandle, Manager};

use crate::cli::is_torrent_file_name;
use crate::error::{CommandError, CommandResult};
use crate::lifecycle::PendingOpens;
use crate::state::AppState;
use crate::{notify, window};

/// Reads a `.torrent` file and hands it to the engine (which validates and copies it into the
/// torrents directory).
pub(crate) async fn add_path(engine: &EngineHandle, path: &Path) -> CommandResult<Torrent> {
    let (name, bytes) = read_torrent_file(path).await?;
    Ok(engine.add_torrent(&name, bytes).await?)
}

/// Reads `path` after checking that it is a reasonably sized regular `.torrent` file. Returns
/// the file name (a hint for the engine) and the content.
pub(crate) async fn read_torrent_file(path: &Path) -> CommandResult<(String, Vec<u8>)> {
    let display = path.display();
    if !is_torrent_file_name(path) {
        return Err(CommandError::new(
            ErrorCode::InvalidTorrent,
            format!("{display} is not a .torrent file"),
        ));
    }
    if is_network_path(path) {
        return Err(CommandError::new(
            ErrorCode::InvalidTorrent,
            format!("{display} is on a network share: copy it to this computer first"),
        ));
    }
    let metadata = tokio::fs::metadata(path)
        .await
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => {
                CommandError::new(ErrorCode::NotFound, format!("{display} not found"))
            }
            _ => CommandError::internal(format!("cannot read {display}: {error}")),
        })?;
    if !metadata.is_file() {
        return Err(CommandError::new(
            ErrorCode::InvalidTorrent,
            format!("{display} is not a file"),
        ));
    }
    let limit = u64::try_from(MAX_TORRENT_FILE_SIZE).unwrap_or(u64::MAX);
    if metadata.len() > limit {
        return Err(CommandError::new(
            ErrorCode::PayloadTooLarge,
            format!(
                "{display} is {} bytes, more than the limit of {MAX_TORRENT_FILE_SIZE} bytes",
                metadata.len()
            ),
        ));
    }
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|error| CommandError::internal(format!("cannot read {display}: {error}")))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok((name, bytes))
}

/// Whether `path` is anything but an absolute path on a drive letter: a network location
/// (`\\server\share\…`, `\\?\UNC\…`), a device namespace path (`\\.\…`, `\\?\GLOBALROOT\…`) or a
/// relative path. Merely opening a network path makes Windows connect to the server and
/// authenticate with the user's credentials (NTLM), which a page in the webview could abuse to
/// leak them; relative paths depend on the working directory. (A network share mapped to a drive
/// letter is not detected: the user mapped it.)
fn is_network_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let on_a_drive = matches!(
            path.components().next(),
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        );
        !(on_a_drive && path.is_absolute())
    }
    #[cfg(not(windows))]
    {
        // Network file systems are mounted on Unix: opening a path never connects anywhere by
        // itself. Relative paths are still refused.
        !path.is_absolute()
    }
}

/// Adds files the OS asked us to open (double-click, "Open with", second launch), then brings
/// the window up so the user sees the result. Failures are reported as native notifications:
/// the window may not be loaded yet when this runs at launch.
pub(crate) fn open_from_os(app: &AppHandle, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let Some(engine) = app.try_state::<AppState>().map(|s| s.engine.clone()) else {
        // Not started yet: `lifecycle::setup` picks these up.
        app.state::<PendingOpens>().push(paths);
        return;
    };
    window::show(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        for path in paths {
            match add_path(&engine, &path).await {
                Ok(torrent) => tracing::info!(
                    name = %mirage_core::text::Escaped(&torrent.name),
                    "torrent added from the OS"
                ),
                Err(error) => {
                    tracing::warn!(path = %path.display(), code = error.code(), %error, "cannot add torrent");
                    let file = path.file_name().map_or_else(
                        || path.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    notify::show(&app, &format!("Could not add {file}"), error.message());
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_non_torrent_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.txt");
        std::fs::write(&path, "x").unwrap();
        let error = read_torrent_file(&path).await.unwrap_err();
        assert_eq!(error.code(), "invalid_torrent");
    }

    /// Regression: the webview could name `\\attacker\share\x.torrent`, making Windows send the
    /// user's NTLM credentials to that server.
    #[tokio::test]
    async fn rejects_network_and_relative_paths() {
        #[cfg(windows)]
        let refused = [
            r"\\attacker.example\share\x.torrent",
            r"\\?\UNC\attacker.example\share\x.torrent",
            r"\\.\pipe\x.torrent",
            r"\\?\GLOBALROOT\Device\x.torrent",
            r"\x.torrent",
            r"C:x.torrent",
            "x.torrent",
        ];
        #[cfg(not(windows))]
        let refused = ["x.torrent", "../x.torrent"];
        for path in refused {
            let error = read_torrent_file(Path::new(path)).await.unwrap_err();
            assert_eq!(error.code(), "invalid_torrent", "{path}");
        }
        assert!(!is_network_path(&std::env::temp_dir().join("x.torrent")));
        #[cfg(windows)]
        assert!(!is_network_path(Path::new(r"\\?\C:\x.torrent")));
    }

    #[tokio::test]
    async fn missing_files_are_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let error = read_torrent_file(&dir.path().join("gone.torrent"))
            .await
            .unwrap_err();
        assert_eq!(error.code(), "not_found");
    }

    #[tokio::test]
    async fn rejects_directories() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("folder.torrent");
        std::fs::create_dir(&path).unwrap();
        let error = read_torrent_file(&path).await.unwrap_err();
        assert_eq!(error.code(), "invalid_torrent");
    }

    #[tokio::test]
    async fn reads_torrent_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Ubuntu.Torrent");
        std::fs::write(&path, b"d4:infod4:name1:aee").unwrap();
        let (name, bytes) = read_torrent_file(&path).await.unwrap();
        assert_eq!(name, "Ubuntu.Torrent");
        assert_eq!(bytes, b"d4:infod4:name1:aee");
    }
}
