import { isFailing, type TorrentEntry } from './reducer';

/**
 * - `failing`: the last announce failed (the Status column shows the tracker's error);
 * - `seeding`: announced right now;
 * - `queued`: seeding is on but this torrent waits for a free slot;
 * - `paused`: paused by the user, whether seeding is on or off;
 * - `stopped`: seeding is off.
 */
export type TorrentStatus = 'failing' | 'seeding' | 'queued' | 'paused' | 'stopped';

export function torrentStatus(t: TorrentEntry, seeding: boolean): TorrentStatus {
  if (t.paused) return 'paused';
  if (!seeding) return 'stopped';
  if (isFailing(t)) return 'failing';
  return t.active ? 'seeding' : 'queued';
}

export type SortKey = 'name' | 'status' | 'speed' | 'uploaded' | 'peers';

export type SortDir = 'asc' | 'desc';

export interface SortSpec {
  key: SortKey;
  dir: SortDir;
}

const STATUS_RANK: Record<TorrentStatus, number> = {
  failing: 0,
  seeding: 1,
  queued: 2,
  paused: 3,
  stopped: 4,
};

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

/** Natural direction for each column when first clicked. */
export const DEFAULT_DIR: Record<SortKey, SortDir> = {
  name: 'asc',
  status: 'asc',
  speed: 'desc',
  uploaded: 'desc',
  peers: 'desc',
};

export function isSortSpec(value: unknown): value is SortSpec {
  const v = value as SortSpec | null;
  return (
    typeof v === 'object' &&
    v !== null &&
    Object.hasOwn(DEFAULT_DIR, v.key) &&
    (v.dir === 'asc' || v.dir === 'desc')
  );
}

function nullsLast(a: number | null, b: number | null, dir: number): number {
  if (a === null && b === null) return 0;
  if (a === null) return 1;
  if (b === null) return -1;
  return (a - b) * dir;
}

/** Sorted copy; ties are broken by name then info hash so the order is stable across updates. */
export function sortTorrents(
  list: readonly TorrentEntry[],
  spec: SortSpec,
  seeding: boolean,
): TorrentEntry[] {
  const dir = spec.dir === 'asc' ? 1 : -1;
  const key = (t: TorrentEntry): number | null => {
    switch (spec.key) {
      case 'speed':
        return t.active ? t.speed : null;
      case 'uploaded':
        return t.uploaded;
      case 'peers':
        return t.seeders === null && t.leechers === null ? null : (t.leechers ?? 0) * 1e7 + (t.seeders ?? 0);
      case 'status':
        return STATUS_RANK[torrentStatus(t, seeding)];
      default:
        return 0;
    }
  };
  // Decorate once: comparators run O(n log n) times.
  const decorated = list.map((t) => ({ t, k: spec.key === 'name' ? 0 : key(t) }));
  decorated.sort((a, b) => {
    if (spec.key !== 'name') {
      const c = nullsLast(a.k, b.k, dir);
      if (c !== 0) return c;
      if (spec.key === 'status' && a.t.speed !== b.t.speed) return b.t.speed - a.t.speed;
      return collator.compare(a.t.name, b.t.name) || a.t.infoHash.localeCompare(b.t.infoHash);
    }
    return collator.compare(a.t.name, b.t.name) * dir || a.t.infoHash.localeCompare(b.t.infoHash);
  });
  return decorated.map((d) => d.t);
}
