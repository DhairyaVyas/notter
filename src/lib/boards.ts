// Which notes show as a board (••• → Show as Board), remembered on this
// device only (never written to the note), like folded headings (folds.ts).

const KEY = 'notter.boards'
const MAX_NOTES = 300

let memory: string[] = []

function read(): string[] {
  try {
    const data: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]')
    return Array.isArray(data) ? data.filter((x): x is string => typeof x === 'string') : []
  } catch {
    return memory
  }
}

export function isBoard(noteId: string): boolean {
  return read().includes(noteId)
}

export function setBoard(noteId: string, on: boolean): void {
  const list = read().filter((id) => id !== noteId)
  if (on) list.push(noteId) // most recent last
  memory = list.slice(-MAX_NOTES)
  try {
    localStorage.setItem(KEY, JSON.stringify(memory))
  } catch {
    // Not saved: just for this session.
  }
}
