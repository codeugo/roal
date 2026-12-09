<script lang="ts">
  import { toasts, type ToastKind } from '../toasts.svelte';
  import { t } from '../i18n/index.svelte';
  import Icon, { type IconName } from './Icon.svelte';

  const ICON: Record<ToastKind, IconName> = {
    success: 'checkCircle',
    info: 'info',
    warning: 'alert',
    error: 'alertCircle',
  };
</script>

<div class="toasts" role="region" aria-label={t('toast.region')}>
  <ol aria-live="polite">
    {#each toasts.items as toast (toast.id)}
      <li
        class="toast {toast.kind}"
        role={toast.kind === 'error' ? 'alert' : 'status'}
        onmouseenter={() => toasts.hold(toast.id)}
        onmouseleave={() => toasts.release(toast.id)}
        onfocusin={() => toasts.hold(toast.id)}
        onfocusout={() => toasts.release(toast.id)}
      >
        <span class="icon-wrap"><Icon name={ICON[toast.kind]} size={16} /></span>
        <p>{toast.message}</p>
        <button
          class="icon-btn sm"
          type="button"
          aria-label={t('toast.dismiss')}
          onclick={() => toasts.dismiss(toast.id)}
        >
          <Icon name="x" size={14} />
        </button>
      </li>
    {/each}
  </ol>
</div>

<style>
  .toasts {
    position: fixed;
    right: max(var(--space-5), env(safe-area-inset-right));
    bottom: max(var(--space-5), env(safe-area-inset-bottom));
    z-index: 60;
    width: min(400px, calc(100vw - 2 * var(--space-4)));
    pointer-events: none;
  }

  ol {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .toast {
    display: grid;
    grid-template-columns: auto 1fr auto;
    align-items: start;
    gap: var(--space-3);
    padding: 10px 6px 10px 14px;
    border: 1px solid var(--line-strong);
    border-left: 3px solid var(--info);
    border-radius: var(--r);
    background: var(--surface-2);
    box-shadow: var(--shadow-2);
    pointer-events: auto;
    animation: slide-in-right 220ms var(--ease);
  }

  .toast p {
    padding-top: 1px;
    font-size: var(--fs-sm);
    line-height: 1.45;
    overflow-wrap: anywhere;
  }

  .icon-wrap {
    padding-top: 2px;
    color: var(--info);
  }

  .success {
    border-left-color: var(--ok);
  }

  .success .icon-wrap {
    color: var(--ok);
  }

  .warning {
    border-left-color: var(--warn);
  }

  .warning .icon-wrap {
    color: var(--warn);
  }

  .error {
    border-left-color: var(--danger);
  }

  .error .icon-wrap {
    color: var(--danger);
  }

  @media (max-width: 640px) {
    .toasts {
      right: var(--space-4);
      left: var(--space-4);
      width: auto;
    }
  }
</style>
