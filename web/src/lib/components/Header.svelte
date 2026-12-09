<script lang="ts">
  import { app } from '../state/app.svelte';
  import { t } from '../i18n/index.svelte';
  import Logo from './Logo.svelte';
  import Icon from './Icon.svelte';
  import ConnectionBadge from './ConnectionBadge.svelte';

  interface Props {
    onSettings: () => void;
    onAdd: () => void;
  }

  let { onSettings, onAdd }: Props = $props();

  const ui = $derived(app.ui);
  const canAct = $derived(ui.synced && app.connection.state !== 'unauthorized');
  const toggleLabel = $derived(
    app.busy === 'starting'
      ? t('header.starting')
      : app.busy === 'stopping'
        ? t('header.stopping')
        : ui.seeding
          ? t('header.stop')
          : t('header.start'),
  );
</script>

<header class="header">
  <div class="inner">
    <div class="brand">
      <Logo size={26} wordmark />
    </div>
    <ConnectionBadge />

    <div class="spacer"></div>

    {#if ui.restartRequired && ui.seeding}
      <button
        class="restart"
        type="button"
        onclick={() => app.restart()}
        disabled={!canAct || app.busy !== null}
        title={t('header.restartRequired')}
      >
        <Icon name="refresh" size={14} />
        <span class="restart-long">{t('header.restartRequired')}</span>
        <span class="restart-short">{t('header.restartNow')}</span>
      </button>
    {/if}

    {#if ui.synced}
      <div class="client" title={ui.client?.file ?? ''}>
        <span class="client-label">{ui.client ? t('header.emulating') : t('header.notSeeding')}</span>
        {#if ui.client}
          <span class="client-ua mono">{ui.client.userAgent}</span>
        {/if}
      </div>
    {/if}

    <button class="btn add" type="button" onclick={onAdd} disabled={!canAct} aria-label={t('header.add')}>
      <Icon name="plus" size={16} />
      <span class="btn-text">{t('header.add')}</span>
    </button>

    <button
      class="btn toggle"
      class:btn-primary={!ui.seeding}
      class:running={ui.seeding}
      type="button"
      onclick={() => app.toggleSeeding()}
      disabled={!canAct || app.busy !== null}
      aria-label={toggleLabel}
    >
      {#if app.busy}
        <span class="spinner" aria-hidden="true"></span>
      {:else}
        <Icon name={ui.seeding ? 'stop' : 'play'} size={14} filled strokeWidth={0} />
      {/if}
      <span class="btn-text">{toggleLabel}</span>
    </button>

    <button
      class="icon-btn"
      type="button"
      onclick={onSettings}
      aria-label={t('header.settings')}
      title={t('header.settings')}
    >
      <Icon name="sliders" size={18} />
    </button>
  </div>
</header>

<style>
  .header {
    position: sticky;
    top: 0;
    z-index: 20;
    background: var(--header-bg);
    backdrop-filter: saturate(1.4) blur(14px);
    -webkit-backdrop-filter: saturate(1.4) blur(14px);
    border-bottom: 1px solid var(--line);
  }

  .inner {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    max-width: var(--content-max);
    height: var(--header-h);
    margin: 0 auto;
    padding: 0 var(--space-6);
    padding-left: max(var(--space-6), env(safe-area-inset-left));
    padding-right: max(var(--space-6), env(safe-area-inset-right));
  }

  .brand {
    display: flex;
    align-items: center;
    margin-right: var(--space-2);
  }

  .spacer {
    flex: 1;
  }

  .client {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    line-height: 1.2;
    padding-right: var(--space-3);
    margin-right: var(--space-1);
    border-right: 1px solid var(--line);
    min-width: 0;
  }

  .client-label {
    font-size: 0.6875rem;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--faint);
  }

  .client-ua {
    color: var(--text);
    font-size: var(--fs-sm);
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .restart {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 12px;
    border: 1px solid color-mix(in srgb, var(--warn) 35%, transparent);
    border-radius: var(--r-pill);
    background: var(--warn-soft);
    color: var(--warn);
    font-size: var(--fs-sm);
    font-weight: 600;
    white-space: nowrap;
  }

  .restart:hover:not(:disabled) {
    background: color-mix(in srgb, var(--warn) 22%, transparent);
  }

  .restart-short {
    display: none;
  }

  .toggle {
    min-width: 148px;
  }

  .toggle.running {
    border-color: var(--line-strong);
  }

  .toggle.running :global(.icon) {
    color: var(--coral);
  }

  .spinner {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    border: 2px solid currentColor;
    border-right-color: transparent;
    animation: spin 0.8s linear infinite;
  }

  @media (max-width: 1180px) {
    .restart-long {
      display: none;
    }

    .restart-short {
      display: inline;
    }
  }

  @media (max-width: 980px) {
    .client {
      display: none;
    }
  }

  @media (max-width: 760px) {
    .inner {
      gap: var(--space-2);
      padding: 0 var(--space-4);
    }

    .add .btn-text {
      display: none;
    }

    .add {
      width: 36px;
      padding: 0;
    }

    .toggle {
      min-width: 0;
    }
  }

  @media (max-width: 480px) {
    .brand :global(svg) {
      height: 22px;
      width: auto;
    }

    .toggle .btn-text {
      display: none;
    }

    .toggle {
      width: 36px;
      padding: 0;
    }

    .restart {
      padding: 0 9px;
    }

    .restart-short {
      display: none;
    }
  }
</style>
