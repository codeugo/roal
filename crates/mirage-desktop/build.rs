//! Tauri build script: embeds `tauri.conf.json`, the icons and the Windows resources, and
//! generates the ACL permissions of the application's own IPC commands.
//!
//! Every command listed here gets an `allow-<command>` / `deny-<command>` permission; a command
//! that is not granted by a capability (`capabilities/*.json`) cannot be invoked by the webview.

/// The IPC commands of `src/commands.rs` (`snake_case`, as registered with `generate_handler!`).
const COMMANDS: &[&str] = &[
    "get_state",
    "start_seeding",
    "stop_seeding",
    "update_config",
    "add_torrents",
    "add_torrent_paths",
    "remove_torrent",
    "open_data_dir",
    "get_app_info",
    "get_desktop_settings",
    "set_desktop_settings",
    "quit_app",
];

fn main() {
    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS));
    if let Err(error) = tauri_build::try_build(attributes) {
        // A build script reports failure by panicking; there is no caller to return to.
        panic!("tauri build script failed: {error:#}");
    }
}
