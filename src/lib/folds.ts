// Folded headings per note, remembered on this device only (never written to
// the note's file). Kept in localStorage for the most recent notes; if that is
// unavailable, just for this session.

const KEY = 'notter.folds'
const MAX_NOTES = 300

const memory = new Map<string, string[]>()

/** The stored folds ({} if missing or unreadable), or null if storage can't be used. */
function read(): Record<string, string[]> | null {
  let raw: string | null
  try {
    raw = localStorage.getItem(KEY)
  } catch {
    return null
  }
  try {
    const data: unknown = raw ? JSON.parse(raw) : {}
    return data && typeof data === 'object' && !Array.isArray(data) ? (data as Record<string, string[]>) : {}
  } catch {
    return {}
  }
}

/** The folded headings saved for a note (keys from the editor's getFolds()). */
export function loadFolds(noteId: string): string[] {
  const list = read()?.[noteId] ?? memory.get(noteId)
  return Array.isArray(list) ? list.filter((k): k is string => typeof k === 'string') : []
}

export function saveFolds(noteId: string, folds: string[]): void {
  if (folds.length) memory.set(noteId, folds)
  else memory.delete(noteId)
  try {
    const data = read()
    if (!data) return
    delete data[noteId]
    if (folds.length) data[noteId] = folds // most recent last
    const ids = Object.keys(data)
    for (const id of ids.slice(0, Math.max(0, ids.length - MAX_NOTES))) delete data[id]
    localStorage.setItem(KEY, JSON.stringify(data))
  } catch {
    // Storage full or switched off: the folds last for this session.
  }
}
