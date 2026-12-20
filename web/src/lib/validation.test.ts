import { describe, expect, it } from 'vitest';
import type { Config } from './api/types';
import { sameConfig, toForm, validateConfig, validateProxy } from './validation';

const clients = ['qbittorrent-5.0.0.client', 'utorrent-3.5.0_43916.client'];
const config: Config = {
  minUploadRate: 30,
  maxUploadRate: 160,
  simultaneousSeed: 5,
  client: 'qbittorrent-5.0.0.client',
  keepTorrentWithZeroLeechers: true,
  uploadRatioTarget: -1,
  proxy: null,
};

describe('validateConfig', () => {
  it('round-trips a valid config', () => {
    const { errors, config: out } = validateConfig(toForm(config), clients);
    expect(errors).toEqual({});
    expect(out).toEqual(config);
  });

  it('maps the unlimited toggle to -1 and parses decimal commas', () => {
    const form = { ...toForm(config), ratioUnlimited: false, uploadRatioTarget: '2,5' };
    expect(validateConfig(form, clients).config?.uploadRatioTarget).toBe(2.5);
    expect(validateConfig({ ...form, ratioUnlimited: true }, clients).config?.uploadRatioTarget).toBe(-1);
  });

  it('rejects min > max, negatives and non-integers', () => {
    const base = toForm(config);
    expect(validateConfig({ ...base, minUploadRate: '200' }, clients).errors.maxUploadRate).toBe(
      'v.minAboveMax',
    );
    expect(validateConfig({ ...base, minUploadRate: '-1' }, clients).errors.minUploadRate).toBe(
      'v.nonNegative',
    );
    expect(validateConfig({ ...base, maxUploadRate: '1.5' }, clients).errors.maxUploadRate).toBe('v.integer');
    expect(validateConfig({ ...base, maxUploadRate: '' }, clients).errors.maxUploadRate).toBe('v.required');
    expect(
      validateConfig({ ...base, minUploadRate: '0', maxUploadRate: '0' }, clients).config,
    ).not.toBeNull();
  });

  it('requires at least one simultaneous seed', () => {
    const base = toForm(config);
    expect(validateConfig({ ...base, simultaneousSeed: '0' }, clients).errors.simultaneousSeed).toBe(
      'v.seedAtLeastOne',
    );
    expect(validateConfig({ ...base, simultaneousSeed: 'x' }, clients).errors.simultaneousSeed).toBe(
      'v.integer',
    );
  });

  it('checks the client and the ratio', () => {
    const base = toForm(config);
    expect(validateConfig({ ...base, client: '' }, clients).errors.client).toBe('v.clientRequired');
    expect(validateConfig({ ...base, client: 'nope.client' }, clients).errors.client).toBe('v.clientUnknown');
    // Unknown list (not loaded yet): do not block.
    expect(validateConfig({ ...base, client: 'nope.client' }, []).errors.client).toBeUndefined();
    const ratio = { ...base, ratioUnlimited: false };
    expect(validateConfig({ ...ratio, uploadRatioTarget: '' }, clients).errors.uploadRatioTarget).toBe(
      'v.required',
    );
    expect(validateConfig({ ...ratio, uploadRatioTarget: '-2' }, clients).errors.uploadRatioTarget).toBe(
      'v.ratioNonNegative',
    );
    expect(validateConfig({ ...ratio, uploadRatioTarget: '0' }, clients).config?.uploadRatioTarget).toBe(0);
  });

  it('normalises the proxy', () => {
    const base = toForm(config);
    expect(validateConfig({ ...base, proxy: '  ' }, clients).config?.proxy).toBeNull();
    expect(validateConfig({ ...base, proxy: ' socks5://u:p@127.0.0.1:1080 ' }, clients).config?.proxy).toBe(
      'socks5://u:p@127.0.0.1:1080',
    );
  });
});

describe('validateProxy', () => {
  it('accepts supported schemes only', () => {
    expect(validateProxy('')).toBeNull();
    expect(validateProxy('http://proxy:3128')).toBeNull();
    expect(validateProxy('https://user:pass@proxy.example:443')).toBeNull();
    expect(validateProxy('socks5://127.0.0.1:1080')).toBeNull();
    expect(validateProxy('socks5h://bob:hunt@proxy.example')).toBeNull();
    expect(validateProxy('ftp://proxy')).toBe('v.proxyScheme');
    expect(validateProxy('socks4://proxy')).toBe('v.proxyScheme');
    expect(validateProxy('not a url')).toBe('v.proxyInvalid');
  });
});

describe('sameConfig', () => {
  it('compares field by field', () => {
    expect(sameConfig(config, { ...config })).toBe(true);
    expect(sameConfig(config, { ...config, proxy: 'http://x' })).toBe(false);
  });
});
