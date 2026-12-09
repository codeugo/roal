<script lang="ts">
  interface Props {
    id?: string;
    checked: boolean;
    label?: string;
    labelledBy?: string;
    describedBy?: string;
    disabled?: boolean;
    onChange: (checked: boolean) => void;
  }

  let { id, checked, label, labelledBy, describedBy, disabled = false, onChange }: Props = $props();
</script>

<button
  {id}
  class="switch"
  type="button"
  role="switch"
  aria-checked={checked}
  aria-label={label}
  aria-labelledby={labelledBy}
  aria-describedby={describedBy}
  {disabled}
  onclick={() => onChange(!checked)}
>
  <span class="thumb"></span>
</button>

<style>
  .switch {
    position: relative;
    flex-shrink: 0;
    width: 40px;
    height: 24px;
    padding: 0;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-pill);
    background: var(--surface-3);
    transition:
      background var(--dur) var(--ease),
      border-color var(--dur) var(--ease);
  }

  .switch[aria-checked='true'] {
    border-color: transparent;
    background: var(--gradient-diag);
  }

  .thumb {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 3px rgb(0 0 0 / 0.35);
    transition: transform var(--dur) var(--ease);
  }

  .switch[aria-checked='true'] .thumb {
    transform: translateX(16px);
  }

  .switch:disabled {
    opacity: 0.5;
  }
</style>
