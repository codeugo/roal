<!--
  The torrent list: a real <table> (ARIA grid, multi-selectable) behaving like a native report
  view: sort by header click, click / Ctrl-click / Shift-click selection, keyboard navigation,
  Ctrl+A, Delete, context menu. Large lists only render the rows near the viewport (fixed row
  height, spacer rows above and below).
-->
<script lang="ts">
  import { app } from '../state/app.svelte';
  import { torrentUploadedAt, type TorrentEntry } from '../state/reducer';
  import {
    DEFAULT_DIR,
    isSortSpec,
    sortTorrents,
    torrentStatus,
    type SortKey,
    type SortSpec,
  } from '../state/torrents';
  import { clickRow, moveTo, selectAll, toggleCursor, type Selection } from '../state/selection';
  import { formatBytes, formatSpeed } from '../format';
  import { i18n, t, type MessageKey } from '../i18n/index.svelte';
  import { isApple } from '../platform';

  interface Props {
    selection: Selection;
    dropping: boolean;
    onRemove: () => void;
    /** Pauses (`true`) or resumes (`false`) the selection. */
    onSetPaused: (paused: boolean) => void;
    /** Opens the announce log of the selected torrent. */
    onShowLog: () => void;
  }

  let { selection = $bindable(), dropping, onRemove, onSetPaused, onShowLog }: Props = $props();

  const SORT_STORAGE = 'roal.sort';
  const VIRTUALIZE_ABOVE = 200;
  const OVERSCAN = 10;

  function loadSort(): SortSpec {
    try {
      const raw: unknown = JSON.parse(localStorage.getItem(SORT_STORAGE) ?? 'null');
      if (isSortSpec(raw)) return raw;
    } catch {
      // ignore
    }
    return { key: 'name', dir: 'asc' };
  }

  let sort = $state<SortSpec>(loadSort());

  function setSort(key: SortKey) {
    sort =
      sort.key === key ? { key, dir: sort.dir === 'asc' ? 'desc' : 'asc' } : { key, dir: DEFAULT_DIR[key] };
    try {
      localStorage.setItem(SORT_STORAGE, JSON.stringify(sort));
    } catch {
      // ignore
    }
  }

  const columns: { key: SortKey; label: MessageKey; num?: boolean }[] = [
    { key: 'name', label: 'list.col.name' },
    { key: 'status', label: 'list.col.status' },
    { key: 'speed', label: 'list.col.speed', num: true },
    { key: 'uploaded', label: 'list.col.uploaded', num: true },
    { key: 'peers', label: 'list.col.peers', num: true },
  ];

  const ui = $derived(app.ui);
  const rows = $derived(sortTorrents(ui.torrents, sort, ui.seeding));
  const order = $derived(rows.map((r) => r.infoHash));

  // ---- Virtualisation ----
  let wrap = $state<HTMLDivElement>();
  let table = $state<HTMLTableElement>();
  let scrollTop = $state(0);
  let viewportH = $state(600);
  let headH = $state(24);
  let rowH = $state(24);

  $effect(() => {
    const el = wrap;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      viewportH = el.clientHeight;
      const head = el.querySelector('thead');
      if (head) headH = head.getBoundingClientRect().height;
    });
    ro.observe(el);
    return () => ro.disconnect();
  });

  // Row height follows the font size (zoom, coarse pointers): measured on the first row.
  $effect(() => {
    void rows.length;
    void i18n.locale;
    const first = table?.querySelector<HTMLTableRowElement>('tbody tr[data-id]');
    if (first) {
      const h = first.getBoundingClientRect().height;
      if (h > 0 && Math.abs(h - rowH) > 0.1) rowH = h;
    }
  });

  let raf = 0;
  function onScroll() {
    if (raf) return;
    raf = requestAnimationFrame(() => {
      raf = 0;
      if (wrap) scrollTop = wrap.scrollTop;
    });
  }

  const range = $derived.by(() => {
    const n = rows.length;
    if (n <= VIRTUALIZE_ABOVE) return { start: 0, end: n };
    const start = Math.max(0, Math.floor((scrollTop - headH) / rowH) - OVERSCAN);
    const end = Math.min(n, Math.ceil((scrollTop + viewportH) / rowH) + OVERSCAN);
    return { start: Math.min(start, n), end: Math.max(end, Math.min(start, n)) };
  });

  const slice = $derived(rows.slice(range.start, range.end));

  function scrollToIndex(index: number) {
    if (!wrap) return;
    const top = index * rowH;
    const visible = wrap.clientHeight - headH;
    if (top < wrap.scrollTop) wrap.scrollTop = top;
    else if (top + rowH > wrap.scrollTop + visible) wrap.scrollTop = top + rowH - visible;
    scrollTop = wrap.scrollTop;
  }

  // ---- Selection ----
  const cursorIndex = $derived(selection.cursor === null ? -1 : order.indexOf(selection.cursor));
  const cursorRendered = $derived(cursorIndex >= range.start && cursorIndex < range.end);

  function rowId(hash: string) {
    return `row-${hash}`;
  }

  function onRowClick(e: MouseEvent, hash: string) {
    selection = clickRow(selection, order, hash, {
      toggle: isApple ? e.metaKey : e.ctrlKey,
      shift: e.shiftKey,
    });
    table?.focus({ preventScroll: true });
  }

  function onFocus() {
    if ((selection.cursor === null || cursorIndex < 0) && order.length > 0) {
      selection = { ...selection, cursor: order[0]! };
    }
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.target !== table) return;
    const n = order.length;
    if (n === 0) return;
    const mod = isApple ? e.metaKey : e.ctrlKey;
    const mods = { toggle: mod, shift: e.shiftKey };
    const page = Math.max(1, Math.floor((viewportH - headH) / rowH) - 1);
    const at = cursorIndex;
    let target: number;
    switch (e.key) {
      case 'ArrowDown':
        target = at < 0 ? 0 : at + 1;
        break;
      case 'ArrowUp':
        target = at < 0 ? 0 : at - 1;
        break;
      case 'PageDown':
        target = (at < 0 ? 0 : at) + page;
        break;
      case 'PageUp':
        target = (at < 0 ? 0 : at) - page;
        break;
      case 'Home':
        target = 0;
        break;
      case 'End':
        target = n - 1;
        break;
      case ' ':
        e.preventDefault();
        if (mod) selection = toggleCursor(selection, order);
        else if (at >= 0) selection = clickRow(selection, order, order[at]!, { shift: e.shiftKey });
        return;
      case 'a':
      case 'A':
        if (mod && !e.altKey) {
          e.preventDefault();
          selection = selectAll(selection, order);
        }
        return;
      case 'Delete':
        e.preventDefault();
        onRemove();
        return;
      case 'Backspace':
        if (isApple && e.metaKey) {
          e.preventDefault();
          onRemove();
        }
        return;
      case 'ContextMenu':
        e.preventDefault();
        openMenuAtCursor();
        return;
      case 'F10':
        if (e.shiftKey) {
          e.preventDefault();
          openMenuAtCursor();
        }
        return;
      default:
        return;
    }
    e.preventDefault();
    // Like native lists: with nothing selected, the first arrow press selects the focused row.
    if (selection.selected.size === 0 && at >= 0 && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
      target = at;
    }
    const clamped = Math.max(0, Math.min(n - 1, target));
    selection = moveTo(selection, order, clamped, mods);
    scrollToIndex(clamped);
  }

  // ---- Context menu ----
  let menu = $state<HTMLDivElement>();
  let menuX = $state(0);
  let menuY = $state(0);
  // Like the toolbar's Start / Stop: the entry that does not apply is disabled.
  const selectedRows = $derived(ui.torrents.filter((r) => selection.selected.has(r.infoHash)));
  const canPause = $derived(selectedRows.some((r) => !r.paused));
  const canResume = $derived(selectedRows.some((r) => r.paused));
  // The log is one torrent's.
  const canShowLog = $derived(selectedRows.length === 1);

  function showMenu(x: number, y: number) {
    if (!menu) return;
    menuX = x;
    menuY = y;
    menu.showPopover();
    // Keep it inside the viewport.
    const r = menu.getBoundingClientRect();
    if (r.right > window.innerWidth) menuX = Math.max(0, window.innerWidth - r.width - 2);
    if (r.bottom > window.innerHeight) menuY = Math.max(0, y - r.height);
    menu.querySelector<HTMLButtonElement>('button:enabled')?.focus();
  }

  function onContextMenu(e: MouseEvent) {
    const tr = (e.target as Element).closest<HTMLTableRowElement>('tr[data-id]');
    const hash = tr?.dataset.id;
    if (!hash) return;
    e.preventDefault();
    if (!selection.selected.has(hash)) selection = clickRow(selection, order, hash);
    else selection = { ...selection, cursor: hash };
    table?.focus({ preventScroll: true });
    showMenu(e.clientX, e.clientY);
  }

  function openMenuAtCursor() {
    if (selection.selected.size === 0) return;
    const el = selection.cursor ? document.getElementById(rowId(selection.cursor)) : null;
    const r = (el ?? table)?.getBoundingClientRect();
    if (r) showMenu(r.left + 24, r.bottom);
  }

  function onMenuToggle(e: Event) {
    if ((e as ToggleEvent).newState === 'closed' && menu?.contains(document.activeElement)) {
      table?.focus({ preventScroll: true });
    }
  }

  /** Closes the menu, gives the focus back to the list, then runs `action`. */
  function menuAction(action: () => void) {
    menu?.hidePopover();
    table?.focus({ preventScroll: true });
    action();
  }

  // ---- Cells ----
  function statusText(row: TorrentEntry): string {
    switch (torrentStatus(row, ui.seeding)) {
      case 'failing':
        return row.lastAnnounce?.error || t('status.failed');
      case 'seeding':
        return t('status.seeding');
      case 'queued':
        return t('status.queued');
      case 'paused':
        return t('status.paused');
      default:
        return t('status.stopped');
    }
  }

  function peers(row: TorrentEntry): string {
    if (row.seeders === null && row.leechers === null) return '';
    return `${row.seeders ?? '–'} / ${row.leechers ?? '–'}`;
  }
</script>

<div class="wrap" class:dropping bind:this={wrap} onscroll={onScroll}>
  {#if rows.length === 0}
    <p class="empty">{t('list.empty')}</p>
  {:else}
    <table
      bind:this={table}
      role="grid"
      aria-label={t('list.label')}
      aria-multiselectable="true"
      aria-rowcount={rows.length + 1}
      aria-activedescendant={cursorRendered && selection.cursor ? rowId(selection.cursor) : undefined}
      tabindex="0"
      onkeydown={onKeydown}
      onfocus={onFocus}
    >
      <colgroup>
        {#each columns as c (c.key)}<col class="c-{c.key}" />{/each}
      </colgroup>
      <thead>
        <tr aria-rowindex="1">
          {#each columns as c (c.key)}
            <th
              scope="col"
              class="c-{c.key}"
              class:num={c.num}
              aria-sort={sort.key === c.key ? (sort.dir === 'asc' ? 'ascending' : 'descending') : undefined}
            >
              <button type="button" onclick={() => setSort(c.key)}>
                <span class="label">{t(c.label)}</span>
                {#if sort.key === c.key}
                  <svg class="arrow" viewBox="0 0 8 8" width="8" height="8" aria-hidden="true">
                    <path d={sort.dir === 'asc' ? 'M1 5.5 4 2.5 7 5.5' : 'M1 2.5 4 5.5 7 2.5'} />
                  </svg>
                {/if}
              </button>
            </th>
          {/each}
        </tr>
      </thead>
      <!-- Row clicks are mirrored by the grid's keyboard handling (arrows, Space, Ctrl+A). -->
      <tbody oncontextmenu={onContextMenu}>
        {#if range.start > 0}
          <tr class="spacer" aria-hidden="true">
            <td colspan="5" style:height="{range.start * rowH}px"></td>
          </tr>
        {/if}
        {#each slice as row, i (row.infoHash)}
          {@const status = torrentStatus(row, ui.seeding)}
          {@const label = statusText(row)}
          <tr
            id={rowId(row.infoHash)}
            data-id={row.infoHash}
            aria-rowindex={range.start + i + 2}
            aria-selected={selection.selected.has(row.infoHash)}
            class:cursor={selection.cursor === row.infoHash}
            onclick={(e) => onRowClick(e, row.infoHash)}
          >
            <td class="c-name" title={row.name}>{row.name}</td>
            <td
              class="c-status"
              class:error={status === 'failing'}
              class:hint={status === 'queued' || status === 'paused' || status === 'stopped'}
              title={label}
            >
              {label}
            </td>
            <td class="c-speed num">{row.active ? formatSpeed(row.speed, i18n.locale) : ''}</td>
            <td class="c-uploaded num">{formatBytes(torrentUploadedAt(row, app.now), i18n.locale)}</td>
            <td
              class="c-peers num"
              title={row.seeders === null && row.leechers === null
                ? undefined
                : t('list.peers', { seeders: row.seeders ?? '–', leechers: row.leechers ?? '–' })}
            >
              {peers(row)}
            </td>
          </tr>
        {/each}
        {#if range.end < rows.length}
          <tr class="spacer" aria-hidden="true">
            <td colspan="5" style:height="{(rows.length - range.end) * rowH}px"></td>
          </tr>
        {/if}
      </tbody>
    </table>
  {/if}
</div>

<div
  bind:this={menu}
  class="menu"
  popover="auto"
  role="menu"
  aria-label={t('list.menu')}
  style:left="{menuX}px"
  style:top="{menuY}px"
  ontoggle={onMenuToggle}
>
  <button
    type="button"
    role="menuitem"
    disabled={!canPause}
    onclick={() => menuAction(() => onSetPaused(true))}
  >
    {t('list.menu.pause')}
  </button>
  <button
    type="button"
    role="menuitem"
    disabled={!canResume}
    onclick={() => menuAction(() => onSetPaused(false))}
  >
    {t('list.menu.resume')}
  </button>
  <hr />
  <button type="button" role="menuitem" disabled={!canShowLog} onclick={() => menuAction(onShowLog)}>
    {t('list.menu.log')}
  </button>
  <hr />
  <button type="button" role="menuitem" onclick={() => menuAction(onRemove)}>{t('list.menu.remove')}</button>
</div>

<style>
  .wrap {
    flex: 1;
    min-height: 0;
    overflow: auto;
    overscroll-behavior: contain;
  }

  .wrap.dropping {
    outline: 2px dashed var(--sel-bg);
    outline-offset: -4px;
  }

  .empty {
    padding: 1rem var(--pad);
    color: GrayText;
  }

  table {
    width: 100%;
    min-width: 34rem;
    table-layout: fixed;
    border-collapse: separate;
    border-spacing: 0;
    outline: none;
  }

  col.c-status {
    width: 11rem;
  }

  col.c-speed,
  col.c-uploaded {
    width: 6.5rem;
  }

  col.c-peers {
    width: 6rem;
  }

  th {
    position: sticky;
    top: 0;
    z-index: 1;
    padding: 0;
    background: var(--chrome);
    border-bottom: 1px solid var(--line);
    font-weight: normal;
    text-align: start;
  }

  th + th {
    border-inline-start: 1px solid var(--line);
  }

  th button {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    width: 100%;
    padding: 0.2rem var(--pad);
    border: 0;
    border-radius: 0;
    background: none;
    color: inherit;
    text-align: inherit;
    white-space: nowrap;
    cursor: default;
  }

  th button:hover {
    background: var(--hover);
  }

  th button:focus-visible {
    outline: 2px solid var(--sel-bg);
    outline-offset: -2px;
  }

  th.num button {
    flex-direction: row-reverse;
  }

  th .label {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .arrow {
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.25;
    color: GrayText;
  }

  tbody {
    user-select: none;
    -webkit-user-select: none;
  }

  tbody tr[data-id] {
    height: 1.85em;
    cursor: default;
  }

  td {
    padding: 0 var(--pad);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .spacer td {
    padding: 0;
  }

  tbody tr[data-id]:hover {
    background: var(--hover);
  }

  tr[aria-selected='true'],
  tr[aria-selected='true']:hover {
    background: var(--sel-inactive);
  }

  table:focus tr[aria-selected='true'] {
    background: var(--sel-bg);
    color: var(--sel-fg);
  }

  table:focus tr[aria-selected='true'] td {
    color: inherit;
  }

  table:focus tr.cursor {
    outline: 1px dotted currentColor;
    outline-offset: -2px;
  }

  .menu {
    inset: auto;
    margin: 0;
    padding: 0.25rem;
    min-width: 10rem;
    border: 1px solid var(--line);
    border-radius: 4px;
    background: Canvas;
    color: CanvasText;
  }

  .menu button {
    display: block;
    width: 100%;
    padding: 0.25rem 1.5rem 0.25rem 0.75rem;
    border: 0;
    border-radius: 3px;
    background: none;
    color: inherit;
    text-align: start;
  }

  .menu button:enabled:hover,
  .menu button:focus-visible {
    background: var(--sel-bg);
    color: var(--sel-fg);
    outline: none;
  }

  .menu button:disabled {
    color: GrayText;
  }

  .menu hr {
    margin: 0.25rem 0;
    border: 0;
    border-top: 1px solid var(--line);
  }

  @media (max-width: 40rem) {
    col.c-peers,
    .c-peers {
      display: none;
    }

    table {
      min-width: 20rem;
    }

    col.c-status {
      width: 6rem;
    }

    col.c-speed,
    col.c-uploaded {
      width: 5.25rem;
    }

    td,
    th button {
      padding-inline: 0.375rem;
    }
  }

  @media (pointer: coarse) {
    tbody tr[data-id] {
      height: 2.5em;
    }
  }
</style>
