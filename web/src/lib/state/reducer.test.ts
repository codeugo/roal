import { describe, expect, it } from 'vitest';
import type { Snapshot, Torrent } from '../api/types';
import {
  ACTIVITY_LIMIT,
  INTERPOLATION_HORIZON_MS,
  SPEED_WINDOW_MS,
  initialState,
  interpolate,
  nextFloor,
  reduce,
  torrentUploadedAt,
  totalUploadedAt,
  uploadSpeed,
  type UiState,
} from './reducer';

const T0 = 1_000_000;

function torrent(overrides: Partial<Torrent> = {}): Torrent {
  return {
    infoHash: 'a'.repeat(40),
    name: 'ubuntu.iso',
    size: 1000,
    active: true,
    speed: 100,
    uploaded: 0,
    seeders: 10,
    leechers: 2,
    tracker: 'tracker.example.org',
    interval: 1800,
    lastAnnounce: { at: '2026-12-09T10:00:00Z', event: 'started', ok: true, error: null },
    nextAnnounceAt: '2026-12-09T10:30:00Z',
    consecutiveFailures: 0,
    ...overrides,
  };
}

function snapshot(overrides: Partial<Snapshot> = {}): Snapshot {
  return {
    version: '0.1.0',
    seeding: true,
    restartRequired: false,
    client: { file: 'qbittorrent-5.0.0.client', userAgent: 'qBittorrent/5.0.0' },
    config: {
      minUploadRate: 30,
      maxUploadRate: 160,
      simultaneousSeed: 5,
      client: 'qbittorrent-5.0.0.client',
      keepTorrentWithZeroLeechers: true,
      uploadRatioTarget: -1,
      proxy: null,
    },
    availableClients: ['qbittorrent-5.0.0.client'],
    globalSpeed: 100,
    totalUploaded: 0,
    torrents: [torrent()],
    ...overrides,
  };
}

function synced(snap: Snapshot = snapshot(), now = T0): UiState {
  return reduce(initialState(), { type: 'snapshot', snapshot: snap }, now);
}

describe('interpolate', () => {
  it('advances by speed and caps at the horizon', () => {
    expect(interpolate(1000, 100, T0, 0, T0)).toBe(1000);
    expect(interpolate(1000, 100, T0, 0, T0 + 2000)).toBe(1200);
    expect(interpolate(1000, 100, T0, 0, T0 + INTERPOLATION_HORIZON_MS * 10)).toBe(
      1000 + (100 * INTERPOLATION_HORIZON_MS) / 1000,
    );
  });

  it('never goes below the floor nor back in time', () => {
    expect(interpolate(1000, 100, T0, 1500, T0 + 1000)).toBe(1500);
    expect(interpolate(1000, 100, T0, 0, T0 - 5000)).toBe(1000);
  });
});

describe('nextFloor', () => {
  const prev = { base: 1000, speed: 100, sampledAt: T0, floor: 1000 };
  it('holds the shown value when the server is slightly behind', () => {
    // Shown at T0+3s: 1300; server says 1250 → keep 1300 so the counter does not tick back.
    expect(nextFloor(prev, 1250, T0 + 3000)).toBe(1300);
  });
  it('takes the server value when it is ahead', () => {
    expect(nextFloor(prev, 1400, T0 + 3000)).toBe(1400);
  });
  it('accepts a real reset', () => {
    expect(nextFloor(prev, 0, T0 + 3000)).toBe(0);
  });
});

describe('reduce', () => {
  it('applies a snapshot', () => {
    const s = synced();
    expect(s.synced).toBe(true);
    expect(s.seeding).toBe(true);
    expect(s.torrents).toHaveLength(1);
    expect(s.torrents[0]!.sampledAt).toBe(T0);
    expect(s.speedHistory).toEqual([{ t: T0, v: 100 }]);
  });

  it('keeps the activity log across re-sync snapshots', () => {
    let s = synced();
    s = reduce(s, { type: 'notice', level: 'info', message: 'hello' }, T0 + 1);
    s = reduce(s, { type: 'snapshot', snapshot: snapshot() }, T0 + 2);
    expect(s.activity).toHaveLength(1);
  });

  it('handles seeding start / stop', () => {
    let s = synced(snapshot({ seeding: false, client: null, restartRequired: true, globalSpeed: 0 }));
    s = reduce(s, { type: 'seedingStarted', client: { file: 'x.client', userAgent: 'X/1' } }, T0 + 1);
    expect(s.seeding).toBe(true);
    expect(s.client?.userAgent).toBe('X/1');
    expect(s.restartRequired).toBe(false);
    expect(s.activity[0]!.kind).toBe('seedingStarted');

    s = reduce(s, { type: 'seedingStopped' }, T0 + 2);
    expect(s.seeding).toBe(false);
    expect(s.client).toBeNull();
    expect(s.globalSpeed).toBe(0);
    expect(s.torrents.every((t) => !t.active && t.speed === 0 && t.nextAnnounceAt === null)).toBe(true);
    expect(s.speedHistory.at(-1)).toEqual({ t: T0 + 2, v: 0 });
  });

  it('applies config and client list changes', () => {
    let s = synced();
    const config = { ...s.config!, client: 'utorrent-3.5.0_43916.client' };
    s = reduce(s, { type: 'configChanged', config, restartRequired: true }, T0 + 1);
    expect(s.config?.client).toBe('utorrent-3.5.0_43916.client');
    expect(s.restartRequired).toBe(true);
    s = reduce(s, { type: 'clientsChanged', availableClients: ['a.client', 'b.client'] }, T0 + 2);
    expect(s.availableClients).toEqual(['a.client', 'b.client']);
  });

  it('upserts torrents idempotently', () => {
    let s = synced();
    const other = torrent({ infoHash: 'b'.repeat(40), name: 'debian.iso' });
    s = reduce(s, { type: 'torrentAdded', torrent: other }, T0 + 1);
    expect(s.torrents).toHaveLength(2);
    expect(s.activity[0]).toMatchObject({ kind: 'torrentAdded', subject: 'debian.iso' });
    // Replayed / duplicated add is treated as an update: no duplicate row, no duplicate log.
    s = reduce(s, { type: 'torrentAdded', torrent: other }, T0 + 2);
    expect(s.torrents).toHaveLength(2);
    expect(s.activity).toHaveLength(1);
  });

  it('logs failed and recovered announces', () => {
    let s = synced();
    const failed = torrent({
      lastAnnounce: { at: '2026-12-09T10:30:00Z', event: 'none', ok: false, error: 'timeout' },
      consecutiveFailures: 1,
    });
    s = reduce(s, { type: 'torrentUpdated', torrent: failed }, T0 + 1);
    expect(s.activity[0]).toMatchObject({ kind: 'announceFailed', level: 'error', detail: 'timeout' });

    // Same announce re-sent: nothing new.
    s = reduce(s, { type: 'torrentUpdated', torrent: failed }, T0 + 2);
    expect(s.activity).toHaveLength(1);

    const ok = torrent({
      lastAnnounce: { at: '2026-12-09T10:31:00Z', event: 'none', ok: true, error: null },
    });
    s = reduce(s, { type: 'torrentUpdated', torrent: ok }, T0 + 3);
    expect(s.activity[0]).toMatchObject({ kind: 'announceRecovered', level: 'success' });

    // Routine successful announce: not logged.
    const routine = torrent({
      lastAnnounce: { at: '2026-12-09T11:01:00Z', event: 'none', ok: true, error: null },
    });
    s = reduce(s, { type: 'torrentUpdated', torrent: routine }, T0 + 4);
    expect(s.activity).toHaveLength(2);
  });

  it('removes torrents and ignores unknown removals', () => {
    let s = synced();
    s = reduce(s, { type: 'torrentRemoved', infoHash: 'f'.repeat(40), name: 'x', reason: 'deleted' }, T0 + 1);
    expect(s.torrents).toHaveLength(1);
    expect(s.activity).toHaveLength(0);
    s = reduce(
      s,
      { type: 'torrentRemoved', infoHash: 'a'.repeat(40), name: 'ubuntu.iso', reason: 'ratioReached' },
      T0 + 2,
    );
    expect(s.torrents).toHaveLength(0);
    expect(s.activity[0]).toMatchObject({ kind: 'torrentRemoved', level: 'success', reason: 'ratioReached' });
  });

  it('applies stats and interpolates between them', () => {
    let s = synced();
    s = reduce(
      s,
      {
        type: 'stats',
        globalSpeed: 200,
        totalUploaded: 500,
        torrents: [{ infoHash: 'a'.repeat(40), speed: 200, uploaded: 500 }],
      },
      T0 + 1000,
    );
    const t = s.torrents[0]!;
    expect(t.speed).toBe(200);
    expect(t.uploaded).toBe(500);
    expect(torrentUploadedAt(t, T0 + 1000)).toBe(500);
    expect(torrentUploadedAt(t, T0 + 3000)).toBe(900);
    expect(totalUploadedAt(s, T0 + 2000)).toBe(700);
    expect(s.speedHistory.at(-1)).toEqual({ t: T0 + 1000, v: 200 });
  });

  it('shows what the torrents upload, not the unused part of the global budget', () => {
    // A budget of 100 B/s but no torrent with a weight (e.g. no leechers): nothing is uploaded.
    let s = synced(snapshot({ globalSpeed: 100, torrents: [torrent({ speed: 0, leechers: 0 })] }));
    expect(uploadSpeed(s)).toBe(0);
    expect(s.speedHistory.at(-1)).toEqual({ t: T0, v: 0 });
    expect(totalUploadedAt(s, T0 + 5000)).toBe(0);

    // Two torrents share the budget: the total is their sum; inactive torrents do not count.
    s = synced(
      snapshot({
        globalSpeed: 100,
        torrents: [
          torrent({ speed: 60 }),
          torrent({ infoHash: 'b'.repeat(40), speed: 39 }),
          torrent({ infoHash: 'c'.repeat(40), active: false, speed: 0 }),
        ],
      }),
    );
    expect(uploadSpeed(s)).toBe(99);
    s = reduce(s, { type: 'stats', globalSpeed: 100, totalUploaded: 0, torrents: [] }, T0 + 1000);
    expect(s.speedHistory.at(-1)).toEqual({ t: T0 + 1000, v: 99 });
    s = reduce(s, { type: 'seedingStopped' }, T0 + 2000);
    expect(uploadSpeed(s)).toBe(0);
  });

  it('keeps the displayed counter monotonic across slightly late stats', () => {
    let s = synced(snapshot({ torrents: [torrent({ speed: 100, uploaded: 1000 })] }));
    const shownBefore = torrentUploadedAt(s.torrents[0]!, T0 + 4000); // 1400
    s = reduce(
      s,
      {
        type: 'stats',
        globalSpeed: 100,
        totalUploaded: 1350,
        torrents: [{ infoHash: 'a'.repeat(40), speed: 100, uploaded: 1350 }],
      },
      T0 + 4000,
    );
    expect(torrentUploadedAt(s.torrents[0]!, T0 + 4000)).toBeGreaterThanOrEqual(shownBefore);
  });

  it('bounds the activity log and the speed history', () => {
    let s = synced();
    for (let i = 0; i < ACTIVITY_LIMIT + 50; i++) {
      s = reduce(s, { type: 'notice', level: 'warning', message: `n${i}` }, T0 + i);
    }
    expect(s.activity).toHaveLength(ACTIVITY_LIMIT);
    expect(s.activity[0]!.subject).toBe(`n${ACTIVITY_LIMIT + 49}`);

    for (let i = 1; i <= 400; i++) {
      s = reduce(s, { type: 'stats', globalSpeed: i, totalUploaded: 0, torrents: [] }, T0 + i * 2000);
    }
    const last = s.speedHistory.at(-1)!;
    const first = s.speedHistory[0]!;
    expect(last.t - s.speedHistory[1]!.t).toBeLessThanOrEqual(SPEED_WINDOW_MS);
    expect(first.t).toBeLessThanOrEqual(last.t - SPEED_WINDOW_MS);
  });

  it('ignores unknown event types', () => {
    const s = synced();
    // @ts-expect-error — forward compatibility with newer servers
    expect(reduce(s, { type: 'somethingNew' }, T0 + 1)).toBe(s);
  });
});
