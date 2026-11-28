<script lang="ts">
  // Shown instead of the editor while several notes are selected.
  import { store } from '../store.svelte'
  import Icon from './Icon.svelte'

  const ids = $derived([...store.multi])
  const inTrash = $derived(ids.every((i) => store.notes.get(i)?.deleted != null))
  const allPinned = $derived(ids.every((i) => store.notes.get(i)?.pinned))
  const isMac = $derived(store.info?.platform === 'macos')
</script>

<div class="bulk">
  <div class="stack" aria-hidden="true"><span></span><span></span><span></span></div>
  <h2>{ids.length} notes selected</h2>
  <div class="actions">
    {#if inTrash}
      <button class="secondary" onclick={() => store.restoreNotes(ids)}><Icon name="restore" size={16} /> Restore</button>
      <button class="secondary danger-text" onclick={() => store.deleteNotes(ids)}><Icon name="trash" size={16} /> Delete Permanently</button>
    {:else}
      <button class="secondary" onclick={() => (store.moveTarget = ids)}><Icon name="move" size={16} /> Move to…</button>
      <button class="secondary" onclick={() => store.pinNotes(ids, !allPinned)}><Icon name={allPinned ? 'unpin' : 'pin'} size={16} /> {allPinned ? 'Unpin' : 'Pin'}</button>
      <button class="secondary danger-text" onclick={() => store.deleteNotes(ids)}><Icon name="trash" size={16} /> Delete</button>
    {/if}
  </div>
  <p class="tip">
    {isMac ? '⌘' : 'Ctrl'}-click adds or removes a note, Shift-click selects a range. You can also drag them onto a folder.
    <button class="link-btn" onclick={() => store.clearMulti()}>Clear selection</button>
  </p>
</div>

<style>
  .bulk {
    position: absolute;
    inset: 0;
    z-index: 5;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 16px;
    padding: 24px;
    background: var(--editor-bg);
    text-align: center;
  }

  .stack {
    position: relative;
    width: 64px;
    height: 76px;
  }

  .stack span {
    position: absolute;
    inset: 0;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    box-shadow: 0 2px 6px rgba(0, 0, 0, 0.08);
  }

  .stack span:nth-child(1) {
    transform: rotate(-8deg) translateX(-6px);
  }

  .stack span:nth-child(2) {
    transform: rotate(5deg) translateX(6px);
  }

  .stack span:nth-child(3) {
    background: var(--accent-soft);
  }

  h2 {
    margin: 0;
    font-size: 1.2rem;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 8px;
  }

  .actions button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .danger-text {
    color: var(--danger);
  }

  .tip {
    max-width: 380px;
    margin: 0;
    color: var(--text-muted);
    font-size: 0.84rem;
    line-height: 1.5;
  }
</style>
