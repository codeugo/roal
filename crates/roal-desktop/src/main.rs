//! ROAL desktop application: a native window (menu bar, toolbar, torrent list, status bar)
//! and a tray icon around the in-process `roal-core` engine.
//!
//! Start-up order:
//!
//! 1. parse the launch arguments ([`cli`]); `--help` and `--version` print and exit at once;
//!    pick the UI language ([`i18n`]), start logging;
//! 2. become the single instance, or hand the arguments to the running one and exit
//!    ([`instance`]); `--quit` with no instance running exits at once;
//! 3. start the toolkit, the engine and the window ([`ui`]).
//!
//! Exit status: 0 after a normal quit, 1 when the engine cannot start (a dialog says why).

// Release builds are GUI programs on Windows: no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod announce_log;
mod autostart;
mod bridge;
mod cli;
mod clients;
mod format;
mod i18n;
mod instance;
mod lifecycle;
mod logging;
mod model;
mod paths;
mod settings;
mod settings_form;
mod torrents;
mod ui;

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args = cli::LaunchArgs::from_env();
    if let Some(answer) = args.answer {
        // Without a console (a release build started from the Windows shell) this goes nowhere.
        let _ = writeln!(std::io::stdout(), "{}", answer.text());
        return ExitCode::SUCCESS;
    }
    i18n::init(i18n::Lang::detect());
    logging::init(paths::log_dir().as_deref());
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "ROAL desktop");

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

    // Start-up failures exit with status 1 from inside (see `ui::run`).
    ui::run(args, server);
    ExitCode::SUCCESS
}
