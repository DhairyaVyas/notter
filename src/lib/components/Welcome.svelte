<script lang="ts">
  import { onMount } from 'svelte'
  import { api } from '../api'
  import { askForAccess, moveNotes, notesPlace, shortPath, type NotesPlace } from '../notesPlace'
  import { store } from '../store.svelte'

  let folder = $state(store.defaultFolder)
  let busy = $state(false)
  let error = $state<string | null>(null)
  /** Android: the notes are in a visible folder Notter can't open now (notesPlace.ts). */
  let place = $state<NotesPlace | null>(null)
  let checked = $state(store.info?.platform !== 'android')

  onMount(() => {
    if (checked) return
    void notesPlace()
      .then((p) => (place = p.problem ? p : null))
      .catch(() => {})
      .finally(() => (checked = true))
  })

  /** "All files access" is allowed again: the visible folder opens. */
  async function allowAgain() {
    busy = true
    error = null
    try {
      if (await askForAccess()) await store.chooseFolder()
      else error = 'Notter still doesn’t have "All files access".'
    } catch (e) {
      error = String(e)
    } finally {
      busy = false
    }
  }

  /** Back inside Notter (copied, if the folder is there), then they open. */
  async function moveBack() {
    busy = true
    error = null
    try {
      if (!place?.access && !(await askForAccess())) {
        error = 'Notter needs "All files access" once more to copy your notes back.'
        return
      }
      await moveNotes(false)
      await store.chooseFolder()
    } catch (e) {
      error = String(e)
    } finally {
      busy = false
    }
  }

  async function choose() {
    try {
      // The folder picker remembers the choice for "Start Writing".
      const picked = await api.pickNotesFolder()
      if (picked) folder = picked
    } catch (e) {
      error = String(e)
    }
  }

  async function start() {
    busy = true
    error = null
    try {
      await store.chooseFolder()
    } catch (e) {
      error = String(e)
    } finally {
      busy = false
    }
  }
</script>

<main class="welcome">
  {#if !checked}
    <!-- Android: finding out why there are no notes yet. -->
  {:else if place}
    <div class="card">
      <img src="/icon.svg" alt="" width="72" height="72" />
      <h1>Notter can’t open your notes</h1>
      {#if place.problem === 'access'}
        <p>
          Your notes are in <b>{shortPath(place.folder)}</b>, but Android’s "All files access" for Notter was turned
          off, so Notter can’t read them. Allow it again, or move your notes back inside Notter (Android asks once
          more, to copy them).
        </p>
        {#if error}<p class="error">{error}</p>{/if}
        <button class="primary big" onclick={allowAgain} disabled={busy}>Allow Access Again</button>
        <button class="secondary" onclick={moveBack} disabled={busy}>{busy ? 'Working…' : 'Move Back Inside Notter'}</button>
      {:else}
        <p>
          Your notes folder <b>{shortPath(place.folder)}</b> isn’t there any more. If you moved or renamed it, put it
          back and open Notter again. Or keep your notes inside Notter from now on (sync brings back the notes it
          has).
        </p>
        {#if error}<p class="error">{error}</p>{/if}
        <button class="primary big" onclick={moveBack} disabled={busy}>{busy ? 'Working…' : 'Use Notes Inside Notter'}</button>
      {/if}
    </div>
  {:else}
  <div class="card">
    <img src="/icon.svg" alt="" width="72" height="72" />
    <h1>Welcome to {store.info?.name ?? 'Notes'}</h1>
    <p>
      Your notes are saved as plain Markdown files in a folder on this computer, so you can always open,
      back up or move them with any other app.
    </p>
    {#if store.info?.canChooseFolder}
      <div class="folder">
        <span class="label">Notes folder</span>
        <code title={folder}>{folder}</code>
        <button class="link-btn" onclick={choose}>Change…</button>
      </div>
    {/if}
    {#if error}<p class="error">{error}</p>{/if}
    <button class="primary big" onclick={start} disabled={busy || !folder}>
      {busy ? 'Opening…' : 'Start Writing'}
    </button>
  </div>
  {/if}
</main>

<style>
  .welcome {
    height: 100%;
    display: grid;
    place-items: center;
    padding: 24px;
    background: var(--bg);
  }

  .card {
    width: min(460px, 100%);
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 12px;
    animation: rise 320ms ease-out;
  }

  h1 {
    margin: 8px 0 0;
    font-size: 1.6rem;
    letter-spacing: -0.01em;
  }

  p {
    margin: 0;
    color: var(--text-muted);
    line-height: 1.55;
  }

  .folder {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 12px 0 4px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--field);
    font-size: 0.85rem;
  }

  .label {
    color: var(--text-muted);
    white-space: nowrap;
  }

  code {
    flex: 1;
    min-width: 0;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
  }

  .error {
    color: var(--danger);
  }

  .big {
    margin-top: 10px;
    height: 42px;
    padding: 0 28px;
    font-size: 1rem;
  }

  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .card {
      animation: none;
    }
  }
</style>
