import type { Config } from './api/types';

/** Raw form values, as typed by the user. */
export interface ConfigForm {
  minUploadRate: string;
  maxUploadRate: string;
  simultaneousSeed: string;
  client: string;
  keepTorrentWithZeroLeechers: boolean;
  ratioUnlimited: boolean;
  uploadRatioTarget: string;
  proxy: string;
}

/** Error message keys (resolved through i18n by the form). */
export type ValidationKey =
  | 'v.required'
  | 'v.integer'
  | 'v.nonNegative'
  | 'v.minAboveMax'
  | 'v.seedAtLeastOne'
  | 'v.ratioNonNegative'
  | 'v.clientRequired'
  | 'v.clientUnknown'
  | 'v.proxyInvalid'
  | 'v.proxyScheme';

export type ConfigErrors = Partial<Record<keyof ConfigForm, ValidationKey>>;

export const PROXY_SCHEMES = ['http:', 'https:', 'socks5:'] as const;

export function toForm(config: Config): ConfigForm {
  const unlimited = config.uploadRatioTarget < 0;
  return {
    minUploadRate: String(config.minUploadRate),
    maxUploadRate: String(config.maxUploadRate),
    simultaneousSeed: String(config.simultaneousSeed),
    client: config.client,
    keepTorrentWithZeroLeechers: config.keepTorrentWithZeroLeechers,
    ratioUnlimited: unlimited,
    uploadRatioTarget: unlimited ? '' : String(config.uploadRatioTarget),
    proxy: config.proxy ?? '',
  };
}

function parseInteger(raw: string): number | null {
  const s = raw.trim();
  if (!/^-?\d+$/.test(s)) return null;
  return Number.parseInt(s, 10);
}

function parseDecimal(raw: string): number | null {
  const s = raw.trim().replace(',', '.');
  if (!/^-?(\d+\.?\d*|\.\d+)$/.test(s)) return null;
  return Number.parseFloat(s);
}

export function validateProxy(raw: string): ValidationKey | null {
  const s = raw.trim();
  if (!s) return null;
  let url: URL;
  try {
    url = new URL(s);
  } catch {
    return 'v.proxyInvalid';
  }
  if (!(PROXY_SCHEMES as readonly string[]).includes(url.protocol)) return 'v.proxyScheme';
  if (!url.hostname) return 'v.proxyInvalid';
  return null;
}

/**
 * Mirrors the server-side rules (JOAL's `AppConfiguration` + proxy URL validation):
 * rates are non-negative integers with min ≤ max, at least one simultaneous seed, a client is
 * required, the ratio target is ≥ 0 or -1 (unlimited), the proxy is empty or a supported URL.
 */
export function validateConfig(
  form: ConfigForm,
  availableClients: readonly string[],
): { errors: ConfigErrors; config: Config | null } {
  const errors: ConfigErrors = {};

  const rate = (key: 'minUploadRate' | 'maxUploadRate'): number | null => {
    if (!form[key].trim()) {
      errors[key] = 'v.required';
      return null;
    }
    const n = parseInteger(form[key]);
    if (n === null) errors[key] = 'v.integer';
    else if (n < 0) errors[key] = 'v.nonNegative';
    else return n;
    return null;
  };
  const min = rate('minUploadRate');
  const max = rate('maxUploadRate');
  if (min !== null && max !== null && max < min) errors.maxUploadRate = 'v.minAboveMax';

  let seeds: number | null = null;
  if (!form.simultaneousSeed.trim()) errors.simultaneousSeed = 'v.required';
  else {
    seeds = parseInteger(form.simultaneousSeed);
    if (seeds === null) errors.simultaneousSeed = 'v.integer';
    else if (seeds < 1) errors.simultaneousSeed = 'v.seedAtLeastOne';
  }

  if (!form.client.trim()) errors.client = 'v.clientRequired';
  else if (availableClients.length > 0 && !availableClients.includes(form.client))
    errors.client = 'v.clientUnknown';

  let ratio = -1;
  if (!form.ratioUnlimited) {
    const r = form.uploadRatioTarget.trim() ? parseDecimal(form.uploadRatioTarget) : null;
    if (!form.uploadRatioTarget.trim()) errors.uploadRatioTarget = 'v.required';
    else if (r === null) errors.uploadRatioTarget = 'v.ratioNonNegative';
    else if (r < 0) errors.uploadRatioTarget = 'v.ratioNonNegative';
    else ratio = r;
  }

  const proxyError = validateProxy(form.proxy);
  if (proxyError) errors.proxy = proxyError;

  if (Object.keys(errors).length > 0 || min === null || max === null || seeds === null) {
    return { errors, config: null };
  }
  return {
    errors,
    config: {
      minUploadRate: min,
      maxUploadRate: max,
      simultaneousSeed: seeds,
      client: form.client,
      keepTorrentWithZeroLeechers: form.keepTorrentWithZeroLeechers,
      uploadRatioTarget: ratio,
      proxy: form.proxy.trim() || null,
    },
  };
}

export function sameConfig(a: Config, b: Config): boolean {
  return (
    a.minUploadRate === b.minUploadRate &&
    a.maxUploadRate === b.maxUploadRate &&
    a.simultaneousSeed === b.simultaneousSeed &&
    a.client === b.client &&
    a.keepTorrentWithZeroLeechers === b.keepTorrentWithZeroLeechers &&
    a.uploadRatioTarget === b.uploadRatioTarget &&
    (a.proxy ?? null) === (b.proxy ?? null)
  );
}
