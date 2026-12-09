<script lang="ts">
  import { app } from '../state/app.svelte';
  import { t } from '../i18n/index.svelte';

  const state = $derived(app.connection.state);
  const tone = $derived(
    state === 'open' ? 'ok' : state === 'connecting' || state === 'reconnecting' ? 'warn' : 'danger',
  );
  const label = $derived.by(() => {
    const c = app.connection;
    if (c.state === 'reconnecting' && c.retryAt) {
      const seconds = Math.max(0, Math.ceil((c.retryAt - app.now) / 1000));
      return seconds > 0 ? t('conn.reconnectingIn', { seconds }) : t('conn.reconnecting');
    }
    return t(`conn.${c.state}` as const);
  });
</script>

<span class="conn {tone}" role="status" aria-live="polite">
  <span class="dot" aria-hidden="true"></span>
  <span class="label">{label}</span>
</span>
{#if app.kind === 'mock'}
  <span class="pill accent demo">{t('conn.mock')}</span>
{/if}

<style>
  .conn {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 28px;
    padding: 0 12px 0 10px;
    border: 1px solid var(--line);
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--surface) 70%, transparent);
    font-size: var(--fs-sm);
    font-weight: 550;
    color: var(--muted);
    white-space: nowrap;
  }

  .dot {
    position: relative;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: currentColor;
  }

  .ok .dot {
    color: var(--ok);
    box-shadow: 0 0 0 3px var(--ok-soft);
  }

  .warn .dot {
    color: var(--warn);
    animation: pulse 1.2s ease-in-out infinite;
  }

  .danger .dot {
    color: var(--danger);
  }

  .demo {
    margin-left: 6px;
  }

  @media (max-width: 640px) {
    .conn {
      padding: 0;
      width: 28px;
      justify-content: center;
    }

    .label {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip: rect(0, 0, 0, 0);
    }

    .demo {
      display: none;
    }
  }
</style>
