<script lang="ts">
  import { t, tn } from '../i18n/index.svelte';
  import { okFirst } from '../platform';

  interface Props {
    /** The torrents to remove; the dialog is open while this is not empty. */
    targets: { infoHash: string; name: string }[];
    onConfirm: () => void;
    onClose: () => void;
  }

  let { targets, onConfirm, onClose }: Props = $props();

  let dialog = $state<HTMLDialogElement>();
  let confirm = $state<HTMLButtonElement>();

  $effect(() => {
    if (!dialog) return;
    if (targets.length > 0 && !dialog.open) {
      dialog.showModal();
      confirm?.focus();
    } else if (targets.length === 0 && dialog.open) {
      dialog.close();
    }
  });

  const title = $derived(
    targets.length === 1
      ? t('remove.title', { name: targets[0]!.name })
      : tn('remove.titleMany', targets.length),
  );
  const body = $derived(targets.length === 1 ? t('remove.body') : t('remove.bodyMany'));

  function submit(e: SubmitEvent) {
    e.preventDefault();
    onConfirm();
  }
</script>

<dialog bind:this={dialog} aria-labelledby="remove-title" aria-describedby="remove-body" onclose={onClose}>
  <form onsubmit={submit}>
    <h2 id="remove-title">{title}</h2>
    <p id="remove-body">{body}</p>
    <div class="buttons">
      {#if okFirst}
        <button bind:this={confirm} type="submit">{t('remove.confirm')}</button>
        <button type="button" onclick={() => dialog?.close()}>{t('common.cancel')}</button>
      {:else}
        <button type="button" onclick={() => dialog?.close()}>{t('common.cancel')}</button>
        <button bind:this={confirm} type="submit">{t('remove.confirm')}</button>
      {/if}
    </div>
  </form>
</dialog>

<style>
  dialog {
    width: 26rem;
  }

  h2 {
    overflow-wrap: anywhere;
  }
</style>
