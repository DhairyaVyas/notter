// What the Android home-screen widgets show (see widgets.svelte.ts).

import type { NoteMeta } from './api'
import { hiddenBy } from './hiddenFolders'

/** Notes per list (a big widget shows about 8). */
const PER_LIST = 25
/** One note as the widgets show it. */
export interface WidgetNote {
  id: string
  title: string
  preview: string
  updated: number
  pinned: boolean
  locked: boolean
}

export interface WidgetData {
  folders: string[]
  pinned: WidgetNote[]
  recent: WidgetNote[]
  byFolder: Record<string, WidgetNote[]>
}

const row = (m: NoteMeta): WidgetNote => ({
  id: m.id,
  title: m.title,
  // A locked note's text isn't shown (the widget says "Locked").
  preview: m.locked ? '' : m.preview.slice(0, 140),
  updated: m.updated,
  pinned: m.pinned,
  locked: m.locked,
})

/**
 * What the widgets' lists show: newest first, notes in Recently Deleted left out.
 * Pinned and Recent show what All Notes shows (not notes in `hidden` folders).
 */
export function widgetData(
  notes: Iterable<NoteMeta>,
  folders: readonly string[],
  shown: readonly string[],
  hidden: ReadonlySet<string> = new Set(),
): WidgetData {
  const live = [...notes].filter((m) => m.deleted == null).sort((a, b) => b.updated - a.updated)
  const all = live.filter((m) => !hiddenBy(hidden, m.folder))
  const byFolder: Record<string, WidgetNote[]> = {}
  for (const f of shown) byFolder[f] = live.filter((m) => m.folder === f).slice(0, PER_LIST).map(row)
  return {
    folders: [...folders].sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base' })),
    pinned: all.filter((m) => m.pinned).slice(0, PER_LIST).map(row),
    recent: all.slice(0, PER_LIST).map(row),
    byFolder,
  }
}

/** The note edited last (the "Last note" button). */
export function lastNote(notes: Iterable<NoteMeta>): NoteMeta | null {
  let best: NoteMeta | null = null
  for (const m of notes) if (m.deleted == null && (!best || m.updated > best.updated)) best = m
  return best
}
