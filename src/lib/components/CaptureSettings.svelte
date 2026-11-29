<script lang="ts">
  // Settings → General → Quick Note: the system-wide shortcut and keeping Notter
  // running in the tray for it (desktop), and the folder for quick notes and
  // for text shared from other apps (Android).
  import { onMount } from 'svelte'
  import { api, type BackgroundStatus, type CaptureStatus, type Settings } from '../api'
  import { folderChoices, shortcutFromEvent, shortcutLabel } from '../capture'
  import { store } from '../store.svelte'

  const DEFAULT_SHORTCUT = 'CmdOrCtrl+Alt+N'

  const s = $derived(store.settings as Settings)
  const isMac = $derived(store.info?.platform === 'macos')
  const desktop = $derived(!!store.info?.canChooseFolder)
  const label = $derived(shortcutLabel(s.captureShortcut, isMac))
  const choices = $derived(folderChoices(store.folders))
  // Where the icon lives while the window is closed.
  const tray = $derived(isMac ? 'menu bar' : 'system tray')
  let status = $state<CaptureStatus | null>(null)
  let background = $state<BackgroundStatus | null>(null)
  let recording = $state(false)
  let field = $state<HTMLInputElement | null>(null)

  onMount(() => {
    if (!desktop) return
    api
      .captureStatus()
      .then((st) => (status = st))
      .catch(() => {})
    api
      .backgroundStatus()
      .then((st) => (background = st))
      .catch(() => {})
    // Settings closed while recording: turn the shortcut back on.
    return () => stopRecording()
  })

  async function reregister(pause = false) {
    try {
      status = await api.captureReregister(pause)
    } catch (e) {
      store.showError(e)
    }
  }

  async function apply(patch: Partial<Settings>) {
    await store.updateSettings(patch)
    await reregister()
  }

  // The app adds or removes the tray icon and the sign-in entry right away.
  async function applyBackground(patch: Partial<Settings>) {
    await store.updateSettings(patch)
    background = await api.backgroundStatus().catch(() => background)
  }

  // Recording a new shortcut: the current one is off meanwhile, so pressing it
  // here doesn't open the Quick Note window.
  function startRecording() {
    recording = true
    void reregister(true)
  }

  function stopRecording() {
    if (!recording) return
    recording = false
    void reregister()
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Tab') return
    e.preventDefault()
    e.stopPropagation()
    if (e.key === 'Escape' && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
      field?.blur()
      return
    }
    const shortcut = shortcutFromEvent(e, isMac)
    if (!shortcut) return
    recording = false
    void apply({ captureShortcut: shortcut }).then(() => field?.blur())
  }
</script>

<section>
  <h3>Quick Note</h3>
  {#if desktop}
    <p class="muted">
      Press <b>{label}</b> in any app, even when Notter is in the background, to jot something down in a small window. The
      first line is the title; {isMac ? '⌘↩' : 'Ctrl+Enter'} saves it.
    </p>
    <label class="toggle">
      <input type="checkbox" checked={s.captureEnabled} onchange={(e) => apply({ captureEnabled: e.currentTarget.checked })} />
      <span>Keyboard shortcut for a quick note</span>
    </label>
    <div class="field">
      <span>Shortcut</span>
      <div class="keys">
        <input
          bind:this={field}
          type="text"
          readonly
          value={recording ? 'Press the keys…' : label}
          disabled={!s.captureEnabled}
          onfocus={startRecording}
          onblur={stopRecording}
          onkeydown={onKey}
          aria-label="Quick Note shortcut: click, then press the keys"
          title="Click, then press the keys you want"
        />
        {#if s.captureShortcut !== DEFAULT_SHORTCUT}
          <button class="secondary small" onclick={() => apply({ captureShortcut: DEFAULT_SHORTCUT })}>Default</button>
        {/if}
      </div>
    </div>
    {#if s.captureEnabled && status?.error && !recording}
      <p class="error" role="alert">{status.error}</p>
    {/if}
    {#if background?.supported}
      <label class="toggle">
        <input type="checkbox" checked={s.keepRunning} onchange={(e) => applyBackground({ keepRunning: e.currentTarget.checked })} />
        <span>Keep Notter running when you close the window</span>
      </label>
      <p class="muted hint">
        Notter stays in the {tray}, so the Quick Note shortcut keeps working. Quit from the {isMac ? 'menu bar icon or with ⌘Q' : 'tray icon'}.
      </p>
      {#if s.keepRunning && background.trayError}
        <p class="error hint" role="alert">{background.trayError}</p>
      {/if}
      {#if s.keepRunning}
        <label class="toggle">
          <input type="checkbox" checked={s.openAtLogin} onchange={(e) => applyBackground({ openAtLogin: e.currentTarget.checked })} />
          <span>Open Notter when you sign in</span>
        </label>
        <p class="muted hint">Starts quietly in the {isMac ? 'menu bar' : 'tray'}, ready for Quick Note.</p>
        {#if s.openAtLogin && background.loginError}
          <p class="error hint" role="alert">{background.loginError}</p>
        {/if}
      {/if}
    {/if}
  {:else}
    <p class="muted">Share text or a link to Notter from any app (Share → Notter) and it's saved as a note.</p>
  {/if}
  <div class="field">
    <span>{desktop ? 'Save quick notes in' : 'Save shared notes in'}</span>
    <select value={s.captureFolder} onchange={(e) => store.updateSettings({ captureFolder: e.currentTarget.value })} aria-label="Folder for quick notes">
      <option value="">Notes</option>
      {#each choices as f (f.path)}<option value={f.path}>{f.label}</option>{/each}
    </select>
  </div>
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

  .muted {
    margin: 0 0 10px;
    color: var(--text-muted);
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .muted b {
    color: var(--text);
  }

  .error {
    margin: 4px 0 8px;
    color: var(--danger);
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .toggle {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 8px 0;
    font-size: 0.9rem;
  }

  .toggle input {
    width: 16px;
    height: 16px;
    accent-color: var(--accent);
  }

  /* Explains the toggle above it, lined up with its text. */
  .hint {
    margin-top: -4px;
    padding-left: 32px;
  }

  .field {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: 8px 0;
    font-size: 0.9rem;
  }

  .keys {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .keys input {
    width: 150px;
    height: 30px;
    text-align: center;
    cursor: pointer;
    caret-color: transparent;
    font-size: 0.85rem;
  }

  select {
    max-width: 60%;
    padding: 5px 8px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--field);
    color: var(--text);
    font: inherit;
    font-size: 0.85rem;
  }
</style>
