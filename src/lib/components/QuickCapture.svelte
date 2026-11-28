<script lang="ts">
  // The Quick Note window (desktop): opened from anywhere with the Quick Note
  // shortcut. A plain text box (the first line is the title), a folder, Save.
  // The window is only hidden after saving or cancelling, and clears itself
  // each time it opens again.
  import { onMount, tick } from 'svelte'
  import { api, listen, CAPTURE_OPEN_EVENT, type Settings } from '../api'
  import { captureKey, captureMarkdown, folderChoices, initialFolder, saveCapture } from '../capture'

  let text = $state('')
  let folder = $state('')
  let folders = $state<string[]>([])
  let hasLibrary = $state(true)
  let mac = $state(false)
  let saving = $state(false)
  let error = $state<string | null>(null)
  let box = $state<HTMLTextAreaElement | null>(null)

  const choices = $derived(folderChoices(folders))
  const canSave = $derived(hasLibrary && !saving && captureMarkdown(text) !== '')

  function applyTheme(s: Settings) {
    const root = document.documentElement
    if (s.theme === 'system') delete root.dataset.theme
    else root.dataset.theme = s.theme
    root.style.setProperty('--accent', s.accent)
  }

  /** Empty box, folders and settings loaded again, focus in the box. */
  async function reset() {
    text = ''
    error = null
    saving = false
    try {
      const info = await api.captureInit()
      applyTheme(info.settings)
      mac = info.platform === 'macos'
      folders = info.folders
      hasLibrary = info.hasLibrary
      folder = initialFolder(info.settings.captureFolder, info.folders)
    } catch (e) {
      error = message(e)
    }
    await tick()
    box?.focus()
  }

  function message(e: unknown): string {
    return e instanceof Error ? e.message : String(e)
  }

  async function save() {
    if (!canSave) return
    saving = true
    error = null
    try {
      await saveCapture(text, folder)
      text = ''
    } catch (e) {
      error = message(e)
    } finally {
      saving = false
    }
  }

  function cancel() {
    text = ''
    error = null
    void api.captureClose().catch(() => {})
  }

  function onKey(e: KeyboardEvent) {
    const action = captureKey(e)
    if (!action) return
    e.preventDefault()
    if (action === 'save') void save()
    else cancel()
  }

  onMount(() => {
    let unlisten: (() => void) | undefined
    let gone = false
    void listen(CAPTURE_OPEN_EVENT, () => void reset()).then((u) => (gone ? u() : (unlisten = u)))
    void reset().then(() => api.captureReady().catch(() => {}))
    // Typing should go to the box whenever the window comes to the front.
    const onFocus = () => {
      if (document.activeElement === document.body) box?.focus()
    }
    window.addEventListener('focus', onFocus)
    return () => {
      gone = true
      unlisten?.()
      window.removeEventListener('focus', onFocus)
    }
  })
</script>

<svelte:window onkeydown={onKey} />

<main class="capture">
  {#if !hasLibrary}
    <p class="notice">Choose a notes folder in Notter first.</p>
  {/if}
  <textarea
    bind:this={box}
    bind:value={text}
    placeholder="Quick note. The first line is the title."
    aria-label="Quick note"
    disabled={!hasLibrary}
  ></textarea>
  <footer>
    <select bind:value={folder} aria-label="Save in folder" title="Folder" disabled={!hasLibrary}>
      <option value="">Notes</option>
      {#each choices as f (f.path)}<option value={f.path}>{f.label}</option>{/each}
    </select>
    {#if error}
      <span class="error" role="alert" title={error}>{error}</span>
    {:else}
      <span class="hint">{mac ? '⌘↩' : 'Ctrl+Enter'} saves</span>
    {/if}
    <button class="secondary small" onclick={cancel} title="Cancel (Esc)">Cancel</button>
    <button class="primary small" onclick={save} disabled={!canSave} title="Save ({mac ? '⌘↩' : 'Ctrl+Enter'})">Save</button>
  </footer>
</main>

<style>
  .capture {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--editor-bg);
  }

  .notice {
    margin: 0;
    padding: 8px 14px;
    background: var(--accent-soft);
    font-size: 0.85rem;
  }

  textarea {
    flex: 1;
    min-height: 0;
    width: 100%;
    padding: 14px 16px;
    border: 0;
    outline: none;
    resize: none;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 1rem;
    line-height: 1.5;
  }

  textarea::placeholder {
    color: var(--text-muted);
  }

  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-top: 1px solid var(--border);
    background: var(--bg);
  }

  select {
    height: 28px;
    max-width: 42%;
    min-width: 0;
    padding: 0 6px;
    font-size: 0.82rem;
  }

  .hint,
  .error {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 0.78rem;
    color: var(--text-muted);
  }

  .error {
    color: var(--danger);
  }

  button {
    flex-shrink: 0;
  }
</style>
