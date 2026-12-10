<script lang="ts">
  import { onMount, tick, untrack } from 'svelte'
  import { NOTE_FONTS } from './lib/fonts'
  import { api, call, isTauri } from './lib/api'
  import { store, type Pane } from './lib/store.svelte'
  import BulkPanel from './lib/components/BulkPanel.svelte'
  import ColumnResizer from './lib/components/ColumnResizer.svelte'
  import { watchShares } from './lib/receiveShare'
  import { copyAsMarkdown } from './lib/share'
  import { watchReminderTaps } from './lib/reminderTaps'
  import { watchWidgets } from './lib/widgets.svelte'
  import { watchSystemBars } from './lib/systemBars'
  import { watchBarTheme, watchSecureScreen } from './lib/androidScreen.svelte'
  import { watchUpdates } from './lib/updates.svelte'
  import { watchBackButton } from './lib/backButton'
  import CommandPalette from './lib/components/CommandPalette.svelte'
  import HistoryPanel from './lib/components/HistoryPanel.svelte'
  import CsvViewer from './lib/components/CsvViewer.svelte'
  import PasswordDialog from './lib/components/PasswordDialog.svelte'
  import EditorPane from './lib/components/EditorPane.svelte'
  import NoteList from './lib/components/NoteList.svelte'
  import Overlays from './lib/components/Overlays.svelte'
  import SettingsPanel from './lib/components/SettingsPanel.svelte'
  import Sidebar from './lib/components/Sidebar.svelte'
  import SyncQuestion from './lib/components/SyncQuestion.svelte'
  import Welcome from './lib/components/Welcome.svelte'
  import WordCount from './lib/components/WordCount.svelte'

  let failed = $state<string | null>(null)
  const isMac = $derived(store.info?.platform === 'macos')
  const depth: Record<Pane, number> = { folders: 0, list: 1, editor: 2 }

  onMount(() => {
    const mq = window.matchMedia('(max-width: 720px)')
    const setNarrow = () => {
      store.narrow = mq.matches
    }
    setNarrow()
    mq.addEventListener('change', setNarrow)

    // Android: room for the status bar, navigation bar and camera cut-out (from the start).
    const unwatchBars = watchSystemBars()
    // Android: no screenshots or recent-apps preview while a locked note is open,
    // and status bar icons that match the app's theme.
    let unwatchSecure: (() => void) | undefined
    let unwatchBarTheme: (() => void) | undefined
    // Android: text shared to Notter from other apps becomes a note.
    let unwatchShares: (() => void) | undefined
    // A clicked reminder notification opens its note.
    let unwatchTaps: (() => void) | undefined
    // Android: home-screen widgets.
    let unwatchWidgets: (() => void) | undefined
    // Android: the Back button / back gesture.
    let unwatchBack: (() => void) | undefined
    // A newer version of Notter.
    let unwatchUpdates: (() => void) | undefined
    store
      .init()
      .then(() => {
        // Shared text and reminder taps open in the main window, not in a note's own window.
        if (store.solo) return
        unwatchShares = watchShares()
        unwatchUpdates = watchUpdates()
        unwatchTaps = watchReminderTaps()
        unwatchWidgets = watchWidgets()
        unwatchSecure = watchSecureScreen()
        unwatchBarTheme = watchBarTheme()
        if (store.info?.platform === 'android') unwatchBack = watchBackButton()
      })
      .catch((e) => (failed = String(e)))
      .finally(async () => {
        await tick()
        requestAnimationFrame(() =>
          void api
            .frontendReady()
            .then((ms) => (store.startupMs = ms))
            .catch(() => {}),
        )
      })

    // Save pending edits whenever the app loses focus, and sync when it goes
    // to the background (minimized, or another app on a phone) or closes.
    const onBlur = () => void store.flushEditor?.()
    const onHide = () => {
      if (document.visibilityState === 'hidden') {
        void (store.flushEditor?.() ?? Promise.resolve()).then(() => call('sync_flush').catch(() => {}))
      }
    }
    document.addEventListener('visibilitychange', onHide)
    window.addEventListener('blur', onBlur)
    let unlistenClose: (() => void) | undefined
    if (isTauri) {
      void import('@tauri-apps/api/window').then(async ({ getCurrentWindow }) => {
        unlistenClose = await getCurrentWindow().onCloseRequested(async (event) => {
          // A note in its own window saves and closes (Tauri closes it after this).
          if (store.solo) {
            await store.flushEditor?.()
            return
          }
          // The app decides what closing means: quit, or (keep running in the
          // tray) hide the window, which it has already done.
          event.preventDefault()
          await store.flushEditor?.()
          await call('sync_flush').catch(() => {})
          await api.closeMainWindow().catch(() => getCurrentWindow().destroy())
        })
      })
    }
    return () => {
      mq.removeEventListener('change', setNarrow)
      document.removeEventListener('visibilitychange', onHide)
      window.removeEventListener('blur', onBlur)
      unlistenClose?.()
      unwatchShares?.()
      unwatchUpdates?.()
      unwatchTaps?.()
      unwatchWidgets?.()
      unwatchSecure?.()
      unwatchBarTheme?.()
      unwatchBars()
      unwatchBack?.()
    }
  })

  // Theme + accent colour.
  $effect(() => {
    const s = store.settings
    if (!s) return
    const root = document.documentElement
    if (s.theme === 'system') delete root.dataset.theme
    else root.dataset.theme = s.theme
    root.style.setProperty('--accent', s.accent)
    // Note text: size, font and width.
    const font = NOTE_FONTS.find((f) => f.id === s.noteFont)
    // Handwriting is small for its size, so it gets a little more room.
    root.style.setProperty('--note-font-size', `${Math.round((s.noteFontSize || 16) * (font?.scale ?? 1))}px`)
    root.style.setProperty('--note-font', font?.css ?? 'inherit')
    const widths: Record<string, string> = { narrow: '600px', normal: '720px', wide: '920px', full: '100%' }
    root.style.setProperty('--note-width', widths[s.noteWidth] ?? '720px')
  })

  // A note in its own window: the window is named after the note, and closes
  // once the note is gone (deleted for good, here or in another window).
  let soloShown = false
  $effect(() => {
    if (!store.solo || !store.loaded) return
    const title = store.selected?.title || (store.selected ? 'New Note' : '')
    if (store.selectedId) soloShown = true
    else if (soloShown || !store.notes.has(store.solo)) {
      void closeSoloWindow()
      return
    }
    if (!isTauri) {
      document.title = title || 'Notter'
      return
    }
    void import('@tauri-apps/api/window').then(({ getCurrentWindow }) => getCurrentWindow().setTitle(title || 'Notter'))
  })

  async function closeSoloWindow() {
    if (!isTauri) return window.close()
    const { getCurrentWindow } = await import('@tauri-apps/api/window')
    await getCurrentWindow().destroy()
  }

  // Whole-app zoom (Ctrl/Cmd + = / - / 0).
  $effect(() => {
    const z = store.settings?.zoom ?? 1
    void setZoom(z)
  })

  async function setZoom(z: number) {
    if (isTauri) {
      try {
        const { getCurrentWebview } = await import('@tauri-apps/api/webview')
        await getCurrentWebview().setZoom(z)
        return
      } catch {
        /* fall back to CSS zoom */
      }
    }
    document.documentElement.style.setProperty('zoom', String(z))
  }

  function zoomBy(step: number) {
    const cur = store.settings?.zoom ?? 1
    const next = step === 0 ? 1 : Math.round(Math.min(2, Math.max(0.7, cur + step)) * 10) / 10
    void store.updateSettings({ zoom: next })
    store.notify(`Zoom ${Math.round(next * 100)}%`)
  }

  // Back/Forward history: remember every note, folder and the settings page as they're opened.
  $effect(() => {
    if (!store.hasLibrary) return
    const entry = { view: $state.snapshot(store.view), noteId: store.selectedId, settings: store.settingsOpen }
    untrack(() => store.recordNav(entry))
  })

  // Mouse back/forward buttons. Handled here (and the browser's own handling
  // cancelled) so they work the same on every system.
  function onMouseButton(e: MouseEvent) {
    if (e.button !== 3 && e.button !== 4) return
    e.preventDefault()
    if (e.type !== 'mouseup' || !store.hasLibrary || store.dialog || store.paletteOpen || store.csv) return
    if (e.button === 3) void store.goBack()
    else void store.goForward()
  }

  // Phone-style navigation: the system back gesture goes up one level.
  $effect(() => {
    if (store.narrow && store.pane !== 'folders' && !history.state?.notter) {
      history.pushState({ notter: true }, '')
    }
  })

  function onPopState() {
    if (!store.narrow) return
    if (store.csv) {
      // Back closes the CSV viewer (full screen on phones) and stays on the note.
      store.csv = null
    } else if (store.pane === 'editor') {
      void store.backToList()
    } else if (store.pane === 'list') {
      store.pane = 'folders'
    }
    if (store.pane !== 'folders') history.pushState({ notter: true }, '')
  }

  function inEditor(): boolean {
    const el = document.activeElement
    return !!el && (el.closest('.ProseMirror') !== null || el.tagName === 'INPUT' || el.tagName === 'TEXTAREA')
  }

  // Esc twice quickly closes the open note (a note in its own window closes the
  // window). An Esc that closes or clears something else (a menu, a popup, the
  // find bar, extra cursors, a search) doesn't count. `escFree`: nothing was
  // open when this Esc came (seen before anything handles it).
  let escFree = false
  let lastEsc = 0
  const ESC_TWICE_MS = 600

  function onKeyCapture(e: KeyboardEvent) {
    if (e.key !== 'Escape') return
    const t = e.target instanceof HTMLElement ? e.target : null
    const field = !!t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT')
    escFree =
      !e.repeat &&
      !e.ctrlKey &&
      !e.metaKey &&
      !e.altKey &&
      !e.shiftKey &&
      !field &&
      !store.findOpen &&
      !store.multi.size &&
      !store.menu &&
      !document.querySelector('.notter-popup, [role="menu"], [role="dialog"], .multi-caret, .multi-selected')
  }

  function escTwice(e: KeyboardEvent) {
    const open = !!store.selectedId && (store.solo || !store.narrow || store.pane === 'editor')
    // The editor marks every Esc as handled (ProseMirror does), so only Esc
    // elsewhere is checked for that; extra cursors are seen above.
    const used = e.defaultPrevented && !(e.target instanceof Element && e.target.closest('.ProseMirror'))
    if (!escFree || used || !open) {
      lastEsc = 0
      return
    }
    const now = performance.now()
    if (now - lastEsc > ESC_TWICE_MS) {
      lastEsc = now
      return
    }
    lastEsc = 0
    e.preventDefault()
    void closeNote()
  }

  async function closeNote() {
    if (store.solo) {
      // Saves first (onCloseRequested), then the window closes.
      if (!isTauri) return window.close()
      const { getCurrentWindow } = await import('@tauri-apps/api/window')
      return getCurrentWindow().close()
    }
    const id = store.selectedId
    await store.closeNote()
    await tick()
    // Keyboard focus to the closed note in the list (arrows go on from there).
    const row = id && !store.narrow ? document.querySelector<HTMLElement>(`.notes [data-note="${CSS.escape(id)}"]`) : null
    if (row) row.focus()
    else if (document.activeElement instanceof HTMLElement) document.activeElement.blur()
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') escTwice(e)
    if (!store.hasLibrary || store.dialog || store.passwordDialog || store.history || store.csv || store.wordCount) return
    const mod = isMac ? e.metaKey : e.ctrlKey
    // Back / Forward: Alt+←/→ (Windows, Linux), ⌘[ / ⌘] (Mac).
    const back = isMac ? e.metaKey && e.key === '[' : e.altKey && !e.ctrlKey && !e.shiftKey && e.key === 'ArrowLeft'
    const fwd = isMac ? e.metaKey && e.key === ']' : e.altKey && !e.ctrlKey && !e.shiftKey && e.key === 'ArrowRight'
    if ((back || fwd) && !store.paletteOpen) {
      e.preventDefault()
      void (back ? store.goBack() : store.goForward())
      return
    }
    if (e.key === 'F11' && !mod && !e.altKey && !e.shiftKey && !store.solo) {
      e.preventDefault()
      if (store.selectedId || store.focus) store.focus = !store.focus
      return
    }
    if (!mod) return
    const key = e.key.toLowerCase()
    if (!e.altKey && (key === '=' || key === '+' || key === '-' || (key === '0' && !e.shiftKey))) {
      e.preventDefault()
      zoomBy(key === '0' ? 0 : key === '-' ? -0.1 : 0.1)
      return
    }
    if (key === '/' || e.code === 'Slash') {
      e.preventDefault()
      store.menu = null
      store.paletteNotes = false
      store.paletteOpen = !store.paletteOpen
      return
    }
    // Ctrl/⌘+K: go to a note by its title (Ctrl+P prints).
    if (key === 'k' && !e.shiftKey && !e.altKey) {
      e.preventDefault()
      store.menu = null
      const open = store.paletteOpen && store.paletteNotes
      store.paletteNotes = true
      store.paletteOpen = !open
      return
    }
    if (store.settingsOpen || store.paletteOpen) return
    if (key === 'n' && e.shiftKey) {
      e.preventDefault()
      void store.newFolder(store.view.kind === 'folder' ? store.view.path : '')
    } else if (key === 'o' && e.shiftKey) {
      e.preventDefault()
      void store.updateSettings({ outlineVisible: !store.settings?.outlineVisible })
    } else if (key === 'n' && !e.shiftKey) {
      e.preventDefault()
      void store.newNote()
    } else if (key === 'd' && !e.shiftKey && !e.altKey) {
      e.preventDefault()
      void store.openDailyNote()
    } else if (isMac ? e.altKey && !e.shiftKey && (key === 'f' || e.code === 'KeyF') : key === 'h' && !e.shiftKey && !e.altKey) {
      // Find and Replace: Ctrl+H, ⌘⌥F on a Mac (⌘H hides the app there).
      e.preventDefault()
      if (store.selectedId) {
        store.findOpen = true
        store.replaceOpen = true
      }
    } else if (key === 'f' && e.shiftKey) {
      e.preventDefault()
      void store.searchAllNotes()
    } else if (key === 'f') {
      e.preventDefault()
      if (store.selectedId) {
        store.findOpen = true
        store.replaceOpen = false
      } else store.focusSearch?.()
    } else if (key === ',') {
      e.preventDefault()
      store.openSettings()
    } else if (key === 'c' && e.shiftKey && !e.altKey && store.selectedId) {
      e.preventDefault()
      void copyAsMarkdown(store.selectedId)
    } else if ((key === 'backspace' || key === 'delete') && store.selectedId && !inEditor()) {
      e.preventDefault()
      void store.deleteNote(store.selectedId)
    }
  }

  const sidebarHidden = $derived(!!store.settings?.sidebarCollapsed)
  const listHidden = $derived(!!store.settings?.listCollapsed)
  // Focus mode ends when no note is open.
  $effect(() => {
    if (!store.selectedId && store.focus) store.focus = false
  })

  // Column widths: dragged by their right edges, saved in settings. The note
  // always keeps at least EDITOR_MIN pixels, so a small window caps the columns.
  const SIDEBAR = { min: 160, max: 420, reset: 230 }
  const LIST = { min: 220, max: 640, reset: 320 }
  const EDITOR_MIN = 380
  let winW = $state(window.innerWidth)
  /** Widths while an edge is being dragged (saved when it's let go). */
  let dragging = $state<{ sidebar?: number; list?: number }>({})
  const fit = (w: number, min: number, max: number) => Math.round(Math.min(Math.max(min, max), Math.max(min, w)))
  const sidebarMax = $derived(Math.min(SIDEBAR.max, winW * 0.3))
  const sidebarW = $derived(fit(dragging.sidebar ?? store.settings?.sidebarWidth ?? SIDEBAR.reset, SIDEBAR.min, sidebarMax))
  const listMax = $derived(Math.min(LIST.max, winW - (sidebarHidden ? 0 : sidebarW) - EDITOR_MIN))
  const listW = $derived(fit(dragging.list ?? store.settings?.listWidth ?? LIST.reset, LIST.min, listMax))

  async function saveWidth(which: 'sidebar' | 'list', width: number) {
    // Hold the new width until it's saved (no jump back to the old one meanwhile).
    dragging = { [which]: width }
    try {
      await store.updateSettings(which === 'sidebar' ? { sidebarWidth: width } : { listWidth: width })
    } finally {
      dragging = {}
    }
  }
</script>

<svelte:window bind:innerWidth={winW} onkeydowncapture={onKeyCapture} onkeydown={onKey} onpopstate={onPopState} onmousedown={onMouseButton} onmouseup={onMouseButton} onauxclick={onMouseButton} />

{#if failed}
  <main class="fatal">
    <h1>Something went wrong</h1>
    <p>{failed}</p>
  </main>
{:else if !store.loaded}
  <div class="boot"></div>
{:else if !store.hasLibrary}
  <Welcome />
{:else if store.solo}
  <div class="solo">
    {#if store.selectedId}<EditorPane />{/if}
  </div>
{:else if store.narrow}
  <div class="stack">
    {#each ['folders', 'list', 'editor'] as const as p (p)}
      <div
        class="page"
        class:current={store.pane === p}
        style:transform="translateX({depth[p] === depth[store.pane] ? 0 : depth[p] < depth[store.pane] ? -28 : 100}%)"
        aria-hidden={store.pane !== p}
        inert={store.pane !== p}
      >
        {#if p === 'folders'}<Sidebar />{:else if p === 'list'}<NoteList />{:else}<EditorPane />{/if}
      </div>
    {/each}
  </div>
{:else}
  <div
    class="shell"
    class:no-sidebar={sidebarHidden || store.focus}
    class:no-list={listHidden || store.focus}
    class:resizing={dragging.sidebar !== undefined || dragging.list !== undefined}
    style:--sidebar-w={sidebarHidden || store.focus ? null : `${sidebarW}px`}
    style:--list-w={listHidden || store.focus ? null : `${listW}px`}
  >
    <div class="col sidebar-col" inert={sidebarHidden || store.focus}><Sidebar /></div>
    <div class="col list-col" inert={listHidden || store.focus}><NoteList /></div>
    <div class="col editor-col"><EditorPane />{#if store.multi.size > 1}<BulkPanel />{/if}</div>
    {#if !sidebarHidden && !store.focus}
      <ColumnResizer
        value={sidebarW}
        min={SIDEBAR.min}
        max={Math.max(SIDEBAR.min, Math.round(sidebarMax))}
        reset={SIDEBAR.reset}
        left="var(--sidebar-w)"
        label="Folders column width"
        onchange={(w) => (dragging = { sidebar: w })}
        oncommit={(w) => saveWidth('sidebar', w)}
      />
    {/if}
    {#if !listHidden && !store.focus}
      <ColumnResizer
        value={listW}
        min={LIST.min}
        max={Math.max(LIST.min, Math.round(listMax))}
        reset={LIST.reset}
        left="calc(var(--sidebar-w) + var(--list-w))"
        label="Notes column width"
        onchange={(w) => (dragging = { list: w })}
        oncommit={(w) => saveWidth('list', w)}
      />
    {/if}
  </div>
{/if}

<Overlays />
<!-- A note in its own window opens Settings in the main window (store.openSettings). -->
{#if store.settingsOpen && !store.solo}<SettingsPanel />{/if}
{#if store.paletteOpen}<CommandPalette />{/if}
<HistoryPanel />
<CsvViewer />
<PasswordDialog />
<WordCount />
<!-- "Sync wants to delete N notes" (main window only, desktop and phones alike). -->
{#if store.hasLibrary && !store.solo}<SyncQuestion />{/if}

<style>
  .boot {
    height: 100%;
    background: var(--bg);
  }

  .fatal {
    padding: 48px;
    color: var(--text-muted);
  }

  .shell {
    --sidebar-w: 230px;
    --list-w: 320px;
    position: relative;
    display: grid;
    grid-template-columns: var(--sidebar-w) var(--list-w) minmax(0, 1fr);
    /* A phone on its side: clear of the status bar, a side navigation bar and
       the camera cut-out (0 on computers). Margins, not padding, so the column
       edges (ColumnResizer) stay where the columns are. */
    margin: max(env(safe-area-inset-top), var(--notter-inset-top, 0px))
      max(env(safe-area-inset-right), var(--notter-inset-right, 0px)) 0
      max(env(safe-area-inset-left), var(--notter-inset-left, 0px));
    height: calc(100% - max(env(safe-area-inset-top), var(--notter-inset-top, 0px)));
    transition: grid-template-columns 220ms ease;
  }

  .shell.resizing {
    transition: none;
  }

  .shell.no-sidebar {
    --sidebar-w: 0px;
  }

  .shell.no-list {
    --list-w: 0px;
  }

  .col {
    min-width: 0;
    height: 100%;
    overflow: hidden;
  }

  .editor-col {
    position: relative;
  }

  .sidebar-col {
    border-right: 1px solid var(--border);
  }

  .list-col {
    border-right: 1px solid var(--border);
  }

  .no-sidebar .sidebar-col,
  .no-list .list-col {
    border-right: 0;
  }

  .solo {
    position: relative;
    height: 100%;
  }

  .stack {
    position: relative;
    height: 100%;
    overflow: hidden;
    /* Not even focusing or scrolling to something on a page that's off to the
       side may scroll the stack sideways (the screen went blank). */
    overflow: clip;
    background: var(--bg);
  }

  .page {
    position: absolute;
    inset: 0;
    transition:
      transform 280ms cubic-bezier(0.2, 0.8, 0.2, 1),
      visibility 280ms;
    visibility: hidden;
    padding-top: max(env(safe-area-inset-top), var(--notter-inset-top, 0px));
    padding-right: max(env(safe-area-inset-right), var(--notter-inset-right, 0px));
    padding-left: max(env(safe-area-inset-left), var(--notter-inset-left, 0px));
    background: var(--bg);
  }

  .page.current {
    visibility: visible;
    box-shadow: -8px 0 24px rgba(0, 0, 0, 0.08);
  }

  @media (prefers-reduced-motion: reduce) {
    .shell,
    .page {
      transition: none;
    }
  }
</style>
