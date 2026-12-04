// Android home-screen widgets (gen/android/.../Widgets.kt):
//
// - Notes list: pinned notes, recent notes or one folder. Whenever the notes
//   change, the lists get what they show (the newest notes of each), so they
//   stay right while Notter is closed.
// - Quick buttons: New note, Today's note, Last note (the one edited last), Search.
//
// A tapped widget opens Notter; its action is taken at start-up, whenever the
// app comes back to the screen, and when Android says a widget was tapped.

import { api, listen, WIDGET_TAP_EVENT, WIDGETS_CHANGED_EVENT, type WidgetAction } from './api'
import { store } from './store.svelte'
import { lastNote, widgetData } from './widgetData'

/** Wait for this quiet moment after the notes change before updating the widgets. */
const SETTLE_MS = 1500

let sent = ''

async function push(): Promise<void> {
  // Pinned and recent notes are kept ready even before there's a list widget:
  // Android pauses Notter in the background, so it couldn't fill a widget added
  // then until it was opened again ("Open Notter once…").
  const need = await api.widgetSources().catch(() => null)
  if (!need) return
  const json = JSON.stringify(widgetData(store.notes.values(), store.folders, need.folders, store.hiddenFolders))
  if (json === sent) return
  sent = json
  await api.widgetsUpdate(json).catch(() => (sent = ''))
}

async function act(a: WidgetAction): Promise<void> {
  store.settingsOpen = false
  store.paletteOpen = false
  store.menu = null
  switch (a.what) {
    case 'open':
      if (a.note) await store.openReminderNote(a.note)
      break
    case 'new':
      // From a folder's list: the new note goes into that folder.
      if (a.folder && store.folders.includes(a.folder)) await store.selectView({ kind: 'folder', path: a.folder })
      await store.newNote()
      break
    case 'today':
      await store.openDailyNote()
      break
    case 'last': {
      const m = lastNote(store.notes.values())
      if (m) await store.openReminderNote(m.id)
      break
    }
    case 'search':
      if (store.view.kind !== 'all') await store.selectView({ kind: 'all' })
      store.pane = 'list'
      focusSearchSoon()
      break
  }
}

/**
 * Puts the cursor in the search box. Right after Android brings Notter back,
 * a focus can get lost while the page wakes up, so it's tried for a moment.
 */
function focusSearchSoon(): void {
  let tries = 0
  const attempt = () => {
    store.focusSearch?.()
    if (document.activeElement instanceof HTMLInputElement || ++tries >= 20) return
    setTimeout(attempt, 100)
  }
  requestAnimationFrame(attempt)
}

let taking: Promise<void> | null = null
function takeAction(): Promise<void> {
  taking ??= (async () => {
    const a = await api.takeWidgetAction().catch(() => null)
    if (a) await act(a)
  })().finally(() => (taking = null))
  return taking
}

/** Android: keeps the widgets up to date and does what tapped widgets ask. Returns a function that stops it. */
export function watchWidgets(): () => void {
  if (store.info?.platform !== 'android') return () => {}
  let timer: ReturnType<typeof setTimeout> | undefined
  const soon = (ms = SETTLE_MS) => {
    clearTimeout(timer)
    timer = setTimeout(() => void push(), ms)
  }
  const stopEffect = $effect.root(() => {
    $effect(() => {
      void store.notes
      void store.folders
      void store.hiddenFolders
      soon()
    })
  })
  const unlisten: (() => void)[] = []
  let stopped = false
  const keep = (u: () => void) => (stopped ? u() : unlisten.push(u))
  void listen(WIDGET_TAP_EVENT, () => void takeAction()).then(keep)
  void listen(WIDGETS_CHANGED_EVENT, () => {
    sent = ''
    soon(0)
  }).then(keep)
  const onVisible = () => {
    if (document.visibilityState === 'visible') void takeAction()
    // Going to the background: the widgets get the latest notes now.
    else {
      clearTimeout(timer)
      void push()
    }
  }
  document.addEventListener('visibilitychange', onVisible)
  void takeAction()
  return () => {
    stopped = true
    clearTimeout(timer)
    stopEffect()
    document.removeEventListener('visibilitychange', onVisible)
    unlisten.splice(0).forEach((u) => u())
  }
}
