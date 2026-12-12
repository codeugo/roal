import { describe, expect, it } from 'vitest';
import { formatBytes, formatInterval, formatMilliseconds, formatSpeed, formatTime } from './format';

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
    expect(formatBytes(1536, 'es')).toBe('1,50 KiB');
    expect(formatBytes(512, 'ru')).toBe('512 Б');
    expect(formatBytes(6114656256, 'ru')).toBe('5,69 ГиБ');
    expect(formatBytes(6114656256, 'zh')).toBe('5.69 GiB');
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
    expect(formatSpeed(51200, 'es')).toBe('51,2 kB/s');
    expect(formatSpeed(51200, 'ru')).toBe('51,2 КБ/с');
    expect(formatSpeed(0, 'ru')).toBe('0 Б/с');
    expect(formatSpeed(51200, 'zh')).toBe('51.2 KB/s');
    expect(formatSpeed(30_000, 'zh', true)).toBe('30 KB/s');
  });
});

describe('formatInterval', () => {
  it('shows hours, minutes and seconds, skipping the zero parts', () => {
    expect(formatInterval(0)).toBe('0 s');
    expect(formatInterval(45)).toBe('45 s');
    expect(formatInterval(1800)).toBe('30 min');
    expect(formatInterval(5400)).toBe('1 h 30 min');
    expect(formatInterval(3605)).toBe('1 h 5 s');
  });

  it('uses the language’s symbols', () => {
    expect(formatInterval(5400, 'es')).toBe('1 h 30 min');
    expect(formatInterval(5400, 'ru')).toBe('1 ч 30 мин');
    expect(formatInterval(45, 'ru')).toBe('45 с');
    expect(formatInterval(5400, 'zh')).toBe('1 小时 30 分钟');
    expect(formatInterval(45, 'zh')).toBe('45 秒');
  });
});

describe('formatMilliseconds', () => {
  it('groups digits like the language does', () => {
    expect(formatMilliseconds(84)).toBe('84 ms');
    expect(formatMilliseconds(30_000)).toBe('30,000 ms');
    expect(normalise(formatMilliseconds(30_000, 'fr'))).toBe('30 000 ms');
    // Spanish leaves four-digit numbers whole.
    expect(formatMilliseconds(1000, 'es')).toBe('1000 ms');
    expect(formatMilliseconds(30_000, 'es')).toBe('30.000 ms');
    expect(normalise(formatMilliseconds(30_000, 'ru'))).toBe('30 000 мс');
    expect(formatMilliseconds(30_000, 'zh')).toBe('30,000 ms');
  });
});

describe('formatTime', () => {
  it('shows the date and the time to the second, in local time', () => {
    // The time zone of the machine running the tests is unknown: only the seconds are fixed.
    expect(formatTime('2026-12-12T14:05:09Z')).toMatch(/\d{1,2}\/\d{1,2}\/26, \d{1,2}:\d\d:09\s[AP]M$/);
    expect(formatTime('2026-12-12T14:05:09Z', 'fr')).toMatch(/^\d\d\/\d\d\/2026 \d\d:\d\d:09$/);
    expect(formatTime('2026-12-12T14:05:09Z', 'es')).toMatch(/^\d{1,2}\/\d{1,2}\/26, \d{1,2}:\d\d:09$/);
    expect(formatTime('2026-12-12T14:05:09Z', 'ru')).toMatch(/^\d\d\.\d\d\.2026, \d\d:\d\d:09$/);
    expect(formatTime('2026-12-12T14:05:09Z', 'zh')).toMatch(/^2026\/12\/1[23] \d\d:\d\d:09$/);
  });
});
