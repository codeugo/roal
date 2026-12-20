<script lang="ts">
  import { app } from '../state/app.svelte';
  import { t } from '../i18n/index.svelte';

  let token = $state('');
  let checking = $state(false);
  let input = $state<HTMLInputElement>();

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    checking = true;
    const signedIn = await app.signIn(token);
    checking = false;
    if (!signedIn) {
      input?.focus();
      input?.select();
    }
  }
</script>

<main>
  <form novalidate onsubmit={submit}>
    <img src="./favicon.svg" width="32" height="32" alt="" />
    <label for="token">{t('auth.token')}</label>
    <div class="row">
      <!-- svelte-ignore a11y_autofocus -->
      <input
        bind:this={input}
        bind:value={token}
        id="token"
        type="password"
        required
        autofocus
        autocomplete="current-password"
        autocapitalize="off"
        spellcheck="false"
        aria-invalid={app.authMessage ? 'true' : undefined}
        aria-describedby={app.authMessage ? 'token-error token-help' : 'token-help'}
      />
      <button type="submit" disabled={checking}>{checking ? t('auth.checking') : t('auth.submit')}</button>
    </div>
    {#if app.authMessage}
      <p id="token-error" class="error" role="alert">
        {t(app.authMessage.key, { message: app.authMessage.detail ?? '' })}
      </p>
    {/if}
    <p id="token-help" class="hint">{t('auth.help')}</p>
  </form>
</main>

<style>
  main {
    display: grid;
    place-items: center;
    min-height: 100%;
    padding: 1rem;
  }

  form {
    display: grid;
    justify-items: center;
    gap: 0.5rem;
    width: min(24rem, 100%);
    text-align: center;
  }

  img {
    margin-bottom: 0.25rem;
  }

  .row {
    display: flex;
    gap: 0.5rem;
    width: 100%;
  }

  input {
    flex: 1;
    min-width: 0;
  }

  .hint {
    margin-top: 0.5rem;
  }
</style>
