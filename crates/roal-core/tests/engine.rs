//! End-to-end engine test through the public API, against in-process mock HTTP and UDP
//! trackers on localhost (real time, short intervals). No external network access.

// Test code: a panic is the failure report, and the scenario reads best as one function.
#![allow(clippy::unwrap_used, clippy::too_many_lines)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use roal_core::model::{AnnounceEvent, AnnounceOutcome, Event, RemovalReason};
use roal_core::{
    Config, DataDir, EngineHandle, EngineOptions, HeaderEnvironment, InfoHash, Metainfo,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::broadcast;

/// What a mock tracker saw: (tracker kind, event, uploaded, info hash).
type Log = Arc<Mutex<Vec<(&'static str, AnnounceEvent, u64, InfoHash)>>>;
/// UDP announces: (peer port in the announce, source port of the datagram).
type Ports = Arc<Mutex<Vec<(u16, u16)>>>;

fn torrent(name: &str, size: u64, announce: &str) -> Vec<u8> {
    let pieces = size.div_ceil(16384).max(1);
    let mut out = format!("d8:announce{}:{announce}4:infod6:lengthi{size}e4:name{}:{name}12:piece lengthi16384e6:pieces{}:", announce.len(), name.len(), pieces * 20).into_bytes();
    out.extend(std::iter::repeat_n(
        0_u8,
        usize::try_from(pieces * 20).unwrap(),
    ));
    out.extend_from_slice(b"ee");
    out
}

fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            out.push(u8::from_str_radix(&text[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

async fn http_tracker(log: Log) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let log = Arc::clone(&log);
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0_u8; 4096];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    head.extend_from_slice(&buf[..n]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let target = head.split(' ').nth(1).unwrap_or_default().to_owned();
                let query = target.split_once('?').map(|(_, q)| q).unwrap_or_default();
                let mut event = AnnounceEvent::None;
                let mut uploaded = 0;
                let mut hash = [0_u8; 20];
                for pair in query.split('&') {
                    match pair.split_once('=') {
                        Some(("event", "started")) => event = AnnounceEvent::Started,
                        Some(("event", "stopped")) => event = AnnounceEvent::Stopped,
                        Some(("uploaded", v)) => uploaded = v.parse().unwrap(),
                        Some(("info_hash", v)) => hash.copy_from_slice(&percent_decode(v)),
                        _ => {}
                    }
                }
                assert!(head.starts_with("GET /announce?info_hash="), "{head}");
                assert!(head.contains("\r\nUser-Agent: qBittorrent/5.0.0\r\nAccept-Encoding: gzip\r\nConnection: close\r\n\r\n"), "{head}");
                log.lock()
                    .unwrap()
                    .push(("http", event, uploaded, InfoHash::new(hash)));
                let body = b"d8:completei5e10:incompletei3e8:intervali1e5:peers0:e";
                let response = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.write_all(body).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    port
}

async fn udp_tracker(log: Log, ports: Ports) -> u16 {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut buf = [0_u8; 2048];
        loop {
            let Ok((len, from)) = socket.recv_from(&mut buf).await else {
                return;
            };
            if len < 16 {
                continue;
            }
            let action = u32::from_be_bytes(buf[8..12].try_into().unwrap());
            let mut reply = Vec::new();
            reply.extend_from_slice(&action.to_be_bytes());
            reply.extend_from_slice(&buf[12..16]);
            if action == 0 {
                reply.extend_from_slice(&77_u64.to_be_bytes());
            } else if action == 1 && len >= 98 {
                assert_eq!(u64::from_be_bytes(buf[..8].try_into().unwrap()), 77);
                let event = match u32::from_be_bytes(buf[80..84].try_into().unwrap()) {
                    2 => AnnounceEvent::Started,
                    3 => AnnounceEvent::Stopped,
                    _ => AnnounceEvent::None,
                };
                let uploaded = u64::from_be_bytes(buf[72..80].try_into().unwrap());
                let hash: [u8; 20] = buf[16..36].try_into().unwrap();
                let peer_port = u16::from_be_bytes(buf[96..98].try_into().unwrap());
                ports.lock().unwrap().push((peer_port, from.port()));
                log.lock()
                    .unwrap()
                    .push(("udp", event, uploaded, InfoHash::new(hash)));
                for value in [1_u32, 3, 5] {
                    reply.extend_from_slice(&value.to_be_bytes());
                }
            } else {
                continue;
            }
            let _ = socket.send_to(&reply, from).await;
        }
    });
    port
}

async fn wait_for(
    events: &mut broadcast::Receiver<Event>,
    what: &str,
    mut predicate: impl FnMut(&Event) -> bool,
) -> Event {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        match tokio::time::timeout_at(deadline, events.recv()).await {
            Ok(Ok(event)) if predicate(&event) => return event,
            Ok(Ok(_) | Err(broadcast::error::RecvError::Lagged(_))) => {}
            Ok(Err(e)) => panic!("event channel closed while waiting for {what}: {e}"),
            Err(elapsed) => panic!("timed out waiting for {what}: {elapsed}"),
        }
    }
}

fn count(log: &Log, kind: &str, event: AnnounceEvent) -> usize {
    log.lock()
        .unwrap()
        .iter()
        .filter(|(k, e, _, _)| *k == kind && *e == event)
        .count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_engine_against_mock_trackers() {
    let log: Log = Arc::default();
    let http = http_tracker(Arc::clone(&log)).await;
    let ports: Ports = Arc::default();
    let udp = udp_tracker(Arc::clone(&log), Arc::clone(&ports)).await;

    let dir = tempfile::tempdir().unwrap();
    let data = DataDir::new(dir.path());
    data.ensure().unwrap();
    let mut config = Config::default_with_client("qbittorrent-5.0.0.client");
    config.simultaneous_seed = 3;
    config.min_upload_rate = 100;
    config.max_upload_rate = 100;
    data.save_config(&config).unwrap();
    let http_torrent = torrent(
        "over-http",
        1_000_000,
        &format!("http://127.0.0.1:{http}/announce"),
    );
    let udp_torrent = torrent(
        "over-udp",
        1_000_000,
        &format!("udp://127.0.0.1:{udp}/announce"),
    );
    let http_hash = Metainfo::from_bytes(&http_torrent).unwrap().info_hash();
    let udp_hash = Metainfo::from_bytes(&udp_torrent).unwrap().info_hash();
    std::fs::write(data.torrents_dir().join("over-http.torrent"), &http_torrent).unwrap();
    std::fs::write(data.torrents_dir().join("over-udp.torrent"), &udp_torrent).unwrap();

    let options = EngineOptions {
        header_environment: Some(HeaderEnvironment {
            java_version: "1.8.0_421".into(),
            os_name: "Linux".into(),
            locale: "en-US".into(),
        }),
        ip_discovery: false,
        // The default: a random port free for TCP and UDP, saved in state.json.
        listen_port: None,
        min_announce_interval: Duration::from_secs(1),
        stats_interval: Duration::from_millis(200),
        rescan_interval: Duration::from_secs(600),
        udp_timeout: Duration::from_millis(500),
        rng_seed: Some(1),
        ..EngineOptions::default()
    };
    let engine = EngineHandle::spawn(data.clone(), options).await.unwrap();
    let mut events = engine.subscribe();

    // Start: both torrents announce `started`, then share the global speed evenly.
    engine.start().await.unwrap();
    wait_for(&mut events, "seedingStarted", |e| {
        matches!(e, Event::SeedingStarted { .. })
    })
    .await;
    wait_for(&mut events, "even speed split", |e| match e {
        Event::Stats {
            global_speed,
            torrents,
            ..
        } => {
            global_speed.get() == 100_000
                && torrents.len() == 2
                && torrents.iter().all(|t| t.speed.get() == 50_000)
        }
        _ => false,
    })
    .await;
    assert_eq!(count(&log, "http", AnnounceEvent::Started), 1);
    assert_eq!(count(&log, "udp", AnnounceEvent::Started), 1);

    // Regular announces report a growing upload.
    wait_for(&mut events, "regular announces", |_| {
        count(&log, "http", AnnounceEvent::None) >= 1
            && count(&log, "udp", AnnounceEvent::None) >= 1
    })
    .await;
    let regular_upload = log
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, e, _, _)| *e == AnnounceEvent::None)
        .map(|(_, _, u, _)| *u)
        .max();
    assert!(regular_upload.unwrap() >= 40_000, "{regular_upload:?}");
    let snapshot = engine.snapshot().await.unwrap();
    let http_view = snapshot
        .torrents
        .iter()
        .find(|t| t.info_hash == http_hash)
        .unwrap();
    assert_eq!((http_view.seeders, http_view.leechers), (Some(4), Some(3)));
    assert_eq!(http_view.tracker.as_deref(), Some("127.0.0.1"));

    // Each torrent's announce log, newest first: what the tracker answered, as it counted.
    for (hash, origin) in [
        (http_hash, format!("http://127.0.0.1:{http}")),
        (udp_hash, format!("udp://127.0.0.1:{udp}")),
    ] {
        let records = engine.announce_log(hash).await.unwrap();
        assert_eq!(records.last().unwrap().event, AnnounceEvent::Started);
        assert!(records.windows(2).all(|w| w[0].at >= w[1].at));
        for record in &records {
            assert_eq!(record.tracker, origin);
            assert_eq!(
                record.outcome,
                AnnounceOutcome::Success {
                    interval: 1,
                    seeders: 5,
                    leechers: 3
                }
            );
            assert!(record.uploaded.is_multiple_of(16_384));
        }
    }

    // The watcher picks up a new file, which takes the free slot...
    let dropped = torrent(
        "dropped-in",
        5000,
        &format!("http://127.0.0.1:{http}/announce"),
    );
    let dropped_hash = Metainfo::from_bytes(&dropped).unwrap().info_hash();
    std::fs::write(data.torrents_dir().join("dropped-in.torrent"), &dropped).unwrap();
    wait_for(
        &mut events,
        "torrentAdded from watcher",
        |e| matches!(e, Event::TorrentAdded { torrent } if torrent.info_hash == dropped_hash),
    )
    .await;
    wait_for(&mut events, "dropped torrent started", |e| {
        matches!(e, Event::TorrentUpdated { torrent } if torrent.info_hash == dropped_hash && torrent.last_announce.as_ref().is_some_and(|a| a.ok))
    })
    .await;
    // ...and notices its deletion (a `stopped` is sent).
    std::fs::remove_file(data.torrents_dir().join("dropped-in.torrent")).unwrap();
    wait_for(&mut events, "torrentRemoved fileRemoved", |e| {
        matches!(e, Event::TorrentRemoved { info_hash, reason: RemovalReason::FileRemoved, .. } if *info_hash == dropped_hash)
    })
    .await;

    // Ratio target: applied live from the reported upload; files are archived after `stopped`.
    let mut config = engine.snapshot().await.unwrap().config;
    config.upload_ratio_target = 0.01;
    engine.update_config(config).await.unwrap();
    let mut reasons = Vec::new();
    while reasons.len() < 2 {
        if let Event::TorrentRemoved {
            info_hash, reason, ..
        } = wait_for(&mut events, "ratio removals", |e| {
            matches!(e, Event::TorrentRemoved { .. })
        })
        .await
        {
            reasons.push((info_hash, reason));
        }
    }
    reasons.sort_by_key(|(hash, _)| *hash);
    let mut expected = vec![
        (http_hash, RemovalReason::RatioReached),
        (udp_hash, RemovalReason::RatioReached),
    ];
    expected.sort_by_key(|(hash, _)| *hash);
    assert_eq!(reasons, expected);
    assert!(data.archive_dir().join("over-http.torrent").exists());
    assert!(data.archive_dir().join("over-udp.torrent").exists());

    // Bring one back and stop: `stopped` is sent before seedingStopped.
    let back = engine
        .add_torrent("back.torrent", http_torrent.clone())
        .await
        .unwrap();
    assert!(back.active);
    wait_for(&mut events, "re-added torrent started", |e| {
        matches!(e, Event::TorrentUpdated { torrent } if torrent.info_hash == http_hash && torrent.last_announce.as_ref().is_some_and(|a| a.ok && a.event == AnnounceEvent::Started))
    })
    .await;
    // Removals send their `stopped` in the background: one for `dropped-in`, one for the ratio.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while count(&log, "http", AnnounceEvent::Stopped) < 2 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "removal `stopped` announces missing"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    engine.stop().await.unwrap();
    // `stop` returns once its `stopped` announces are done.
    assert_eq!(count(&log, "http", AnnounceEvent::Stopped), 3);
    wait_for(&mut events, "seedingStopped", |e| {
        matches!(e, Event::SeedingStopped)
    })
    .await;
    assert_eq!(
        count(&log, "udp", AnnounceEvent::Stopped),
        1,
        "the UDP torrent sent `stopped` on removal"
    );

    engine.shutdown().await.unwrap();

    // Every announce, over HTTP and UDP and whatever its event, reported whole 16 KiB blocks.
    let reported: Vec<u64> = log.lock().unwrap().iter().map(|(_, _, u, _)| *u).collect();
    assert!(reported.iter().all(|u| u % 16_384 == 0), "{reported:?}");
    assert!(reported.iter().any(|u| *u > 0), "{reported:?}");

    // UDP announces left from the peer port they report, which was saved for the next runs.
    let state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(data.state_file()).unwrap()).unwrap();
    let saved = u16::try_from(state["peerPort"].as_u64().unwrap()).unwrap();
    let ports = ports.lock().unwrap();
    assert!(ports.len() >= 3, "{ports:?}");
    assert!(
        ports.iter().all(|&p| p == (saved, saved)),
        "{ports:?} vs {saved}"
    );
}

/// `config.json` written by another process (`roal config set` while the desktop app runs, a
/// manual edit) is applied live; an invalid one is reported and ignored.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn config_changed_on_disk_is_applied_live() {
    let dir = tempfile::tempdir().unwrap();
    let data = DataDir::new(dir.path());
    data.ensure().unwrap();
    let options = EngineOptions {
        ip_discovery: false,
        listen_port: Some(0),
        ..EngineOptions::default()
    };
    let engine = EngineHandle::spawn(data.clone(), options).await.unwrap();
    let mut events = engine.subscribe();
    let initial = engine.snapshot().await.unwrap().config;

    // Another writer changes the rates.
    let mut edited = initial.clone();
    edited.min_upload_rate = 77;
    edited.max_upload_rate = 99;
    edited.save(&data.config_file()).unwrap();
    wait_for(
        &mut events,
        "configChanged from disk",
        |e| matches!(e, Event::ConfigChanged { config, .. } if config.max_upload_rate == 99),
    )
    .await;
    assert_eq!(engine.snapshot().await.unwrap().config, edited);

    // An invalid file is reported, not applied, and not overwritten.
    std::fs::write(
        data.config_file(),
        r#"{"minUploadRate": 50, "maxUploadRate": 10}"#,
    )
    .unwrap();
    wait_for(
        &mut events,
        "notice about the invalid file",
        |e| matches!(e, Event::Notice { message, .. } if message.contains("config.json")),
    )
    .await;
    assert_eq!(engine.snapshot().await.unwrap().config, edited);

    // The engine's own saves read back unchanged: no spurious configChanged.
    let mut ours = edited.clone();
    ours.simultaneous_seed = 2;
    engine.update_config(ours.clone()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut changes = 0;
    while let Ok(event) = events.try_recv() {
        if matches!(event, Event::ConfigChanged { .. }) {
            changes += 1;
        }
    }
    assert_eq!(changes, 1, "only the update itself");
    assert_eq!(data.load_config().unwrap(), ours);
    engine.shutdown().await.unwrap();
}
