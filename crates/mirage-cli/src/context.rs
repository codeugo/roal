//! What every command needs: the data directory, output painters, and how to reach the running
//! instance.

use std::path::PathBuf;

use anyhow::Context as _;
use mirage_core::DataDir;

use crate::cli::{ColorMode, ConnectArgs, read_token_file};
use crate::client::ApiClient;
use crate::error::Failure;
use crate::instance;
use crate::output::Painter;

/// Shared command context.
#[derive(Debug)]
pub(crate) struct Ctx {
    pub(crate) data_dir: DataDir,
    /// Colors for stdout.
    pub(crate) out: Painter,
    /// Colors for stderr.
    pub(crate) err: Painter,
}

impl Ctx {
    pub(crate) fn new(data_dir: Option<PathBuf>, color: ColorMode) -> anyhow::Result<Self> {
        let root = match data_dir {
            Some(dir) => dir,
            None => DataDir::default_location().ok_or_else(|| {
                Failure::usage("cannot determine the configuration directory of this system")
                    .hint("pass --data-dir <DIR> or set MIRAGE_DATA_DIR")
            })?,
        };
        Ok(Self {
            data_dir: DataDir::new(root),
            out: Painter::stdout(color),
            err: Painter::stderr(color),
        })
    }

    /// The running instance if there is one, else `None` (work on the data directory).
    ///
    /// With `--url`, the remote instance is always used. Otherwise the data directory's lock is
    /// checked before anything else: an `instance.json` whose engine is gone (a crash) is stale,
    /// and is removed without contacting the URL it names, where another program may listen now
    /// and would receive the token. The token is only sent once `/health` answered (without it).
    pub(crate) async fn instance(
        &self,
        connect: &ConnectArgs,
    ) -> anyhow::Result<Option<ApiClient>> {
        if let Some(url) = &connect.url {
            let token = match (&connect.token, &connect.token_file) {
                (Some(token), _) => token.clone(),
                (None, Some(path)) => {
                    read_token_file(path).map_err(|error| Failure::usage(format!("{error:#}")))?
                }
                (None, None) => {
                    return Err(Failure::usage("--url needs the instance's token")
                        .hint("pass --token-file <PATH> or --token <TOKEN>, or set MIRAGE_TOKEN")
                        .into());
                }
            };
            let client = ApiClient::new(url, token)?;
            if client.sends_token_in_clear() {
                tracing::warn!(
                    "the token is sent over plain HTTP to {}: anyone on the way can read it; use https:// (a TLS-terminating reverse proxy)",
                    client.url()
                );
            }
            return Ok(Some(client));
        }
        match self.data_dir.is_locked() {
            Ok(true) => {}
            Ok(false) => {
                instance::remove_stale(&self.data_dir);
                return Ok(None);
            }
            Err(error) => {
                if !self.data_dir.instance_file().exists() {
                    return Ok(None);
                }
                return Err(Failure::not_running(format!(
                    "cannot tell whether the instance in {} is still running: {error}",
                    self.data_dir.instance_file().display()
                ))
                .hint("pass --url and --token-file to reach it explicitly")
                .into());
            }
        }
        // Locked without instance.json: an engine without control endpoint (the desktop app).
        let Some(info) = instance::read(&self.data_dir) else {
            return Ok(None);
        };
        let client = ApiClient::new(&info.url, info.token)
            .with_context(|| format!("invalid {}", self.data_dir.instance_file().display()))?;
        match client.health().await {
            Ok(()) => Ok(Some(client)),
            Err(error) if error.is_unreachable() => Err(Failure::not_running(format!(
                "the instance running on this data directory (pid {}) does not answer at {}",
                info.pid, info.url
            ))
            .hint("it may be starting or stopping; try again in a moment")
            .into()),
            Err(error) => Err(error.into()),
        }
    }

    /// The running instance; fails with exit status 3 when there is none, or when the engine on
    /// the data directory has no control endpoint (the desktop app).
    pub(crate) async fn require_instance(
        &self,
        connect: &ConnectArgs,
    ) -> anyhow::Result<ApiClient> {
        if let Some(client) = self.instance(connect).await? {
            return Ok(client);
        }
        if instance::is_running(&self.data_dir) {
            return Err(Failure::not_running(format!(
                "Mirage is running on {} without a control endpoint (the desktop app, or `mirage run --no-control`)",
                self.data_dir.root().display()
            ))
            .hint(
                "control it from its own window or tray icon; `mirage torrents` and `mirage config` still work on this data directory and are applied live",
            )
            .into());
        }
        Err(Failure::not_running(format!(
            "no Mirage instance is running on {}",
            self.data_dir.root().display()
        ))
        .hint(
            "start one with `mirage run` (or `mirage serve`), or pass --url to reach a remote one",
        )
        .into())
    }

    /// Whether an engine without control endpoint (the desktop app, `mirage run --no-control`)
    /// runs on the data directory. Meaningful once [`Ctx::instance`] returned `None`: file
    /// commands then change files that engine watches.
    pub(crate) fn engine_without_control(&self) -> bool {
        instance::is_running(&self.data_dir)
    }
}
