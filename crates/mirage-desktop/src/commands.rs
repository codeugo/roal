//! The IPC commands called by the web UI (`web/src/lib/api/tauri.ts`).
//!
//! Same JSON payloads as the HTTP API. Arguments arrive camelCase (`infoHash`) and are mapped to
//! `snake_case` parameters by Tauri. Every command rejects with a [`CommandError`]
//! (`{code, message}`). Each one is also listed in `build.rs` and granted in
//! `capabilities/main-window.json`.

// Tauri injects State, AppHandle and deserialized arguments by value.
#![allow(clippy::needless_pass_by_value)]

use mirage_core::model::{Snapshot, Torrent};
use mirage_core::{Config, ErrorCode, InfoHash};
use serde::{Deserialize, Serialize};
use tauri::ipc::Invoke;
use tauri::{AppHandle, Manager, State, Wry};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_opener::OpenerExt as _;

use crate::error::{CommandError, CommandResult};
use crate::settings::DesktopSettings;
use crate::state::AppState;
use crate::{lifecycle, torrents};

/// The invoke handler registering every command.
pub(crate) fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        get_state,
        start_seeding,
        stop_seeding,
        update_config,
        add_torrents,
        add_torrent_paths,
        remove_torrent,
        open_data_dir,
        get_app_info,
        get_desktop_settings,
        set_desktop_settings,
        quit_app,
    ]
}

/// One uploaded file of `add_torrents`.
#[derive(Debug, Deserialize)]
pub(crate) struct UploadedFile {
    /// Original file name (a hint; the engine sanitises it).
    name: String,
    /// File content (a JSON array of numbers on the wire).
    bytes: Vec<u8>,
}

/// Result of `get_app_info`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppInfo {
    /// Application version.
    version: String,
    /// Absolute path of the data directory.
    data_dir: String,
}

/// The full engine state.
#[tauri::command]
async fn get_state(state: State<'_, AppState>) -> CommandResult<Snapshot> {
    Ok(state.engine.snapshot().await?)
}

/// Starts seeding (no-op when already seeding).
#[tauri::command]
async fn start_seeding(state: State<'_, AppState>) -> CommandResult<()> {
    Ok(state.engine.start().await?)
}

/// Stops seeding, after the `stopped` announces (no-op when stopped).
#[tauri::command]
async fn stop_seeding(state: State<'_, AppState>) -> CommandResult<()> {
    Ok(state.engine.stop().await?)
}

/// Validates, saves and applies a configuration; returns it as applied.
///
/// The argument is taken as raw JSON so that a malformed configuration is rejected with
/// `invalid_config` (like the HTTP API) rather than with Tauri's generic deserialization error.
#[tauri::command]
async fn update_config(
    state: State<'_, AppState>,
    config: serde_json::Value,
) -> CommandResult<Config> {
    Ok(state.engine.update_config(parse_config(config)?).await?)
}

/// Adds uploaded `.torrent` files, in order. Stops at the first failure (the web UI sends one
/// file per call, so every file gets its own outcome).
#[tauri::command]
async fn add_torrents(
    state: State<'_, AppState>,
    files: Vec<UploadedFile>,
) -> CommandResult<Vec<Torrent>> {
    let mut added = Vec::with_capacity(files.len());
    for file in files {
        added.push(state.engine.add_torrent(&file.name, file.bytes).await?);
    }
    Ok(added)
}

/// Adds `.torrent` files by path (OS drag-and-drop), in order. Stops at the first failure.
#[tauri::command]
async fn add_torrent_paths(
    state: State<'_, AppState>,
    paths: Vec<String>,
) -> CommandResult<Vec<Torrent>> {
    let mut added = Vec::with_capacity(paths.len());
    for path in paths {
        added.push(torrents::add_path(&state.engine, path.as_ref()).await?);
    }
    Ok(added)
}

/// Removes a torrent (its file is moved to `torrents/archived/`).
#[tauri::command]
async fn remove_torrent(state: State<'_, AppState>, info_hash: String) -> CommandResult<()> {
    Ok(state
        .engine
        .remove_torrent(parse_info_hash(&info_hash)?)
        .await?)
}

/// Opens the data directory in the system file manager.
#[tauri::command]
fn open_data_dir(app: AppHandle) -> CommandResult<()> {
    open_data_folder(&app)
}

/// Version and data directory.
#[tauri::command]
fn get_app_info(app: AppHandle, state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: app.package_info().version.to_string(),
        data_dir: state.data_dir.root().display().to_string(),
    }
}

/// The desktop-only settings.
#[tauri::command]
fn get_desktop_settings(app: AppHandle, state: State<'_, AppState>) -> DesktopSettings {
    current_desktop_settings(&app, &state)
}

/// Applies the desktop-only settings and returns them as applied.
#[tauri::command]
fn set_desktop_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: DesktopSettings,
) -> CommandResult<DesktopSettings> {
    let autolaunch = app.autolaunch();
    let registered = autolaunch.is_enabled().unwrap_or(false);
    if settings.launch_at_login != registered {
        let result = if settings.launch_at_login {
            autolaunch.enable()
        } else {
            autolaunch.disable()
        };
        result.map_err(|error| {
            CommandError::internal(format!(
                "cannot change the launch at login setting: {error}"
            ))
        })?;
    }
    state
        .settings
        .update(|stored| {
            stored.start_minimized = settings.start_minimized;
            stored.seed_on_launch = settings.seed_on_launch;
        })
        .map_err(|error| {
            CommandError::internal(format!("cannot save desktop settings: {error}"))
        })?;
    Ok(current_desktop_settings(&app, &state))
}

/// Quits the app gracefully (Ctrl+Q / Cmd+Q in the window).
#[tauri::command]
fn quit_app(app: AppHandle) {
    lifecycle::quit(&app);
}

/// Opens the data directory with the platform's file manager. The path is ours, never input
/// from the webview.
pub(crate) fn open_data_folder(app: &AppHandle) -> CommandResult<()> {
    let state = app
        .try_state::<AppState>()
        .ok_or_else(|| CommandError::internal("the engine is not running"))?;
    let root = state.data_dir.root().to_string_lossy().into_owned();
    app.opener()
        .open_path(root, None::<&str>)
        .map_err(|error| CommandError::internal(format!("cannot open the data folder: {error}")))
}

/// Deserializes a configuration sent by the UI (validation is the engine's job).
fn parse_config(value: serde_json::Value) -> CommandResult<Config> {
    serde_json::from_value(value).map_err(|error| {
        CommandError::new(
            ErrorCode::InvalidConfig,
            format!("invalid configuration: {error}"),
        )
    })
}

/// Parses an info hash (case-insensitive, like the HTTP API); a malformed one cannot name a
/// known torrent.
fn parse_info_hash(text: &str) -> CommandResult<InfoHash> {
    text.to_ascii_lowercase()
        .parse()
        .map_err(|_| CommandError::new(ErrorCode::NotFound, format!("torrent {text} not found")))
}

fn current_desktop_settings(app: &AppHandle, state: &AppState) -> DesktopSettings {
    let stored = state.settings.get();
    DesktopSettings {
        launch_at_login: app.autolaunch().is_enabled().unwrap_or_else(|error| {
            tracing::warn!(%error, "cannot read the launch at login registration");
            false
        }),
        start_minimized: stored.start_minimized,
        seed_on_launch: stored.seed_on_launch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn malformed_configs_are_invalid_config() {
        let error = parse_config(json!({ "minUploadRate": "fast" })).unwrap_err();
        assert_eq!(error.code(), "invalid_config");
        let config = parse_config(json!({
            "minUploadRate": 30, "maxUploadRate": 160, "simultaneousSeed": 5,
            "client": "qbittorrent-5.0.0.client", "keepTorrentWithZeroLeechers": true,
            "uploadRatioTarget": -1.0, "proxy": null
        }))
        .unwrap();
        assert_eq!(config.simultaneous_seed, 5);
    }

    #[test]
    fn malformed_info_hashes_are_not_found() {
        assert_eq!(parse_info_hash("xyz").unwrap_err().code(), "not_found");
        let hash = "c12fe1c06bba254a9dc9f519b335aa7c1367a88a";
        assert_eq!(parse_info_hash(hash).unwrap().to_string(), hash);
        assert_eq!(
            parse_info_hash(&hash.to_ascii_uppercase())
                .unwrap()
                .to_string(),
            hash
        );
    }

    #[test]
    fn upload_and_app_info_shapes() {
        let file: UploadedFile =
            serde_json::from_value(json!({ "name": "a.torrent", "bytes": [100, 101] })).unwrap();
        assert_eq!(file.name, "a.torrent");
        assert_eq!(file.bytes, b"de");
        let info = AppInfo {
            version: "0.1.0".into(),
            data_dir: "/data".into(),
        };
        assert_eq!(
            serde_json::to_value(info).unwrap(),
            json!({ "version": "0.1.0", "dataDir": "/data" })
        );
    }
}
