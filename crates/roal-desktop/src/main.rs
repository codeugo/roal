//! ROAL desktop application: a native window and a tray icon around the in-process engine.

// No console window for release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod announce_log;
mod autostart;
mod bridge;
mod cli;
mod clients;
mod format;
mod i18n;
mod instance;
mod logging;
mod model;
mod paths;
mod settings;
mod settings_form;
mod torrents;
mod ui;

use std::io::Write;
use std::process::ExitCode;

use roal_core::DataDir;

fn main() -> ExitCode {
    let args = cli::LaunchArgs::from_env();
    if let Some(answer) = args.answer {
        // Without a console (a release build started from the Windows shell) this goes nowhere.
        let _ = writeln!(std::io::stdout(), "{}", answer.text());
        return ExitCode::SUCCESS;
    }
    logging::init(paths::log_dir().as_deref());
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "ROAL desktop");

    // Same default location as the `roal` CLI, so both front-ends share one library.
    let root = args.data_dir.clone().or_else(DataDir::default_location);
    let data = root.map(|root| {
        let settings = settings::SettingsStore::load(&root);
        (DataDir::new(root), settings)
    });
    let choice = data
        .as_ref()
        .and_then(|(_, settings)| settings.get().lang());
    i18n::init(i18n::Lang::chosen_or_system(choice));

    let server = match paths::state_dir() {
        Some(dir) => {
            let request = instance::Request {
                cwd: std::env::current_dir().unwrap_or_default(),
                args: std::env::args_os()
                    .skip(1)
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect(),
            };
            match instance::acquire(&dir, &request) {
                Ok(instance::Acquired::Forwarded) => {
                    tracing::info!("handed over to the running instance");
                    return ExitCode::SUCCESS;
                }
                Ok(instance::Acquired::Primary(server)) => Some(server),
                Err(error) if args.quit => {
                    tracing::error!(%error, "--quit: cannot reach a running instance");
                    return ExitCode::FAILURE;
                }
                Err(error) => {
                    tracing::warn!(%error, "single-instance setup failed; continuing alone");
                    None
                }
            }
        }
        None => None,
    };
    if args.quit {
        tracing::info!("--quit: no instance is running");
        return ExitCode::SUCCESS;
    }

    // Start-up failures exit with status 1 from inside.
    ui::run(args, data, server);
    ExitCode::SUCCESS
}
