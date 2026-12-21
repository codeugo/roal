//! Logging to stderr and a daily-rotated file (Windows release builds have no console).

use std::io;
use std::path::Path;

use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::writer::MakeWriterExt as _;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

const KEPT_FILES: usize = 7;

pub(crate) fn init(log_dir: Option<&Path>) {
    let directives = std::env::var("ROAL_LOG")
        .ok()
        .filter(|directives| !directives.trim().is_empty());
    let parsed = directives.map(|directives| directives.parse::<Targets>());
    let filter = match &parsed {
        Some(Ok(targets)) => targets.clone(),
        _ => Targets::new().with_default(LevelFilter::INFO),
    };

    let (file, file_error) = match log_dir.map(open_log_file) {
        Some(Ok(file)) => (Some(file), None),
        Some(Err(error)) => (None, Some(error)),
        None => (None, None),
    };

    let builder = tracing_subscriber::fmt().with_ansi(false).with_target(true);
    let result = match file {
        Some(file) => builder
            .with_writer(std::io::stderr.and(file))
            .finish()
            .with(filter)
            .try_init(),
        None => builder
            .with_writer(std::io::stderr)
            .finish()
            .with(filter)
            .try_init(),
    };
    // An error means a subscriber is already installed: keep it.
    if result.is_err() {
        return;
    }
    if let Some(Err(error)) = parsed {
        tracing::warn!(%error, "ignoring invalid ROAL_LOG");
    }
    match (log_dir, file_error) {
        (Some(dir), None) => tracing::info!(dir = %dir.display(), "logging to file"),
        (Some(dir), Some(error)) => {
            tracing::warn!(dir = %dir.display(), %error, "cannot log to file; logging to stderr only");
        }
        (None, _) => {}
    }
}

fn open_log_file(dir: &Path) -> io::Result<RollingFileAppender> {
    roal_core::create_private_dir_all(dir)?;
    RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("roal")
        .filename_suffix("log")
        .max_log_files(KEPT_FILES)
        .build(dir)
        .map_err(io::Error::other)
}
