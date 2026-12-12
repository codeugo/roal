import { describe, expect, it } from 'vitest';
import type { AnnounceRecord } from '../api/types';
import { announceRow } from './announces';

const NBSP = new RegExp(`[${String.fromCharCode(0x202f, 0xa0)}]`, 'g');
const normalise = (s: string) => s.replace(NBSP, ' ');

const success: AnnounceRecord = {
  at: '2026-12-12T14:05:09Z',
  event: 'none',
  tracker: 'https://tracker.example:8443',
  uploaded: 1_572_864,
  durationMs: 84,
  outcome: { status: 'success', interval: 1800, seeders: 12, leechers: 3 },
};

const failure: AnnounceRecord = {
  ...success,
  event: 'started',
  durationMs: 30_000,
  outcome: { status: 'failure', error: 'tracker error: unregistered torrent' },
};

describe('announceRow', () => {
  it('describes a successful announce', () => {
    const row = announceRow(success, 'en');
    expect(row.event).toBe('Regular');
    expect(row.tracker).toBe('https://tracker.example:8443');
    expect(row.result).toBe('12 seeders, 3 leechers, every 30 min (84 ms)');
    expect(row.failed).toBe(false);
    expect(row.uploaded).toBe('1.50 MiB');
    expect(row.time).toMatch(/:09\s[AP]M$/);
  });

  it('describes a failed announce', () => {
    const row = announceRow(failure, 'en');
    expect(row.event).toBe('Started');
    expect(row.result).toBe('tracker error: unregistered torrent (30,000 ms)');
    expect(row.failed).toBe(true);
  });

  it('is translated', () => {
    expect(announceRow(success, 'fr').event).toBe('Régulière');
    expect(normalise(announceRow(success, 'fr').result)).toBe(
      '12 seeders, 3 leechers, toutes les 30 min (84 ms)',
    );
    expect(normalise(announceRow(failure, 'fr').result)).toBe(
      'tracker error: unregistered torrent (30 000 ms)',
    );
    expect(normalise(announceRow(success, 'fr').uploaded)).toBe('1,50 Mio');
  });
});
