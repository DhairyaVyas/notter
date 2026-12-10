import { describe, expect, it } from 'vitest'
import type { Todo } from './api'
import { groupTodos } from './todos'

const todo = (title: string, line: number, text: string, due: string | null = null, folder = ''): Todo => ({
  id: title,
  title,
  folder,
  line,
  text,
  due,
  timed: true,
  repeat: '',
})

describe('the To-dos list', () => {
  it('groups to-dos by when they are due, and leaves templates and hidden folders out', () => {
    const now = new Date(2026, 11, 9, 14, 5)
    const g = groupTodos(
      [
        todo('Errands', 4, 'Bins', '2026-12-10 07:00'),
        todo('Errands', 2, 'Call', '2026-12-09 09:00'),
        todo('Work', 1, 'Report', '2026-12-09 17:00'),
        todo('Work', 3, 'Plan'),
        todo('Alpha', 7, 'Read'),
        todo('Template', 1, 'Item', null, 'Templates'),
        todo('Old', 1, 'Archived', '2026-01-01 09:00', 'Archive'),
        todo('Due now', 1, 'Now', '2026-12-09 14:05'),
      ],
      now,
      (folder) => folder === 'Templates' || folder === 'Archive',
    )
    const texts = (list: Todo[]) => list.map((t) => t.text)
    expect(texts(g.overdue)).toEqual(['Call', 'Now'])
    expect(texts(g.today)).toEqual(['Report'])
    expect(texts(g.upcoming)).toEqual(['Bins'])
    expect(texts(g.undated)).toEqual(['Read', 'Plan'])
  })
})
