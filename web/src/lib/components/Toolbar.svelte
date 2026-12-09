<script lang="ts">
  import { app } from '../state/app.svelte';
  import { t } from '../i18n/index.svelte';

  interface Props {
    selectedCount: number;
    onAdd: () => void;
    onRemove: () => void;
    onSettings: () => void;
  }

  let { selectedCount, onAdd, onRemove, onSettings }: Props = $props();

  const seedLabel = $derived(
    app.busy === 'starting'
      ? t('toolbar.starting')
      : app.busy === 'stopping'
        ? t('toolbar.stopping')
        : app.ui.seeding
          ? t('toolbar.stop')
          : t('toolbar.start'),
  );
</script>

<div class="toolbar" aria-label={t('toolbar.label')} role="group">
  <button type="button" disabled={app.busy !== null} onclick={() => app.toggleSeeding()}>{seedLabel}</button>
  <span class="sep" aria-hidden="true"></span>
  <button type="button" title={t('toolbar.addTitle')} onclick={onAdd}>{t('toolbar.add')}</button>
  <button type="button" disabled={selectedCount === 0} onclick={onRemove}>{t('toolbar.remove')}</button>
  <span class="grow"></span>
  <button type="button" onclick={onSettings}>{t('toolbar.settings')}</button>
</div>

<style>
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.375rem;
    padding: 0.375rem var(--pad);
    background: var(--chrome);
    border-bottom: 1px solid var(--line);
  }

  .sep {
    align-self: stretch;
    width: 1px;
    margin: 0.125rem 0.25rem;
    background: var(--line);
  }

  .grow {
    flex: 1;
  }

  @media (max-width: 40rem) {
    .sep {
      display: none;
    }

    button {
      padding-inline: 0.7em;
    }
  }
</style>
