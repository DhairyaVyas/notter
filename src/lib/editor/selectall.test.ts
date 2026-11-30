// Progressive Select All and the outline API (jsdom).

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import { AllSelection, NodeSelection, TextSelection } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'
import { BodySelection } from './selectall'
import { backspace, key, mount, select, selectedText, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

const selectAll = (view: EditorView) => expect(key(view, { key: 'a', ctrlKey: true })).toBe(true)

describe('progressive select all', () => {
  const md = 'Shopping\n\nFruit\n\n* apples\n* pears\n\n```\ncode\n```\n'

  it('line, then the note without its title, then everything', () => {
    const { view } = mount(md)
    select(view, 'apples', { collapse: true })
    selectAll(view)
    expect(selectedText(view)).toBe('apples')
    selectAll(view)
    expect(view.state.selection).toBeInstanceOf(BodySelection)
    expect(selectedText(view)).toBe('Fruit\napples\npears\ncode\n') // with the empty last line
    selectAll(view)
    expect(view.state.selection).toBeInstanceOf(AllSelection)
    selectAll(view) // stays
    expect(view.state.selection).toBeInstanceOf(AllSelection)
  })

  it('skips a step that is already selected, and empty lines', () => {
    const { view } = mount(md)
    select(view, 'Fruit')
    selectAll(view)
    expect(view.state.selection).toBeInstanceOf(BodySelection)

    // Caret on the empty line between "Title" and "more".
    const empty = mount('Title\n\n&nbsp;\n\nmore\n')
    const { doc } = empty.view.state
    empty.view.dispatch(empty.view.state.tr.setSelection(TextSelection.create(doc, doc.child(0).nodeSize + 1)))
    selectAll(empty.view)
    expect(empty.view.state.selection).toBeInstanceOf(BodySelection)
  })

  it('in the title: title, then everything', () => {
    const { view } = mount(md)
    select(view, 'Shop', { collapse: true })
    selectAll(view)
    expect(selectedText(view)).toBe('Shopping')
    selectAll(view)
    expect(view.state.selection).toBeInstanceOf(AllSelection)
  })

  it('a one-line note: line, then everything', () => {
    const { view } = mount('Only line\n')
    select(view, 'line', { collapse: true })
    selectAll(view)
    expect(selectedText(view)).toBe('Only line')
    selectAll(view)
    expect(view.state.selection).toBeInstanceOf(AllSelection)
  })

  it('in a table cell: the cell, then the note without its title', () => {
    const { view } = mount('Prices\n\n| item | cost |\n| --- | --- |\n| tea | 3 |\n')
    select(view, 'tea', { collapse: true })
    selectAll(view)
    expect(selectedText(view)).toBe('tea')
    selectAll(view)
    expect(view.state.selection).toBeInstanceOf(BodySelection)
    expect(view.state.selection.content().content.firstChild!.type.name).toBe('table')
    selectAll(view)
    expect(view.state.selection).toBeInstanceOf(AllSelection)
  })

  it('from a selected image or divider', () => {
    const { view } = mount('Title\n\n![](a.png)\n\n---\n\nend\n')
    let imagePos = -1
    let rulePos = -1
    view.state.doc.descendants((node, pos) => {
      if (node.type.name === 'image') imagePos = pos
      if (node.type.name === 'horizontalRule') rulePos = pos
    })
    view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, imagePos)))
    selectAll(view) // the image is the whole line: straight to the body
    expect(view.state.selection).toBeInstanceOf(BodySelection)

    view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, rulePos)))
    selectAll(view)
    expect(view.state.selection).toBeInstanceOf(BodySelection)
  })

  it('copy, cut and delete work on each step', () => {
    const { view, editor } = mount('Title\n\none\n\ntwo\n')
    select(view, 'one', { collapse: true })
    selectAll(view)
    selectAll(view)
    const slice = view.state.selection.content()
    expect(slice.openStart).toBe(0)
    expect(slice.content.childCount).toBe(2)
    backspace(view)
    expect(editor.getMarkdown()).toBe('Title\n')

    editor.undo()
    expect(editor.getMarkdown()).toBe('Title\n\none\n\ntwo\n')
    select(view, 'two', { collapse: true })
    selectAll(view)
    selectAll(view)
    typeText(view, 'x')
    expect(editor.getMarkdown()).toBe('Title\n\nx\n')

    select(view, 'x', { collapse: true })
    selectAll(view)
    backspace(view)
    expect(editor.getMarkdown()).toBe('Title\n')
  })

  it("'all' mode selects everything at once", () => {
    const { view, editor } = mount('Title\n\none\n', { selectAll: 'all' })
    select(view, 'one', { collapse: true })
    selectAll(view)
    expect(view.state.selection).toBeInstanceOf(AllSelection)
    editor.setSelectAllMode('progressive')
    select(view, 'one', { collapse: true })
    selectAll(view)
    expect(selectedText(view)).toBe('one')
  })
})

describe('outline', () => {
  const md = '# Trip\n\nintro\n\n## Day one\n\ntext\n\n### Morning\n\n#### Deep\n\n##\n\n> ## Quoted\n\nend\n'

  it('lists h1-h3 in order, skipping empty headings', () => {
    const { editor, view } = mount(md)
    const items = editor.outline()
    expect(items.map(({ level, text }) => ({ level, text }))).toEqual([
      { level: 1, text: 'Trip' },
      { level: 2, text: 'Day one' },
      { level: 3, text: 'Morning' },
      { level: 2, text: 'Quoted' },
    ])
    for (const item of items) expect(view.state.doc.nodeAt(item.pos)!.textContent).toBe(item.text)
    expect(editor.headingElement(items[1].pos)!.tagName).toBe('H2')
    expect(editor.headingElement(items[1].pos)!.textContent).toBe('Day one')
    expect(editor.headingElement(1)).toBeNull()
  })

  it('shows a divider between headings as a line (one in a row, none at the ends)', () => {
    const { editor, view } = mount('---\n\n# Africa\n\n## Morocco\n\ntext\n\n---\n\n---\n\n## South Africa\n\n---\n\nend\n\n---\n')
    const items = editor.outline()
    expect(items.map(({ level, text }) => `${level}:${text}`)).toEqual(['1:Africa', '2:Morocco', '0:', '2:South Africa'])
    expect(view.state.doc.nodeAt(items[2].pos)!.type.name).toBe('horizontalRule')
    expect(editor.headingElement(items[2].pos)).toBeNull()
    // Without headings there is nothing to divide.
    expect(mount('a\n\n---\n\nb\n').editor.outline()).toEqual([])
  })

  it('notifies only when the outline changes', () => {
    const { editor, view } = mount(md)
    const cb = vi.fn()
    const off = editor.onOutlineChange(cb)

    select(view, 'text', { atEnd: true }) // selection only
    select(view, 'end', { atEnd: true })
    typeText(view, ' more') // below all headings: no change
    expect(cb).not.toHaveBeenCalled()

    select(view, 'Day one', { atEnd: true })
    typeText(view, '!')
    expect(cb).toHaveBeenCalledTimes(1)
    expect(cb.mock.calls[0][0][1]).toMatchObject({ level: 2, text: 'Day one!' })

    select(view, 'intro', { atEnd: true })
    typeText(view, 'x') // moves the headings below
    expect(cb).toHaveBeenCalledTimes(2)

    editor.setBlock('heading')
    expect(cb).toHaveBeenCalledTimes(3)
    expect(cb.mock.calls[2][0].map((i: { text: string }) => i.text)).toEqual(['Trip', 'introx', 'Day one!', 'Morning', 'Quoted'])

    editor.setMarkdown('No headings\n')
    expect(cb).toHaveBeenCalledTimes(4)
    expect(cb.mock.calls[3][0]).toEqual([])

    off()
    editor.setMarkdown(md)
    expect(cb).toHaveBeenCalledTimes(4)
  })

  it('goToHeading puts the caret at the end of the heading', () => {
    const { editor, view } = mount(md)
    const day = editor.outline()[1]
    editor.goToHeading(day.pos)
    expect(view.state.selection.empty).toBe(true)
    expect(view.state.selection.from).toBe(day.pos + 1 + 'Day one'.length)
    editor.goToHeading(-5) // ignored
    expect(view.state.selection.from).toBe(day.pos + 1 + 'Day one'.length)
  })
})
