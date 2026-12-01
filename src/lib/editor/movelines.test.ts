// Moving lines and sections up and down with Alt+↑ / Alt+↓ (jsdom).

import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import { TextSelection } from '@tiptap/pm/state'
import { CellSelection } from '@tiptap/pm/tables'
import type { EditorView } from '@tiptap/pm/view'
import { key, mount, select, selectedText, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

const up = (view: EditorView) => expect(key(view, { key: 'ArrowUp', altKey: true })).toBe(true)
const down = (view: EditorView) => expect(key(view, { key: 'ArrowDown', altKey: true })).toBe(true)
/** The line the caret is on. */
const caretLine = (view: EditorView) => view.state.selection.$from.parent.textContent

/** Selects from the start of `first` to the end of `last`. */
function selectRange(view: EditorView, first: string, last: string) {
  const at = (text: string) => {
    let found = -1
    view.state.doc.descendants((node, pos) => {
      if (found !== -1 || !node.isText) return
      const i = node.text!.indexOf(text)
      if (i !== -1) found = pos + i
    })
    return found
  }
  view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, at(first), at(last) + last.length)))
}

const NOTE = ['# Trip', '', 'Intro', '', '## Packing', '', '- [ ] Passport', '', '### Clothes', '', 'Socks', '', '## Costs', '', 'Hotel 120', ''].join('\n')

/** The text of the blocks that are shown (not folded away). */
const visible = (element: HTMLElement) =>
  [...element.querySelectorAll('.notter-editor > *')].filter((el) => !el.classList.contains('notter-folded-away')).map((el) => el.textContent)

describe('move lines', () => {
  it('moves a paragraph up and down, the caret staying in it', () => {
    const { editor, view } = mount('Title\n\none\n\ntwo\n\nthree\n')
    select(view, 'wo', { collapse: true })
    up(view)
    expect(editor.getMarkdown()).toBe('Title\n\ntwo\n\none\n\nthree\n')
    expect(caretLine(view)).toBe('two')
    expect(view.state.selection.$from.parentOffset).toBe(1)
    down(view)
    down(view)
    expect(editor.getMarkdown()).toBe('Title\n\none\n\nthree\n\ntwo\n')
    expect(caretLine(view)).toBe('two')
    // The title line can move too.
    up(view)
    up(view)
    up(view)
    expect(editor.getMarkdown()).toBe('two\n\nTitle\n\none\n\nthree\n')
  })

  it('does nothing at the top or the bottom', () => {
    const { editor, view } = mount('Title\n\none\n\n```\ncode\n```\n')
    select(view, 'Title', { collapse: true })
    up(view)
    select(view, 'code', { collapse: true })
    // The empty line after the code block is only room to type: nothing to swap with.
    down(view)
    expect(editor.getMarkdown()).toBe('Title\n\none\n\n```\ncode\n```\n')
    expect(editor.active().canUndo).toBe(false)
    expect(editor.moveLines('down')).toBe(false)
    // A code block moves as a whole.
    expect(editor.moveLines('up')).toBe(true)
    expect(editor.getMarkdown()).toBe('Title\n\n```\ncode\n```\n\none\n')
  })

  it('moves every block the selection touches', () => {
    const { editor, view } = mount('Title\n\na\n\nbee\n\ncee\n\nd\n')
    selectRange(view, 'ee', 'ce')
    up(view)
    expect(editor.getMarkdown()).toBe('Title\n\nbee\n\ncee\n\na\n\nd\n')
    expect(selectedText(view)).toBe('ee\nce')
    down(view)
    down(view)
    expect(editor.getMarkdown()).toBe('Title\n\na\n\nd\n\nbee\n\ncee\n')
    expect(selectedText(view)).toBe('ee\nce')
  })

  it('moves a list item with its nested items among its own list only', () => {
    const md = 'Title\n\n- one\n- two\n  - two a\n  - two b\n- three\n\nafter\n'
    const { editor, view } = mount(md)
    select(view, 'two', { collapse: true })
    up(view)
    expect(editor.getMarkdown()).toBe('Title\n\n- two\n  - two a\n  - two b\n- one\n- three\n\nafter\n')
    up(view) // the top of the list: it doesn't jump out
    expect(editor.getMarkdown()).toBe('Title\n\n- two\n  - two a\n  - two b\n- one\n- three\n\nafter\n')
    down(view)
    down(view)
    expect(editor.getMarkdown()).toBe('Title\n\n- one\n- three\n- two\n  - two a\n  - two b\n\nafter\n')
    down(view)
    expect(editor.getMarkdown()).toBe('Title\n\n- one\n- three\n- two\n  - two a\n  - two b\n\nafter\n')

    // A nested item stays in its own list.
    select(view, 'two b', { collapse: true })
    up(view)
    expect(editor.getMarkdown()).toBe('Title\n\n- one\n- three\n- two\n  - two b\n  - two a\n\nafter\n')
    up(view)
    expect(editor.getMarkdown()).toBe('Title\n\n- one\n- three\n- two\n  - two b\n  - two a\n\nafter\n')
    expect(caretLine(view)).toBe('two b')

    // Checklist items keep their ticks.
    editor.setMarkdown('Jobs\n\n- [ ] post\n- [x] shop\n')
    select(view, 'shop', { collapse: true })
    up(view)
    expect(editor.getMarkdown()).toBe('Jobs\n\n- [x] shop\n- [ ] post\n')
  })

  it('a heading takes its section along and swaps with the section above or below', () => {
    const { editor, view } = mount(NOTE)
    select(view, 'Costs', { collapse: true })
    up(view)
    expect(editor.getMarkdown()).toBe(
      ['# Trip', '', 'Intro', '', '## Costs', '', 'Hotel 120', '', '## Packing', '', '- [ ] Passport', '', '### Clothes', '', 'Socks', ''].join('\n'),
    )
    expect(caretLine(view)).toBe('Costs')
    up(view) // "Trip" is a bigger heading: Costs leaves its section
    expect(editor.getMarkdown()).toBe(
      ['## Costs', '', 'Hotel 120', '', '# Trip', '', 'Intro', '', '## Packing', '', '- [ ] Passport', '', '### Clothes', '', 'Socks', ''].join('\n'),
    )
    // Down undoes up.
    down(view)
    down(view)
    expect(editor.getMarkdown()).toBe(NOTE)

    // A subheading goes past what belongs to the heading above it, never taking it along.
    select(view, 'Clothes', { collapse: true })
    up(view)
    expect(editor.getMarkdown()).toBe(
      ['# Trip', '', 'Intro', '', '### Clothes', '', 'Socks', '', '## Packing', '', '- [ ] Passport', '', '## Costs', '', 'Hotel 120', ''].join('\n'),
    )
    down(view)
    expect(editor.getMarkdown()).toBe(NOTE)
    down(view) // to the start of the next section
    expect(editor.getMarkdown()).toBe(
      ['# Trip', '', 'Intro', '', '## Packing', '', '- [ ] Passport', '', '## Costs', '', 'Hotel 120', '', '### Clothes', '', 'Socks', ''].join('\n'),
    )
    down(view) // the end
    expect(caretLine(view)).toBe('Clothes')

    // An ordinary line just moves past a heading line.
    editor.setMarkdown(NOTE)
    select(view, 'Hotel', { collapse: true })
    up(view)
    expect(editor.getMarkdown()).toContain('Socks\n\nHotel 120\n\n## Costs\n')
  })

  it('a folded heading moves with what it hides and stays folded', () => {
    const { editor, element, view } = mount(NOTE)
    editor.setFolds(['2:0:Packing'])
    expect(visible(element)).toEqual(['Trip', 'Intro', 'Packing', 'Costs', 'Hotel 120'])
    select(view, 'Packing', { atEnd: true })
    down(view)
    expect(editor.getMarkdown()).toBe(
      ['# Trip', '', 'Intro', '', '## Costs', '', 'Hotel 120', '', '## Packing', '', '- [ ] Passport', '', '### Clothes', '', 'Socks', ''].join('\n'),
    )
    expect(editor.getFolds()).toEqual(['2:0:Packing'])
    expect(visible(element)).toEqual(['Trip', 'Intro', 'Costs', 'Hotel 120', 'Packing'])
    expect(caretLine(view)).toBe('Packing')
    up(view)
    expect(editor.getMarkdown()).toBe(NOTE)
    expect(editor.getFolds()).toEqual(['2:0:Packing'])

    // A line next to a folded heading jumps over the whole folded part.
    select(view, 'Intro', { collapse: true })
    down(view)
    expect(editor.getMarkdown()).toContain('Socks\n\nIntro\n\n## Costs')
    expect(visible(element)).toEqual(['Trip', 'Packing', 'Intro', 'Costs', 'Hotel 120'])
    expect(editor.getFolds()).toEqual(['2:0:Packing'])
    up(view)
    expect(editor.getMarkdown()).toBe(NOTE)

    // Two folded sections swap and both stay folded.
    editor.setFolds(['2:0:Packing', '2:0:Costs'])
    select(view, 'Costs', { atEnd: true })
    up(view)
    expect(visible(element)).toEqual(['Trip', 'Intro', 'Costs', 'Packing'])
    expect(editor.getFolds().sort()).toEqual(['2:0:Costs', '2:0:Packing'])
  })

  it('each move is one undo step', () => {
    const { editor, view } = mount('Title\n\none\n\ntwo\n\nthree\n')
    select(view, 'three', { atEnd: true })
    typeText(view, '!')
    up(view)
    up(view)
    expect(editor.getMarkdown()).toBe('Title\n\nthree!\n\none\n\ntwo\n')
    editor.undo()
    expect(editor.getMarkdown()).toBe('Title\n\none\n\nthree!\n\ntwo\n')
    editor.undo()
    expect(editor.getMarkdown()).toBe('Title\n\none\n\ntwo\n\nthree!\n')
    editor.undo()
    expect(editor.getMarkdown()).toBe('Title\n\none\n\ntwo\n\nthree\n')
    expect(editor.active().canUndo).toBe(false)

    // Typing right after a move is a step of its own.
    select(view, 'two', { atEnd: true })
    up(view)
    typeText(view, '?')
    editor.undo()
    expect(editor.getMarkdown()).toBe('Title\n\ntwo\n\none\n\nthree\n')
  })

  it('moves blocks within a callout, a column and a quote as a whole', () => {
    const { editor, view } = mount('Box\n\n> [!NOTE]\n> one\n>\n> two\n\nafter\n')
    select(view, 'two', { collapse: true })
    up(view)
    expect(editor.getMarkdown()).toBe('Box\n\n> [!NOTE]\n> two\n>\n> one\n\nafter\n')
    up(view) // stays in the box
    expect(editor.getMarkdown()).toBe('Box\n\n> [!NOTE]\n> two\n>\n> one\n\nafter\n')

    editor.setMarkdown('Quote\n\nbefore\n\n> one\n>\n> two\n')
    select(view, 'two', { collapse: true })
    up(view)
    expect(editor.getMarkdown()).toBe('Quote\n\n> one\n>\n> two\n\nbefore\n')

    const columns = (left: string) => `Cols\n\n<div class="columns">\n\n${left}\n\n<!-- column -->\n\nright\n\n</div>\n\nafter\n`
    editor.setMarkdown(columns('left one\n\nleft two'))
    select(view, 'left two', { collapse: true })
    up(view)
    expect(editor.getMarkdown()).toBe(columns('left two\n\nleft one'))
    up(view) // stays in its column
    expect(editor.getMarkdown()).toBe(columns('left two\n\nleft one'))
    down(view)
    down(view)
    expect(editor.getMarkdown()).toBe(columns('left one\n\nleft two'))
  })

  it('in a table the row moves; the header row stays first', () => {
    const { editor, view } = mount('Prices\n\n| item | cost |\n| --- | --- |\n| tea | 3 |\n| cake | 4 |\n')
    select(view, 'cake', { collapse: true })
    up(view)
    expect(editor.getMarkdown()).toBe('Prices\n\n| item | cost |\n| --- | --- |\n| cake | 4 |\n| tea | 3 |\n')
    expect(caretLine(view)).toBe('cake')
    up(view)
    select(view, 'item', { collapse: true })
    down(view)
    expect(editor.getMarkdown()).toBe('Prices\n\n| item | cost |\n| --- | --- |\n| cake | 4 |\n| tea | 3 |\n')

    // Cells selected in two rows: both rows move, still selected.
    editor.setMarkdown('Prices\n\n| item | cost |\n| --- | --- |\n| tea | 3 |\n| cake | 4 |\n| bun | 2 |\n')
    const cell = (text: string) => {
      select(view, text, { collapse: true })
      return view.state.selection.$from.before(3)
    }
    view.dispatch(view.state.tr.setSelection(CellSelection.create(view.state.doc, cell('tea'), cell('4'))))
    down(view)
    expect(editor.getMarkdown()).toBe('Prices\n\n| item | cost |\n| --- | --- |\n| bun | 2 |\n| tea | 3 |\n| cake | 4 |\n')
    expect(view.state.selection).toBeInstanceOf(CellSelection)
    const selected: string[] = []
    ;(view.state.selection as CellSelection).forEachCell((c) => selected.push(c.textContent))
    expect(selected.sort()).toEqual(['3', '4', 'cake', 'tea'])
  })

  it('never changes a read-only note', () => {
    const { editor, view } = mount('Title\n\none\n\ntwo\n')
    select(view, 'two', { collapse: true })
    editor.setEditable(false)
    expect(editor.moveLines('up')).toBe(false)
    expect(key(view, { key: 'ArrowUp', altKey: true })).toBe(false)
    expect(editor.getMarkdown()).toBe('Title\n\none\n\ntwo\n')
  })
})
