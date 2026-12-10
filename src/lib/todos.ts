// The To-dos list: every note's open to-dos (api.listTodos), grouped by when
// their reminder goes off. Templates and folders hidden from All Notes are
// left out. No UI here.

import type { Todo } from './api'
import { parseDue } from './editor/whenscan'

export interface TodoGroups {
  /** The reminder's time has passed. */
  overdue: Todo[]
  /** Later today. */
  today: Todo[]
  upcoming: Todo[]
  /** No reminder on the line: by note, in the order of the note. */
  undated: Todo[]
}

const collator = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true })

export function groupTodos(todos: Todo[], now: Date, leaveOut: (folder: string) => boolean): TodoGroups {
  const groups: TodoGroups = { overdue: [], today: [], upcoming: [], undated: [] }
  const endOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1).getTime()
  for (const t of todos) {
    if (leaveOut(t.folder)) continue
    const due = t.due ? parseDue(t.due) : null
    if (!due) groups.undated.push(t)
    else if (due.getTime() <= now.getTime()) groups.overdue.push(t)
    else if (due.getTime() < endOfToday) groups.today.push(t)
    else groups.upcoming.push(t)
  }
  const byDue = (a: Todo, b: Todo) => (a.due! < b.due! ? -1 : a.due! > b.due! ? 1 : a.line - b.line)
  groups.overdue.sort(byDue)
  groups.today.sort(byDue)
  groups.upcoming.sort(byDue)
  groups.undated.sort((a, b) => collator.compare(a.title || 'New Note', b.title || 'New Note') || a.id.localeCompare(b.id) || a.line - b.line)
  return groups
}
