//! Wires the Tauri application: plugins, managed state, commands and event handlers.

use std::path::{Path, PathBuf};

use mirage_core::DataDir;

use crate::cli::LaunchArgs;
use crate::lifecycle::{self, PendingOpens};
use crate::{cli, commands, window};

/// Builds and runs the application until it exits.
pub(crate) fn run() {
    let args = LaunchArgs::from_env();

    let app = tauri::Builder::default()
        // Must be the first plugin: a second instance forwards its arguments and exits here,
        // before anything else is initialised.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            lifecycle::on_second_instance(app, argv, &cwd);
        }))
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(window::STATE_FLAGS)
                // Restored by `window::create`, which knows whether the window starts hidden.
                .skip_initial_state(window::MAIN)
                .build(),
        )
        .plugin(
            // On macOS, the builder's default launcher is a LaunchAgent.
            tauri_plugin_autostart::Builder::new()
                .args(autostart_args(&args))
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(PendingOpens::default())
        .invoke_handler(commands::handler())
        .on_window_event(window::on_window_event)
        .setup(move |app| {
            lifecycle::setup(app, args);
            Ok(())
        })
        .build(tauri::generate_context!());

    match app {
        Ok(app) => app.run(lifecycle::on_run_event),
        Err(error) => {
            // Logging is not initialised yet (it needs the app's paths): stderr is all we have.
            #[allow(clippy::print_stderr)]
            {
                eprintln!("Mirage could not start: {error}");
            }
            std::process::exit(1);
        }
    }
}

/// Arguments of the launch-at-login entry: `--data-dir <dir>` when this instance does not use
/// the default data directory (from `--data-dir` or `MIRAGE_DATA_DIR`), so that the app started
/// at login seeds the same library. The entry is (re)written when the user toggles the option.
fn autostart_args(args: &LaunchArgs) -> Vec<String> {
    data_dir_args(
        cli::resolve_data_dir(args.data_dir.clone(), DataDir::default_location),
        DataDir::platform_default().as_deref(),
    )
}

fn data_dir_args(resolved: Option<PathBuf>, platform_default: Option<&Path>) -> Vec<String> {
    match resolved {
        Some(dir) if Some(dir.as_path()) != platform_default => {
            vec!["--data-dir".to_owned(), dir.to_string_lossy().into_owned()]
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: the launch-at-login entry dropped `--data-dir`, so the app started at login
    /// seeded another (the default) library.
    #[test]
    fn autostart_keeps_a_custom_data_dir() {
        let default = Path::new("/home/me/.config/mirage");
        let none: [&str; 0] = [];
        assert_eq!(
            data_dir_args(Some(default.to_path_buf()), Some(default)),
            none
        );
        assert_eq!(data_dir_args(None, Some(default)), none);
        assert_eq!(
            data_dir_args(Some(PathBuf::from("/srv/joal conf")), Some(default)),
            ["--data-dir", "/srv/joal conf"]
        );
        assert_eq!(
            data_dir_args(Some(PathBuf::from("/srv/conf")), None),
            ["--data-dir", "/srv/conf"]
        );
    }
}
