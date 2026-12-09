import {
  ApiError,
  createTransport,
  TOKEN_STORAGE_KEY,
  type AppInfo,
  type Config,
  type ConnectionStatus,
  type StreamMessage,
  type Transport,
  type TransportKind,
} from '../api';
import { t, type MessageKey } from '../i18n/index.svelte';
import { prefs } from '../prefs.svelte';
import { toasts } from '../toasts.svelte';
import { initialState, reduce, type UiState } from './reducer';

export type Phase = 'init' | 'auth' | 'app';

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

/** `#token=...` in the URL fragment (first load only), stripped from the address bar. */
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
  /** Shared clock driving countdowns and interpolated counters. */
  now = $state(Date.now());
  busy = $state<'starting' | 'stopping' | null>(null);
  authMessage = $state<{ key: MessageKey; detail?: string } | null>(null);
  appInfo = $state<AppInfo | null>(null);

  #transport: Transport | null = null;
  #token: string | null = null;
  #unsubscribe: (() => void) | null = null;

  get transport(): Transport | null {
    return this.#transport;
  }

  async init(): Promise<void> {
    const fromHash = takeTokenFromHash();
    if (fromHash) writeToken(fromHash);
    this.#token = readToken();

    const transport = await createTransport(() => this.#token);
    this.#transport = transport;
    this.kind = transport.kind;
    this.#startClock();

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
    this.#wireDesktop(transport);
    if (transport.getAppInfo) {
      transport
        .getAppInfo()
        .then((info) => (this.appInfo = info))
        .catch(() => {});
    }
  }

  /** Desktop shell niceties: the native title bar follows the theme, Ctrl/Cmd+Q quits. */
  #wireDesktop(transport: Transport): void {
    if (transport.setWindowTheme) {
      const setWindowTheme = transport.setWindowTheme.bind(transport);
      $effect.root(() => {
        $effect(() => {
          const theme = prefs.theme;
          setWindowTheme(theme === 'system' ? null : theme).catch(() => {});
        });
      });
    }
    if (transport.quit) {
      const quit = transport.quit.bind(transport);
      window.addEventListener('keydown', (e) => {
        if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'q') {
          e.preventDefault();
          quit().catch(() => {});
        }
      });
    }
  }

  #startClock(): void {
    $effect.root(() => {
      $effect(() => {
        // Smooth ticking while bytes flow, 1 Hz otherwise (countdowns) or with reduced motion.
        const period = this.ui.seeding && !prefs.reducedMotion ? 250 : 1000;
        const id = setInterval(() => (this.now = Date.now()), period);
        return () => clearInterval(id);
      });
    });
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
    if (msg.type === 'notice' && msg.level !== 'info') toasts.push(msg.level, msg.message);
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
    this.connection = { state: 'closed' };
    this.authMessage = reason ? { key: reason } : null;
    if (this.kind === 'http') this.phase = 'auth';
  }

  retryNow(): void {
    this.#connect();
  }

  /** Normalises an error, signs out on 401, and returns it for display. */
  #fail(err: unknown): ApiError {
    const e = ApiError.from(err);
    if (e.unauthorized && this.kind === 'http') this.signOut('auth.expired');
    return e;
  }

  async start(): Promise<void> {
    if (!this.#transport || this.busy) return;
    this.busy = 'starting';
    try {
      await this.#transport.startSeeding();
    } catch (err) {
      toasts.push('error', t('error.startFailed', { message: this.#fail(err).message }));
    } finally {
      this.busy = null;
    }
  }

  async stop(): Promise<void> {
    if (!this.#transport || this.busy) return;
    this.busy = 'stopping';
    try {
      await this.#transport.stopSeeding();
    } catch (err) {
      toasts.push('error', t('error.stopFailed', { message: this.#fail(err).message }));
    } finally {
      this.busy = null;
    }
  }

  toggleSeeding(): Promise<void> {
    return this.ui.seeding ? this.stop() : this.start();
  }

  /** Stop + start, to apply a pending client / proxy change. */
  async restart(): Promise<void> {
    await this.stop();
    await this.start();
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
    for (const f of files)
      if (!isTorrentFile(f)) toasts.push('warning', t('add.notTorrent', { name: f.name }));
    if (accepted.length === 0) return;
    const results = await transport.addTorrents(accepted);
    for (const r of results) {
      if (r.ok) {
        this.#onMessage({ type: 'torrentAdded', torrent: r.torrent });
        toasts.push('success', t('add.added', { name: r.torrent.name }));
      } else {
        if (r.error.unauthorized) {
          this.#fail(r.error);
          return;
        }
        toasts.push('error', t('add.failed', { name: r.name, message: r.error.message }));
      }
    }
  }

  async addPaths(paths: string[]): Promise<void> {
    const transport = this.#transport;
    if (!transport?.addTorrentPaths || paths.length === 0) return;
    const torrentPaths = paths.filter((p) => /\.torrent$/i.test(p));
    for (const p of paths) {
      if (!/\.torrent$/i.test(p))
        toasts.push('warning', t('add.notTorrent', { name: p.split(/[\\/]/).pop() ?? p }));
    }
    // One call per path so that every file gets its own outcome.
    for (const path of torrentPaths) {
      const name = path.split(/[\\/]/).pop() ?? path;
      try {
        const added = await transport.addTorrentPaths([path]);
        for (const torrent of added) {
          this.#onMessage({ type: 'torrentAdded', torrent });
          toasts.push('success', t('add.added', { name: torrent.name }));
        }
      } catch (err) {
        toasts.push('error', t('add.failed', { name, message: this.#fail(err).message }));
      }
    }
  }

  async remove(infoHash: string, name: string): Promise<boolean> {
    if (!this.#transport) return false;
    try {
      await this.#transport.removeTorrent(infoHash);
      this.#onMessage({ type: 'torrentRemoved', infoHash, name, reason: 'deleted' });
      toasts.push('info', t('remove.done', { name }));
      return true;
    } catch (err) {
      toasts.push('error', t('remove.failed', { name, message: this.#fail(err).message }));
      return false;
    }
  }

  clearActivity(): void {
    this.ui = { ...this.ui, activity: [] };
  }

  async openDataDir(): Promise<void> {
    try {
      await this.#transport?.openDataDir?.();
    } catch (err) {
      toasts.push('error', t('error.generic', { message: this.#fail(err).message }));
    }
  }
}

export const app = new AppStore();
