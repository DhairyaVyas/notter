// Highlighter and text colour (jsdom): shortcut, palette, typing, and the
// Markdown they are saved as.

import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import { TextSelection } from '@tiptap/pm/state'
import { CellSelection } from '@tiptap/pm/tables'
import { flush, key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

const palette = () => document.querySelector('.notter-palette')
const swatch = (kind: 'highlight' | 'text', color: string) =>
  document.querySelector<HTMLButtonElement>(`.notter-swatch.is-${kind}[data-color="${color}"]`)!

describe('highlight', () => {
  it('Ctrl/Cmd+Shift+H toggles the default highlight, saved as ==text==', () => {
    const { editor, view } = mount('mark this word\n')
    select(view, 'this')
    expect(key(view, { key: 'h', ctrlKey: true, shiftKey: true })).toBe(true)
    expect(editor.getMarkdown()).toBe('mark ==this== word\n')
    expect(editor.active().highlight).toBe('yellow')
    key(view, { key: 'h', ctrlKey: true, shiftKey: true })
    expect(editor.getMarkdown()).toBe('mark this word\n')
    expect(editor.active().highlight).toBeNull()
  })

  it('highlights typed ==text== but leaves math alone', () => {
    const { editor, view } = mount('')
    typeText(view, 'a == b and ==key== point')
    expect(editor.getMarkdown()).toBe('a == b and ==key== point\n')
    const highlighted: string[] = []
    view.state.doc.descendants((n) => {
      if (n.isText && n.marks.some((m) => m.type.name === 'highlight')) highlighted.push(n.text!)
    })
    expect(highlighted).toEqual(['key'])
  })

  it('a highlight touching a word is saved as <mark> and opens the same', () => {
    const { editor, view } = mount('foobarbaz\n')
    select(view, 'bar')
    editor.toggleHighlight()
    const md = editor.getMarkdown()
    expect(md).toBe('foo<mark>bar</mark>baz\n')
    editor.setMarkdown(md)
    expect(editor.getMarkdown()).toBe(md)
  })

  it('shows highlights and colours with theme classes, unknown colours as written', () => {
    const { element } = mount(
      '==y== <mark style="background: #BBFABBA6;">g</mark> <mark style="background-color:#FF0000">x</mark> <span style="color: #E5484D;">r</span>\n',
    )
    const marks = [...element.querySelectorAll('mark')]
    expect(marks.map((m) => m.getAttribute('data-color'))).toEqual(['yellow', 'green', 'custom'])
    expect(marks[2].getAttribute('style')).toContain('background-color')
    expect(element.querySelector('[data-text-color="red"]')!.textContent).toBe('r')
  })
})

describe('colour palette', () => {
  it('opens under the toolbar button and colours the selection', async () => {
    const { editor, view } = mount('one two three\n')
    const button = document.createElement('button')
    document.body.appendChild(button)

    select(view, 'two')
    editor.openColorPalette(button)
    expect(palette()).not.toBeNull()
    expect(document.querySelectorAll('.notter-swatch.is-highlight')).toHaveLength(6)
    expect(document.querySelectorAll('.notter-swatch.is-text')).toHaveLength(6)
    swatch('highlight', 'green').click()
    expect(palette()).toBeNull()
    expect(editor.getMarkdown()).toBe('one <mark style="background: #BBFABBA6;">two</mark> three\n')
    expect(editor.active().highlight).toBe('green')

    select(view, 'three')
    editor.openColorPalette(button)
    swatch('text', 'red').click()
    expect(editor.getMarkdown()).toBe('one <mark style="background: #BBFABBA6;">two</mark> <span style="color: #E5484D;">three</span>\n')

    // Yellow is the plain "==" highlight; the palette marks what's active.
    select(view, 'two')
    editor.openColorPalette(button)
    expect(swatch('highlight', 'green').getAttribute('aria-pressed')).toBe('true')
    swatch('highlight', 'yellow').click()
    expect(editor.getMarkdown()).toBe('one ==two== <span style="color: #E5484D;">three</span>\n')

    // "None" removes both.
    view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, 1, view.state.doc.content.size - 1)))
    editor.openColorPalette(button)
    document.querySelector<HTMLButtonElement>('.notter-palette-none')!.click()
    expect(editor.getMarkdown()).toBe('one two three\n')
    await flush()
  })

  it('with just a caret in a coloured word, recolours the whole word and keeps the caret', () => {
    const { editor, view } = mount('a ==word== b\n')
    select(view, 'or', { collapse: true })
    const caret = view.state.selection.from
    editor.setHighlightColor('blue')
    expect(editor.getMarkdown()).toBe('a <mark style="background: #ADCCFFA6;">word</mark> b\n')
    expect(view.state.selection.from).toBe(caret)
    editor.setHighlightColor(null)
    expect(editor.getMarkdown()).toBe('a word b\n')
  })

  it('with just a caret elsewhere, colours what is typed next', () => {
    const { editor, view } = mount('start\n')
    select(view, 'start', { atEnd: true })
    editor.setTextColor('blue')
    typeText(view, ' blue')
    // (The space is moved out of the colour, as with bold.)
    expect(editor.getMarkdown()).toBe('start <span style="color: #0090FF;">blue</span>\n')
  })

  it('closes with Escape or a click elsewhere, and a second click on its button', () => {
    const { editor, view } = mount('text\n')
    select(view, 'text')
    const button = document.createElement('button')
    document.body.appendChild(button)
    editor.openColorPalette(button)
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    expect(palette()).toBeNull()

    editor.openColorPalette(button)
    document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }))
    expect(palette()).toBeNull()

    editor.openColorPalette(button)
    button.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }))
    expect(palette()).toBeNull()
    editor.openColorPalette(button) // the click that follows the press
    expect(palette()).toBeNull()
  })

  it('works with the arrow keys and Enter', () => {
    const { editor, view } = mount('text\n')
    select(view, 'text')
    editor.openColorPalette()
    const press = (k: string) => window.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }))
    press('ArrowRight') // yellow
    press('ArrowRight') // green
    press('ArrowDown') // orange text (the row below)
    press('Enter')
    expect(palette()).toBeNull()
    expect(editor.getMarkdown()).toBe('<span style="color: #F76B15;">text</span>\n')
  })

  it('has slash commands: /highlight and /color', async () => {
    const { editor, view } = mount('Note\n')
    select(view, 'Note', { atEnd: true })
    typeText(view, ' /highlight')
    await flush()
    key(view, { key: 'Enter' })
    typeText(view, 'marked')
    expect(editor.getMarkdown()).toBe('Note ==marked==\n')

    typeText(view, ' /color')
    await flush()
    key(view, { key: 'Enter' })
    expect(palette()).not.toBeNull()
  })
})

describe('colours in a table', () => {
  const md = 'Trips\n\n| Place | Type |\n| --- | --- |\n| Fiji | Attraction |\n| Rotorua | Attraction |\n| Matamata | Food |\n'
  /** Selects the cells from the one holding `a` to the one holding `b` (e.g. a whole column). */
  const cells = (view: import('@tiptap/pm/view').EditorView, a: string, b: string) => {
    const cell = (text: string) => {
      let at = -1
      view.state.doc.descendants((node, pos) => {
        if (at === -1 && node.isText && node.text === text) at = view.state.doc.resolve(pos).before(-1)
      })
      return at
    }
    view.dispatch(view.state.tr.setSelection(CellSelection.create(view.state.doc, cell(a), cell(b))))
  }

  it('the palette colours every selected cell, not just one', () => {
    const { editor, view } = mount(md)
    const button = document.createElement('button')
    document.body.appendChild(button)
    cells(view, 'Type', 'Food')
    editor.openColorPalette(button)
    swatch('highlight', 'green').click()
    const green = (t: string) => `<mark style="background: #BBFABBA6;">${t}</mark>`
    const out = editor.getMarkdown()
    for (const t of ['Type', 'Attraction', 'Food']) expect(out.split(green(t)).length - 1).toBe(t === 'Attraction' ? 2 : 1)
    expect(out).not.toContain(green('Fiji'))
    expect(editor.active().highlight).toBe('green')

    cells(view, 'Type', 'Food')
    editor.openColorPalette(button)
    swatch('text', 'red').click()
    expect(editor.getMarkdown().match(/color: #E5484D/g)).toHaveLength(4)

    cells(view, 'Type', 'Food')
    editor.openColorPalette(button)
    document.querySelector<HTMLButtonElement>('.notter-palette-none')!.click()
    expect(editor.getMarkdown()).not.toMatch(/<mark|color:/)
  })

  it('Ctrl/Cmd+Shift+H highlights every selected cell', () => {
    const { editor, view } = mount(md)
    cells(view, 'Fiji', 'Food')
    expect(key(view, { key: 'h', ctrlKey: true, shiftKey: true })).toBe(true)
    expect(editor.getMarkdown().match(/==\w+==/g)).toEqual(['==Fiji==', '==Attraction==', '==Rotorua==', '==Attraction==', '==Matamata==', '==Food=='])
  })
})
