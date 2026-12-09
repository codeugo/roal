<!-- Live upload-speed sparkline: hand-drawn SVG, time-based x axis, crosshair + tooltip on hover. -->
<script lang="ts">
  import type { SpeedSample } from '../state/reducer';
  import { SPEED_WINDOW_MS } from '../state/reducer';
  import { formatRelative, formatSpeed } from '../format';
  import { i18n, t } from '../i18n/index.svelte';

  interface Props {
    samples: SpeedSample[];
    now: number;
    height?: number;
  }

  let { samples, now, height = 72 }: Props = $props();
  const uid = $props.id();

  let width = $state(0);
  let hoverX = $state<number | null>(null);

  const PAD_TOP = 8;
  const PAD_BOTTOM = 2;

  const geometry = $derived.by(() => {
    if (width <= 0 || samples.length === 0) return null;
    const first = samples[0]!;
    const tMax = now;
    // Fill the width with whatever history we have (≥ 30 s), up to the 5-minute window.
    const tMin = Math.min(Math.max(now - SPEED_WINDOW_MS, first.t), now - 30_000);
    const span = Math.max(1, tMax - tMin);
    const peak = samples.reduce((m, s) => (s.t >= tMin ? Math.max(m, s.v) : m), 0);
    const yMax = Math.max(peak * 1.18, 1);
    const plotH = height - PAD_TOP - PAD_BOTTOM;
    const x = (tm: number) => ((Math.max(tm, tMin) - tMin) / span) * width;
    const y = (v: number) => PAD_TOP + plotH - (v / yMax) * plotH;
    const pts = samples.map((s) => ({ x: x(s.t), y: y(s.v), s }));
    const last = samples[samples.length - 1]!;
    // The latest value holds until the next sample arrives.
    pts.push({ x: width, y: y(last.v), s: { t: now, v: last.v } });
    const line = pts.map((p, i) => `${i === 0 ? 'M' : 'L'}${p.x.toFixed(1)} ${p.y.toFixed(1)}`).join('');
    const baseY = height - PAD_BOTTOM;
    const area = `${line}L${width} ${baseY}L${pts[0]!.x.toFixed(1)} ${baseY}Z`;
    return { pts, line, area, peak, last, baseY };
  });

  const hovered = $derived.by(() => {
    if (hoverX === null || !geometry) return null;
    let best = geometry.pts[0]!;
    for (const p of geometry.pts) if (Math.abs(p.x - hoverX) < Math.abs(best.x - hoverX)) best = p;
    return best;
  });

  const summary = $derived(
    t('stats.sparkline', {
      current: formatSpeed(geometry?.last.v ?? 0, i18n.locale),
      peak: formatSpeed(geometry?.peak ?? 0, i18n.locale),
    }),
  );

  function onMove(e: PointerEvent) {
    const rect = (e.currentTarget as SVGElement).getBoundingClientRect();
    hoverX = e.clientX - rect.left;
  }
</script>

<div class="spark" bind:clientWidth={width} style:height="{height}px">
  {#if geometry}
    <svg
      {width}
      {height}
      viewBox="0 0 {width} {height}"
      role="img"
      aria-label={summary}
      onpointermove={onMove}
      onpointerleave={() => (hoverX = null)}
    >
      <defs>
        <linearGradient id="stroke-{uid}" x1="0" x2="1" y1="0" y2="0">
          <stop offset="0" stop-color="#FFB347" />
          <stop offset="0.55" stop-color="#FF6B5E" />
          <stop offset="1" stop-color="#7C5CFF" />
        </linearGradient>
        <linearGradient id="fill-{uid}" x1="0" x2="0" y1="0" y2="1">
          <stop offset="0" stop-color="#FF6B5E" stop-opacity="0.28" />
          <stop offset="1" stop-color="#7C5CFF" stop-opacity="0" />
        </linearGradient>
      </defs>
      <line class="baseline" x1="0" x2={width} y1={geometry.baseY} y2={geometry.baseY} />
      <path d={geometry.area} fill="url(#fill-{uid})" />
      <path
        d={geometry.line}
        fill="none"
        stroke="url(#stroke-{uid})"
        stroke-width="2"
        stroke-linejoin="round"
        stroke-linecap="round"
      />
      {#if hovered}
        <line class="crosshair" x1={hovered.x} x2={hovered.x} y1="0" y2={geometry.baseY} />
        <circle class="marker" cx={hovered.x} cy={hovered.y} r="4" />
      {:else}
        {@const end = geometry.pts[geometry.pts.length - 1]!}
        <circle class="marker live" cx={end.x - 4} cy={end.y} r="4" />
      {/if}
    </svg>
    {#if hovered}
      <div
        class="tip"
        style:left="{Math.min(Math.max(hovered.x, 60), width - 60)}px"
        style:top="{Math.max(hovered.y - 10, 0)}px"
        aria-hidden="true"
      >
        <strong class="num">{formatSpeed(hovered.s.v, i18n.locale)}</strong>
        <span>{formatRelative(hovered.s.t, now, i18n.locale)}</span>
      </div>
    {/if}
  {/if}
</div>

<style>
  .spark {
    position: relative;
    width: 100%;
  }

  svg {
    display: block;
    overflow: visible;
    touch-action: pan-y;
  }

  .baseline {
    stroke: var(--line);
    stroke-width: 1;
  }

  .crosshair {
    stroke: var(--faint);
    stroke-width: 1;
    stroke-dasharray: 3 3;
  }

  .marker {
    fill: var(--coral);
    stroke: var(--surface);
    stroke-width: 2;
  }

  .marker.live {
    fill: var(--violet);
  }

  .tip {
    position: absolute;
    transform: translate(-50%, -100%);
    display: grid;
    gap: 1px;
    padding: 6px 10px;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-sm);
    background: var(--surface-2);
    box-shadow: var(--shadow-2);
    font-size: var(--fs-xs);
    color: var(--muted);
    white-space: nowrap;
    pointer-events: none;
    text-align: center;
  }

  .tip strong {
    color: var(--text);
    font-size: var(--fs-sm);
  }
</style>
