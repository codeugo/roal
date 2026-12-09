<script lang="ts">
  import { app } from '../state/app.svelte';
  import { t, type MessageKey } from '../i18n/index.svelte';
  import Logo from './Logo.svelte';
  import Icon from './Icon.svelte';

  let token = $state('');
  let reveal = $state(false);
  let checking = $state(false);
  let error = $state<{ key: MessageKey; detail?: string } | null>(app.authMessage);
  let input = $state<HTMLInputElement>();

  $effect(() => {
    input?.focus();
  });

  // Errors raised outside this form (e.g. a rejected `#token=` link).
  $effect(() => {
    if (app.authMessage) error = app.authMessage;
  });

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    checking = true;
    error = null;
    error = await app.signIn(token);
    checking = false;
    if (error) input?.focus();
  }
</script>

<main class="auth">
  <form class="card panel" onsubmit={submit} novalidate>
    <div class="brand">
      <Logo size={56} />
      <h1>{t('auth.title')}</h1>
      <p class="tagline">{t('app.tagline')}</p>
    </div>

    <div class="field">
      <label class="field-label" for="token">{t('auth.token')}</label>
      <p class="field-hint">{t('auth.lead')}</p>
      <div class="token-input">
        <Icon name="key" size={16} />
        <input
          bind:this={input}
          id="token"
          class="input mono"
          type={reveal ? 'text' : 'password'}
          autocomplete="current-password"
          autocapitalize="off"
          spellcheck="false"
          bind:value={token}
          aria-invalid={!!error}
          aria-describedby={error ? 'token-error' : undefined}
        />
        <button
          class="icon-btn sm reveal"
          type="button"
          aria-label={reveal ? t('auth.hide') : t('auth.show')}
          aria-pressed={reveal}
          onclick={() => (reveal = !reveal)}
        >
          <Icon name={reveal ? 'eyeOff' : 'eye'} size={15} />
        </button>
      </div>
      {#if error}
        <p class="field-error" id="token-error" role="alert">
          <Icon name="alertCircle" size={13} />
          {t(error.key, { message: error.detail ?? '' })}
        </p>
      {/if}
    </div>

    <button class="btn btn-primary submit" type="submit" disabled={checking}>
      {checking ? t('auth.checking') : t('auth.submit')}
    </button>

    <p class="help">{t('auth.help')}</p>
  </form>
</main>

<style>
  .auth {
    display: grid;
    place-items: center;
    min-height: 100vh;
    min-height: 100dvh;
    padding: var(--space-6) var(--space-4);
  }

  .panel {
    display: grid;
    gap: var(--space-5);
    width: min(420px, 100%);
    padding: var(--space-8);
    animation: rise-in 260ms var(--ease);
  }

  .brand {
    display: grid;
    justify-items: center;
    gap: var(--space-2);
    text-align: center;
    margin-bottom: var(--space-2);
  }

  .brand :global(svg) {
    margin-bottom: var(--space-2);
    filter: drop-shadow(0 8px 24px rgb(255 107 94 / 0.35));
  }

  h1 {
    font-size: 1.375rem;
    font-weight: 650;
    letter-spacing: -0.01em;
  }

  .tagline {
    color: var(--muted);
    font-size: var(--fs-sm);
  }

  .token-input {
    position: relative;
    display: flex;
    align-items: center;
    color: var(--faint);
  }

  .token-input > :global(.icon) {
    position: absolute;
    left: 12px;
    pointer-events: none;
  }

  .token-input .input {
    height: 42px;
    padding-left: 38px;
    padding-right: 42px;
  }

  .reveal {
    position: absolute;
    right: 6px;
  }

  .submit {
    height: 42px;
    width: 100%;
  }

  .help {
    font-size: var(--fs-xs);
    color: var(--faint);
    text-align: center;
    line-height: 1.55;
  }

  @media (max-width: 480px) {
    .panel {
      padding: var(--space-6) var(--space-5);
    }
  }
</style>
