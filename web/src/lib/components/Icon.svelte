<!-- Minimal stroke icon set (24×24 grid, 2px strokes). Decorative unless `label` is given. -->
<script lang="ts" module>
  const c = (cx: number, cy: number, r: number) =>
    `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`;

  export const ICONS = {
    play: 'M7 4.5v15a1 1 0 0 0 1.5.86l12.5-7.5a1 1 0 0 0 0-1.72L8.5 3.64A1 1 0 0 0 7 4.5z',
    stop: 'M7 5h10a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z',
    plus: 'M5 12h14M12 5v14',
    x: 'M18 6 6 18M6 6l12 12',
    search: `${c(11, 11, 7)}M20 20l-3.8-3.8`,
    trash:
      'M3 6h18M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2M10 11v6M14 11v6',
    sliders: 'M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1M15 4v4M9 10v4M17 16v4',
    alert: 'M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0zM12 9v4M12 17h.01',
    alertCircle: `${c(12, 12, 10)}M12 7.5v5M12 16.5h.01`,
    check: 'M20 6 9 17l-5-5',
    checkCircle: `${c(12, 12, 10)}m8 12.5 2.8 2.8L16.5 9.5`,
    info: `${c(12, 12, 10)}M12 16.5v-5M12 7.5h.01`,
    chevronDown: 'm6 9 6 6 6-6',
    arrowUp: 'M12 19V5M5 12l7-7 7 7',
    arrowDown: 'M12 5v14M19 12l-7 7-7-7',
    sort: 'M7 4v16M3 8l4-4 4 4M17 20V4M13 16l4 4 4-4',
    users: `M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2${c(9, 7, 4)}M22 21v-2a4 4 0 0 0-3-3.9M16 3.1a4 4 0 0 1 0 7.8`,
    clock: `${c(12, 12, 10)}M12 6.5V12l3.5 2`,
    folder: 'M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z',
    refresh: 'M21 12a9 9 0 1 1-2.6-6.4L21 8M21 3v5h-5',
    upload: 'M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M17 8l-5-5-5 5M12 3v12',
    cloudUp: 'M4.2 15.5A6.5 6.5 0 1 1 15.6 9h1.9a4.5 4.5 0 0 1 2.3 8.4M12 13v8M15.5 16.5 12 13l-3.5 3.5',
    layers: 'm12 3 9.5 4.8L12 12.5 2.5 7.8zM2.5 16.5 12 21.2l9.5-4.7M2.5 12.2 12 17l9.5-4.8',
    sun: `${c(12, 12, 4)}M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4`,
    moon: 'M12 3a6.4 6.4 0 0 0 9 9 9 9 0 1 1-9-9z',
    monitor: 'M4 3h16a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM8 21h8M12 17v4',
    logout: 'M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4M16 17l5-5-5-5M21 12H9',
    eye: `M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z${c(12, 12, 3)}`,
    eyeOff:
      'M9.9 9.9a3 3 0 1 0 4.2 4.2M10.7 5.1A10.4 10.4 0 0 1 12 5c7 0 10 7 10 7a13.2 13.2 0 0 1-1.7 2.7M6.6 6.6A13.5 13.5 0 0 0 2 12s3 7 10 7a9.7 9.7 0 0 0 5.4-1.6M2 2l20 20',
    filePlus: 'M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8zM14 2v6h6M12 18v-6M9 15h6',
    activity: 'M22 12h-4l-3 9L9 3l-3 9H2',
    trendingUp: 'M22 7l-8.5 8.5-5-5L2 17M16 7h6v6',
    globe: `${c(12, 12, 10)}M2 12h20M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z`,
    power: 'M12 2v10M18.4 6.6a9 9 0 1 1-12.8 0',
    key: `${c(7.5, 15.5, 5.5)}M11.4 11.6 21 2M16 7l3 3M18.5 4.5l2 2`,
  } as const;

  export type IconName = keyof typeof ICONS;
</script>

<script lang="ts">
  interface Props {
    name: IconName;
    size?: number;
    label?: string;
    strokeWidth?: number;
    filled?: boolean;
  }

  let { name, size = 16, label, strokeWidth = 2, filled = false }: Props = $props();
</script>

<svg
  class="icon"
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill={filled ? 'currentColor' : 'none'}
  stroke="currentColor"
  stroke-width={strokeWidth}
  stroke-linecap="round"
  stroke-linejoin="round"
  role={label ? 'img' : undefined}
  aria-label={label}
  aria-hidden={label ? undefined : 'true'}
  focusable="false"
>
  <path d={ICONS[name]} />
</svg>

<style>
  .icon {
    display: block;
  }
</style>
