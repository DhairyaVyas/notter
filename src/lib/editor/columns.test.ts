// Columns (jsdom): creating, typing, the keys at their edges, removing them,
// and what they save as.

import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import { TextSelection } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'
import { backspace, flush, key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

const COLUMNS = (...columns: string[]) => `<div class="columns">\n\n${columns.join('\n\n<!-- column -->\n\n')}\n\n</div>\n`

async function slash(view: EditorView, typed: string) {
  typeText(view, typed)
  await flush()
  expect(key(view, { key: 'Enter' })).toBe(true)
  await flush()
}

/** The caret's column (0-based) and the text of its line. */
function where(view: EditorView): { column: number; line: string } {
  const { $from } = view.state.selection
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type.name === 'columns') return { column: $from.index(d), line: $from.parent.textContent }
  }
  return { column: -1, line: $from.parent.textContent }
}

describe('columns', () => {
  it('/columns on an empty line makes two empty columns there, caret in the first', async () => {
    const { editor, view, element } = mount('Plan\n')
    select(view, 'Plan', { atEnd: true })
    key(view, { key: 'Enter' })
    await slash(view, '/columns')
    expect(element.querySelectorAll('.notter-column')).toHaveLength(2)
    expect(element.querySelector('.notter-columns')!.getAttribute('data-count')).toBe('2')
    typeText(view, 'Left side')
    expect(where(view)).toEqual({ column: 0, line: 'Left side' })
    key(view, { key: 'Enter' })
    typeText(view, '* item')
    expect(editor.getMarkdown()).toBe(`Plan\n\n${COLUMNS('Left side\n\n* item', '&nbsp;')}`)
    // There is always a line below the columns to type on.
    expect(view.state.doc.lastChild!.type.name).toBe('paragraph')
  })

  it('/columns after text puts them below the line; never on the title line itself', async () => {
    const { editor, view } = mount('Title\n\nSome text\n')
    select(view, 'Some text', { atEnd: true })
    await slash(view, ' /columns3')
    typeText(view, 'a')
    expect(editor.getMarkdown()).toBe(`Title\n\nSome text\n\n${COLUMNS('a', '&nbsp;', '&nbsp;')}`)

    const empty = mount('')
    expect(empty.editor.runSlash('columns')).toBe(true)
    expect(empty.view.state.doc.firstChild!.type.name).toBe('paragraph')
    expect(empty.view.state.doc.child(1).type.name).toBe('columns')
  })

  it('arrow keys, Backspace and Delete never merge or break columns', () => {
    const { editor, view } = mount(`Top\n\n${COLUMNS('Left', 'Right')}\nBelow\n`)
    const md = editor.getMarkdown()

    // Backspace at the start of the second column: to the end of the first.
    select(view, 'Right', { collapse: true })
    backspace(view)
    expect(editor.getMarkdown()).toBe(md)
    expect(where(view)).toEqual({ column: 0, line: 'Left' })
    expect(view.state.selection.$from.parentOffset).toBe(4)

    // At the start of the first column: nothing happens.
    select(view, 'Left', { collapse: true })
    backspace(view)
    expect(editor.getMarkdown()).toBe(md)

    // Delete at the end of a column: to the start of the next one.
    select(view, 'Left', { atEnd: true })
    key(view, { key: 'Delete' })
    expect(editor.getMarkdown()).toBe(md)
    expect(where(view)).toEqual({ column: 1, line: 'Right' })

    // Backspace at the start of the line below: into the last column, no join.
    select(view, 'Below', { collapse: true })
    backspace(view)
    expect(editor.getMarkdown()).toBe(md)
    expect(where(view)).toEqual({ column: 1, line: 'Right' })

    // Delete at the end of the line above: into the first column.
    select(view, 'Top', { atEnd: true })
    key(view, { key: 'Delete' })
    expect(editor.getMarkdown()).toBe(md)
    expect(where(view)).toEqual({ column: 0, line: 'Left' })
  })

  it('Backspace in an empty column moves left; in completely empty columns it removes them', async () => {
    const { editor, view } = mount('Title\n\nx\n')
    select(view, 'x', { atEnd: true })
    await slash(view, ' /columns')
    typeText(view, 'L')
    // To the second (empty) column, then Backspace goes back to the first.
    key(view, { key: 'Delete' })
    expect(where(view).column).toBe(1)
    backspace(view)
    expect(where(view)).toEqual({ column: 0, line: 'L' })
    expect(editor.getMarkdown()).toBe(`Title\n\nx\n\n${COLUMNS('L', '&nbsp;')}`)

    backspace(view) // deletes "L"
    backspace(view) // all empty now: the columns go
    expect(editor.getMarkdown()).toBe('Title\n\nx\n')
    expect(view.state.doc.child(2).type.name).toBe('paragraph')
  })

  it('Backspace on an empty first line of a column deletes that line', () => {
    const { editor, view } = mount(`Title\n\n${COLUMNS('A', '&nbsp;\n\nB')}`)
    select(view, 'B', { collapse: true })
    view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, view.state.selection.from - 2)))
    expect(view.state.selection.$from.parent.childCount).toBe(0)
    backspace(view)
    expect(editor.getMarkdown()).toBe(`Title\n\n${COLUMNS('A', 'B')}`)
    expect(where(view)).toEqual({ column: 1, line: 'B' })
  })

  it('Backspace on an empty line below columns deletes it and goes into the last column', () => {
    const { editor, view } = mount(`${COLUMNS('a', 'b')}\n&nbsp;\n\nEnd\n`)
    let emptyPos = -1
    view.state.doc.forEach((n, offset) => {
      if (n.type.name === 'paragraph' && !n.childCount && emptyPos === -1) emptyPos = offset + 1
    })
    view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, emptyPos)))
    backspace(view)
    expect(editor.getMarkdown()).toBe(`${COLUMNS('a', 'b')}\nEnd\n`)
    expect(where(view)).toEqual({ column: 1, line: 'b' })
  })

  it('removes the columns, keeping the text one after the other', async () => {
    const { editor, view } = mount(`Title\n\n${COLUMNS('One\n\n* a', '&nbsp;', 'Three')}`)
    select(view, 'Three', { atEnd: true })
    await slash(view, ' /removecolumns')
    expect(editor.getMarkdown()).toBe('Title\n\nOne\n\n* a\n\nThree\n')
    expect(view.state.selection.$from.parent.textContent).toBe('Three')
    editor.undo()
    expect(editor.getMarkdown()).toBe(`Title\n\n${COLUMNS('One\n\n* a', '&nbsp;', 'Three')}`)
  })

  it('the columns button adds a third column, merges back to two and removes them', () => {
    const { editor, element, view } = mount(`Title\n\n${COLUMNS('A', 'B')}`)
    const button = () => element.querySelector<HTMLButtonElement>('.notter-columns-button')!
    const choose = (label: string) => {
      const rows = [...document.querySelectorAll<HTMLElement>('.notter-choice-menu .notter-slash-item')]
      rows.find((r) => r.querySelector('.notter-slash-label')!.textContent === label)!.click()
    }
    button().click()
    choose('Add a third column')
    typeText(view, 'C')
    expect(editor.getMarkdown()).toBe(`Title\n\n${COLUMNS('A', 'B', 'C')}`)
    expect(element.querySelector('.notter-columns')!.getAttribute('data-count')).toBe('3')

    button().click()
    choose('Two columns (merge the last two)')
    expect(editor.getMarkdown()).toBe(`Title\n\n${COLUMNS('A', 'B\n\nC')}`)

    button().click()
    choose('Remove columns (keep text)')
    expect(editor.getMarkdown()).toBe('Title\n\nA\n\nB\n\nC\n')
  })

  it('offers the right slash commands inside and outside columns', () => {
    const { editor, view } = mount(`Title\n\n${COLUMNS('A', 'B')}\nOut\n`)
    select(view, 'A', { atEnd: true })
    expect(editor.runSlash('columns')).toBe(false) // no columns in columns
    expect(editor.runSlash('thirdcolumn')).toBe(true)
    expect(editor.runSlash('thirdcolumn')).toBe(false) // at most three
    select(view, 'Out', { atEnd: true })
    expect(editor.runSlash('removecolumns')).toBe(false)
    expect(editor.runSlash('columns')).toBe(true)
  })

  it('columns pasted into a column are stacked instead of nested', () => {
    const { editor, view } = mount(`Title\n\n${COLUMNS('A', 'B')}`)
    const inner = view.state.schema.nodeFromJSON({
      type: 'columns',
      content: [
        { type: 'column', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'x' }] }] },
        { type: 'column', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'y' }] }] },
      ],
    })
    select(view, 'A', { atEnd: true })
    view.dispatch(view.state.tr.replaceSelectionWith(inner))
    expect(editor.getMarkdown()).toBe(`Title\n\n${COLUMNS('A\n\nx\n\ny', 'B')}`)
  })

  it('copying columns and callouts and pasting them keeps them', () => {
    const md = `Title\n\n${COLUMNS('> [!TIP] Hint\n> inside', 'B')}\nEnd\n`
    const { editor, view } = mount(md)
    const columnsPos = view.state.doc.child(0).nodeSize
    const slice = view.state.doc.slice(columnsPos, columnsPos + view.state.doc.child(1).nodeSize)
    const { dom } = view.serializeForClipboard(slice)
    select(view, 'End', { atEnd: true })
    expect(view.pasteHTML(dom.innerHTML, new Event('paste') as ClipboardEvent)).toBe(true)
    expect(editor.getMarkdown()).toBe(`${md}\n${COLUMNS('> [!TIP] Hint\n> inside', 'B')}`)
  })

  it('tables, checklists, images and quotes work inside columns and round-trip', () => {
    const md = `Title\n\n${COLUMNS('| a | b |\n| --- | --- |\n| 1 | 2 |', '- [ ] task\n\n![i](_attachments/i.png)\n\n> quote')}`
    const { editor, view } = mount(md)
    expect(editor.getMarkdown()).toBe(md)
    select(view, 'task', { atEnd: true })
    key(view, { key: 'Enter' })
    typeText(view, 'next')
    expect(editor.getMarkdown()).toBe(md.replace('- [ ] task', '- [ ] task\n- [ ] next'))
  })
})
