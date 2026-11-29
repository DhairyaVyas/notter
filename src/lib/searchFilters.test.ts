import { describe, expect, it } from 'vitest'
import type { NoteMeta } from './api'
import { dateRange, folderMatches, matchesFilters, parseQuery } from './searchFilters'

const NOW = new Date(2026, 10, 28, 15, 0).getTime()
const DAY = 86_400_000

function note(p: Partial<NoteMeta>): NoteMeta {
  return {
    id: 'a', path: 'a.md', folder: '', title: 'A', preview: '', created: NOW, updated: NOW,
    pinned: false, deleted: null, math: null, locked: false, flags: 0, ...p,
  }
}

describe('parseQuery', () => {
  it('separates words from filters', () => {
    const q = parseQuery('budget in:Work is:pinned #Money -in:"Work/Old Stuff" edited:week plain', NOW)
    expect(q.text).toBe('budget plain')
    expect(q.filters.map((f) => f.kind)).toEqual(['in', 'is', 'tag', 'in', 'date'])
    expect(q.filters[2]).toMatchObject({ kind: 'tag', tag: 'money', not: false })
    expect(q.filters[3]).toMatchObject({ kind: 'in', folder: 'work/old stuff', not: true })
  })

  it('keeps unknown or invalid filters as words', () => {
    expect(parseQuery('is:weird http://x.com #1 edited:someday', NOW)).toEqual({ text: 'is:weird http://x.com #1 edited:someday', filters: [] })
  })
})

describe('dateRange', () => {
  it('understands named ranges and dates', () => {
    const today = new Date(2026, 10, 28).getTime()
    expect(dateRange('today', NOW)).toEqual([today, Infinity])
    expect(dateRange('yesterday', NOW)).toEqual([new Date(2026, 10, 27).getTime(), today])
    expect(dateRange('2026-11-01', NOW)).toEqual([new Date(2026, 10, 1).getTime(), new Date(2026, 10, 2).getTime()])
    expect(dateRange('2026-11', NOW)).toEqual([new Date(2026, 10, 1).getTime(), new Date(2026, 11, 1).getTime()])
    expect(dateRange('>2026-11-01', NOW)).toEqual([new Date(2026, 10, 2).getTime(), Infinity])
    expect(dateRange('nope', NOW)).toBeNull()
  })
})

describe('matching', () => {
  it('matches folders by path or name, including subfolders', () => {
    expect(folderMatches('Work/Meetings/2026', 'work')).toBe(true)
    expect(folderMatches('Work/Meetings', 'meetings')).toBe(true)
    expect(folderMatches('Workshop', 'work')).toBe(false)
    expect(folderMatches('', '')).toBe(true)
  })

  it('applies every filter, with negation', () => {
    const n = note({ id: 'x', folder: 'Work', pinned: true, updated: NOW - 2 * DAY })
    const f = (q: string) => matchesFilters(n, parseQuery(q, NOW).filters, { tagged: (t) => (t === 'idea' ? new Set(['x']) : new Set()) })
    expect(f('in:work is:pinned')).toBe(true)
    expect(f('-in:work')).toBe(false)
    expect(f('#idea')).toBe(true)
    expect(f('#other')).toBe(false)
    expect(f('edited:week')).toBe(true)
    expect(f('edited:today')).toBe(false)
    expect(f('is:locked')).toBe(false)
    expect(f('has:todo')).toBe(true) // unknown content flags don't exclude
  })

  it('has:reminder finds notes with a reminder not ticked off', () => {
    const q = parseQuery('dentist has:reminder', NOW)
    expect(q.text).toBe('dentist')
    expect(q.filters).toEqual([{ kind: 'has', what: 'reminder', not: false }])
    const bits: Record<string, number> = { reminder: 32 }
    const ctx = (flags: number) => ({ has: (_id: string, what: string) => (flags & (bits[what] ?? 0)) !== 0 })
    expect(matchesFilters(note({}), q.filters, ctx(32))).toBe(true)
    expect(matchesFilters(note({}), q.filters, ctx(1))).toBe(false)
    expect(matchesFilters(note({}), parseQuery('-has:reminder', NOW).filters, ctx(32))).toBe(false)
  })
})
