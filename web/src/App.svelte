<script lang="ts">
  import { app } from './lib/state/app.svelte';
  import type { TorrentEntry } from './lib/state/reducer';
  import { t } from './lib/i18n/index.svelte';
  import Header from './lib/components/Header.svelte';
  import StatsOverview from './lib/components/StatsOverview.svelte';
  import TorrentList from './lib/components/TorrentList.svelte';
  import ActivityFeed from './lib/components/ActivityFeed.svelte';
  import SettingsDrawer from './lib/components/SettingsDrawer.svelte';
  import ConfirmDialog from './lib/components/ConfirmDialog.svelte';
  import DropZone from './lib/components/DropZone.svelte';
  import Toasts from './lib/components/Toasts.svelte';
  import TokenScreen from './lib/components/TokenScreen.svelte';
  import Logo from './lib/components/Logo.svelte';
  import Icon from './lib/components/Icon.svelte';

  let settingsOpen = $state(false);
  let pendingRemoval = $state<TorrentEntry | null>(null);
  let removing = $state(false);
  let fileInput = $state<HTMLInputElement>();
  let slow = $state(false);

  const lost = $derived(app.ui.synced && app.connection.state === 'reconnecting');

  // "Still trying…" hint if the first snapshot takes long.
  $effect(() => {
    if (app.phase !== 'app' || app.ui.synced) {
      slow = false;
      return;
    }
    const id = setTimeout(() => (slow = true), 6000);
    return () => clearTimeout(id);
  });

  function browse() {
    fileInput?.click();
  }

  function onFiles(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const files = Array.from(el.files ?? []);
    el.value = '';
    void app.addFiles(files);
  }

  async function confirmRemove() {
    const target = pendingRemoval;
    if (!target) return;
    removing = true;
    await app.remove(target.infoHash, target.name);
    removing = false;
    pendingRemoval = null;
  }

  const retryIn = $derived(
    app.connection.retryAt ? Math.max(0, Math.ceil((app.connection.retryAt - app.now) / 1000)) : 0,
  );
</script>

{#if app.phase === 'auth'}
  <TokenScreen />
{:else if app.phase === 'app' && app.ui.synced}
  <a class="skip-link" href="#torrents">{t('app.skip')}</a>
  <Header onSettings={() => (settingsOpen = true)} onAdd={browse} />

  {#if lost}
    <div class="banner" role="status">
      <Icon name="alert" size={15} />
      <span>{t('conn.lost')}</span>
      {#if retryIn > 0}<span class="banner-retry num">
          {t('conn.reconnectingIn', { seconds: retryIn })}
        </span>{/if}
      <button class="btn btn-sm" type="button" onclick={() => app.retryNow()}>{t('conn.retryNow')}</button>
    </div>
  {/if}

  <main class="dashboard" class:stale={lost}>
    <div class="area-overview"><StatsOverview /></div>
    <div class="area-activity"><ActivityFeed /></div>
    <div class="area-list">
      <TorrentList onRemove={(tr) => (pendingRemoval = tr)} onBrowse={browse} />
    </div>
  </main>

  <SettingsDrawer open={settingsOpen} onClose={() => (settingsOpen = false)} />
  <ConfirmDialog
    open={pendingRemoval !== null}
    title={t('remove.title')}
    body={t('remove.body', { name: pendingRemoval?.name ?? '' })}
    confirmLabel={t('remove.confirm')}
    cancelLabel={t('remove.cancel')}
    busy={removing}
    onConfirm={confirmRemove}
    onCancel={() => (pendingRemoval = null)}
  />
  <DropZone enabled={app.connection.state !== 'unauthorized'} />
{:else}
  <main class="loading" aria-busy="true">
    <div class="loading-mark"><Logo size={64} /></div>
    <p>{t('loading.title')}</p>
    {#if slow}<p class="slow">{t('loading.slow')}</p>{/if}
  </main>
{/if}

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
<Toasts />

<style>
  .dashboard {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 380px;
    grid-template-areas:
      'overview activity'
      'list list';
    gap: var(--space-4);
    max-width: var(--content-max);
    margin: 0 auto;
    padding: var(--space-6);
    padding-left: max(var(--space-6), env(safe-area-inset-left));
    padding-right: max(var(--space-6), env(safe-area-inset-right));
    padding-bottom: max(var(--space-8), env(safe-area-inset-bottom));
    transition: opacity var(--dur) var(--ease);
  }

  .dashboard.stale {
    opacity: 0.6;
  }

  .area-overview {
    grid-area: overview;
    min-width: 0;
  }

  /* The feed takes the height of the overview column instead of growing it. */
  .area-activity {
    grid-area: activity;
    display: flex;
    min-width: 0;
    contain: size;
  }

  .area-activity > :global(*) {
    flex: 1;
  }

  .area-list {
    grid-area: list;
    min-width: 0;
  }

  .banner {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-3);
    padding: 8px var(--space-4);
    background: var(--warn-soft);
    border-bottom: 1px solid color-mix(in srgb, var(--warn) 30%, transparent);
    color: var(--warn);
    font-size: var(--fs-sm);
    font-weight: 550;
  }

  .banner-retry {
    color: var(--muted);
    font-weight: 500;
  }

  .loading {
    display: grid;
    place-content: center;
    justify-items: center;
    gap: var(--space-3);
    min-height: 100vh;
    min-height: 100dvh;
    color: var(--muted);
    text-align: center;
    padding: var(--space-6);
  }

  .loading-mark {
    animation: pulse 1.6s ease-in-out infinite;
  }

  .slow {
    font-size: var(--fs-sm);
    color: var(--faint);
  }

  @media (max-width: 1099px) {
    .dashboard {
      grid-template-columns: minmax(0, 1fr);
      grid-template-areas:
        'overview'
        'list'
        'activity';
    }

    .area-activity {
      contain: none;
      height: 380px;
    }
  }

  @media (max-width: 640px) {
    .dashboard {
      gap: var(--space-3);
      padding: var(--space-3);
      padding-bottom: max(var(--space-6), env(safe-area-inset-bottom));
    }

    .area-activity {
      height: 340px;
    }
  }
</style>
