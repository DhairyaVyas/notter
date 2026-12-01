// Several cursors (jsdom: no layout, so adding cursors above/below isn't tested here).

import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import { Slice } from '@tiptap/pm/model'
import type { EditorView } from '@tiptap/pm/view'
import { caretsOf, multiSelection, MultiSelection, type Caret } from './multicursor'
import { key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

/** Where `text` starts (its n-th occurrence), plus `offset`. */
function at(view: EditorView, text: string, offset = 0, n = 0): number {
  const found: number[] = []
  view.state.doc.descendants((node, pos) => {
    if (!node.isText) return
    for (let i = node.text!.indexOf(text); i !== -1; i = node.text!.indexOf(text, i + 1)) found.push(pos + i)
  })
  if (found[n] === undefined) throw new Error(`"${text}" #${n} not found`)
  return found[n] + offset
}

const carets = (view: EditorView, list: (number | Caret)[]) =>
  view.dispatch(
    view.state.tr.setSelection(
      multiSelection(
        view.state.doc,
        list.map((c) => (typeof c === 'number' ? { anchor: c, head: c } : c)),
      ),
    ),
  )

function press(view: EditorView, text: string) {
  for (const ch of text) {
    const event = new KeyboardEvent('keypress', {
      key: ch,
      charCode: ch.charCodeAt(0),
      bubbles: true,
      cancelable: true,
    })
    const handled = view.someProp('handleKeyPress', (f) => f(view, event))
    if (!handled) typeText(view, ch)
  }
}

/** jsdom has no DataTransfer. */
const pasteEvent = (text: string) =>
  ({
    clipboardData: {
      getData: (type: string) => (type === 'text/plain' ? text : ''),
    },
  }) as unknown as ClipboardEvent

const lines = (view: EditorView) => {
  const out: string[] = []
  view.state.doc.forEach((b) => out.push(b.textContent))
  return out
}

describe('several cursors', () => {
  it('types at every cursor, and one undo takes it all back (with the cursors)', () => {
    const { editor, view } = mount('Title\n\nred apple\n\nred pear\n')
    carets(view, [at(view, 'red', 0, 0), at(view, 'red', 0, 1)])
    expect(view.state.selection).toBeInstanceOf(MultiSelection)
    press(view, 'big ')
    expect(lines(view).slice(1, 3)).toEqual(['big red apple', 'big red pear'])
    expect(caretsOf(view.state.selection)).toHaveLength(2)
    editor.undo()
    expect(lines(view).slice(1, 3)).toEqual(['red apple', 'red pear'])
    expect(view.state.selection).toBeInstanceOf(MultiSelection)
    expect(caretsOf(view.state.selection).map((c) => c.head)).toEqual([at(view, 'red', 0, 0), at(view, 'red', 0, 1)])
  })

  it('types over every selection', () => {
    const { view } = mount('Title\n\ncat and cat\n')
    const a = at(view, 'cat', 0, 0)
    const b = at(view, 'cat', 0, 1)
    carets(view, [
      { anchor: a, head: a + 3 },
      { anchor: b, head: b + 3 },
    ])
    press(view, 'dog')
    expect(lines(view)[1]).toBe('dog and dog')
    expect(view.state.selection.empty).toBe(true)
  })

  it('Backspace and Delete: a character (a whole emoji), a word, or joining lines', () => {
    const { view } = mount('Title\n\nab👍🏽 cd\n\nxy zw\n')
    carets(view, [at(view, ' cd'), at(view, ' zw')])
    expect(key(view, { key: 'Backspace' })).toBe(true)
    expect(lines(view).slice(1, 3)).toEqual(['ab cd', 'x zw'])
    expect(key(view, { key: 'Delete' })).toBe(true)
    expect(lines(view).slice(1, 3)).toEqual(['abcd', 'xzw'])
    expect(key(view, { key: 'Backspace', ctrlKey: true })).toBe(true)
    expect(lines(view).slice(1, 3)).toEqual(['cd', 'zw'])
    // At the start of a line: joins it with the one above.
    expect(key(view, { key: 'Backspace' })).toBe(true)
    expect(lines(view)[0]).toBe('Titlecdzw')
  })

  it('Enter splits every line; in a checklist the new item is unticked', () => {
    const { editor, view } = mount('Title\n\n- [x] one two\n- [ ] three four\n')
    carets(view, [at(view, ' two'), at(view, ' four')])
    expect(key(view, { key: 'Enter' })).toBe(true)
    const items: [string, boolean][] = []
    view.state.doc.descendants((node) => {
      if (node.type.name === 'taskItem') items.push([node.textContent, node.attrs.checked])
    })
    expect(items).toEqual([
      ['one', true],
      [' two', false],
      ['three', false],
      [' four', false],
    ])
    expect(editor.getMarkdown()).toContain('- [x] one\n')
    expect(caretsOf(view.state.selection)).toHaveLength(2)
  })

  it('Ctrl+Shift+D selects the word, then the next whole word with the same text', () => {
    const { view } = mount('Title\n\ncat category Cat cat\n')
    select(view, 'cat', { collapse: true })
    const next = () =>
      expect(
        key(view, {
          key: 'D',
          code: 'KeyD',
          keyCode: 68,
          ctrlKey: true,
          shiftKey: true,
        }),
      ).toBe(true)
    next()
    expect(caretsOf(view.state.selection)).toHaveLength(1)
    expect(view.state.selection.to - view.state.selection.from).toBe(3)
    next()
    next()
    expect(caretsOf(view.state.selection)).toHaveLength(3)
    press(view, 'dog')
    expect(lines(view)[1]).toBe('dog category dog dog')
  })

  it('selects every match of the find bar text', () => {
    const { editor, view } = mount('Title\n\nParis, paris and PARIS\n')
    editor.setHighlight('paris')
    expect(editor.selectAllFound()).toBe(3)
    press(view, 'Rome')
    expect(lines(view)[1]).toBe('Rome, Rome and Rome')
  })

  it('pastes one line at each cursor when there are as many lines', () => {
    const { view } = mount('Title\n\na-\n\nb-\n\nc-\n')
    carets(view, [at(view, 'a-', 2), at(view, 'b-', 2), at(view, 'c-', 2)])
    const event = pasteEvent('1\n2\n3')
    const { schema } = view.state
    const slice = new Slice(
      schema.nodes.doc.create(
        null,
        ['1', '2', '3'].map((t) => schema.nodes.paragraph.create(null, schema.text(t))),
      ).content,
      1,
      1,
    )
    expect(view.someProp('handlePaste', (f) => f(view, event, slice))).toBe(true)
    expect(lines(view).slice(1, 4)).toEqual(['a-1', 'b-2', 'c-3'])
  })

  it('pastes the same text at every cursor otherwise', () => {
    const { view } = mount('Title\n\na-\n\nb-\n')
    carets(view, [at(view, 'a-', 2), at(view, 'b-', 2)])
    const { schema } = view.state
    const slice = new Slice(
      schema.nodes.doc.create(null, schema.nodes.paragraph.create(null, schema.text('xyz'))).content,
      1,
      1,
    )
    expect(view.someProp('handlePaste', (f) => f(view, pasteEvent('xyz'), slice))).toBe(true)
    expect(lines(view).slice(1, 3)).toEqual(['a-xyz', 'b-xyz'])
  })

  it('copies the selected pieces as lines', () => {
    const { view } = mount('Title\n\none two\n\nthree four\n')
    carets(view, [
      { anchor: at(view, 'two'), head: at(view, 'two', 3) },
      { anchor: at(view, 'three'), head: at(view, 'three', 5) },
    ])
    const content = view.state.selection.content()
    expect(content.content.childCount).toBe(2)
    expect(content.content.textBetween(0, content.content.size, '\n')).toBe('two\nthree')
  })

  it('bold applies to every selection', () => {
    const { editor, view } = mount('Title\n\none two\n')
    carets(view, [
      { anchor: at(view, 'one'), head: at(view, 'one', 3) },
      { anchor: at(view, 'two'), head: at(view, 'two', 3) },
    ])
    editor.toggleMark('bold')
    expect(editor.getMarkdown()).toContain('**one** **two**')
  })

  it('Ctrl+B and then typing gives bold text at every cursor', () => {
    const { editor, view } = mount('Title\n\none\n\ntwo\n')
    carets(view, [at(view, 'one', 3), at(view, 'two', 3)])
    editor.toggleMark('bold')
    expect(view.state.storedMarks?.map((m) => m.type.name)).toEqual(['bold'])
    press(view, '!')
    // The keys too (also with Caps Lock), on and off.
    expect(key(view, { key: 'B', ctrlKey: true })).toBe(true)
    press(view, '?')
    expect(key(view, { key: 'i', ctrlKey: true })).toBe(true)
    press(view, 'z')
    expect(editor.getMarkdown()).toContain('one<strong>!</strong>?<em>z</em>')
    expect(editor.getMarkdown()).toContain('two<strong>!</strong>?<em>z</em>')
    expect(editor.getMarkdown()).toContain('one<strong>!</strong>')
    expect(editor.getMarkdown()).toContain('two<strong>!</strong>')
  })

  it('arrows move every cursor (Shift selects); cursors that meet become one', () => {
    const { view } = mount('Title\n\nabc\n\ndef\n')
    carets(view, [at(view, 'abc', 1), at(view, 'def', 1)])
    expect(key(view, { key: 'ArrowRight', shiftKey: true })).toBe(true)
    const sel = caretsOf(view.state.selection).map((c) =>
      view.state.doc.textBetween(Math.min(c.anchor, c.head), Math.max(c.anchor, c.head)),
    )
    expect(sel).toEqual(['b', 'e'])
    expect(key(view, { key: 'Home' })).toBe(true)
    expect(caretsOf(view.state.selection).map((c) => c.head)).toEqual([at(view, 'abc'), at(view, 'def')])
    // Two cursors on one line: Home brings them together.
    carets(view, [at(view, 'abc', 1), at(view, 'abc', 2)])
    expect(key(view, { key: 'Home' })).toBe(true)
    expect(view.state.selection).not.toBeInstanceOf(MultiSelection)
  })

  it('Esc goes back to the main cursor; no slash menu with several cursors', () => {
    const { element, view } = mount('Title\n\nabc\n\ndef\n')
    carets(view, [at(view, 'abc', 3), at(view, 'def', 3)])
    press(view, '/')
    expect(document.querySelector('.notter-popup')).toBeNull()
    expect(element.querySelectorAll('.multi-caret')).toHaveLength(1)
    expect(key(view, { key: 'Escape' })).toBe(true)
    expect(view.state.selection).not.toBeInstanceOf(MultiSelection)
    expect(view.state.selection.head).toBe(at(view, 'abc/', 4))
    expect(element.querySelectorAll('.multi-caret')).toHaveLength(0)
  })
})
