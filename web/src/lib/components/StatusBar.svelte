<script lang="ts">
  import { app } from '../state/app.svelte';
  import { totalUploadedAt, uploadSpeed } from '../state/reducer';
  import { formatBytes, formatSpeed } from '../format';
  import { i18n, t, tn } from '../i18n/index.svelte';

  interface Props {
    dropping: boolean;
  }

  let { dropping }: Props = $props();

  const ui = $derived(app.ui);
  const connection = $derived(
    app.connection.state === 'connecting'
      ? t('conn.connecting')
      : app.connection.state === 'reconnecting'
        ? t('conn.reconnecting')
        : null,
  );
  const message = $derived(dropping ? t('list.drop') : (app.notice ?? connection ?? ''));
</script>

<footer class="statusbar" aria-label={t('bar.label')}>
  <span class="item message" role="status">{message}</span>
  {#if ui.restartRequired && ui.seeding}
    <span class="item restart" title={t('bar.restart')}>{t('bar.restart')}</span>
  {/if}
  {#if app.kind === 'mock'}
    <span class="item hint mock">{t('conn.mock')}</span>
  {/if}
  <span class="item num" title={t('bar.speed')}>
    <svg class="up" viewBox="0 0 8 10" width="8" height="10" aria-hidden="true">
      <path d="M4 9.5V1M1 4l3-3 3 3" />
    </svg>
    <span class="sr-only">{t('bar.speed')}</span>
    {formatSpeed(uploadSpeed(ui), i18n.locale)}
  </span>
  <span class="item num" title={t('bar.uploadedTitle')}>
    {t('bar.uploaded', { value: formatBytes(totalUploadedAt(ui, app.now), i18n.locale) })}
  </span>
  <span class="item client" title={t('bar.client')}>{ui.client?.userAgent ?? t('bar.notSeeding')}</span>
  <span class="item num">{tn('bar.count', ui.torrents.length)}</span>
</footer>

<style>
  .statusbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    padding: 0.2rem 0;
    padding-bottom: max(0.2rem, env(safe-area-inset-bottom));
    background: var(--chrome);
    border-top: 1px solid var(--line);
    white-space: nowrap;
  }

  .item {
    padding: 0 var(--pad);
  }

  .item + .item {
    border-inline-start: 1px solid var(--line);
  }

  .message {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .up {
    margin-inline-end: 0.125rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.25;
    vertical-align: -0.05em;
  }

  .restart {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* An empty message keeps its place without drawing a separator next to nothing. */
  .message + .item {
    border-inline-start-color: transparent;
  }

  @media (max-width: 40rem) {
    .message {
      flex-basis: 100%;
    }

    .message:empty {
      flex-basis: 0;
      padding: 0;
    }

    .statusbar {
      justify-content: flex-end;
      font-size: 0.875em;
    }

    .item + .item {
      border-inline-start-color: transparent;
    }

    .client,
    .mock {
      display: none;
    }
  }
</style>
