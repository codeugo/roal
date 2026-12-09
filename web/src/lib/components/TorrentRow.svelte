<script lang="ts">
  import type { TorrentEntry } from '../state/reducer';
  import { torrentUploadedAt } from '../state/reducer';
  import { torrentStatus } from '../state/torrents';
  import {
    formatBytes,
    formatCountdown,
    formatNumber,
    formatRatio,
    formatRelative,
    formatSpeed,
    parseTime,
  } from '../format';
  import { i18n, t, tn } from '../i18n/index.svelte';
  import Icon from './Icon.svelte';

  interface Props {
    torrent: TorrentEntry;
    seeding: boolean;
    now: number;
    rowIndex: number;
    onRemove: (t: TorrentEntry) => void;
  }

  let { torrent, seeding, now, rowIndex, onRemove }: Props = $props();

  const status = $derived(torrentStatus(torrent, seeding));
  const tone = $derived(
    status === 'failing' ? 'danger' : status === 'active' ? 'ok' : status === 'queued' ? 'info' : '',
  );
  const uploaded = $derived(torrentUploadedAt(torrent, now));
  const locale = $derived(i18n.locale);
  const error = $derived(status === 'failing' ? (torrent.lastAnnounce?.error ?? null) : null);
  const lastAt = $derived(parseTime(torrent.lastAnnounce?.at));
  const nextAt = $derived(parseTime(torrent.nextAnnounceAt));
  const next = $derived(
    nextAt === null ? '—' : nextAt - now > 0 ? formatCountdown((nextAt - now) / 1000) : t('list.announcing'),
  );
</script>

<div class="row {status}" role="row" aria-rowindex={rowIndex}>
  <div class="cell name" role="cell">
    <span class="dot {status}" aria-hidden="true"></span>
    <div class="name-text">
      <span class="title" title={torrent.name}>{torrent.name}</span>
      <span class="subline">
        {#if error}
          <span class="err" title={error}>
            <Icon name="alertCircle" size={12} /><span class="ellipsis">{error}</span>
          </span>
        {:else}
          <span class="tracker" title={torrent.tracker ?? ''}>
            <Icon name="globe" size={12} /><span class="ellipsis">
              {torrent.tracker ?? t('list.unknownTracker')}
            </span>
          </span>
        {/if}
        <span class="sub-size num">· {formatBytes(torrent.size, locale)}</span>
      </span>
    </div>
  </div>

  <div class="cell status" role="cell">
    <span class="pill {tone}">
      {t(`status.${status}`)}{#if torrent.consecutiveFailures > 1}<span class="fails num">
          ×{torrent.consecutiveFailures}
        </span>{/if}
    </span>
    {#if torrent.consecutiveFailures > 0}
      <span class="sr-only">{tn('list.failures', torrent.consecutiveFailures)}</span>
    {/if}
  </div>

  <div class="cell size num" role="cell">{formatBytes(torrent.size, locale)}</div>

  <!-- display: contents on wide screens; a flex line on phones. -->
  <div class="metrics">
    <div class="cell speed num" role="cell" class:zero={torrent.speed === 0}>
      <span class="m-icon"><Icon name="arrowUp" size={13} /></span>
      {torrent.speed > 0 ? formatSpeed(torrent.speed, locale) : '—'}
    </div>

    <div class="cell uploaded num" role="cell">
      <span class="m-icon"><Icon name="cloudUp" size={13} /></span>
      <span>{formatBytes(uploaded, locale)}</span>
      <span class="inline-ratio">({formatRatio(uploaded, torrent.size, locale)})</span>
    </div>

    <div class="cell ratio num" role="cell">{formatRatio(uploaded, torrent.size, locale)}</div>

    <div class="cell peers num" role="cell">
      <span class="m-icon"><Icon name="users" size={13} /></span>
      {#if torrent.seeders === null && torrent.leechers === null}
        <span class="muted">—</span>
      {:else}
        <span title={t('list.seeders', { count: torrent.seeders ?? 0 })}>
          {formatNumber(torrent.seeders ?? 0, locale)}
        </span>
        <span class="sep">/</span>
        <span
          title={t('list.leechers', { count: torrent.leechers ?? 0 })}
          class:no-leech={torrent.leechers === 0}
        >
          {formatNumber(torrent.leechers ?? 0, locale)}
        </span>
      {/if}
    </div>

    <div class="cell last" role="cell">
      {#if lastAt !== null && torrent.lastAnnounce}
        <span class="last-time">{formatRelative(lastAt, now, locale)}</span>
        <span class="last-event" class:bad={!torrent.lastAnnounce.ok}>
          {t(`event.${torrent.lastAnnounce.event}`)}
        </span>
      {:else}
        <span class="muted">{t('list.never')}</span>
      {/if}
    </div>

    <div class="cell next num" role="cell" class:muted={nextAt === null}>
      <span class="m-icon"><Icon name="clock" size={13} /></span>
      {next}
    </div>
  </div>

  <div class="cell actions" role="cell">
    <button
      class="icon-btn sm remove"
      type="button"
      aria-label={t('list.remove', { name: torrent.name })}
      title={t('list.remove', { name: torrent.name })}
      onclick={() => onRemove(torrent)}
    >
      <Icon name="trash" size={15} />
    </button>
  </div>
</div>

<style>
  /* Column template and row height come from TorrentList (--cols, --row-h). */
  .row {
    display: grid;
    grid-template-columns: var(--cols);
    align-items: center;
    column-gap: var(--col-gap);
    height: var(--row-h);
    padding: 0 var(--space-4);
    border-bottom: 1px solid var(--line);
    transition: background var(--dur) var(--ease);
  }

  .row:hover {
    background: color-mix(in srgb, var(--surface-2) 70%, transparent);
  }

  .row:focus-within {
    background: var(--surface-2);
  }

  .cell {
    min-width: 0;
    font-size: var(--fs-sm);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .num {
    text-align: right;
  }

  .muted,
  .zero {
    color: var(--faint);
  }

  .name {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex-shrink: 0;
    background: var(--faint);
  }

  .dot.active {
    background: var(--ok);
    box-shadow: 0 0 0 3px var(--ok-soft);
  }

  .dot.queued {
    background: var(--info);
    opacity: 0.8;
  }

  .dot.failing {
    background: var(--danger);
    box-shadow: 0 0 0 3px var(--danger-soft);
  }

  .name-text {
    display: grid;
    min-width: 0;
    gap: 2px;
  }

  .title {
    font-size: var(--fs-md);
    font-weight: 550;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .subline {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-size: var(--fs-xs);
    color: var(--muted);
  }

  .tracker,
  .err {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .err {
    color: var(--danger);
    font-weight: 550;
  }

  .ellipsis {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .sub-size {
    display: none;
    flex-shrink: 0;
    color: var(--faint);
  }

  .status .pill .fails {
    margin-left: 4px;
    opacity: 0.8;
  }

  .speed {
    font-weight: 600;
  }

  .uploaded .inline-ratio {
    display: none;
    margin-left: 4px;
    color: var(--faint);
  }

  .peers .sep {
    margin: 0 3px;
    color: var(--faint);
  }

  .peers .no-leech {
    color: var(--warn);
  }

  .last {
    display: grid;
    padding-left: 14px;
    line-height: 1.25;
  }

  .last-time {
    color: var(--text);
  }

  .last-event {
    font-size: var(--fs-xs);
    color: var(--faint);
  }

  .last-event.bad {
    color: var(--danger);
  }

  .next {
    color: var(--muted);
  }

  .m-icon {
    display: none;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    overflow: visible;
  }

  .remove {
    opacity: 0.55;
  }

  .row:hover .remove,
  .remove:focus-visible {
    opacity: 1;
  }

  .remove:hover {
    color: var(--danger) !important;
    background: var(--danger-soft) !important;
  }

  @media (max-width: 1239px) {
    .size,
    .last {
      display: none;
    }

    .ellipsis {
      min-width: 0;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    .sub-size {
      display: inline;
    }
  }

  @media (max-width: 999px) {
    .status,
    .ratio {
      display: none;
    }

    .uploaded .inline-ratio {
      display: inline;
    }
  }

  .metrics {
    display: contents;
  }

  /* Phone: each row becomes a compact two-line card. */
  @media (max-width: 759px) {
    .row {
      grid-template-columns: minmax(0, 1fr) auto auto;
      grid-template-areas:
        'name status actions'
        'metrics metrics metrics';
      row-gap: 10px;
      column-gap: 8px;
      align-content: center;
      padding: 0 var(--space-3) 0 var(--space-4);
    }

    .name {
      grid-area: name;
    }

    .status {
      grid-area: status;
      display: block;
    }

    .actions {
      grid-area: actions;
    }

    .metrics {
      grid-area: metrics;
      display: flex;
      align-items: center;
      gap: 14px;
      min-width: 0;
      padding-left: 20px;
      padding-right: 6px;
    }

    .speed,
    .uploaded,
    .peers,
    .next {
      display: flex;
      align-items: center;
      gap: 4px;
      min-width: 0;
      flex-shrink: 0;
      text-align: left;
      font-size: var(--fs-xs);
    }

    .uploaded {
      flex-shrink: 1;
    }

    .uploaded .inline-ratio {
      margin-left: 0;
      min-width: 0;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .next {
      margin-left: auto;
    }

    .m-icon {
      display: inline-flex;
      color: var(--faint);
    }

    .remove {
      opacity: 0.8;
    }
  }

  @media (max-width: 480px) {
    .uploaded .inline-ratio {
      display: none;
    }
  }
</style>
