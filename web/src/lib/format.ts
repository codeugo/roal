// Human-readable formatting helpers. Pure functions, locale-aware through `Intl`.
//
// Units: sizes and byte counters use binary (IEC) units like BitTorrent clients do; speeds use
// decimal kB/s because that is how Mirage (and JOAL) interpret the configured upload rates
// (1 kB/s = 1000 bytes/s), so what the user types in Settings matches what the dashboard shows.

export type Locale = 'en' | 'fr';

const IEC = {
  en: ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'],
  fr: ['o', 'Kio', 'Mio', 'Gio', 'Tio', 'Pio'],
} as const;

const SI_SPEED = {
  en: ['B/s', 'kB/s', 'MB/s', 'GB/s', 'TB/s'],
  fr: ['o/s', 'ko/s', 'Mo/s', 'Go/s', 'To/s'],
} as const;

const numberFormats = new Map<string, Intl.NumberFormat>();

function nf(locale: Locale, fractionDigits: number, trim = false): Intl.NumberFormat {
  const key = `${locale}:${fractionDigits}:${trim}`;
  let fmt = numberFormats.get(key);
  if (!fmt) {
    fmt = new Intl.NumberFormat(locale, {
      minimumFractionDigits: trim ? 0 : fractionDigits,
      maximumFractionDigits: fractionDigits,
    });
    numberFormats.set(key, fmt);
  }
  return fmt;
}

/** Three significant digits, but never more than 2 decimals: 1.23, 12.3, 123. */
function digitsFor(value: number): number {
  if (value < 10) return 2;
  if (value < 100) return 1;
  return 0;
}

function scaled(value: number, base: number, units: readonly string[], locale: Locale, trim = false): string {
  if (!Number.isFinite(value) || value <= 0) return `0 ${units[0]}`;
  let unit = 0;
  let v = value;
  while (v >= base && unit < units.length - 1) {
    v /= base;
    unit += 1;
  }
  // Avoid "1,024.00 KiB"-style overflow after rounding: 1023.9 KiB rounds to 1024 → bump unit.
  if (unit < units.length - 1 && Math.round(v) >= base) {
    v /= base;
    unit += 1;
  }
  const digits = unit === 0 ? 0 : digitsFor(v);
  return `${nf(locale, digits, trim).format(v)} ${units[unit]}`;
}

export function formatBytes(bytes: number, locale: Locale = 'en'): string {
  return scaled(bytes, 1024, IEC[locale], locale);
}

/** `trim` drops trailing fraction zeros (`30 kB/s` instead of `30.0 kB/s`), for configured values. */
export function formatSpeed(bytesPerSecond: number, locale: Locale = 'en', trim = false): string {
  return scaled(bytesPerSecond, 1000, SI_SPEED[locale], locale, trim);
}

export function formatNumber(value: number, locale: Locale = 'en', fractionDigits = 0): string {
  return nf(locale, fractionDigits).format(value);
}

/** Session ratio (uploaded / size): 0.00, 1.25, 12.5, 125. */
export function formatRatio(uploaded: number, size: number, locale: Locale = 'en'): string {
  if (size <= 0) return '—';
  const ratio = uploaded / size;
  return nf(locale, ratio >= 100 ? 0 : ratio >= 10 ? 1 : 2).format(ratio);
}

/** Countdown clock: `0:42`, `12:05`, `1:02:03`. Negative values clamp to `0:00`. */
export function formatCountdown(totalSeconds: number): string {
  const s = Math.max(0, Math.ceil(totalSeconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  return h > 0 ? `${h}:${pad(m)}:${pad(sec)}` : `${m}:${pad(sec)}`;
}

/** Compact human duration with at most two units: `45 s`, `3 min 20 s`, `2 h 05 min`, `3 d 4 h`. */
export function formatDuration(totalSeconds: number, locale: Locale = 'en'): string {
  const s = Math.max(0, Math.round(totalSeconds));
  const d = locale === 'fr' ? 'j' : 'd';
  if (s < 60) return `${s} s`;
  if (s < 3600) {
    const m = Math.floor(s / 60);
    const rest = s % 60;
    return rest ? `${m} min ${rest} s` : `${m} min`;
  }
  if (s < 86_400) {
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    return m ? `${h} h ${String(m).padStart(2, '0')} min` : `${h} h`;
  }
  const days = Math.floor(s / 86_400);
  const h = Math.floor((s % 86_400) / 3600);
  return h ? `${days} ${d} ${h} h` : `${days} ${d}`;
}

const relativeFormats = new Map<Locale, Intl.RelativeTimeFormat>();

/** "just now", "3 min. ago", "in 2 hr." (whatever `Intl` says for the locale). */
export function formatRelative(thenMs: number, nowMs: number, locale: Locale = 'en'): string {
  let rtf = relativeFormats.get(locale);
  if (!rtf) {
    rtf = new Intl.RelativeTimeFormat(locale, { numeric: 'auto', style: 'short' });
    relativeFormats.set(locale, rtf);
  }
  const diff = (thenMs - nowMs) / 1000;
  const abs = Math.abs(diff);
  if (abs < 10) return rtf.format(0, 'second');
  if (abs < 60) return rtf.format(Math.round(diff), 'second');
  if (abs < 3600) return rtf.format(Math.round(diff / 60), 'minute');
  if (abs < 86_400) return rtf.format(Math.round(diff / 3600), 'hour');
  return rtf.format(Math.round(diff / 86_400), 'day');
}

/** Wall-clock time for activity entries: `14:03:27`. */
export function formatClock(ms: number, locale: Locale = 'en'): string {
  return new Date(ms).toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit', second: '2-digit' });
}

/** Parses an RFC 3339 timestamp; returns `null` for missing / invalid values. */
export function parseTime(value: string | null | undefined): number | null {
  if (!value) return null;
  const ms = Date.parse(value);
  return Number.isNaN(ms) ? null : ms;
}
