//! `roal run` / `roal serve`: the engine in the foreground, with the control endpoint and,
//! optionally, the web UI.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context as _;
use roal_core::model::{AnnounceEvent, Event};
use roal_core::{DataDir, Engine, EngineHandle, EngineOptions, Error, InfoHash, Timestamp};
use roal_server::{RunningServer, SecretToken, Server, ServerConfig};
use tokio::sync::broadcast::error::RecvError;

use roal_core::text::Escaped;

use crate::cli::{DEFAULT_WEB_PORT, RunArgs, read_token_file};
use crate::context::Ctx;
use crate::error::{Failure, Kind};
use crate::instance::{self, InstanceFile, InstanceInfo};
use crate::output::{self, style};
use crate::signals;

/// Tokens shorter than this are flagged when the server is reachable from the network.
const WEAK_TOKEN_LEN: usize = 16;
/// Period of the "still alive" summary in the logs.
const SUMMARY_INTERVAL: Duration = Duration::from_secs(15 * 60);

pub(crate) async fn run(ctx: &Ctx, args: RunArgs) -> anyhow::Result<()> {
    let data = ctx.data_dir.clone();
    // Read before anything starts: a bad token file is a usage error.
    let token =
        match (&args.serve.token, &args.serve.token_file) {
            (Some(token), _) => Some(token.clone()),
            (None, Some(path)) => {
                let text = read_token_file(path).map_err(|e| Failure::usage(format!("{e:#}")))?;
                Some(SecretToken::new(&text).map_err(|e| {
                    Failure::usage(format!("invalid token in {}: {e}", path.display()))
                })?)
            }
            (None, None) => None,
        };
    let mut options = EngineOptions::default();
    if let Some(port) = args.serve.peer_port {
        options.listen_port = Some(port);
    }
    // The engine takes the data directory's lock (one engine per directory, whatever the
    // front-end: another `roal run`, the desktop app...) before touching anything. It also
    // removes a stale instance.json.
    let engine = match Engine::spawn(data.clone(), options).await {
        Ok(engine) => engine,
        Err(Error::Conflict(_)) => {
            // Without instance.json, the owner has no control endpoint: most likely the desktop
            // app (a `roal run` publishes the file right after taking the lock).
            let detail = instance::read(&data).map_or_else(
                || " (the desktop app, or `roal run --no-control`)".to_owned(),
                |info| format!(" (pid {}, {})", info.pid, info.url),
            );
            return Err(Failure::new(
                Kind::AlreadyRunning,
                format!(
                    "ROAL is already running on {}{detail}",
                    data.root().display()
                ),
            )
            .hint("stop that instance first, or use another --data-dir")
            .into());
        }
        Err(error) => return Err(anyhow::Error::new(error).context("cannot start the engine")),
    };
    let logger = tokio::spawn(log_events(engine.subscribe()));

    let (server, instance_file) = if args.no_control {
        (None, None)
    } else {
        match start_server(ctx, &args, token, &engine).await {
            Ok((server, file)) => (Some(server), Some(file)),
            Err(error) => {
                let _ = engine.shutdown().await;
                return Err(error);
            }
        }
    };

    if args.serve.paused {
        tracing::info!("seeding is paused: start it from the UI or with `roal start`");
    } else if let Err(error) = engine.start().await {
        // Keep running: the configuration can be fixed (UI, `roal config set`) and seeding
        // started again without restarting the process.
        tracing::error!("cannot start seeding: {error}");
    }

    let mut logger = logger;
    let engine_died = tokio::select! {
        () = signals::terminate() => {
            tracing::info!("shutting down (press Ctrl-C again to force)");
            false
        }
        // The event stream only ends with the engine.
        _ = &mut logger => true,
    };
    let instance_path = server.is_some().then(|| data.instance_file());
    tokio::spawn(force_exit_on_second_signal(instance_path));

    if let Some(server) = server {
        server.shutdown().await;
    }
    if let Err(error) = engine.shutdown().await {
        tracing::warn!("engine shutdown: {error}");
    }
    // Removed after the engine has released the data directory: until then, other commands
    // see a running instance that does not answer ("starting or stopping").
    drop(instance_file);
    // The engine is gone: the logger drains the last events (e.g. seedingStopped) and ends.
    if !engine_died
        && tokio::time::timeout(Duration::from_secs(1), logger)
            .await
            .is_err()
    {
        tracing::debug!("event logger did not finish");
    }
    if engine_died {
        // A non-zero exit lets a supervisor (systemd, Docker) restart ROAL.
        return Err(anyhow::anyhow!("the engine stopped unexpectedly"));
    }
    tracing::info!("stopped");
    Ok(())
}

/// Starts the control endpoint (and web UI) and publishes `instance.json` for it.
async fn start_server(
    ctx: &Ctx,
    args: &RunArgs,
    token: Option<SecretToken>,
    engine: &EngineHandle,
) -> anyhow::Result<(RunningServer, InstanceFile)> {
    let serve = &args.serve;
    let stored = token.is_none();
    let token = match token {
        Some(token) => token,
        None => stored_token(&ctx.data_dir)?,
    };
    let bind = serve.bind.unwrap_or_else(|| {
        let port = if args.web { DEFAULT_WEB_PORT } else { 0 };
        SocketAddr::from((Ipv4Addr::LOCALHOST, port))
    });
    let mut config = ServerConfig::new(bind, token.clone());
    config.serve_ui = args.web;
    config.allow_iframe = serve.allow_iframe;
    config.allowed_hosts.clone_from(&serve.allowed_hosts);
    let server = Server::bind(config, engine.clone()).await.map_err(|error| {
        let mut failure = Failure::new(Kind::Failure, error.to_string());
        if args.web && serve.bind.is_none() {
            failure = failure.hint("is another program using port 8080? choose another with --bind 127.0.0.1:<PORT>");
        }
        anyhow::Error::new(failure)
    })?;

    let instance_file = InstanceFile::publish(
        &ctx.data_dir,
        InstanceInfo {
            pid: std::process::id(),
            url: server.local_url(),
            token: token.expose().to_owned(),
            started_at: Timestamp::now(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            web_ui: args.web,
        },
    )
    .context("cannot write instance.json")?;

    let exposed = !bind.ip().is_loopback();
    if args.web {
        banner(ctx, &server, &token, stored, exposed);
        if !roal_server::UI_EMBEDDED {
            tracing::warn!(
                "this binary was built without the web UI: a placeholder page is served (build web/ and rebuild)"
            );
        }
    } else {
        tracing::info!(addr = %server.local_addr(), "control endpoint listening (API only)");
    }
    if exposed {
        tracing::warn!(
            addr = %server.local_addr(),
            "ROAL is reachable from the network over plain HTTP: put it behind a TLS-terminating reverse proxy"
        );
        if serve.allowed_hosts.is_empty() {
            tracing::info!(
                "any host name is accepted; --allowed-host <NAME> restricts them to the names you use (protection against DNS rebinding)"
            );
        }
        if !stored && token.expose().len() < WEAK_TOKEN_LEN {
            tracing::warn!(
                "the token is short ({} characters): prefer at least {WEAK_TOKEN_LEN}, or omit --token to get a random one",
                token.expose().len()
            );
        }
    }
    Ok((server, instance_file))
}

/// The token of a run that is not given one: the one kept in `<data-dir>/token`, generated on
/// first use (or when the file is unusable), so that browsers stay signed in across restarts.
fn stored_token(data_dir: &DataDir) -> anyhow::Result<SecretToken> {
    let path = data_dir.token_file();
    let kept = read_token_file(&path)
        .ok()
        .and_then(|text| SecretToken::new(&text).ok());
    if let Some(token) = kept {
        return Ok(token);
    }
    let token = SecretToken::generate().context("cannot generate a token")?;
    roal_core::files::write_private_atomically(&path, format!("{}\n", token.expose()).as_bytes())
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok(token)
}

/// The startup message of `--web`, printed once on stderr (the token is deliberately not
/// logged through `tracing`).
fn banner(ctx: &Ctx, server: &RunningServer, token: &SecretToken, stored: bool, exposed: bool) {
    let paint = |text: &str, s| ctx.err.paint(text, s);
    let url = server.local_url();
    let mut lines = vec![
        String::new(),
        format!(
            "  {} {}",
            paint("ROAL", style::ACCENT.bold()),
            paint(env!("CARGO_PKG_VERSION"), style::DIM)
        ),
    ];
    if stored {
        lines.push(format!(
            "  Web UI   {}",
            paint(
                &format!("{url}#token={}", token.to_fragment_value()),
                style::BOLD
            )
        ));
        lines.push(format!(
            "  Token    {}  {}",
            token.expose(),
            paint(
                "(kept in the data directory; pass --token to choose one)",
                style::DIM
            )
        ));
    } else {
        lines.push(format!(
            "  Web UI   {}  {}",
            paint(&url, style::BOLD),
            paint("(sign in with your token)", style::DIM)
        ));
    }
    if exposed {
        lines.push(format!("  Listen   {}", server.local_addr()));
    }
    lines.push(format!("  Data     {}", ctx.data_dir.root().display()));
    lines.push(String::new());
    output::eprintln(&lines.join("\n"));
}

/// After the first termination request, a second one exits immediately (skipping the `stopped`
/// announces).
async fn force_exit_on_second_signal(instance_file: Option<PathBuf>) {
    signals::terminate().await;
    tracing::warn!("forced exit");
    if let Some(path) = instance_file {
        let _ = std::fs::remove_file(path);
    }
    std::process::exit(130);
}

/// Logs what a headless user wants to see, complementing the engine's own logs (session start,
/// removals, failures and notices): successful announces, additions, configuration changes,
/// session stop, and a periodic summary.
async fn log_events(mut events: tokio::sync::broadcast::Receiver<Event>) {
    let mut announces: HashMap<InfoHash, (Timestamp, AnnounceEvent, bool)> = HashMap::new();
    let mut next_summary = tokio::time::Instant::now() + SUMMARY_INTERVAL;
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(RecvError::Lagged(missed)) => {
                tracing::debug!(missed, "event log lagging");
                continue;
            }
            Err(RecvError::Closed) => return,
        };
        match event {
            Event::SeedingStopped => tracing::info!("seeding stopped"),
            Event::ConfigChanged {
                config,
                restart_required,
            } => tracing::info!(
                min_upload_rate = config.min_upload_rate,
                max_upload_rate = config.max_upload_rate,
                simultaneous_seed = config.simultaneous_seed,
                client = %config.client,
                restart_required,
                "configuration changed"
            ),
            Event::ClientsChanged { available_clients } => {
                tracing::debug!(count = available_clients.len(), "client profiles changed");
            }
            Event::TorrentAdded { torrent } => tracing::info!(
                torrent = %Escaped(&torrent.name),
                info_hash = %torrent.info_hash,
                size = %output::bytes(torrent.size),
                "torrent added"
            ),
            Event::TorrentUpdated { torrent } => {
                let Some(last) = &torrent.last_announce else {
                    continue;
                };
                let key = (last.at, last.event, last.ok);
                if announces.insert(torrent.info_hash, key) == Some(key) {
                    continue;
                }
                // Failures are logged by the engine itself.
                if last.ok {
                    tracing::info!(
                        torrent = %Escaped(&torrent.name),
                        event = ?last.event,
                        uploaded = %output::bytes(torrent.uploaded),
                        seeders = torrent.seeders,
                        leechers = torrent.leechers,
                        interval = torrent.interval,
                        "announced"
                    );
                }
            }
            Event::TorrentRemoved { info_hash, .. } => {
                announces.remove(&info_hash);
            }
            Event::Stats {
                global_speed,
                total_uploaded,
                torrents,
            } => {
                tracing::trace!(speed = global_speed.get(), total_uploaded, "stats");
                if tokio::time::Instant::now() >= next_summary {
                    next_summary += SUMMARY_INTERVAL;
                    tracing::info!(
                        speed = %output::speed(global_speed.get()),
                        uploaded = %output::bytes(total_uploaded),
                        active = torrents.len(),
                        "seeding"
                    );
                }
            }
            // Logged by the engine when they happen.
            Event::SeedingStarted { .. } | Event::Notice { .. } => {}
        }
    }
}
