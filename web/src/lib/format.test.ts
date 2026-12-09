import { describe, expect, it } from 'vitest';
import {
  formatBytes,
  formatCountdown,
  formatDuration,
  formatRatio,
  formatRelative,
  formatSpeed,
  parseTime,
} from './format';

// French Intl output uses a narrow no-break space as group separator and a comma as decimal mark.
const NBSP = new RegExp(`[${String.fromCharCode(0x202f, 0xa0)}]`, 'g');
const normalise = (s: string) => s.replace(NBSP, ' ');

describe('formatBytes', () => {
  it('uses binary units with three significant digits', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(1024)).toBe('1.00 KiB');
    expect(formatBytes(1536)).toBe('1.50 KiB');
    expect(formatBytes(10 * 1024 * 1024)).toBe('10.0 MiB');
    expect(formatBytes(6114656256)).toBe('5.69 GiB');
    expect(formatBytes(500 * 1024 ** 3)).toBe('500 GiB');
  });

  it('bumps the unit instead of printing 1024', () => {
    expect(formatBytes(1024 * 1024 - 1)).toBe('1.00 MiB');
  });

  it('handles invalid input', () => {
    expect(formatBytes(-5)).toBe('0 B');
    expect(formatBytes(Number.NaN)).toBe('0 B');
  });

  it('localises units and decimals', () => {
    expect(normalise(formatBytes(1536, 'fr'))).toBe('1,50 Kio');
    expect(normalise(formatBytes(6114656256, 'fr'))).toBe('5,69 Gio');
  });
});

describe('formatSpeed', () => {
  it('uses decimal kB/s like the configured rates', () => {
    expect(formatSpeed(0)).toBe('0 B/s');
    expect(formatSpeed(999)).toBe('999 B/s');
    expect(formatSpeed(51200)).toBe('51.2 kB/s');
    expect(formatSpeed(160_000)).toBe('160 kB/s');
    expect(formatSpeed(1_540_000)).toBe('1.54 MB/s');
    expect(formatSpeed(30_000)).toBe('30.0 kB/s');
    expect(formatSpeed(30_000, 'en', true)).toBe('30 kB/s');
    expect(formatSpeed(1_500_000, 'en', true)).toBe('1.5 MB/s');
  });

  it('localises', () => {
    expect(normalise(formatSpeed(51200, 'fr'))).toBe('51,2 ko/s');
  });
});

describe('formatRatio', () => {
  it('formats uploaded / size', () => {
    expect(formatRatio(0, 100)).toBe('0.00');
    expect(formatRatio(42, 100)).toBe('0.42');
    expect(formatRatio(1250, 100)).toBe('12.5');
    expect(formatRatio(125_000, 100)).toBe('1,250');
    expect(formatRatio(5, 0)).toBe('—');
  });
});

describe('formatCountdown', () => {
  it('renders m:ss and h:mm:ss', () => {
    expect(formatCountdown(0)).toBe('0:00');
    expect(formatCountdown(42)).toBe('0:42');
    expect(formatCountdown(41.2)).toBe('0:42');
    expect(formatCountdown(725)).toBe('12:05');
    expect(formatCountdown(3723)).toBe('1:02:03');
    expect(formatCountdown(-10)).toBe('0:00');
  });
});

describe('formatDuration', () => {
  it('keeps at most two units', () => {
    expect(formatDuration(45)).toBe('45 s');
    expect(formatDuration(60)).toBe('1 min');
    expect(formatDuration(200)).toBe('3 min 20 s');
    expect(formatDuration(7500)).toBe('2 h 05 min');
    expect(formatDuration(7200)).toBe('2 h');
    expect(formatDuration(3 * 86_400 + 4 * 3600)).toBe('3 d 4 h');
    expect(formatDuration(3 * 86_400, 'fr')).toBe('3 j');
  });
});

describe('formatRelative', () => {
  const now = Date.UTC(2026, 11, 9, 12, 0, 0);
  it('says "now" for very recent times', () => {
    expect(formatRelative(now - 3000, now)).toBe('now');
  });
  it('picks a sensible unit', () => {
    expect(formatRelative(now - 30_000, now)).toMatch(/30 sec/);
    expect(formatRelative(now - 3 * 60_000, now)).toMatch(/3 min/);
    expect(formatRelative(now + 2 * 3_600_000, now)).toMatch(/^in 2 h/);
    expect(formatRelative(now - 3 * 86_400_000, now)).toMatch(/3 days ago/);
    expect(formatRelative(now - 3 * 60_000, now, 'fr')).toMatch(/il y a 3/);
  });
});

describe('parseTime', () => {
  it('parses RFC 3339 and rejects garbage', () => {
    expect(parseTime('2026-12-09T10:00:00Z')).toBe(Date.UTC(2026, 11, 9, 10));
    expect(parseTime(null)).toBeNull();
    expect(parseTime('nope')).toBeNull();
  });
});
