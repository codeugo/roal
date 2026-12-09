<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { app } from '../state/app.svelte';
  import { ApiError, type Config, type DesktopSettings } from '../api';
  import { sameConfig, toForm, validateConfig, type ConfigForm } from '../validation';
  import { i18n, LOCALES, t, type MessageKey } from '../i18n/index.svelte';
  import { prefs, type ThemePref } from '../prefs.svelte';
  import { toasts } from '../toasts.svelte';
  import { isLocale } from '../i18n/dict';
  import Icon, { type IconName } from './Icon.svelte';
  import ClientPicker from './ClientPicker.svelte';
  import Switch from './Switch.svelte';

  interface Props {
    open: boolean;
    onClose: () => void;
  }

  let { open, onClose }: Props = $props();
  let dialog = $state<HTMLDialogElement>();

  const EMPTY: Config = {
    minUploadRate: 0,
    maxUploadRate: 0,
    simultaneousSeed: 1,
    client: '',
    keepTorrentWithZeroLeechers: true,
    uploadRatioTarget: -1,
    proxy: null,
  };

  let base = $state.raw<Config>(app.ui.config ?? EMPTY);
  let form = $state<ConfigForm>(toForm(app.ui.config ?? EMPTY));
  let submitted = $state(false);
  let touched = $state<Partial<Record<keyof ConfigForm, boolean>>>({});
  let saving = $state(false);
  let serverError = $state<string | null>(null);

  const validation = $derived(validateConfig(form, app.ui.availableClients));
  const dirty = $derived(JSON.stringify(form) !== JSON.stringify(toForm(base)));
  const clientOrProxyChanged = $derived(
    form.client !== base.client || (form.proxy.trim() || null) !== (base.proxy ?? null),
  );

  function err(key: keyof ConfigForm): string | null {
    const e = validation.errors[key];
    // The min/max relation is reported under max as soon as either bound was edited.
    const crossField = e === 'v.minAboveMax' && touched.minUploadRate;
    return e && (submitted || touched[key] || crossField) ? t(e) : null;
  }

  // Follow server-side changes while the user has nothing pending.
  $effect(() => {
    const cfg = app.ui.config;
    if (!cfg) return;
    untrack(() => {
      if (!dirty || sameConfig(cfg, base)) {
        base = cfg;
        form = toForm(cfg);
      }
    });
  });

  $effect(() => {
    if (!dialog) return;
    if (open && !dialog.open) {
      dialog.showModal();
      serverError = null;
    } else if (!open && dialog.open) dialog.close();
  });

  function touch(key: keyof ConfigForm) {
    touched = { ...touched, [key]: true };
  }

  function reset() {
    form = toForm(base);
    touched = {};
    submitted = false;
    serverError = null;
  }

  async function save(e: SubmitEvent) {
    e.preventDefault();
    submitted = true;
    serverError = null;
    const { config } = validation;
    if (!config) {
      await tick();
      dialog?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
      return;
    }
    saving = true;
    try {
      const applied = await app.saveConfig(config);
      base = applied;
      form = toForm(applied);
      touched = {};
      submitted = false;
      toasts.push('success', t('settings.saved'));
    } catch (error) {
      serverError = (error as Error).message;
    } finally {
      saving = false;
    }
  }

  // Desktop app only: shell settings, applied immediately (not part of the config form).
  const DESKTOP_TOGGLES: { key: keyof DesktopSettings; label: MessageKey; hint: MessageKey }[] = [
    { key: 'launchAtLogin', label: 'settings.launchAtLogin', hint: 'settings.launchAtLoginHint' },
    { key: 'startMinimized', label: 'settings.startMinimized', hint: 'settings.startMinimizedHint' },
    { key: 'seedOnLaunch', label: 'settings.seedOnLaunch', hint: 'settings.seedOnLaunchHint' },
  ];
  let desktop = $state<DesktopSettings | null>(null);
  let desktopSaving = $state(false);

  // Re-read on every opening: the OS-level login item can change outside the app.
  $effect(() => {
    const transport = app.transport;
    if (!open || !transport?.getDesktopSettings) return;
    transport
      .getDesktopSettings()
      .then((settings) => (desktop = settings))
      .catch((error: unknown) =>
        toasts.push('error', t('settings.desktopFailed', { message: ApiError.from(error).message })),
      );
  });

  async function setDesktop(key: keyof DesktopSettings, value: boolean) {
    const transport = app.transport;
    if (!desktop || !transport?.setDesktopSettings) return;
    desktopSaving = true;
    try {
      desktop = await transport.setDesktopSettings({ ...desktop, [key]: value });
    } catch (error) {
      toasts.push('error', t('settings.desktopFailed', { message: ApiError.from(error).message }));
    } finally {
      desktopSaving = false;
    }
  }

  const THEMES: { value: ThemePref; icon: IconName }[] = [
    { value: 'dark', icon: 'moon' },
    { value: 'light', icon: 'sun' },
    { value: 'system', icon: 'monitor' },
  ];

  function onThemeKey(e: KeyboardEvent, index: number) {
    const delta =
      e.key === 'ArrowRight' || e.key === 'ArrowDown'
        ? 1
        : e.key === 'ArrowLeft' || e.key === 'ArrowUp'
          ? -1
          : 0;
    if (!delta) return;
    e.preventDefault();
    const next = THEMES[(index + delta + THEMES.length) % THEMES.length]!;
    prefs.setTheme(next.value);
    (e.currentTarget as HTMLElement).parentElement?.querySelectorAll('button')[THEMES.indexOf(next)]?.focus();
  }
</script>

<dialog
  bind:this={dialog}
  class="drawer"
  aria-labelledby="settings-title"
  onclose={() => open && onClose()}
  onclick={(e) => e.target === dialog && onClose()}
>
  <div class="panel">
    <header class="top">
      <h2 id="settings-title">{t('settings.title')}</h2>
      <button class="icon-btn" type="button" aria-label={t('settings.close')} onclick={onClose}>
        <Icon name="x" size={18} />
      </button>
    </header>

    <div class="scroll">
      <form id="config-form" novalidate onsubmit={save}>
        <section class="section">
          <div class="section-head">
            <h3>{t('settings.session')}</h3>
            <p>{t('settings.sessionHint')}</p>
          </div>

          <div class="row-2">
            <div class="field">
              <label class="field-label" for="minRate">{t('settings.minRate')}</label>
              <div class="input-affix">
                <input
                  id="minRate"
                  class="input num"
                  type="text"
                  inputmode="numeric"
                  bind:value={form.minUploadRate}
                  onblur={() => touch('minUploadRate')}
                  aria-invalid={!!err('minUploadRate')}
                  aria-describedby="rate-hint minRate-err"
                />
                <span class="affix">{i18n.locale === 'fr' ? 'ko/s' : 'kB/s'}</span>
              </div>
              {#if err('minUploadRate')}<span class="field-error" id="minRate-err">
                  {err('minUploadRate')}
                </span>{/if}
            </div>
            <div class="field">
              <label class="field-label" for="maxRate">{t('settings.maxRate')}</label>
              <div class="input-affix">
                <input
                  id="maxRate"
                  class="input num"
                  type="text"
                  inputmode="numeric"
                  bind:value={form.maxUploadRate}
                  onblur={() => touch('maxUploadRate')}
                  aria-invalid={!!err('maxUploadRate')}
                  aria-describedby="rate-hint maxRate-err"
                />
                <span class="affix">{i18n.locale === 'fr' ? 'ko/s' : 'kB/s'}</span>
              </div>
              {#if err('maxUploadRate')}<span class="field-error" id="maxRate-err">
                  {err('maxUploadRate')}
                </span>{/if}
            </div>
          </div>
          <p class="field-hint" id="rate-hint">{t('settings.rateHint')}</p>

          <div class="field narrow">
            <label class="field-label" for="seeds">{t('settings.seeds')}</label>
            <input
              id="seeds"
              class="input num"
              type="text"
              inputmode="numeric"
              bind:value={form.simultaneousSeed}
              onblur={() => touch('simultaneousSeed')}
              aria-invalid={!!err('simultaneousSeed')}
              aria-describedby="seeds-hint seeds-err"
            />
            <span class="field-hint" id="seeds-hint">{t('settings.seedsHint')}</span>
            {#if err('simultaneousSeed')}<span class="field-error" id="seeds-err">
                {err('simultaneousSeed')}
              </span>{/if}
          </div>

          <div class="field">
            <label class="field-label" for="client">{t('settings.client')}</label>
            <ClientPicker
              id="client"
              value={form.client}
              clients={app.ui.availableClients}
              invalid={!!err('client')}
              describedBy="client-hint client-err"
              onChange={(file) => {
                form.client = file;
                touch('client');
              }}
            />
            <span class="field-hint" id="client-hint">
              {t('settings.clientHint')}
              {t('settings.clientCount', { count: app.ui.availableClients.length })}
            </span>
            {#if err('client')}<span class="field-error" id="client-err">{err('client')}</span>{/if}
          </div>
        </section>

        <section class="section">
          <div class="section-head">
            <h3>{t('settings.rules')}</h3>
          </div>

          <div class="toggle-row">
            <div>
              <span class="field-label" id="keepZero-label">{t('settings.keepZero')}</span>
              <p class="field-hint" id="keepZero-hint">{t('settings.keepZeroHint')}</p>
            </div>
            <Switch
              checked={form.keepTorrentWithZeroLeechers}
              labelledBy="keepZero-label"
              describedBy="keepZero-hint"
              onChange={(v) => (form.keepTorrentWithZeroLeechers = v)}
            />
          </div>

          <div class="field">
            <div class="label-row">
              <label class="field-label" for="ratio">{t('settings.ratio')}</label>
              <span class="inline-switch">
                <span id="ratioUnlimited-label">{t('settings.ratioUnlimited')}</span>
                <Switch
                  checked={form.ratioUnlimited}
                  labelledBy="ratioUnlimited-label"
                  onChange={(v) => {
                    form.ratioUnlimited = v;
                    if (!v && !form.uploadRatioTarget) form.uploadRatioTarget = '2';
                  }}
                />
              </span>
            </div>
            <div class="input-affix narrow">
              <input
                id="ratio"
                class="input num"
                type="text"
                inputmode="decimal"
                disabled={form.ratioUnlimited}
                placeholder={form.ratioUnlimited ? '∞' : '2.0'}
                bind:value={form.uploadRatioTarget}
                onblur={() => touch('uploadRatioTarget')}
                aria-invalid={!!err('uploadRatioTarget')}
                aria-describedby="ratio-hint ratio-err"
              />
            </div>
            <span class="field-hint" id="ratio-hint">{t('settings.ratioHint')}</span>
            {#if err('uploadRatioTarget')}<span class="field-error" id="ratio-err">
                {err('uploadRatioTarget')}
              </span>{/if}
          </div>
        </section>

        <section class="section">
          <div class="section-head">
            <h3>{t('settings.network')}</h3>
          </div>
          <div class="field">
            <label class="field-label" for="proxy">{t('settings.proxy')}</label>
            <input
              id="proxy"
              class="input mono"
              type="url"
              inputmode="url"
              autocomplete="off"
              spellcheck="false"
              placeholder={t('settings.proxyPlaceholder')}
              bind:value={form.proxy}
              onblur={() => touch('proxy')}
              aria-invalid={!!err('proxy')}
              aria-describedby="proxy-hint proxy-err"
            />
            <span class="field-hint" id="proxy-hint">{t('settings.proxyHint')}</span>
            {#if err('proxy')}<span class="field-error" id="proxy-err">{err('proxy')}</span>{/if}
          </div>
        </section>
      </form>

      <section class="section">
        <div class="section-head">
          <h3>{t('settings.interface')}</h3>
          <p>{t('settings.interfaceHint')}</p>
        </div>
        <div class="pref-row">
          <span class="field-label" id="theme-label">{t('settings.theme')}</span>
          <div class="segmented" role="radiogroup" aria-labelledby="theme-label">
            {#each THEMES as th, i (th.value)}
              <button
                type="button"
                role="radio"
                aria-checked={prefs.theme === th.value}
                tabindex={prefs.theme === th.value ? 0 : -1}
                onclick={() => prefs.setTheme(th.value)}
                onkeydown={(e) => onThemeKey(e, i)}
              >
                <Icon name={th.icon} size={14} />
                {t(`settings.theme.${th.value}`)}
              </button>
            {/each}
          </div>
        </div>
        <div class="pref-row">
          <label class="field-label" for="language">{t('settings.language')}</label>
          <select
            id="language"
            class="input lang"
            value={i18n.locale}
            onchange={(e) => {
              const v = e.currentTarget.value;
              if (isLocale(v)) i18n.set(v);
            }}
          >
            {#each LOCALES as l (l.code)}
              <option value={l.code}>{l.label}</option>
            {/each}
          </select>
        </div>
      </section>

      {#if app.transport?.getDesktopSettings}
        <section class="section">
          <div class="section-head">
            <h3>{t('settings.desktop')}</h3>
            <p>{t('settings.desktopHint')}</p>
          </div>
          {#each DESKTOP_TOGGLES as item (item.key)}
            <div class="toggle-row">
              <div>
                <span class="field-label" id="desktop-{item.key}-label">{t(item.label)}</span>
                <p class="field-hint" id="desktop-{item.key}-hint">{t(item.hint)}</p>
              </div>
              <Switch
                checked={desktop?.[item.key] ?? false}
                disabled={!desktop || desktopSaving}
                labelledBy="desktop-{item.key}-label"
                describedBy="desktop-{item.key}-hint"
                onChange={(v) => setDesktop(item.key, v)}
              />
            </div>
          {/each}
        </section>
      {/if}

      <section class="section about">
        <div class="section-head">
          <h3>{t('settings.about')}</h3>
        </div>
        <dl>
          <dt>{t('settings.version')}</dt>
          <dd class="mono">{app.appInfo?.version ?? (app.ui.version || '—')}</dd>
          <dt>{t('settings.transport')}</dt>
          <dd>{app.kind ? t(`settings.transport.${app.kind}`) : '—'}</dd>
          {#if app.appInfo}
            <dt>{t('settings.dataDir')}</dt>
            <dd class="mono path" title={app.appInfo.dataDir}>{app.appInfo.dataDir}</dd>
          {/if}
        </dl>
        <div class="about-actions">
          {#if app.transport?.openDataDir}
            <button class="btn btn-sm" type="button" onclick={() => app.openDataDir()}>
              <Icon name="folder" size={14} />
              {t('settings.openDataDir')}
            </button>
          {/if}
          {#if app.kind === 'http'}
            <button
              class="btn btn-sm btn-ghost danger-text"
              type="button"
              onclick={() => {
                onClose();
                app.signOut();
              }}
            >
              <Icon name="logout" size={14} />
              {t('settings.signOut')}
            </button>
          {/if}
        </div>
      </section>
    </div>

    <footer class="bottom">
      {#if serverError}
        <p class="server-error" role="alert">
          <Icon name="alertCircle" size={15} />
          <span>{t('settings.serverError', { message: serverError })}</span>
        </p>
      {:else if dirty && clientOrProxyChanged && app.ui.seeding}
        <p class="note"><Icon name="info" size={14} />{t('settings.restartNote')}</p>
      {:else if dirty}
        <p class="note"><span class="dirty-dot"></span>{t('settings.unsaved')}</p>
      {/if}
      <div class="buttons">
        <button class="btn btn-ghost" type="button" onclick={reset} disabled={!dirty || saving}>
          {t('settings.reset')}
        </button>
        <button
          class="btn btn-primary"
          type="submit"
          form="config-form"
          disabled={!dirty || saving || !app.ui.synced}
        >
          {saving ? t('settings.saving') : t('settings.save')}
        </button>
      </div>
    </footer>
  </div>
</dialog>

<style>
  .drawer {
    position: fixed;
    inset: 0 0 0 auto;
    width: min(500px, 100vw);
    max-width: 100vw;
    height: 100dvh;
    max-height: 100dvh;
    margin: 0;
    border-width: 0 0 0 1px;
    border-radius: 0;
    animation: slide-in-right 220ms var(--ease);
  }

  .panel {
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: var(--header-h);
    flex-shrink: 0;
    padding: 0 var(--space-4) 0 var(--space-6);
    border-bottom: 1px solid var(--line);
  }

  .top h2 {
    font-size: var(--fs-xl);
    font-weight: 650;
  }

  .scroll {
    flex: 1;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  .section {
    display: grid;
    gap: var(--space-4);
    padding: var(--space-6);
    border-bottom: 1px solid var(--line);
  }

  .section:last-child {
    border-bottom: 0;
  }

  .section-head {
    display: grid;
    gap: 4px;
  }

  .section-head h3 {
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: 0.07em;
    text-transform: uppercase;
    background: var(--gradient);
    -webkit-background-clip: text;
    background-clip: text;
    color: transparent;
    justify-self: start;
  }

  .section-head p {
    font-size: var(--fs-sm);
    color: var(--muted);
  }

  .row-2 {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-4);
  }

  .row-2 + .field-hint {
    margin-top: calc(-1 * var(--space-2));
  }

  .narrow {
    max-width: 180px;
  }

  .field.narrow {
    max-width: none;
  }

  .field.narrow > .input {
    max-width: 180px;
  }

  .toggle-row {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--space-4);
  }

  .toggle-row .field-hint {
    margin-top: 2px;
  }

  .label-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }

  .inline-switch {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--fs-sm);
    color: var(--muted);
  }

  .input:disabled {
    opacity: 0.55;
    cursor: not-allowed;
  }

  .pref-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    flex-wrap: wrap;
  }

  .lang {
    width: auto;
    min-width: 160px;
  }

  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 8px var(--space-4);
    margin: 0;
    font-size: var(--fs-sm);
  }

  dt {
    color: var(--muted);
  }

  dd {
    margin: 0;
    min-width: 0;
    text-align: right;
  }

  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .about-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .danger-text {
    color: var(--danger);
  }

  .bottom {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    flex-wrap: wrap;
    flex-shrink: 0;
    padding: var(--space-4) var(--space-6);
    padding-bottom: max(var(--space-4), env(safe-area-inset-bottom));
    border-top: 1px solid var(--line);
    background: var(--surface);
  }

  .buttons {
    display: flex;
    gap: var(--space-2);
    margin-left: auto;
  }

  .note,
  .server-error {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: var(--fs-sm);
    color: var(--muted);
    min-width: 0;
  }

  .server-error {
    flex-basis: 100%;
    align-items: flex-start;
    padding: 10px 12px;
    border-radius: var(--r-sm);
    background: var(--danger-soft);
    color: var(--danger);
    font-weight: 550;
  }

  .server-error :global(.icon) {
    margin-top: 2px;
  }

  .dirty-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--sand);
  }

  @media (max-width: 520px) {
    .section {
      padding: var(--space-5) var(--space-4);
    }

    .top {
      padding-left: var(--space-4);
    }

    .bottom {
      padding-left: var(--space-4);
      padding-right: var(--space-4);
    }

    .row-2 {
      grid-template-columns: 1fr;
    }
  }
</style>
