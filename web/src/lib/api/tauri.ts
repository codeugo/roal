import { addEach, ApiError } from './transport';
import type { AddTorrentResult, ConnectionStatus, NativeDropHandlers, Transport } from './transport';
import type { AppInfo, Config, MirageEvent, Snapshot, StreamMessage, Torrent } from './types';

type Invoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

let invokePromise: Promise<Invoke> | null = null;

/** `@tauri-apps/api` is imported lazily: this module is only ever loaded inside the desktop app. */
function getInvoke(): Promise<Invoke> {
  invokePromise ??= import('@tauri-apps/api/core').then((m) => m.invoke as Invoke);
  return invokePromise;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const invoke = await getInvoke();
  try {
    return await invoke<T>(cmd, args);
  } catch (err) {
    // Commands reject with `{code, message}` (same codes as HTTP).
    throw ApiError.from(err);
  }
}

/** Tauri v2 IPC transport, used by the desktop app. Same JSON payloads as HTTP. */
export class TauriTransport implements Transport {
  readonly kind = 'tauri' as const;

  getState(): Promise<Snapshot> {
    return call<Snapshot>('get_state');
  }

  startSeeding(): Promise<void> {
    return call<void>('start_seeding');
  }

  stopSeeding(): Promise<void> {
    return call<void>('stop_seeding');
  }

  updateConfig(config: Config): Promise<Config> {
    return call<Config>('update_config', { config });
  }

  addTorrents(files: File[]): Promise<AddTorrentResult[]> {
    return addEach(files, async (file) => {
      const bytes = Array.from(new Uint8Array(await file.arrayBuffer()));
      const added = await call<Torrent[]>('add_torrents', { files: [{ name: file.name, bytes }] });
      const first = added[0];
      if (!first) throw new ApiError('invalid_torrent', 'The file was not accepted');
      return first;
    });
  }

  addTorrentPaths(paths: string[]): Promise<Torrent[]> {
    return call<Torrent[]>('add_torrent_paths', { paths });
  }

  removeTorrent(infoHash: string): Promise<void> {
    return call<void>('remove_torrent', { infoHash });
  }

  openDataDir(): Promise<void> {
    return call<void>('open_data_dir');
  }

  getAppInfo(): Promise<AppInfo> {
    return call<AppInfo>('get_app_info');
  }

  async listenNativeDrop(handlers: NativeDropHandlers): Promise<() => void> {
    const { getCurrentWebview } = await import('@tauri-apps/api/webview');
    return getCurrentWebview().onDragDropEvent(({ payload }) => {
      switch (payload.type) {
        case 'enter':
        case 'over':
          handlers.onHover(true);
          break;
        case 'leave':
          handlers.onHover(false);
          break;
        case 'drop':
          handlers.onHover(false);
          handlers.onDrop(payload.paths);
          break;
      }
    });
  }

  /**
   * There is no snapshot frame over IPC: we start listening first, buffer events while
   * `get_state` is in flight, emit the state as a synthetic `snapshot`, then replay the buffer.
   * The reducer is idempotent for replayed events, so an event already reflected in the
   * snapshot is harmless.
   */
  subscribe(
    onMessage: (msg: StreamMessage) => void,
    onStatus: (status: ConnectionStatus) => void,
  ): () => void {
    let closed = false;
    let unlisten: (() => void) | null = null;
    let buffer: MirageEvent[] | null = [];

    onStatus({ state: 'connecting' });

    const run = async () => {
      const { listen } = await import('@tauri-apps/api/event');
      const stop = await listen<MirageEvent>('mirage://event', ({ payload }) => {
        if (closed) return;
        if (buffer) buffer.push(payload);
        else onMessage(payload);
      });
      if (closed) {
        stop();
        return;
      }
      unlisten = stop;
      const snapshot = await this.getState();
      if (closed) return;
      onMessage({ type: 'snapshot', snapshot });
      const pending = buffer ?? [];
      buffer = null;
      for (const ev of pending) onMessage(ev);
      onStatus({ state: 'open' });
    };

    let attempt = 0;
    const start = () => {
      run().catch(() => {
        if (closed) return;
        unlisten?.();
        unlisten = null;
        buffer = [];
        attempt += 1;
        const delay = Math.min(10_000, 500 * 2 ** (attempt - 1));
        onStatus({ state: 'reconnecting', attempt, retryAt: Date.now() + delay });
        setTimeout(start, delay);
      });
    };
    start();

    return () => {
      closed = true;
      unlisten?.();
      unlisten = null;
      onStatus({ state: 'closed' });
    };
  }
}
