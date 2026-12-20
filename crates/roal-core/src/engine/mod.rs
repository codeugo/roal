mod actor;
mod net;
#[cfg(test)]
mod tests;

use std::net::Ipv6Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{broadcast, mpsc, oneshot};

use crate::config::Config;
use crate::data_dir::DataDir;
use crate::error::{Error, Result};
use crate::library;
use crate::metainfo::{MAX_TORRENT_FILE_SIZE, Metainfo, ParsedTorrent};
use crate::model::{AnnounceRecord, Event, Snapshot, Torrent};
use crate::profile::HeaderEnvironment;
use crate::tracker::udp::{self, UdpSettings};
use crate::tracker::{Announcer, TrackerClient, TrackerError, TransportSettings};
use crate::types::InfoHash;
use crate::url::ProxyUrl;

/// Engine tunables; the default is production.
#[derive(Debug, Clone)]
pub struct EngineOptions {
    /// Header placeholder values (`None`: detect).
    pub header_environment: Option<HeaderEnvironment>,
    /// Peer port (`None`: the saved one, else a random free one).
    pub listen_port: Option<u16>,
    /// Discover external addresses for `{ip}` / `{ipv6}`.
    pub ip_discovery: bool,
    /// Watch the torrents and clients directories.
    pub watch_filesystem: bool,
    /// Random generator seed.
    pub rng_seed: Option<u64>,
    /// Period of `stats` events.
    pub stats_interval: Duration,
    /// Lower bound on tracker intervals.
    pub min_announce_interval: Duration,
    /// First UDP retransmission timeout (doubled per attempt).
    pub udp_timeout: Duration,
    /// Period of full torrents directory rescans.
    pub rescan_interval: Duration,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            header_environment: None,
            listen_port: None,
            ip_discovery: true,
            watch_filesystem: true,
            rng_seed: None,
            stats_interval: Duration::from_secs(5),
            min_announce_interval: Duration::from_secs(60),
            udp_timeout: Duration::from_secs(15),
            rescan_interval: Duration::from_secs(30),
        }
    }
}

const EVENT_CAPACITY: usize = 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const UDP_MAX_ATTEMPTS: u32 = 3;

pub(crate) type AnnouncerFactory = Arc<
    dyn Fn(Option<ProxyUrl>, Option<Arc<udp::Endpoint>>) -> Result<Arc<dyn Announcer>, TrackerError>
        + Send
        + Sync,
>;

/// How the engine reaches the outside world (faked in tests).
#[derive(Clone)]
pub(crate) struct Backend {
    pub(crate) announcers: AnnouncerFactory,
    pub(crate) local_ipv6: fn() -> Option<Ipv6Addr>,
}

fn real_backend(options: &EngineOptions) -> Backend {
    let udp = UdpSettings {
        base_timeout: options.udp_timeout,
        max_attempts: UDP_MAX_ATTEMPTS,
    };
    Backend {
        announcers: Arc::new(move |proxy, udp_endpoint| {
            let client = TrackerClient::new(TransportSettings {
                proxy,
                connect_timeout: CONNECT_TIMEOUT,
                request_timeout: REQUEST_TIMEOUT,
                udp,
                udp_endpoint,
                extra_roots: Vec::new(),
            })?;
            Ok(Arc::new(client) as Arc<dyn Announcer>)
        }),
        local_ipv6: net::local_global_ipv6,
    }
}

pub(crate) enum Command {
    Snapshot(oneshot::Sender<Snapshot>),
    Start(oneshot::Sender<Result<()>>),
    Stop(oneshot::Sender<Result<()>>),
    UpdateConfig(Config, oneshot::Sender<Result<Config>>),
    Contains(InfoHash, oneshot::Sender<bool>),
    Register {
        path: PathBuf,
        metainfo: Metainfo,
        reply: oneshot::Sender<Result<Torrent>>,
    },
    Remove(InfoHash, oneshot::Sender<Result<()>>),
    SetPaused {
        info_hash: InfoHash,
        paused: bool,
        reply: oneshot::Sender<Result<()>>,
    },
    AnnounceLog(InfoHash, oneshot::Sender<Result<Vec<AnnounceRecord>>>),
    Shutdown(oneshot::Sender<Result<()>>),
}

/// A cheap, cloneable handle to a running engine.
#[derive(Debug, Clone)]
pub struct EngineHandle {
    commands: mpsc::Sender<Command>,
    events: broadcast::WeakSender<Event>,
    torrents_dir: Arc<Path>,
}

impl EngineHandle {
    /// Locks the data directory and spawns a stopped engine; `Conflict` if already locked.
    pub async fn spawn(data_dir: DataDir, options: EngineOptions) -> Result<Self> {
        let backend = real_backend(&options);
        Self::spawn_with(data_dir, options, backend).await
    }

    pub(crate) async fn spawn_with(
        data_dir: DataDir,
        options: EngineOptions,
        backend: Backend,
    ) -> Result<Self> {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let (commands, receiver) = mpsc::channel(64);
        let torrents_dir: Arc<Path> = Arc::from(data_dir.torrents_dir());
        let weak = events.downgrade();
        actor::Actor::spawn(data_dir, options, backend, events, receiver).await?;
        Ok(Self {
            commands,
            events: weak,
            torrents_dir,
        })
    }

    async fn request<T>(&self, make: impl FnOnce(oneshot::Sender<T>) -> Command) -> Result<T> {
        let (tx, rx) = oneshot::channel();
        self.commands
            .send(make(tx))
            .await
            .map_err(|_| Error::EngineStopped)?;
        rx.await.map_err(|_| Error::EngineStopped)
    }

    /// The full current state.
    pub async fn snapshot(&self) -> Result<Snapshot> {
        self.request(Command::Snapshot).await
    }

    /// Engine events; on `Lagged`, take a fresh snapshot. `Closed` once the engine is gone.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        match self.events.upgrade() {
            Some(events) => events.subscribe(),
            None => broadcast::channel(1).1,
        }
    }

    /// Re-reads `config.json` and starts seeding.
    pub async fn start(&self) -> Result<()> {
        self.request(Command::Start).await?
    }

    /// Stops seeding once `stopped` announces are sent.
    pub async fn stop(&self) -> Result<()> {
        self.request(Command::Stop).await?
    }

    /// Validates, saves and applies a configuration.
    pub async fn update_config(&self, config: Config) -> Result<Config> {
        self.request(|tx| Command::UpdateConfig(config, tx)).await?
    }

    /// Validates a `.torrent` and writes it into the torrents directory.
    pub async fn add_torrent(&self, file_name: &str, bytes: Vec<u8>) -> Result<Torrent> {
        if bytes.len() > MAX_TORRENT_FILE_SIZE {
            return Err(Error::PayloadTooLarge {
                size: bytes.len(),
                limit: MAX_TORRENT_FILE_SIZE,
            });
        }
        let torrent = ParsedTorrent::parse_blocking_task(bytes).await?;
        self.add_parsed_torrent(file_name, torrent).await
    }

    /// Whether a torrent with this info hash is in the list.
    pub async fn contains(&self, info_hash: InfoHash) -> Result<bool> {
        self.request(|tx| Command::Contains(info_hash, tx)).await
    }

    /// [`EngineHandle::add_torrent`] for an already parsed torrent.
    pub async fn add_parsed_torrent(
        &self,
        file_name: &str,
        torrent: ParsedTorrent,
    ) -> Result<Torrent> {
        let (bytes, metainfo) = torrent.into_parts();
        let info_hash = metainfo.info_hash();
        if self.contains(info_hash).await? {
            return Err(Error::Conflict(format!(
                "torrent {info_hash} is already present"
            )));
        }
        let dir = Arc::clone(&self.torrents_dir);
        let (file_name, fallback) = (file_name.to_owned(), metainfo.name().to_owned());
        let path = tokio::task::spawn_blocking(move || {
            library::write_new(&dir, &file_name, &fallback, &bytes)
        })
        .await
        .map_err(|e| Error::io("cannot write torrent", std::io::Error::other(e)))??;
        let result = self
            .request(|reply| Command::Register {
                path: path.clone(),
                metainfo,
                reply,
            })
            .await?;
        // Added meanwhile by someone else: our copy is a duplicate.
        if matches!(result, Err(Error::Conflict(_)))
            && let Err(error) = tokio::fs::remove_file(&path).await
        {
            tracing::warn!(%error, path = %path.display(), "cannot remove a duplicate torrent");
        }
        result
    }

    /// Removes a torrent: sends `stopped` if it was active and deletes its file.
    pub async fn remove_torrent(&self, info_hash: InfoHash) -> Result<()> {
        self.request(|tx| Command::Remove(info_hash, tx)).await?
    }

    /// Pauses a torrent, persistently, freeing its slot.
    pub async fn pause_torrent(&self, info_hash: InfoHash) -> Result<()> {
        self.set_paused(info_hash, true).await
    }

    /// Resumes a paused torrent.
    pub async fn resume_torrent(&self, info_hash: InfoHash) -> Result<()> {
        self.set_paused(info_hash, false).await
    }

    async fn set_paused(&self, info_hash: InfoHash, paused: bool) -> Result<()> {
        self.request(|reply| Command::SetPaused {
            info_hash,
            paused,
            reply,
        })
        .await?
    }

    /// A torrent's in-memory announce log, newest first.
    pub async fn announce_log(&self, info_hash: InfoHash) -> Result<Vec<AnnounceRecord>> {
        self.request(|reply| Command::AnnounceLog(info_hash, reply))
            .await?
    }

    /// Stops seeding and terminates the engine, freeing port and lock.
    pub async fn shutdown(self) -> Result<()> {
        match self.request(Command::Shutdown).await {
            Err(Error::EngineStopped) => Ok(()),
            other => other?,
        }
    }
}
