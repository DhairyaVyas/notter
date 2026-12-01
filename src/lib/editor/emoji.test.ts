// Emoji picker (jsdom): when ":" opens it, matching, picking, recent emojis, /emoji.

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import { TextSelection } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'
import { loadEmojis, rememberEmoji, recentEmojis, searchEmojis, type Emoji } from './emoji'
import { backspace, flush, key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

let all: Emoji[] = []
beforeAll(async () => {
  stubLayout()
  all = await loadEmojis()
})
afterEach(() => {
  unmountAll()
  localStorage.clear()
  vi.restoreAllMocks()
})

const list = () => document.querySelector('.notter-emoji-menu')
const glyphs = () => [...document.querySelectorAll('.notter-emoji-menu .notter-slash-icon')].map((el) => el.textContent)
const activeLabel = () => document.querySelector('.notter-emoji-menu .is-active .notter-slash-label')?.textContent
const chars = (query: string, recent: string[] = []) => searchEmojis(all, query, recent).map((e) => e.char)
const toEnd = (view: EditorView) => view.dispatch(view.state.tr.setSelection(TextSelection.atEnd(view.state.doc)))

/** Types `text` at the end of the note's only line; true if the emoji list is open afterwards. */
async function opens(markdown: string, text: string, at?: string): Promise<boolean> {
  const { view } = mount(markdown)
  if (at) select(view, at, { atEnd: true })
  else toEnd(view)
  typeText(view, text)
  await flush()
  const open = !!list()
  unmountAll()
  return open
}

describe('opening the list', () => {
  it('opens after ":" and two letters at the start of a line, after a space or a bracket', async () => {
    expect(await opens('', ':pi')).toBe(true)
    expect(await opens('Lunch', ' :pi')).toBe(true)
    expect(await opens('Lunch', ' (:pi')).toBe(true)
    expect(await opens('', ':p')).toBe(false) // one letter isn't enough
    expect(await opens('', ':12')).toBe(false)
  })

  it('never opens after a letter or digit, in addresses or in code', async () => {
    expect(await opens('Meet at 10', ':30')).toBe(false)
    expect(await opens('Meet at 10', ':pm')).toBe(false)
    expect(await opens('a', ':bl')).toBe(false)
    expect(await opens('See http', '://pi')).toBe(false)
    expect(await opens('```\nx\n```', ' :pin', 'x')).toBe(false)
    expect(await opens('Run `x` now', ' :pin', 'x')).toBe(false)
  })

  it('narrows as you type and closes when nothing matches or the ":" is gone', async () => {
    const { view } = mount('')
    typeText(view, ':bl')
    await flush()
    expect(list()).not.toBeNull()
    typeText(view, 'ue sq')
    await flush()
    expect(glyphs()[0]).toBe('🟦')
    typeText(view, 'zz')
    await flush()
    expect(list()).toBeNull()
    for (let i = 0; i < 9; i++) backspace(view)
    await flush()
    expect(list()).not.toBeNull() // ":b": still open once it was
    backspace(view)
    backspace(view)
    await flush()
    expect(list()).toBeNull()
  })
})

describe('matching', () => {
  it('finds emojis by name and keyword', () => {
    expect(chars('blue square')[0]).toBe('🟦')
    expect(chars('blue_square')[0]).toBe('🟦')
    expect(chars('pin').slice(0, 3)).toEqual(expect.arrayContaining(['📍', '📌']))
    expect(chars('food')).toEqual(expect.arrayContaining(['🍕', '🍔']))
    expect(chars('plane')[0]).toBe('✈️')
    expect(chars('turkiye')).toContain('🇹🇷') // accents don't matter
    expect(chars('heart eyes')[0]).toBe('😍')
    expect(chars('qqqq')).toEqual([])
    // Words that only appear inside others come last ("sleeping" for "pin").
    const pin = chars('pin')
    expect(pin.indexOf('📍')).toBeLessThan(pin.indexOf('🍍'))
    expect(pin.indexOf('🍍')).toBeLessThan(pin.indexOf('😴'))
  })

  it('puts recently picked emojis first', () => {
    expect(chars('pin', ['🍍'])[0]).toBe('🍍')
    expect(chars('pin', ['🍕'])[0]).not.toBe('🍕') // only if it matches
    expect(chars('', ['🍕', '📍']).slice(0, 3)).toEqual(['🍕', '📍', '😀'])

    rememberEmoji('📍')
    rememberEmoji('🍍')
    rememberEmoji('📍')
    expect(recentEmojis()).toEqual(['📍', '🍍'])
    expect(JSON.parse(localStorage.getItem('notter.recentEmojis')!)).toEqual(['📍', '🍍'])
  })

  it('keeps working without storage', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked')
    })
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked')
    })
    rememberEmoji('🌊')
    expect(recentEmojis()[0]).toBe('🌊')
  })
})

describe('picking', () => {
  async function typed(view: EditorView, text: string) {
    typeText(view, text)
    await flush()
    expect(list()).not.toBeNull()
  }

  it('Enter puts the emoji in place of ":query", as plain text and one undo step', async () => {
    const { editor, view } = mount('Beach day')
    toEnd(view)
    await typed(view, ' :round pu')
    expect(activeLabel()).toBe('round pushpin')
    expect(key(view, { key: 'Enter' })).toBe(true)
    await flush()
    expect(list()).toBeNull()
    expect(editor.getMarkdown()).toBe('Beach day 📍\n')
    expect(recentEmojis()[0]).toBe('📍')
    typeText(view, ' ok')
    expect(editor.getMarkdown()).toBe('Beach day 📍 ok\n')
    editor.undo()
    editor.undo()
    expect(editor.getMarkdown()).toBe('Beach day :round pu\n')
    await flush()
    expect(list()).toBeNull() // undo doesn't reopen it
  })

  it('moves with the arrow keys, picks with Tab, closes with Esc', async () => {
    const { editor, view } = mount('')
    await typed(view, ':pin')
    const second = document.querySelectorAll('.notter-emoji-menu .notter-slash-label')[1].textContent
    key(view, { key: 'ArrowDown' })
    expect(activeLabel()).toBe(second)
    key(view, { key: 'Tab' })
    await flush()
    const picked = all.find((e) => e.name === second)!.char
    expect(editor.getMarkdown()).toBe(`${picked}\n`)

    typeText(view, ' :pin')
    await flush()
    expect(key(view, { key: 'Escape' })).toBe(true)
    await flush()
    expect(list()).toBeNull()
    expect(editor.getMarkdown()).toBe(`${picked} :pin\n`)
    typeText(view, 'e')
    await flush()
    expect(list()).toBeNull() // stays closed for this ":"
  })

  it('picks with a click or tap', async () => {
    const { editor, view } = mount('')
    await typed(view, ':blue squ')
    document.querySelector<HTMLElement>('.notter-emoji-menu .notter-slash-item')!.click()
    await flush()
    expect(editor.getMarkdown()).toBe('🟦\n')
  })

  it('/emoji opens the list before anything is typed; Esc takes the ":" away again', async () => {
    rememberEmoji('🌊')
    const { editor, view } = mount('Swim')
    toEnd(view)
    typeText(view, ' /emoji')
    await flush()
    key(view, { key: 'Enter' })
    await flush()
    expect(list()).not.toBeNull()
    expect(glyphs()[0]).toBe('🌊')
    expect(editor.getMarkdown()).toBe('Swim :\n')
    typeText(view, 'w')
    await flush()
    expect(list()).not.toBeNull() // one letter is enough here
    key(view, { key: 'Enter' })
    await flush()
    expect(editor.getMarkdown()).toBe('Swim 🌊\n')

    typeText(view, ' /emoji')
    await flush()
    key(view, { key: 'Enter' })
    await flush()
    expect(key(view, { key: 'Escape' })).toBe(true)
    await flush()
    expect(list()).toBeNull()
    expect(editor.getMarkdown()).toBe('Swim 🌊&#32;\n')
  })

  it('runs from the command list right after a word', async () => {
    const { editor, view } = mount('Swim')
    toEnd(view)
    expect(editor.runSlash('emoji')).toBe(true)
    await flush()
    expect(list()).not.toBeNull()
    typeText(view, 'wave')
    await flush()
    key(view, { key: 'Enter' })
    expect(editor.getMarkdown()).toMatch(/^Swim\S+\n$/u)
  })
})
