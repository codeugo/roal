import type {
  ApiErrorBody,
  AppInfo,
  Config,
  DesktopSettings,
  ErrorCode,
  Snapshot,
  StreamMessage,
  Torrent,
  WindowTheme,
} from './types';

export type TransportKind = 'http' | 'tauri' | 'mock';

/**
 * - `connecting`: first connection attempt in progress.
 * - `open`: live; a snapshot has been received and events are flowing.
 * - `reconnecting`: the stream dropped, a retry is scheduled (see `retryAt`).
 * - `unauthorized`: the token was rejected (HTTP 401 / WebSocket close 4401). No retry. (Close
 *   code 4429, wrong tokens throttled, is a `reconnecting` with a longer delay, never this.)
 * - `closed`: unsubscribed.
 */
export type ConnectionState = 'connecting' | 'open' | 'reconnecting' | 'unauthorized' | 'closed';

export interface ConnectionStatus {
  state: ConnectionState;
  /** Epoch ms of the next reconnection attempt, when `state === 'reconnecting'`. */
  retryAt?: number;
  /** Consecutive failed attempts. */
  attempt?: number;
}

export class ApiError extends Error {
  readonly code: ErrorCode | string;
  readonly status: number | undefined;

  constructor(code: ErrorCode | string, message: string, status?: number) {
    super(message);
    this.name = 'ApiError';
    this.code = code;
    this.status = status;
  }

  static from(err: unknown): ApiError {
    if (err instanceof ApiError) return err;
    if (isErrorBody(err)) return new ApiError(err.code, err.message);
    if (err instanceof Error) return new ApiError('network', err.message);
    if (typeof err === 'string') return new ApiError('internal', err);
    return new ApiError('internal', 'Unexpected error');
  }

  get unauthorized(): boolean {
    return this.code === 'unauthorized' || this.status === 401;
  }

  /**
   * Too many wrong tokens came from this address (HTTP 429): the server answers "later". Not a
   * reason to sign out: the right token is always accepted.
   */
  get throttled(): boolean {
    return this.code === 'too_many_requests' || this.status === 429;
  }
}

export function isErrorBody(value: unknown): value is ApiErrorBody {
  return (
    typeof value === 'object' &&
    value !== null &&
    typeof (value as ApiErrorBody).code === 'string' &&
    typeof (value as ApiErrorBody).message === 'string'
  );
}

/** Native drag-and-drop of OS files (desktop only: the webview swallows HTML5 file drops). */
export interface NativeDropHandlers {
  onHover(active: boolean): void;
  onDrop(paths: string[]): void;
}

export interface Transport {
  readonly kind: TransportKind;

  getState(): Promise<Snapshot>;
  startSeeding(): Promise<void>;
  stopSeeding(): Promise<void>;
  updateConfig(config: Config): Promise<Config>;
  /**
   * Uploads `.torrent` files. Each file is sent as its own request so that every file gets its
   * own success / error outcome; results are in input order.
   */
  addTorrents(files: File[]): Promise<AddTorrentResult[]>;
  removeTorrent(infoHash: string): Promise<void>;

  /**
   * Opens the event stream. The first message delivered is always a `snapshot`; another one
   * follows after every reconnection or when the server signals that events were dropped.
   * Returns an unsubscribe function.
   */
  subscribe(
    onMessage: (msg: StreamMessage) => void,
    onStatus: (status: ConnectionStatus) => void,
  ): () => void;

  // Optional, desktop-only niceties.
  addTorrentPaths?(paths: string[]): Promise<Torrent[]>;
  openDataDir?(): Promise<void>;
  getAppInfo?(): Promise<AppInfo>;
  listenNativeDrop?(handlers: NativeDropHandlers): Promise<() => void>;
  getDesktopSettings?(): Promise<DesktopSettings>;
  setDesktopSettings?(settings: DesktopSettings): Promise<DesktopSettings>;
  /** Native title bar theme (`null`: follow the OS, which also drives `prefers-color-scheme`). */
  setWindowTheme?(theme: WindowTheme | null): Promise<void>;
  /** Quits the desktop app gracefully (Ctrl/Cmd+Q). */
  quit?(): Promise<void>;
}

export type AddTorrentResult =
  { name: string; ok: true; torrent: Torrent } | { name: string; ok: false; error: ApiError };

/** Runs `addOne` sequentially for every file and collects per-file outcomes. */
export async function addEach(
  files: File[],
  addOne: (file: File) => Promise<Torrent>,
): Promise<AddTorrentResult[]> {
  const results: AddTorrentResult[] = [];
  for (const file of files) {
    try {
      results.push({ name: file.name, ok: true, torrent: await addOne(file) });
    } catch (err) {
      results.push({ name: file.name, ok: false, error: ApiError.from(err) });
    }
  }
  return results;
}

export const TOKEN_STORAGE_KEY = 'mirage.token';
