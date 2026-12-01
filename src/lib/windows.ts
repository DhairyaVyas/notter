// Notes in their own windows (desktop): opening one, and keeping every window
// up to date when another window changes a note, a folder or a setting.
//
// Each window has its own copy of the note list. Saving in one window tells the
// others through an app-wide event, so their lists, their open note (if it has
// no unsaved edits) and their settings follow at once.

import { call, isTauri, type NoteMeta, type Settings } from './api'

/** The note a window shows on its own (`index.html?note=<id>`); null in the main window. */
export function soloNoteId(): string | null {
  if (typeof location === 'undefined') return null
  return new URLSearchParams(location.search).get('note') || null
}

/** Opens a note in its own window (or brings that window to the front).
 *  `side`: the main window takes the left half of the screen and the note the right. */
export async function openNoteWindow(id: string, title: string, side = false): Promise<void> {
  if (!isTauri) {
    // The browser preview: a new tab with only that note.
    window.open(`${location.pathname}?note=${encodeURIComponent(id)}`, '_blank')
    return
  }
  await call('open_note_window', { id, title, side })
}

/** What one window tells the others. */
export interface WindowNews {
  from: string
  /** Notes changed (saved, pinned, moved, …), as they are now. */
  metas: NoteMeta[]
  /** Notes deleted for good. */
  removed: string[]
  /** Folders changed (or many notes did): reload the whole list. */
  refresh: boolean
  settings: Settings | null
}

const EVENT = 'notter-windows'

let label: Promise<string> | null = null
function ownLabel(): Promise<string> {
  label ??= import('@tauri-apps/api/window').then((m) => m.getCurrentWindow().label)
  return label
}

/** Collects changes for a moment, then tells the other windows in one go. */
export class WindowNewsSender {
  private metas = new Map<string, NoteMeta>()
  private removed = new Set<string>()
  private refresh = false
  private settings: Settings | null = null
  private timer: ReturnType<typeof setTimeout> | undefined

  note(meta: NoteMeta): void {
    this.removed.delete(meta.id)
    this.metas.set(meta.id, meta)
    this.later()
  }

  gone(id: string): void {
    this.metas.delete(id)
    this.removed.add(id)
    this.later()
  }

  everything(): void {
    this.refresh = true
    this.later()
  }

  setting(s: Settings): void {
    this.settings = s
    this.later()
  }

  private later(): void {
    if (!isTauri) return
    clearTimeout(this.timer)
    this.timer = setTimeout(() => void this.send(), 30)
  }

  private async send(): Promise<void> {
    const news: Omit<WindowNews, 'from'> = {
      metas: [...this.metas.values()],
      removed: [...this.removed],
      refresh: this.refresh,
      settings: this.settings,
    }
    this.metas = new Map()
    this.removed = new Set()
    this.refresh = false
    this.settings = null
    try {
      const [{ emit }, from] = await Promise.all([import('@tauri-apps/api/event'), ownLabel()])
      await emit(EVENT, { ...news, from })
    } catch {
      /* no other windows to tell */
    }
  }
}

/** Calls `handler` with news from the other windows. */
export async function listenToOtherWindows(handler: (news: WindowNews) => void): Promise<() => void> {
  if (!isTauri) return () => {}
  const [{ listen }, me] = await Promise.all([import('@tauri-apps/api/event'), ownLabel()])
  return listen<WindowNews>(EVENT, (e) => {
    if (e.payload.from !== me) handler(e.payload)
  })
}
