import { HttpTransport } from './http';
import type { Transport } from './transport';

export * from './transport';
export type * from './types';

/** True when the mock backend was requested (dev builds, or builds made with VITE_MOCK=1). */
export function mockRequested(): boolean {
  if (!(import.meta.env.DEV || import.meta.env.VITE_MOCK === '1')) return false;
  if (import.meta.env.VITE_MOCK === '1') return true;
  return new URLSearchParams(window.location.search).has('mock');
}

/**
 * Picks the transport: the simulated backend in dev builds when `?mock` (or `?mock=<count>`) is
 * in the URL or VITE_MOCK=1, HTTP + WebSocket otherwise. The mock is loaded lazily behind a
 * statically dead branch, so production builds do not ship it.
 */
export async function createTransport(getToken: () => string | null): Promise<Transport> {
  if (import.meta.env.DEV || import.meta.env.VITE_MOCK === '1') {
    if (mockRequested()) {
      const { MockTransport } = await import('./mock');
      const count = Number(new URLSearchParams(window.location.search).get('mock'));
      return new MockTransport(Number.isInteger(count) && count > 0 ? Math.min(count, 20_000) : undefined);
    }
  }
  return new HttpTransport(getToken);
}
