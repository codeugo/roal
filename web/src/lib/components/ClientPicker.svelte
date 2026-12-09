<!--
  Searchable select over the client profiles (ARIA 1.2 combobox + grouped listbox).
  Grouped by client family, newest version first.
-->
<script lang="ts">
  import { groupClients, parseClient } from '../clients';
  import { t } from '../i18n/index.svelte';
  import Icon from './Icon.svelte';

  interface Props {
    id: string;
    value: string;
    clients: readonly string[];
    invalid?: boolean;
    describedBy?: string;
    onChange: (file: string) => void;
  }

  let { id, value, clients, invalid = false, describedBy, onChange }: Props = $props();

  const listId = $derived(`${id}-listbox`);
  let open = $state(false);
  let query = $state('');
  let activeIndex = $state(-1);
  let input = $state<HTMLInputElement>();
  let list = $state<HTMLDivElement>();

  const groups = $derived(groupClients(clients, query));
  const flat = $derived(groups.flatMap((g) => g.clients));
  const selected = $derived(value ? parseClient(value) : null);
  const optionId = (file: string) => `${id}-opt-${file.replace(/[^a-zA-Z0-9_-]/g, '_')}`;
  const activeFile = $derived(open ? flat[activeIndex]?.file : undefined);

  function openList() {
    if (open) return;
    open = true;
    query = '';
    const idx = flat.findIndex((c) => c.file === value);
    activeIndex = idx >= 0 ? idx : 0;
    queueMicrotask(() => scrollActive('center'));
  }

  function close() {
    open = false;
    query = '';
  }

  function choose(file: string) {
    onChange(file);
    close();
    input?.focus();
  }

  function scrollActive(block: ScrollLogicalPosition = 'nearest') {
    if (!list || activeIndex < 0) return;
    const file = flat[activeIndex]?.file;
    if (!file) return;
    list.querySelector(`#${CSS.escape(optionId(file))}`)?.scrollIntoView({ block });
  }

  function move(delta: number) {
    if (flat.length === 0) return;
    activeIndex = (activeIndex + delta + flat.length) % flat.length;
    queueMicrotask(() => scrollActive());
  }

  function onKeydown(e: KeyboardEvent) {
    switch (e.key) {
      case 'ArrowDown':
        e.preventDefault();
        if (!open) openList();
        else move(1);
        break;
      case 'ArrowUp':
        e.preventDefault();
        if (!open) openList();
        else move(-1);
        break;
      case 'PageDown':
        if (open) {
          e.preventDefault();
          move(8);
        }
        break;
      case 'PageUp':
        if (open) {
          e.preventDefault();
          move(-8);
        }
        break;
      case 'Enter':
        if (open) {
          e.preventDefault();
          const file = flat[activeIndex]?.file;
          if (file) choose(file);
        }
        break;
      case 'Escape':
        if (open) {
          e.preventDefault();
          e.stopPropagation();
          close();
        }
        break;
      case 'Tab':
        close();
        break;
    }
  }

  function onInput(e: Event) {
    query = (e.currentTarget as HTMLInputElement).value;
    if (!open) open = true;
    activeIndex = 0;
  }

  function onFocusOut(e: FocusEvent) {
    const next = e.relatedTarget as Node | null;
    if (!next || !(e.currentTarget as HTMLElement).contains(next)) close();
  }
</script>

<div class="picker" class:open onfocusout={onFocusOut}>
  <div class="control">
    <input
      bind:this={input}
      {id}
      class="input"
      type="text"
      role="combobox"
      aria-expanded={open}
      aria-controls={listId}
      aria-autocomplete="list"
      aria-activedescendant={activeFile ? optionId(activeFile) : undefined}
      aria-invalid={invalid}
      aria-describedby={describedBy}
      autocomplete="off"
      spellcheck="false"
      placeholder={open ? (selected?.label ?? t('settings.clientSearch')) : t('settings.clientSearch')}
      value={open ? query : (selected?.label ?? value)}
      oninput={onInput}
      onkeydown={onKeydown}
      onclick={openList}
    />
    <button
      class="chevron"
      type="button"
      tabindex="-1"
      aria-hidden="true"
      onmousedown={(e) => e.preventDefault()}
      onclick={() => {
        if (open) close();
        else {
          openList();
          input?.focus();
        }
      }}
    >
      <Icon name="chevronDown" size={16} />
    </button>
  </div>
  {#if selected && !open}
    <span class="file mono">{selected.file}</span>
  {/if}

  <div class="popover" hidden={!open}>
    <div bind:this={list} id={listId} role="listbox" aria-label={t('settings.client')} class="listbox">
      {#if flat.length === 0}
        <div class="none" role="presentation">{t('settings.clientNone', { query })}</div>
      {/if}
      {#each groups as group (group.family)}
        <div role="group" aria-labelledby="{id}-grp-{group.family}">
          <div class="group-label" id="{id}-grp-{group.family}" role="presentation">
            {group.label}
            <span class="group-count">{group.clients.length}</span>
          </div>
          {#each group.clients as c (c.file)}
            <div
              id={optionId(c.file)}
              class="option"
              class:active={c.file === activeFile}
              role="option"
              aria-selected={c.file === value}
              tabindex="-1"
              onmousedown={(e) => e.preventDefault()}
              onclick={() => choose(c.file)}
              onkeydown={() => {}}
              onmousemove={() => (activeIndex = flat.indexOf(c))}
            >
              <span class="opt-label">
                {c.familyLabel} <strong>{c.version}</strong>{#if c.build}<span class="build">
                    · {c.build}
                  </span>{/if}
              </span>
              {#if c.file === value}<Icon name="check" size={14} />{/if}
            </div>
          {/each}
        </div>
      {/each}
    </div>
  </div>
</div>

<style>
  .picker {
    position: relative;
  }

  .control {
    position: relative;
  }

  .control .input {
    padding-right: 38px;
    cursor: pointer;
  }

  .open .control .input {
    cursor: text;
  }

  .chevron {
    position: absolute;
    top: 1px;
    right: 1px;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border: 0;
    background: none;
    color: var(--muted);
    transition: transform var(--dur) var(--ease);
  }

  .open .chevron {
    transform: rotate(180deg);
  }

  .file {
    display: block;
    margin-top: 4px;
    font-size: var(--fs-xs);
    color: var(--faint);
  }

  .popover {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    right: 0;
    z-index: 30;
    border: 1px solid var(--line-strong);
    border-radius: var(--r);
    background: var(--surface-2);
    box-shadow: var(--shadow-2);
    overflow: hidden;
    animation: rise-in 140ms var(--ease);
  }

  .popover[hidden] {
    display: none;
  }

  .listbox {
    max-height: 300px;
    overflow-y: auto;
    padding: 4px;
    overscroll-behavior: contain;
  }

  .group-label {
    position: sticky;
    top: -4px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 10px 4px;
    background: var(--surface-2);
    font-size: var(--fs-xs);
    font-weight: 650;
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--muted);
  }

  .group-count {
    font-weight: 500;
    color: var(--faint);
  }

  .option {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    padding: 7px 10px;
    border-radius: var(--r-xs);
    font-size: var(--fs-sm);
    color: var(--text);
    cursor: pointer;
  }

  .option strong {
    font-weight: 650;
  }

  .option .build {
    color: var(--faint);
  }

  .option.active {
    background: var(--accent-soft);
  }

  .option[aria-selected='true'] {
    color: var(--accent);
  }

  .none {
    padding: 14px 10px;
    color: var(--muted);
    font-size: var(--fs-sm);
  }
</style>
