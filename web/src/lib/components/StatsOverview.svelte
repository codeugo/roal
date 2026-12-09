<script lang="ts">
  import { app } from '../state/app.svelte';
  import { totalUploadedAt } from '../state/reducer';
  import { formatBytes, formatNumber, formatSpeed } from '../format';
  import { i18n, t } from '../i18n/index.svelte';
  import Icon from './Icon.svelte';
  import Sparkline from './Sparkline.svelte';

  const ui = $derived(app.ui);

  function split(formatted: string): [string, string] {
    const i = formatted.lastIndexOf(' ');
    return i < 0 ? [formatted, ''] : [formatted.slice(0, i), formatted.slice(i + 1)];
  }

  const speed = $derived(split(formatSpeed(ui.seeding ? ui.globalSpeed : 0, i18n.locale)));
  const uploaded = $derived(split(formatBytes(totalUploadedAt(ui, app.now), i18n.locale)));
  const activeCount = $derived(ui.torrents.reduce((n, tr) => n + (tr.active ? 1 : 0), 0));

  const swarm = $derived.by(() => {
    let seeders = 0;
    let leechers = 0;
    for (const tr of ui.torrents) {
      if (ui.seeding && !tr.active) continue;
      seeders += tr.seeders ?? 0;
      leechers += tr.leechers ?? 0;
    }
    return { seeders, leechers };
  });

  const range = $derived(
    ui.config
      ? t('stats.speedRange', {
          min: formatSpeed(ui.config.minUploadRate * 1000, i18n.locale, true),
          max: formatSpeed(ui.config.maxUploadRate * 1000, i18n.locale, true),
        })
      : '',
  );
</script>

<section class="overview" aria-label={t('stats.speed')}>
  <div class="card speed">
    <div class="speed-head">
      <h2 class="label">{t('stats.speed')}</h2>
      <span class="window">{t('stats.window')}</span>
    </div>
    <div class="hero">
      <span class="hero-value num">{speed[0]}</span>
      <span class="hero-unit">{speed[1]}</span>
    </div>
    <p class="sub">{ui.seeding ? range : t('stats.speedIdle')}</p>
    <div class="chart">
      <Sparkline samples={ui.speedHistory} now={app.now} />
    </div>
  </div>

  <div class="tiles">
    <div class="card tile">
      <div class="tile-head">
        <span class="tile-icon up"><Icon name="cloudUp" size={15} /></span>
        <h3 class="label">{t('stats.uploaded')}</h3>
      </div>
      <p class="tile-value num">{uploaded[0]}<span class="unit">{uploaded[1]}</span></p>
    </div>

    <div class="card tile">
      <div class="tile-head">
        <span class="tile-icon layers"><Icon name="layers" size={15} /></span>
        <h3 class="label">{t('stats.torrents')}</h3>
      </div>
      <p class="tile-value num">
        {formatNumber(activeCount, i18n.locale)}<span class="unit">
          / {formatNumber(ui.torrents.length, i18n.locale)}
        </span>
      </p>
      <p class="tile-sub">{t('stats.torrentsDetail', { active: activeCount, total: ui.torrents.length })}</p>
    </div>

    <div class="card tile">
      <div class="tile-head">
        <span class="tile-icon users"><Icon name="users" size={15} /></span>
        <h3 class="label">{t('stats.swarm')}</h3>
      </div>
      <p class="tile-value num swarm">
        <span>{formatNumber(swarm.seeders, i18n.locale)}<span class="unit">{t('stats.seeders')}</span></span>
        <span>
          {formatNumber(swarm.leechers, i18n.locale)}<span class="unit">{t('stats.leechers')}</span>
        </span>
      </p>
    </div>
  </div>
</section>

<style>
  .overview {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    min-width: 0;
  }

  .label {
    font-size: var(--fs-sm);
    font-weight: 600;
    color: var(--muted);
  }

  .speed {
    position: relative;
    overflow: hidden;
    padding: var(--space-5) var(--space-6) var(--space-4);
  }

  /* Faint brand gradient wash in the corner of the hero card. */
  .speed::before {
    content: '';
    position: absolute;
    inset: -40% -10% auto auto;
    width: 60%;
    height: 140%;
    background: radial-gradient(closest-side, rgb(124 92 255 / 0.12), transparent);
    pointer-events: none;
  }

  .speed-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-3);
  }

  .window {
    font-size: var(--fs-xs);
    color: var(--faint);
  }

  .hero {
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin-top: var(--space-2);
  }

  .hero-value {
    font-size: var(--fs-hero);
    font-weight: 650;
    letter-spacing: -0.03em;
    line-height: 1;
  }

  .hero-unit {
    font-size: var(--fs-xl);
    font-weight: 550;
    color: var(--muted);
  }

  .sub {
    margin-top: 6px;
    font-size: var(--fs-sm);
    color: var(--muted);
  }

  .chart {
    margin-top: var(--space-4);
  }

  .tiles {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--space-4);
  }

  .tile {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: var(--space-4) var(--space-5);
    min-width: 0;
  }

  .tile-head {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .tile-head .label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tile-icon {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 8px;
    flex-shrink: 0;
  }

  .tile-icon.up {
    color: var(--sand);
    background: rgb(255 179 71 / 0.13);
  }

  .tile-icon.layers {
    color: var(--coral);
    background: rgb(255 107 94 / 0.13);
  }

  .tile-icon.users {
    color: var(--accent);
    background: var(--accent-soft);
  }

  .tile-value {
    font-size: 1.5rem;
    font-weight: 650;
    letter-spacing: -0.02em;
    line-height: 1.15;
    white-space: nowrap;
  }

  .tile-value .unit {
    margin-left: 5px;
    font-size: var(--fs-md);
    font-weight: 550;
    color: var(--muted);
    letter-spacing: 0;
  }

  .swarm {
    display: flex;
    gap: var(--space-4);
    flex-wrap: wrap;
    row-gap: 0;
  }

  .tile-sub {
    font-size: var(--fs-xs);
    color: var(--faint);
  }

  @media (max-width: 640px) {
    .speed {
      padding: var(--space-4) var(--space-4) var(--space-3);
    }

    .tiles {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      gap: var(--space-3);
    }

    .tiles .tile:last-child {
      grid-column: 1 / -1;
    }

    .tile {
      padding: var(--space-3) var(--space-4);
    }

    .tile-value {
      font-size: 1.25rem;
    }

    .tile-sub {
      display: none;
    }
  }
</style>
