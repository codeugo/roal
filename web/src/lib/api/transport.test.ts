import { afterEach, describe, expect, it, vi } from 'vitest';
import { backoffDelay, HttpTransport } from './http';
import { addEach, ApiError } from './transport';
import type { ConnectionStatus } from './transport';
import type { Torrent } from './types';

class FakeSocket {
  static opened: FakeSocket[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: ((ev: { code: number }) => void) | null = null;
  readonly url: URL;
  constructor(url: URL) {
    this.url = url;
    FakeSocket.opened.push(this);
  }
  send(): void {}
  close(): void {}
}

function stubBrowser() {
  FakeSocket.opened = [];
  const listeners = { addEventListener() {}, removeEventListener() {} };
  vi.stubGlobal('document', {
    ...listeners,
    baseURI: 'http://127.0.0.1:8080/',
    visibilityState: 'visible',
  });
  vi.stubGlobal('window', listeners);
  vi.stubGlobal('WebSocket', FakeSocket);
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('event stream', () => {
  it.each([4401, 4429])('signs out on %i', (code) => {
    stubBrowser();
    const statuses: ConnectionStatus[] = [];
    new HttpTransport(() => 't').subscribe(
      () => {},
      (s) => statuses.push(s),
    );
    FakeSocket.opened[0]!.onclose!({ code });
    expect(statuses.at(-1)).toEqual({ state: 'unauthorized' });
  });
});

describe('ApiError.throttled', () => {
  it('recognises 429s', () => {
    expect(new ApiError('too_many_requests', 'x', 429).throttled).toBe(true);
    expect(new ApiError('too_many_requests', 'x', 429).unauthorized).toBe(false);
    expect(new ApiError('unauthorized', 'x', 401).throttled).toBe(false);
  });
});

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
  it('keeps an ApiError and wraps any other error', () => {
    const conflict = new ApiError('conflict', 'dup', 409);
    expect(ApiError.from(conflict)).toBe(conflict);
    expect(ApiError.from(new TypeError('Failed to fetch'))).toMatchObject({
      code: 'network',
      message: 'Failed to fetch',
    });
  });
});

describe('addEach', () => {
  it('collects per-file outcomes in order', async () => {
    const files = [new File(['d'], 'a.torrent'), new File(['x'], 'b.torrent')];
    const results = await addEach(files, async (f) => {
      if (f.name === 'b.torrent') throw new ApiError('invalid_torrent', 'nope', 400);
      return { name: 'a' } as Torrent;
    });
    expect(results[0]).toMatchObject({ name: 'a.torrent', ok: true });
    expect(results[1]).toMatchObject({ name: 'b.torrent', ok: false });
    expect(results[1]!.ok === false && results[1]!.error.code).toBe('invalid_torrent');
  });
});
