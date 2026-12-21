// Mirror of `roal_core::model`: RFC 3339 UTC timestamps, sizes in bytes, speeds in bytes/s.

export interface Config {
  /** kB/s, 1 kB = 1000 bytes (as JOAL). */
  minUploadRate: number;
  /** kB/s, 1 kB = 1000 bytes (as JOAL). */
  maxUploadRate: number;
  simultaneousSeed: number;
  client: string;
  keepTorrentWithZeroLeechers: boolean;
  /** `-1` means unlimited. */
  uploadRatioTarget: number;
  proxy: string | null;
}

export interface ClientInfo {
  file: string;
  userAgent: string;
}

export type AnnounceEvent = 'started' | 'none' | 'stopped';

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

/** Counts as the tracker sent them, ROAL included; `null` when it does not say. */
export type AnnounceOutcome =
  | { status: 'success'; interval: number; seeders: number | null; leechers: number | null }
  | { status: 'failure'; error: string };

export interface AnnounceRecord {
  at: string;
  event: AnnounceEvent;
  /** Scheme, host and port only: the path may hold a passkey. */
  tracker: string;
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

export type StreamMessage = RoalEvent | { type: 'snapshot'; snapshot: Snapshot };

export type ErrorCode =
  | 'bad_request'
  | 'unauthorized'
  | 'forbidden'
  | 'invalid_config'
  | 'invalid_torrent'
  | 'not_found'
  | 'conflict'
  | 'payload_too_large'
  | 'too_many_requests'
  | 'internal'
  // Client-side only.
  | 'network';

/** Inside `{"error": {...}}`. */
export interface ApiErrorBody {
  code: ErrorCode;
  message: string;
}
