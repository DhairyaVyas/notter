// Search filters typed into the search box, next to normal words:
//
//   in:Work            notes in the folder "Work" (and its subfolders); in:"Work/Old Stuff"
//   #recipes           notes with that tag
//   is:pinned          is:locked, is:unpinned
//   has:checklist      has:todo (unticked items), has:image, has:link, has:attachment,
//                      has:reminder (a reminder not ticked off)
//   edited:today       edited:yesterday, edited:week, edited:month, edited:year,
//                      edited:2026-11-01, edited:>2026-11-01, edited:<2026-11-01
//   created:…          same as edited
//
// Put "-" in front to exclude: -in:Archive, -is:pinned, -#old.

import type { NoteMeta } from './api'
import { fold } from './text'

export type Filter =
  | { kind: 'in'; folder: string; not: boolean }
  | { kind: 'tag'; tag: string; not: boolean }
  | { kind: 'is'; what: 'pinned' | 'unpinned' | 'locked'; not: boolean }
  | { kind: 'has'; what: 'checklist' | 'todo' | 'image' | 'link' | 'attachment' | 'reminder'; not: boolean }
  | { kind: 'date'; field: 'updated' | 'created'; from: number; to: number; not: boolean }

export interface ParsedQuery {
  /** The words to search for, without the filters. */
  text: string
  filters: Filter[]
}

const DAY = 86_400_000

function startOfDay(t: number): number {
  const d = new Date(t)
  d.setHours(0, 0, 0, 0)
  return d.getTime()
}

/** A date value like "week" or ">2026-11-01" as a [from, to) time range. */
export function dateRange(value: string, now = Date.now()): [number, number] | null {
  const today = startOfDay(now)
  const v = value.toLowerCase()
  switch (v) {
    case 'today':
      return [today, Infinity]
    case 'yesterday':
      return [startOfDay(today - 1), today]
    case 'week':
      return [today - 6 * DAY, Infinity]
    case 'month':
      return [today - 30 * DAY, Infinity]
    case 'year':
      return [today - 365 * DAY, Infinity]
  }
  const m = /^([<>])?(\d{4})-(\d{1,2})(?:-(\d{1,2}))?$/.exec(v)
  if (!m) return null
  const [, op, y, mo, d] = m
  const start = new Date(Number(y), Number(mo) - 1, d ? Number(d) : 1).getTime()
  // Calendar arithmetic (not + 24 h), so days with a clock change are right.
  const end = d ? new Date(Number(y), Number(mo) - 1, Number(d) + 1).getTime() : new Date(Number(y), Number(mo), 1).getTime()
  if (op === '>') return [end, Infinity]
  if (op === '<') return [-Infinity, start]
  return [start, end]
}

/** Splits a query into words and filters (unknown "x:y" words stay as text). */
export function parseQuery(query: string, now = Date.now()): ParsedQuery {
  const filters: Filter[] = []
  const words: string[] = []
  // Tokens: -?key:"quoted value" | -?key:value | -?#tag | word
  const re = /(-?)(in|is|has|edited|created):"([^"]*)"|(-?)(in|is|has|edited|created):(\S+)|(-?)#([\p{L}\p{N}_\-/]+)|(\S+)/giu
  for (const m of query.matchAll(re)) {
    const not = (m[1] || m[4] || m[7]) === '-'
    const key = (m[2] ?? m[5])?.toLowerCase()
    const value = m[3] ?? m[6]
    if (m[8] !== undefined) {
      if (/^\d+$/.test(m[8])) words.push(`${not ? '-' : ''}#${m[8]}`)
      else filters.push({ kind: 'tag', tag: fold(m[8]), not })
      continue
    }
    if (m[9] !== undefined) {
      words.push(m[9])
      continue
    }
    const raw = m[0]
    if (key === 'in' && value) {
      filters.push({ kind: 'in', folder: fold(value.replace(/^\/+|\/+$/g, '')), not })
    } else if (key === 'is' && ['pinned', 'unpinned', 'locked'].includes(value.toLowerCase())) {
      filters.push({ kind: 'is', what: value.toLowerCase() as 'pinned' | 'unpinned' | 'locked', not })
    } else if (key === 'has' && ['checklist', 'todo', 'image', 'link', 'attachment', 'reminder'].includes(value.toLowerCase())) {
      filters.push({ kind: 'has', what: value.toLowerCase() as 'checklist', not })
    } else if ((key === 'edited' || key === 'created') && dateRange(value, now)) {
      const [from, to] = dateRange(value, now)!
      filters.push({ kind: 'date', field: key === 'edited' ? 'updated' : 'created', from, to, not })
    } else {
      words.push(raw)
    }
  }
  return { text: words.join(' '), filters }
}

/** Does a folder path match an `in:` value? By full path or by any folder's name. */
export function folderMatches(folder: string, wanted: string): boolean {
  const f = fold(folder)
  if (!wanted) return f === ''
  if (f === wanted || f.startsWith(wanted + '/')) return true
  // "in:meetings" also finds Work/Meetings (and its subfolders).
  const parts = f.split('/')
  const w = wanted.split('/')
  for (let i = 0; i + w.length <= parts.length; i++) {
    if (w.every((p, k) => parts[i + k] === p)) return true
  }
  return false
}

export interface FilterContext {
  /** Note ids having each tag (folded), for #tag filters. */
  tagged?: (tag: string) => Set<string> | undefined
  /** Content flags of a note (checklist, todo, image, link, attachment, reminder), if known. */
  has?: (id: string, what: string) => boolean | undefined
}

/** Whether a note passes all filters. Unknown content flags don't exclude notes. */
export function matchesFilters(m: NoteMeta, filters: Filter[], ctx: FilterContext = {}): boolean {
  for (const f of filters) {
    let ok: boolean
    switch (f.kind) {
      case 'in':
        ok = folderMatches(m.folder, f.folder)
        break
      case 'tag': {
        const ids = ctx.tagged?.(f.tag)
        ok = ids ? ids.has(m.id) : false
        break
      }
      case 'is':
        ok = f.what === 'pinned' ? m.pinned : f.what === 'unpinned' ? !m.pinned : !!m.locked
        break
      case 'has': {
        const v = ctx.has?.(m.id, f.what)
        ok = v ?? true
        break
      }
      case 'date': {
        const t = m[f.field]
        ok = t >= f.from && t < f.to
        break
      }
    }
    if (ok === f.not) return false
  }
  return true
}

/** Short help shown under the search box. */
export const FILTER_HELP: { example: string; meaning: string }[] = [
  { example: 'in:Work', meaning: 'in a folder' },
  { example: '#idea', meaning: 'with a tag' },
  { example: 'is:pinned', meaning: 'pinned (or is:locked)' },
  { example: 'has:todo', meaning: 'unticked to-dos (has:image, has:link)' },
  { example: 'has:reminder', meaning: 'with a reminder (⏰)' },
  { example: 'edited:week', meaning: 'edited lately (today, month, year)' },
  { example: 'created:2026-11', meaning: 'created in a month or on a day' },
  { example: '-in:Archive', meaning: '“-” leaves out' },
]
