import type { ClientInfo, Config, StreamMessage, Torrent, TorrentStats } from '../api/types';

export interface TorrentEntry extends Torrent {
  /** Epoch ms of the last server sample. */
  sampledAt: number;
  /** Keeps the interpolated `uploaded` from ticking backwards. */
  floor: number;
}

export interface UiState {
  synced: boolean;
  version: string;
  seeding: boolean;
  restartRequired: boolean;
  client: ClientInfo | null;
  config: Config | null;
  availableClients: string[];
  totalUploaded: number;
  totalSampledAt: number;
  totalFloor: number;
  torrents: TorrentEntry[];
}

export const INTERPOLATION_HORIZON_MS = 15_000;

export function initialState(): UiState {
  return {
    synced: false,
    version: '',
    seeding: false,
    restartRequired: false,
    client: null,
    config: null,
    availableClients: [],
    totalUploaded: 0,
    totalSampledAt: 0,
    totalFloor: 0,
    torrents: [],
  };
}

/** Capped by the horizon so a silent stream does not run away. */
export function interpolate(
  base: number,
  speed: number,
  sampledAt: number,
  floor: number,
  now: number,
  horizon = INTERPOLATION_HORIZON_MS,
): number {
  const dt = Math.min(Math.max(0, now - sampledAt), horizon);
  return Math.max(floor, base + (speed * dt) / 1000);
}

/** Holds the shown value until the server catches up; a lower server value is a reset. */
export function nextFloor(
  prev: { base: number; speed: number; sampledAt: number; floor: number },
  nextBase: number,
  now: number,
): number {
  if (nextBase < prev.base) return nextBase;
  const shown = interpolate(prev.base, prev.speed, prev.sampledAt, prev.floor, now);
  return Math.max(shown, nextBase);
}

export function torrentUploadedAt(t: TorrentEntry, now: number): number {
  return interpolate(t.uploaded, t.speed, t.sampledAt, t.floor, now);
}

/** Not `globalSpeed`: that budget goes unused when no torrent has leechers. */
export function uploadSpeed(s: Pick<UiState, 'seeding' | 'torrents'>): number {
  if (!s.seeding) return 0;
  let total = 0;
  for (const t of s.torrents) if (t.active) total += t.speed;
  return total;
}

export function totalUploadedAt(s: UiState, now: number): number {
  return interpolate(s.totalUploaded, uploadSpeed(s), s.totalSampledAt, s.totalFloor, now);
}

export function isFailing(t: Torrent): boolean {
  return t.consecutiveFailures > 0 || t.lastAnnounce?.ok === false;
}

function fresh(t: Torrent, now: number): TorrentEntry {
  return { ...t, sampledAt: now, floor: t.uploaded };
}

function rebased(prev: TorrentEntry, next: Torrent, now: number): TorrentEntry {
  const floor = nextFloor(
    { base: prev.uploaded, speed: prev.speed, sampledAt: prev.sampledAt, floor: prev.floor },
    next.uploaded,
    now,
  );
  return { ...next, sampledAt: now, floor };
}

function applyStats(s: UiState, totalUploaded: number, stats: TorrentStats[], now: number): UiState {
  const byHash = new Map(stats.map((st) => [st.infoHash, st]));
  const torrents =
    byHash.size === 0
      ? s.torrents
      : s.torrents.map((t) => {
          const st = byHash.get(t.infoHash);
          if (!st) return t;
          const floor = nextFloor(
            { base: t.uploaded, speed: t.speed, sampledAt: t.sampledAt, floor: t.floor },
            st.uploaded,
            now,
          );
          return { ...t, speed: st.speed, uploaded: st.uploaded, sampledAt: now, floor };
        });
  const totalFloor = nextFloor(
    { base: s.totalUploaded, speed: uploadSpeed(s), sampledAt: s.totalSampledAt, floor: s.totalFloor },
    totalUploaded,
    now,
  );
  return { ...s, totalUploaded, totalSampledAt: now, totalFloor, torrents };
}

export function reduce(s: UiState, msg: StreamMessage, now: number): UiState {
  switch (msg.type) {
    case 'snapshot': {
      const snap = msg.snapshot;
      return {
        ...s,
        synced: true,
        version: snap.version,
        seeding: snap.seeding,
        restartRequired: snap.restartRequired,
        client: snap.client,
        config: snap.config,
        availableClients: snap.availableClients,
        totalUploaded: snap.totalUploaded,
        totalSampledAt: now,
        totalFloor: snap.totalUploaded,
        torrents: snap.torrents.map((t) => fresh(t, now)),
      };
    }

    case 'seedingStarted':
      // A new session applies pending client / proxy changes.
      return { ...s, seeding: true, client: msg.client, restartRequired: false };

    case 'seedingStopped': {
      const torrents = s.torrents.map((t) => ({
        ...t,
        active: false,
        speed: 0,
        nextAnnounceAt: null,
        floor: torrentUploadedAt(t, now),
        sampledAt: now,
      }));
      return {
        ...s,
        seeding: false,
        client: null,
        restartRequired: false,
        totalFloor: totalUploadedAt(s, now),
        totalSampledAt: now,
        torrents,
      };
    }

    case 'configChanged':
      return { ...s, config: msg.config, restartRequired: msg.restartRequired };

    case 'clientsChanged':
      return { ...s, availableClients: msg.availableClients };

    case 'torrentAdded':
    case 'torrentUpdated': {
      const idx = s.torrents.findIndex((t) => t.infoHash === msg.torrent.infoHash);
      if (idx < 0) return { ...s, torrents: [...s.torrents, fresh(msg.torrent, now)] };
      const torrents = s.torrents.slice();
      torrents[idx] = rebased(s.torrents[idx]!, msg.torrent, now);
      return { ...s, torrents };
    }

    case 'torrentRemoved': {
      const idx = s.torrents.findIndex((t) => t.infoHash === msg.infoHash);
      if (idx < 0) return s;
      const torrents = s.torrents.slice();
      torrents.splice(idx, 1);
      return { ...s, torrents };
    }

    case 'stats':
      return applyStats(s, msg.totalUploaded, msg.torrents, now);

    default:
      // Unknown (newer) events are ignored so an older UI keeps working.
      return s;
  }
}
