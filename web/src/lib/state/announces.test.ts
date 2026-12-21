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

  it('shows a dash for the counts a tracker omits', () => {
    const outcome = { status: 'success', interval: 1800, seeders: null, leechers: null } as const;
    expect(announceRow({ ...success, outcome }, 'en').result).toBe(
      '– seeders, – leechers, every 30 min (84 ms)',
    );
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
    expect(announceRow(success, 'es').result).toBe('Semillas: 12, leechers: 3, cada 30 min (84 ms)');
    expect(announceRow(failure, 'es').result).toBe('tracker error: unregistered torrent (30.000 ms)');
    expect(announceRow(success, 'ru').event).toBe('Обычный');
    expect(announceRow(success, 'ru').result).toBe('Сиды: 12, личи: 3, интервал 30 мин (84 мс)');
    expect(normalise(announceRow(failure, 'ru').result)).toBe(
      'tracker error: unregistered torrent (30 000 мс)',
    );
    expect(announceRow(success, 'ru').uploaded).toBe('1,50 МиБ');
    expect(announceRow(success, 'zh').result).toBe('12 个做种者，3 个下载者，每 30 分钟一次（84 ms）');
    expect(announceRow(failure, 'zh').result).toBe('tracker error: unregistered torrent（30,000 ms）');
  });
});
