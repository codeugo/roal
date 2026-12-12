// TypeScript mirror of the public JSON model (`roal_core::model`, serde camelCase).
// Timestamps are RFC 3339 UTC strings, sizes/counters are bytes, speeds are bytes per second.

export interface Config {
  /** kB/s (1 kB = 1000 bytes, as JOAL interprets it). */
  minUploadRate: number;
  /** kB/s (1 kB = 1000 bytes, as JOAL interprets it). */
  maxUploadRate: number;
  simultaneousSeed: number;
  client: string;
  keepTorrentWithZeroLeechers: boolean;
  /** `-1` means unlimited. */
  uploadRatioTarget: number;
  /** `null` or an `http://`, `https://` or `socks5://` URL. */
  proxy: string | null;
}

export interface ClientInfo {
  file: string;
  userAgent: string;
}

export type AnnounceEvent = 'started' | 'none' | 'stopped' | 'completed';

export interface LastAnnounce {
  at: string;
  event: AnnounceEvent;
  ok: boolean;
  error: string | null;
}

export interface Torrent {
  infoHash: string;
  name: string;
  size: number;
  active: boolean;
  /** Paused by the user: never seeded until resumed. */
  paused: boolean;
  speed: number;
  uploaded: number;
  seeders: number | null;
  leechers: number | null;
  tracker: string | null;
  interval: number | null;
  lastAnnounce: LastAnnounce | null;
  nextAnnounceAt: string | null;
  consecutiveFailures: number;
}

/** What the tracker answered: its counts as sent (ROAL included), or the error. */
export type AnnounceOutcome =
  | { status: 'success'; interval: number; seeders: number; leechers: number }
  | { status: 'failure'; error: string };

/** One exchange with a tracker, from a torrent's announce log. */
export interface AnnounceRecord {
  /** When the announce was sent. */
  at: string;
  event: AnnounceEvent;
  /** Scheme, host and port only: never the path or query (private trackers put a passkey there). */
  tracker: string;
  /** The upload reported (bytes, whole 16 KiB blocks). */
  uploaded: number;
  durationMs: number;
  outcome: AnnounceOutcome;
}

export interface Snapshot {
  version: string;
  seeding: boolean;
  restartRequired: boolean;
  client: ClientInfo | null;
  config: Config;
  availableClients: string[];
  globalSpeed: number;
  totalUploaded: number;
  torrents: Torrent[];
}

export type RemovalReason = 'deleted' | 'ratioReached' | 'noLeechers' | 'tooManyFailures' | 'fileRemoved';

export type NoticeLevel = 'info' | 'warning' | 'error';

export interface TorrentStats {
  infoHash: string;
  speed: number;
  uploaded: number;
}

export type RoalEvent =
  | { type: 'seedingStarted'; client: ClientInfo }
  | { type: 'seedingStopped' }
  | { type: 'configChanged'; config: Config; restartRequired: boolean }
  | { type: 'clientsChanged'; availableClients: string[] }
  | { type: 'torrentAdded'; torrent: Torrent }
  | { type: 'torrentUpdated'; torrent: Torrent }
  | { type: 'torrentRemoved'; infoHash: string; name: string; reason: RemovalReason }
  | { type: 'stats'; globalSpeed: number; totalUploaded: number; torrents: TorrentStats[] }
  | { type: 'notice'; level: NoticeLevel; message: string };

/** Everything the event stream can deliver: engine events plus a full (re-)sync. */
export type StreamMessage = RoalEvent | { type: 'snapshot'; snapshot: Snapshot };

export type ErrorCode =
  | 'unauthorized'
  | 'invalid_config'
  | 'invalid_torrent'
  | 'not_found'
  | 'conflict'
  | 'payload_too_large'
  | 'too_many_requests'
  | 'internal'
  // Client-side only: the request never got a well-formed answer.
  | 'network';

/** Body of every HTTP error response: `{"error": {...}}`. */
export interface ApiErrorBody {
  code: ErrorCode | string;
  message: string;
}
