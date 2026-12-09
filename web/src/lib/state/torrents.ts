import { parseTime } from '../format';
import { isFailing, type TorrentEntry } from './reducer';

export type TorrentStatus = 'failing' | 'active' | 'queued' | 'idle';

/** `idle` = not seeding at all; `queued` = seeding but this torrent waits for a slot. */
export function torrentStatus(t: TorrentEntry, seeding: boolean): TorrentStatus {
  if (isFailing(t)) return 'failing';
  if (t.active) return 'active';
  return seeding ? 'queued' : 'idle';
}

export type SortKey =
  'name' | 'status' | 'size' | 'speed' | 'uploaded' | 'ratio' | 'peers' | 'lastAnnounce' | 'nextAnnounce';

export type SortDir = 'asc' | 'desc';

export interface SortSpec {
  key: SortKey;
  dir: SortDir;
}

export type StatusFilter = 'all' | 'active' | 'queued' | 'failing';

const STATUS_RANK: Record<TorrentStatus, number> = { failing: 0, active: 1, queued: 2, idle: 3 };

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

/** Natural direction for each column when first clicked. */
export const DEFAULT_DIR: Record<SortKey, SortDir> = {
  name: 'asc',
  status: 'asc',
  size: 'desc',
  speed: 'desc',
  uploaded: 'desc',
  ratio: 'desc',
  peers: 'desc',
  lastAnnounce: 'desc',
  nextAnnounce: 'asc',
};

function nullsLast(a: number | null, b: number | null, dir: number): number {
  if (a === null && b === null) return 0;
  if (a === null) return 1;
  if (b === null) return -1;
  return (a - b) * dir;
}

export function sortTorrents(
  list: readonly TorrentEntry[],
  spec: SortSpec,
  seeding: boolean,
): TorrentEntry[] {
  const dir = spec.dir === 'asc' ? 1 : -1;
  const key = (t: TorrentEntry): number | null => {
    switch (spec.key) {
      case 'size':
        return t.size;
      case 'speed':
        return t.speed;
      case 'uploaded':
        return t.uploaded;
      case 'ratio':
        return t.size > 0 ? t.uploaded / t.size : 0;
      case 'peers':
        return t.seeders === null && t.leechers === null ? null : (t.leechers ?? 0) * 1e7 + (t.seeders ?? 0);
      case 'lastAnnounce':
        return parseTime(t.lastAnnounce?.at);
      case 'nextAnnounce':
        return parseTime(t.nextAnnounceAt);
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

export function filterTorrents(
  list: readonly TorrentEntry[],
  query: string,
  status: StatusFilter,
  seeding: boolean,
): TorrentEntry[] {
  const q = query.trim().toLowerCase();
  return list.filter((t) => {
    if (status !== 'all') {
      const st = torrentStatus(t, seeding);
      if (status === 'queued' ? st !== 'queued' && st !== 'idle' : st !== status) return false;
    }
    if (!q) return true;
    return (
      t.name.toLowerCase().includes(q) ||
      (t.tracker?.toLowerCase().includes(q) ?? false) ||
      t.infoHash.startsWith(q) ||
      (t.lastAnnounce?.error?.toLowerCase().includes(q) ?? false)
    );
  });
}

export function statusCounts(list: readonly TorrentEntry[], seeding: boolean): Record<StatusFilter, number> {
  const counts: Record<StatusFilter, number> = { all: list.length, active: 0, queued: 0, failing: 0 };
  for (const t of list) {
    const st = torrentStatus(t, seeding);
    if (st === 'idle') counts.queued++;
    else counts[st]++;
  }
  return counts;
}
