import type {
  AnnounceRecord,
  ApiErrorBody,
  Config,
  ErrorCode,
  Snapshot,
  StreamMessage,
  Torrent,
} from './types';

export type TransportKind = 'http' | 'mock';

/** `unauthorized` (401 / close 4401) is final; a throttled close 4429 is a `reconnecting`. */
export type ConnectionState = 'connecting' | 'open' | 'reconnecting' | 'unauthorized' | 'closed';

export interface ConnectionStatus {
  state: ConnectionState;
  /** Epoch ms. */
  retryAt?: number;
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

  /** Too many wrong tokens (429): not a reason to sign out, the right token is always accepted. */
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

export interface Transport {
  readonly kind: TransportKind;

  getState(): Promise<Snapshot>;
  startSeeding(): Promise<void>;
  stopSeeding(): Promise<void>;
  updateConfig(config: Config): Promise<Config>;
  /** One request per file, so each file gets its own outcome; results in input order. */
  addTorrents(files: File[]): Promise<AddTorrentResult[]>;
  removeTorrent(infoHash: string): Promise<void>;
  setTorrentPaused(infoHash: string, paused: boolean): Promise<void>;
  /** Newest first. */
  announces(infoHash: string): Promise<AnnounceRecord[]>;

  /** The first message is a `snapshot`; another follows every reconnection or dropped event. */
  subscribe(
    onMessage: (msg: StreamMessage) => void,
    onStatus: (status: ConnectionStatus) => void,
  ): () => void;
}

export type AddTorrentResult =
  { name: string; ok: true; torrent: Torrent } | { name: string; ok: false; error: ApiError };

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

export const TOKEN_STORAGE_KEY = 'roal.token';
