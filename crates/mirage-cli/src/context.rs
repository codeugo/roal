//! What every command needs: the data directory, output painters, and how to reach the running
//! instance.

use std::path::PathBuf;

use anyhow::Context as _;
use mirage_core::DataDir;

use crate::cli::{ColorMode, ConnectArgs};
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
            None => default_data_dir().ok_or_else(|| {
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
    /// With `--url`, the remote instance is always used. A stale `instance.json` (left by a
    /// crash) is removed.
    pub(crate) async fn instance(
        &self,
        connect: &ConnectArgs,
    ) -> anyhow::Result<Option<ApiClient>> {
        if let Some(url) = &connect.url {
            let token = connect.token.clone().ok_or_else(|| {
                Failure::usage("--url needs the instance's token")
                    .hint("pass --token <TOKEN> or set MIRAGE_TOKEN")
            })?;
            return Ok(Some(ApiClient::new(url, token)?));
        }
        let Some(info) = instance::read(&self.data_dir) else {
            return Ok(None);
        };
        let client = ApiClient::new(&info.url, info.token)
            .with_context(|| format!("invalid {}", self.data_dir.instance_file().display()))?;
        match client.get::<serde_json::Value>("/health").await {
            Ok(_) => Ok(Some(client)),
            Err(error) if error.is_unreachable() => {
                if instance::is_running(&self.data_dir) {
                    Err(Failure::not_running(format!(
                        "the instance running on this data directory (pid {}) does not answer at {}",
                        info.pid, info.url
                    ))
                    .hint("it may be starting or stopping; try again in a moment")
                    .into())
                } else {
                    instance::remove_stale(&self.data_dir);
                    Ok(None)
                }
            }
            Err(error) => Err(error.into()),
        }
    }

    /// The running instance; fails with exit status 3 when there is none.
    pub(crate) async fn require_instance(
        &self,
        connect: &ConnectArgs,
    ) -> anyhow::Result<ApiClient> {
        self.instance(connect).await?.ok_or_else(|| {
            Failure::not_running(format!(
                "no Mirage instance is running on {}",
                self.data_dir.root().display()
            ))
            .hint("start one with `mirage run` (or `mirage serve`), or pass --url to reach a remote one")
            .into()
        })
    }
}

/// `<platform config dir>/mirage`.
pub(crate) fn default_data_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.config_dir().join("mirage"))
}
