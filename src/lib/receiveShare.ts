// Android: text shared to Notter from another app ("Share → Notter"). The Rust
// side saves each share as a note (in the Quick Note folder) and hands it over
// exactly once; this opens the new note. Checked at start-up, whenever the app
// comes back to the screen, and when Android says a share arrived.

import { api, listen, SHARE_EVENT, type NoteMeta } from './api'
import { store } from './store.svelte'

let running: Promise<void> | null = null
let again = false

/** Picks up shared text (if any). Calls while one is running make it look once more. */
export function checkShares(): Promise<void> {
  if (running) {
    again = true
    return running
  }
  running = (async () => {
    do {
      again = false
      let notes: NoteMeta[] = []
      try {
        notes = await api.takeShare()
      } catch (e) {
        store.showError(e)
      }
      if (notes.length) await openShared(notes)
    } while (again)
  })().finally(() => (running = null))
  return running
}

async function openShared(notes: NoteMeta[]): Promise<void> {
  if (notes.some((n) => n.folder && !store.folders.includes(n.folder))) {
    const snap = await api.listNotes().catch(() => null)
    if (snap) store.applySnapshot(snap)
  }
  notes.forEach((n) => store.upsert(n))
  const last = notes[notes.length - 1]
  store.settingsOpen = false
  store.paletteOpen = false
  store.menu = null
  if (store.query) store.setQuery('')
  const inFolder = last.folder && store.folders.includes(last.folder)
  await store.selectView(inFolder ? { kind: 'folder', path: last.folder } : { kind: 'all' })
  await store.selectNote(last.id)
  store.notify(notes.length === 1 ? 'Saved from share' : `Saved ${notes.length} notes from share`)
}

/** Starts watching for shares (Android only). Returns a function that stops it. */
export function watchShares(): () => void {
  if (store.info?.platform !== 'android') return () => {}
  void checkShares()
  const onVisible = () => {
    if (document.visibilityState === 'visible') void checkShares()
  }
  document.addEventListener('visibilitychange', onVisible)
  let unlisten: (() => void) | undefined
  let stopped = false
  void listen(SHARE_EVENT, () => void checkShares()).then((u) => (stopped ? u() : (unlisten = u)))
  return () => {
    stopped = true
    document.removeEventListener('visibilitychange', onVisible)
    unlisten?.()
  }
}
