import {
  ApiError,
  createTransport,
  TOKEN_STORAGE_KEY,
  type AnnounceRecord,
  type Config,
  type ConnectionStatus,
  type StreamMessage,
  type Transport,
  type TransportKind,
} from '../api';
import { t, tn, type MessageKey } from '../i18n/index.svelte';
import { initialState, reduce, type UiState } from './reducer';

export type Phase = 'init' | 'auth' | 'app';

/** An error shown in the message area under the toolbar until dismissed. */
export interface Message {
  id: number;
  text: string;
}

/** How long a transient notice stays in the status bar. */
const NOTICE_MS = 8000;

function readToken(): string | null {
  try {
    return localStorage.getItem(TOKEN_STORAGE_KEY);
  } catch {
    return null;
  }
}

function writeToken(token: string | null): void {
  try {
    if (token) localStorage.setItem(TOKEN_STORAGE_KEY, token);
    else localStorage.removeItem(TOKEN_STORAGE_KEY);
  } catch {
    // Private mode: the token lives for this page only.
  }
}

/** `#token=...` in the URL fragment, stripped from the address bar. */
function takeTokenFromHash(): string | null {
  const hash = window.location.hash.replace(/^#/, '');
  if (!hash) return null;
  const params = new URLSearchParams(hash);
  const token = params.get('token');
  if (token === null) return null;
  const rest = new URLSearchParams([...params].filter(([key]) => key !== 'token')).toString();
  history.replaceState(
    history.state,
    '',
    window.location.pathname + window.location.search + (rest ? `#${rest}` : ''),
  );
  return token.trim() || null;
}

export function isTorrentFile(file: File): boolean {
  return /\.torrent$/i.test(file.name);
}

class AppStore {
  phase = $state<Phase>('init');
  kind = $state<TransportKind | null>(null);
  connection = $state<ConnectionStatus>({ state: 'connecting' });
  ui = $state.raw<UiState>(initialState());
  /** Shared 1 Hz clock driving the interpolated counters and countdowns. */
  now = $state(Date.now());
  busy = $state<'starting' | 'stopping' | null>(null);
  authMessage = $state<{ key: MessageKey; detail?: string } | null>(null);
  messages = $state<Message[]>([]);
  notice = $state<string | null>(null);

  #transport: Transport | null = null;
  #token: string | null = null;
  #unsubscribe: (() => void) | null = null;
  #nextMessage = 1;
  #noticeTimer: ReturnType<typeof setTimeout> | undefined;

  async init(): Promise<void> {
    const fromHash = takeTokenFromHash();
    if (fromHash) writeToken(fromHash);
    this.#token = readToken();

    const transport = await createTransport(() => this.#token);
    this.#transport = transport;
    this.kind = transport.kind;
    setInterval(() => (this.now = Date.now()), 1000);

    // A `#token=` link opened in an already-loaded tab only changes the fragment.
    window.addEventListener('hashchange', () => {
      const token = takeTokenFromHash();
      if (token && this.kind === 'http') {
        void this.signIn(token).then((err) => {
          if (err) this.authMessage = err;
        });
      }
    });

    if (transport.kind === 'http' && !this.#token) {
      this.phase = 'auth';
      return;
    }
    this.phase = 'app';
    this.#connect();
  }

  #connect(): void {
    this.#unsubscribe?.();
    const transport = this.#transport;
    if (!transport) return;
    this.#unsubscribe = transport.subscribe(
      (msg) => this.#onMessage(msg),
      (status) => {
        this.connection = status;
        if (status.state === 'unauthorized') this.signOut('auth.expired');
      },
    );
  }

  #onMessage(msg: StreamMessage): void {
    const now = Date.now();
    this.now = now;
    this.ui = reduce(this.ui, msg, now);
    if (msg.type === 'notice') {
      if (msg.level === 'error') this.error(msg.message);
      else this.flash(msg.message);
    }
  }

  /** Shows `text` in the status bar for a few seconds. */
  flash(text: string): void {
    clearTimeout(this.#noticeTimer);
    this.notice = text;
    this.#noticeTimer = setTimeout(() => (this.notice = null), NOTICE_MS);
  }

  /** Adds an error to the message area (kept until dismissed). */
  error(text: string): void {
    this.messages = [...this.messages, { id: this.#nextMessage++, text }].slice(-20);
  }

  dismiss(id?: number): void {
    this.messages = id === undefined ? [] : this.messages.filter((m) => m.id !== id);
  }

  /** Validates a token against the server, then stores it and goes live. */
  async signIn(token: string): Promise<{ key: MessageKey; detail?: string } | null> {
    const transport = this.#transport;
    const candidate = token.trim();
    if (!transport) return null;
    if (!candidate) return { key: 'auth.required' };
    const previous = this.#token;
    this.#token = candidate;
    try {
      await transport.getState();
    } catch (err) {
      this.#token = previous;
      const e = ApiError.from(err);
      if (e.throttled) return { key: 'auth.throttled' };
      if (e.unauthorized) return { key: 'auth.rejected' };
      return { key: 'auth.unreachable', detail: e.message };
    }
    writeToken(candidate);
    this.authMessage = null;
    this.ui = initialState();
    this.phase = 'app';
    this.#connect();
    return null;
  }

  signOut(reason?: MessageKey): void {
    this.#unsubscribe?.();
    this.#unsubscribe = null;
    this.#token = null;
    writeToken(null);
    this.ui = initialState();
    this.messages = [];
    this.notice = null;
    this.connection = { state: 'closed' };
    this.authMessage = reason ? { key: reason } : null;
    if (this.kind === 'http') this.phase = 'auth';
  }

  retryNow(): void {
    this.#connect();
  }

  /** Normalises an error and signs out on 401. */
  #fail(err: unknown): ApiError {
    const e = ApiError.from(err);
    if (e.unauthorized && this.kind === 'http') this.signOut('auth.expired');
    return e;
  }

  async toggleSeeding(): Promise<void> {
    const transport = this.#transport;
    if (!transport || this.busy) return;
    const starting = !this.ui.seeding;
    this.busy = starting ? 'starting' : 'stopping';
    try {
      await (starting ? transport.startSeeding() : transport.stopSeeding());
    } catch (err) {
      const message = this.#fail(err).message;
      this.error(t(starting ? 'error.startFailed' : 'error.stopFailed', { message }));
    } finally {
      this.busy = null;
    }
  }

  /** Throws `ApiError` so the settings form can show server errors inline. */
  async saveConfig(config: Config): Promise<Config> {
    if (!this.#transport) throw new ApiError('network', 'Not connected');
    try {
      const applied = await this.#transport.updateConfig(config);
      this.ui = { ...this.ui, config: applied };
      return applied;
    } catch (err) {
      throw this.#fail(err);
    }
  }

  async addFiles(files: File[]): Promise<void> {
    const transport = this.#transport;
    if (!transport || files.length === 0) return;
    const accepted = files.filter(isTorrentFile);
    for (const f of files) if (!isTorrentFile(f)) this.error(t('add.notTorrent', { name: f.name }));
    if (accepted.length === 0) return;
    const results = await transport.addTorrents(accepted);
    let added = 0;
    for (const r of results) {
      if (r.ok) {
        // The reply shows the torrent as it was when added: it must not replace a row the
        // stream has brought up to date since (the other files were still being sent).
        if (!this.ui.torrents.some((t) => t.infoHash === r.torrent.infoHash)) {
          this.#onMessage({ type: 'torrentAdded', torrent: r.torrent });
        }
        added++;
      } else {
        if (r.error.unauthorized) {
          this.#fail(r.error);
          return;
        }
        this.error(t('add.failed', { name: r.name, message: r.error.message }));
      }
    }
    if (added > 0) this.flash(tn('add.done', added));
  }

  /** Removes the torrents one by one; returns the info hashes actually removed. */
  async remove(torrents: { infoHash: string; name: string }[]): Promise<string[]> {
    const transport = this.#transport;
    if (!transport) return [];
    const removed: string[] = [];
    for (const { infoHash, name } of torrents) {
      try {
        await transport.removeTorrent(infoHash);
        this.#onMessage({ type: 'torrentRemoved', infoHash, name, reason: 'deleted' });
        removed.push(infoHash);
      } catch (err) {
        const e = this.#fail(err);
        if (e.unauthorized) break;
        this.error(t('remove.failed', { name, message: e.message }));
      }
    }
    if (removed.length > 0) this.flash(tn('remove.done', removed.length));
    return removed;
  }

  /** Pauses or resumes the torrents one by one (the engine's events update the list). */
  async setPaused(torrents: { infoHash: string; name: string }[], paused: boolean): Promise<void> {
    const transport = this.#transport;
    if (!transport) return;
    for (const { infoHash, name } of torrents) {
      try {
        await transport.setTorrentPaused(infoHash, paused);
      } catch (err) {
        const e = this.#fail(err);
        if (e.unauthorized) break;
        this.error(t(paused ? 'pause.failed' : 'resume.failed', { name, message: e.message }));
      }
    }
  }

  /** The torrent's announce log, newest first; throws `ApiError` so the dialog can show it. */
  async announces(infoHash: string): Promise<AnnounceRecord[]> {
    if (!this.#transport) throw new ApiError('network', 'Not connected');
    try {
      return await this.#transport.announces(infoHash);
    } catch (err) {
      throw this.#fail(err);
    }
  }
}

export const app = new AppStore();
