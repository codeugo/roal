//! Startup, second launches, quit and graceful shutdown.
//!
//! Startup (Tauri `setup`, on the main thread once the event loop runs): logging → data
//! directory (`--data-dir`, `MIRAGE_DATA_DIR`, else the platform app-data dir) → engine
//! (`Engine::spawn`, which also runs `DataDir::ensure`) → state, tray, event forwarder → main
//! window → optional auto-start of seeding → files passed at launch. Any failure before the
//! window exists is shown in a native error dialog, then the app exits with status 1.
//!
//! Quit (tray "Quit", Ctrl/Cmd+Q, `--quit`, OS quit request): the first exit request is held
//! back while the engine shuts down (sending `stopped` announces), bounded by
//! [`SHUTDOWN_TIMEOUT`]; then the app exits for real.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use mirage_core::{DataDir, Engine, EngineOptions};
use tauri::{App, AppHandle, ExitRequestApi, Manager, RunEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use crate::cli::{self, DATA_DIR_ENV, LaunchArgs};
use crate::settings::SettingsStore;
use crate::state::{AppState, Phase};
use crate::{events, logging, notify, torrents, tray, window};

/// Upper bound on the graceful shutdown (the engine itself bounds its `stopped` announces to
/// 10 s by default).
pub(crate) const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(15);

/// `.torrent` files the OS asked to open before the engine was ready (macOS can deliver the
/// open-file event before `setup`). Managed from the start; drained by [`setup`].
#[derive(Debug, Default)]
pub(crate) struct PendingOpens(Mutex<Vec<PathBuf>>);

impl PendingOpens {
    /// Queues paths.
    pub(crate) fn push(&self, paths: Vec<PathBuf>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(paths);
    }

    fn take(&self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The Tauri `setup` hook. Never returns an error: Tauri would panic on it, and every failure
/// deserves a dialog instead.
pub(crate) fn setup(app: &mut App, args: LaunchArgs) {
    let handle = app.handle().clone();
    logging::init(handle.path().app_log_dir().ok().as_deref());
    tracing::info!(version = %handle.package_info().version, "Mirage desktop starting");

    if args.quit {
        tracing::info!("--quit given but no other Mirage instance is running");
        handle.exit(0);
        return;
    }

    let cwd = std::env::current_dir().unwrap_or_default();
    let root =
        match cli::resolve_data_dir(args.data_dir, std::env::var_os(DATA_DIR_ENV), &cwd, || {
            handle.path().app_data_dir()
        }) {
            Ok(root) => root,
            Err(error) => {
                fail_startup(
                    &handle,
                    &format!("Cannot determine the data directory: {error}"),
                );
                return;
            }
        };
    let data_dir = DataDir::new(root);
    tracing::info!(data_dir = %data_dir.root().display(), "starting the engine");

    let spawned =
        tauri::async_runtime::block_on(Engine::spawn(data_dir.clone(), EngineOptions::default()));
    let engine = match spawned {
        Ok(engine) => engine,
        Err(error) => {
            fail_startup(&handle, &engine_failure_message(&data_dir, &error));
            return;
        }
    };

    let settings = SettingsStore::load(data_dir.root());
    let stored = settings.get();
    app.manage(AppState::new(engine.clone(), data_dir, settings));

    // Without a tray icon (some Linux desktops) a hidden window could never come back.
    let tray_ok = match tray::create(&handle) {
        Ok(()) => true,
        Err(error) => {
            tracing::error!(%error, "cannot create the tray icon");
            false
        }
    };
    events::spawn_forwarder(handle.clone(), engine.clone());

    let mut opened = args.torrents;
    opened.extend(handle.state::<PendingOpens>().take());
    let start_hidden = stored.start_minimized && tray_ok && opened.is_empty();
    if let Err(error) = window::create(&handle, !start_hidden) {
        fail_startup(&handle, &format!("Cannot create the main window: {error}"));
        return;
    }

    if stored.seed_on_launch {
        let app = handle.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = engine.start().await {
                tracing::warn!(%error, "cannot start seeding on launch");
                notify::show(&app, "Could not start seeding", &error.to_string());
            }
        });
    }
    torrents::open_from_os(&handle, opened);
}

/// The single-instance callback: a second launch focuses this instance, forwards its
/// `.torrent` arguments, or quits it (`--quit`).
pub(crate) fn on_second_instance(app: &AppHandle, argv: Vec<String>, cwd: &str) {
    let launch = LaunchArgs::parse(argv.into_iter().skip(1), Path::new(cwd));
    tracing::debug!(?launch, "second launch");
    if launch.quit {
        quit(app);
    } else if !launch.torrents.is_empty() {
        torrents::open_from_os(app, launch.torrents);
    } else if app.try_state::<AppState>().is_some() {
        window::show(app);
    }
}

/// The run-loop callback.
pub(crate) fn on_run_event(app: &AppHandle, event: RunEvent) {
    match event {
        RunEvent::ExitRequested { code, api, .. } => on_exit_requested(app, code, &api),
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => {
            let paths = urls
                .iter()
                .filter_map(|url| url.to_file_path().ok())
                .filter(|path| cli::is_torrent_file_name(path))
                .collect();
            torrents::open_from_os(app, paths);
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => {
            if app.try_state::<AppState>().is_some() {
                window::show(app);
            }
        }
        _ => {}
    }
}

/// Quits gracefully (see the module documentation).
pub(crate) fn quit(app: &AppHandle) {
    app.exit(0);
}

fn on_exit_requested(app: &AppHandle, code: Option<i32>, api: &ExitRequestApi) {
    // No state: the engine never started (startup failure); nothing to shut down.
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    match state.phase() {
        Phase::Done => {}
        Phase::ShuttingDown => api.prevent_exit(),
        Phase::Running => {
            api.prevent_exit();
            if state.begin_shutdown() {
                let app = app.clone();
                tauri::async_runtime::spawn(shutdown(app, code.unwrap_or(0)));
            }
        }
    }
}

async fn shutdown(app: AppHandle, code: i32) {
    tracing::info!("shutting down");
    window::hide(&app);
    tray::set_quitting(&app);
    let state = app.state::<AppState>();
    match tokio::time::timeout(SHUTDOWN_TIMEOUT, state.engine.clone().shutdown()).await {
        Ok(Ok(())) => tracing::info!("engine stopped"),
        Ok(Err(error)) => tracing::warn!(%error, "engine shutdown failed"),
        Err(_) => tracing::warn!(timeout = ?SHUTDOWN_TIMEOUT, "engine shutdown timed out"),
    }
    state.finish_shutdown();
    app.exit(code);
}

/// Shows a blocking-style error dialog (no window exists yet) and exits when it is dismissed.
fn fail_startup(app: &AppHandle, message: &str) {
    tracing::error!("startup failed: {message}");
    let exit = app.clone();
    app.dialog()
        .message(message)
        .title("Mirage could not start")
        .kind(MessageDialogKind::Error)
        .buttons(MessageDialogButtons::Ok)
        .show(move |_| exit.exit(1));
}

fn engine_failure_message(data_dir: &DataDir, error: &mirage_core::Error) -> String {
    let hint = match error {
        mirage_core::Error::InvalidConfig(_)
        | mirage_core::Error::ClientNotFound { .. }
        | mirage_core::Error::InvalidProfile { .. } => format!(
            "Fix or delete {} (a default one is created when it is missing), then start Mirage again.",
            data_dir.config_file().display()
        ),
        _ => format!("Data directory: {}", data_dir.root().display()),
    };
    format!("The Mirage engine could not start:\n\n{error}\n\n{hint}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_errors_point_at_config_json() {
        let data_dir = DataDir::new("conf");
        let message = engine_failure_message(
            &data_dir,
            &mirage_core::Error::InvalidConfig("minUploadRate must be positive".into()),
        );
        assert!(message.contains("minUploadRate must be positive"));
        assert!(message.contains(&data_dir.config_file().display().to_string()));

        let other = engine_failure_message(&data_dir, &mirage_core::Error::EngineStopped);
        assert!(other.contains("Data directory: conf"));
    }

    #[test]
    fn pending_opens_are_drained_once() {
        let pending = PendingOpens::default();
        pending.push(vec![PathBuf::from("a.torrent")]);
        pending.push(vec![PathBuf::from("b.torrent")]);
        assert_eq!(pending.take().len(), 2);
        assert_eq!(pending.take(), Vec::<PathBuf>::new());
    }
}
