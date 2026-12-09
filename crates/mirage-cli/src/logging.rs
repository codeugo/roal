//! `tracing` setup: stderr, text or JSON, level from `-v`/`-q` or `MIRAGE_LOG`.

use tracing::level_filters::LevelFilter;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

use crate::cli::LogFormat;

/// Crates whose logs follow the verbosity flags; dependencies are capped at `warn` unless
/// `MIRAGE_LOG` says otherwise.
const OUR_CRATES: [&str; 3] = ["mirage", "mirage_core", "mirage_server"];

/// Installs the global subscriber.
///
/// `default_level` applies without `-v`/`-q` (info for `run`, warnings for one-shot commands).
/// `MIRAGE_LOG` (e.g. `debug`, `mirage_core=trace,info`) replaces the computed filter.
pub(crate) fn init(
    format: LogFormat,
    verbose: u8,
    quiet: bool,
    default_level: LevelFilter,
    color: bool,
    long_running: bool,
) {
    let level = match (quiet, verbose) {
        (true, _) => LevelFilter::ERROR,
        (false, 0) => default_level,
        (false, 1) => LevelFilter::DEBUG,
        (false, _) => LevelFilter::TRACE,
    };
    let computed = || {
        OUR_CRATES
            .iter()
            .fold(Targets::new(), |targets, krate| {
                targets.with_target(*krate, level)
            })
            .with_default(level.min(LevelFilter::WARN))
    };
    let filter = match std::env::var("MIRAGE_LOG") {
        Ok(spec) if !spec.trim().is_empty() => spec.parse::<Targets>().unwrap_or_else(|error| {
            crate::output::eprintln(&format!("warning: ignoring invalid MIRAGE_LOG ({error})"));
            computed()
        }),
        _ => computed(),
    };

    let registry = tracing_subscriber::registry().with(filter);
    let base = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_target(verbose > 0);
    match (format, long_running) {
        (LogFormat::Json, _) => registry
            .with(base.json().flatten_event(true).with_current_span(false))
            .init(),
        (LogFormat::Text, true) => registry.with(base.with_ansi(color)).init(),
        // One-shot commands: no timestamps, the message is what matters.
        (LogFormat::Text, false) => registry.with(base.with_ansi(color).without_time()).init(),
    }
}
