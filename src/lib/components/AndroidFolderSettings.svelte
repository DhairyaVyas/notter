<script lang="ts">
  // Settings → General → Notes folder, on Android: inside Notter (only Notter
  // sees the notes) or a visible folder other apps can open (notesPlace.ts).
  import { onMount } from 'svelte'
  import { api } from '../api'
  import { askForAccess, moveNotes, notesPlace, shortPath, type NotesPlace } from '../notesPlace'
  import { store } from '../store.svelte'

  let place = $state<NotesPlace | null>(null)
  /** Explaining a move ("out": to the visible folder, "in": back inside Notter) before it starts. */
  let asking = $state<'out' | 'in' | null>(null)
  let busy = $state<string | null>(null)
  let error = $state<string | null>(null)

  const refresh = async () => {
    place = await notesPlace().catch(() => null)
  }

  onMount(() => {
    void refresh()
    // Back from Android's settings ("All files access" may have changed there).
    const onVisible = () => document.visibilityState === 'visible' && !busy && void refresh()
    document.addEventListener('visibilitychange', onVisible)
    return () => document.removeEventListener('visibilitychange', onVisible)
  })

  async function allow(): Promise<boolean> {
    if (place?.access) return true
    busy = 'Turn on "All files access" for Notter, then come back.'
    const ok = await askForAccess()
    if (!ok) error = 'Notter didn\'t get "All files access", so your notes stay where they are.'
    return ok
  }

  async function move(visible: boolean) {
    error = null
    try {
      if (!(await allow())) return
      await store.flushEditor?.()
      busy = 'Moving your notes… Please keep Notter open.'
      const folder = await moveNotes(visible)
      asking = null
      // Same notes (same ids); only where they are changed.
      store.applySnapshot(await api.listNotes())
      store.selectedId = null
      if (store.narrow) store.pane = 'list'
      if (store.settings) store.settings = { ...store.settings, notesFolder: visible ? folder : null }
      store.notify(visible ? `Your notes are now in ${shortPath(folder)}` : 'Your notes are inside Notter again')
    } catch (e) {
      error = String(e)
    } finally {
      busy = null
      await refresh()
    }
  }
</script>

<section>
  <h3>Notes folder</h3>
  {#if place}
    {#if place.inside}
      <p class="where">Inside Notter (only Notter can see them)</p>
    {:else}
      <div class="path" title={place.folder}>{shortPath(place.folder)}</div>
      <p class="muted">Other apps on this phone can see and edit these notes, and any app can add files here.</p>
      {#if !place.access}
        <p class="error" role="alert">
          Notter can't read this folder any more: Android's "All files access" for Notter was turned off. Allow it
          again, or move your notes back inside Notter.
        </p>
      {/if}
    {/if}

    {#if busy}
      <p class="muted busy" role="status">{busy}</p>
    {:else if asking === 'out'}
      <div class="explain">
        <p>Your notes move to <b>{shortPath(place.visibleFolder)}</b>:</p>
        <ul>
          <li>Other apps on this phone (file managers, Markor, Obsidian) can see and edit them there.</li>
          <li>Any app can add files there, even without asking. Notter treats them like your notes (and syncs them).</li>
          <li>Locked notes stay encrypted.</li>
          <li>
            Android's own phone backup only includes notes kept inside Notter. Use Sync or Back Up All Notes to keep
            them safe.
          </li>
        </ul>
        {#if !place.access}
          <p>Android asks next: turn on <b>"All files access"</b> for Notter, then come back.</p>
        {/if}
        <div class="row">
          <button class="secondary small" onclick={() => (asking = null)}>Cancel</button>
          <button class="primary small" onclick={() => move(true)}>{place.access ? 'Move My Notes' : 'Continue'}</button>
        </div>
      </div>
    {:else if asking === 'in'}
      <div class="explain">
        <p>
          Your notes move back inside Notter. Only Notter can see them there, and Android's phone backup includes them
          again. {shortPath(place.folder)} is removed once they're copied.
        </p>
        {#if !place.access}
          <p>Notter needs <b>"All files access"</b> once more to copy them: Android asks next.</p>
        {/if}
        <div class="row">
          <button class="secondary small" onclick={() => (asking = null)}>Cancel</button>
          <button class="primary small" onclick={() => move(false)}>{place.access ? 'Move My Notes' : 'Continue'}</button>
        </div>
      </div>
    {:else if !place.supported}
      <p class="muted">A folder other apps can open needs Android 11 or newer.</p>
    {:else}
      <div class="row">
        {#if place.inside}
          <button class="secondary small" onclick={() => ((asking = 'out'), (error = null))}>Move to a Visible Folder…</button>
        {:else}
          {#if !place.access}
            <button class="secondary small" onclick={() => allow().finally(() => ((busy = null), refresh()))}>Allow Access Again</button>
          {/if}
          <button class="secondary small" onclick={() => ((asking = 'in'), (error = null))}>Move Back Inside Notter…</button>
        {/if}
      </div>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  {/if}
</section>

<style>
  section {
    padding: 14px 0;
    border-bottom: 1px solid var(--border);
  }

  h3 {
    margin: 0 0 8px;
    font-size: 0.95rem;
  }

  .where {
    margin: 0 0 4px;
    font-size: 0.9rem;
  }

  .muted {
    margin: 8px 0 0;
    color: var(--text-muted);
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .busy {
    color: var(--text);
  }

  .path {
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--field);
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 0.8rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .explain {
    margin-top: 10px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .explain p {
    margin: 0 0 6px;
  }

  .explain ul {
    margin: 0 0 6px;
    padding-left: 18px;
  }

  .explain li + li {
    margin-top: 4px;
  }

  .error {
    margin: 8px 0 0;
    color: var(--danger);
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
  }
</style>
