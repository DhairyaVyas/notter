// Sorting a table by a column (jsdom): the header stays on top, numbers and
// words sort the way people expect, empty cells go last, one undo step.

import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import { undoDepth } from '@tiptap/pm/history'
import { CellSelection, TableMap, mergeCells } from '@tiptap/pm/tables'
import type { EditorView } from '@tiptap/pm/view'
import { mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

/** A Markdown table: the first row is the header. */
const table = (rows: string[][]) =>
  [`| ${rows[0].join(' | ')} |`, `| ${rows[0].map(() => '---').join(' | ')} |`, ...rows.slice(1).map((r) => `| ${r.join(' | ')} |`), ''].join(
    '\n',
  )

/** The text of every row's cell in column `col`, header first. */
function column(view: EditorView, col: number): string[] {
  const out: string[] = []
  view.state.doc.descendants((node) => {
    if (node.type.name !== 'table') return true
    node.forEach((row) => out.push(row.child(col).textContent))
    return false
  })
  return out
}

const TRIP = table([
  ['Place', 'Category', 'Notes'],
  ['Louvre', '🟦 Attraction', 'book ahead'],
  ['Le Comptoir', '🟥 Restaurant/Food', 'lunch'],
  ['Eiffel Tower', '🟦 Attraction', 'sunset'],
  ['Café de Flore', '🟥 Restaurant/Food', ''],
])

describe('sorting a table by a column', () => {
  it('sorts the rows under the header by the caret’s column; the header stays on top', () => {
    const { editor, view } = mount(TRIP)
    select(view, 'Category', { atEnd: true })
    expect(editor.tableAction('sortAsc')).toBe(true)
    // Same category: the rows keep their order (the sort is stable).
    expect(column(view, 0)).toEqual(['Place', 'Le Comptoir', 'Café de Flore', 'Louvre', 'Eiffel Tower'])
    // The caret is still in the header cell.
    expect(view.state.selection.$from.parent.textContent).toBe('Category')

    select(view, 'Louvre', { collapse: true })
    expect(editor.tableAction('sortAsc')).toBe(true)
    expect(editor.getMarkdown()).toBe(
      table([
        ['Place', 'Category', 'Notes'],
        ['Café de Flore', '🟥 Restaurant/Food', ''],
        ['Eiffel Tower', '🟦 Attraction', 'sunset'],
        ['Le Comptoir', '🟥 Restaurant/Food', 'lunch'],
        ['Louvre', '🟦 Attraction', 'book ahead'],
      ]),
    )
    expect(view.state.doc.firstChild!.child(0).child(0).type.name).toBe('tableHeader')
    expect(view.state.doc.firstChild!.child(1).child(0).type.name).toBe('tableCell')
  })

  it('sorts numbers by value: 9 before 10', () => {
    const { editor, view } = mount(table([['Day', 'Plan'], ['10', 'j'], ['9', 'i'], ['100', 'k'], ['1', 'a'], ['2', 'b']]))
    select(view, 'Day', { atEnd: true })
    editor.tableAction('sortAsc')
    expect(column(view, 0)).toEqual(['Day', '1', '2', '9', '10', '100'])
  })

  it('ignores capitals and accents (equal words keep their order)', () => {
    const { editor, view } = mount(table([['Word', 'n'], ['banana', '1'], ['Äpple', '2'], ['apple', '3'], ['Cafe', '4'], ['café', '5'], ['APPLE', '6']]))
    select(view, 'Word', { atEnd: true })
    editor.tableAction('sortAsc')
    expect(column(view, 0)).toEqual(['Word', 'Äpple', 'apple', 'APPLE', 'banana', 'Cafe', 'café'])
    expect(column(view, 1)).toEqual(['n', '2', '3', '6', '1', '4', '5'])
  })

  it('Z→A reverses the order; empty cells go last both ways', () => {
    const { editor, view } = mount(table([['Name', 'n'], ['', '1'], ['b', '2'], ['  ', '3'], ['c', '4'], ['a', '5']]))
    select(view, 'Name', { atEnd: true })
    editor.tableAction('sortAsc')
    expect(column(view, 0)).toEqual(['Name', 'a', 'b', 'c', '', ''])
    expect(column(view, 1)).toEqual(['n', '5', '2', '4', '1', '3'])
    editor.tableAction('sortDesc')
    expect(column(view, 0)).toEqual(['Name', 'c', 'b', 'a', '', ''])
    expect(column(view, 1)).toEqual(['n', '4', '2', '5', '1', '3'])
  })

  it('is one undo step, and nothing at all when already in order', () => {
    const { editor, view, onChange } = mount(TRIP)
    const before = editor.getMarkdown()
    select(view, 'Place', { atEnd: true })
    expect(editor.tableAction('sortAsc')).toBe(true)
    expect(undoDepth(view.state)).toBe(1)
    expect(column(view, 0)).toEqual(['Place', 'Café de Flore', 'Eiffel Tower', 'Le Comptoir', 'Louvre'])
    editor.undo()
    expect(editor.getMarkdown()).toBe(before)
    expect(undoDepth(view.state)).toBe(0)

    // Already in order (Z→A here): nothing changes, no undo step.
    const calls = onChange.mock.calls.length
    expect(editor.tableAction('sortDesc')).toBe(true)
    expect(onChange.mock.calls.length).toBe(calls)
    expect(undoDepth(view.state)).toBe(0)
    // Sorting twice in a row: the second time there's nothing to do.
    editor.tableAction('sortAsc')
    expect(editor.tableAction('sortAsc')).toBe(true)
    expect(onChange.mock.calls.length).toBe(calls + 1)
    expect(undoDepth(view.state)).toBe(1)
  })

  it('sorting right after typing is still its own undo step', () => {
    const { editor, view } = mount(table([['Name'], ['b'], ['c'], ['a']]))
    select(view, 'c', { atEnd: true })
    typeText(view, 'at')
    editor.tableAction('sortDesc')
    expect(column(view, 0)).toEqual(['Name', 'cat', 'b', 'a'])
    editor.undo()
    expect(column(view, 0)).toEqual(['Name', 'b', 'cat', 'a'])
  })

  it('keeps bold, links and other formatting in the cells', () => {
    const md = table([['Place', 'Link'], ['**Zoo**', '[map](https://example.com/zoo)'], ['*Aquarium* ==fun==', '[site](https://example.com/aq)']])
    const { editor, view } = mount(md)
    select(view, 'Place', { atEnd: true })
    editor.tableAction('sortAsc')
    expect(editor.getMarkdown()).toBe(
      table([['Place', 'Link'], ['*Aquarium* ==fun==', '[site](https://example.com/aq)'], ['**Zoo**', '[map](https://example.com/zoo)']]),
    )
  })

  it('sorts by the first column of a cell selection, and keeps the selection on the same cells', () => {
    const { editor, view } = mount(table([['A', 'B', 'C'], ['1', 'z', 'x'], ['2', 'y', 'w'], ['3', 'x', 'v']]))
    const t = view.state.doc.firstChild!
    const map = TableMap.get(t)
    const cell = (row: number, col: number) => 1 + map.positionAt(row, col, t)
    view.dispatch(view.state.tr.setSelection(CellSelection.create(view.state.doc, cell(1, 1), cell(3, 2))))
    expect(editor.tableAction('sortAsc')).toBe(true)
    expect(column(view, 0)).toEqual(['A', '3', '2', '1'])
    const sel = view.state.selection as CellSelection
    expect(sel).toBeInstanceOf(CellSelection)
    expect([sel.$anchorCell.pos, sel.$headCell.pos]).toEqual([cell(1, 1), cell(3, 2)])
  })

  it('a caret in a moved row stays on the same place in the grid', () => {
    const { editor, view } = mount(table([['A'], ['c'], ['b'], ['a']]))
    select(view, 'c', { atEnd: true })
    editor.tableAction('sortAsc')
    expect(view.state.selection.$from.parent.textContent).toBe('a')
  })

  it('refuses a table where a cell spans several rows', () => {
    // (Pasted from a web page, say: Markdown itself can't merge cells.)
    const { editor, view } = mount(`Trip\n\n${table([['A', 'B'], ['x', '2'], ['', '1'], ['z', '0']])}`)
    const t = view.state.doc.child(1)
    const start = view.state.doc.child(0).nodeSize + 1
    const map = TableMap.get(t)
    const cell = (row: number, col: number) => start + map.positionAt(row, col, t)
    view.dispatch(view.state.tr.setSelection(CellSelection.create(view.state.doc, cell(1, 0), cell(2, 0))))
    expect(mergeCells(view.state, view.dispatch)).toBe(true)
    select(view, 'B', { atEnd: true })
    const before = view.state.doc
    expect(editor.tableAction('sortDesc')).toBe(false)
    expect(view.state.doc).toBe(before)
    // The slash commands aren't offered there either.
    expect(editor.runSlash('sortaz')).toBe(false)
  })

  it('does nothing outside a table or in a read-only note', () => {
    const md = `Text\n\n${table([['A'], ['b'], ['a']])}`
    const { editor, view } = mount(md)
    select(view, 'Text', { atEnd: true })
    expect(editor.tableAction('sortAsc')).toBe(false)
    select(view, 'b', { atEnd: true })
    editor.setEditable(false)
    expect(editor.tableAction('sortAsc')).toBe(false)
    expect(editor.getMarkdown()).toBe(md)
  })

  it('has slash commands /sortaz and /sortza in a table', () => {
    const { editor, view } = mount(`Text\n\n${table([['A', 'B'], ['b', '1'], ['a', '2']])}`)
    select(view, 'Text', { atEnd: true })
    expect(editor.runSlash('sortaz')).toBe(false)
    select(view, '1', { atEnd: true })
    expect(editor.runSlash('sortza')).toBe(true)
    expect(column(view, 1)).toEqual(['B', '2', '1'])
    expect(editor.runSlash('sortaz')).toBe(true)
    expect(column(view, 1)).toEqual(['B', '1', '2'])
  })
})
