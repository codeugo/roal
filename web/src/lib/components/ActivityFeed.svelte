<script lang="ts">
  import { app } from '../state/app.svelte';
  import type { ActivityEntry } from '../state/reducer';
  import { formatClock, formatRelative } from '../format';
  import { i18n, t } from '../i18n/index.svelte';
  import Icon, { type IconName } from './Icon.svelte';

  const entries = $derived(app.ui.activity);

  const ICON: Record<ActivityEntry['level'], IconName> = {
    info: 'info',
    success: 'checkCircle',
    warning: 'alert',
    error: 'alertCircle',
  };

  function message(e: ActivityEntry): string {
    if (e.kind === 'notice') return e.subject ?? '';
    return t(`activity.${e.kind}`, { subject: e.subject ?? '' });
  }

  function detail(e: ActivityEntry): string | null {
    if (e.kind === 'torrentRemoved' && e.reason) return t(`reason.${e.reason}`);
    if (e.kind === 'announceFailed') return e.detail ?? null;
    return null;
  }
</script>

<section class="card activity" aria-labelledby="activity-title">
  <div class="head">
    <h2 id="activity-title"><Icon name="activity" size={15} />{t('activity.title')}</h2>
    {#if entries.length > 0}
      <button class="btn btn-ghost btn-sm" type="button" onclick={() => app.clearActivity()}>
        {t('activity.clear')}
      </button>
    {/if}
  </div>
  {#if entries.length === 0}
    <p class="empty">{t('activity.empty')}</p>
  {:else}
    <ol class="feed" aria-live="polite" aria-relevant="additions">
      {#each entries as e (e.id)}
        {@const d = detail(e)}
        <li class="entry {e.level}">
          <span class="badge"><Icon name={ICON[e.level]} size={14} /></span>
          <div class="body">
            <p class="msg">{message(e)}</p>
            {#if d}<p class="detail" title={d}>{d}</p>{/if}
          </div>
          <time
            class="when num"
            datetime={new Date(e.at).toISOString()}
            title={formatClock(e.at, i18n.locale)}
          >
            {formatRelative(e.at, app.now, i18n.locale)}
          </time>
        </li>
      {/each}
    </ol>
  {/if}
</section>

<style>
  .activity {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    height: 52px;
    flex-shrink: 0;
    padding: 0 var(--space-3) 0 var(--space-5);
    border-bottom: 1px solid var(--line);
  }

  h2 {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: var(--fs-md);
    font-weight: 650;
  }

  h2 :global(.icon) {
    color: var(--coral);
  }

  .empty {
    padding: var(--space-6) var(--space-5);
    color: var(--muted);
    font-size: var(--fs-sm);
  }

  .feed {
    flex: 1;
    min-height: 0;
    margin: 0;
    padding: var(--space-2) 0;
    list-style: none;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  .entry {
    display: grid;
    grid-template-columns: auto 1fr auto;
    align-items: start;
    gap: var(--space-3);
    padding: 8px var(--space-5);
    animation: rise-in 240ms var(--ease);
  }

  .badge {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    margin-top: 1px;
    border-radius: 50%;
    background: var(--info-soft);
    color: var(--info);
  }

  .success .badge {
    background: var(--ok-soft);
    color: var(--ok);
  }

  .warning .badge {
    background: var(--warn-soft);
    color: var(--warn);
  }

  .error .badge {
    background: var(--danger-soft);
    color: var(--danger);
  }

  .body {
    min-width: 0;
  }

  .msg {
    font-size: var(--fs-sm);
    line-height: 1.4;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .detail {
    margin-top: 1px;
    font-size: var(--fs-xs);
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .error .detail {
    color: var(--danger);
  }

  .when {
    font-size: var(--fs-xs);
    color: var(--faint);
    white-space: nowrap;
    margin-top: 2px;
  }
</style>
