import { addEach, ApiError, isErrorBody } from './transport';
import type { AddTorrentResult, ConnectionStatus, Transport } from './transport';
import type { AnnounceRecord, Config, Snapshot, StreamMessage, Torrent } from './types';

/** Exponential backoff with ±20 % jitter: 0.5 s, 1 s, 2 s, 4 s … capped at 15 s. */
export function backoffDelay(attempt: number, random: number = Math.random()): number {
  const base = Math.min(15_000, 500 * 2 ** Math.max(0, attempt - 1));
  return Math.round(base * (0.8 + random * 0.4));
}

/** WebSocket close code: the token was rejected. */
export const CLOSE_UNAUTHORIZED = 4401;
/** WebSocket close code: too many wrong tokens from this address; retry later. */
export const CLOSE_THROTTLED = 4429;
/** Minimum delay before reconnecting after {@link CLOSE_THROTTLED} (the server's window is 60 s). */
export const THROTTLED_RETRY_MS = 30_000;

/** Resolves an API path relative to the page, so any server-side path prefix just works. */
function apiUrl(path: string): URL {
  return new URL(`api/v1${path}`, document.baseURI);
}

function statusToCode(status: number): string {
  switch (status) {
    case 400:
      return 'invalid_config';
    case 401:
      return 'unauthorized';
    case 404:
      return 'not_found';
    case 409:
      return 'conflict';
    case 413:
      return 'payload_too_large';
    case 429:
      return 'too_many_requests';
    default:
      return 'internal';
  }
}

/** HTTP + WebSocket transport, used by the browser UI served by `roal-server`. */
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
      throw new ApiError(statusToCode(res.status), res.statusText || `HTTP ${res.status}`, res.status);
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
        if (ev.code === CLOSE_UNAUTHORIZED) {
          closed = true;
          onStatus({ state: 'unauthorized' });
          return;
        }
        // Throttled: not a sign-out, but no point in retrying before the lockout ends.
        schedule(ev.code === CLOSE_THROTTLED ? THROTTLED_RETRY_MS : 0);
      };
    };

    const schedule = (minDelay = 0) => {
      attempt += 1;
      const delay = Math.max(minDelay, backoffDelay(attempt));
      onStatus({ state: 'reconnecting', attempt, retryAt: Date.now() + delay });
      timer = setTimeout(connect, delay);
    };

    // Retry right away when the network or the tab comes back instead of waiting the backoff out.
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
