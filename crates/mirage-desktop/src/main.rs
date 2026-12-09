//! # Mirage desktop
//!
//! The native desktop application of Mirage (Tauri v2). The `mirage-core` engine runs
//! in-process on Tauri's async runtime; the shared Svelte UI (`web/`) talks to it over Tauri IPC
//! (see `commands` and `events`). Around it: a tray icon that keeps seeding while the window is
//! closed, single-instance handling, `.torrent` file association, OS drag-and-drop, launch at
//! login, window state persistence and a graceful shutdown that sends the `stopped` announces.
//!
//! Module map:
//! - [`app`]: wires the Tauri builder (plugins, commands, event handlers);
//! - [`lifecycle`]: startup (data dir, engine, window, tray), quit and graceful shutdown;
//! - [`commands`] / [`error`]: the IPC commands and their `{code, message}` rejections;
//! - [`events`]: engine events → the `mirage://event` webview event;
//! - [`tray`], [`window`]: native shell; [`torrents`]: adding `.torrent` files from paths;
//! - [`settings`]: desktop-only preferences; [`cli`]: launch arguments; [`logging`];
//!   [`notify`]: native notifications; [`state`]: the managed application state.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod cli;
mod commands;
mod error;
mod events;
mod lifecycle;
mod logging;
mod notify;
mod settings;
mod state;
mod torrents;
mod tray;
mod window;

fn main() {
    app::run();
}
