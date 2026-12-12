<!--
  The announce log of one torrent: its last announces, newest first, reloaded whenever the
  torrent reports a new announce while the dialog is open.
-->
<script lang="ts">
  import { app } from '../state/app.svelte';
  import { announceRow } from '../state/announces';
  import { ApiError, type AnnounceRecord } from '../api';
  import { i18n, t } from '../i18n/index.svelte';

  interface Props {
    /** The torrent whose log is shown; the dialog is open while this is set. */
    target: { infoHash: string; name: string } | null;
    onClose: () => void;
  }

  let { target, onClose }: Props = $props();

  let dialog = $state<HTMLDialogElement>();
  let records = $state.raw<AnnounceRecord[] | null>(null);
  let error = $state<string | null>(null);

  // A new object on every `torrentUpdated` of this torrent (not on stats): a new announce.
  const lastAnnounce = $derived.by(() => {
    const infoHash = target?.infoHash;
    return app.ui.torrents.find((tr) => tr.infoHash === infoHash)?.lastAnnounce;
  });
  const rows = $derived(records?.map((r) => announceRow(r, i18n.locale)) ?? []);

  $effect(() => {
    if (!dialog) return;
    if (target && !dialog.open) {
      records = null;
      error = null;
      dialog.showModal();
    } else if (!target && dialog.open) {
      dialog.close();
    }
  });

  $effect(() => {
    if (!target) return;
    const infoHash = target.infoHash;
    void lastAnnounce;
    let current = true;
    void app.announces(infoHash).then(
      (log) => {
        if (!current) return;
        records = log;
        error = null;
      },
      (err: unknown) => {
        if (current) error = ApiError.from(err).message;
      },
    );
    return () => {
      current = false;
    };
  });
</script>

<dialog bind:this={dialog} aria-labelledby="log-title" onclose={onClose}>
  <form method="dialog">
    <h2 id="log-title">{target ? t('log.title', { name: target.name }) : ''}</h2>
    {#if error}
      <p class="error" role="alert">{t('log.failed', { message: error })}</p>
    {:else if records && rows.length === 0}
      <p class="hint">{t('log.empty')}</p>
    {:else if records}
      <div class="scroll">
        <table>
          <thead>
            <tr>
              <th scope="col">{t('log.col.time')}</th>
              <th scope="col">{t('log.col.event')}</th>
              <th scope="col">{t('log.col.tracker')}</th>
              <th scope="col">{t('log.col.result')}</th>
              <th scope="col" class="num">{t('list.col.uploaded')}</th>
            </tr>
          </thead>
          <tbody>
            {#each rows as row, i (i)}
              <tr>
                <td>{row.time}</td>
                <td>{row.event}</td>
                <td>{row.tracker}</td>
                <td class:error={row.failed}>{row.result}</td>
                <td class="num">{row.uploaded}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
    <div class="buttons">
      <button type="submit">{t('common.close')}</button>
    </div>
  </form>
</dialog>

<style>
  dialog {
    width: 56rem;
  }

  h2 {
    overflow-wrap: anywhere;
  }

  .scroll {
    max-height: 60dvh;
    overflow: auto;
    border: 1px solid var(--line);
  }

  table {
    width: 100%;
    border-collapse: collapse;
  }

  th {
    position: sticky;
    top: 0;
    padding: 0.2rem var(--pad);
    background: var(--chrome);
    border-bottom: 1px solid var(--line);
    font-weight: normal;
    text-align: start;
    white-space: nowrap;
  }

  th.num {
    text-align: end;
  }

  td {
    padding: 0.15rem var(--pad);
    vertical-align: top;
    white-space: nowrap;
  }

  td:nth-child(4) {
    white-space: normal;
    overflow-wrap: anywhere;
  }
</style>
