//! The seeding engine: a single actor task that owns all state, driven by commands from
//! [`EngineHandle`]s and publishing [`Event`]s.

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

/// Tunables of an [`Engine`]. `EngineOptions::default()` is what production uses; tests shorten
/// the timings.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct EngineOptions {
    /// Values for `{java}`, `{os}`, `{locale}` header placeholders (`None`: detect).
    pub header_environment: Option<HeaderEnvironment>,
    /// Peer listening port reported to trackers. `None`: the port of earlier runs, kept in
    /// `<data-dir>/state.json` (real clients keep one port across restarts); the first time, or if
    /// it cannot be bound any more, the first free port from a random starting point in
    /// 49152..=65534, which is then saved. An explicit port is not saved.
    ///
    /// The port is bound for the lifetime of the engine, for TCP and, when possible, for UDP
    /// (UDP tracker traffic leaves from it, like libtorrent's and Transmission's).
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

/// Builds the tracker transport of a session from its proxy and the engine's UDP endpoint.
pub(crate) type AnnouncerFactory = Arc<
    dyn Fn(Option<ProxyUrl>, Option<Arc<udp::Endpoint>>) -> Result<Arc<dyn Announcer>, TrackerError>
        + Send
        + Sync,
>;

/// How the engine reaches the outside world (replaced by fakes in tests).
#[derive(Clone)]
pub(crate) struct Backend {
    pub(crate) announcers: AnnouncerFactory,
    /// The global IPv6 address the OS would use to reach the Internet (`{ipv6}`).
    pub(crate) local_ipv6: fn() -> Option<Ipv6Addr>,
}

fn real_backend(options: &EngineOptions) -> Backend {
    let (connect_timeout, request_timeout) = (options.connect_timeout, options.request_timeout);
    let udp = UdpSettings {
        base_timeout: options.udp_timeout,
        max_attempts: options.udp_max_attempts,
    };
    Backend {
        announcers: Arc::new(move |proxy, udp_endpoint| {
            let client = TrackerClient::new(TransportSettings {
                proxy,
                connect_timeout,
                request_timeout,
                udp,
                udp_endpoint,
                extra_roots: Vec::new(),
            })?;
            Ok(Arc::new(client) as Arc<dyn Announcer>)
        }),
        local_ipv6: net::local_global_ipv6,
    }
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
    SetPaused {
        info_hash: InfoHash,
        paused: bool,
        reply: oneshot::Sender<Result<()>>,
    },
    AnnounceLog(InfoHash, oneshot::Sender<Result<Vec<AnnounceRecord>>>),
    Shutdown(oneshot::Sender<Result<()>>),
}

/// Entry point: spawns the engine actor.
#[derive(Debug)]
pub struct Engine;

impl Engine {
    /// Takes the data directory's lock ([`InstanceLock`]), prepares the directory
    /// ([`DataDir::ensure`]), loads the configuration, scans the torrents directory, binds the
    /// peer port and spawns the engine. Seeding does not start until [`EngineHandle::start`].
    ///
    /// Fails with [`Error::Conflict`] if another engine, in this process or another one, runs on
    /// the same data directory. The lock is held until the engine has shut down (it is released
    /// before [`EngineHandle::shutdown`] returns) or its process exits.
    ///
    /// Must be called within a Tokio runtime.
    ///
    /// [`InstanceLock`]: crate::InstanceLock
    pub async fn spawn(data_dir: DataDir, options: EngineOptions) -> Result<EngineHandle> {
        let backend = real_backend(&options);
        Self::spawn_with(data_dir, options, backend).await
    }

    pub(crate) async fn spawn_with(
        data_dir: DataDir,
        options: EngineOptions,
        backend: Backend,
    ) -> Result<EngineHandle> {
        let (events, _) = broadcast::channel(options.event_capacity.max(16));
        let (commands, receiver) = mpsc::channel(64);
        let torrents_dir: Arc<Path> = Arc::from(data_dir.torrents_dir());
        actor::Actor::spawn(data_dir, options, backend, events.clone(), receiver).await?;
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
    /// Fails with `Conflict` if a torrent with the same info hash is already present. Parsing
    /// runs on the blocking thread pool.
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

    /// [`EngineHandle::add_torrent`] for a torrent already parsed (it is not parsed again).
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

    /// Removes a torrent: sends `stopped` if it was active and deletes its file.
    pub async fn remove_torrent(&self, info_hash: InfoHash) -> Result<()> {
        self.request(|tx| Command::Remove(info_hash, tx)).await?
    }

    /// Pauses a torrent: an active one sends `stopped` and frees its slot for another torrent.
    /// A paused torrent stays in the list ([`Torrent::paused`]) but is never seeded, and the
    /// engine never removes it by itself (ratio target, no leechers, failures). The pause is kept
    /// in `state.json` across restarts, and dropped when the torrent leaves the list. Starting and
    /// stopping seeding leave it alone. Idempotent; fails with `NotFound` for an unknown torrent.
    pub async fn pause_torrent(&self, info_hash: InfoHash) -> Result<()> {
        self.set_paused(info_hash, true).await
    }

    /// Resumes a paused torrent: it seeds again, at once if a slot is free, otherwise when one
    /// frees up. Idempotent; fails with `NotFound` for an unknown torrent.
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

    /// The announce log of a torrent, newest first: its last
    /// [`ANNOUNCE_LOG_LEN`](crate::model::ANNOUNCE_LOG_LEN) announces of this run of the engine
    /// (the log is kept in memory only, and dropped when the torrent leaves the list). Fails with
    /// `NotFound` for an unknown torrent.
    pub async fn announce_log(&self, info_hash: InfoHash) -> Result<Vec<AnnounceRecord>> {
        self.request(|reply| Command::AnnounceLog(info_hash, reply))
            .await?
    }

    /// Graceful shutdown: stops seeding (with `stopped` announces) and terminates the engine.
    /// Once it returns, the peer port and the data directory are free again.
    pub async fn shutdown(self) -> Result<()> {
        match self.request(Command::Shutdown).await {
            Err(Error::EngineStopped) => Ok(()),
            other => other?,
        }
    }
}
