//! Logging: `tracing` to stderr and to a daily-rotated file in the platform log directory
//! (release builds on Windows have no console, so the file is what bug reports can include).
//!
//! The filter comes from `MIRAGE_LOG`, then `RUST_LOG`, defaulting to `info`.

use std::path::Path;

use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::writer::MakeWriterExt as _;

/// Log files kept (one per day).
const KEPT_FILES: usize = 7;

/// Installs the global subscriber. `log_dir` is created if needed; without it (or if it cannot
/// be used) logs only go to stderr.
pub(crate) fn init(log_dir: Option<&Path>) {
    let filter = std::env::var("MIRAGE_LOG")
        .ok()
        .and_then(|directives| EnvFilter::try_new(directives).ok())
        .or_else(|| EnvFilter::try_from_default_env().ok())
        .unwrap_or_else(|| EnvFilter::new("info"));

    let file = log_dir.and_then(|dir| {
        std::fs::create_dir_all(dir).ok()?;
        RollingFileAppender::builder()
            .rotation(Rotation::DAILY)
            .filename_prefix("mirage")
            .filename_suffix("log")
            .max_log_files(KEPT_FILES)
            .build(dir)
            .ok()
    });

    let to_file = file.is_some();
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_target(true);
    let result = match file {
        Some(file) => builder.with_writer(std::io::stderr.and(file)).try_init(),
        None => builder.with_writer(std::io::stderr).try_init(),
    };
    // An error means a subscriber is already installed: keep it.
    if result.is_ok()
        && let Some(dir) = log_dir
    {
        if to_file {
            tracing::info!(dir = %dir.display(), "logging to file");
        } else {
            tracing::warn!(dir = %dir.display(), "cannot log to file; logging to stderr only");
        }
    }
}
