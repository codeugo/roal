import { HttpTransport } from './http';
import type { Transport } from './transport';

export * from './transport';
export type * from './types';

export function mockRequested(): boolean {
  if (!(import.meta.env.DEV || import.meta.env.VITE_MOCK === '1')) return false;
  if (import.meta.env.VITE_MOCK === '1') return true;
  return new URLSearchParams(window.location.search).has('mock');
}

/** The mock sits behind a statically dead branch so production builds do not ship it. */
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
