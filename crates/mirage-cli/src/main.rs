//! `mirage`: the Mirage command-line interface.
//!
//! Runs the engine headless or with its web UI (`mirage run`, `mirage serve`), and manages a
//! running instance or a data directory (`status`, `start`, `stop`, `torrents`, `config`,
//! `clients`). See `mirage --help`.

#![forbid(unsafe_code)]

mod cli;
mod client;
mod commands;
mod context;
mod error;
mod instance;
mod logging;
mod output;
mod signals;

use std::process::ExitCode;

use clap::Parser as _;
use tracing::level_filters::LevelFilter;

use crate::cli::{Cli, Command};
use crate::context::Ctx;
use crate::output::Painter;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let stderr = Painter::stderr(cli.color);
    let long_running = matches!(cli.command, Command::Run(_) | Command::Serve(_));
    let default_level = if long_running {
        LevelFilter::INFO
    } else {
        LevelFilter::WARN
    };
    logging::init(
        cli.log_format,
        cli.verbose,
        cli.quiet,
        default_level,
        stderr.enabled(),
        long_running,
    );

    let runtime = if long_running {
        tokio::runtime::Builder::new_multi_thread()
    } else {
        tokio::runtime::Builder::new_current_thread()
    }
    .enable_all()
    .build();
    let result = match runtime {
        Ok(runtime) => runtime.block_on(async {
            let ctx = Ctx::new(cli.data_dir.clone(), cli.color)?;
            commands::dispatch(cli.command, &ctx).await
        }),
        Err(error) => Err(anyhow::Error::new(error).context("cannot start the async runtime")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            error::report(&error, stderr);
            ExitCode::from(error::kind_of(&error).exit_code())
        }
    }
}
