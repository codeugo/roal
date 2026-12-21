import { isFailing, type TorrentEntry } from './reducer';

export type TorrentStatus = 'failing' | 'seeding' | 'queued' | 'paused' | 'stopped';

export function torrentStatus(t: TorrentEntry, seeding: boolean): TorrentStatus {
  if (t.paused) return 'paused';
  if (!seeding) return 'stopped';
  if (!t.active) return 'queued';
  return isFailing(t) ? 'failing' : 'seeding';
}

export type SortKey = 'name' | 'status' | 'speed' | 'uploaded' | 'peers';

export type SortDir = 'asc' | 'desc';

export interface SortSpec {
  key: SortKey;
  dir: SortDir;
}

const STATUS_RANK: Record<TorrentStatus, number> = {
  seeding: 0,
  failing: 1,
  queued: 2,
  paused: 3,
  stopped: 4,
};

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

/** Direction when a column is first clicked. */
export const DEFAULT_DIR: Record<SortKey, SortDir> = {
  name: 'asc',
  status: 'asc',
  speed: 'desc',
  uploaded: 'desc',
  peers: 'desc',
};

export function isSortSpec(value: unknown): value is SortSpec {
  if (typeof value !== 'object' || value === null) return false;
  const { key, dir } = value as { key?: unknown; dir?: unknown };
  return typeof key === 'string' && Object.hasOwn(DEFAULT_DIR, key) && (dir === 'asc' || dir === 'desc');
}

function nullsLast(a: number | null, b: number | null, dir: number): number {
  if (a === null && b === null) return 0;
  if (a === null) return 1;
  if (b === null) return -1;
  return (a - b) * dir;
}

/** Ties broken by name then info hash, so the order is stable across updates. */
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
        return t.seeders;
      case 'status':
        return STATUS_RANK[torrentStatus(t, seeding)];
      default:
        return 0;
    }
  };
  const decorated = list.map((t) => ({ t, k: spec.key === 'name' ? 0 : key(t) }));
  decorated.sort((a, b) => {
    if (spec.key !== 'name') {
      const c = nullsLast(a.k, b.k, dir);
      if (c !== 0) return c;
      if (spec.key === 'status' && a.t.speed !== b.t.speed) return b.t.speed - a.t.speed;
      if (spec.key === 'peers') {
        const l = nullsLast(a.t.leechers, b.t.leechers, dir);
        if (l !== 0) return l;
      }
      return collator.compare(a.t.name, b.t.name) || a.t.infoHash.localeCompare(b.t.infoHash);
    }
    return collator.compare(a.t.name, b.t.name) * dir || a.t.infoHash.localeCompare(b.t.infoHash);
  });
  return decorated.map((d) => d.t);
}
