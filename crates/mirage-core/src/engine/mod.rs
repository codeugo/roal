//! The seeding engine: a single actor task that owns all state, driven by commands from
//! [`EngineHandle`]s and publishing [`Event`]s.

mod actor;
mod net;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{broadcast, mpsc, oneshot};

use crate::config::Config;
use crate::data_dir::DataDir;
use crate::error::{Error, Result};
use crate::library;
use crate::metainfo::{MAX_TORRENT_FILE_SIZE, Metainfo};
use crate::model::{Event, Snapshot, Torrent};
use crate::profile::HeaderEnvironment;
use crate::tracker::{Announcer, TrackerClient, TrackerError, TransportSettings, udp::UdpSettings};
use crate::types::InfoHash;
use crate::url::ProxyUrl;

/// Tunables of an [`Engine`]. `EngineOptions::default()` is what production uses; tests shorten
/// the timings.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct EngineOptions {
    /// Values for `{java}`, `{os}`, `{locale}` header placeholders (`None`: detect).
    pub header_environment: Option<HeaderEnvironment>,
    /// Peer listening port reported to trackers (`None`: the first free port from a random
    /// starting point in 49152..=65534). The port is bound for the lifetime of the engine.
    pub listen_port: Option<u16>,
    /// Discover external addresses when the profile's query uses `{ip}` / `{ipv6}`.
    pub ip_discovery: bool,
    /// Watch the torrents and clients directories for changes.
    pub watch_filesystem: bool,
    /// Seed for the random generator (peer ids, keys, speeds, torrent selection).
    pub rng_seed: Option<u64>,
    /// Period of `stats` events while seeding.
    pub stats_interval: Duration,
    /// Period after which a new random global speed is drawn (JOAL: 20 minutes).
    pub speed_refresh_interval: Duration,
    /// Lower bound applied to tracker intervals.
    pub min_announce_interval: Duration,
    /// First retry delay after a failed announce of a torrent without known interval (doubled at
    /// each further failure). Torrents with a known interval retry after that interval (JOAL).
    pub retry_base_delay: Duration,
    /// Failed announces in a row after which a torrent is archived (JOAL: 5).
    pub max_consecutive_failures: u32,
    /// Deadline for the `stopped` announces sent when seeding stops.
    pub stop_timeout: Duration,
    /// Announces in flight at the same time.
    pub max_concurrent_announces: usize,
    /// TCP connect (and TLS / proxy handshake) timeout.
    pub connect_timeout: Duration,
    /// Timeout of one HTTP request/response exchange.
    pub request_timeout: Duration,
    /// First UDP retransmission timeout (BEP 15: 15 s, doubled at each attempt).
    pub udp_timeout: Duration,
    /// UDP attempts before giving up.
    pub udp_max_attempts: u32,
    /// Period of full rescans of the torrents directory (in addition to watching).
    pub rescan_interval: Duration,
    /// How long an invalid `.torrent` must stay unchanged before it is archived.
    pub invalid_torrent_grace: Duration,
    /// Capacity of the event channel; slow subscribers miss events beyond it.
    pub event_capacity: usize,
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
            speed_refresh_interval: Duration::from_secs(20 * 60),
            min_announce_interval: Duration::from_secs(60),
            retry_base_delay: Duration::from_secs(5),
            max_consecutive_failures: 5,
            stop_timeout: Duration::from_secs(10),
            max_concurrent_announces: 16,
            connect_timeout: Duration::from_secs(10),
            request_timeout: Duration::from_secs(30),
            udp_timeout: Duration::from_secs(15),
            udp_max_attempts: 3,
            rescan_interval: Duration::from_secs(30),
            invalid_torrent_grace: Duration::from_secs(2),
            event_capacity: 1024,
        }
    }
}

/// Builds the tracker transport of a session (replaced by fakes in tests).
pub(crate) type AnnouncerFactory =
    Arc<dyn Fn(Option<ProxyUrl>) -> Result<Arc<dyn Announcer>, TrackerError> + Send + Sync>;

fn real_announcers(options: &EngineOptions) -> AnnouncerFactory {
    let (connect_timeout, request_timeout) = (options.connect_timeout, options.request_timeout);
    let udp = UdpSettings {
        base_timeout: options.udp_timeout,
        max_attempts: options.udp_max_attempts,
    };
    Arc::new(move |proxy| {
        let client = TrackerClient::new(TransportSettings {
            proxy,
            connect_timeout,
            request_timeout,
            udp,
            extra_roots: Vec::new(),
        })?;
        Ok(Arc::new(client) as Arc<dyn Announcer>)
    })
}

/// Commands sent by handles to the actor.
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
    Shutdown(oneshot::Sender<Result<()>>),
}

/// Entry point: spawns the engine actor.
#[derive(Debug)]
pub struct Engine;

impl Engine {
    /// Prepares the data directory ([`DataDir::ensure`]), loads the configuration, scans the
    /// torrents directory, binds the peer port and spawns the engine. Seeding does not start
    /// until [`EngineHandle::start`].
    ///
    /// Must be called within a Tokio runtime.
    pub async fn spawn(data_dir: DataDir, options: EngineOptions) -> Result<EngineHandle> {
        let factory = real_announcers(&options);
        Self::spawn_with(data_dir, options, factory).await
    }

    pub(crate) async fn spawn_with(
        data_dir: DataDir,
        options: EngineOptions,
        factory: AnnouncerFactory,
    ) -> Result<EngineHandle> {
        let (events, _) = broadcast::channel(options.event_capacity.max(16));
        let (commands, receiver) = mpsc::channel(64);
        let torrents_dir: Arc<Path> = Arc::from(data_dir.torrents_dir());
        actor::Actor::spawn(data_dir, options, factory, events.clone(), receiver).await?;
        Ok(EngineHandle {
            commands,
            events,
            torrents_dir,
        })
    }
}

/// A cheap, cloneable handle to a running engine.
#[derive(Debug, Clone)]
pub struct EngineHandle {
    commands: mpsc::Sender<Command>,
    events: broadcast::Sender<Event>,
    torrents_dir: Arc<Path>,
}

impl EngineHandle {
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

    /// Subscribes to engine events. Pair with [`EngineHandle::snapshot`] after subscribing to
    /// get a consistent view; on `RecvError::Lagged`, take a fresh snapshot.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Starts seeding (no-op when already seeding). Re-reads `config.json` first.
    pub async fn start(&self) -> Result<()> {
        self.request(Command::Start).await?
    }

    /// Stops seeding (no-op when stopped): sends `stopped` announces, bounded by
    /// [`EngineOptions::stop_timeout`], and returns once they are done.
    pub async fn stop(&self) -> Result<()> {
        self.request(Command::Stop).await?
    }

    /// Validates, saves and applies a configuration; returns it as applied.
    pub async fn update_config(&self, config: Config) -> Result<Config> {
        self.request(|tx| Command::UpdateConfig(config, tx)).await?
    }

    /// Validates a `.torrent` and writes it into the torrents directory.
    ///
    /// `file_name` is only a hint: it is sanitized, and a unique name is chosen on collision.
    /// Fails with `Conflict` if a torrent with the same info hash is already present.
    pub async fn add_torrent(&self, file_name: &str, bytes: Vec<u8>) -> Result<Torrent> {
        if bytes.len() > MAX_TORRENT_FILE_SIZE {
            return Err(Error::PayloadTooLarge {
                size: bytes.len(),
                limit: MAX_TORRENT_FILE_SIZE,
            });
        }
        let metainfo = Metainfo::from_bytes(&bytes)?;
        let info_hash = metainfo.info_hash();
        if self.request(|tx| Command::Contains(info_hash, tx)).await? {
            return Err(Error::Conflict(format!(
                "torrent {info_hash} is already present"
            )));
        }
        let dir = Arc::clone(&self.torrents_dir);
        let name = library::sanitize_file_name(file_name, metainfo.name());
        let path = tokio::task::spawn_blocking(move || library::write_new(&dir, &name, &bytes))
            .await
            .map_err(|e| Error::io("cannot write torrent", std::io::Error::other(e)))??;
        let result = self
            .request(|reply| Command::Register {
                path: path.clone(),
                metainfo,
                reply,
            })
            .await?;
        if matches!(result, Err(Error::Conflict(_))) {
            let _ = tokio::fs::remove_file(&path).await;
        }
        result
    }

    /// Removes a torrent: sends `stopped` if it was active and moves its file to
    /// `torrents/archived/`.
    pub async fn remove_torrent(&self, info_hash: InfoHash) -> Result<()> {
        self.request(|tx| Command::Remove(info_hash, tx)).await?
    }

    /// Graceful shutdown: stops seeding (with `stopped` announces) and terminates the engine.
    pub async fn shutdown(self) -> Result<()> {
        match self.request(Command::Shutdown).await {
            Err(Error::EngineStopped) => Ok(()),
            other => other?,
        }
    }
}
