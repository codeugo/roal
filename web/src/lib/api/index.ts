import { HttpTransport } from './http';
import type { Transport } from './transport';

export * from './transport';
export type * from './types';

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauri(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}

/** True when the mock backend was requested (dev builds, or builds made with VITE_MOCK=1). */
export function mockRequested(): boolean {
  if (!(import.meta.env.DEV || import.meta.env.VITE_MOCK === '1')) return false;
  if (import.meta.env.VITE_MOCK === '1') return true;
  return new URLSearchParams(window.location.search).has('mock');
}

/**
 * Picks the transport at runtime: mock (dev only, `?mock` or VITE_MOCK=1), then Tauri IPC when
 * `window.__TAURI_INTERNALS__` exists, else HTTP + WebSocket. The Tauri and mock implementations
 * are loaded lazily so the web build never evaluates `@tauri-apps/api` and production builds do
 * not ship the mock at all (the branch is statically dead and tree-shaken).
 */
export async function createTransport(getToken: () => string | null): Promise<Transport> {
  if (import.meta.env.DEV || import.meta.env.VITE_MOCK === '1') {
    if (mockRequested()) {
      const { MockTransport } = await import('./mock');
      const count = Number(new URLSearchParams(window.location.search).get('mock'));
      return new MockTransport(Number.isInteger(count) && count > 0 ? Math.min(count, 20_000) : undefined);
    }
  }
  if (isTauri()) {
    const { TauriTransport } = await import('./tauri');
    return new TauriTransport();
  }
  return new HttpTransport(getToken);
}
