// Sizes in IEC units; speeds in decimal kB/s to match the configured rates (1 kB = 1000 bytes).

export type Locale = 'en' | 'es' | 'fr' | 'ru' | 'zh';

const IEC: Record<Locale, readonly string[]> = {
  en: ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'],
  es: ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'],
  fr: ['o', 'Kio', 'Mio', 'Gio', 'Tio', 'Pio'],
  ru: ['Б', 'КиБ', 'МиБ', 'ГиБ', 'ТиБ', 'ПиБ'],
  zh: ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'],
};

const SI_SPEED: Record<Locale, readonly string[]> = {
  en: ['B/s', 'kB/s', 'MB/s', 'GB/s', 'TB/s'],
  es: ['B/s', 'kB/s', 'MB/s', 'GB/s', 'TB/s'],
  fr: ['o/s', 'ko/s', 'Mo/s', 'Go/s', 'To/s'],
  ru: ['Б/с', 'КБ/с', 'МБ/с', 'ГБ/с', 'ТБ/с'],
  zh: ['B/s', 'KB/s', 'MB/s', 'GB/s', 'TB/s'],
};

const TIME_UNITS: Record<Locale, readonly [string, string, string, string]> = {
  en: ['h', 'min', 's', 'ms'],
  es: ['h', 'min', 's', 'ms'],
  fr: ['h', 'min', 's', 'ms'],
  ru: ['ч', 'мин', 'с', 'мс'],
  zh: ['小时', '分钟', '秒', 'ms'],
};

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

/** 1.23, 12.3, 123. */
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
  // 1023.9 KiB would round to "1,024 KiB".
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

/** `trim` drops trailing fraction zeros, for configured values. */
export function formatSpeed(bytesPerSecond: number, locale: Locale = 'en', trim = false): string {
  return scaled(bytesPerSecond, 1000, SI_SPEED[locale], locale, trim);
}

export function formatInterval(seconds: number, locale: Locale = 'en'): string {
  const [hour, minute, second] = TIME_UNITS[locale];
  const parts: string[] = [];
  const h = Math.floor(seconds / 3600);
  const min = Math.floor((seconds % 3600) / 60);
  const s = seconds % 60;
  if (h > 0) parts.push(`${h} ${hour}`);
  if (min > 0) parts.push(`${min} ${minute}`);
  if (s > 0 || parts.length === 0) parts.push(`${s} ${second}`);
  return parts.join(' ');
}

export function formatMilliseconds(ms: number, locale: Locale = 'en'): string {
  return `${nf(locale, 0).format(ms)} ${TIME_UNITS[locale][3]}`;
}

const timeFormats = new Map<Locale, Intl.DateTimeFormat>();

export function formatTime(at: string, locale: Locale = 'en'): string {
  let fmt = timeFormats.get(locale);
  if (!fmt) {
    fmt = new Intl.DateTimeFormat(locale, { dateStyle: 'short', timeStyle: 'medium' });
    timeFormats.set(locale, fmt);
  }
  return fmt.format(new Date(at));
}
