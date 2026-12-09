//! The main window: creation (with restored size and position), show / hide / toggle, and
//! close-to-tray.
//!
//! The window is declared in `tauri.conf.json` with `"create": false` and built here once the
//! engine is running, so the UI never loads against a missing backend and can start hidden.

use tauri::{AppHandle, Manager, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent};
use tauri_plugin_window_state::{StateFlags, WindowExt};

use crate::state::AppState;
use crate::{notify, tray};

/// Label of the main window (also used by the capability file).
pub(crate) const MAIN: &str = "main";

/// What the window-state plugin saves and restores. Visibility is ours to decide (tray,
/// "start minimised"), so it is left out.
pub(crate) const STATE_FLAGS: StateFlags = StateFlags::all().difference(StateFlags::VISIBLE);

/// Builds the main window from its configuration and restores its saved geometry.
/// When `visible` is false the window stays hidden (start minimised to tray).
pub(crate) fn create(app: &AppHandle, visible: bool) -> tauri::Result<WebviewWindow> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .cloned()
        .ok_or(tauri::Error::WindowNotFound)?;
    let window = WebviewWindowBuilder::from_config(app, &config)?.build()?;
    // Restoring "maximised" on a hidden window would show it on some platforms.
    let flags = if visible {
        STATE_FLAGS
    } else {
        STATE_FLAGS.difference(StateFlags::MAXIMIZED)
    };
    if let Err(error) = window.restore_state(flags) {
        tracing::warn!(%error, "cannot restore the window state");
    }
    if visible {
        window.show()?;
        window.set_focus()?;
    }
    tray::set_window_visible(app, visible);
    Ok(window)
}

/// Shows, unminimises and focuses the main window (re-creating it if it was destroyed).
pub(crate) fn show(app: &AppHandle) {
    let result = match app.get_webview_window(MAIN) {
        Some(window) => window
            .unminimize()
            .and_then(|()| window.show())
            .and_then(|()| window.set_focus()),
        None => create(app, true).map(drop),
    };
    if let Err(error) = result {
        tracing::warn!(%error, "cannot show the main window");
    }
    tray::set_window_visible(app, true);
}

/// Hides the main window (the app keeps running in the tray).
pub(crate) fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN)
        && let Err(error) = window.hide()
    {
        tracing::warn!(%error, "cannot hide the main window");
    }
    tray::set_window_visible(app, false);
}

/// Whether the main window is on screen (visible and not minimised).
pub(crate) fn is_shown(app: &AppHandle) -> bool {
    app.get_webview_window(MAIN).is_some_and(|window| {
        window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false)
    })
}

/// Hides the window when shown, shows it otherwise.
pub(crate) fn toggle(app: &AppHandle) {
    if is_shown(app) {
        hide(app);
    } else {
        show(app);
    }
}

/// Window event hook: closing the main window hides it to the tray instead of quitting.
pub(crate) fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN {
        return;
    }
    if let WindowEvent::CloseRequested { api, .. } = event {
        api.prevent_close();
        let app = window.app_handle();
        hide(app);
        show_close_hint_once(app);
    }
}

/// The first time the window is closed, explains that Mirage keeps running in the tray.
fn show_close_hint_once(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    if state.settings.get().close_hint_shown {
        return;
    }
    let where_ = if cfg!(target_os = "macos") {
        "menu bar"
    } else {
        "system tray"
    };
    notify::show(
        app,
        "Mirage is still running",
        &format!(
            "Seeding continues in the background. Use the Mirage icon in the {where_} to reopen the window or to quit."
        ),
    );
    if let Err(error) = state.settings.update(|s| s.close_hint_shown = true) {
        tracing::warn!(%error, "cannot save desktop settings");
    }
}
