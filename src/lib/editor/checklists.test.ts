// Tidying a checklist (jsdom): move checked items to the bottom, uncheck or
// check all, delete checked items. Sub-items stay with their item, each action
// is one undo step, and the Markdown stays "- [ ]" / "- [x]".

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import { undoDepth } from '@tiptap/pm/history'
import { markdownRoundTrip } from './index'
import { flush, key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(() => {
  unmountAll()
  vi.useRealTimers()
})

const lines = (...l: string[]) => `${l.join('\n')}\n`

const TRIP = lines(
  'Packing',
  '',
  '- [x] Visa',
  '  - [ ] apply online',
  '  - [x] photo',
  '- [ ] Trip',
  '  - [x] flights',
  '  - [ ] pack',
  '- [ ] Charger',
  '- [x] Passport',
)

/** The text of the line holding the caret. */
const caretLine = (view: Parameters<typeof select>[0]) => view.state.selection.$from.parent.textContent

describe('move checked items to the bottom', () => {
  it('puts checked items after the unchecked ones, each group in its order', () => {
    const { editor, view } = mount(lines('- [x] a', '- [ ] b', '- [x] c', '- [ ] d'))
    select(view, 'c', { atEnd: true })
    expect(editor.checklistAction('moveCheckedToBottom')).toBe(true)
    expect(editor.getMarkdown()).toBe(lines('- [ ] b', '- [ ] d', '- [x] a', '- [x] c'))
    // The caret moved with its line.
    expect(caretLine(view)).toBe('c')
    expect(view.state.selection.$from.parentOffset).toBe(1)
  })

  it('sub-items move with their item; nested checklists are tidied too', () => {
    const { editor, view } = mount(TRIP)
    select(view, 'pack', { atEnd: true }) // on a sub-item: the whole checklist is tidied
    editor.checklistAction('moveCheckedToBottom')
    expect(editor.getMarkdown()).toBe(
      lines(
        'Packing',
        '',
        '- [ ] Trip',
        '  - [ ] pack',
        '  - [x] flights',
        '- [ ] Charger',
        '- [x] Visa',
        '  - [ ] apply online',
        '  - [x] photo',
        '- [x] Passport',
      ),
    )
    expect(caretLine(view)).toBe('pack')
  })

  it('leaves other lists and text alone', () => {
    const md = lines('- [x] one', '- [ ] two', '', 'Between', '', '- [x] three', '- [ ] four')
    const { editor, view } = mount(md)
    select(view, 'four', { atEnd: true })
    editor.checklistAction('moveCheckedToBottom')
    expect(editor.getMarkdown()).toBe(lines('- [x] one', '- [ ] two', '', 'Between', '', '- [ ] four', '- [x] three'))
  })
})

describe('check and uncheck all', () => {
  it('Uncheck All and Check All change every item, sub-items too', () => {
    const { editor, view } = mount(TRIP)
    select(view, 'Charger', { atEnd: true })
    expect(editor.checklistInfo()).toEqual({ items: 8, checked: 4 })
    expect(editor.checklistAction('uncheckAll')).toBe(true)
    expect(editor.getMarkdown()).toBe(TRIP.replaceAll('[x]', '[ ]'))
    expect(editor.checklistInfo()).toEqual({ items: 8, checked: 0 })
    expect(editor.checklistAction('checkAll')).toBe(true)
    expect(editor.getMarkdown()).toBe(TRIP.replaceAll('[ ]', '[x]'))
    expect(editor.checklistInfo()).toEqual({ items: 8, checked: 8 })
    expect(caretLine(view)).toBe('Charger')
  })

  it('with nothing to do: no change, no undo step, no save', () => {
    const { editor, view, onChange } = mount(lines('- [ ] a', '- [ ] b'))
    select(view, 'a', { atEnd: true })
    expect(editor.checklistAction('uncheckAll')).toBe(true)
    expect(editor.checklistAction('deleteChecked')).toBe(true)
    expect(editor.checklistAction('moveCheckedToBottom')).toBe(true)
    expect(onChange).not.toHaveBeenCalled()
    expect(undoDepth(view.state)).toBe(0)
  })

  it('reminders on the lines follow the boxes', () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(2026, 10, 28, 14, 5))
    const { editor, view } = mount(lines('Errands', '', '- [ ] Call the dentist ⏰ 2026-12-01 09:00', '- [ ] Bins'))
    select(view, 'Bins', { atEnd: true })
    const chip = () => document.querySelector<HTMLElement>('.notter-editor .notter-when')!
    expect(chip().classList.contains('is-done')).toBe(false)
    editor.checklistAction('checkAll')
    expect(chip().classList.contains('is-done')).toBe(true)
    editor.checklistAction('uncheckAll')
    expect(chip().classList.contains('is-done')).toBe(false)
  })
})

describe('delete checked items', () => {
  it('deletes checked items with their sub-items, and checked sub-items of unchecked items', () => {
    const { editor, view } = mount(TRIP)
    select(view, 'Passport', { atEnd: true })
    expect(editor.checklistAction('deleteChecked')).toBe(true)
    expect(editor.getMarkdown()).toBe(lines('Packing', '', '- [ ] Trip', '  - [ ] pack', '- [ ] Charger'))
    // The caret's line went: it's on the next line (the empty one after the list).
    expect(view.state.selection.$from.depth).toBe(1)
    expect(caretLine(view)).toBe('')
  })

  it('a checklist that was all checked goes; the caret moves to the next line', () => {
    const { editor, view } = mount(lines('Done', '', '- [x] a', '- [x] b', '', 'After'))
    select(view, 'a', { atEnd: true })
    editor.checklistAction('deleteChecked')
    expect(editor.getMarkdown()).toBe(lines('Done', '', 'After'))
    expect(caretLine(view)).toBe('After')
  })

  it('a box holding only a checked checklist keeps an empty line, with the caret in it', () => {
    const { editor, view } = mount(lines('> [!tip]', '> - [x] a', '> - [x] b', '', 'After'))
    select(view, 'b', { atEnd: true })
    editor.checklistAction('deleteChecked')
    const box = view.state.doc.firstChild!
    expect(box.type.name).toBe('callout')
    expect(view.state.selection.$from.parent.type.name).toBe('paragraph')
    expect(view.state.selection.$from.node(1)).toBe(box)
    expect(editor.getMarkdown()).toContain('After')
  })
})

describe('every action', () => {
  it('is one undo step, even right after typing', () => {
    for (const action of ['moveCheckedToBottom', 'uncheckAll', 'checkAll', 'deleteChecked'] as const) {
      const { editor, view } = mount(TRIP)
      select(view, 'Charger', { atEnd: true })
      typeText(view, 's')
      const typed = editor.getMarkdown()
      expect(editor.checklistAction(action)).toBe(true)
      expect(editor.getMarkdown()).not.toBe(typed)
      editor.undo()
      expect(editor.getMarkdown()).toBe(typed)
      editor.undo()
      expect(editor.getMarkdown()).toBe(TRIP)
      unmountAll()
    }
  })

  it('saves as - [ ] and - [x], and reads back the same', () => {
    const { editor, view } = mount(TRIP)
    select(view, 'Visa', { atEnd: true })
    editor.checklistAction('moveCheckedToBottom')
    const md = editor.getMarkdown()
    expect(md).toMatch(/^- \[ \] Trip$/m)
    expect(md).toMatch(/^ {2}- \[x\] flights$/m)
    expect(markdownRoundTrip(md)).toBe(md)
    editor.setMarkdown(md)
    expect(editor.getMarkdown()).toBe(md)
    select(view, 'Visa', { atEnd: true })
    editor.checklistAction('uncheckAll')
    expect(markdownRoundTrip(editor.getMarkdown())).toBe(editor.getMarkdown())
    expect(editor.getMarkdown()).not.toContain('[x]')
  })

  it('does nothing outside a checklist, or in a read-only note', () => {
    const md = lines('Text', '', '* bullet', '', '- [x] done', '- [ ] todo')
    const { editor, view } = mount(md)
    for (const where of ['Text', 'bullet']) {
      select(view, where, { atEnd: true })
      expect(editor.checklistInfo()).toBeNull()
      expect(editor.checklistAction('deleteChecked')).toBe(false)
    }
    select(view, 'todo', { atEnd: true })
    editor.setEditable(false)
    expect(editor.checklistInfo()).toEqual({ items: 2, checked: 1 })
    for (const action of ['moveCheckedToBottom', 'uncheckAll', 'checkAll', 'deleteChecked'] as const) {
      expect(editor.checklistAction(action)).toBe(false)
    }
    expect(editor.getMarkdown()).toBe(md)
  })
})

describe('slash commands', () => {
  it('are offered only in a checklist', () => {
    const { editor, view } = mount(lines('Text', '', '- [x] a', '- [ ] b'))
    select(view, 'Text', { atEnd: true })
    expect(editor.runSlash('uncheckall')).toBe(false)
    select(view, 'b', { atEnd: true })
    expect(editor.runSlash('movechecked')).toBe(true)
    expect(editor.getMarkdown()).toBe(lines('Text', '', '- [ ] b', '- [x] a'))
    expect(editor.runSlash('checkall')).toBe(true)
    expect(editor.runSlash('deletechecked')).toBe(true)
    expect(editor.getMarkdown()).toBe(lines('Text'))
  })

  it('"/uncheck all" typed on an item', async () => {
    const { editor, view } = mount(lines('- [x] milk', '- [x] eggs'))
    select(view, 'eggs', { atEnd: true })
    typeText(view, ' /uncheck all')
    await flush()
    expect(document.querySelector('.notter-slash-item.is-active .notter-slash-label')?.textContent).toBe('Uncheck all')
    expect(key(view, { key: 'Enter' })).toBe(true)
    await flush()
    expect(editor.getMarkdown()).toBe(lines('- [ ] milk', '- [ ] eggs'))
  })
})
