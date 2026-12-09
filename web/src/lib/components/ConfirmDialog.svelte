<!-- Small modal confirmation built on native <dialog> (focus trap + Escape for free). -->
<script lang="ts">
  import Icon from './Icon.svelte';

  interface Props {
    open: boolean;
    title: string;
    body: string;
    confirmLabel: string;
    cancelLabel: string;
    busy?: boolean;
    onConfirm: () => void;
    onCancel: () => void;
  }

  let { open, title, body, confirmLabel, cancelLabel, busy = false, onConfirm, onCancel }: Props = $props();
  let dialog = $state<HTMLDialogElement>();

  $effect(() => {
    if (!dialog) return;
    if (open && !dialog.open) dialog.showModal();
    else if (!open && dialog.open) dialog.close();
  });
</script>

<dialog
  bind:this={dialog}
  class="confirm"
  aria-labelledby="confirm-title"
  aria-describedby="confirm-body"
  onclose={() => open && onCancel()}
  onclick={(e) => e.target === dialog && onCancel()}
>
  <div class="content">
    <span class="icon-wrap"><Icon name="trash" size={18} /></span>
    <div>
      <h2 id="confirm-title">{title}</h2>
      <p id="confirm-body">{body}</p>
    </div>
  </div>
  <div class="actions">
    <button class="btn" type="button" onclick={onCancel} disabled={busy}>{cancelLabel}</button>
    <button class="btn btn-danger" type="button" onclick={onConfirm} disabled={busy}>{confirmLabel}</button>
  </div>
</dialog>

<style>
  .confirm {
    width: min(440px, calc(100vw - 32px));
    border-radius: var(--r-lg);
    animation: rise-in 180ms var(--ease);
  }

  .content {
    display: flex;
    gap: var(--space-4);
    padding: var(--space-6) var(--space-6) var(--space-4);
  }

  .icon-wrap {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: var(--danger-soft);
    color: var(--danger);
    flex-shrink: 0;
  }

  h2 {
    font-size: var(--fs-lg);
    font-weight: 650;
    margin-bottom: 6px;
  }

  p {
    color: var(--muted);
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    padding: var(--space-4) var(--space-6) var(--space-5);
  }
</style>
