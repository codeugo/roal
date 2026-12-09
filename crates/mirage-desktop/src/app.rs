//! Wires the Tauri application: plugins, managed state, commands and event handlers.

use tauri_plugin_autostart::MacosLauncher;

use crate::cli::LaunchArgs;
use crate::lifecycle::{self, PendingOpens};
use crate::{commands, window};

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
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, None))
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
