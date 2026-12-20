import { describe, expect, it } from 'vitest';
import type { TorrentEntry } from './reducer';
import { isSortSpec, sortTorrents, torrentStatus } from './torrents';

function entry(name: string, o: Partial<TorrentEntry> = {}): TorrentEntry {
  return {
    infoHash: name.padEnd(40, '0').slice(0, 40),
    name,
    size: 1000,
    active: false,
    paused: false,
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
  entry('b-active', { active: true, speed: 500, uploaded: 300, seeders: 5, leechers: 1 }),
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
    expect(torrentStatus(list[0]!, true)).toBe('seeding');
    expect(torrentStatus(list[1]!, true)).toBe('queued');
    expect(torrentStatus(list[2]!, true)).toBe('failing');
    expect(torrentStatus(list[2]!, false)).toBe('stopped');
    expect(torrentStatus(list[0]!, false)).toBe('stopped');
    expect(torrentStatus({ ...list[2]!, active: false }, true)).toBe('queued');
  });

  it('shows a pause whether seeding is on or off', () => {
    const held = entry('e-paused', { paused: true });
    expect(torrentStatus(held, true)).toBe('paused');
    expect(torrentStatus(held, false)).toBe('paused');
    expect(names(sortTorrents([held, ...list], { key: 'status', dir: 'asc' }, true)).at(-1)).toBe('e-paused');
  });
});

const names = (l: TorrentEntry[]) => l.map((t) => t.name);

describe('sortTorrents', () => {
  it('sorts by status: seeding (fastest first), failing, queued', () => {
    expect(names(sortTorrents(list, { key: 'status', dir: 'asc' }, true))).toEqual([
      'd-active',
      'b-active',
      'c-failing',
      'a-queued',
    ]);
  });

  it('sorts by peers: seeders, then leechers', () => {
    const peers = [
      entry('a', { seeders: 5, leechers: 1 }),
      entry('b', { seeders: 5, leechers: 9 }),
      entry('c', { seeders: 7, leechers: 0 }),
    ];
    expect(names(sortTorrents(peers, { key: 'peers', dir: 'desc' }, true))).toEqual(['c', 'b', 'a']);
    expect(names(sortTorrents(peers, { key: 'peers', dir: 'asc' }, true))).toEqual(['a', 'b', 'c']);
  });

  it('sorts by name naturally, both directions', () => {
    expect(names(sortTorrents(list, { key: 'name', dir: 'asc' }, true))[0]).toBe('a-queued');
    expect(names(sortTorrents(list, { key: 'name', dir: 'desc' }, true))[0]).toBe('d-active');
    const natural = [entry('part-10'), entry('part-9'), entry('part-100')];
    expect(names(sortTorrents(natural, { key: 'name', dir: 'asc' }, true))).toEqual([
      'part-9',
      'part-10',
      'part-100',
    ]);
  });

  it('sorts by numeric columns', () => {
    expect(names(sortTorrents(list, { key: 'speed', dir: 'desc' }, true)).slice(0, 2)).toEqual([
      'd-active',
      'b-active',
    ]);
    expect(names(sortTorrents(list, { key: 'uploaded', dir: 'desc' }, true))[0]).toBe('d-active');
  });

  it('puts unknown values last regardless of direction', () => {
    const asc = names(sortTorrents(list, { key: 'peers', dir: 'asc' }, true));
    const desc = names(sortTorrents(list, { key: 'peers', dir: 'desc' }, true));
    expect(asc.slice(-2).sort()).toEqual(['a-queued', 'c-failing']);
    expect(desc.slice(-2).sort()).toEqual(['a-queued', 'c-failing']);
    expect(desc[0]).toBe('b-active');
    expect(names(sortTorrents(list, { key: 'speed', dir: 'asc' }, true)).at(-1)).toBe('a-queued');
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
    sortTorrents(many, { key: 'status', dir: 'asc' }, true);
    sortTorrents(many, { key: 'name', dir: 'asc' }, true);
    expect(performance.now() - start).toBeLessThan(200);
  });
});

describe('isSortSpec', () => {
  it('validates stored sort settings', () => {
    expect(isSortSpec({ key: 'speed', dir: 'desc' })).toBe(true);
    expect(isSortSpec({ key: 'ratio', dir: 'desc' })).toBe(false);
    expect(isSortSpec({ key: 'speed', dir: 'up' })).toBe(false);
    expect(isSortSpec({ key: 'toString', dir: 'asc' })).toBe(false);
    expect(isSortSpec(null)).toBe(false);
  });
});
