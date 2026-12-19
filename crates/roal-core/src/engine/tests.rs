//! Engine tests with a scripted in-memory tracker and paused (virtual) time.

use std::net::Ipv6Addr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU16, Ordering};

use tokio::sync::broadcast::error::TryRecvError;

use super::*;
use crate::metainfo::testing::torrent_bytes;
use crate::model::AnnounceEvent::{None as Regular, Started, Stopped};
use crate::model::{ANNOUNCE_LOG_LEN, AnnounceEvent, AnnounceOutcome, RemovalReason};
use crate::state::State;
use crate::tracker::{AnnounceRequest, AnnounceResponse, BoxFuture};
use crate::types::BytesPerSecond;

type Script =
    dyn Fn(&AnnounceRequest) -> Option<Result<AnnounceResponse, TrackerError>> + Send + Sync;
type Delay = dyn Fn(&AnnounceRequest) -> Duration + Send + Sync;

struct FakeTracker {
    /// Requests in the order they were sent.
    log: Mutex<Vec<AnnounceRequest>>,
    /// `(event, info hash)` in the order the tracker processed them (after their delay).
    landed: Arc<Mutex<Vec<(AnnounceEvent, InfoHash)>>>,
    script: Box<Script>,
    /// How long the tracker takes to process a request.
    delay: Box<Delay>,
}

struct Fake(Arc<FakeTracker>);

impl Announcer for Fake {
    fn announce(
        &self,
        request: AnnounceRequest,
    ) -> BoxFuture<'_, Result<AnnounceResponse, TrackerError>> {
        let reply = (self.0.script)(&request);
        let delay = (self.0.delay)(&request);
        let landed = Arc::clone(&self.0.landed);
        let what = (request.event, request.info_hash);
        if let Ok(mut log) = self.0.log.lock() {
            log.push(request);
        }
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            match reply {
                Some(reply) => {
                    if let Ok(mut landed) = landed.lock() {
                        landed.push(what);
                    }
                    reply
                }
                None => std::future::pending().await,
            }
        })
    }

    fn fetch<'a>(
        &'a self,
        _url: &'a str,
        _headers: &'a [(&str, &str)],
    ) -> BoxFuture<'a, Result<Vec<u8>, TrackerError>> {
        Box::pin(async { Err(TrackerError::Connect("no network in tests".into())) })
    }
}

#[allow(clippy::unnecessary_wraps)] // matches the `Script` return type
fn ok(
    complete: u32,
    incomplete: u32,
    interval: u32,
) -> Option<Result<AnnounceResponse, TrackerError>> {
    Some(Ok(AnnounceResponse {
        interval,
        min_interval: None,
        complete,
        incomplete,
        warning: None,
    }))
}

impl FakeTracker {
    fn requests(&self) -> Vec<AnnounceRequest> {
        self.log.lock().map(|l| l.clone()).unwrap_or_default()
    }

    fn events_for(&self, hash: InfoHash) -> Vec<(AnnounceEvent, u64)> {
        self.requests()
            .iter()
            .filter(|r| r.info_hash == hash)
            .map(|r| (r.event, r.uploaded))
            .collect()
    }

    fn sent(&self, hash: InfoHash) -> Vec<AnnounceEvent> {
        self.events_for(hash).into_iter().map(|e| e.0).collect()
    }

    fn landed(&self, hash: InfoHash) -> Vec<AnnounceEvent> {
        self.landed
            .lock()
            .map(|l| {
                l.iter()
                    .filter(|(_, h)| *h == hash)
                    .map(|(e, _)| *e)
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn no_ipv6() -> Option<Ipv6Addr> {
    None
}

/// Test-specific engine setup.
struct Setup {
    options: EngineOptions,
    delay: Box<Delay>,
    local_ipv6: fn() -> Option<Ipv6Addr>,
}

struct Harness {
    _dir: tempfile::TempDir,
    data: DataDir,
    options: EngineOptions,
    backend: Backend,
    handle: EngineHandle,
    tracker: Arc<FakeTracker>,
    events: broadcast::Receiver<Event>,
    hashes: Vec<InfoHash>,
}

impl Harness {
    async fn new(
        torrents: &[(&str, i64, &[&str])],
        configure: impl FnOnce(&mut Config),
        script: Box<Script>,
    ) -> Self {
        Self::with(torrents, configure, script, |_| {}).await
    }

    async fn with(
        torrents: &[(&str, i64, &[&str])],
        configure: impl FnOnce(&mut Config),
        script: Box<Script>,
        setup_fn: impl FnOnce(&mut Setup),
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        data.ensure().unwrap();
        let mut config = Config::default_with_client("qbittorrent-5.0.0.client");
        configure(&mut config);
        data.save_config(&config).unwrap();
        let mut hashes = Vec::new();
        for (name, size, trackers) in torrents {
            let bytes = torrent_bytes(name, *size, trackers);
            hashes.push(Metainfo::from_bytes(&bytes).unwrap().info_hash());
            std::fs::write(data.torrents_dir().join(format!("{name}.torrent")), bytes).unwrap();
        }
        let mut setup = Setup {
            options: EngineOptions {
                header_environment: Some(crate::profile::test_env()),
                listen_port: Some(0),
                ip_discovery: false,
                watch_filesystem: false,
                rng_seed: Some(7),
                rescan_interval: Duration::from_secs(365 * 24 * 3600),
                stop_timeout: Duration::from_secs(10),
                ..EngineOptions::default()
            },
            delay: Box::new(|_| Duration::ZERO),
            local_ipv6: no_ipv6,
        };
        setup_fn(&mut setup);
        let tracker = Arc::new(FakeTracker {
            log: Mutex::new(Vec::new()),
            landed: Arc::default(),
            script,
            delay: setup.delay,
        });
        let fake = Arc::clone(&tracker);
        let backend = Backend {
            announcers: Arc::new(move |_proxy, _udp| {
                Ok(Arc::new(Fake(Arc::clone(&fake))) as Arc<dyn Announcer>)
            }),
            local_ipv6: setup.local_ipv6,
        };
        let handle = Engine::spawn_with(data.clone(), setup.options.clone(), backend.clone())
            .await
            .unwrap();
        let events = handle.subscribe();
        Self {
            _dir: dir,
            data,
            options: setup.options,
            backend,
            handle,
            tracker,
            events,
            hashes,
        }
    }

    /// Shuts the engine down, then starts a new one on the same data directory and tracker.
    async fn restart(&mut self) {
        self.handle.clone().shutdown().await.unwrap();
        self.handle = Engine::spawn_with(
            self.data.clone(),
            self.options.clone(),
            self.backend.clone(),
        )
        .await
        .unwrap();
        self.events = self.handle.subscribe();
    }

    fn drain(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(event) => out.push(event),
                Err(TryRecvError::Lagged(_)) => {}
                Err(_) => return out,
            }
        }
    }

    async fn torrent(&self, hash: InfoHash) -> Option<Torrent> {
        self.handle
            .snapshot()
            .await
            .unwrap()
            .torrents
            .into_iter()
            .find(|t| t.info_hash == hash)
    }
}

/// Lets spawned tasks run; virtual time advances only as far as needed.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

const TRACKER: &[&str] = &["http://tracker.test/announce"];

fn removed(events: &[Event]) -> Vec<(InfoHash, RemovalReason)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::TorrentRemoved {
                info_hash, reason, ..
            } => Some((*info_hash, *reason)),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn seeding_lifecycle_with_wall_clock_accounting() {
    let mut h = Harness::new(
        &[
            ("alpha", 1_000_000_000, TRACKER),
            ("beta", 2_000_000_000, TRACKER),
            ("gamma", 3_000_000_000, TRACKER),
        ],
        |c| c.simultaneous_seed = 2,
        Box::new(|_| ok(10, 5, 1000)),
    )
    .await;
    let before = h.handle.snapshot().await.unwrap();
    assert!(!before.seeding);
    assert_eq!(before.torrents.len(), 3);
    assert!(before.torrents.iter().all(|t| !t.active && t.uploaded == 0));

    h.handle.start().await.unwrap();
    h.handle.start().await.unwrap(); // idempotent
    settle().await;
    let snapshot = h.handle.snapshot().await.unwrap();
    assert!(snapshot.seeding);
    assert_eq!(
        snapshot.client.as_ref().unwrap().user_agent,
        "qBittorrent/5.0.0"
    );
    let active: Vec<&Torrent> = snapshot.torrents.iter().filter(|t| t.active).collect();
    assert_eq!(active.len(), 2);
    let global = snapshot.global_speed.get();
    assert!((30_000..160_000).contains(&global));
    for t in &active {
        assert_eq!(
            (t.seeders, t.leechers, t.interval),
            (Some(9), Some(5), Some(1000))
        );
        let last = t.last_announce.as_ref().unwrap();
        assert_eq!((last.event, last.ok), (AnnounceEvent::Started, true));
        assert!(t.next_announce_at.is_some());
        // Same swarm shape: the global speed is split evenly.
        assert_eq!(t.speed.get(), global / 2);
    }
    let events = h.drain();
    assert!(matches!(events.first(), Some(Event::SeedingStarted { .. })));
    assert!(events.iter().any(|e| matches!(e, Event::Stats { .. })));

    // Regular announces after the interval report speed * elapsed (the interval is shorter than
    // the 20 min speed refresh), in whole 16 KiB blocks.
    tokio::time::sleep(Duration::from_secs(1000)).await;
    settle().await;
    for t in &active {
        let announces = h.tracker.events_for(t.info_hash);
        assert_eq!(announces.len(), 2, "{announces:?}");
        assert_eq!(announces[0], (AnnounceEvent::Started, 0));
        assert_eq!(
            announces[1],
            (
                AnnounceEvent::None,
                crate::bandwidth::reported_upload(t.speed.get() * 1000)
            )
        );
    }
    let snapshot = h.handle.snapshot().await.unwrap();
    let total: u64 = snapshot.torrents.iter().map(|t| t.uploaded).sum();
    assert_eq!(snapshot.total_uploaded, total);
    assert!(total >= (global / 2) * 2 * 1000);

    // Stop: `stopped` announces carry the final upload (in whole blocks; the list shows it
    // exactly), then seedingStopped.
    h.handle.stop().await.unwrap();
    let after = h.handle.snapshot().await.unwrap();
    assert!(!after.seeding);
    assert_eq!(after.global_speed, BytesPerSecond::ZERO);
    assert!(
        after
            .torrents
            .iter()
            .all(|t| !t.active && t.speed == BytesPerSecond::ZERO && t.next_announce_at.is_none())
    );
    for t in &active {
        let announces = h.tracker.events_for(t.info_hash);
        assert_eq!(announces.last().unwrap().0, AnnounceEvent::Stopped);
        let torrent = h.torrent(t.info_hash).await.unwrap();
        assert_eq!(
            announces.last().unwrap().1,
            crate::bandwidth::reported_upload(torrent.uploaded)
        );
        assert_eq!(torrent.last_announce.unwrap().event, AnnounceEvent::Stopped);
    }
    let events = h.drain();
    assert!(matches!(events.last(), Some(Event::SeedingStopped)));
    let count = h.tracker.requests().len();
    h.handle.stop().await.unwrap(); // idempotent
    assert_eq!(h.tracker.requests().len(), count);
    h.handle.clone().shutdown().await.unwrap();
    assert!(matches!(
        h.handle.snapshot().await,
        Err(Error::EngineStopped)
    ));
}

#[tokio::test(start_paused = true)]
async fn ratio_target_archives_and_replaces() {
    let mut h = Harness::new(
        &[("one", 1_000_000, TRACKER), ("two", 1_000_000, TRACKER)],
        |c| {
            c.simultaneous_seed = 1;
            c.upload_ratio_target = 0.5;
            c.min_upload_rate = 100;
            c.max_upload_rate = 100;
        },
        Box::new(|_| ok(10, 5, 60)),
    )
    .await;
    h.handle.start().await.unwrap();
    settle().await;
    let first = h
        .handle
        .snapshot()
        .await
        .unwrap()
        .torrents
        .into_iter()
        .find(|t| t.active)
        .unwrap();
    assert_eq!(first.speed, BytesPerSecond(100_000));
    // 60 s at 100 kB/s = 6 MB reported, way above 0.5 * 1 MB.
    tokio::time::sleep(Duration::from_secs(60)).await;
    settle().await;
    let events = h.drain();
    assert_eq!(
        removed(&events),
        [(first.info_hash, RemovalReason::RatioReached)]
    );
    assert_eq!(
        h.tracker
            .events_for(first.info_hash)
            .iter()
            .map(|e| e.0)
            .collect::<Vec<_>>(),
        [
            AnnounceEvent::Started,
            AnnounceEvent::None,
            AnnounceEvent::Stopped
        ]
    );
    assert!(
        h.data
            .archive_dir()
            .join(format!("{}.torrent", first.name))
            .exists()
    );
    let snapshot = h.handle.snapshot().await.unwrap();
    assert_eq!(snapshot.torrents.len(), 1);
    assert!(snapshot.torrents[0].active, "the free slot is refilled");
}

#[tokio::test(start_paused = true)]
async fn swarm_without_leechers_is_dropped_unless_kept() {
    let mut h = Harness::new(
        &[("lonely", 1000, TRACKER)],
        |c| c.keep_torrent_with_zero_leechers = false,
        Box::new(|_| ok(10, 0, 1800)),
    )
    .await;
    h.handle.start().await.unwrap();
    settle().await;
    let events = h.drain();
    assert_eq!(removed(&events), [(h.hashes[0], RemovalReason::NoLeechers)]);
    assert_eq!(
        h.tracker
            .events_for(h.hashes[0])
            .iter()
            .map(|e| e.0)
            .collect::<Vec<_>>(),
        [AnnounceEvent::Started, AnnounceEvent::Stopped]
    );

    let mut kept = Harness::new(
        &[("lonely", 1000, TRACKER)],
        |_| {},
        Box::new(|_| ok(10, 0, 1800)),
    )
    .await;
    kept.handle.start().await.unwrap();
    settle().await;
    assert_eq!(removed(&kept.drain()), Vec::new());
    let torrent = kept.torrent(kept.hashes[0]).await.unwrap();
    assert!(torrent.active);
    assert_eq!(torrent.speed, BytesPerSecond::ZERO, "no leecher, no upload");

    // Turning the option off applies immediately.
    let mut config = kept.handle.snapshot().await.unwrap().config;
    config.keep_torrent_with_zero_leechers = false;
    kept.handle.update_config(config).await.unwrap();
    assert_eq!(
        removed(&kept.drain()),
        [(kept.hashes[0], RemovalReason::NoLeechers)]
    );
}

#[tokio::test(start_paused = true)]
async fn torrent_that_cannot_be_archived_stays_out() {
    let mut h = Harness::with(
        &[("stuck", 1000, TRACKER)],
        |c| c.keep_torrent_with_zero_leechers = false,
        Box::new(|_| ok(10, 0, 1800)),
        |s| s.options.rescan_interval = Duration::from_secs(30),
    )
    .await;
    let hash = h.hashes[0];
    // A file where the archive directory should be: nothing can be moved there.
    std::fs::remove_dir(h.data.archive_dir()).unwrap();
    std::fs::write(h.data.archive_dir(), b"").unwrap();
    h.handle.start().await.unwrap();
    settle().await;
    assert_eq!(removed(&h.drain()), [(hash, RemovalReason::NoLeechers)]);
    let file = h.data.torrents_dir().join("stuck.torrent");
    assert!(file.exists());

    // The scans that still find the file do not bring it back (it used to announce `started`
    // then `stopped` at every scan).
    tokio::time::sleep(Duration::from_secs(95)).await;
    settle().await;
    assert!(h.torrent(hash).await.is_none());
    assert_eq!(h.tracker.sent(hash), [Started, Stopped]);

    // Once the file has gone, the torrent can be added again.
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    tokio::time::sleep(Duration::from_secs(30)).await;
    settle().await;
    std::fs::write(&file, bytes).unwrap();
    tokio::time::sleep(Duration::from_secs(30)).await;
    settle().await;
    assert_eq!(h.tracker.sent(hash), [Started, Stopped, Started, Stopped]);
}

#[tokio::test(start_paused = true)]
async fn failing_trackers_rotate_back_off_and_give_up() {
    let mut h = Harness::new(
        &[(
            "flaky",
            1000,
            &["http://down.test/announce", "udp://also-down.test:6969"],
        )],
        |_| {},
        Box::new(|_| Some(Err(TrackerError::Timeout))),
    )
    .await;
    h.handle.start().await.unwrap();
    let start = tokio::time::Instant::now();
    settle().await;
    assert_eq!(h.tracker.requests().len(), 1);
    let mut times = vec![0];
    for _ in 0..4 {
        let before = h.tracker.requests().len();
        while h.tracker.requests().len() == before {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        times.push(start.elapsed().as_secs());
    }
    settle().await;
    let requests = h.tracker.requests();
    assert_eq!(requests.len(), 5);
    // Every attempt is a `started` (no tracker acknowledged us), alternating trackers.
    assert!(requests.iter().all(|r| r.event == AnnounceEvent::Started));
    let hosts: Vec<String> = requests.iter().map(|r| r.url.host().to_string()).collect();
    assert_eq!(
        hosts,
        [
            "down.test",
            "also-down.test",
            "down.test",
            "also-down.test",
            "down.test"
        ]
    );
    // Exponential backoff: 0, 5, 15, 35, 75 s.
    assert_eq!(times, [0, 5, 15, 35, 75]);
    let events = h.drain();
    assert_eq!(
        removed(&events),
        [(h.hashes[0], RemovalReason::TooManyFailures)]
    );
    assert!(h.data.archive_dir().join("flaky.torrent").exists());
    let failed: Vec<u32> = events
        .iter()
        .filter_map(|e| match e {
            Event::TorrentUpdated { torrent } => Some(torrent.consecutive_failures),
            _ => None,
        })
        .collect();
    assert!(failed.ends_with(&[1, 2, 3, 4]), "{failed:?}");
}

#[tokio::test(start_paused = true)]
async fn live_config_changes() {
    let mut h = Harness::new(
        &[
            ("a", 1000, TRACKER),
            ("b", 1000, TRACKER),
            ("c", 1000, TRACKER),
        ],
        |c| c.simultaneous_seed = 1,
        Box::new(|_| ok(3, 3, 1800)),
    )
    .await;
    h.handle.start().await.unwrap();
    settle().await;
    let count_active = |s: &Snapshot| s.torrents.iter().filter(|t| t.active).count();
    assert_eq!(count_active(&h.handle.snapshot().await.unwrap()), 1);

    let mut config = h.handle.snapshot().await.unwrap().config;
    config.simultaneous_seed = 3;
    config.min_upload_rate = 500;
    config.max_upload_rate = 500;
    let applied = h.handle.update_config(config.clone()).await.unwrap();
    assert_eq!(applied, config);
    settle().await;
    let snapshot = h.handle.snapshot().await.unwrap();
    assert_eq!(count_active(&snapshot), 3);
    assert_eq!(snapshot.global_speed, BytesPerSecond(500_000));
    assert!(!snapshot.restart_required);
    assert_eq!(h.data.load_config().unwrap(), config, "persisted");

    config.simultaneous_seed = 2;
    h.handle.update_config(config.clone()).await.unwrap();
    settle().await;
    let snapshot = h.handle.snapshot().await.unwrap();
    assert_eq!(count_active(&snapshot), 2);
    let stops = h
        .tracker
        .requests()
        .iter()
        .filter(|r| r.event == AnnounceEvent::Stopped)
        .count();
    assert_eq!(stops, 1, "the deactivated torrent leaves the swarm");

    config.client = "transmission-3.00.client".into();
    h.handle.update_config(config.clone()).await.unwrap();
    let events = h.drain();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::ConfigChanged {
            restart_required: true,
            ..
        }
    )));
    let snapshot = h.handle.snapshot().await.unwrap();
    assert!(snapshot.restart_required);
    assert_eq!(snapshot.client.unwrap().file, "qbittorrent-5.0.0.client");

    // Invalid configurations are rejected and change nothing.
    let mut bad = config.clone();
    bad.client = "nope.client".into();
    assert_eq!(
        h.handle.update_config(bad).await.unwrap_err().code(),
        crate::ErrorCode::InvalidConfig
    );
    let mut bad = config.clone();
    bad.max_upload_rate = 1;
    assert_eq!(
        h.handle.update_config(bad).await.unwrap_err().code(),
        crate::ErrorCode::InvalidConfig
    );
    assert_eq!(h.handle.snapshot().await.unwrap().config, config);

    // Restarting applies the new client.
    h.handle.stop().await.unwrap();
    h.handle.start().await.unwrap();
    settle().await;
    let snapshot = h.handle.snapshot().await.unwrap();
    assert_eq!(snapshot.client.unwrap().user_agent, "Transmission/3.00");
    assert!(!snapshot.restart_required);
    assert!(
        h.tracker
            .requests()
            .last()
            .unwrap()
            .peer_id
            .as_bytes()
            .starts_with(b"-TR3000-")
    );
}

#[tokio::test(start_paused = true)]
async fn add_and_remove_torrents() {
    let mut h = Harness::new(
        &[("existing", 1000, TRACKER)],
        |_| {},
        Box::new(|_| ok(3, 3, 1800)),
    )
    .await;
    h.handle.start().await.unwrap();
    settle().await;
    h.drain();

    let bytes = torrent_bytes("new one", 4242, TRACKER);
    let torrent = h
        .handle
        .add_torrent("../evil/new one.torrent", bytes.clone())
        .await
        .unwrap();
    assert_eq!(torrent.name, "new one");
    assert_eq!(torrent.size, 4242);
    assert!(torrent.active);
    assert!(h.data.torrents_dir().join("new one.torrent").exists());
    settle().await;
    let events = h.drain();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::TorrentAdded { torrent } if torrent.name == "new one"))
    );
    assert_eq!(
        h.tracker.events_for(torrent.info_hash)[0].0,
        AnnounceEvent::Started
    );

    let conflict = h
        .handle
        .add_torrent("again.torrent", bytes)
        .await
        .unwrap_err();
    assert_eq!(conflict.code(), crate::ErrorCode::Conflict);
    assert!(!h.data.torrents_dir().join("again.torrent").exists());
    let invalid = h
        .handle
        .add_torrent("x.torrent", b"garbage".to_vec())
        .await
        .unwrap_err();
    assert_eq!(invalid.code(), crate::ErrorCode::InvalidTorrent);

    h.handle.remove_torrent(torrent.info_hash).await.unwrap();
    settle().await;
    assert_eq!(
        removed(&h.drain()),
        [(torrent.info_hash, RemovalReason::Deleted)]
    );
    assert!(!h.data.archive_dir().join("new one.torrent").exists());
    assert!(!h.data.torrents_dir().join("new one.torrent").exists());
    assert_eq!(
        h.tracker.events_for(torrent.info_hash).last().unwrap().0,
        AnnounceEvent::Stopped
    );
    let missing = h
        .handle
        .remove_torrent(torrent.info_hash)
        .await
        .unwrap_err();
    assert_eq!(missing.code(), crate::ErrorCode::NotFound);
}

// ---------------------------------------------------------------------------------------------
// Pausing a torrent
// ---------------------------------------------------------------------------------------------

fn paused_in_state(data: &DataDir) -> Vec<InfoHash> {
    State::load(&data.state_file()).paused.into_iter().collect()
}

#[tokio::test(start_paused = true)]
async fn pausing_frees_the_slot_and_survives_restarts() {
    let mut h = Harness::new(
        &[
            ("one", 1000, TRACKER),
            ("two", 1000, TRACKER),
            ("three", 1000, TRACKER),
        ],
        |c| c.simultaneous_seed = 2,
        Box::new(|_| ok(3, 3, 1800)),
    )
    .await;
    h.handle.start().await.unwrap();
    settle().await;
    let active = |s: &Snapshot| -> Vec<InfoHash> {
        s.torrents
            .iter()
            .filter(|t| t.active)
            .map(|t| t.info_hash)
            .collect()
    };
    let before = active(&h.handle.snapshot().await.unwrap());
    let (paused, kept) = (before[0], before[1]);
    let queued = *h.hashes.iter().find(|x| !before.contains(x)).unwrap();
    assert_eq!(h.tracker.sent(queued), Vec::new());

    // The paused torrent leaves the swarm; the queued one takes its slot.
    h.handle.pause_torrent(paused).await.unwrap();
    settle().await;
    assert_eq!(h.tracker.sent(paused), [Started, Stopped]);
    assert_eq!(h.tracker.sent(queued), [Started]);
    let torrent = h.torrent(paused).await.unwrap();
    assert!(torrent.paused && !torrent.active);
    assert_eq!(torrent.last_announce.unwrap().event, Stopped);
    let mut now_active = active(&h.handle.snapshot().await.unwrap());
    now_active.sort();
    let mut expected = vec![kept, queued];
    expected.sort();
    assert_eq!(now_active, expected);
    assert_eq!(paused_in_state(&h.data), [paused]);

    // Idempotent; unknown torrents are reported.
    let count = h.tracker.requests().len();
    h.handle.pause_torrent(paused).await.unwrap();
    settle().await;
    assert_eq!(h.tracker.requests().len(), count);
    let unknown = InfoHash::new([0x42; 20]);
    for result in [
        h.handle.pause_torrent(unknown).await,
        h.handle.resume_torrent(unknown).await,
    ] {
        assert_eq!(result.unwrap_err().code(), crate::ErrorCode::NotFound);
    }

    // Stopping and starting seeding keep the pause; so does a restart of the engine.
    h.handle.stop().await.unwrap();
    h.handle.start().await.unwrap();
    settle().await;
    assert!(h.torrent(paused).await.unwrap().paused);
    assert_eq!(h.tracker.sent(paused), [Started, Stopped]);
    h.restart().await;
    let snapshot = h.handle.snapshot().await.unwrap();
    let torrent = snapshot
        .torrents
        .iter()
        .find(|t| t.info_hash == paused)
        .unwrap();
    assert!(torrent.paused);
    h.handle.start().await.unwrap();
    settle().await;
    assert_eq!(active(&h.handle.snapshot().await.unwrap()).len(), 2);
    assert_eq!(h.tracker.sent(paused), [Started, Stopped]);

    // Resumed while every slot is taken: queued, then picked when a slot frees up.
    h.handle.resume_torrent(paused).await.unwrap();
    settle().await;
    let torrent = h.torrent(paused).await.unwrap();
    assert!(!torrent.paused && !torrent.active);
    assert_eq!(paused_in_state(&h.data), Vec::new());
    h.handle.pause_torrent(kept).await.unwrap();
    settle().await;
    assert!(h.torrent(paused).await.unwrap().active);
    assert_eq!(h.tracker.sent(paused), [Started, Stopped, Started]);

    // A paused torrent that leaves the list leaves state.json too.
    assert_eq!(paused_in_state(&h.data), [kept]);
    h.handle.remove_torrent(kept).await.unwrap();
    assert_eq!(paused_in_state(&h.data), Vec::new());
}

#[tokio::test(start_paused = true)]
async fn paused_torrents_are_never_removed_by_the_engine() {
    let mut h = Harness::with(
        &[("lonely", 1000, TRACKER)],
        |c| c.keep_torrent_with_zero_leechers = false,
        Box::new(|_| ok(10, 0, 1800)),
        |s| s.delay = delay_for(Started, 5),
    )
    .await;
    let hash = h.hashes[0];
    h.handle.start().await.unwrap();
    settle().await;
    // Paused while its `started` is in flight: the answer (no leechers) lands afterwards.
    h.handle.pause_torrent(hash).await.unwrap();
    tokio::time::sleep(Duration::from_secs(6)).await;
    settle().await;
    assert_eq!(h.tracker.landed(hash), [Started, Stopped]);
    // Rules applied to the whole list when the configuration changes skip it too.
    let mut config = h.handle.snapshot().await.unwrap().config;
    config.upload_ratio_target = 0.0;
    h.handle.update_config(config).await.unwrap();
    settle().await;
    assert_eq!(removed(&h.drain()), Vec::new());
    let torrent = h.torrent(hash).await.unwrap();
    assert!(torrent.paused && !torrent.active);
    assert!(h.data.torrents_dir().join("lonely.torrent").exists());
}

// ---------------------------------------------------------------------------------------------
// Announce log
// ---------------------------------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn announce_log_records_each_exchange_without_secrets() {
    const PRIVATE: &[&str] = &["https://t.example:8443/0123456789abcdef/announce?passkey=s3cret"];
    let h = Harness::with(
        &[("private", 1_000_000_000, PRIVATE)],
        |_| {},
        Box::new(|r: &AnnounceRequest| match r.event {
            Regular => Some(Err(TrackerError::Failure("unregistered torrent".into()))),
            _ => ok(11, 4, 1800),
        }),
        |s| s.delay = delay_for(Started, 2),
    )
    .await;
    let hash = h.hashes[0];
    assert_eq!(h.handle.announce_log(hash).await.unwrap(), Vec::new());
    h.handle.start().await.unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    tokio::time::sleep(Duration::from_secs(1800)).await;
    settle().await;
    h.handle.stop().await.unwrap();

    // Newest first, each with the value the request reported.
    let log = h.handle.announce_log(hash).await.unwrap();
    let events: Vec<AnnounceEvent> = log.iter().map(|r| r.event).collect();
    assert_eq!(events, [Stopped, Regular, Started]);
    let reported: Vec<u64> = log.iter().rev().map(|r| r.uploaded).collect();
    let sent: Vec<u64> = h.tracker.events_for(hash).iter().map(|e| e.1).collect();
    assert_eq!(reported, sent);
    assert!(reported[1] > 0 && reported[1].is_multiple_of(crate::bandwidth::BLOCK_SIZE));
    assert!(log[0].at >= log[2].at);
    let started = &log[2];
    assert_eq!(started.duration_ms, 2000);
    assert_eq!(
        started.outcome,
        AnnounceOutcome::Success {
            interval: 1800,
            seeders: 11,
            leechers: 4,
        }
    );
    assert_eq!(
        log[1].outcome,
        AnnounceOutcome::Failure {
            error: "tracker error: unregistered torrent".into()
        }
    );
    // The tracker without its path and query, where private trackers put the passkey.
    assert!(log.iter().all(|r| r.tracker == "https://t.example:8443"));
    let json = serde_json::to_string(&log).unwrap();
    assert!(
        !json.contains("s3cret") && !json.contains("0123456789abcdef"),
        "{json}"
    );

    // Unknown torrents are reported; the log leaves with its torrent.
    let unknown = InfoHash::new([0x42; 20]);
    let missing = h.handle.announce_log(unknown).await.unwrap_err();
    assert_eq!(missing.code(), crate::ErrorCode::NotFound);
    h.handle.remove_torrent(hash).await.unwrap();
    let gone = h.handle.announce_log(hash).await.unwrap_err();
    assert_eq!(gone.code(), crate::ErrorCode::NotFound);
}

#[tokio::test(start_paused = true)]
async fn announce_log_keeps_the_last_fifty() {
    let h = Harness::new(
        &[("busy", 1_000_000_000, TRACKER)],
        |_| {},
        Box::new(|_| ok(3, 3, 60)),
    )
    .await;
    let hash = h.hashes[0];
    h.handle.start().await.unwrap();
    settle().await;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_secs(60)).await;
        settle().await;
    }
    let sent = h.tracker.events_for(hash);
    assert!(sent.len() > ANNOUNCE_LOG_LEN, "{}", sent.len());
    let log = h.handle.announce_log(hash).await.unwrap();
    assert_eq!(log.len(), ANNOUNCE_LOG_LEN);
    // The oldest ones (the `started` among them) were dropped.
    let kept: Vec<(AnnounceEvent, u64)> = log.iter().rev().map(|r| (r.event, r.uploaded)).collect();
    assert_eq!(kept, sent[sent.len() - ANNOUNCE_LOG_LEN..]);
}

#[tokio::test(start_paused = true)]
async fn stop_is_bounded_by_the_deadline() {
    let h = Harness::new(
        &[("slow", 1000, TRACKER)],
        |_| {},
        Box::new(|r: &AnnounceRequest| {
            if r.event == AnnounceEvent::Stopped {
                None
            } else {
                ok(3, 3, 1800)
            }
        }),
    )
    .await;
    h.handle.start().await.unwrap();
    settle().await;
    let start = tokio::time::Instant::now();
    h.handle.stop().await.unwrap();
    assert_eq!(start.elapsed().as_secs(), 10);
    // A start requested right after works.
    h.handle.start().await.unwrap();
    assert!(h.handle.snapshot().await.unwrap().seeding);
}

#[tokio::test(start_paused = true)]
async fn torrent_without_acknowledged_start_sends_no_stopped() {
    let h = Harness::new(
        &[("x", 1000, TRACKER)],
        |_| {},
        Box::new(|_| Some(Err(TrackerError::Status(500)))),
    )
    .await;
    h.handle.start().await.unwrap();
    settle().await;
    h.handle.shutdown().await.unwrap();
    assert!(
        h.tracker
            .requests()
            .iter()
            .all(|r| r.event == AnnounceEvent::Started)
    );
}

// ---------------------------------------------------------------------------------------------
// Per-torrent ordering of announces (a `stopped` never races an earlier announce)
// ---------------------------------------------------------------------------------------------

fn delay_for(event: AnnounceEvent, seconds: u64) -> Box<Delay> {
    Box::new(move |r: &AnnounceRequest| {
        if r.event == event {
            Duration::from_secs(seconds)
        } else {
            Duration::ZERO
        }
    })
}

#[tokio::test(start_paused = true)]
async fn removal_waits_for_the_started_in_flight_then_sends_stopped() {
    let h = Harness::with(
        &[("slow", 1000, TRACKER)],
        |_| {},
        Box::new(|_| ok(3, 3, 1800)),
        |s| s.delay = delay_for(Started, 5),
    )
    .await;
    let hash = h.hashes[0];
    h.handle.start().await.unwrap();
    settle().await;
    assert_eq!(h.tracker.sent(hash), [Started]);
    // Removed while its `started` is in flight (it used to get no `stopped` at all).
    h.handle.remove_torrent(hash).await.unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(h.tracker.sent(hash), [Started], "the stopped waits");
    tokio::time::sleep(Duration::from_secs(2)).await;
    settle().await;
    assert_eq!(h.tracker.sent(hash), [Started, Stopped]);
    assert_eq!(h.tracker.landed(hash), [Started, Stopped]);
}

#[tokio::test(start_paused = true)]
async fn stop_lands_after_a_regular_announce_in_flight() {
    let mut h = Harness::with(
        &[("busy", 1000, TRACKER)],
        |_| {},
        Box::new(|_| ok(3, 3, 1800)),
        |s| s.delay = delay_for(Regular, 3),
    )
    .await;
    let hash = h.hashes[0];
    h.handle.start().await.unwrap();
    settle().await;
    tokio::time::sleep(Duration::from_secs(1800)).await;
    settle().await;
    assert_eq!(h.tracker.sent(hash), [Started, Regular]);
    let start = tokio::time::Instant::now();
    h.handle.stop().await.unwrap();
    // The regular announce lands 3 s after it was sent, just before `stop` was called.
    let waited = start.elapsed();
    assert!(
        waited > Duration::from_secs(2) && waited <= Duration::from_secs(3),
        "{waited:?}"
    );
    assert_eq!(h.tracker.landed(hash), [Started, Regular, Stopped]);
    let torrent = h.torrent(hash).await.unwrap();
    assert_eq!(torrent.last_announce.unwrap().event, Stopped);
    assert!(matches!(h.drain().last(), Some(Event::SeedingStopped)));
}

#[tokio::test(start_paused = true)]
async fn unanswered_started_is_cancelled_at_half_the_deadline_and_still_stopped() {
    let h = Harness::new(
        &[("silent", 1000, TRACKER)],
        |_| {},
        Box::new(|r: &AnnounceRequest| {
            if r.event == Started {
                None
            } else {
                ok(3, 3, 1800)
            }
        }),
    )
    .await;
    let hash = h.hashes[0];
    h.handle.start().await.unwrap();
    settle().await;
    let start = tokio::time::Instant::now();
    h.handle.stop().await.unwrap();
    // stop_timeout is 10 s: 5 s for the announce in flight, then the `stopped` (it may have
    // registered us).
    assert_eq!(start.elapsed().as_secs(), 5);
    assert_eq!(h.tracker.sent(hash), [Started, Stopped]);
}

#[tokio::test(start_paused = true)]
async fn started_that_never_reached_the_tracker_gets_no_stopped() {
    let h = Harness::with(
        &[("unreachable", 1000, TRACKER)],
        |_| {},
        Box::new(|r: &AnnounceRequest| {
            if r.event == Started {
                Some(Err(TrackerError::Connect("refused".into())))
            } else {
                ok(3, 3, 1800)
            }
        }),
        |s| s.delay = delay_for(Started, 3),
    )
    .await;
    let hash = h.hashes[0];
    h.handle.start().await.unwrap();
    settle().await;
    h.handle.remove_torrent(hash).await.unwrap();
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(h.tracker.sent(hash), [Started]);
}

#[tokio::test(start_paused = true)]
async fn readded_torrent_starts_after_its_previous_stopped_landed() {
    let h = Harness::with(
        &[("again", 1000, TRACKER)],
        |_| {},
        Box::new(|_| ok(3, 3, 1800)),
        |s| s.delay = delay_for(Stopped, 3),
    )
    .await;
    let hash = h.hashes[0];
    h.handle.start().await.unwrap();
    settle().await;
    h.handle.remove_torrent(hash).await.unwrap();
    let torrent = h
        .handle
        .add_torrent("again.torrent", torrent_bytes("again", 1000, TRACKER))
        .await
        .unwrap();
    assert!(torrent.active);
    settle().await;
    assert_eq!(h.tracker.sent(hash), [Started, Stopped], "queued");
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(h.tracker.landed(hash), [Started, Stopped, Started]);
    let torrent = h.torrent(hash).await.unwrap();
    assert_eq!(torrent.last_announce.unwrap().event, Started);
}

// ---------------------------------------------------------------------------------------------
// External addresses
// ---------------------------------------------------------------------------------------------

static IPV6_LOOKUPS: AtomicU16 = AtomicU16::new(0);

#[tokio::test(start_paused = true)]
async fn shutdown_waits_for_the_stopped_of_a_torrent_paused_just_before() {
    let h = Harness::with(
        &[("paused", 1000, TRACKER)],
        |_| {},
        Box::new(|_| ok(3, 3, 1800)),
        |s| s.delay = delay_for(Stopped, 5),
    )
    .await;
    let hash = h.hashes[0];
    h.handle.start().await.unwrap();
    settle().await;
    h.handle.pause_torrent(hash).await.unwrap();
    // No torrent is active any more: the shutdown used to return at once, cutting the
    // `stopped` short.
    h.handle.clone().shutdown().await.unwrap();
    assert_eq!(h.tracker.landed(hash), [Started, Stopped]);
}

/// A new address at every lookup: `2001:4860::<lookup number>`.
#[allow(clippy::unnecessary_wraps)] // the signature of `Backend::local_ipv6`
fn changing_ipv6() -> Option<Ipv6Addr> {
    let n = IPV6_LOOKUPS.fetch_add(1, Ordering::SeqCst) + 1;
    Some(Ipv6Addr::new(0x2001, 0x4860, 0, 0, 0, 0, 0, n))
}

#[tokio::test(start_paused = true)]
async fn ipv6_is_refreshed_on_the_ip_timer() {
    let h = Harness::with(
        &[("v6", 1000, TRACKER)],
        |c| c.client = "transmission-3.00.client".into(),
        Box::new(|_| ok(3, 3, 2000)),
        |s| {
            s.options.ip_discovery = true;
            s.local_ipv6 = changing_ipv6;
        },
    )
    .await;
    h.handle.start().await.unwrap();
    settle().await;
    // Announces at 0, 2000, 4000 and 6000 s; the address is looked up again at 90 min (5400 s).
    tokio::time::sleep(Duration::from_secs(6000)).await;
    settle().await;
    let addresses: Vec<Option<u16>> = h
        .tracker
        .requests()
        .iter()
        .map(|r| r.ipv6.map(|ip| ip.segments()[7]))
        .collect();
    assert_eq!(addresses, [Some(1), Some(1), Some(1), Some(2)]);
}

// ---------------------------------------------------------------------------------------------
// Data directory ownership and the persistent peer port (real time, real sockets)
// ---------------------------------------------------------------------------------------------

async fn bare_engine(data: &DataDir, listen_port: Option<u16>) -> Result<EngineHandle> {
    let tracker = Arc::new(FakeTracker {
        log: Mutex::new(Vec::new()),
        landed: Arc::default(),
        script: Box::new(|_| None),
        delay: Box::new(|_| Duration::ZERO),
    });
    let backend = Backend {
        announcers: Arc::new(move |_proxy, _udp| {
            Ok(Arc::new(Fake(Arc::clone(&tracker))) as Arc<dyn Announcer>)
        }),
        local_ipv6: no_ipv6,
    };
    let options = EngineOptions {
        header_environment: Some(crate::profile::test_env()),
        listen_port,
        ip_discovery: false,
        watch_filesystem: false,
        ..EngineOptions::default()
    };
    Engine::spawn_with(data.clone(), options, backend).await
}

fn saved_port(data: &DataDir) -> Option<u16> {
    State::load(&data.state_file()).peer_port
}

#[tokio::test]
async fn one_engine_per_data_directory() {
    let dir = tempfile::tempdir().unwrap();
    let data = DataDir::new(dir.path().join("data"));
    let first = bare_engine(&data, Some(0)).await.unwrap();
    assert!(data.is_locked().unwrap());
    let second = bare_engine(&data, Some(0)).await.unwrap_err();
    assert_eq!(second.code(), crate::ErrorCode::Conflict);
    assert!(second.to_string().contains("already running"), "{second}");
    // The engine that was refused did not stop the first one.
    assert!(!first.snapshot().await.unwrap().seeding);

    first.shutdown().await.unwrap();
    assert!(
        !data.is_locked().unwrap(),
        "released before shutdown returns"
    );

    // Dropping every handle shuts the engine down, which releases the directory too.
    drop(bare_engine(&data, Some(0)).await.unwrap());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while data.is_locked().unwrap() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "lock never released"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn peer_port_is_kept_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let data = DataDir::new(dir.path());
    let engine = bare_engine(&data, None).await.unwrap();
    let port = saved_port(&data).unwrap();
    assert!((49152..=65534).contains(&port), "{port}");
    assert!(
        std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port)).is_err(),
        "bound by the engine"
    );
    engine.shutdown().await.unwrap();

    let engine = bare_engine(&data, None).await.unwrap();
    assert_eq!(saved_port(&data), Some(port), "reused");
    assert!(std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port)).is_err());
    engine.shutdown().await.unwrap();

    // Taken by another program: a new port is chosen, and saved.
    let squatter = std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port)).unwrap();
    let engine = bare_engine(&data, None).await.unwrap();
    let new_port = saved_port(&data).unwrap();
    assert_ne!(new_port, port);
    engine.shutdown().await.unwrap();
    drop(squatter);

    // An explicit port wins and is not saved.
    let engine = bare_engine(&data, Some(0)).await.unwrap();
    assert_eq!(saved_port(&data), Some(new_port));
    engine.shutdown().await.unwrap();
}
