// Pure reduction of the event stream (`snapshot` + `Event`s) into UI state.
// Everything here is deterministic given (state, message, now) so it can be unit-tested.

import type {
  AnnounceEvent,
  ClientInfo,
  Config,
  NoticeLevel,
  RemovalReason,
  StreamMessage,
  Torrent,
  TorrentStats,
} from '../api/types';

export interface TorrentEntry extends Torrent {
  /** Epoch ms at which `uploaded` / `speed` were last set from the server. */
  sampledAt: number;
  /** Display floor that keeps the interpolated `uploaded` counter from ticking backwards. */
  floor: number;
}

export type ActivityKind =
  | 'notice'
  | 'seedingStarted'
  | 'seedingStopped'
  | 'configChanged'
  | 'torrentAdded'
  | 'torrentRemoved'
  | 'announceStarted'
  | 'announceFailed'
  | 'announceRecovered';

export type ActivityLevel = 'info' | 'success' | 'warning' | 'error';

export interface ActivityEntry {
  id: number;
  at: number;
  kind: ActivityKind;
  level: ActivityLevel;
  /** Torrent name, client user agent, or notice text depending on `kind`. */
  subject?: string;
  /** Error message, removal reason, announce event… */
  detail?: string;
  reason?: RemovalReason;
  event?: AnnounceEvent;
}

export interface SpeedSample {
  t: number;
  v: number;
}

export interface UiState {
  /** True once a snapshot has been received. */
  synced: boolean;
  version: string;
  seeding: boolean;
  restartRequired: boolean;
  client: ClientInfo | null;
  config: Config | null;
  availableClients: string[];
  globalSpeed: number;
  totalUploaded: number;
  totalSampledAt: number;
  totalFloor: number;
  torrents: TorrentEntry[];
  activity: ActivityEntry[];
  nextActivityId: number;
  speedHistory: SpeedSample[];
}

export const ACTIVITY_LIMIT = 200;
export const SPEED_WINDOW_MS = 5 * 60_000;
/** Interpolation never extrapolates more than this past the last server sample. */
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
    globalSpeed: 0,
    totalUploaded: 0,
    totalSampledAt: 0,
    totalFloor: 0,
    torrents: [],
    activity: [],
    nextActivityId: 1,
    speedHistory: [],
  };
}

/**
 * Smooth counter: `base` advanced by `speed` since `sampledAt` (capped by the horizon so a
 * silent stream does not run away), never below `floor`.
 */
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

/**
 * New display floor when a fresh authoritative value arrives. If the server value moved forward
 * but is behind what we extrapolated (normal jitter), we hold the shown value until the real
 * one catches up instead of ticking backwards. A value below the previous authoritative one
 * means the counter was reset (new session) and is taken as is.
 */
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

function sumSpeeds(torrents: readonly Torrent[]): number {
  let total = 0;
  for (const t of torrents) if (t.active) total += t.speed;
  return total;
}

/**
 * What is actually being uploaded: the sum of the torrents' speeds. The engine's `globalSpeed` is
 * the budget drawn in [minUploadRate, maxUploadRate] and split across torrents by swarm weight; it
 * is not used up when no torrent has any weight (e.g. no leechers anywhere).
 */
export function uploadSpeed(s: Pick<UiState, 'seeding' | 'torrents'>): number {
  return s.seeding ? sumSpeeds(s.torrents) : 0;
}

export function totalUploadedAt(s: UiState, now: number): number {
  return interpolate(s.totalUploaded, uploadSpeed(s), s.totalSampledAt, s.totalFloor, now);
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

function pushActivity(s: UiState, now: number, entries: Omit<ActivityEntry, 'id' | 'at'>[]): UiState {
  if (entries.length === 0) return s;
  let id = s.nextActivityId;
  const created = entries.map((e) => ({ ...e, id: id++, at: now }));
  // Newest first, bounded.
  const activity = [...created.reverse(), ...s.activity].slice(0, ACTIVITY_LIMIT);
  return { ...s, activity, nextActivityId: id };
}

function pushSpeed(history: SpeedSample[], now: number, v: number): SpeedSample[] {
  const last = history[history.length - 1];
  const next =
    last && last.t === now ? [...history.slice(0, -1), { t: now, v }] : [...history, { t: now, v }];
  // Keep one sample older than the window so the line starts at the left edge.
  const cutoff = now - SPEED_WINDOW_MS;
  let start = 0;
  while (start < next.length - 1 && next[start + 1]!.t <= cutoff) start++;
  return start > 0 ? next.slice(start) : next;
}

const REMOVAL_LEVEL: Record<RemovalReason, ActivityLevel> = {
  deleted: 'info',
  ratioReached: 'success',
  noLeechers: 'info',
  tooManyFailures: 'error',
  fileRemoved: 'info',
};

const NOTICE_LEVEL: Record<NoticeLevel, ActivityLevel> = { info: 'info', warning: 'warning', error: 'error' };

export function isFailing(t: Torrent): boolean {
  return t.consecutiveFailures > 0 || t.lastAnnounce?.ok === false;
}

/** Activity worth logging when a torrent changes: failed / recovered / first announces. */
function announceActivity(prev: Torrent | undefined, next: Torrent): Omit<ActivityEntry, 'id' | 'at'>[] {
  const ann = next.lastAnnounce;
  if (!ann) return [];
  if (prev?.lastAnnounce && prev.lastAnnounce.at === ann.at && prev.lastAnnounce.ok === ann.ok) return [];
  if (!ann.ok) {
    return [
      {
        kind: 'announceFailed',
        level: 'error',
        subject: next.name,
        detail: ann.error ?? undefined,
        event: ann.event,
      },
    ];
  }
  if (prev && isFailing(prev)) {
    return [{ kind: 'announceRecovered', level: 'success', subject: next.name, event: ann.event }];
  }
  if (ann.event === 'started') {
    return [{ kind: 'announceStarted', level: 'info', subject: next.name, event: ann.event }];
  }
  return [];
}

function applyStats(
  s: UiState,
  globalSpeed: number,
  totalUploaded: number,
  stats: TorrentStats[],
  now: number,
): UiState {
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
    {
      base: s.totalUploaded,
      speed: uploadSpeed(s),
      sampledAt: s.totalSampledAt,
      floor: s.totalFloor,
    },
    totalUploaded,
    now,
  );
  return {
    ...s,
    globalSpeed,
    totalUploaded,
    totalSampledAt: now,
    totalFloor,
    torrents,
    speedHistory: pushSpeed(s.speedHistory, now, uploadSpeed({ seeding: s.seeding, torrents })),
  };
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
        globalSpeed: snap.globalSpeed,
        totalUploaded: snap.totalUploaded,
        totalSampledAt: now,
        totalFloor: snap.totalUploaded,
        torrents: snap.torrents.map((t) => fresh(t, now)),
        speedHistory: pushSpeed(s.speedHistory, now, snap.seeding ? sumSpeeds(snap.torrents) : 0),
      };
    }

    case 'seedingStarted':
      return pushActivity(
        // Starting a session applies pending client / proxy changes.
        { ...s, seeding: true, client: msg.client, restartRequired: false },
        now,
        [{ kind: 'seedingStarted', level: 'success', subject: msg.client.userAgent }],
      );

    case 'seedingStopped': {
      const torrents = s.torrents.map((t) => ({
        ...t,
        active: false,
        speed: 0,
        nextAnnounceAt: null,
        floor: torrentUploadedAt(t, now),
        sampledAt: now,
      }));
      return pushActivity(
        {
          ...s,
          seeding: false,
          client: null,
          globalSpeed: 0,
          totalFloor: totalUploadedAt(s, now),
          totalSampledAt: now,
          torrents,
          speedHistory: pushSpeed(s.speedHistory, now, 0),
        },
        now,
        [{ kind: 'seedingStopped', level: 'info' }],
      );
    }

    case 'configChanged':
      return pushActivity({ ...s, config: msg.config, restartRequired: msg.restartRequired }, now, [
        { kind: 'configChanged', level: 'info' },
      ]);

    case 'clientsChanged':
      return { ...s, availableClients: msg.availableClients };

    case 'torrentAdded':
    case 'torrentUpdated': {
      const idx = s.torrents.findIndex((t) => t.infoHash === msg.torrent.infoHash);
      if (idx < 0) {
        const entries: Omit<ActivityEntry, 'id' | 'at'>[] = [
          { kind: 'torrentAdded', level: 'info', subject: msg.torrent.name },
        ];
        return pushActivity({ ...s, torrents: [...s.torrents, fresh(msg.torrent, now)] }, now, entries);
      }
      const prev = s.torrents[idx]!;
      const torrents = s.torrents.slice();
      torrents[idx] = rebased(prev, msg.torrent, now);
      return pushActivity({ ...s, torrents }, now, announceActivity(prev, msg.torrent));
    }

    case 'torrentRemoved': {
      const idx = s.torrents.findIndex((t) => t.infoHash === msg.infoHash);
      if (idx < 0) return s;
      const torrents = s.torrents.slice();
      torrents.splice(idx, 1);
      return pushActivity({ ...s, torrents }, now, [
        {
          kind: 'torrentRemoved',
          level: REMOVAL_LEVEL[msg.reason] ?? 'info',
          subject: msg.name,
          reason: msg.reason,
        },
      ]);
    }

    case 'stats':
      return applyStats(s, msg.globalSpeed, msg.totalUploaded, msg.torrents, now);

    case 'notice':
      return pushActivity(s, now, [
        { kind: 'notice', level: NOTICE_LEVEL[msg.level] ?? 'info', subject: msg.message },
      ]);

    default:
      // Unknown (newer) event types are ignored so an older UI keeps working.
      return s;
  }
}
