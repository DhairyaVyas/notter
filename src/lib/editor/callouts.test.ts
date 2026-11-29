// Callout boxes (jsdom): slash commands, typing "> [!tip] ", the label menu,
// the title field and editing inside a box.

import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import type { EditorView } from '@tiptap/pm/view'
import { backspace, flush, key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

async function slash(view: EditorView, typed: string) {
  typeText(view, typed)
  await flush()
  expect(key(view, { key: 'Enter' })).toBe(true)
  await flush()
}

const menuLabels = () => [...document.querySelectorAll('.notter-choice-menu .notter-slash-label')].map((el) => el.textContent)
const pick = (label: string) => {
  const row = [...document.querySelectorAll<HTMLElement>('.notter-choice-menu .notter-slash-item')].find(
    (el) => el.querySelector('.notter-slash-label')!.textContent === label,
  )
  row!.click()
}

describe('callout boxes', () => {
  it('shows a box with an icon, the label and the title', () => {
    const { element } = mount('> [!warning] Mind the gap\n> Body\n')
    const box = element.querySelector<HTMLElement>('.notter-callout')!
    expect(box.dataset.callout).toBe('warning')
    expect(box.querySelector('.notter-callout-label')!.textContent).toBe('Warning')
    expect(box.querySelector('.notter-callout-icon svg')).not.toBeNull()
    expect(box.querySelector<HTMLInputElement>('.notter-callout-title')!.value).toBe('Mind the gap')
    expect(box.querySelector('.notter-callout-body')!.textContent).toBe('Body')
    // Other Obsidian types get the closest look and their own name.
    const info = mount('> [!info]\n> x\n').element.querySelector<HTMLElement>('.notter-callout')!
    expect(info.dataset.callout).toBe('note')
    expect(info.querySelector('.notter-callout-label')!.textContent).toBe('Info')
  })

  it('/callout, /tip, … turn the line into a box, or change the box the caret is in', async () => {
    const { editor, view } = mount('Title\n\nRemember this\n')
    select(view, 'Remember this', { atEnd: true })
    await slash(view, ' /callout')
    expect(editor.getMarkdown()).toBe('Title\n\n> [!NOTE]\n> Remember this\n')
    await slash(view, ' /warning')
    expect(editor.getMarkdown()).toBe('Title\n\n> [!WARNING]\n> Remember this\n')
    // A quote becomes a box too.
    editor.setMarkdown('> quoted\n')
    select(view, 'quoted', { atEnd: true })
    expect(editor.runSlash('tip')).toBe(true)
    expect(editor.getMarkdown()).toBe('> [!TIP]\n> quoted\n')
  })

  it('typing "[!tip] " at the start of a quote makes it a box', () => {
    const { editor, view } = mount('')
    typeText(view, '> [!tip] Useful')
    expect(editor.getMarkdown()).toBe('> [!tip]\n> Useful\n')
    expect(view.state.doc.firstChild!.type.name).toBe('callout')
  })

  it('the label menu changes the type (keeping how it is written) or removes the box', () => {
    const { editor, element, view } = mount('> [!note] Heads up\n> Line one\n>\n> Line two\n')
    element.querySelector<HTMLButtonElement>('.notter-callout-label')!.click()
    expect(menuLabels()).toEqual(['Note', 'Tip', 'Important', 'Warning', 'Caution', 'Quote (no colour)', 'Remove box (keep text)'])
    expect(document.querySelector('.notter-choice-menu .is-active, .notter-choice-menu')).not.toBeNull()
    pick('Caution')
    expect(editor.getMarkdown()).toBe('> [!caution] Heads up\n> Line one\n>\n> Line two\n')

    element.querySelector<HTMLButtonElement>('.notter-callout-label')!.click()
    pick('Quote (no colour)')
    expect(editor.getMarkdown()).toBe('> Heads up\n>\n> Line one\n>\n> Line two\n')

    editor.setMarkdown('> [!TIP] **Bold** title\n> Body\n')
    select(view, 'Body', { collapse: true })
    element.querySelector<HTMLButtonElement>('.notter-callout-label')!.click()
    pick('Remove box (keep text)')
    expect(editor.getMarkdown()).toBe('**Bold** title\n\nBody\n')
    // The caret stayed on its text.
    expect(view.state.selection.$from.parent.textContent).toBe('Body')
  })

  it('edits the title in the box header', () => {
    const { editor, element } = mount('> [!NOTE]\n> Body\n')
    const input = element.querySelector<HTMLInputElement>('.notter-callout-title')!
    input.focus()
    input.value = 'New title'
    input.dispatchEvent(new Event('input', { bubbles: true }))
    expect(editor.getMarkdown()).toBe('> [!NOTE] New title\n> Body\n')
    input.value = ''
    input.dispatchEvent(new Event('input', { bubbles: true }))
    expect(editor.getMarkdown()).toBe('> [!NOTE]\n> Body\n')
  })

  it('Enter on an empty last line leaves the box; Backspace at the start of a one-line box removes it', () => {
    const { editor, view } = mount('> [!TIP]\n> One\n')
    select(view, 'One', { atEnd: true })
    key(view, { key: 'Enter' })
    typeText(view, 'Two')
    key(view, { key: 'Enter' })
    key(view, { key: 'Enter' })
    typeText(view, 'After')
    expect(editor.getMarkdown()).toBe('> [!TIP]\n> One\n>\n> Two\n\nAfter\n')

    editor.setMarkdown('Before\n\n> [!NOTE]\n> Only line\n')
    select(view, 'Only line', { collapse: true })
    backspace(view)
    expect(editor.getMarkdown()).toBe('Before\n\nOnly line\n')
  })

  it('plain quotes stay quotes', () => {
    for (const md of ['> Just a quote\n>\n> [!NOTE] not on the first line\n', '> \\[!NOTE] written literally\n']) {
      const { editor, element } = mount(md)
      expect(element.querySelector('.notter-callout')).toBeNull()
      expect(editor.getMarkdown()).toBe(md)
    }
  })
})
