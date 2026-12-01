// Find and Replace (jsdom): one at a time or all at once, as one undo step,
// keeping the formatting, never changing formulas, diagrams or read-only notes.

import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import { mount, select, selectedText, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

const current = (element: HTMLElement) => element.querySelector('.find-match-current')?.textContent

describe('replace', () => {
  it('replaces the current match, then moves on to the next one', () => {
    const { editor, element, view } = mount('Pets\n\ncat and Cat and cat\n')
    expect(editor.setHighlight('cat').count).toBe(3)
    expect(editor.replace('dog')).toEqual({ count: 2, replaced: 1 })
    expect(editor.getMarkdown()).toBe('Pets\n\ndog and Cat and cat\n')
    // The next match is current and selected.
    expect(current(element)).toBe('Cat')
    expect(selectedText(view)).toBe('Cat')

    editor.findNext()
    expect(current(element)).toBe('cat')
    expect(editor.replace('dog')).toEqual({ count: 1, replaced: 1 })
    expect(editor.getMarkdown()).toBe('Pets\n\ndog and Cat and dog\n')
    // Past the last one it starts again at the top.
    expect(current(element)).toBe('Cat')
    expect(editor.replace('dog')).toEqual({ count: 0, replaced: 1 })
    expect(editor.getMarkdown()).toBe('Pets\n\ndog and dog and dog\n')
    expect(editor.replace('dog')).toEqual({ count: 0, replaced: 0 })

    // Each replace is one undo step.
    editor.undo()
    expect(editor.getMarkdown()).toBe('Pets\n\ndog and Cat and dog\n')
  })

  it('replaces every match in one undo step', () => {
    const { editor, view } = mount('Pets\n\ncat, Cat\n\n- CAT\n')
    select(view, 'Pets', { atEnd: true })
    typeText(view, '!')
    expect(editor.setHighlight('cat').count).toBe(3)
    expect(editor.replaceAll('dog')).toEqual({ count: 0, replaced: 3 })
    expect(editor.getMarkdown()).toBe('Pets!\n\ndog, dog\n\n- dog\n')
    editor.undo()
    // The typing just before is not undone with it.
    expect(editor.getMarkdown()).toBe('Pets!\n\ncat, Cat\n\n- CAT\n')
    editor.undo()
    expect(editor.getMarkdown()).toBe('Pets\n\ncat, Cat\n\n- CAT\n')
    expect(editor.active().canUndo).toBe(false)
  })

  it('keeps the formatting of the first character', () => {
    const md = 'Pets\n\n**a cat**, [cat](https://cat.example), ==cat==, <span style="color: #E5484D;">cat</span>, c**at** and **c**at\n'
    const { editor } = mount(md)
    expect(editor.setHighlight('cat').count).toBe(6)
    expect(editor.replaceAll('dog').replaced).toBe(6)
    expect(editor.getMarkdown()).toBe(
      'Pets\n\n**a dog**, [dog](https://cat.example), ==dog==, <span style="color: #E5484D;">dog</span>, dog and **dog**\n',
    )
  })

  it('replaces matches found ignoring case and accents', () => {
    const { editor } = mount('Menu\n\nCafé, CAFE and cafe\n')
    expect(editor.setHighlight('cafe').count).toBe(3)
    expect(editor.replaceAll('Tea').replaced).toBe(3)
    expect(editor.getMarkdown()).toBe('Menu\n\nTea, Tea and Tea\n')
    expect(editor.setHighlight('NAÏVE').count).toBe(0)
  })

  it('replacing with nothing deletes the matches', () => {
    const { editor } = mount('Notes\n\none very long, very old story\n')
    editor.setHighlight('very ')
    expect(editor.replace('')).toEqual({ count: 1, replaced: 1 })
    expect(editor.getMarkdown()).toBe('Notes\n\none long, very old story\n')
    expect(editor.replaceAll('')).toEqual({ count: 0, replaced: 1 })
    expect(editor.getMarkdown()).toBe('Notes\n\none long, old story\n')
  })

  it('a replacement containing what is searched for does not loop', () => {
    const { editor, element } = mount('Pets\n\ncat cat\n')
    editor.setHighlight('cat')
    expect(editor.replaceAll('cats')).toEqual({ count: 2, replaced: 2 })
    expect(editor.getMarkdown()).toBe('Pets\n\ncats cats\n')

    editor.setMarkdown('Pets\n\ncat cat\n')
    editor.setHighlight('cat')
    expect(editor.replace('concat').replaced).toBe(1)
    // Next is the second "cat", not the one inside the new text.
    expect(current(element)).toBe('cat')
    expect(editor.replace('concat').replaced).toBe(1)
    expect(editor.getMarkdown()).toBe('Pets\n\nconcat concat\n')
  })

  it('skips formulas and diagrams, not code', () => {
    const md = 'Maths\n\n$x$ and x\n\n$$\nx^2\n$$\n\n```mermaid\ngraph TD; x-->y\n```\n\n```\nlet x = 1\n```\n'
    const { editor } = mount(md)
    expect(editor.setHighlight('x').count).toBe(5)
    expect(editor.replaceAll('y').replaced).toBe(2)
    expect(editor.getMarkdown()).toBe(md.replace('and x', 'and y').replace('let x', 'let y'))
  })

  it('never changes a read-only note', () => {
    const { editor } = mount('Pets\n\ncat\n')
    editor.setEditable(false)
    editor.setHighlight('cat')
    expect(editor.replace('dog')).toEqual({ count: 1, replaced: 0 })
    expect(editor.replaceAll('dog')).toEqual({ count: 1, replaced: 0 })
    expect(editor.getMarkdown()).toBe('Pets\n\ncat\n')
  })
})
