//! The engine actor: owns every piece of mutable state; nothing is shared behind locks.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rand::SeedableRng;
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use tokio::sync::{Semaphore, broadcast, mpsc, oneshot};
use tokio::task::{AbortHandle, JoinHandle, JoinSet};
use tokio::time::{Instant, sleep_until};

use super::{AnnouncerFactory, Backend, Command, EngineOptions, net};
use crate::bandwidth::{self, Meter};
use crate::config::Config;
use crate::data_dir::DataDir;
use crate::error::{Error, Result};
use crate::library::{self, DirChange, ScanCache, ScanOutcome, Watcher};
use crate::lock::InstanceLock;
use crate::metainfo::Metainfo;
use crate::model::{
    ANNOUNCE_LOG_LEN, AnnounceEvent, AnnounceOutcome, AnnounceRecord, ClientInfo, Event,
    LastAnnounce, NoticeLevel, RemovalReason, Snapshot, Torrent, TorrentStats,
};
use crate::profile::{ClientProfile, Emulator, HeaderEnvironment};
use crate::state::State;
use crate::text::Escaped;
use crate::tracker::udp::Endpoint;
use crate::tracker::{AnnounceRequest, AnnounceResponse, Announcer, TrackerError};
use crate::types::{BytesPerSecond, InfoHash, Timestamp};
use crate::url::{Scheme, TrackerUrl};

/// Longest interval honoured, whatever the tracker says.
const MAX_ANNOUNCE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// First retry delay after a failed announce of a torrent without known interval (doubled at each
/// further failure). Torrents with a known interval retry after that interval (JOAL).
const RETRY_BASE_DELAY: Duration = Duration::from_secs(5);
/// Longest retry delay after failures.
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60 * 60);
/// Failed announces in a row after which a torrent is archived (JOAL: 5).
const MAX_CONSECUTIVE_FAILURES: u32 = 5;
/// Announces in flight at the same time.
const MAX_CONCURRENT_ANNOUNCES: usize = 16;
/// Deadline for the `stopped` announces sent when seeding stops.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// Period after which a new random global speed is drawn (JOAL: 20 minutes).
const SPEED_REFRESH_INTERVAL: Duration = Duration::from_secs(20 * 60);
/// How long an invalid `.torrent` must stay unchanged before it is archived.
const INVALID_TORRENT_GRACE: Duration = Duration::from_secs(2);
/// External address refresh period (JOAL: 90 minutes for `{ip}`; `{ipv6}` follows it too).
const IP_REFRESH: Duration = Duration::from_secs(90 * 60);
/// Delay used to coalesce bursts of file system notifications.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// The result of one announce.
type Outcome = Result<AnnounceResponse, TrackerError>;

/// Messages from tasks spawned by the actor.
enum Internal {
    Announced {
        meta: AnnounceMeta,
        result: Outcome,
        exchange: Exchange,
    },
    /// The task `id` of a torrent's lane ended (see [`Lane`]).
    LaneIdle {
        info_hash: InfoHash,
        id: u64,
    },
    StopDone,
    ScanDone {
        cache: ScanCache,
        outcome: Result<ScanOutcome>,
        scan_seq: u64,
    },
    Ipv4 {
        generation: u64,
        ip: Option<Ipv4Addr>,
    },
}

/// Identifies what an announce result belongs to, so stale results are ignored.
#[derive(Debug, Clone, Copy)]
struct AnnounceMeta {
    generation: u64,
    activation: u64,
    info_hash: InfoHash,
    event: AnnounceEvent,
    tracker: usize,
    /// The exact upload of the tracker session when the announce was sent (the request reports
    /// it in whole blocks, see [`bandwidth::reported_upload`]).
    uploaded: u64,
}

/// How an announce went on the wire, for the announce log.
struct Exchange {
    /// When it was sent.
    at: Timestamp,
    /// [`TrackerUrl::origin`] of the tracker.
    tracker: String,
    /// The `uploaded` value of the request.
    uploaded: u64,
    /// Round trip.
    elapsed: Duration,
}

/// Sends an announce, timing it.
async fn exchange(announcer: &dyn Announcer, request: AnnounceRequest) -> (Outcome, Exchange) {
    let tracker = request.url.origin();
    let uploaded = request.uploaded;
    let at = Timestamp::now();
    let sent = Instant::now();
    let result = announcer.announce(request).await;
    let exchange = Exchange {
        at,
        tracker,
        uploaded,
        elapsed: sent.elapsed(),
    };
    (result, exchange)
}

/// The latest announce task of a torrent.
///
/// Announces of one torrent are serialised: every task first waits for the previous one of its
/// lane, so a `stopped` never races an earlier `started` or regular announce (if it landed last,
/// the tracker would keep us registered), and a new `started` never races an earlier `stopped`.
struct Lane {
    id: u64,
    /// Resolves when the task ends: with the outcome of its announce for an announce task; closed
    /// without a value for a `stopped` task, or if the task was cancelled.
    done: oneshot::Receiver<Outcome>,
    abort: AbortHandle,
    /// `(event, tracker index)` of the announce the task sends; `None` for a `stopped` task.
    announce: Option<(AnnounceEvent, usize)>,
}

/// The `stopped` announce(s) of a torrent leaving the swarm, queued behind its previous task.
struct StopJob {
    previous: Option<Lane>,
    /// To the tracker that acknowledged our `started`.
    acknowledged: Option<(AnnounceRequest, AnnounceMeta)>,
    /// To the tracker of a `started` still in flight: sent unless that `started` turns out to
    /// have certainly not registered us.
    unconfirmed: Option<(AnnounceRequest, AnnounceMeta)>,
}

impl StopJob {
    fn len(&self) -> usize {
        usize::from(self.acknowledged.is_some()) + usize::from(self.unconfirmed.is_some())
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Waits for the previous task of the lane (at most `wait`, then cancels it), then sends the
    /// `stopped` announces; their results are reported as [`Internal::Announced`].
    async fn run(
        self,
        announcer: Arc<dyn Announcer>,
        internal: &mpsc::UnboundedSender<Internal>,
        wait: Duration,
        semaphore: Option<Arc<Semaphore>>,
    ) {
        let outcome = wait_previous(self.previous, Some(wait)).await;
        let unconfirmed = self.unconfirmed.filter(|_| match &outcome {
            // Cancelled or timed out: it may have reached the tracker.
            None | Some(Ok(_)) => true,
            Some(Err(error)) => error.may_have_reached(),
        });
        // The semaphore is never closed, so acquiring only fails if it were.
        let _permit = match semaphore {
            Some(semaphore) => semaphore.acquire_owned().await.ok(),
            None => None,
        };
        for (request, meta) in self.acknowledged.into_iter().chain(unconfirmed) {
            let (result, exchange) = exchange(announcer.as_ref(), request).await;
            let _ = internal.send(Internal::Announced {
                meta,
                result,
                exchange,
            });
        }
    }
}

/// Waits for the previous task of a lane, at most `limit` (then cancels it). Returns the outcome
/// of its announce; `None` if it was cancelled or was a `stopped` task.
async fn wait_previous(previous: Option<Lane>, limit: Option<Duration>) -> Option<Outcome> {
    let mut lane = previous?;
    let finished = match limit {
        Some(limit) => tokio::time::timeout(limit, &mut lane.done).await.ok(),
        None => Some((&mut lane.done).await),
    };
    if let Some(outcome) = finished {
        outcome.ok()
    } else {
        tracing::debug!("cancelling an announce still in flight");
        lane.abort.abort();
        None
    }
}

/// Per-torrent state of the current seeding session.
#[derive(Debug, Clone, Default, PartialEq)]
struct SeedState {
    active: bool,
    /// Unique id of the activation (0 = never activated).
    activation: u64,
    meter: Meter,
    /// Exact upload at the last successful announce (what the ratio target is checked against).
    reported: u64,
    speed: BytesPerSecond,
    seeders: Option<u32>,
    leechers: Option<u32>,
    interval: Option<u32>,
    last_announce: Option<LastAnnounce>,
    next_announce: Option<Instant>,
    in_flight: bool,
    failures: u32,
    /// Index into `Entry::trackers` of the tracker in use.
    tracker: usize,
    /// The tracker that acknowledged our `started` announce.
    started_on: Option<usize>,
}

struct Entry {
    path: PathBuf,
    meta: Metainfo,
    /// Every parseable tracker URL of the torrent, tiers flattened, deduplicated.
    all_trackers: Vec<TrackerUrl>,
    /// Trackers usable by the current session (UDP is skipped behind a proxy).
    trackers: Vec<TrackerUrl>,
    /// Insertion sequence number (see scans).
    seq: u64,
    /// Paused by the user: never picked for seeding (kept in `state.json`).
    paused: bool,
    s: SeedState,
    /// The last announces, oldest first (in memory only).
    log: VecDeque<AnnounceRecord>,
}

impl Entry {
    fn new(path: PathBuf, meta: Metainfo, seq: u64, paused: bool) -> Self {
        let mut all_trackers: Vec<TrackerUrl> = Vec::new();
        let mut seen = HashSet::new();
        for url in meta.tracker_urls() {
            if let Ok(url) = TrackerUrl::parse(url)
                && seen.insert(url.clone())
            {
                all_trackers.push(url);
            }
        }
        Self {
            path,
            meta,
            all_trackers,
            trackers: Vec::new(),
            seq,
            paused,
            s: SeedState::default(),
            log: VecDeque::new(),
        }
    }

    fn set_session_trackers(&mut self, proxied: bool) {
        self.trackers = self
            .all_trackers
            .iter()
            .filter(|u| !(proxied && u.scheme() == Scheme::Udp))
            .cloned()
            .collect();
    }

    fn current_tracker(&self) -> Option<&TrackerUrl> {
        let in_use = if self.s.active {
            self.trackers.get(self.s.tracker)
        } else {
            None
        };
        in_use
            .or_else(|| self.trackers.first())
            .or_else(|| self.all_trackers.first())
    }

    fn dto(&self, now: Instant, wall: Timestamp) -> Torrent {
        Torrent {
            info_hash: self.meta.info_hash(),
            name: self.meta.name().to_owned(),
            size: self.meta.size(),
            active: self.s.active,
            paused: self.paused,
            speed: if self.s.active {
                self.s.speed
            } else {
                BytesPerSecond::ZERO
            },
            uploaded: self.s.meter.uploaded(),
            seeders: self.s.seeders,
            leechers: self.s.leechers,
            tracker: self.current_tracker().map(|u| u.host().to_connect_string()),
            interval: self.s.interval,
            last_announce: self.s.last_announce.clone(),
            next_announce_at: self
                .s
                .next_announce
                .filter(|_| self.s.active)
                .map(|at| wall.saturating_add(at.saturating_duration_since(now))),
            consecutive_failures: self.s.failures,
        }
    }
}

struct Session {
    generation: u64,
    client: String,
    proxy: Option<String>,
    profile: Arc<ClientProfile>,
    emulator: Emulator,
    announcer: Arc<dyn Announcer>,
    semaphore: Arc<Semaphore>,
    global_speed: BytesPerSecond,
    total_uploaded: u64,
    last_accrual: Instant,
    next_stats: Instant,
    next_speed_refresh: Instant,
    next_ip_refresh: Option<Instant>,
    /// The profile uses `{ip}` and discovery is enabled.
    discover_ipv4: bool,
    /// The profile uses `{ipv6}`, discovery is enabled and no proxy is used.
    discover_ipv6: bool,
    ipv4: Option<Ipv4Addr>,
    ipv6: Option<Ipv6Addr>,
}

#[derive(Default)]
struct PendingStop {
    stop_waiters: Vec<oneshot::Sender<Result<()>>>,
    start_waiters: Vec<oneshot::Sender<Result<()>>>,
}

struct ScanState {
    /// `None` while a scan runs (the cache is inside the scan task).
    cache: Option<ScanCache>,
    /// A rescan was requested while one was running.
    pending: bool,
    debounce_at: Option<Instant>,
    next_periodic: Instant,
}

pub(crate) struct Actor {
    data_dir: DataDir,
    options: EngineOptions,
    env: HeaderEnvironment,
    factory: AnnouncerFactory,
    local_ipv6: fn() -> Option<Ipv6Addr>,
    /// Exclusive ownership of the data directory, released when the engine has stopped.
    lock: Option<InstanceLock>,
    /// UDP sockets on the peer port, shared by every session.
    udp: Option<Arc<Endpoint>>,
    /// The latest announce task of each torrent (see [`Lane`]).
    lanes: HashMap<InfoHash, Lane>,
    lane_ids: u64,
    events: broadcast::Sender<Event>,
    internal: mpsc::UnboundedSender<Internal>,
    config: Config,
    /// `state.json` as loaded at startup; its paused set follows the torrents (see
    /// [`Actor::save_state`]).
    state: State,
    available_clients: Vec<String>,
    torrents: BTreeMap<InfoHash, Entry>,
    /// Removed torrents whose file could not be archived or deleted: scans leave them out for as
    /// long as the file is there, or they would come back, and announce, at every scan.
    left_behind: HashSet<InfoHash>,
    session: Option<Session>,
    stopping: Option<PendingStop>,
    shutdown_waiters: Vec<oneshot::Sender<Result<()>>>,
    shutting_down: bool,
    finished: bool,
    rng: StdRng,
    port: u16,
    generation: u64,
    activations: u64,
    seq: u64,
    last_total_uploaded: u64,
    scan: ScanState,
    clients_rescan_at: Option<Instant>,
    /// When to re-read `config.json` after it changed on disk (debounced).
    config_reload_at: Option<Instant>,
    accept_task: JoinHandle<()>,
    _watcher: Option<Watcher>,
}

impl Actor {
    pub(crate) async fn spawn(
        data_dir: DataDir,
        options: EngineOptions,
        backend: Backend,
        events: broadcast::Sender<Event>,
        commands: mpsc::Receiver<Command>,
    ) -> Result<()> {
        let dir = data_dir.clone();
        let (lock, config, state, cache, outcome) =
            tokio::task::spawn_blocking(move || -> Result<_> {
                // First, so that a second engine touches nothing.
                let lock = InstanceLock::acquire(&dir)?;
                // Whoever wrote an `instance.json` is gone (we hold the lock): a client must not
                // send its token to whatever now listens on the port it names.
                match std::fs::remove_file(dir.instance_file()) {
                    Ok(()) => tracing::info!("removed a stale instance.json"),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => tracing::warn!(%error, "cannot remove a stale instance.json"),
                }
                dir.ensure()?;
                let config = dir.load_config()?;
                let state = State::load(&dir.state_file());
                let (cache, outcome) = library::scan(
                    &dir.torrents_dir(),
                    ScanCache::default(),
                    INVALID_TORRENT_GRACE,
                );
                Ok((lock, config, state, cache, outcome?))
            })
            .await
            .map_err(|e| Error::io("engine initialization failed", std::io::Error::other(e)))??;

        let env = options
            .header_environment
            .clone()
            .unwrap_or_else(HeaderEnvironment::detect);
        let mut rng = options
            .rng_seed
            .map_or_else(rand::make_rng::<StdRng>, StdRng::seed_from_u64);
        let saved_port = state.peer_port.filter(|_| options.listen_port.is_none());
        let peer = net::bind_peer_port(options.listen_port, saved_port, &mut rng).await?;
        let port = peer.port;
        tracing::info!(port, udp = peer.udp_v4.is_some(), "peer port bound");
        let mut state = state;
        if options.listen_port.is_none() && state.peer_port != Some(port) {
            state.peer_port = Some(port);
            if let Err(error) = state.save(&data_dir.state_file()) {
                tracing::warn!(%error, "cannot save the peer port; another one may be chosen next time");
            }
        }
        let udp = Endpoint::new(peer.udp_v4, peer.udp_v6).map(Arc::new);
        let accept_task = net::spawn_accept_loop(peer.listener);

        let (watch_tx, watch_rx) = mpsc::unbounded_channel();
        let watcher = options
            .watch_filesystem
            .then(|| start_watcher(&data_dir, watch_tx))
            .flatten();
        let watch_rx = watcher.as_ref().map(|_| watch_rx);

        let (internal, internal_rx) = mpsc::unbounded_channel();
        let now = Instant::now();
        let mut actor = Self {
            available_clients: data_dir.available_clients(),
            data_dir,
            env,
            factory: backend.announcers,
            local_ipv6: backend.local_ipv6,
            lock: Some(lock),
            udp,
            lanes: HashMap::new(),
            lane_ids: 0,
            events,
            internal,
            config,
            state,
            torrents: BTreeMap::new(),
            left_behind: HashSet::new(),
            session: None,
            stopping: None,
            shutdown_waiters: Vec::new(),
            shutting_down: false,
            finished: false,
            rng,
            port,
            generation: 0,
            activations: 0,
            seq: 0,
            last_total_uploaded: 0,
            scan: ScanState {
                cache: Some(cache),
                pending: false,
                debounce_at: None,
                next_periodic: now + options.rescan_interval,
            },
            clients_rescan_at: None,
            config_reload_at: None,
            accept_task,
            _watcher: watcher,
            options,
        };
        actor.load(outcome);
        tokio::spawn(actor.run(commands, internal_rx, watch_rx));
        Ok(())
    }

    /// Fills the list from the startup scan. Pauses of torrents that left the directory while no
    /// engine ran are forgotten.
    fn load(&mut self, outcome: ScanOutcome) {
        for (name, reason) in &outcome.archived_invalid {
            tracing::warn!(file = %Escaped(name), reason = %Escaped(reason), "invalid torrent archived");
        }
        for found in outcome.torrents {
            self.insert(found.path, found.metainfo);
        }
        if self
            .state
            .paused
            .iter()
            .any(|hash| !self.torrents.contains_key(hash))
        {
            self.save_state();
        }
    }

    async fn run(
        mut self,
        mut commands: mpsc::Receiver<Command>,
        mut internal: mpsc::UnboundedReceiver<Internal>,
        mut watch: Option<mpsc::UnboundedReceiver<DirChange>>,
    ) {
        let mut commands_open = true;
        while !self.finished {
            let wake = self.next_wake();
            tokio::select! {
                biased;
                Some(message) = internal.recv() => self.on_internal(message),
                command = commands.recv(), if commands_open => {
                    if let Some(command) = command {
                        self.on_command(command);
                    } else {
                        // Every handle is gone: shut down gracefully.
                        commands_open = false;
                        self.begin_shutdown();
                    }
                }
                Some(change) = recv_optional(&mut watch) => self.on_dir_change(change),
                () = sleep_until(wake) => {}
            }
            self.on_timers(Instant::now());
        }
        // Free the port and the data directory before reporting the shutdown, so that a new
        // engine can use them as soon as `shutdown` returns.
        self.accept_task.abort();
        let _ = (&mut self.accept_task).await;
        if let Some(udp) = self.udp.take() {
            udp.close().await;
        }
        drop(self.lock.take());
        tracing::info!("engine stopped");
        for waiter in self.shutdown_waiters.drain(..) {
            let _ = waiter.send(Ok(()));
        }
    }

    fn emit(&self, event: Event) {
        // No subscriber is not an error.
        let _ = self.events.send(event);
    }

    fn notice(&self, level: NoticeLevel, message: String) {
        match level {
            NoticeLevel::Error => tracing::error!("{}", Escaped(&message)),
            NoticeLevel::Warning => tracing::warn!("{}", Escaped(&message)),
            NoticeLevel::Info => tracing::info!("{}", Escaped(&message)),
        }
        self.emit(Event::Notice { level, message });
    }

    // -----------------------------------------------------------------------------------------
    // Commands
    // -----------------------------------------------------------------------------------------

    fn on_command(&mut self, command: Command) {
        match command {
            Command::Snapshot(reply) => {
                let _ = reply.send(self.snapshot());
            }
            Command::Start(reply) => {
                if let Some(stopping) = &mut self.stopping {
                    stopping.start_waiters.push(reply);
                } else {
                    let _ = reply.send(self.start());
                }
            }
            Command::Stop(reply) => {
                if self.stopping.is_none() && self.session.is_some() {
                    self.begin_stop();
                }
                match &mut self.stopping {
                    Some(stopping) => stopping.stop_waiters.push(reply),
                    None => {
                        let _ = reply.send(Ok(()));
                    }
                }
            }
            Command::UpdateConfig(config, reply) => {
                let _ = reply.send(self.update_config(config));
            }
            Command::Contains(info_hash, reply) => {
                let _ = reply.send(self.torrents.contains_key(&info_hash));
            }
            Command::Register {
                path,
                metainfo,
                reply,
            } => {
                let _ = reply.send(self.register(path, metainfo));
            }
            Command::Remove(info_hash, reply) => {
                let result = if self.torrents.contains_key(&info_hash) {
                    self.remove(info_hash, RemovalReason::Deleted, Instant::now())
                } else {
                    Err(Error::NotFound(format!("torrent {info_hash}")))
                };
                let _ = reply.send(result);
            }
            Command::SetPaused {
                info_hash,
                paused,
                reply,
            } => {
                let _ = reply.send(self.set_paused(info_hash, paused));
            }
            Command::AnnounceLog(info_hash, reply) => {
                let log = self
                    .torrents
                    .get(&info_hash)
                    .map(|entry| entry.log.iter().rev().cloned().collect())
                    .ok_or_else(|| Error::NotFound(format!("torrent {info_hash}")));
                let _ = reply.send(log);
            }
            Command::Shutdown(reply) => {
                self.shutdown_waiters.push(reply);
                self.begin_shutdown();
            }
        }
    }

    fn snapshot(&mut self) -> Snapshot {
        let now = Instant::now();
        self.accrue(now);
        let wall = Timestamp::now();
        let mut torrents: Vec<Torrent> = self.torrents.values().map(|e| e.dto(now, wall)).collect();
        torrents.sort_by(|a, b| a.name.cmp(&b.name).then(a.info_hash.cmp(&b.info_hash)));
        Snapshot {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            seeding: self.session.is_some(),
            restart_required: self.restart_required(),
            client: self.session.as_ref().map(client_info),
            config: self.config.clone(),
            available_clients: self.available_clients.clone(),
            global_speed: self
                .session
                .as_ref()
                .map_or(BytesPerSecond::ZERO, |s| s.global_speed),
            total_uploaded: self
                .session
                .as_ref()
                .map_or(self.last_total_uploaded, |s| s.total_uploaded),
            torrents,
        }
    }

    fn restart_required(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.client != self.config.client || s.proxy != self.config.proxy)
    }

    fn start(&mut self) -> Result<()> {
        if self.session.is_some() {
            return Ok(());
        }
        if self.shutting_down {
            return Err(Error::EngineStopped);
        }
        // Like JOAL, a start picks up manual edits of config.json.
        if self.data_dir.config_file().exists() {
            let config = self.data_dir.load_config()?;
            if config != self.config {
                self.config = config;
                self.emit(Event::ConfigChanged {
                    config: self.config.clone(),
                    restart_required: false,
                });
            }
        }
        let profile = Arc::new(self.data_dir.load_client(&self.config.client, &self.env)?);
        let proxy = self.config.proxy_url()?;
        let proxied = proxy.is_some();
        let announcer = (self.factory)(proxy, self.udp.clone())
            .map_err(|e| Error::InvalidConfig(format!("cannot set up the tracker client: {e}")))?;

        self.generation += 1;
        let now = Instant::now();
        let global_speed = bandwidth::random_global_speed(
            &mut self.rng,
            self.config.min_upload_rate,
            self.config.max_upload_rate,
        );
        let mut session = Session {
            generation: self.generation,
            client: self.config.client.clone(),
            proxy: self.config.proxy.clone(),
            emulator: Emulator::new(Arc::clone(&profile)),
            profile,
            announcer,
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_ANNOUNCES)),
            global_speed,
            total_uploaded: 0,
            last_accrual: now,
            next_stats: now + self.options.stats_interval,
            next_speed_refresh: now + SPEED_REFRESH_INTERVAL,
            next_ip_refresh: None,
            discover_ipv4: false,
            discover_ipv6: false,
            ipv4: None,
            ipv6: None,
        };
        let (uses_ipv4, uses_ipv6) = session.profile.uses_ip_placeholders();
        if self.options.ip_discovery {
            session.discover_ipv4 = uses_ipv4;
            session.discover_ipv6 = uses_ipv6 && !proxied;
            if session.discover_ipv6 {
                // A local route lookup: cheap, and needed by the very first announces.
                session.ipv6 = (self.local_ipv6)();
            }
            if session.discover_ipv4 {
                // Through the network: in the background, right away.
                session.next_ip_refresh = Some(now);
            } else if session.discover_ipv6 {
                session.next_ip_refresh = Some(now + IP_REFRESH);
            }
        }
        let info = client_info(&session);
        tracing::info!(client = %info.file, user_agent = %info.user_agent, "seeding started");
        self.session = Some(session);

        let wall = Timestamp::now();
        let mut reset = Vec::new();
        for entry in self.torrents.values_mut() {
            entry.set_session_trackers(proxied);
            if entry.s != SeedState::default() {
                entry.s = SeedState::default();
                reset.push(entry.dto(now, wall));
            }
        }
        self.emit(Event::SeedingStarted { client: info });
        for torrent in reset {
            self.emit(Event::TorrentUpdated { torrent });
        }
        self.fill_slots(now);
        self.recompute_speeds(now);
        Ok(())
    }

    fn begin_stop(&mut self) {
        let now = Instant::now();
        self.accrue(now);
        let Some(mut session) = self.session.take() else {
            return;
        };
        self.last_total_uploaded = session.total_uploaded;
        // Announces still in flight get half of the deadline, the `stopped` the rest.
        let wait = STOP_TIMEOUT / 2;
        let mut set = JoinSet::new();
        let mut count = 0;
        let wall = Timestamp::now();
        // The `stopped` of torrents paused or removed a moment ago may still be on its way: the
        // stop waits for those as well.
        let mut earlier: Vec<Lane> = self
            .lanes
            .extract_if(|_, lane| lane.announce.is_none())
            .map(|(_, lane)| lane)
            .collect();
        let mut updated = Vec::new();
        for (hash, entry) in &mut self.torrents {
            if !entry.s.active {
                continue;
            }
            let previous = self.lanes.remove(hash);
            let job = prepare_stop(
                &mut session,
                entry,
                *hash,
                now,
                &mut self.rng,
                self.port,
                previous,
            );
            entry.s.active = false;
            entry.s.speed = BytesPerSecond::ZERO;
            entry.s.next_announce = None;
            entry.s.in_flight = false;
            updated.push(entry.dto(now, wall));
            if job.is_empty() {
                if let Some(previous) = job.previous {
                    self.lanes.insert(*hash, previous);
                }
                continue;
            }
            count += job.len();
            self.lane_ids += 1;
            let (id, info_hash) = (self.lane_ids, *hash);
            let (done, done_rx) = oneshot::channel();
            let announcer = Arc::clone(&session.announcer);
            let internal = self.internal.clone();
            let abort = set.spawn(async move {
                // Dropped when the job ends, which releases the next task of the lane.
                let _done = done;
                job.run(announcer, &internal, wait, None).await;
                let _ = internal.send(Internal::LaneIdle { info_hash, id });
            });
            self.lanes.insert(
                info_hash,
                Lane {
                    id,
                    done: done_rx,
                    abort,
                    announce: None,
                },
            );
        }
        for torrent in updated {
            self.emit(Event::TorrentUpdated { torrent });
        }
        tracing::info!(count, "stopping: sending stopped announces");
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let stopped = async {
                while set.join_next().await.is_some() {}
                for lane in &mut earlier {
                    let _ = (&mut lane.done).await;
                }
            };
            if tokio::time::timeout(STOP_TIMEOUT, stopped).await.is_err() {
                tracing::warn!("some stopped announces did not complete in time");
                set.abort_all();
                for lane in &earlier {
                    lane.abort.abort();
                }
            }
            let _ = internal.send(Internal::StopDone);
        });
        self.stopping = Some(PendingStop::default());
        self.emit(Event::Stats {
            global_speed: BytesPerSecond::ZERO,
            total_uploaded: self.last_total_uploaded,
            torrents: Vec::new(),
        });
    }

    fn on_stop_done(&mut self) {
        let Some(stopping) = self.stopping.take() else {
            return;
        };
        self.emit(Event::SeedingStopped);
        for waiter in stopping.stop_waiters {
            let _ = waiter.send(Ok(()));
        }
        if self.shutting_down {
            for waiter in stopping.start_waiters {
                let _ = waiter.send(Err(Error::EngineStopped));
            }
            self.finish_shutdown();
            return;
        }
        for waiter in stopping.start_waiters {
            let _ = waiter.send(self.start());
        }
    }

    fn begin_shutdown(&mut self) {
        self.shutting_down = true;
        if self.stopping.is_some() {
            return;
        }
        if self.session.is_some() {
            self.begin_stop();
        } else {
            self.finish_shutdown();
        }
    }

    /// Ends the run loop; shutdown waiters are answered once resources are released.
    fn finish_shutdown(&mut self) {
        self.finished = true;
    }

    fn update_config(&mut self, config: Config) -> Result<Config> {
        self.check_config(&config)?;
        self.data_dir.save_config(&config)?;
        self.apply_config(config);
        Ok(self.config.clone())
    }

    /// What `update_config` accepts: a valid configuration whose client profile loads.
    fn check_config(&self, config: &Config) -> Result<()> {
        config.validate()?;
        self.data_dir
            .load_client(&config.client, &self.env)
            .map_err(|e| Error::InvalidConfig(format!("client {}: {e}", config.client)))?;
        Ok(())
    }

    /// Re-reads `config.json` after it changed on disk (another front-end such as
    /// `roal config set`, or a manual edit) and applies it like `update_config`, without
    /// writing it back. Our own writes read back unchanged and change nothing. An invalid file is
    /// reported and ignored: the running configuration stays (and is what a later save writes).
    fn reload_config(&mut self) {
        let path = self.data_dir.config_file();
        if !path.exists() {
            return;
        }
        let loaded = self
            .data_dir
            .load_config()
            .and_then(|config| self.check_config(&config).map(|()| config));
        match loaded {
            Ok(config) if config == self.config => {}
            Ok(config) => {
                tracing::info!("config.json changed on disk; applying it");
                self.apply_config(config);
            }
            Err(error) => self.notice(
                NoticeLevel::Warning,
                format!(
                    "{} was changed on disk but cannot be applied ({error}); the current configuration stays in effect",
                    path.display()
                ),
            ),
        }
    }

    /// Makes `config` (already checked) the current configuration and applies it to the session.
    fn apply_config(&mut self, config: Config) {
        let old = std::mem::replace(&mut self.config, config);
        if self.session.is_some() {
            let now = Instant::now();
            if old.min_upload_rate != self.config.min_upload_rate
                || old.max_upload_rate != self.config.max_upload_rate
            {
                self.refresh_global_speed(now);
            }
            if self.config.simultaneous_seed > old.simultaneous_seed {
                self.fill_slots(now);
            } else if self.config.simultaneous_seed < old.simultaneous_seed {
                self.deactivate_excess(now);
            }
            if old.keep_torrent_with_zero_leechers && !self.config.keep_torrent_with_zero_leechers {
                let starved: Vec<InfoHash> = self
                    .torrents
                    .iter()
                    .filter(|(_, e)| {
                        e.s.active && (e.s.seeders == Some(0) || e.s.leechers == Some(0))
                    })
                    .map(|(h, _)| *h)
                    .collect();
                for hash in starved {
                    self.remove_logged(hash, RemovalReason::NoLeechers, now);
                }
            }
            if let Some(target) = self.config.ratio_target()
                && old.upload_ratio_target.to_bits() != self.config.upload_ratio_target.to_bits()
            {
                let done: Vec<InfoHash> = self
                    .torrents
                    .iter()
                    .filter(|(_, e)| {
                        e.s.active && ratio_reached(e.s.reported, e.meta.size(), target)
                    })
                    .map(|(h, _)| *h)
                    .collect();
                for hash in done {
                    self.remove_logged(hash, RemovalReason::RatioReached, now);
                }
            }
            self.recompute_speeds(now);
        }
        self.emit(Event::ConfigChanged {
            config: self.config.clone(),
            restart_required: self.restart_required(),
        });
    }

    fn register(&mut self, path: PathBuf, metainfo: Metainfo) -> Result<Torrent> {
        let hash = metainfo.info_hash();
        if let Some(entry) = self.torrents.get(&hash) {
            return if entry.path == path {
                Ok(entry.dto(Instant::now(), Timestamp::now()))
            } else {
                Err(Error::Conflict(format!(
                    "torrent {hash} is already present"
                )))
            };
        }
        self.insert(path, metainfo);
        let now = Instant::now();
        if self.session.is_some() {
            self.fill_slots(now);
            self.recompute_speeds(now);
        }
        self.torrents
            .get(&hash)
            .map(|e| e.dto(now, Timestamp::now()))
            .ok_or_else(|| Error::NotFound(format!("torrent {hash}")))
    }

    /// Adds a torrent to the list (not activated) and announces it.
    fn insert(&mut self, path: PathBuf, metainfo: Metainfo) {
        self.seq += 1;
        let hash = metainfo.info_hash();
        let paused = self.state.paused.contains(&hash);
        let mut entry = Entry::new(path, metainfo, self.seq, paused);
        if let Some(session) = &self.session {
            entry.set_session_trackers(session.proxy.is_some());
        } else {
            entry.set_session_trackers(self.config.proxy.is_some());
        }
        let torrent = entry.dto(Instant::now(), Timestamp::now());
        self.torrents.insert(hash, entry);
        self.emit(Event::TorrentAdded { torrent });
    }

    /// Removes a torrent from the list. Unless the reason is `TooManyFailures`, an active torrent
    /// sends a one-shot `stopped`. The file of a torrent the user removed is deleted; the engine
    /// archives the ones it removes itself.
    fn remove(&mut self, hash: InfoHash, reason: RemovalReason, now: Instant) -> Result<()> {
        self.accrue(now);
        let Some(entry) = self.torrents.remove(&hash) else {
            return Ok(());
        };
        let was_active = entry.s.active;
        if was_active
            && reason != RemovalReason::TooManyFailures
            && let Some(session) = &mut self.session
        {
            let previous = self.lanes.remove(&hash);
            let job = prepare_stop(
                session,
                &entry,
                hash,
                now,
                &mut self.rng,
                self.port,
                previous,
            );
            self.spawn_stop_job(hash, job);
        }
        let disposed = match reason {
            RemovalReason::FileRemoved => Ok(()),
            RemovalReason::Deleted => library::delete(&entry.path),
            RemovalReason::RatioReached
            | RemovalReason::NoLeechers
            | RemovalReason::TooManyFailures => {
                library::archive(&self.data_dir.torrents_dir(), &entry.path).map(|_| ())
            }
        };
        if disposed.is_err() {
            self.left_behind.insert(hash);
        }
        tracing::info!(torrent = %Escaped(entry.meta.name()), ?reason, "torrent removed");
        if entry.paused {
            self.save_state();
        }
        self.emit(Event::TorrentRemoved {
            info_hash: hash,
            name: entry.meta.name().to_owned(),
            reason,
        });
        if was_active && self.session.is_some() {
            self.fill_slots(now);
            self.recompute_speeds(now);
        }
        disposed
    }

    fn remove_logged(&mut self, hash: InfoHash, reason: RemovalReason, now: Instant) {
        if let Err(e) = self.remove(hash, reason, now) {
            self.notice(NoticeLevel::Warning, format!("cannot archive torrent: {e}"));
        }
    }

    /// Pauses or resumes a torrent (idempotent). Pausing an active torrent sends its `stopped`
    /// and gives its slot to another torrent; a paused torrent stays in the list but is never
    /// picked for seeding, so nothing removes it but the user (or its file disappearing).
    /// Resuming makes it a candidate again: it takes a free slot at once, or waits for one.
    fn set_paused(&mut self, hash: InfoHash, paused: bool) -> Result<()> {
        let now = Instant::now();
        self.accrue(now);
        let Some(entry) = self.torrents.get_mut(&hash) else {
            return Err(Error::NotFound(format!("torrent {hash}")));
        };
        if entry.paused == paused {
            return Ok(());
        }
        entry.paused = paused;
        let action = if paused { "paused" } else { "resumed" };
        tracing::info!(torrent = %Escaped(entry.meta.name()), "torrent {action}");
        if entry.s.active {
            self.deactivate(hash, now);
        } else {
            let torrent = entry.dto(now, Timestamp::now());
            self.emit(Event::TorrentUpdated { torrent });
        }
        self.save_state();
        if self.session.is_some() {
            self.fill_slots(now);
            self.recompute_speeds(now);
        }
        Ok(())
    }

    /// Writes `state.json` with the paused torrents of the list. A failure is reported; the
    /// pauses still hold until the engine stops.
    fn save_state(&mut self) {
        self.state.paused = self
            .torrents
            .iter()
            .filter(|(_, e)| e.paused)
            .map(|(h, _)| *h)
            .collect();
        if let Err(error) = self.state.save(&self.data_dir.state_file()) {
            self.notice(
                NoticeLevel::Warning,
                format!("cannot save the paused torrents: {error}"),
            );
        }
    }

    // -----------------------------------------------------------------------------------------
    // Seeding
    // -----------------------------------------------------------------------------------------

    /// Activates random inactive torrents (not paused) until `simultaneousSeed` are active.
    fn fill_slots(&mut self, now: Instant) {
        if self.session.is_none() {
            return;
        }
        let limit = self.config.simultaneous_seed as usize;
        let active = self.torrents.values().filter(|e| e.s.active).count();
        if active >= limit {
            return;
        }
        let mut candidates: Vec<InfoHash> = self
            .torrents
            .iter()
            .filter(|(_, e)| !e.s.active && !e.paused && !e.trackers.is_empty())
            .map(|(h, _)| *h)
            .collect();
        candidates.shuffle(&mut self.rng);
        let wall = Timestamp::now();
        for hash in candidates.into_iter().take(limit - active) {
            self.activations += 1;
            if let Some(entry) = self.torrents.get_mut(&hash) {
                entry.s = SeedState {
                    active: true,
                    activation: self.activations,
                    next_announce: Some(now),
                    ..SeedState::default()
                };
                let torrent = entry.dto(now, wall);
                self.emit(Event::TorrentUpdated { torrent });
            }
        }
    }

    /// Deactivates the slowest (then most recently activated) torrents above `simultaneousSeed`.
    fn deactivate_excess(&mut self, now: Instant) {
        let limit = self.config.simultaneous_seed as usize;
        let mut active: Vec<(BytesPerSecond, u64, InfoHash)> = self
            .torrents
            .iter()
            .filter(|(_, e)| e.s.active)
            .map(|(h, e)| (e.s.speed, e.s.activation, *h))
            .collect();
        if active.len() <= limit {
            return;
        }
        self.accrue(now);
        active.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        let excess = active.len() - limit;
        for (_, _, hash) in active.into_iter().take(excess) {
            self.deactivate(hash, now);
        }
    }

    /// Takes an active torrent out of the session (its slot is free once this returns): it
    /// sends its `stopped` and stays in the list, inactive. Accrue the upload first.
    fn deactivate(&mut self, hash: InfoHash, now: Instant) {
        let (Some(session), Some(entry)) = (self.session.as_mut(), self.torrents.get_mut(&hash))
        else {
            return;
        };
        let previous = self.lanes.remove(&hash);
        let job = prepare_stop(
            session,
            entry,
            hash,
            now,
            &mut self.rng,
            self.port,
            previous,
        );
        entry.s.active = false;
        entry.s.speed = BytesPerSecond::ZERO;
        entry.s.next_announce = None;
        entry.s.in_flight = false;
        let torrent = entry.dto(now, Timestamp::now());
        self.emit(Event::TorrentUpdated { torrent });
        self.spawn_stop_job(hash, job);
    }

    /// Runs the `stopped` announce(s) of a torrent deactivated during a session, as the new last
    /// task of its lane.
    fn spawn_stop_job(&mut self, info_hash: InfoHash, job: StopJob) {
        if job.is_empty() {
            if let Some(previous) = job.previous {
                self.lanes.insert(info_hash, previous);
            }
            return;
        }
        let Some(session) = &self.session else {
            return;
        };
        let announcer = Arc::clone(&session.announcer);
        let semaphore = Arc::clone(&session.semaphore);
        let internal = self.internal.clone();
        self.lane_ids += 1;
        let id = self.lane_ids;
        let (done, done_rx) = oneshot::channel();
        let task = tokio::spawn(async move {
            // Dropped when the job ends, which releases the next task of the lane.
            let _done = done;
            job.run(announcer, &internal, STOP_TIMEOUT, Some(semaphore))
                .await;
            let _ = internal.send(Internal::LaneIdle { info_hash, id });
        });
        self.lanes.insert(
            info_hash,
            Lane {
                id,
                done: done_rx,
                abort: task.abort_handle(),
                announce: None,
            },
        );
    }

    /// Adds the upload since the last accrual to every active torrent.
    fn accrue(&mut self, now: Instant) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let elapsed = now.saturating_duration_since(session.last_accrual);
        session.last_accrual = now;
        if elapsed.is_zero() {
            return;
        }
        for entry in self.torrents.values_mut().filter(|e| e.s.active) {
            let added = entry.s.meter.advance(entry.s.speed, elapsed);
            session.total_uploaded = session.total_uploaded.saturating_add(added);
        }
    }

    fn refresh_global_speed(&mut self, now: Instant) {
        let speed = bandwidth::random_global_speed(
            &mut self.rng,
            self.config.min_upload_rate,
            self.config.max_upload_rate,
        );
        if let Some(session) = self.session.as_mut() {
            session.next_speed_refresh = now + SPEED_REFRESH_INTERVAL;
        }
        self.accrue(now);
        if let Some(session) = self.session.as_mut() {
            session.global_speed = speed;
        }
        self.recompute_speeds(now);
    }

    /// Splits the global speed between active torrents by swarm weight; emits `stats`.
    fn recompute_speeds(&mut self, now: Instant) {
        self.accrue(now);
        let Some(session) = &self.session else {
            return;
        };
        let active: Vec<InfoHash> = self
            .torrents
            .iter()
            .filter(|(_, e)| e.s.active)
            .map(|(h, _)| *h)
            .collect();
        let weights: Vec<f64> = active
            .iter()
            .filter_map(|h| self.torrents.get(h))
            .map(|e| match (e.s.seeders, e.s.leechers) {
                (Some(s), Some(l)) => bandwidth::weight(s, l),
                _ => 0.0,
            })
            .collect();
        let speeds = bandwidth::distribute(session.global_speed, &weights);
        for (hash, speed) in active.iter().zip(speeds) {
            if let Some(entry) = self.torrents.get_mut(hash) {
                entry.s.speed = speed;
            }
        }
        self.emit_stats();
    }

    fn emit_stats(&self) {
        let Some(session) = &self.session else {
            return;
        };
        let torrents = self
            .torrents
            .iter()
            .filter(|(_, e)| e.s.active)
            .map(|(h, e)| TorrentStats {
                info_hash: *h,
                speed: e.s.speed,
                uploaded: e.s.meter.uploaded(),
            })
            .collect();
        self.emit(Event::Stats {
            global_speed: session.global_speed,
            total_uploaded: session.total_uploaded,
            torrents,
        });
    }

    fn launch_announce(&mut self, hash: InfoHash, now: Instant) {
        let (Some(session), Some(entry)) = (self.session.as_mut(), self.torrents.get_mut(&hash))
        else {
            return;
        };
        if entry.trackers.is_empty() {
            entry.s.next_announce = None;
            return;
        }
        let tracker = entry.s.tracker % entry.trackers.len();
        let event = if entry.s.started_on == Some(tracker) {
            AnnounceEvent::None
        } else {
            AnnounceEvent::Started
        };
        let (peer_id, key) = session.emulator.identity(hash, event, now, &mut self.rng);
        let uploaded = entry.s.meter.uploaded();
        let request = AnnounceRequest {
            url: entry.trackers[tracker].clone(),
            profile: Arc::clone(&session.profile),
            info_hash: hash,
            peer_id,
            key,
            event,
            uploaded: bandwidth::reported_upload(uploaded),
            downloaded: 0,
            left: 0,
            port: self.port,
            ipv4: session.ipv4,
            ipv6: session.ipv6,
        };
        entry.s.in_flight = true;
        entry.s.next_announce = None;
        let meta = AnnounceMeta {
            generation: session.generation,
            activation: entry.s.activation,
            info_hash: hash,
            event,
            tracker,
            uploaded,
        };
        let announcer = Arc::clone(&session.announcer);
        let semaphore = Arc::clone(&session.semaphore);
        let internal = self.internal.clone();
        let previous = self.lanes.remove(&hash);
        self.lane_ids += 1;
        let id = self.lane_ids;
        let (done, done_rx) = oneshot::channel();
        let task = tokio::spawn(async move {
            // If a `stopped` of an earlier activation is still being sent, let it land first.
            wait_previous(previous, None).await;
            let (result, exchange) = {
                // The semaphore is never closed, so acquiring only fails if it were.
                let _permit = semaphore.acquire_owned().await.ok();
                exchange(announcer.as_ref(), request).await
            };
            let _ = done.send(result.clone());
            let _ = internal.send(Internal::Announced {
                meta,
                result,
                exchange,
            });
            let _ = internal.send(Internal::LaneIdle {
                info_hash: hash,
                id,
            });
        });
        self.lanes.insert(
            hash,
            Lane {
                id,
                done: done_rx,
                abort: task.abort_handle(),
                announce: Some((event, tracker)),
            },
        );
    }

    /// Adds an announce to the log of its torrent, if still in the list (the oldest beyond
    /// [`ANNOUNCE_LOG_LEN`] is dropped).
    fn log_announce(&mut self, meta: &AnnounceMeta, result: &Outcome, exchange: Exchange) {
        let Some(entry) = self.torrents.get_mut(&meta.info_hash) else {
            return;
        };
        if entry.log.len() == ANNOUNCE_LOG_LEN {
            entry.log.pop_front();
        }
        entry.log.push_back(AnnounceRecord {
            at: exchange.at,
            event: meta.event,
            tracker: exchange.tracker,
            uploaded: exchange.uploaded,
            duration_ms: u64::try_from(exchange.elapsed.as_millis()).unwrap_or(u64::MAX),
            outcome: match result {
                Ok(response) => AnnounceOutcome::Success {
                    interval: response.interval,
                    seeders: response.complete,
                    leechers: response.incomplete,
                },
                Err(error) => AnnounceOutcome::Failure {
                    error: error.to_string(),
                },
            },
        });
    }

    fn on_announced(&mut self, meta: AnnounceMeta, result: Outcome, exchange: Exchange) {
        self.log_announce(&meta, &result, exchange);
        let now = Instant::now();
        let wall = Timestamp::now();
        let last = LastAnnounce {
            at: wall,
            event: meta.event,
            ok: result.is_ok(),
            error: result.as_ref().err().map(ToString::to_string),
        };
        if meta.event == AnnounceEvent::Stopped {
            // Session over (or torrent deactivated): only record the outcome.
            if let Some(entry) = self.torrents.get_mut(&meta.info_hash)
                && !entry.s.active
                && entry.s.activation == meta.activation
            {
                entry.s.last_announce = Some(last);
                let torrent = entry.dto(now, wall);
                self.emit(Event::TorrentUpdated { torrent });
            }
            return;
        }
        if self
            .session
            .as_ref()
            .is_none_or(|s| s.generation != meta.generation)
        {
            return;
        }
        let keep_zero = self.config.keep_torrent_with_zero_leechers;
        let ratio_target = self.config.ratio_target();
        let min_interval = self.options.min_announce_interval;
        let Some(entry) = self.torrents.get_mut(&meta.info_hash) else {
            return;
        };
        if !entry.s.active || entry.s.activation != meta.activation {
            return;
        }
        entry.s.in_flight = false;
        entry.s.last_announce = Some(last);
        match result {
            Ok(response) => {
                entry.s.failures = 0;
                if meta.event == AnnounceEvent::Started {
                    entry.s.started_on = Some(meta.tracker);
                }
                entry.s.reported = meta.uploaded;
                // JOAL: we are one of the seeders.
                let seeders = response.complete.saturating_sub(1);
                let leechers = response.incomplete;
                entry.s.seeders = Some(seeders);
                entry.s.leechers = Some(leechers);
                entry.s.interval = Some(response.interval);
                let seconds = response.interval.max(response.min_interval.unwrap_or(0));
                let interval = Duration::from_secs(u64::from(seconds))
                    .clamp(min_interval, MAX_ANNOUNCE_INTERVAL.max(min_interval));
                entry.s.next_announce = Some(now + interval);
                if let Some(warning) = &response.warning {
                    tracing::warn!(torrent = %Escaped(entry.meta.name()), %warning, "tracker warning");
                }
                if (seeders < 1 || leechers < 1) && !keep_zero {
                    self.remove_logged(meta.info_hash, RemovalReason::NoLeechers, now);
                    return;
                }
                if meta.event == AnnounceEvent::None
                    && let Some(target) = ratio_target
                    && ratio_reached(meta.uploaded, entry.meta.size(), target)
                {
                    self.remove_logged(meta.info_hash, RemovalReason::RatioReached, now);
                    return;
                }
                let torrent = entry.dto(now, wall);
                self.emit(Event::TorrentUpdated { torrent });
                self.recompute_speeds(now);
            }
            Err(error) => {
                entry.s.failures += 1;
                tracing::warn!(torrent = %Escaped(entry.meta.name()), tracker = %entry.trackers.get(meta.tracker).map(ToString::to_string).unwrap_or_default(), %error, failures = entry.s.failures, "announce failed");
                if !entry.trackers.is_empty() {
                    entry.s.tracker = (meta.tracker + 1) % entry.trackers.len();
                }
                if entry.s.failures >= MAX_CONSECUTIVE_FAILURES {
                    self.remove_logged(meta.info_hash, RemovalReason::TooManyFailures, now);
                    return;
                }
                let delay = match entry.s.interval {
                    Some(seconds) => Duration::from_secs(u64::from(seconds))
                        .clamp(min_interval, MAX_ANNOUNCE_INTERVAL.max(min_interval)),
                    None => RETRY_BASE_DELAY
                        .saturating_mul(1 << (entry.s.failures - 1).min(16))
                        .min(MAX_RETRY_DELAY),
                };
                entry.s.next_announce = Some(now + delay);
                let torrent = entry.dto(now, wall);
                self.emit(Event::TorrentUpdated { torrent });
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Timers, scans, internal messages
    // -----------------------------------------------------------------------------------------

    fn next_wake(&self) -> Instant {
        let mut wake = Instant::now() + Duration::from_secs(3600);
        let mut consider = |at: Option<Instant>| {
            if let Some(at) = at
                && at < wake
            {
                wake = at;
            }
        };
        if let Some(session) = &self.session {
            consider(Some(session.next_stats));
            consider(Some(session.next_speed_refresh));
            consider(session.next_ip_refresh);
            for entry in self
                .torrents
                .values()
                .filter(|e| e.s.active && !e.s.in_flight)
            {
                consider(entry.s.next_announce);
            }
        }
        if !self.shutting_down {
            consider(Some(self.scan.next_periodic));
            consider(self.scan.debounce_at);
            consider(self.clients_rescan_at);
            consider(self.config_reload_at);
        }
        wake
    }

    fn on_timers(&mut self, now: Instant) {
        if self.finished {
            return;
        }
        if let Some(session) = &self.session {
            let due: Vec<InfoHash> = self
                .torrents
                .iter()
                .filter(|(_, e)| {
                    e.s.active && !e.s.in_flight && e.s.next_announce.is_some_and(|at| at <= now)
                })
                .map(|(h, _)| *h)
                .collect();
            let stats_due = session.next_stats <= now;
            let speed_due = session.next_speed_refresh <= now;
            let ip_due = session.next_ip_refresh.is_some_and(|at| at <= now);
            if !due.is_empty() {
                self.accrue(now);
                for hash in due {
                    self.launch_announce(hash, now);
                }
            }
            if speed_due {
                self.refresh_global_speed(now);
            }
            if stats_due {
                self.accrue(now);
                if let Some(session) = self.session.as_mut() {
                    session.next_stats = now + self.options.stats_interval;
                }
                self.emit_stats();
            }
            if ip_due {
                self.refresh_addresses(now);
            }
        }
        if self.shutting_down {
            return;
        }
        if self.scan.next_periodic <= now || self.scan.debounce_at.is_some_and(|at| at <= now) {
            self.start_scan(now);
        }
        if self.clients_rescan_at.is_some_and(|at| at <= now) {
            self.clients_rescan_at = None;
            let clients = self.data_dir.available_clients();
            if clients != self.available_clients {
                self.available_clients = clients;
                self.emit(Event::ClientsChanged {
                    available_clients: self.available_clients.clone(),
                });
            }
        }
        if self.config_reload_at.is_some_and(|at| at <= now) {
            self.config_reload_at = None;
            self.reload_config();
        }
    }

    /// Refreshes the addresses for `{ipv6}` (local lookup) and `{ip}` (in the background).
    fn refresh_addresses(&mut self, now: Instant) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        session.next_ip_refresh = Some(now + IP_REFRESH);
        if session.discover_ipv6 {
            let ipv6 = (self.local_ipv6)();
            if ipv6 != session.ipv6 {
                tracing::info!(?ipv6, "global IPv6 address changed");
                session.ipv6 = ipv6;
            }
        }
        if !session.discover_ipv4 {
            return;
        }
        let announcer = Arc::clone(&session.announcer);
        let generation = session.generation;
        let internal = self.internal.clone();
        let seed = rand::Rng::next_u64(&mut self.rng);
        tokio::spawn(async move {
            let ip = net::discover_ipv4(announcer, seed).await;
            let _ = internal.send(Internal::Ipv4 { generation, ip });
        });
    }

    fn on_dir_change(&mut self, change: DirChange) {
        let at = Instant::now() + DEBOUNCE;
        match change {
            DirChange::Torrents => {
                self.scan.debounce_at.get_or_insert(at);
            }
            DirChange::Clients => {
                self.clients_rescan_at.get_or_insert(at);
            }
            DirChange::Config => {
                self.config_reload_at.get_or_insert(at);
            }
        }
    }

    fn start_scan(&mut self, now: Instant) {
        self.scan.debounce_at = None;
        self.scan.next_periodic = now + self.options.rescan_interval;
        let Some(cache) = self.scan.cache.take() else {
            self.scan.pending = true;
            return;
        };
        self.scan.pending = false;
        let dir = self.data_dir.torrents_dir();
        let internal = self.internal.clone();
        let scan_seq = self.seq;
        tokio::task::spawn_blocking(move || {
            let (cache, outcome) = library::scan(&dir, cache, INVALID_TORRENT_GRACE);
            let _ = internal.send(Internal::ScanDone {
                cache,
                outcome,
                scan_seq,
            });
        });
    }

    fn on_scan_done(&mut self, cache: ScanCache, outcome: Result<ScanOutcome>, scan_seq: u64) {
        self.scan.cache = Some(cache);
        if self.scan.pending {
            self.scan.debounce_at = Some(Instant::now());
        }
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(e) => {
                tracing::warn!(error = %e, "torrent directory scan failed");
                return;
            }
        };
        for (name, reason) in outcome.archived_invalid {
            self.notice(
                NoticeLevel::Warning,
                format!("{name} is not a valid torrent ({reason}); moved to archived/"),
            );
        }
        let now = Instant::now();
        let mut found: HashMap<InfoHash, (PathBuf, Metainfo)> = outcome
            .torrents
            .into_iter()
            .map(|t| (t.metainfo.info_hash(), (t.path, t.metainfo)))
            .collect();
        let gone: Vec<InfoHash> = self
            .torrents
            .iter()
            .filter(|(h, e)| e.seq <= scan_seq && !found.contains_key(*h))
            .map(|(h, _)| *h)
            .collect();
        for hash in gone {
            self.remove_logged(hash, RemovalReason::FileRemoved, now);
        }
        self.left_behind.retain(|hash| found.contains_key(hash));
        let mut added = false;
        for (hash, (path, metainfo)) in found.drain() {
            match self.torrents.get_mut(&hash) {
                Some(entry) => {
                    if entry.path != path && !entry.path.exists() {
                        entry.path = path;
                    }
                }
                None if self.left_behind.contains(&hash) => {}
                // A file archived after the scan read the directory must not come back.
                None if path.exists() => {
                    self.insert(path, metainfo);
                    added = true;
                }
                None => {}
            }
        }
        if added && self.session.is_some() {
            self.fill_slots(now);
            self.recompute_speeds(now);
        }
    }

    fn on_internal(&mut self, message: Internal) {
        match message {
            Internal::Announced {
                meta,
                result,
                exchange,
            } => self.on_announced(meta, result, exchange),
            Internal::LaneIdle { info_hash, id } => {
                if self.lanes.get(&info_hash).is_some_and(|lane| lane.id == id) {
                    self.lanes.remove(&info_hash);
                }
            }
            Internal::StopDone => self.on_stop_done(),
            Internal::ScanDone {
                cache,
                outcome,
                scan_seq,
            } => self.on_scan_done(cache, outcome, scan_seq),
            Internal::Ipv4 { generation, ip } => {
                if let Some(session) = self.session.as_mut()
                    && session.generation == generation
                    && ip.is_some()
                {
                    session.ipv4 = ip;
                }
            }
        }
    }
}

fn client_info(session: &Session) -> ClientInfo {
    ClientInfo {
        file: session.client.clone(),
        user_agent: session.profile.user_agent().to_owned(),
    }
}

fn ratio_reached(uploaded: u64, size: u64, target: f64) -> bool {
    #[allow(clippy::cast_precision_loss)]
    // byte counts far below 2^53 in practice; approximate is fine
    let reached = uploaded as f64 >= target * size as f64;
    reached
}

/// The `stopped` announce(s) of an active torrent leaving the swarm, queued behind `previous`
/// (its lane's last task): to the tracker that acknowledged `started`, and to the tracker of a
/// `started` still in flight, which may register us after all. Empty when no tracker can know
/// about us.
fn prepare_stop(
    session: &mut Session,
    entry: &Entry,
    hash: InfoHash,
    now: Instant,
    rng: &mut StdRng,
    port: u16,
    previous: Option<Lane>,
) -> StopJob {
    let started_on = entry.s.started_on;
    let in_flight_start =
        previous
            .as_ref()
            .and_then(|lane| lane.announce)
            .and_then(|(event, tracker)| {
                (event == AnnounceEvent::Started && Some(tracker) != started_on).then_some(tracker)
            });
    let mut job = StopJob {
        previous,
        acknowledged: None,
        unconfirmed: None,
    };
    if started_on.is_none() && in_flight_start.is_none() {
        return job;
    }
    // One identity for both: the peer id / key refresh policies see a single `stopped`.
    let (peer_id, key) = session
        .emulator
        .identity(hash, AnnounceEvent::Stopped, now, rng);
    let uploaded = entry.s.meter.uploaded();
    let stopped = |tracker: usize| {
        let url = entry.trackers.get(tracker)?.clone();
        let request = AnnounceRequest {
            url,
            profile: Arc::clone(&session.profile),
            info_hash: hash,
            peer_id,
            key,
            event: AnnounceEvent::Stopped,
            uploaded: bandwidth::reported_upload(uploaded),
            downloaded: 0,
            left: 0,
            port,
            ipv4: session.ipv4,
            ipv6: session.ipv6,
        };
        let meta = AnnounceMeta {
            generation: session.generation,
            activation: entry.s.activation,
            info_hash: hash,
            event: AnnounceEvent::Stopped,
            tracker,
            uploaded,
        };
        Some((request, meta))
    };
    job.acknowledged = started_on.and_then(stopped);
    job.unconfirmed = in_flight_start.and_then(stopped);
    job
}

/// Watches the torrents and clients directories and `config.json`; `None` (periodic rescans
/// only, no live configuration reload) if the platform refuses.
fn start_watcher(data_dir: &DataDir, tx: mpsc::UnboundedSender<DirChange>) -> Option<Watcher> {
    match Watcher::start(data_dir, tx) {
        Ok(watcher) => Some(watcher),
        Err(e) => {
            tracing::warn!(error = %e, "file system watching unavailable; relying on periodic rescans");
            None
        }
    }
}

async fn recv_optional<T>(receiver: &mut Option<mpsc::UnboundedReceiver<T>>) -> Option<T> {
    match receiver {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}
