<script lang="ts">
  import { app } from './lib/state/app.svelte';
  import { EMPTY_SELECTION, prune, type Selection } from './lib/state/selection';
  import { t } from './lib/i18n/index.svelte';
  import TokenScreen from './lib/components/TokenScreen.svelte';
  import Toolbar from './lib/components/Toolbar.svelte';
  import TorrentTable from './lib/components/TorrentTable.svelte';
  import StatusBar from './lib/components/StatusBar.svelte';
  import SettingsDialog from './lib/components/SettingsDialog.svelte';
  import ConfirmRemove from './lib/components/ConfirmRemove.svelte';
  import AnnounceLog from './lib/components/AnnounceLog.svelte';

  let selection = $state.raw<Selection>(EMPTY_SELECTION);
  let settingsOpen = $state(false);
  let pendingRemoval = $state.raw<{ infoHash: string; name: string }[]>([]);
  let logTarget = $state.raw<{ infoHash: string; name: string } | null>(null);
  let fileInput = $state<HTMLInputElement>();
  let dropping = $state(false);
  let slow = $state(false);

  const ready = $derived(app.phase === 'app' && app.ui.synced);
  const selected = $derived(app.ui.torrents.filter((tr) => selection.selected.has(tr.infoHash)));
  const lost = $derived(ready && app.connection.state === 'reconnecting');
  const retryIn = $derived(
    app.connection.retryAt ? Math.max(0, Math.ceil((app.connection.retryAt - app.now) / 1000)) : 0,
  );

  // Forget the selection of torrents that are gone, and close the log of one that is.
  $effect(() => {
    const present = new Set(app.ui.torrents.map((tr) => tr.infoHash));
    selection = prune(selection, present);
    if (logTarget && !present.has(logTarget.infoHash)) logTarget = null;
  });

  // "Still trying…" hint if the first snapshot takes long.
  $effect(() => {
    if (app.phase !== 'app' || app.ui.synced) {
      slow = false;
      return;
    }
    const id = setTimeout(() => (slow = true), 6000);
    return () => clearTimeout(id);
  });

  function askRemove() {
    if (selected.length > 0) pendingRemoval = selected.map(({ infoHash, name }) => ({ infoHash, name }));
  }

  function setPaused(paused: boolean) {
    const targets = selected.filter((tr) => tr.paused !== paused);
    void app.setPaused(
      targets.map(({ infoHash, name }) => ({ infoHash, name })),
      paused,
    );
  }

  function showLog() {
    const [only] = selected;
    if (selected.length === 1 && only) logTarget = { infoHash: only.infoHash, name: only.name };
  }

  async function confirmRemove() {
    const targets = pendingRemoval;
    pendingRemoval = [];
    await app.remove(targets);
  }

  function onFiles(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const files = Array.from(el.files ?? []);
    el.value = '';
    void app.addFiles(files);
  }

  // ---- Dropping files anywhere on the page ----
  let dragDepth = 0;

  function hasFiles(e: DragEvent): boolean {
    return e.dataTransfer?.types.includes('Files') ?? false;
  }

  function canDrop(): boolean {
    return ready && !settingsOpen && pendingRemoval.length === 0 && !logTarget;
  }

  function onDragEnter(e: DragEvent) {
    if (!hasFiles(e) || !canDrop()) return;
    e.preventDefault();
    dragDepth++;
    dropping = true;
  }

  function onDragOver(e: DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = canDrop() ? 'copy' : 'none';
  }

  function onDragLeave(e: DragEvent) {
    if (!hasFiles(e)) return;
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) dropping = false;
  }

  function onDrop(e: DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    dragDepth = 0;
    dropping = false;
    if (canDrop()) void app.addFiles(Array.from(e.dataTransfer?.files ?? []));
  }
</script>

<svelte:window ondragenter={onDragEnter} ondragover={onDragOver} ondragleave={onDragLeave} ondrop={onDrop} />

{#if app.phase === 'auth'}
  <TokenScreen />
{:else if ready}
  <div class="window">
    <Toolbar
      selectedCount={selected.length}
      onAdd={() => fileInput?.click()}
      onRemove={askRemove}
      onSettings={() => (settingsOpen = true)}
    />

    {#if lost || app.messages.length > 0}
      <div class="messages">
        {#if lost}
          <p class="message">
            <span class="text">{t('conn.reconnectingIn', { seconds: retryIn })}</span>
            <button type="button" onclick={() => app.retryNow()}>{t('conn.retryNow')}</button>
          </p>
        {/if}
        {#if app.messages.length > 0}
          <div class="message" role="alert">
            <ul class="text">
              {#each app.messages as m (m.id)}<li class="error">{m.text}</li>{/each}
            </ul>
            <button type="button" onclick={() => app.dismiss()}>{t('common.dismiss')}</button>
          </div>
        {/if}
      </div>
    {/if}

    <TorrentTable
      bind:selection
      {dropping}
      onRemove={askRemove}
      onSetPaused={setPaused}
      onShowLog={showLog}
    />
    <StatusBar {dropping} />
  </div>

  <SettingsDialog open={settingsOpen} onClose={() => (settingsOpen = false)} />
  <ConfirmRemove targets={pendingRemoval} onConfirm={confirmRemove} onClose={() => (pendingRemoval = [])} />
  <AnnounceLog target={logTarget} onClose={() => (logTarget = null)} />
  <input
    bind:this={fileInput}
    class="sr-only"
    type="file"
    accept=".torrent,application/x-bittorrent"
    multiple
    tabindex="-1"
    aria-hidden="true"
    onchange={onFiles}
  />
{:else}
  <main class="loading" aria-busy="true">
    <p>{t('loading.title')}</p>
    {#if slow}<p class="hint">{t('loading.slow')}</p>{/if}
  </main>
{/if}

<style>
  .window {
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  .messages {
    border-bottom: 1px solid var(--line);
  }

  .message {
    display: flex;
    align-items: flex-start;
    gap: 0.75rem;
    margin: 0;
    padding: 0.375rem var(--pad);
  }

  .message + .message {
    border-top: 1px solid var(--line);
  }

  .text {
    flex: 1;
    min-width: 0;
    align-self: center;
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: 6.5em;
    overflow: auto;
    overflow-wrap: anywhere;
  }

  .loading {
    display: grid;
    place-content: center;
    gap: 0.5rem;
    height: 100%;
    padding: 1rem;
    text-align: center;
  }
</style>
