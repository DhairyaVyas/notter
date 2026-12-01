<script lang="ts">
  // Version history of one note: the saved versions (newest first), a read-only
  // preview, and "Restore". Also lists notes deleted permanently that still have
  // versions (opened from Recently Deleted).
  import { htmlMarked } from '../editor/markdown/imagesize'
  import { api, isTauri, type DeletedNoteWithHistory, type NoteVersion, type VersionDoc, type VersionReason } from '../api'
  import { longDate } from '../dates'
  import { store } from '../store.svelte'
  import Icon from './Icon.svelte'

  const REASONS: Record<VersionReason, string> = {
    edit: 'Edited',
    ai: 'Edited by AI',
    external: 'Changed by another app',
    sync: 'Before sync',
    restore: 'Before restore',
    delete: 'Before deleting',
  }

  const req = $derived(store.history)
  let noteId = $state<string | null>(null)
  let versions = $state<NoteVersion[]>([])
  let selected = $state<number | null>(null)
  let preview = $state<VersionDoc | null>(null)
  let previewErr = $state<string | null>(null)
  let loading = $state(false)
  let deleted = $state<DeletedNoteWithHistory[]>([])
  let busy = $state(false)

  let convertFileSrc: ((p: string) => string) | null = null
  if (isTauri) void import('@tauri-apps/api/core').then((m) => (convertFileSrc = m.convertFileSrc))

  $effect(() => {
    const r = req
    if (!r) return
    versions = []
    preview = null
    selected = null
    noteId = r.kind === 'note' ? r.id : null
    if (r.kind === 'note') void loadVersions(r.id)
    else void loadDeleted()
  })

  async function loadVersions(id: string) {
    loading = true
    try {
      await store.flushEditor?.()
      versions = (await api.listVersions(id)).filter((v) => !v.current)
      if (versions.length) void pick(versions[0].ts)
    } catch (e) {
      previewErr = String(e)
    } finally {
      loading = false
    }
  }

  async function loadDeleted() {
    loading = true
    try {
      deleted = await api.deletedNotesWithHistory()
    } catch (e) {
      store.showError(e)
    } finally {
      loading = false
    }
  }

  async function openDeleted(d: DeletedNoteWithHistory) {
    noteId = d.id
    await loadVersions(d.id)
  }

  async function pick(ts: number) {
    if (!noteId) return
    selected = ts
    preview = null
    previewErr = null
    const v = versions.find((x) => x.ts === ts)
    try {
      if (v?.locked) {
        try {
          preview = await api.readLockedVersion(noteId, ts)
        } catch (e) {
          if (!/password/i.test(String(e))) throw e
          const id = noteId
          const ok = await store.askPassword({
            mode: 'enter',
            title: 'Locked Version',
            message: 'Enter the password to see this version.',
            hint: store.lockStatus?.hint,
            confirm: 'Show',
            submit: async ({ password }) => {
              try {
                preview = await api.readLockedVersion(id, ts, password)
                return null
              } catch (err) {
                return err instanceof Error ? err.message : String(err)
              }
            },
          })
          if (!ok) previewErr = 'This version is locked.'
        }
      } else {
        preview = await api.readVersion(noteId, ts)
      }
    } catch (e) {
      previewErr = e instanceof Error ? e.message : String(e)
      // The newest version moves while you type: refresh the list.
      if (/not found/i.test(previewErr)) void loadVersions(noteId)
    }
  }

  function resolveImage(dir: string, src: string): string {
    if (/^(https?|data|blob|asset):/i.test(src) || !isTauri || !convertFileSrc) return src
    const sep = dir.includes('\\') ? '\\' : '/'
    const parts = dir.split(/[\\/]/)
    for (const seg of decodeURI(src).split('/')) {
      if (seg === '..') parts.pop()
      else if (seg && seg !== '.') parts.push(seg)
    }
    return convertFileSrc(parts.join(sep))
  }

  const html = $derived.by(() => {
    if (!preview) return ''
    const out = htmlMarked.parse(preview.body, { gfm: true, breaks: true, async: false }) as string
    const dir = preview.dir
    // Show images from the notes folder; never run anything from the note.
    const doc = new DOMParser().parseFromString(out, 'text/html')
    doc.querySelectorAll('script, iframe, object, embed, style').forEach((el) => el.remove())
    doc.querySelectorAll('*').forEach((el) => {
      for (const a of [...el.attributes]) if (/^on/i.test(a.name)) el.removeAttribute(a.name)
    })
    doc.querySelectorAll('img').forEach((img) => img.setAttribute('src', resolveImage(dir, img.getAttribute('src') ?? '')))
    doc.querySelectorAll('a').forEach((a) => a.removeAttribute('href'))
    return doc.body.innerHTML
  })

  async function restore() {
    if (!noteId || selected === null) return
    busy = true
    try {
      await store.flushEditor?.()
      const meta = await api.restoreVersion(noteId, selected)
      store.upsert(meta)
      store.externalChanges = { ids: new Set([meta.id]), seq: store.externalChanges.seq + 1 }
      store.history = null
      if (store.selectedId !== meta.id) await store.selectNote(meta.id)
      store.notify('Version restored. The text before it is kept in history too.')
    } catch (e) {
      store.showError(e)
    } finally {
      busy = false
    }
  }

  function close() {
    store.history = null
  }

  const title = $derived(
    req?.kind === 'deleted' && !noteId
      ? 'Recover Deleted Notes'
      : `Version History${noteId && store.notes.get(noteId) ? ` — ${store.notes.get(noteId)!.title || 'New Note'}` : ''}`,
  )
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && req && !store.passwordDialog && close()} />

{#if req}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" onclick={close}></div>
  <div class="panel" role="dialog" aria-modal="true" aria-labelledby="history-title">
    <header>
      <h2 id="history-title">{title}</h2>
      <button class="icon-btn" onclick={close} aria-label="Close"><Icon name="x" /></button>
    </header>

    {#if req.kind === 'deleted' && !noteId}
      <div class="deleted">
        <p class="muted">Notes deleted permanently in the last 90 days, from their saved versions.</p>
        {#if loading}
          <p class="muted">Loading…</p>
        {:else if !deleted.length}
          <p class="muted">Nothing to recover.</p>
        {:else}
          {#each deleted as d (d.id)}
            <button class="deleted-row" onclick={() => openDeleted(d)}>
              <span class="t">{#if d.locked}<Icon name="lock" size={13} />{/if} {d.title || 'Untitled'}</span>
              <span class="muted small">Deleted {longDate(d.deleted)} · {d.versions} version{d.versions === 1 ? '' : 's'}</span>
            </button>
          {/each}
        {/if}
      </div>
    {:else}
      <div class="body">
        <div class="list" role="listbox" aria-label="Versions">
          {#if loading}
            <p class="muted pad">Loading…</p>
          {:else if !versions.length}
            <p class="muted pad">No earlier versions yet. Versions are saved as you edit (about one every 10 minutes of editing), and before sync, restores and deletes.</p>
          {/if}
          {#each versions as v (v.ts)}
            <button class="version" class:on={selected === v.ts} role="option" aria-selected={selected === v.ts} onclick={() => pick(v.ts)}>
              <span class="when">{longDate(v.ts)}</span>
              <span class="why">{#if v.locked}<Icon name="lock" size={12} />{/if} {REASONS[v.reason] ?? v.reason}</span>
              <span class="vt">{v.title || 'Untitled'}</span>
            </button>
          {/each}
        </div>
        <div class="preview">
          {#if previewErr}
            <p class="err">{previewErr}</p>
          {:else if preview}
            <!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitised above -->
            <div class="notter-editor read-only">{@html html}</div>
          {:else if versions.length}
            <p class="muted pad">Choose a version.</p>
          {/if}
        </div>
      </div>
      <footer>
        <span class="muted small">Restoring keeps today's text in history too, so you can always go back.</span>
        <button class="primary" disabled={busy || selected === null || !preview} onclick={restore}>{busy ? 'Restoring…' : 'Restore This Version'}</button>
      </footer>
    {/if}
  </div>
{/if}

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 45;
    background: rgba(0, 0, 0, 0.28);
  }

  .panel {
    position: fixed;
    z-index: 46;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(980px, calc(100vw - 24px));
    height: min(720px, calc(100vh - 32px));
    display: flex;
    flex-direction: column;
    border-radius: 16px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-lg);
    overflow: hidden;
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 12px 10px 20px;
    border-bottom: 1px solid var(--border);
  }

  h2 {
    margin: 0;
    font-size: 1.05rem;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 260px minmax(0, 1fr);
  }

  .list {
    overflow-y: auto;
    padding: 8px;
    border-right: 1px solid var(--border);
  }

  .version {
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 100%;
    padding: 8px 10px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .version:hover {
    background: var(--hover);
  }

  .version.on {
    background: var(--selected);
  }

  .when {
    font-size: 0.85rem;
    font-weight: 600;
  }

  .why,
  .vt {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 0.78rem;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .preview {
    overflow-y: auto;
    background: var(--editor-bg);
  }

  .preview :global(.notter-editor) {
    min-height: auto;
    padding-bottom: 40px;
    cursor: default;
  }

  .preview :global(.notter-editor img) {
    max-width: 100%;
  }

  footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 10px 14px 12px 20px;
    border-top: 1px solid var(--border);
  }

  .deleted {
    flex: 1;
    overflow-y: auto;
    padding: 12px 20px;
  }

  .deleted-row {
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 100%;
    padding: 10px 12px;
    border: 0;
    border-radius: 10px;
    background: none;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .deleted-row:hover {
    background: var(--hover);
  }

  .t {
    display: flex;
    align-items: center;
    gap: 4px;
    font-weight: 600;
  }

  .muted {
    margin: 0;
    color: var(--text-muted);
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .small {
    font-size: 0.78rem;
  }

  .pad {
    padding: 16px;
  }

  .err {
    padding: 16px;
    color: var(--danger);
  }

  @media (max-width: 640px) {
    .body {
      grid-template-columns: 1fr;
      grid-template-rows: 40% 1fr;
    }

    .list {
      border-right: 0;
      border-bottom: 1px solid var(--border);
    }

    footer {
      flex-direction: column;
      align-items: stretch;
    }
  }
</style>
