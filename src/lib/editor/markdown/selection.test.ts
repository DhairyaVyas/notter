// "Copy as Markdown" of a selection (jsdom).

import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import { TextSelection } from '@tiptap/pm/state'
import { CellSelection } from '@tiptap/pm/tables'
import type { EditorView } from '@tiptap/pm/view'
import { mount, select, stubLayout, unmountAll } from '../test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

/** Position of `text` in the note (its start, or its end with `atEnd`). */
function posOf(view: EditorView, text: string, atEnd = false): number {
  let found = -1
  view.state.doc.descendants((node, pos) => {
    if (found !== -1 || !node.isText) return
    const i = node.text!.indexOf(text)
    if (i !== -1) found = pos + i + (atEnd ? text.length : 0)
  })
  if (found === -1) throw new Error(`"${text}" not found`)
  return found
}

/** Selects from the start of `from` to the end of `to`. */
function between(view: EditorView, from: string, to: string) {
  const tr = view.state.tr.setSelection(TextSelection.create(view.state.doc, posOf(view, from), posOf(view, to, true)))
  view.dispatch(tr)
}

function copied(md: string, pick: (view: EditorView) => void): string | null {
  const { editor, view } = mount(md)
  pick(view)
  return editor.selectionMarkdown()
}

describe('copy selection as Markdown', () => {
  it('is null with nothing selected', () => {
    expect(copied('Note\n\nhello\n', (v) => select(v, 'hello', { collapse: true }))).toBeNull()
  })

  it('part of a line: the text with its formatting, without the line marker', () => {
    const md = 'Note\n\n## Big **bold** plan\n\n- [ ] Buy *fresh* milk and [eggs](https://example.com/eggs)\n'
    expect(copied(md, (v) => between(v, 'bold', 'plan'))).toBe('**bold** plan')
    expect(copied(md, (v) => between(v, 'fresh', 'eggs'))).toBe('*fresh* milk and [eggs](https://example.com/eggs)')
    expect(copied(md, (v) => select(v, 'Big'))).toBe('Big')
  })

  it('a whole line keeps its heading or list marker', () => {
    const md = 'Note\n\n## Plan\n\n- [x] Eggs\n- [ ] Milk\n\n1. one\n2. two\n3. three\n'
    expect(copied(md, (v) => select(v, 'Plan'))).toBe('## Plan')
    expect(copied(md, (v) => select(v, 'Eggs'))).toBe('- [x] Eggs')
    expect(copied(md, (v) => select(v, 'three'))).toBe('3. three')
  })

  it('several lines: lists, numbers and headings as written', () => {
    const md = 'Note\n\nIntro text\n\n## Steps\n\n1. one\n2. two\n3. three\n\n- a\n- b\n- c\n'
    expect(copied(md, (v) => between(v, 'two', 'three'))).toBe('2. two\n3. three')
    expect(copied(md, (v) => between(v, 'b', 'c'))).toBe('- b\n- c')
    expect(copied(md, (v) => between(v, 'text', 'one'))).toBe('text\n\n## Steps\n\n1. one')
  })

  it('a selection starting inside a nested list', () => {
    const md = 'Note\n\n- a\n  - b\n  - c\n- d\n'
    expect(copied(md, (v) => between(v, 'b', 'd'))).toBe('- b\n- c\n\n- d')
    expect(copied(md, (v) => between(v, 'b', 'c'))).toBe('- b\n- c')
  })

  it('quotes keep their ">"', () => {
    expect(copied('Note\n\n> one\n>\n> two\n', (v) => between(v, 'one', 'two'))).toBe('> one\n>\n> two')
  })

  it('code: the characters as they are, or the whole block with its fences', () => {
    const md = 'Note\n\n```js\nconst a = b * c_d\n```\n'
    expect(copied(md, (v) => select(v, 'b * c_d'))).toBe('b * c_d')
    expect(copied(md, (v) => select(v, 'const a = b * c_d'))).toBe('```js\nconst a = b * c_d\n```')
  })

  it('drops the empty end of the line before', () => {
    const md = 'Note\n\nfirst\n\nsecond\n'
    expect(
      copied(md, (v) => {
        const from = posOf(v, 'first', true)
        v.dispatch(v.state.tr.setSelection(TextSelection.create(v.state.doc, from, posOf(v, 'second', true))))
      }),
    ).toBe('second')
  })

  it('table cells make a table', () => {
    const md = 'Note\n\n| Item | Price |\n| --- | --- |\n| Tea | 3 |\n| Cake | 5 |\n'
    const out = copied(md, (v) => {
      const cell = (text: string) => v.state.doc.resolve(posOf(v, text)).before(-1)
      v.dispatch(v.state.tr.setSelection(CellSelection.create(v.state.doc, cell('Item'), cell('Tea'))))
    })
    expect(out?.split('\n').map((l) => l.replace(/\s+/g, ' '))).toEqual(['| Item |', '| --- |', '| Tea |'])
  })
})
