import { describe, expect, it } from 'vitest';
import { backoffDelay } from './http';
import { addEach, ApiError } from './transport';
import type { Torrent } from './types';

describe('backoffDelay', () => {
  it('grows exponentially and is capped', () => {
    expect(backoffDelay(1, 0.5)).toBe(500);
    expect(backoffDelay(2, 0.5)).toBe(1000);
    expect(backoffDelay(4, 0.5)).toBe(4000);
    expect(backoffDelay(50, 0.5)).toBe(15_000);
  });

  it('applies ±20 % jitter', () => {
    expect(backoffDelay(3, 0)).toBe(1600);
    expect(backoffDelay(3, 1)).toBe(2400);
  });
});

describe('ApiError.from', () => {
  it('normalises the shapes the transports reject with', () => {
    expect(ApiError.from({ code: 'invalid_config', message: 'bad' })).toMatchObject({
      code: 'invalid_config',
      message: 'bad',
    });
    expect(ApiError.from(new TypeError('Failed to fetch')).code).toBe('network');
    expect(ApiError.from('boom').message).toBe('boom');
    expect(new ApiError('internal', 'x', 401).unauthorized).toBe(true);
  });
});

describe('addEach', () => {
  it('collects per-file outcomes in order', async () => {
    const files = [new File(['d'], 'a.torrent'), new File(['x'], 'b.torrent')];
    const results = await addEach(files, async (f) => {
      if (f.name === 'b.torrent') throw { code: 'invalid_torrent', message: 'nope' };
      return { name: 'a' } as Torrent;
    });
    expect(results[0]).toMatchObject({ name: 'a.torrent', ok: true });
    expect(results[1]).toMatchObject({ name: 'b.torrent', ok: false });
    expect(results[1]!.ok === false && results[1]!.error.code).toBe('invalid_torrent');
  });
});
