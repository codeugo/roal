<!--
  Torrent table: sortable columns, status chips, text filter, and window-based virtualisation
  (only rows near the viewport are rendered; rows have a fixed height per breakpoint) so it
  stays smooth with thousands of torrents.
-->
<script lang="ts">
  import { app } from '../state/app.svelte';
  import type { TorrentEntry } from '../state/reducer';
  import {
    DEFAULT_DIR,
    filterTorrents,
    sortTorrents,
    statusCounts,
    type SortKey,
    type SortSpec,
    type StatusFilter,
  } from '../state/torrents';
  import { t, tn, type MessageKey } from '../i18n/index.svelte';
  import Icon from './Icon.svelte';
  import Logo from './Logo.svelte';
  import TorrentRow from './TorrentRow.svelte';

  interface Props {
    onRemove: (t: TorrentEntry) => void;
    onBrowse: () => void;
  }

  let { onRemove, onBrowse }: Props = $props();

  const SORT_STORAGE = 'mirage.sort';
  const OVERSCAN = 8;
  const VIRTUALIZE_ABOVE = 150;

  function loadSort(): SortSpec {
    try {
      const raw = JSON.parse(localStorage.getItem(SORT_STORAGE) ?? 'null') as SortSpec | null;
      if (raw && raw.key in DEFAULT_DIR && (raw.dir === 'asc' || raw.dir === 'desc')) return raw;
    } catch {
      // ignore
    }
    return { key: 'status', dir: 'asc' };
  }

  let sort = $state<SortSpec>(loadSort());
  let query = $state('');
  let statusFilter = $state<StatusFilter>('all');

  const ui = $derived(app.ui);
  const counts = $derived(statusCounts(ui.torrents, ui.seeding));
  const visible = $derived(
    sortTorrents(filterTorrents(ui.torrents, query, statusFilter, ui.seeding), sort, ui.seeding),
  );

  function applySort(spec: SortSpec) {
    sort = spec;
    try {
      localStorage.setItem(SORT_STORAGE, JSON.stringify(sort));
    } catch {
      // ignore
    }
  }

  function setSort(key: SortKey) {
    applySort(
      sort.key === key ? { key, dir: sort.dir === 'asc' ? 'desc' : 'asc' } : { key, dir: DEFAULT_DIR[key] },
    );
  }

  const columns: { key: SortKey | null; label: MessageKey; cls: string; num?: boolean }[] = [
    { key: 'name', label: 'list.col.name', cls: 'name' },
    { key: 'status', label: 'list.col.status', cls: 'status' },
    { key: 'size', label: 'list.col.size', cls: 'size', num: true },
    { key: 'speed', label: 'list.col.speed', cls: 'speed', num: true },
    { key: 'uploaded', label: 'list.col.uploaded', cls: 'uploaded', num: true },
    { key: 'ratio', label: 'list.col.ratio', cls: 'ratio', num: true },
    { key: 'peers', label: 'list.col.peers', cls: 'peers', num: true },
    { key: 'lastAnnounce', label: 'list.col.lastAnnounce', cls: 'last' },
    { key: 'nextAnnounce', label: 'list.col.nextAnnounce', cls: 'next', num: true },
    { key: null, label: 'list.col.actions', cls: 'actions' },
  ];

  const filters: StatusFilter[] = ['all', 'active', 'queued', 'failing'];

  // ---- Virtualisation (window scroll) ----
  let body = $state<HTMLDivElement>();
  let bodyTop = $state(0);
  let viewportH = $state(typeof window === 'undefined' ? 800 : window.innerHeight);
  let compact = $state(false);
  const rowH = $derived(compact ? 92 : 60);

  function measure() {
    if (!body) return;
    bodyTop = body.getBoundingClientRect().top;
    viewportH = window.innerHeight;
  }

  $effect(() => {
    const mq = window.matchMedia('(max-width: 759px)');
    compact = mq.matches;
    const onMq = (e: MediaQueryListEvent) => (compact = e.matches);
    mq.addEventListener('change', onMq);

    let raf = 0;
    const schedule = () => {
      if (raf) return;
      raf = requestAnimationFrame(() => {
        raf = 0;
        measure();
      });
    };
    window.addEventListener('scroll', schedule, { passive: true });
    window.addEventListener('resize', schedule);
    // Content above the list (activity, banners) can change height without scrolling.
    const ro = new ResizeObserver(schedule);
    ro.observe(document.body);
    measure();
    return () => {
      mq.removeEventListener('change', onMq);
      window.removeEventListener('scroll', schedule);
      window.removeEventListener('resize', schedule);
      ro.disconnect();
      if (raf) cancelAnimationFrame(raf);
    };
  });

  // Re-measure when the list length changes (the body may have moved).
  $effect(() => {
    void visible.length;
    measure();
  });

  const range = $derived.by(() => {
    const n = visible.length;
    // Small lists are rendered whole: no blank areas when printing, finding in page, etc.
    if (n <= VIRTUALIZE_ABOVE) return { start: 0, end: n };
    const start = Math.max(0, Math.floor(-bodyTop / rowH) - OVERSCAN);
    const end = Math.min(n, Math.ceil((viewportH - bodyTop) / rowH) + OVERSCAN);
    return { start: Math.min(start, n), end: Math.max(end, Math.min(start, n)) };
  });

  const slice = $derived(visible.slice(range.start, range.end));
</script>

<section class="card list" aria-labelledby="torrents-title" id="torrents">
  <div class="toolbar">
    <div class="title-wrap">
      <h2 id="torrents-title">{t('list.title')}</h2>
      <span class="count num">{tn('list.count', ui.torrents.length)}</span>
    </div>

    <div class="segmented filters" role="group" aria-label={t('list.filter')}>
      {#each filters as f (f)}
        <button type="button" aria-pressed={statusFilter === f} onclick={() => (statusFilter = f)}>
          {t(`list.status.${f}`)}
          <span class="count">{counts[f]}</span>
        </button>
      {/each}
    </div>

    <div class="tools">
      <label class="search">
        <span class="sr-only">{t('list.filter')}</span>
        <Icon name="search" size={15} />
        <input
          class="input"
          type="search"
          placeholder={t('list.filterPlaceholder')}
          bind:value={query}
          autocomplete="off"
          spellcheck="false"
        />
        {#if query}
          <button
            class="icon-btn sm clear"
            type="button"
            aria-label={t('list.clearFilter')}
            onclick={() => (query = '')}
          >
            <Icon name="x" size={14} />
          </button>
        {/if}
      </label>

      <label class="sort-select">
        <span class="sr-only">{t('list.sortBy')}</span>
        <Icon name="sort" size={15} />
        <select
          class="input"
          value={`${sort.key}:${sort.dir}`}
          onchange={(e) => {
            const [key, dir] = e.currentTarget.value.split(':') as [SortKey, 'asc' | 'desc'];
            applySort({ key, dir });
          }}
        >
          {#each columns.filter((c) => c.key) as c (c.key)}
            <option value={`${c.key}:${DEFAULT_DIR[c.key!]}`}>{t(c.label)}</option>
            <option value={`${c.key}:${DEFAULT_DIR[c.key!] === 'asc' ? 'desc' : 'asc'}`}>
              {t(c.label)} ({DEFAULT_DIR[c.key!] === 'asc' ? '↓' : '↑'})
            </option>
          {/each}
        </select>
      </label>
    </div>
  </div>

  {#if ui.torrents.length === 0}
    <div class="empty">
      <div class="empty-mark"><Logo size={56} /></div>
      <h3>{t('list.empty.title')}</h3>
      <p>{t('list.empty.body')}</p>
      <button class="btn btn-primary" type="button" onclick={onBrowse}>
        <Icon name="filePlus" size={16} />
        {t('list.empty.browse')}
      </button>
    </div>
  {:else if visible.length === 0}
    <div class="empty small">
      <h3>{t('list.noMatch.title')}</h3>
      <p>{t('list.noMatch.body')}</p>
      <button
        class="btn btn-sm"
        type="button"
        onclick={() => {
          query = '';
          statusFilter = 'all';
        }}
      >
        {t('list.clearFilter')}
      </button>
    </div>
  {:else}
    <div class="table" role="table" aria-labelledby="torrents-title" aria-rowcount={visible.length + 1}>
      <div class="head" role="rowgroup">
        <div class="head-row" role="row" aria-rowindex={1}>
          {#each columns as col (col.cls)}
            <div
              class="th {col.cls}"
              class:num={col.num}
              role="columnheader"
              aria-sort={col.key && sort.key === col.key
                ? sort.dir === 'asc'
                  ? 'ascending'
                  : 'descending'
                : undefined}
            >
              {#if col.key}
                <button type="button" class:active={sort.key === col.key} onclick={() => setSort(col.key!)}>
                  <span>{t(col.label)}</span>
                  <span class="arrow" aria-hidden="true">
                    {#if sort.key === col.key}
                      <Icon name={sort.dir === 'asc' ? 'arrowUp' : 'arrowDown'} size={12} />
                    {/if}
                  </span>
                </button>
              {:else}
                <span class="sr-only">{t(col.label)}</span>
              {/if}
            </div>
          {/each}
        </div>
      </div>
      <div
        class="body"
        role="rowgroup"
        bind:this={body}
        style:padding-top="{range.start * rowH}px"
        style:padding-bottom="{(visible.length - range.end) * rowH}px"
      >
        {#each slice as torrent, i (torrent.infoHash)}
          <TorrentRow
            {torrent}
            seeding={ui.seeding}
            now={app.now}
            rowIndex={range.start + i + 2}
            {onRemove}
          />
        {/each}
      </div>
    </div>
  {/if}
</section>

<style>
  .list {
    --col-gap: 12px;
    --cols: minmax(220px, 1fr) 108px 80px 92px 96px 56px 92px 140px 84px 36px;
    --row-h: 60px;
    min-width: 0;
    overflow: clip;
  }

  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3) var(--space-4);
    padding: var(--space-4) var(--space-4) var(--space-4) var(--space-5);
    border-bottom: 1px solid var(--line);
  }

  .title-wrap {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
  }

  h2 {
    font-size: var(--fs-lg);
    font-weight: 650;
  }

  .title-wrap .count {
    font-size: var(--fs-sm);
    color: var(--faint);
  }

  .tools {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-left: auto;
  }

  .search {
    position: relative;
    display: flex;
    align-items: center;
    width: 300px;
    color: var(--faint);
  }

  .search :global(.icon) {
    position: absolute;
    left: 11px;
    pointer-events: none;
  }

  .search .input {
    height: 34px;
    padding-left: 34px;
    padding-right: 34px;
    border-radius: var(--r-pill);
  }

  .search input::-webkit-search-cancel-button {
    display: none;
  }

  .search .clear {
    position: absolute;
    right: 3px;
    width: 28px;
    height: 28px;
  }

  .sort-select {
    position: relative;
    display: none;
    align-items: center;
    color: var(--faint);
  }

  .sort-select :global(.icon) {
    position: absolute;
    left: 10px;
    pointer-events: none;
  }

  .sort-select select {
    height: 34px;
    padding-left: 32px;
    padding-right: 8px;
    border-radius: var(--r-pill);
    width: auto;
    max-width: 170px;
  }

  /* ---- Table ---- */

  .head {
    position: sticky;
    top: var(--header-h);
    z-index: 2;
    background: color-mix(in srgb, var(--surface) 92%, transparent);
    backdrop-filter: blur(8px);
    border-bottom: 1px solid var(--line);
  }

  .head-row {
    display: grid;
    grid-template-columns: var(--cols);
    column-gap: var(--col-gap);
    align-items: center;
    height: 38px;
    padding: 0 var(--space-4);
  }

  .th {
    min-width: 0;
  }

  .th button {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
    padding: 4px 0;
    border: 0;
    background: none;
    color: var(--faint);
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    white-space: nowrap;
    border-radius: 4px;
  }

  .th button span:first-child {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .th button:hover,
  .th button.active {
    color: var(--text);
  }

  .th.num {
    text-align: right;
  }

  .th.num button {
    flex-direction: row-reverse;
  }

  .th.name button {
    padding-left: 20px;
  }

  .th.last button {
    padding-left: 14px;
  }

  .arrow {
    display: inline-flex;
    width: 12px;
    color: var(--accent);
  }

  .body > :global(.row:last-child) {
    border-bottom: 0;
  }

  /* ---- Empty states ---- */

  .empty {
    display: grid;
    justify-items: center;
    gap: var(--space-3);
    padding: 56px var(--space-6) 64px;
    text-align: center;
  }

  .empty.small {
    padding: 40px var(--space-6);
  }

  .empty-mark {
    display: grid;
    place-items: center;
    width: 96px;
    height: 96px;
    margin-bottom: var(--space-2);
    border-radius: 28px;
    background: radial-gradient(circle at 50% 40%, rgb(255 107 94 / 0.16), transparent 70%);
    border: 1px dashed var(--line-strong);
  }

  .empty h3 {
    font-size: var(--fs-lg);
    font-weight: 650;
  }

  .empty p {
    max-width: 440px;
    color: var(--muted);
    font-size: var(--fs-md);
  }

  .empty .btn {
    margin-top: var(--space-2);
  }

  /* ---- Responsive column sets (kept in sync with TorrentRow) ---- */

  @media (max-width: 1239px) {
    .list {
      --cols: minmax(220px, 1fr) 108px 92px 96px 56px 92px 84px 36px;
    }

    .th.size,
    .th.last {
      display: none;
    }
  }

  @media (max-width: 999px) {
    .list {
      --cols: minmax(200px, 1fr) 92px 104px 92px 84px 36px;
    }

    .th.status,
    .th.ratio {
      display: none;
    }

    .toolbar {
      padding-left: var(--space-4);
    }

    .search {
      width: 240px;
    }
  }

  @media (max-width: 759px) {
    .list {
      --row-h: 92px;
    }

    .head {
      display: none;
    }

    .filters {
      order: 3;
      width: 100%;
      overflow-x: auto;
    }

    .filters button {
      flex: 1;
      justify-content: center;
    }

    .tools {
      order: 4;
      width: 100%;
      margin-left: 0;
    }

    .search {
      flex: 1;
      width: auto;
    }

    .sort-select {
      display: flex;
    }
  }
</style>
