<!--
  Window-wide drag-and-drop of .torrent files. In the browser this uses HTML5 drag events; in
  the desktop app the webview intercepts OS file drops, so the transport's native listener is
  used instead and paths are handed to `add_torrent_paths`.
-->
<script lang="ts">
  import { app } from '../state/app.svelte';
  import { t } from '../i18n/index.svelte';
  import Icon from './Icon.svelte';

  interface Props {
    enabled: boolean;
  }

  let { enabled }: Props = $props();
  let active = $state(false);
  let depth = 0;

  const hasFiles = (e: DragEvent) => !!e.dataTransfer && Array.from(e.dataTransfer.types).includes('Files');

  $effect(() => {
    if (!enabled) return;

    const onEnter = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      depth += 1;
      active = true;
    };
    const onOver = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
    };
    const onLeave = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      depth = Math.max(0, depth - 1);
      if (depth === 0) active = false;
    };
    const onDrop = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      depth = 0;
      active = false;
      const files = Array.from(e.dataTransfer?.files ?? []);
      if (files.length) void app.addFiles(files);
    };

    window.addEventListener('dragenter', onEnter);
    window.addEventListener('dragover', onOver);
    window.addEventListener('dragleave', onLeave);
    window.addEventListener('drop', onDrop);

    let unlistenNative: (() => void) | null = null;
    let disposed = false;
    app.transport
      ?.listenNativeDrop?.({
        onHover: (on) => (active = on),
        onDrop: (paths) => void app.addPaths(paths),
      })
      .then((un) => {
        if (disposed) un();
        else unlistenNative = un;
      })
      .catch(() => {});

    return () => {
      disposed = true;
      window.removeEventListener('dragenter', onEnter);
      window.removeEventListener('dragover', onOver);
      window.removeEventListener('dragleave', onLeave);
      window.removeEventListener('drop', onDrop);
      unlistenNative?.();
    };
  });
</script>

{#if active}
  <div class="overlay" aria-hidden="true">
    <div class="target">
      <div class="icon-ring"><Icon name="upload" size={30} /></div>
      <p class="title">{t('add.dropTitle')}</p>
      <p class="sub">{t('add.dropBody')}</p>
    </div>
  </div>
{/if}

<style>
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 80;
    display: grid;
    place-items: center;
    padding: var(--space-6);
    background: var(--overlay);
    backdrop-filter: blur(6px);
    pointer-events: none;
    animation: fade-in 120ms var(--ease);
  }

  .target {
    position: relative;
    display: grid;
    justify-items: center;
    gap: var(--space-2);
    width: min(560px, 100%);
    padding: 56px var(--space-6);
    border-radius: 24px;
    background: var(--surface);
    text-align: center;
    box-shadow: var(--shadow-2);
  }

  /* Gradient dashed-look border. */
  .target::before {
    content: '';
    position: absolute;
    inset: 0;
    padding: 2px;
    border-radius: inherit;
    background: var(--gradient-diag);
    -webkit-mask:
      linear-gradient(#000 0 0) content-box,
      linear-gradient(#000 0 0);
    mask:
      linear-gradient(#000 0 0) content-box,
      linear-gradient(#000 0 0);
    -webkit-mask-composite: xor;
    mask-composite: exclude;
  }

  .icon-ring {
    display: grid;
    place-items: center;
    width: 72px;
    height: 72px;
    margin-bottom: var(--space-2);
    border-radius: 50%;
    background: var(--gradient-diag);
    color: var(--on-gradient);
  }

  .title {
    font-size: var(--fs-xl);
    font-weight: 650;
  }

  .sub {
    color: var(--muted);
  }
</style>
