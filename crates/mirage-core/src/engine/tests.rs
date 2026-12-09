//! Engine tests with a scripted in-memory tracker and paused (virtual) time.

use std::sync::Mutex;

use tokio::sync::broadcast::error::TryRecvError;

use super::*;
use crate::metainfo::testing::torrent_bytes;
use crate::model::{AnnounceEvent, RemovalReason};
use crate::tracker::{AnnounceRequest, AnnounceResponse, BoxFuture};
use crate::types::BytesPerSecond;

type Script =
    dyn Fn(&AnnounceRequest) -> Option<Result<AnnounceResponse, TrackerError>> + Send + Sync;

struct FakeTracker {
    log: Mutex<Vec<AnnounceRequest>>,
    script: Box<Script>,
}

struct Fake(Arc<FakeTracker>);

impl Announcer for Fake {
    fn announce(
        &self,
        request: AnnounceRequest,
    ) -> BoxFuture<Result<AnnounceResponse, TrackerError>> {
        let reply = (self.0.script)(&request);
        if let Ok(mut log) = self.0.log.lock() {
            log.push(request);
        }
        Box::pin(async move {
            match reply {
                Some(reply) => reply,
                None => std::future::pending().await,
            }
        })
    }

    fn fetch(
        &self,
        _url: String,
        _headers: Vec<(String, String)>,
    ) -> BoxFuture<Result<Vec<u8>, TrackerError>> {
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
}

struct Harness {
    _dir: tempfile::TempDir,
    data: DataDir,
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
        let tracker = Arc::new(FakeTracker {
            log: Mutex::new(Vec::new()),
            script,
        });
        let fake = Arc::clone(&tracker);
        let factory: AnnouncerFactory =
            Arc::new(move |_proxy| Ok(Arc::new(Fake(Arc::clone(&fake))) as Arc<dyn Announcer>));
        let mut options = EngineOptions {
            header_environment: Some(crate::profile::test_env()),
            listen_port: Some(0),
            ip_discovery: false,
            watch_filesystem: false,
            rng_seed: Some(7),
            rescan_interval: Duration::from_secs(365 * 24 * 3600),
            ..EngineOptions::default()
        };
        options.stop_timeout = Duration::from_secs(10);
        let handle = Engine::spawn_with(data.clone(), options, factory)
            .await
            .unwrap();
        let events = handle.subscribe();
        Self {
            _dir: dir,
            data,
            handle,
            tracker,
            events,
            hashes,
        }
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

    // Regular announces after the interval report exactly speed * elapsed (the interval is shorter
    // than the 20 min speed refresh).
    tokio::time::sleep(Duration::from_secs(1000)).await;
    settle().await;
    for t in &active {
        let announces = h.tracker.events_for(t.info_hash);
        assert_eq!(announces.len(), 2, "{announces:?}");
        assert_eq!(announces[0], (AnnounceEvent::Started, 0));
        assert_eq!(announces[1], (AnnounceEvent::None, t.speed.get() * 1000));
    }
    let snapshot = h.handle.snapshot().await.unwrap();
    let total: u64 = snapshot.torrents.iter().map(|t| t.uploaded).sum();
    assert_eq!(snapshot.total_uploaded, total);
    assert!(total >= (global / 2) * 2 * 1000);

    // Stop: `stopped` announces carry the final upload, then seedingStopped.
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
        assert_eq!(announces.last().unwrap().1, torrent.uploaded);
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
    assert!(h.data.archive_dir().join("new one.torrent").exists());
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
