<script lang="ts">
  // The Word Count window (••• → Word Count): counts for the note and, when text
  // is selected, for the selection. Counted once when opened (store.showWordCount).
  import { tick } from 'svelte'
  import { store } from '../store.svelte'
  import { readingTime, type TextStats } from '../wordcount'

  const wc = $derived(store.wordCount)
  let doneEl: HTMLButtonElement | undefined = $state()

  const rows: { label: string; value: (s: TextStats) => string }[] = [
    { label: 'Words', value: (s) => s.words.toLocaleString() },
    { label: 'Characters', value: (s) => s.characters.toLocaleString() },
    { label: 'Characters without spaces', value: (s) => s.charactersNoSpaces.toLocaleString() },
    { label: 'Paragraphs', value: (s) => s.paragraphs.toLocaleString() },
    { label: 'Reading time', value: (s) => readingTime(s.readingMinutes) },
  ]

  $effect(() => {
    if (wc) void tick().then(() => doneEl?.focus())
  })

  function close() {
    store.wordCount = null
    store.activeEditor?.focus()
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && wc && close()} />

{#if wc}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" onclick={close}></div>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="wc-title">
    <h3 id="wc-title">Word Count</h3>
    <p class="sub">{wc.title}</p>
    <table>
      {#if wc.selection}
        <thead>
          <tr><th></th><th scope="col">Selection</th><th scope="col">Note</th></tr>
        </thead>
      {/if}
      <tbody>
        {#each rows as r (r.label)}
          <tr>
            <th scope="row">{r.label}</th>
            {#if wc.selection}<td>{r.value(wc.selection)}</td>{/if}
            <td>{r.value(wc.note)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    <p class="note">Reading time at about 230 words a minute. Chinese and Japanese characters count as one word each.</p>
    <div class="actions">
      <button class="primary" bind:this={doneEl} onclick={close}>Done</button>
    </div>
  </div>
{/if}

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    background: rgba(0, 0, 0, 0.25);
  }

  .dialog {
    position: fixed;
    z-index: 41;
    left: 50%;
    top: 18%;
    transform: translateX(-50%);
    width: min(400px, calc(100vw - 32px));
    padding: 20px;
    border-radius: 14px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-lg);
  }

  h3 {
    margin: 0;
    font-size: 1.05rem;
  }

  .sub {
    margin: 2px 0 12px;
    color: var(--text-muted);
    font-size: 0.85rem;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.9rem;
  }

  th,
  td {
    padding: 6px 0;
    border-bottom: 1px solid var(--border);
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  th[scope='row'] {
    text-align: left;
    font-weight: 400;
    color: var(--text-muted);
  }

  thead th {
    font-size: 0.78rem;
    font-weight: 600;
    color: var(--text-muted);
  }

  td + td,
  thead th + th + th {
    padding-left: 14px;
  }

  .note {
    margin: 10px 0 0;
    color: var(--text-muted);
    font-size: 0.78rem;
    line-height: 1.45;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    margin-top: 14px;
  }
</style>
