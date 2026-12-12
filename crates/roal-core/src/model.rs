//! The public JSON model shared by every front-end (HTTP API, WebSocket, CLI, desktop app).
//!
//! All types serialize to camelCase JSON. Timestamps are RFC 3339 UTC strings, sizes and counters
//! are bytes, speeds are bytes per second, info hashes are 40 lowercase hex characters.

use serde::{Deserialize, Serialize};

pub use crate::config::Config;
pub use crate::types::{BytesPerSecond, InfoHash, Timestamp};

/// Full engine state, as returned by `GET /state`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// `roal-core` crate version.
    pub version: String,
    /// Whether a seeding session is running.
    pub seeding: bool,
    /// The configured client or proxy differs from the running session's; restart to apply.
    pub restart_required: bool,
    /// The emulated client of the running session (`null` when not seeding).
    pub client: Option<ClientInfo>,
    /// The current configuration.
    pub config: Config,
    /// Sorted union of bundled and user profile file names.
    pub available_clients: Vec<String>,
    /// Current global upload budget (0 when not seeding).
    pub global_speed: BytesPerSecond,
    /// Bytes uploaded during the current seeding session, over all torrents (including torrents
    /// that were removed during the session). Monotonic within a session.
    pub total_uploaded: u64,
    /// Every torrent in `<data-dir>/torrents`, active or not, sorted by name.
    pub torrents: Vec<Torrent>,
}

/// The emulated client of a seeding session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    /// Profile file name.
    pub file: String,
    /// `User-Agent` sent to trackers.
    pub user_agent: String,
}

/// One torrent of the torrents directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Torrent {
    /// v1 info hash.
    pub info_hash: InfoHash,
    /// Display name.
    pub name: String,
    /// Total size in bytes.
    pub size: u64,
    /// Currently held by the session (announcing).
    pub active: bool,
    /// Paused by the user: never seeded until resumed (absent from older servers: `false`).
    #[serde(default)]
    pub paused: bool,
    /// Current upload speed (0 when inactive).
    pub speed: BytesPerSecond,
    /// Bytes uploaded in the current (or last) tracker session of this torrent. Announces report
    /// it in whole 16 KiB blocks (rounded down), like real clients.
    pub uploaded: u64,
    /// Seeders (excluding us) from the last successful announce; `null` before the first one.
    pub seeders: Option<u32>,
    /// Leechers from the last successful announce; `null` before the first one.
    pub leechers: Option<u32>,
    /// Host of the tracker in use (or of the first tracker), `null` if none is usable.
    pub tracker: Option<String>,
    /// Last announce interval given by the tracker, in seconds.
    pub interval: Option<u32>,
    /// Outcome of the last announce of the current seeding session.
    pub last_announce: Option<LastAnnounce>,
    /// When the next announce is scheduled (`null` when inactive or while announcing).
    pub next_announce_at: Option<Timestamp>,
    /// Failed announces in a row.
    pub consecutive_failures: u32,
}

/// Outcome of an announce.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastAnnounce {
    /// When the announce completed.
    pub at: Timestamp,
    /// The event that was sent.
    pub event: AnnounceEvent,
    /// Whether the tracker answered successfully.
    pub ok: bool,
    /// Error message when `ok` is false.
    pub error: Option<String>,
}

/// The `event` of an announce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnnounceEvent {
    /// First announce of a tracker session.
    Started,
    /// Regular announce (no `event` parameter on the wire).
    None,
    /// Last announce of a tracker session.
    Stopped,
    /// Download finished (never sent by ROAL, which always seeds).
    Completed,
}

impl AnnounceEvent {
    /// The value of the `event` query parameter (empty for regular announces).
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::None => "",
            Self::Stopped => "stopped",
            Self::Completed => "completed",
        }
    }

    /// The BEP 15 event code.
    pub(crate) const fn udp_code(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Completed => 1,
            Self::Started => 2,
            Self::Stopped => 3,
        }
    }
}

/// One announce of a torrent's announce log (`GET /torrents/{infoHash}/announces`): the engine
/// keeps the last [`ANNOUNCE_LOG_LEN`] of each torrent in memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnounceRecord {
    /// When the announce was sent.
    pub at: Timestamp,
    /// The event that was sent.
    pub event: AnnounceEvent,
    /// The tracker as `scheme://host[:port]`, never its path or query (private trackers put
    /// passkeys there).
    pub tracker: String,
    /// The `uploaded` value that was reported (whole 16 KiB blocks).
    pub uploaded: u64,
    /// Round trip, in milliseconds.
    pub duration_ms: u64,
    /// What the tracker answered.
    pub outcome: AnnounceOutcome,
}

/// Announces kept per torrent in its announce log.
pub const ANNOUNCE_LOG_LEN: usize = 50;

/// What a tracker answered to an announce.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum AnnounceOutcome {
    /// The tracker accepted the announce.
    Success {
        /// Seconds until the next regular announce.
        interval: u32,
        /// Seeders counted by the tracker (ROAL included once registered).
        seeders: u32,
        /// Leechers counted by the tracker.
        leechers: u32,
    },
    /// The announce failed.
    Failure {
        /// Why, as shown in the torrent list and the logs.
        error: String,
    },
}

/// Why a torrent left the torrent list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RemovalReason {
    /// Removed by the user (its file is deleted).
    Deleted,
    /// `uploadRatioTarget` was reached (moved to `archived/`).
    RatioReached,
    /// The swarm had no leecher or no other seeder and `keepTorrentWithZeroLeechers` is false
    /// (moved to `archived/`).
    NoLeechers,
    /// Too many announces failed in a row (moved to `archived/`).
    TooManyFailures,
    /// The file disappeared from the torrents directory (or became unreadable).
    FileRemoved,
}

/// Severity of a [`Event::Notice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeLevel {
    /// Informational.
    Info,
    /// Something was skipped or degraded.
    Warning,
    /// Something failed.
    Error,
}

/// Per-torrent figures carried by [`Event::Stats`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentStats {
    /// Torrent.
    pub info_hash: InfoHash,
    /// Current speed.
    pub speed: BytesPerSecond,
    /// See [`Torrent::uploaded`].
    pub uploaded: u64,
}

/// Engine events, broadcast to subscribers. Internally tagged with `"type"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    /// A seeding session started.
    SeedingStarted {
        /// The emulated client.
        client: ClientInfo,
    },
    /// The seeding session stopped (after the `stopped` announces were sent or timed out).
    SeedingStopped,
    /// The configuration changed.
    ConfigChanged {
        /// The new configuration.
        config: Config,
        /// See [`Snapshot::restart_required`].
        restart_required: bool,
    },
    /// The list of available client profiles changed.
    ClientsChanged {
        /// The new sorted list.
        available_clients: Vec<String>,
    },
    /// A torrent appeared in the torrents directory.
    TorrentAdded {
        /// The torrent.
        torrent: Torrent,
    },
    /// Any per-torrent change except pure speed/upload ticks.
    TorrentUpdated {
        /// The torrent.
        torrent: Torrent,
    },
    /// A torrent left the list.
    TorrentRemoved {
        /// Its info hash.
        info_hash: InfoHash,
        /// Its name.
        name: String,
        /// Why.
        reason: RemovalReason,
    },
    /// Speeds were recomputed, or the periodic statistics tick fired.
    Stats {
        /// Current global budget.
        global_speed: BytesPerSecond,
        /// See [`Snapshot::total_uploaded`].
        total_uploaded: u64,
        /// Active torrents.
        torrents: Vec<TorrentStats>,
    },
    /// A user-facing, non-fatal message.
    Notice {
        /// Severity.
        level: NoticeLevel,
        /// Message.
        message: String,
    },
}

impl Torrent {
    /// An inactive torrent built from parsed metainfo (for offline listings).
    pub fn from_metainfo(meta: &crate::metainfo::Metainfo) -> Self {
        Self {
            info_hash: meta.info_hash(),
            name: meta.name().to_owned(),
            size: meta.size(),
            active: false,
            paused: false,
            speed: BytesPerSecond::ZERO,
            uploaded: 0,
            seeders: None,
            leechers: None,
            tracker: meta
                .tracker_urls()
                .find_map(|url| crate::url::TrackerUrl::parse(url).ok())
                .map(|url| url.host().to_connect_string()),
            interval: None,
            last_announce: None,
            next_announce_at: None,
            consecutive_failures: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hash() -> InfoHash {
        "c12fe1c06bba254a9dc9f519b335aa7c1367a88a".parse().unwrap()
    }

    fn at() -> Timestamp {
        Timestamp::parse_rfc3339("2026-12-09T10:00:00Z").unwrap()
    }

    fn config() -> Config {
        Config::default_with_client("qbittorrent-5.0.0.client")
    }

    fn client() -> ClientInfo {
        ClientInfo {
            file: "qbittorrent-5.0.0.client".into(),
            user_agent: "qBittorrent/5.0.0".into(),
        }
    }

    fn torrent() -> Torrent {
        Torrent {
            info_hash: hash(),
            name: "ubuntu-24.04.iso".into(),
            size: 6_114_656_256,
            active: true,
            paused: false,
            speed: BytesPerSecond(51_200),
            uploaded: 1_048_576,
            seeders: Some(120),
            leechers: Some(14),
            tracker: Some("tracker.example.org".into()),
            interval: Some(1800),
            last_announce: Some(LastAnnounce {
                at: at(),
                event: AnnounceEvent::Started,
                ok: true,
                error: None,
            }),
            next_announce_at: Some(Timestamp::parse_rfc3339("2026-12-09T10:30:00Z").unwrap()),
            consecutive_failures: 0,
        }
    }

    fn torrent_json() -> serde_json::Value {
        json!({
            "infoHash": "c12fe1c06bba254a9dc9f519b335aa7c1367a88a",
            "name": "ubuntu-24.04.iso",
            "size": 6_114_656_256_u64,
            "active": true,
            "paused": false,
            "speed": 51200,
            "uploaded": 1_048_576,
            "seeders": 120,
            "leechers": 14,
            "tracker": "tracker.example.org",
            "interval": 1800,
            "lastAnnounce": { "at": "2026-12-09T10:00:00Z", "event": "started", "ok": true, "error": null },
            "nextAnnounceAt": "2026-12-09T10:30:00Z",
            "consecutiveFailures": 0
        })
    }

    fn config_json() -> serde_json::Value {
        json!({
            "minUploadRate": 30, "maxUploadRate": 160, "simultaneousSeed": 5,
            "client": "qbittorrent-5.0.0.client", "keepTorrentWithZeroLeechers": true,
            "uploadRatioTarget": -1.0, "proxy": null
        })
    }

    fn assert_json<T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
        value: &T,
        expected: serde_json::Value,
    ) {
        assert_eq!(serde_json::to_value(value).unwrap(), expected);
        assert_eq!(&serde_json::from_value::<T>(expected).unwrap(), value);
    }

    #[test]
    fn torrent_snapshot() {
        assert_json(&torrent(), torrent_json());
    }

    #[test]
    fn inactive_torrent_snapshot() {
        let t = Torrent {
            active: false,
            paused: true,
            speed: BytesPerSecond::ZERO,
            uploaded: 0,
            seeders: None,
            leechers: None,
            tracker: None,
            interval: None,
            last_announce: Some(LastAnnounce {
                at: at(),
                event: AnnounceEvent::None,
                ok: false,
                error: Some("boom".into()),
            }),
            next_announce_at: None,
            consecutive_failures: 3,
            ..torrent()
        };
        assert_json(
            &t,
            json!({
                "infoHash": "c12fe1c06bba254a9dc9f519b335aa7c1367a88a", "name": "ubuntu-24.04.iso",
                "size": 6_114_656_256_u64, "active": false, "paused": true, "speed": 0, "uploaded": 0, "seeders": null,
                "leechers": null, "tracker": null, "interval": null,
                "lastAnnounce": { "at": "2026-12-09T10:00:00Z", "event": "none", "ok": false, "error": "boom" },
                "nextAnnounceAt": null, "consecutiveFailures": 3
            }),
        );
    }

    #[test]
    fn snapshot_snapshot() {
        let snapshot = Snapshot {
            version: "0.1.0".into(),
            seeding: true,
            restart_required: false,
            client: Some(client()),
            config: config(),
            available_clients: vec!["bittorrent-7.10.1_43917.client".into()],
            global_speed: BytesPerSecond(153_600),
            total_uploaded: 0,
            torrents: vec![torrent()],
        };
        assert_json(
            &snapshot,
            json!({
                "version": "0.1.0",
                "seeding": true,
                "restartRequired": false,
                "client": { "file": "qbittorrent-5.0.0.client", "userAgent": "qBittorrent/5.0.0" },
                "config": config_json(),
                "availableClients": ["bittorrent-7.10.1_43917.client"],
                "globalSpeed": 153_600,
                "totalUploaded": 0,
                "torrents": [torrent_json()]
            }),
        );
        let stopped = Snapshot {
            seeding: false,
            client: None,
            ..snapshot
        };
        assert_eq!(
            serde_json::to_value(&stopped).unwrap()["client"],
            serde_json::Value::Null
        );
    }

    #[test]
    fn event_snapshots() {
        assert_json(
            &Event::SeedingStarted { client: client() },
            json!({ "type": "seedingStarted", "client": { "file": "qbittorrent-5.0.0.client", "userAgent": "qBittorrent/5.0.0" } }),
        );
        assert_json(&Event::SeedingStopped, json!({ "type": "seedingStopped" }));
        assert_json(
            &Event::ConfigChanged {
                config: config(),
                restart_required: true,
            },
            json!({ "type": "configChanged", "config": config_json(), "restartRequired": true }),
        );
        assert_json(
            &Event::ClientsChanged {
                available_clients: vec!["a.client".into()],
            },
            json!({ "type": "clientsChanged", "availableClients": ["a.client"] }),
        );
        assert_json(
            &Event::TorrentAdded { torrent: torrent() },
            json!({ "type": "torrentAdded", "torrent": torrent_json() }),
        );
        assert_json(
            &Event::TorrentUpdated { torrent: torrent() },
            json!({ "type": "torrentUpdated", "torrent": torrent_json() }),
        );
        for (reason, text) in [
            (RemovalReason::Deleted, "deleted"),
            (RemovalReason::RatioReached, "ratioReached"),
            (RemovalReason::NoLeechers, "noLeechers"),
            (RemovalReason::TooManyFailures, "tooManyFailures"),
            (RemovalReason::FileRemoved, "fileRemoved"),
        ] {
            assert_json(
                &Event::TorrentRemoved {
                    info_hash: hash(),
                    name: "n".into(),
                    reason,
                },
                json!({ "type": "torrentRemoved", "infoHash": "c12fe1c06bba254a9dc9f519b335aa7c1367a88a", "name": "n", "reason": text }),
            );
        }
        assert_json(
            &Event::Stats {
                global_speed: BytesPerSecond(153_600),
                total_uploaded: 123,
                torrents: vec![TorrentStats {
                    info_hash: hash(),
                    speed: BytesPerSecond(51_200),
                    uploaded: 1_048_576,
                }],
            },
            json!({ "type": "stats", "globalSpeed": 153_600, "totalUploaded": 123,
                    "torrents": [{ "infoHash": "c12fe1c06bba254a9dc9f519b335aa7c1367a88a", "speed": 51_200, "uploaded": 1_048_576 }] }),
        );
        for (level, text) in [
            (NoticeLevel::Info, "info"),
            (NoticeLevel::Warning, "warning"),
            (NoticeLevel::Error, "error"),
        ] {
            assert_json(
                &Event::Notice {
                    level,
                    message: "m".into(),
                },
                json!({ "type": "notice", "level": text, "message": "m" }),
            );
        }
    }

    #[test]
    fn announce_record_snapshots() {
        let record = AnnounceRecord {
            at: at(),
            event: AnnounceEvent::Started,
            tracker: "https://tracker.example.org:8443".into(),
            uploaded: 32_768,
            duration_ms: 84,
            outcome: AnnounceOutcome::Success {
                interval: 1800,
                seeders: 121,
                leechers: 14,
            },
        };
        assert_json(
            &record,
            json!({
                "at": "2026-12-09T10:00:00Z", "event": "started",
                "tracker": "https://tracker.example.org:8443", "uploaded": 32_768, "durationMs": 84,
                "outcome": { "status": "success", "interval": 1800, "seeders": 121, "leechers": 14 }
            }),
        );
        assert_json(
            &AnnounceOutcome::Failure {
                error: "tracker answered HTTP 502".into(),
            },
            json!({ "status": "failure", "error": "tracker answered HTTP 502" }),
        );
    }

    #[test]
    fn announce_event_names() {
        for (event, json_name, wire) in [
            (AnnounceEvent::Started, "started", "started"),
            (AnnounceEvent::None, "none", ""),
            (AnnounceEvent::Stopped, "stopped", "stopped"),
            (AnnounceEvent::Completed, "completed", "completed"),
        ] {
            assert_eq!(serde_json::to_value(event).unwrap(), json_name);
            assert_eq!(event.wire_name(), wire);
        }
    }
}
