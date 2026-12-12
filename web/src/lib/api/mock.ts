// Development-only simulated backend (`?mock` or VITE_MOCK=1). Never shipped in production
// builds: `createTransport` only imports it behind a statically-dead branch.

import { addEach, ApiError } from './transport';
import type { AddTorrentResult, ConnectionStatus, Transport } from './transport';
import type {
  AnnounceEvent,
  AnnounceRecord,
  Config,
  RoalEvent,
  Snapshot,
  StreamMessage,
  Torrent,
} from './types';

const GB = 1024 ** 3;
const MB = 1024 ** 2;
/** Announces report the upload in whole blocks, like the engine. */
const BLOCK = 16 * 1024;
/** Announces kept per torrent, like the engine. */
const LOG_LEN = 50;

const SEED: [string, number, string | null][] = [
  ['ubuntu-24.04.3-desktop-amd64.iso', 6.1 * GB, 'torrent.ubuntu.com'],
  ['debian-13.2.0-amd64-DVD-1.iso', 3.9 * GB, 'bttracker.debian.org'],
  ['Fedora-Workstation-Live-x86_64-43', 2.3 * GB, 'torrent.fedoraproject.org'],
  ['Tears.of.Steel.2012.1080p.mkv', 1.1 * GB, 'flaky-tracker.example.net'],
  ['archlinux-2026.12.01-x86_64.iso', 1.3 * GB, 'tracker.archlinux.org'],
  ['linuxmint-22.2-cinnamon-64bit.iso', 2.9 * GB, 'tracker.linuxmint.com'],
  ['Big.Buck.Bunny.2008.2160p.60fps.mkv', 845 * MB, 'tracker.opentracker.example'],
  ['Sintel.2010.4K.UHD.mkv', 3.6 * GB, 'tracker.opentracker.example'],
  ['enwiki-20261201-pages-articles-multistream.xml.bz2', 23.4 * GB, 'academictorrents.example.com'],
  ['kali-linux-2026.4-installer-amd64.iso', 4.2 * GB, 'tracker.kali.example'],
  ['proxmox-ve_9.1-1.iso', 1.6 * GB, null],
  ['Cosmos.Laundromat.2015.1080p.webm', 640 * MB, 'tracker.opentracker.example'],
];

const CLIENTS = [
  'bittorrent-7.10.1_43917.client',
  'bittorrent-7.10.3_44359.client',
  'bittorrent-7.10.3_44429.client',
  'deluge-1.3.15.client',
  'deluge-2.0.3.client',
  'deluge-2.1.1.client',
  'leap-2.6.0.1.client',
  'qbittorrent-3.3.16.client',
  'qbittorrent-4.1.9.client',
  'qbittorrent-4.2.5.client',
  'qbittorrent-4.3.9.client',
  'qbittorrent-4.4.5.client',
  'qbittorrent-4.5.5.client',
  'qbittorrent-4.6.7.client',
  'qbittorrent-5.0.0.client',
  'qbittorrent-5.0.5.client',
  'qbittorrent-5.1.4.client',
  'qbittorrent-5.2.4.client',
  'qbittorrent-5.3.0.client',
  'rtorrent-0.9.6_0.13.6.client',
  'transmission-2.94.client',
  'transmission-3.00.client',
  'utorrent-3.2.2_28500.client',
  'utorrent-3.5.0_43916.client',
  'utorrent-3.5.4_44498.client',
  'vuze-5.7.5.0.client',
];

function userAgentOf(file: string): string {
  const m = /^([a-z]+)-(\d+(?:\.\d+)*)/.exec(file);
  const family = m?.[1] ?? 'client';
  const version = m?.[2] ?? '1.0';
  const names: Record<string, string> = {
    qbittorrent: 'qBittorrent',
    transmission: 'Transmission',
    deluge: 'Deluge',
    utorrent: 'uTorrent',
    bittorrent: 'BitTorrent',
    vuze: 'Azureus',
    rtorrent: 'rtorrent',
    leap: 'Leap',
  };
  return `${names[family] ?? family}/${version}`;
}

function hex40(seed: number): string {
  let h = '';
  let x = seed * 2654435761;
  while (h.length < 40) {
    x = (x * 1103515245 + 12345) >>> 0;
    h += x.toString(16).padStart(8, '0');
  }
  return h.slice(0, 40);
}

const rand = (min: number, max: number) => min + Math.random() * (max - min);
const randInt = (min: number, max: number) => Math.floor(rand(min, max + 1));
const iso = (ms: number) => new Date(ms).toISOString();
const delay = (ms = randInt(120, 380)) => new Promise((r) => setTimeout(r, ms));

export class MockTransport implements Transport {
  readonly kind = 'mock' as const;

  #seeding = false;
  #restartRequired = false;
  #config: Config = {
    minUploadRate: 30,
    maxUploadRate: 160,
    simultaneousSeed: 5,
    client: 'qbittorrent-5.0.0.client',
    keepTorrentWithZeroLeechers: true,
    uploadRatioTarget: -1,
    proxy: null,
  };
  #activeClient = this.#config.client;
  /** Global upload budget (bytes/s), drawn in [minUploadRate, maxUploadRate] like the engine. */
  #budget = 0;
  #ticksUntilRedraw = 0;
  #torrents: Torrent[] = [];
  /** Announce log of each torrent, newest first. */
  #logs = new Map<string, AnnounceRecord[]>();
  #listeners = new Set<(msg: StreamMessage) => void>();
  #timers: ReturnType<typeof setInterval>[] = [];
  #seq: number;

  /** `count` > 12 adds synthetic torrents (e.g. `?mock=600` to check large-list performance). */
  constructor(count = SEED.length) {
    const now = Date.now();
    const seed: [string, number, string | null][] = [...SEED];
    for (let i = seed.length; i < count; i++) {
      const [name, size, tracker] = SEED[i % SEED.length]!;
      seed.push([`part-${String(i).padStart(4, '0')}-${name}`, size * rand(0.2, 1.5), tracker]);
    }
    this.#seq = seed.length;
    this.#torrents = seed.map(([name, size, tracker], i) => ({
      infoHash: hex40(i + 1),
      name,
      size: Math.round(size),
      active: false,
      // One paused torrent, to show the status.
      paused: i === 10,
      speed: 0,
      uploaded: i < 6 ? Math.round(size * rand(0.05, 1.4)) : 0,
      seeders: i < 9 ? randInt(8, 2400) : null,
      leechers: i < 9 ? (i === 4 ? 0 : randInt(1, 180)) : null,
      tracker,
      interval: i < 9 ? 1800 : null,
      lastAnnounce:
        i < 9 ? { at: iso(now - randInt(60, 1500) * 1000), event: 'none', ok: true, error: null } : null,
      nextAnnounceAt: null,
      consecutiveFailures: 0,
    }));
    this.#doStart(false);
  }

  #emit(msg: StreamMessage): void {
    for (const l of this.#listeners) l(msg);
  }

  #snapshot(): Snapshot {
    return {
      version: '0.1.0-mock',
      seeding: this.#seeding,
      restartRequired: this.#restartRequired,
      client: this.#seeding ? { file: this.#activeClient, userAgent: userAgentOf(this.#activeClient) } : null,
      config: { ...this.#config },
      availableClients: [...CLIENTS],
      globalSpeed: this.#globalSpeed(),
      totalUploaded: this.#torrents.reduce((s, t) => s + t.uploaded, 0),
      torrents: this.#torrents.map((t) => structuredClone(t)),
    };
  }

  /** Like the engine's snapshot: the current global budget, 0 when stopped. */
  #globalSpeed(): number {
    return this.#seeding ? this.#budget : 0;
  }

  /** A new random budget, as the engine draws one at start, on rate changes and every 20 min. */
  #drawBudget(): void {
    const lo = this.#config.minUploadRate * 1000;
    const hi = this.#config.maxUploadRate * 1000;
    this.#budget = Math.floor(rand(lo, hi));
    this.#ticksUntilRedraw = 150; // 5 minutes of 2 s ticks: faster than the engine, for demos
  }

  /** JOAL's peers-aware weight (see `bandwidth.rs`): favours swarms with many leechers. */
  static #weight(t: Torrent): number {
    const seeders = t.seeders ?? 0;
    const leechers = t.leechers ?? 0;
    if (seeders === 0 || leechers === 0) return 0;
    const ratio = leechers / (seeders + leechers);
    return ratio * 100 * ratio * leechers;
  }

  /** Splits the budget across the active torrents by weight, like the engine. */
  #distribute(): void {
    const active = this.#torrents.filter((t) => t.active);
    const total = active.reduce((s, t) => s + MockTransport.#weight(t), 0);
    for (const t of this.#torrents) {
      t.speed = t.active && total > 0 ? Math.floor((this.#budget * MockTransport.#weight(t)) / total) : 0;
    }
  }

  #announce(t: Torrent, event: AnnounceEvent): void {
    const now = Date.now();
    const flaky = t.tracker?.startsWith('flaky') ?? false;
    const ok = flaky ? Math.random() < 0.08 : Math.random() < 0.96;
    let outcome: AnnounceRecord['outcome'];
    if (ok) {
      t.seeders = Math.max(0, (t.seeders ?? randInt(20, 900)) + randInt(-12, 12));
      t.leechers =
        t.leechers === 0 && event !== 'started'
          ? 0
          : Math.max(0, (t.leechers ?? randInt(2, 90)) + randInt(-4, 4));
      t.interval = flaky ? 900 : 1800;
      t.lastAnnounce = { at: iso(now), event, ok: true, error: null };
      t.consecutiveFailures = 0;
      // The tracker counts us among the seeders; the list does not.
      outcome = { status: 'success', interval: t.interval, seeders: t.seeders + 1, leechers: t.leechers };
    } else {
      const error = flaky ? 'Connection timed out after 30 s' : 'Tracker returned HTTP 502 Bad Gateway';
      t.lastAnnounce = { at: iso(now), event, ok: false, error };
      t.consecutiveFailures += 1;
      outcome = { status: 'failure', error };
    }
    this.#log(t.infoHash, {
      at: iso(now),
      event,
      tracker: `https://${t.tracker ?? 'tracker.example'}`,
      uploaded: Math.floor(t.uploaded / BLOCK) * BLOCK,
      durationMs: ok ? randInt(40, 400) : 30_000,
      outcome,
    });
    // Shortened intervals so the demo stays lively.
    t.nextAnnounceAt = t.active ? iso(now + (ok ? randInt(70, 420) : randInt(25, 60)) * 1000) : null;
  }

  /** Adds a record to a torrent's log, dropping the oldest beyond the engine's limit. */
  #log(infoHash: string, record: AnnounceRecord): void {
    this.#logs.set(infoHash, [record, ...(this.#logs.get(infoHash) ?? [])].slice(0, LOG_LEN));
  }

  /** Takes a torrent out of the list, with its log. */
  #forget(t: Torrent): void {
    this.#torrents = this.#torrents.filter((x) => x !== t);
    this.#logs.delete(t.infoHash);
  }

  #activate(t: Torrent): void {
    t.active = true;
    this.#announce(t, 'started');
    if (t.tracker?.startsWith('flaky')) {
      t.consecutiveFailures = 2;
      t.lastAnnounce = {
        at: iso(Date.now()),
        event: 'started',
        ok: false,
        error: 'Connection timed out after 30 s',
      };
    }
  }

  /** Sends the one-shot `stopped` announce and frees the slot. */
  #deactivate(t: Torrent): void {
    this.#announce(t, 'stopped');
    t.active = false;
    t.speed = 0;
    t.nextAnnounceAt = null;
  }

  #fillSlots(emit: boolean): void {
    const active = this.#torrents.filter((t) => t.active).length;
    let free = this.#config.simultaneousSeed - active;
    for (const t of this.#torrents) {
      if (free <= 0) break;
      if (t.active || t.paused) continue;
      this.#activate(t);
      free--;
      if (emit) this.#emit({ type: 'torrentUpdated', torrent: structuredClone(t) });
    }
    // Shrink if the limit was lowered.
    if (free < 0) {
      for (const t of [...this.#torrents].reverse()) {
        if (free >= 0) break;
        if (!t.active) continue;
        this.#deactivate(t);
        free++;
        if (emit) this.#emit({ type: 'torrentUpdated', torrent: structuredClone(t) });
      }
    }
    this.#distribute();
  }

  #doStart(emit: boolean): void {
    if (this.#seeding) return;
    this.#seeding = true;
    this.#restartRequired = false;
    this.#activeClient = this.#config.client;
    this.#drawBudget();
    if (emit) {
      this.#emit({
        type: 'seedingStarted',
        client: { file: this.#activeClient, userAgent: userAgentOf(this.#activeClient) },
      });
    }
    this.#fillSlots(emit);
    this.#timers.push(setInterval(() => this.#tick(), 2000));
  }

  #doStop(): void {
    if (!this.#seeding) return;
    for (const timer of this.#timers) clearInterval(timer);
    this.#timers = [];
    for (const t of this.#torrents) {
      if (!t.active) continue;
      this.#deactivate(t);
      this.#emit({ type: 'torrentUpdated', torrent: structuredClone(t) });
    }
    this.#seeding = false;
    this.#emit({ type: 'seedingStopped' });
  }

  #tick(): void {
    const now = Date.now();
    for (const t of this.#torrents) {
      if (!t.active) continue;
      t.uploaded += t.speed * 2;
      const next = t.nextAnnounceAt ? Date.parse(t.nextAnnounceAt) : Infinity;
      if (now >= next) {
        this.#announce(t, 'none');
        this.#emit({ type: 'torrentUpdated', torrent: structuredClone(t) });
      }
    }
    // Announces changed the swarms; the budget is redrawn now and then.
    this.#ticksUntilRedraw -= 1;
    if (this.#ticksUntilRedraw <= 0) this.#drawBudget();
    this.#distribute();

    // Ratio target and zero-leecher rules.
    for (const t of [...this.#torrents]) {
      if (!t.active) continue;
      const target = this.#config.uploadRatioTarget;
      let reason: 'ratioReached' | 'noLeechers' | null = null;
      if (target >= 0 && t.uploaded >= t.size * target) reason = 'ratioReached';
      else if (!this.#config.keepTorrentWithZeroLeechers && t.leechers === 0) reason = 'noLeechers';
      if (reason) {
        this.#forget(t);
        this.#emit({ type: 'torrentRemoved', infoHash: t.infoHash, name: t.name, reason });
        this.#fillSlots(true);
      }
    }

    if (Math.random() < 0.025) {
      const notices: [RoalEvent & { type: 'notice' }][] = [
        [{ type: 'notice', level: 'info', message: 'Client profiles reloaded: 96 available' }],
        [{ type: 'notice', level: 'warning', message: 'flaky-tracker.example.net is slow to respond' }],
      ];
      const pick = notices[randInt(0, notices.length - 1)];
      if (pick) this.#emit(pick[0]);
    }

    this.#emit({
      type: 'stats',
      globalSpeed: this.#globalSpeed(),
      totalUploaded: this.#torrents.reduce((s, t) => s + t.uploaded, 0),
      torrents: this.#torrents
        .filter((t) => t.active)
        .map((t) => ({ infoHash: t.infoHash, speed: t.speed, uploaded: t.uploaded })),
    });
  }

  async getState(): Promise<Snapshot> {
    await delay();
    return this.#snapshot();
  }

  async startSeeding(): Promise<void> {
    await delay(500);
    this.#doStart(true);
  }

  async stopSeeding(): Promise<void> {
    await delay(500);
    this.#doStop();
  }

  async updateConfig(config: Config): Promise<Config> {
    await delay();
    if (config.minUploadRate < 0 || config.maxUploadRate < config.minUploadRate) {
      throw new ApiError('invalid_config', 'maxUploadRate must be greater or equal to minUploadRate', 400);
    }
    if (config.simultaneousSeed < 1)
      throw new ApiError('invalid_config', 'simultaneousSeed must be greater than 0', 400);
    if (!CLIENTS.includes(config.client))
      throw new ApiError('invalid_config', `Unknown client "${config.client}"`, 400);
    if (config.proxy?.includes('fail.invalid')) {
      throw new ApiError('invalid_config', 'proxy host could not be resolved', 400);
    }
    const restart =
      this.#seeding && (config.client !== this.#activeClient || config.proxy !== this.#config.proxy);
    const ratesChanged =
      config.minUploadRate !== this.#config.minUploadRate ||
      config.maxUploadRate !== this.#config.maxUploadRate;
    this.#config = { ...config };
    if (ratesChanged) this.#drawBudget();
    this.#restartRequired = restart || (this.#restartRequired && this.#seeding);
    this.#emit({ type: 'configChanged', config: { ...config }, restartRequired: this.#restartRequired });
    if (this.#seeding) this.#fillSlots(true);
    return { ...config };
  }

  addTorrents(files: File[]): Promise<AddTorrentResult[]> {
    return addEach(files, async (file) => {
      await delay();
      const head = new Uint8Array(await file.slice(0, 1).arrayBuffer());
      if (file.size < 32 || head[0] !== 0x64 /* 'd' */) {
        throw new ApiError('invalid_torrent', 'not a valid bencoded .torrent file', 400);
      }
      const name = file.name.replace(/\.torrent$/i, '');
      if (this.#torrents.some((t) => t.name === name)) {
        throw new ApiError('conflict', 'this torrent is already present', 409);
      }
      this.#seq += 1;
      const torrent: Torrent = {
        infoHash: hex40(this.#seq),
        name,
        size: randInt(200, 8000) * MB,
        active: false,
        paused: false,
        speed: 0,
        uploaded: 0,
        seeders: null,
        leechers: null,
        tracker: 'tracker.opentracker.example',
        interval: null,
        lastAnnounce: null,
        nextAnnounceAt: null,
        consecutiveFailures: 0,
      };
      this.#torrents.push(torrent);
      if (this.#seeding) this.#fillSlots(true);
      this.#emit({ type: 'torrentAdded', torrent: structuredClone(torrent) });
      return structuredClone(torrent);
    });
  }

  async removeTorrent(infoHash: string): Promise<void> {
    await delay();
    const t = this.#torrents.find((x) => x.infoHash === infoHash);
    if (!t) throw new ApiError('not_found', 'unknown torrent', 404);
    this.#forget(t);
    this.#emit({ type: 'torrentRemoved', infoHash, name: t.name, reason: 'deleted' });
    if (this.#seeding) this.#fillSlots(true);
  }

  async setTorrentPaused(infoHash: string, paused: boolean): Promise<void> {
    await delay();
    const t = this.#torrents.find((x) => x.infoHash === infoHash);
    if (!t) throw new ApiError('not_found', 'unknown torrent', 404);
    if (t.paused === paused) return;
    t.paused = paused;
    if (t.active) this.#deactivate(t);
    this.#emit({ type: 'torrentUpdated', torrent: structuredClone(t) });
    if (this.#seeding) this.#fillSlots(true);
  }

  async announces(infoHash: string): Promise<AnnounceRecord[]> {
    await delay();
    if (!this.#torrents.some((x) => x.infoHash === infoHash)) {
      throw new ApiError('not_found', 'unknown torrent', 404);
    }
    return structuredClone(this.#logs.get(infoHash) ?? []);
  }

  subscribe(
    onMessage: (msg: StreamMessage) => void,
    onStatus: (status: ConnectionStatus) => void,
  ): () => void {
    let live = true;
    onStatus({ state: 'connecting' });
    void delay(400).then(() => {
      if (!live) return;
      this.#listeners.add(onMessage);
      onMessage({ type: 'snapshot', snapshot: this.#snapshot() });
      onStatus({ state: 'open' });
    });
    return () => {
      live = false;
      this.#listeners.delete(onMessage);
      onStatus({ state: 'closed' });
    };
  }
}
