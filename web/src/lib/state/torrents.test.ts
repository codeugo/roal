import { describe, expect, it } from 'vitest';
import type { TorrentEntry } from './reducer';
import { filterTorrents, sortTorrents, statusCounts, torrentStatus } from './torrents';

function entry(name: string, o: Partial<TorrentEntry> = {}): TorrentEntry {
  return {
    infoHash: name.padEnd(40, '0').slice(0, 40),
    name,
    size: 1000,
    active: false,
    speed: 0,
    uploaded: 0,
    seeders: null,
    leechers: null,
    tracker: null,
    interval: null,
    lastAnnounce: null,
    nextAnnounceAt: null,
    consecutiveFailures: 0,
    sampledAt: 0,
    floor: 0,
    ...o,
  };
}

const list = [
  entry('b-active', {
    active: true,
    speed: 500,
    uploaded: 300,
    seeders: 5,
    leechers: 1,
    tracker: 'tracker.one',
  }),
  entry('a-queued', { size: 5000 }),
  entry('c-failing', {
    active: true,
    consecutiveFailures: 2,
    lastAnnounce: { at: '2026-12-09T10:00:00Z', event: 'none', ok: false, error: 'Connection refused' },
  }),
  entry('d-active', { active: true, speed: 900, uploaded: 2000, seeders: 2, leechers: 9 }),
];

describe('torrentStatus', () => {
  it('classifies torrents', () => {
    expect(torrentStatus(list[0]!, true)).toBe('active');
    expect(torrentStatus(list[1]!, true)).toBe('queued');
    expect(torrentStatus(list[1]!, false)).toBe('idle');
    expect(torrentStatus(list[2]!, true)).toBe('failing');
  });
});

describe('sortTorrents', () => {
  const names = (l: TorrentEntry[]) => l.map((t) => t.name);

  it('sorts by status: failing, active (fastest first), queued', () => {
    expect(names(sortTorrents(list, { key: 'status', dir: 'asc' }, true))).toEqual([
      'c-failing',
      'd-active',
      'b-active',
      'a-queued',
    ]);
  });

  it('sorts by name naturally, both directions', () => {
    expect(names(sortTorrents(list, { key: 'name', dir: 'asc' }, true))[0]).toBe('a-queued');
    expect(names(sortTorrents(list, { key: 'name', dir: 'desc' }, true))[0]).toBe('d-active');
  });

  it('sorts by numeric columns', () => {
    expect(names(sortTorrents(list, { key: 'speed', dir: 'desc' }, true)).slice(0, 2)).toEqual([
      'd-active',
      'b-active',
    ]);
    expect(names(sortTorrents(list, { key: 'size', dir: 'desc' }, true))[0]).toBe('a-queued');
    expect(names(sortTorrents(list, { key: 'ratio', dir: 'desc' }, true))[0]).toBe('d-active');
  });

  it('puts unknown values last regardless of direction', () => {
    const asc = names(sortTorrents(list, { key: 'peers', dir: 'asc' }, true));
    const desc = names(sortTorrents(list, { key: 'peers', dir: 'desc' }, true));
    expect(asc.slice(-2).sort()).toEqual(['a-queued', 'c-failing']);
    expect(desc.slice(-2).sort()).toEqual(['a-queued', 'c-failing']);
    expect(desc[0]).toBe('d-active');
  });

  it('does not mutate its input', () => {
    const copy = [...list];
    sortTorrents(list, { key: 'speed', dir: 'asc' }, true);
    expect(list).toEqual(copy);
  });

  it('handles 5000 torrents quickly', () => {
    const many = Array.from({ length: 5000 }, (_, i) =>
      entry(`t${i}`, { speed: (i * 7919) % 1000, active: i % 3 === 0 }),
    );
    const start = performance.now();
    sortTorrents(filterTorrents(many, 't1', 'all', true), { key: 'status', dir: 'asc' }, true);
    sortTorrents(many, { key: 'speed', dir: 'desc' }, true);
    expect(performance.now() - start).toBeLessThan(200);
  });
});

describe('filterTorrents', () => {
  it('filters by text over name, tracker, hash prefix and error', () => {
    expect(filterTorrents(list, 'ACTIVE', 'all', true)).toHaveLength(2);
    expect(filterTorrents(list, 'tracker.one', 'all', true)).toHaveLength(1);
    expect(filterTorrents(list, 'refused', 'all', true)[0]!.name).toBe('c-failing');
    expect(filterTorrents(list, 'zzz', 'all', true)).toHaveLength(0);
  });

  it('filters by status', () => {
    expect(filterTorrents(list, '', 'active', true)).toHaveLength(2);
    expect(filterTorrents(list, '', 'failing', true)).toHaveLength(1);
    expect(filterTorrents(list, '', 'queued', true)).toHaveLength(1);
    // When not seeding, idle torrents count as queued.
    expect(filterTorrents(list, '', 'queued', false)).toHaveLength(1);
  });

  it('counts per status', () => {
    expect(statusCounts(list, true)).toEqual({ all: 4, active: 2, queued: 1, failing: 1 });
  });
});
