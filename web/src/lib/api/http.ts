import { addEach, ApiError } from './transport';
import type { AddTorrentResult, ConnectionStatus, Transport } from './transport';
import type { AnnounceRecord, ApiErrorBody, Config, Snapshot, StreamMessage, Torrent } from './types';

/** Exponential backoff with ±20 % jitter, capped at 15 s. */
export function backoffDelay(attempt: number, random: number = Math.random()): number {
  const base = Math.min(15_000, 500 * 2 ** Math.max(0, attempt - 1));
  return Math.round(base * (0.8 + random * 0.4));
}

export const CLOSE_UNAUTHORIZED = 4401;
export const CLOSE_THROTTLED = 4429;

/** Relative to the page: ROAL may be mounted under a sub-path. */
function apiUrl(path: string): URL {
  return new URL(`api/v1${path}`, document.baseURI);
}

function isErrorBody(value: unknown): value is ApiErrorBody {
  return (
    typeof value === 'object' &&
    value !== null &&
    typeof (value as ApiErrorBody).code === 'string' &&
    typeof (value as ApiErrorBody).message === 'string'
  );
}

export class HttpTransport implements Transport {
  readonly kind = 'http' as const;
  readonly #getToken: () => string | null;

  constructor(getToken: () => string | null) {
    this.#getToken = getToken;
  }

  async #request<T>(
    method: string,
    path: string,
    init: { json?: unknown; body?: BodyInit } = {},
  ): Promise<T> {
    const headers = new Headers({ Accept: 'application/json' });
    const token = this.#getToken();
    if (token) headers.set('Authorization', `Bearer ${token}`);
    let body = init.body;
    if (init.json !== undefined) {
      headers.set('Content-Type', 'application/json');
      body = JSON.stringify(init.json);
    }

    let res: Response;
    try {
      res = await fetch(apiUrl(path), { method, headers, body, cache: 'no-store' });
    } catch (err) {
      throw new ApiError('network', err instanceof Error ? err.message : 'Network error');
    }

    if (!res.ok) {
      let payload: unknown = null;
      try {
        payload = await res.json();
      } catch {
        // Bodyless or non-JSON error (e.g. a reverse proxy page).
      }
      const inner = (payload as { error?: unknown } | null)?.error;
      if (isErrorBody(inner)) throw new ApiError(inner.code, inner.message, res.status);
      throw new ApiError('internal', res.statusText || `HTTP ${res.status}`, res.status);
    }
    if (res.status === 204 || res.headers.get('Content-Length') === '0') return undefined as T;
    return (await res.json()) as T;
  }

  getState(): Promise<Snapshot> {
    return this.#request<Snapshot>('GET', '/state');
  }

  startSeeding(): Promise<void> {
    return this.#request<void>('POST', '/seeding/start');
  }

  stopSeeding(): Promise<void> {
    return this.#request<void>('POST', '/seeding/stop');
  }

  updateConfig(config: Config): Promise<Config> {
    return this.#request<Config>('PUT', '/config', { json: config });
  }

  addTorrents(files: File[]): Promise<AddTorrentResult[]> {
    return addEach(files, async (file) => {
      const form = new FormData();
      form.append('file', file, file.name);
      const added = await this.#request<Torrent[]>('POST', '/torrents', { body: form });
      const first = added[0];
      if (!first) throw new ApiError('invalid_torrent', 'The server did not accept the file');
      return first;
    });
  }

  removeTorrent(infoHash: string): Promise<void> {
    return this.#request<void>('DELETE', `/torrents/${encodeURIComponent(infoHash)}`);
  }

  setTorrentPaused(infoHash: string, paused: boolean): Promise<void> {
    const action = paused ? 'pause' : 'resume';
    return this.#request<void>('POST', `/torrents/${encodeURIComponent(infoHash)}/${action}`);
  }

  announces(infoHash: string): Promise<AnnounceRecord[]> {
    return this.#request<AnnounceRecord[]>('GET', `/torrents/${encodeURIComponent(infoHash)}/announces`);
  }

  subscribe(
    onMessage: (msg: StreamMessage) => void,
    onStatus: (status: ConnectionStatus) => void,
  ): () => void {
    let closed = false;
    let ws: WebSocket | null = null;
    let attempt = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const connect = () => {
      timer = undefined;
      if (closed) return;
      onStatus(attempt === 0 ? { state: 'connecting' } : { state: 'reconnecting', attempt });
      const url = apiUrl('/events');
      url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
      const socket = new WebSocket(url);
      ws = socket;
      let live = false;

      socket.onopen = () => {
        socket.send(JSON.stringify({ type: 'auth', token: this.#getToken() ?? '' }));
      };
      socket.onmessage = (ev: MessageEvent) => {
        if (typeof ev.data !== 'string') return;
        let msg: StreamMessage;
        try {
          msg = JSON.parse(ev.data) as StreamMessage;
        } catch {
          return;
        }
        if (!live && msg.type === 'snapshot') {
          live = true;
          attempt = 0;
          onStatus({ state: 'open' });
        }
        if (live) onMessage(msg);
      };
      socket.onclose = (ev: CloseEvent) => {
        if (ws === socket) ws = null;
        if (closed) return;
        // The right token is never throttled: 4429 means a wrong one too.
        if (ev.code === CLOSE_UNAUTHORIZED || ev.code === CLOSE_THROTTLED) {
          closed = true;
          onStatus({ state: 'unauthorized' });
          return;
        }
        schedule();
      };
    };

    const schedule = () => {
      attempt += 1;
      const delay = backoffDelay(attempt);
      onStatus({ state: 'reconnecting', attempt, retryAt: Date.now() + delay });
      timer = setTimeout(connect, delay);
    };

    // Skip the backoff when the network or the tab comes back.
    const retryNow = () => {
      if (closed || ws || timer === undefined) return;
      clearTimeout(timer);
      connect();
    };
    const onVisible = () => {
      if (document.visibilityState === 'visible') retryNow();
    };
    window.addEventListener('online', retryNow);
    document.addEventListener('visibilitychange', onVisible);

    connect();

    return () => {
      closed = true;
      if (timer !== undefined) clearTimeout(timer);
      window.removeEventListener('online', retryNow);
      document.removeEventListener('visibilitychange', onVisible);
      ws?.close(1000);
      ws = null;
      onStatus({ state: 'closed' });
    };
  }
}
