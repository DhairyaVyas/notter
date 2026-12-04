import { describe, expect, it } from 'vitest'
import type { NoteMeta } from './api'
import { lastNote, widgetData } from './widgetData'

const note = (id: string, folder: string, updated: number, extra: Partial<NoteMeta> = {}): NoteMeta => ({
  id,
  path: `${folder}/${id}.md`,
  folder,
  title: `Note ${id}`,
  preview: `Text of ${id}`,
  created: 0,
  updated,
  pinned: false,
  deleted: null,
  math: null,
  locked: false,
  flags: 0,
  ...extra,
})

describe('home-screen widgets', () => {
  const notes = [
    note('a', '', 10, { pinned: true }),
    note('b', 'Work', 30),
    note('c', 'Work/Meetings', 20),
    note('d', 'Work', 40, { deleted: 50 }),
    note('e', 'Personal', 5, { pinned: true, locked: true, preview: 'secret' }),
  ]

  it('list pinned and recent notes, newest first, without deleted ones', () => {
    const d = widgetData(notes, ['Work', 'Personal', 'Work/Meetings'], [])
    expect(d.pinned.map((n) => n.id)).toEqual(['a', 'e'])
    expect(d.recent.map((n) => n.id)).toEqual(['b', 'c', 'a', 'e'])
    expect(d.folders).toEqual(['Personal', 'Work', 'Work/Meetings'])
    expect(d.byFolder).toEqual({})
  })

  it("show a folder's own notes (like the app), only for folders a widget shows", () => {
    const d = widgetData(notes, ['Work', 'Personal'], ['Work'])
    expect(Object.keys(d.byFolder)).toEqual(['Work'])
    expect(d.byFolder.Work.map((n) => n.id)).toEqual(['b'])
  })

  it('leave notes in folders hidden from All Notes out of Pinned and Recent', () => {
    const d = widgetData(notes, ['Work', 'Personal', 'Work/Meetings'], ['Work'], new Set(['Work', 'Personal']))
    expect(d.pinned.map((n) => n.id)).toEqual(['a'])
    expect(d.recent.map((n) => n.id)).toEqual(['a'])
    expect(d.byFolder.Work.map((n) => n.id)).toEqual(['b'])
  })

  it("never show a locked note's text", () => {
    const e = widgetData(notes, [], []).pinned.find((n) => n.id === 'e')!
    expect(e.locked).toBe(true)
    expect(e.preview).toBe('')
  })

  it('keep each list short', () => {
    const many = Array.from({ length: 60 }, (_, i) => note(`n${i}`, '', i))
    expect(widgetData(many, [], []).recent).toHaveLength(25)
  })

  it('open the note edited last with "Last note"', () => {
    expect(lastNote(notes)?.id).toBe('b')
    expect(lastNote([])).toBeNull()
  })
})
