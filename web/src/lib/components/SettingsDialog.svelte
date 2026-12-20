<script lang="ts">
  import { tick } from 'svelte';
  import { app } from '../state/app.svelte';
  import { ApiError } from '../api';
  import { groupClients } from '../clients';
  import { sameConfig, toForm, validateConfig, type ConfigErrors, type ConfigForm } from '../validation';
  import { i18n, LOCALES, t, type LocaleChoice } from '../i18n/index.svelte';
  import { okFirst } from '../platform';
  import { theme, type ThemeChoice } from '../theme.svelte';

  interface Props {
    open: boolean;
    onClose: () => void;
  }

  let { open, onClose }: Props = $props();

  let dialog = $state<HTMLDialogElement>();
  let form = $state<ConfigForm | null>(null);
  let language = $state<LocaleChoice>('auto');
  let scheme = $state<ThemeChoice>('auto');
  let errors = $state<ConfigErrors>({});
  let serverError = $state<string | null>(null);
  let saving = $state(false);

  const groups = $derived(groupClients(app.ui.availableClients));
  // A configured profile that is no longer available is still shown, so the select keeps it.
  const missingClient = $derived(
    form && form.client && !app.ui.availableClients.includes(form.client) ? form.client : null,
  );

  $effect(() => {
    if (!dialog) return;
    if (open && !dialog.open) {
      const config = app.ui.config;
      form = config ? toForm(config) : null;
      language = i18n.choice;
      scheme = theme.choice;
      errors = {};
      serverError = null;
      saving = false;
      dialog.showModal();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  });

  function err(key: keyof ConfigForm): string | undefined {
    const k = errors[key];
    return k ? t(k) : undefined;
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    if (!form || saving) return;
    const { errors: found, config } = validateConfig(form, app.ui.availableClients);
    errors = found;
    serverError = null;
    if (!config) {
      await tick();
      dialog?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
      return;
    }
    if (language !== i18n.choice) i18n.set(language);
    if (scheme !== theme.choice) theme.set(scheme);
    if (app.ui.config && sameConfig(config, app.ui.config)) {
      onClose();
      return;
    }
    saving = true;
    try {
      await app.saveConfig(config);
      app.flash(t('settings.saved'));
      onClose();
    } catch (error) {
      serverError = t('settings.serverError', { message: ApiError.from(error).message });
    } finally {
      saving = false;
    }
  }

  function signOut() {
    onClose();
    app.signOut();
  }
</script>

<dialog bind:this={dialog} aria-labelledby="settings-title" onclose={onClose}>
  <form novalidate onsubmit={submit}>
    <h2 id="settings-title">{t('settings.title')}</h2>

    {#if form}
      <div class="grid">
        <label for="s-min">{t('settings.rate')}</label>
        <div>
          <div class="range" role="group" aria-label={t('settings.rate')}>
            <input
              id="s-min"
              class="short"
              type="number"
              inputmode="numeric"
              min="0"
              step="1"
              required
              value={form.minUploadRate}
              oninput={(e) => (form!.minUploadRate = e.currentTarget.value)}
              aria-label={t('settings.minRate')}
              aria-invalid={errors.minUploadRate ? 'true' : undefined}
              aria-describedby="s-rate-hint {errors.minUploadRate ? 's-min-err' : ''}"
            />
            <span aria-hidden="true">–</span>
            <input
              id="s-max"
              class="short"
              type="number"
              inputmode="numeric"
              min="0"
              step="1"
              required
              value={form.maxUploadRate}
              oninput={(e) => (form!.maxUploadRate = e.currentTarget.value)}
              aria-label={t('settings.maxRate')}
              aria-invalid={errors.maxUploadRate ? 'true' : undefined}
              aria-describedby="s-rate-hint {errors.maxUploadRate ? 's-max-err' : ''}"
            />
            <span aria-hidden="true">{t('settings.rateUnit')}</span>
          </div>
          {#if err('minUploadRate')}<p id="s-min-err" class="error">
              {t('settings.fieldError', {
                field: t('settings.minRate'),
                message: err('minUploadRate') ?? '',
              })}
            </p>{/if}
          {#if err('maxUploadRate')}<p id="s-max-err" class="error">
              {t('settings.fieldError', {
                field: t('settings.maxRate'),
                message: err('maxUploadRate') ?? '',
              })}
            </p>{/if}
          <p id="s-rate-hint" class="hint">{t('settings.rateHint')}</p>
        </div>

        <label for="s-seeds">{t('settings.seeds')}</label>
        <div>
          <input
            id="s-seeds"
            class="short"
            type="number"
            inputmode="numeric"
            min="1"
            step="1"
            required
            value={form.simultaneousSeed}
            oninput={(e) => (form!.simultaneousSeed = e.currentTarget.value)}
            aria-invalid={errors.simultaneousSeed ? 'true' : undefined}
            aria-describedby={errors.simultaneousSeed ? 's-seeds-err' : undefined}
          />
          {#if err('simultaneousSeed')}<p id="s-seeds-err" class="error">{err('simultaneousSeed')}</p>{/if}
        </div>

        <label for="s-client">{t('settings.client')}</label>
        <div>
          <select
            id="s-client"
            required
            bind:value={form.client}
            aria-invalid={errors.client ? 'true' : undefined}
            aria-describedby="s-next {errors.client ? 's-client-err' : ''}"
          >
            {#if missingClient}<option value={missingClient}>{missingClient}</option>{/if}
            {#each groups as g (g.family)}
              <optgroup label={g.label}>
                {#each g.clients as c (c.file)}<option value={c.file}>{c.label}</option>{/each}
              </optgroup>
            {/each}
          </select>
          {#if err('client')}<p id="s-client-err" class="error">{err('client')}</p>{/if}
        </div>

        <span></span>
        <label class="check">
          <input type="checkbox" bind:checked={form.keepTorrentWithZeroLeechers} />
          {t('settings.keepZero')}
        </label>

        <label for="s-ratio">{t('settings.ratio')}</label>
        <div>
          <div class="inline">
            <input
              id="s-ratio"
              class="short"
              type="number"
              inputmode="decimal"
              min="0"
              step="any"
              required={!form.ratioUnlimited}
              disabled={form.ratioUnlimited}
              value={form.uploadRatioTarget}
              oninput={(e) => (form!.uploadRatioTarget = e.currentTarget.value)}
              aria-invalid={errors.uploadRatioTarget ? 'true' : undefined}
              aria-describedby="s-ratio-hint {errors.uploadRatioTarget ? 's-ratio-err' : ''}"
            />
            <label class="check">
              <input type="checkbox" bind:checked={form.ratioUnlimited} />
              {t('settings.ratioUnlimited')}
            </label>
          </div>
          {#if err('uploadRatioTarget')}<p id="s-ratio-err" class="error">{err('uploadRatioTarget')}</p>{/if}
          <p id="s-ratio-hint" class="hint">{t('settings.ratioHint')}</p>
        </div>

        <label for="s-proxy">{t('settings.proxy')}</label>
        <div>
          <input
            id="s-proxy"
            type="url"
            autocomplete="off"
            spellcheck="false"
            placeholder="socks5://127.0.0.1:1080"
            bind:value={form.proxy}
            aria-invalid={errors.proxy ? 'true' : undefined}
            aria-describedby="s-proxy-hint {errors.proxy ? 's-proxy-err' : ''}"
          />
          {#if err('proxy')}<p id="s-proxy-err" class="error">{err('proxy')}</p>{/if}
          <p id="s-proxy-hint" class="hint">{t('settings.proxyHint')}</p>
        </div>
      </div>
      <p id="s-next" class="hint note">{t('settings.nextStart')}</p>
    {/if}

    <hr />
    <div class="grid">
      <label for="s-lang">{t('settings.language')}</label>
      <div>
        <select id="s-lang" bind:value={language}>
          <option value="auto">{t('settings.languageAuto')}</option>
          {#each LOCALES as l (l.code)}<option value={l.code} lang={l.code}>{l.label}</option>{/each}
        </select>
      </div>

      <label for="s-theme">{t('settings.theme')}</label>
      <div>
        <select id="s-theme" bind:value={scheme}>
          <option value="auto">{t('settings.themeAuto')}</option>
          <option value="light">{t('settings.themeLight')}</option>
          <option value="dark">{t('settings.themeDark')}</option>
        </select>
      </div>
    </div>

    {#if serverError}<p class="error server" role="alert">{serverError}</p>{/if}

    <div class="buttons">
      {#if app.kind === 'http'}
        <button type="button" onclick={signOut}>{t('settings.signOut')}</button>
      {/if}
      {#if app.ui.version}<span class="hint version">
          {t('settings.version', { version: app.ui.version })}
        </span>{/if}
      <span class="grow"></span>
      {#if okFirst}
        <button type="submit" disabled={saving}>{saving ? t('settings.saving') : t('common.ok')}</button>
        <button type="button" onclick={onClose}>{t('common.cancel')}</button>
      {:else}
        <button type="button" onclick={onClose}>{t('common.cancel')}</button>
        <button type="submit" disabled={saving}>{saving ? t('settings.saving') : t('common.ok')}</button>
      {/if}
    </div>
  </form>
</dialog>

<style>
  dialog {
    width: 34rem;
  }
  .grid {
    display: grid;
    grid-template-columns: minmax(9rem, max-content) minmax(0, 1fr);
    align-items: baseline;
    gap: 0.5rem 0.75rem;
  }

  .grid + .hint {
    margin-top: 0.5rem;
  }

  .grid > div > .hint,
  .grid > div > .error {
    margin-top: 0.125rem;
  }

  .short {
    width: 7em;
  }

  select,
  input[type='url'] {
    width: 100%;
  }

  .range {
    display: flex;
    align-items: baseline;
    gap: 0.375rem;
  }

  .inline {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0.25rem 1rem;
  }

  .check {
    display: inline-flex;
    align-items: baseline;
    gap: 0.375rem;
  }

  .note {
    margin-top: 0.75rem;
  }

  hr {
    margin: 0.75rem 0;
    border: 0;
    border-top: 1px solid var(--line);
  }

  .server {
    margin-top: 0.75rem;
  }

  .version {
    white-space: nowrap;
  }

  .grow {
    flex: 1;
  }

  @media (max-width: 30rem) {
    .grid {
      grid-template-columns: minmax(0, 1fr);
      gap: 0.25rem;
    }

    .grid > label:not(.check) {
      margin-top: 0.375rem;
    }

    .grid > span:empty {
      display: none;
    }

    .version {
      order: -1;
      flex-basis: 100%;
    }
  }
</style>
