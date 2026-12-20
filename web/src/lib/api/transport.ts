import type { AnnounceRecord, Config, ErrorCode, Snapshot, StreamMessage, Torrent } from './types';

export type TransportKind = 'http' | 'mock';

/** `unauthorized` (401 / close 4401 or 4429) is final. */
export type ConnectionState = 'connecting' | 'open' | 'reconnecting' | 'unauthorized' | 'closed';

export interface ConnectionStatus {
  state: ConnectionState;
  /** Epoch ms. */
  retryAt?: number;
  attempt?: number;
}

export class ApiError extends Error {
  readonly code: ErrorCode;
  readonly status: number | undefined;

  constructor(code: ErrorCode, message: string, status?: number) {
    super(message);
    this.name = 'ApiError';
    this.code = code;
    this.status = status;
  }

  static from(err: unknown): ApiError {
    if (err instanceof ApiError) return err;
    return new ApiError('network', err instanceof Error ? err.message : String(err));
  }

  get unauthorized(): boolean {
    return this.status === 401;
  }

  /** Too many wrong tokens from this address. */
  get throttled(): boolean {
    return this.status === 429;
  }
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
