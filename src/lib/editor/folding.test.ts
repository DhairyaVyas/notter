// Collapsible headings (jsdom): folding hides blocks without changing the
// note; find, the outline and the keys unfold what they need.

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import type { EditorView } from '@tiptap/pm/view'
import { backspace, flush, key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

const NOTE = [
  '# Trip',
  '',
  'Intro',
  '',
  '## Packing',
  '',
  '- [ ] Passport',
  '',
  '### Clothes',
  '',
  'Socks',
  '',
  '## Costs',
  '',
  'Hotel 120',
  '',
].join('\n')

/** The text of the blocks that are shown (not folded away). */
const visible = (element: HTMLElement) =>
  [...element.querySelectorAll('.notter-editor > *')]
    .filter((el) => !el.classList.contains('notter-folded-away'))
    .map((el) => el.textContent)

/** Clicks the arrow in the margin left of the heading with this text. */
function clickArrow(view: EditorView, text: string) {
  const heading = [...view.dom.querySelectorAll('h1, h2, h3')].find((h) => h.textContent === text)!
  const event = new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0, clientX: -10 })
  heading.dispatchEvent(event)
  return event.defaultPrevented
}

describe('collapsible headings', () => {
  it('the arrow folds up to the next heading of the same or a higher level', () => {
    const { editor, element, view, onChange } = mount(NOTE)
    expect(clickArrow(view, 'Packing')).toBe(true)
    expect(visible(element)).toEqual(['Trip', 'Intro', 'Packing', 'Costs', 'Hotel 120'])
    expect(element.querySelector('h2.is-folded')!.textContent).toBe('Packing')
    // Not an edit: nothing to save, no undo step, and the text is all still there.
    expect(editor.getMarkdown()).toBe(NOTE)
    expect(onChange).not.toHaveBeenCalled()
    expect(editor.active().canUndo).toBe(false)

    clickArrow(view, 'Trip')
    expect(visible(element)).toEqual(['Trip'])
    clickArrow(view, 'Trip')
    expect(visible(element)).toEqual(['Trip', 'Intro', 'Packing', 'Costs', 'Hotel 120'])
    clickArrow(view, 'Packing')
    expect(visible(element)).toHaveLength(8)
  })

  it('a click on the heading text itself does not fold', () => {
    const { element, view } = mount(NOTE)
    const heading = view.dom.querySelector('h2')!
    heading.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0, clientX: 5 }))
    expect(element.querySelector('.notter-folded-away')).toBeNull()
  })

  it('a caret in what gets folded moves to the heading; /fold folds the section the caret is in', async () => {
    const { element, view } = mount(NOTE)
    select(view, 'Socks', { atEnd: true })
    typeText(view, ' /fold')
    await flush()
    key(view, { key: 'Enter' })
    expect(element.querySelector('.is-folded')!.textContent).toBe('Clothes')
    expect(view.state.selection.$from.parent.textContent).toBe('Clothes')
  })

  it('/foldall and /unfoldall', () => {
    const { editor, element, view } = mount(NOTE)
    select(view, 'Hotel', { atEnd: true })
    expect(editor.runSlash('foldall')).toBe(true)
    expect(visible(element)).toEqual(['Trip'])
    expect(view.state.selection.$from.parent.textContent).toBe('Trip')
    expect(editor.runSlash('unfoldall')).toBe(true)
    expect(visible(element)).toHaveLength(8)
  })

  it('find and the outline unfold what they show', () => {
    const { editor, element, view } = mount(NOTE)
    editor.setFolds(['1:0:Trip'])
    expect(visible(element)).toEqual(['Trip'])
    // Search still counts folded text, and shows the current match.
    expect(editor.setHighlight('socks').count).toBe(1)
    expect(visible(element)).toHaveLength(8)

    editor.clearHighlight()
    clickArrow(view, 'Packing')
    const costs = editor.outline().find((h) => h.text === 'Clothes')!
    editor.goToHeading(costs.pos)
    expect(element.querySelector('.notter-folded-away')).toBeNull()

    // findNext into folded text unfolds it too.
    clickArrow(view, 'Costs')
    editor.setHighlight('hotel')
    expect(visible(element)).toContain('Hotel 120')
  })

  it('Enter at the end of a folded heading starts a line below the folded part', () => {
    const { editor, element, view } = mount(NOTE)
    clickArrow(view, 'Packing')
    select(view, 'Packing', { atEnd: true })
    key(view, { key: 'Enter' })
    typeText(view, 'New line')
    expect(editor.getMarkdown()).toContain('Socks\n\nNew line\n\n## Costs')
    expect(visible(element)).toContain('New line')
    expect(element.querySelector('h2.is-folded')!.textContent).toBe('Packing')
  })

  it('Backspace next to folded text unfolds it instead of joining with hidden text', () => {
    const { editor, element, view } = mount(NOTE)
    clickArrow(view, 'Packing')
    select(view, 'Costs', { collapse: true })
    backspace(view)
    expect(editor.getMarkdown()).toBe(NOTE)
    expect(element.querySelector('.notter-folded-away')).toBeNull()
  })

  it('undo that puts the caret in folded text unfolds it', () => {
    const { editor, element, view } = mount(NOTE)
    select(view, 'Socks', { atEnd: true })
    typeText(view, '!')
    clickArrow(view, 'Packing')
    expect(visible(element)).not.toContain('Socks!')
    editor.undo()
    expect(editor.getMarkdown()).toBe(NOTE)
    expect(element.querySelector('.notter-folded-away')).toBeNull()
  })

  it('remembers folds as keys (getFolds/setFolds, onFoldsChange), also across setMarkdown', () => {
    const onFoldsChange = vi.fn()
    const { editor, element, view } = mount(NOTE, { onFoldsChange })
    clickArrow(view, 'Clothes')
    clickArrow(view, 'Costs')
    expect(editor.getFolds()).toEqual(['3:0:Clothes', '2:0:Costs'])
    expect(onFoldsChange).toHaveBeenLastCalledWith(['3:0:Clothes', '2:0:Costs'])

    // The note changed on disk: the same headings stay folded.
    editor.setMarkdown(NOTE.replace('Socks', 'Socks and shoes'))
    expect(editor.getFolds()).toEqual(['3:0:Clothes', '2:0:Costs'])

    const again = mount(NOTE)
    again.editor.setFolds(['2:0:Costs', '2:0:Missing'])
    expect(visible(again.element)).not.toContain('Hotel 120')
    expect(again.editor.getFolds()).toEqual(['2:0:Costs'])
    again.editor.setFolds([])
    expect(again.element.querySelector('.notter-folded-away')).toBeNull()
    expect(element.querySelector('.is-folded')).not.toBeNull()
  })

  it('folds headings inside columns and callouts too', () => {
    const md = '> [!NOTE]\n> ## Inside\n>\n> hidden\n'
    const { element, view } = mount(md)
    clickArrow(view, 'Inside')
    expect(element.querySelector('.notter-callout-body .notter-folded-away')!.textContent).toBe('hidden')
  })
})
