// Slash command menu, snippets and the date picker (jsdom).

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import { undoDepth } from '@tiptap/pm/history'
import type { EditorView } from '@tiptap/pm/view'
import { markdownRoundTrip, slashCommandList, type EditorOptions, type SlashOptions } from './index'
import { filterCommands } from './slash'
import { backspace, flush, key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(() => {
  unmountAll()
  vi.useRealTimers()
})

const menu = () => document.querySelector('.notter-slash-menu')
const labels = () => [...document.querySelectorAll('.notter-slash-item .notter-slash-label')].map((el) => el.textContent)
const activeLabel = () => document.querySelector('.notter-slash-item.is-active .notter-slash-label')?.textContent

const slash = (o: Partial<SlashOptions> = {}): SlashOptions => ({
  dateFormat: 'D MMM YYYY',
  timeFormat: 'HH:mm',
  snippets: [],
  weekStartsOn: 1,
  ...o,
})

/** A note "Title" with the caret on a new empty line below it. */
function onNewLine(extra: Partial<EditorOptions> = {}) {
  const m = mount('Title\n', extra)
  select(m.view, 'Title', { atEnd: true })
  key(m.view, { key: 'Enter' })
  return m
}

/** Types "/query", checks the menu is open, and runs the active command with Enter. */
async function run(view: EditorView, typed: string, how: 'Enter' | 'Tab' = 'Enter') {
  typeText(view, typed)
  await flush()
  expect(menu()).not.toBeNull()
  expect(key(view, { key: how })).toBe(true)
  await flush()
  expect(menu()).toBeNull()
}

const fixDate = () => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date(2026, 10, 28, 14, 5, 9))
}

describe('filtering', () => {
  it('puts exact matches first, then prefixes, label words and substrings', () => {
    const items = [
      { name: 'update', label: 'Update', aliases: [] },
      { name: 'datetime', label: 'Date and time', aliases: ['now'] },
      { name: 'today', label: 'Today', aliases: [] },
      { name: 'date', label: 'Pick a date', aliases: [] },
    ]
    expect(filterCommands(items, 'date').map((i) => i.name)).toEqual(['date', 'datetime', 'update'])
    expect(filterCommands(items, 'NOW').map((i) => i.name)).toEqual(['datetime'])
    expect(filterCommands(items, 'pick').map((i) => i.name)).toEqual(['date'])
    expect(filterCommands(items, '').length).toBe(4)
    expect(filterCommands(items, ' date')).toEqual([])
  })

  it('filters the menu as you type, with groups only for the full list', async () => {
    const { view } = onNewLine({ onLinkRequest: () => {} })
    typeText(view, '/')
    await flush()
    expect(menu()).not.toBeNull()
    const groups = [...document.querySelectorAll('.notter-slash-group')].map((el) => el.textContent)
    expect(groups).toEqual(['Text', 'Lists', 'Insert', 'Date & time'])
    expect(activeLabel()).toBe('Title')

    typeText(view, 'li')
    await flush()
    // name/alias prefixes (link, line), then label words (… list), then substrings (checklist)
    expect(labels()).toEqual(['Divider', 'Link', 'Link to note', 'Bulleted list', 'Dashed list', 'Numbered list', 'Highlight', 'Highlight or text colour…', 'Checklist'])
    expect(document.querySelectorAll('.notter-slash-group')).toHaveLength(0)

    typeText(view, 'st')
    await flush()
    expect(labels()).toEqual(['Bulleted list', 'Dashed list', 'Numbered list', 'Checklist'])
  })

  it('matches multi-word labels and closes on a space with no matches', async () => {
    const { view, editor } = onNewLine()
    typeText(view, '/numbered l')
    await flush()
    expect(labels()).toEqual(['Numbered list'])
    typeText(view, 'x')
    await flush()
    expect(menu()).toBeNull()

    const other = onNewLine()
    typeText(other.view, '/today ')
    await flush()
    expect(menu()).toBeNull()
    typeText(other.view, 'is')
    expect(other.editor.getMarkdown()).toBe('Title\n\n/today is\n')
    expect(editor.getMarkdown()).toBe('Title\n\n/numbered lx\n')
  })

  it('closes when backspacing over the slash', async () => {
    const { view } = onNewLine()
    typeText(view, '/h')
    await flush()
    expect(menu()).not.toBeNull()
    backspace(view)
    await flush()
    expect(menu()).not.toBeNull() // "/" alone: full list
    backspace(view)
    await flush()
    expect(menu()).toBeNull()
  })

  it('moves with the arrow keys and runs the highlighted command', async () => {
    const { view, editor } = onNewLine()
    typeText(view, '/head')
    await flush()
    expect(labels()).toEqual(['Heading', 'Subheading'])
    expect(activeLabel()).toBe('Heading')
    key(view, { key: 'ArrowDown' })
    expect(activeLabel()).toBe('Subheading')
    key(view, { key: 'ArrowDown' })
    expect(activeLabel()).toBe('Heading') // wraps
    key(view, { key: 'ArrowUp' })
    expect(activeLabel()).toBe('Subheading')
    key(view, { key: 'Enter' })
    typeText(view, 'Part')
    expect(editor.getMarkdown()).toBe('Title\n\n### Part\n')
  })

  it('runs a command on click', async () => {
    const { view, editor } = onNewLine()
    typeText(view, '/bul')
    await flush()
    const row = document.querySelector('.notter-slash-item')!
    row.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }))
    row.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }))
    await flush()
    expect(menu()).toBeNull()
    typeText(view, 'item')
    expect(editor.getMarkdown()).toBe('Title\n\n* item\n')
  })

  it('lists commands for the shortcuts panel', () => {
    const list = slashCommandList({ snippets: [{ trigger: 'sig', text: 'Ann', description: 'Signature' }], link: false })
    expect(list.find((c) => c.name === 'heading')).toEqual({ name: 'heading', label: 'Heading', hint: '/heading', group: 'Text' })
    expect(list.find((c) => c.name === 'sig')).toEqual({ name: 'sig', label: 'Signature', hint: '/sig', group: 'Snippets' })
    expect(list.some((c) => c.name === 'link')).toBe(false)
    expect(list.some((c) => c.name === 'image')).toBe(true)
  })
})

describe('when the menu opens', () => {
  it('opening and Escape leave the document alone: no onChange, no undo step', async () => {
    const { view, editor, onChange } = onNewLine()
    typeText(view, '/hea')
    await flush()
    expect(menu()).not.toBeNull()
    const calls = onChange.mock.calls.length
    const depth = undoDepth(view.state)
    expect(key(view, { key: 'Escape' })).toBe(true)
    await flush()
    expect(menu()).toBeNull()
    expect(onChange.mock.calls.length).toBe(calls)
    expect(undoDepth(view.state)).toBe(depth)
    expect(editor.getMarkdown()).toBe('Title\n\n/hea\n')
    // Stays closed while typing on.
    typeText(view, 'd')
    await flush()
    expect(menu()).toBeNull()
  })

  it('the "/" typed is the only edit until a command runs', async () => {
    const { view, onChange } = onNewLine()
    onChange.mockClear()
    typeText(view, '/')
    await flush()
    expect(menu()).not.toBeNull()
    expect(onChange).toHaveBeenCalledTimes(1)
  })

  it('only at the start of a line or after a space', async () => {
    const { view } = onNewLine()
    typeText(view, 'a/b')
    await flush()
    expect(menu()).toBeNull()
    typeText(view, ' /')
    await flush()
    expect(menu()).not.toBeNull()
  })

  it('not in code blocks or inline code', async () => {
    const code = mount('```\nlet x\n```\n')
    select(code.view, 'let x', { atEnd: true })
    typeText(code.view, ' /hea')
    await flush()
    expect(menu()).toBeNull()

    const inline = mount('see `a b` here\n')
    select(inline.view, 'a b', { atEnd: true })
    typeText(inline.view, ' /hea')
    await flush()
    expect(menu()).toBeNull()
    expect(inline.editor.getMarkdown()).toBe('see `a b /hea` here\n')
  })

  it('not when read-only', async () => {
    const { view, editor } = onNewLine()
    editor.setEditable(false)
    typeText(view, '/hea')
    await flush()
    expect(menu()).toBeNull()
  })

  it('not when moving the caret next to an old "/word"', async () => {
    const { view } = mount('Title\n\nsee /head\n')
    select(view, '/head', { atEnd: true })
    await flush()
    expect(menu()).toBeNull()
  })

  it('has no "Add row above" in the header row', async () => {
    const { view } = mount('| a | b |\n| --- | --- |\n| 1 | 2 |\n')
    select(view, 'a', { atEnd: true })
    typeText(view, ' /row')
    await flush()
    expect(labels()).toEqual(['Add row below', 'Delete row', 'Tomorrow'])
  })

  it('offers only inline commands in a table cell', async () => {
    const { view, editor } = mount('| a | b |\n| --- | --- |\n| 1 | 2 |\n', { slash: slash({ snippets: [{ trigger: 'list', text: '- x' }] }) })
    select(view, '1', { atEnd: true })
    typeText(view, ' /')
    await flush()
    expect(labels()).toEqual([
      'Link to note',
      'Emoji…',
      'Add row below',
      'Add row above',
      'Add column right',
      'Add column left',
      'Delete row',
      'Delete column',
      'Delete table',
      'Sort column A→Z',
      'Sort column Z→A',
      'Today',
      'Pick a date…',
      'Current time',
      'Date and time',
      'Tomorrow',
      'Yesterday',
      'Reminder…',
      'Countdown…',
      'Days Since…',
    ])
    key(view, { key: 'Escape' })
    expect(editor.getMarkdown()).toBe('| a | b |\n| --- | --- |\n| 1 / | 2 |\n')
  })
})

describe('commands', () => {
  it('Heading turns the line into a heading', async () => {
    const { view, editor } = mount('Title\n\nPlan\n')
    select(view, 'Plan', { collapse: true })
    await run(view, '/head')
    expect(editor.getMarkdown()).toBe('Title\n\n## Plan\n')
  })

  it('Checklist, with an alias', async () => {
    const { view, editor } = onNewLine()
    await run(view, '/todo')
    typeText(view, 'Milk')
    expect(editor.getMarkdown()).toBe('Title\n\n- [ ] Milk\n')
  })

  it('Code block is a real code block that round-trips', async () => {
    const { view, editor } = onNewLine()
    await run(view, '/code')
    expect(editor.active().block).toBe('mono')
    typeText(view, 'x = 1')
    const md = editor.getMarkdown()
    expect(md).toBe('Title\n\n```\nx = 1\n```\n')
    expect(markdownRoundTrip(md)).toBe(md)
  })

  it('Code block after text starts a new block', async () => {
    const { view, editor } = mount('Title\n\nRun this:\n')
    select(view, 'Run this:', { atEnd: true })
    await run(view, ' /```')
    typeText(view, 'make')
    expect(editor.getMarkdown()).toBe('Title\n\nRun this:\n\n```\nmake\n```\n')
  })

  it('Divider', async () => {
    const { view, editor } = onNewLine()
    await run(view, '/hr')
    typeText(view, 'after')
    expect(editor.getMarkdown()).toBe('Title\n\n---\n\nafter\n')
  })

  it('Table, Quote and lists', async () => {
    const table = onNewLine()
    await run(table.view, '/table')
    expect(table.editor.getMarkdown()).toBe('Title\n\n|  |  |  |\n| --- | --- | --- |\n|  |  |  |\n|  |  |  |\n')

    const quote = mount('Title\n\nwise words\n')
    select(quote.view, 'wise', { collapse: true })
    await run(quote.view, '/quote')
    expect(quote.editor.getMarkdown()).toBe('Title\n\n> wise words\n')

    const list = mount('Title\n\n* one\n')
    select(list.view, 'one', { atEnd: true })
    await run(list.view, ' /bullet')
    expect(list.editor.getMarkdown()).toBe('Title\n\n* one\n') // stays a list (no toggle off)
  })

  it('Link and Image call the app, and are hidden without it', async () => {
    const onLinkRequest = vi.fn()
    const onImageRequest = vi.fn()
    const { view, editor } = onNewLine({ onLinkRequest, onImageRequest })
    await run(view, '/link')
    expect(onLinkRequest).toHaveBeenCalledTimes(1)
    await run(view, '/image')
    expect(onImageRequest).toHaveBeenCalledTimes(1)
    expect(editor.getMarkdown()).toBe('Title\n')

    const without = onNewLine()
    typeText(without.view, '/lin')
    await flush()
    expect(labels()).not.toContain('Link')
  })

  it('CSV calls the app, and is hidden without it', async () => {
    const onCsvRequest = vi.fn()
    const { view, editor } = onNewLine({ onCsvRequest })
    await run(view, '/csv')
    expect(onCsvRequest).toHaveBeenCalledTimes(1)
    expect(editor.getMarkdown()).toBe('Title\n')

    const without = onNewLine()
    typeText(without.view, '/csv')
    await flush()
    expect(labels()).not.toContain('CSV file as table')
  })

  it('date and time commands use the configured formats', async () => {
    fixDate()
    const { view, editor } = mount('Title\n\nDue\n', { slash: slash({ dateFormat: 'dddd D MMMM', timeFormat: 'h:mm A' }) })
    select(view, 'Due', { atEnd: true })
    await run(view, ' /today', 'Tab')
    expect(editor.getMarkdown()).toBe('Title\n\nDue Saturday 28 November\n')
    typeText(view, ', ')
    await run(view, '/tomorrow')
    typeText(view, ', ')
    await run(view, '/yesterday')
    typeText(view, ' at ')
    await run(view, '/time')
    typeText(view, '; ')
    await run(view, '/now')
    expect(editor.getMarkdown()).toBe(
      'Title\n\nDue Saturday 28 November, Sunday 29 November, Friday 27 November at 2:05 PM; Saturday 28 November 2:05 PM\n',
    )

    editor.setSlashOptions(slash({ dateFormat: 'YYYY-MM-DD' }))
    typeText(view, ' ')
    await run(view, '/today')
    expect(editor.getMarkdown()).toMatch(/; Saturday 28 November 2:05 PM 2026-11-28\n$/)
  })
})

describe('snippets', () => {
  it('insert multi-line Markdown with placeholders, caret at {cursor}', async () => {
    fixDate()
    const text = '## Meeting {date}\n\nWith: {cursor}\n\n- [ ] Agenda\n- [ ] Notes {time}'
    const { view, editor } = onNewLine({ slash: slash({ snippets: [{ trigger: 'meeting', text }] }) })
    typeText(view, '/meet')
    await flush()
    expect(labels()).toEqual(['Meeting'])
    key(view, { key: 'Enter' })
    typeText(view, 'Ann')
    expect(editor.getMarkdown()).toBe('Title\n\n## Meeting 28 Nov 2026\n\nWith: Ann\n\n- [ ] Agenda\n- [ ] Notes 14:05\n')
  })

  it('a checklist snippet after text starts on a new line; the caret defaults to the end', async () => {
    const { view, editor } = mount('Title\n\nShopping:\n', { slash: slash({ snippets: [{ trigger: 'shop', text: '- [ ] Milk\n- [ ] Eggs' }] }) })
    select(view, 'Shopping:', { atEnd: true })
    await run(view, ' /shop')
    typeText(view, '!')
    expect(editor.getMarkdown()).toBe('Title\n\nShopping:\n\n- [ ] Milk\n- [ ] Eggs!\n')
  })

  it('a one-line snippet goes into the current line, keeping its formatting', async () => {
    const { view, editor } = mount('Title\n\nThanks, regards\n', {
      slash: slash({ snippets: [{ trigger: 'sig', text: '**Ann** ({cursor})', description: 'Signature' }] }),
    })
    select(view, 'Thanks,', { atEnd: true })
    await run(view, ' /sig')
    typeText(view, 'x')
    expect(editor.getMarkdown()).toBe('Title\n\nThanks, **Ann** (x) regards\n')
  })

  it('a snippet replaces a built-in command with the same name', async () => {
    const { view, editor } = onNewLine({ slash: slash({ snippets: [{ trigger: 'today', text: 'TODAY!' }] }) })
    typeText(view, '/today')
    await flush()
    expect(labels()).toEqual(['TODAY!'])
    key(view, { key: 'Enter' })
    expect(editor.getMarkdown()).toBe('Title\n\nTODAY!\n')
  })
})

describe('date picker', () => {
  const picker = () => document.querySelector('.notter-date-picker')

  it('opens in place of "/date"; arrows move, Enter inserts', async () => {
    fixDate()
    const { view, editor } = mount('Title\n\nOn\n')
    select(view, 'On', { atEnd: true })
    await run(view, ' /date')
    expect(picker()).not.toBeNull()
    expect(editor.getMarkdown()).toBe('Title\n\nOn&#32;\n') // "/date" removed, the space kept
    expect(picker()!.querySelector('.notter-date-title')!.textContent).toBe('November 2026')
    expect(picker()!.querySelector('.is-today')!.textContent).toBe('28')
    expect(picker()!.querySelector('.notter-date-wd')!.textContent).toBe('M')

    key(view, { key: 'ArrowRight' })
    key(view, { key: 'ArrowDown' })
    expect(picker()!.querySelector('.notter-date-title')!.textContent).toBe('December 2026')
    key(view, { key: 'PageUp' })
    expect(picker()!.querySelector('.is-active')!.getAttribute('aria-label')).toBe('Friday, 6 November 2026')
    expect(key(view, { key: 'Enter' })).toBe(true)
    expect(picker()).toBeNull()
    expect(editor.getMarkdown()).toBe('Title\n\nOn 6 Nov 2026\n')
  })

  it('Escape closes it and removes nothing else; clicks pick', async () => {
    fixDate()
    const { view, editor } = mount('Title\n\nOn\n', { slash: slash({ weekStartsOn: 0 }) })
    select(view, 'On', { atEnd: true })
    await run(view, ' /date')
    expect(picker()!.querySelector('.notter-date-wd')!.textContent).toBe('S')
    expect(key(view, { key: 'Escape' })).toBe(true)
    expect(picker()).toBeNull()
    expect(editor.getMarkdown()).toBe('Title\n\nOn&#32;\n')

    await run(view, '/date')
    const day = picker()!.querySelector<HTMLElement>('[data-date="2026-12-1"]')!
    day.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    expect(picker()).toBeNull()
    expect(editor.getMarkdown()).toBe('Title\n\nOn 1 Dec 2026\n')

    typeText(view, ', ')
    await run(view, '/date')
    picker()!.querySelector<HTMLElement>('.notter-date-today')!.click()
    expect(editor.getMarkdown()).toBe('Title\n\nOn 1 Dec 2026, 28 Nov 2026\n')
  })

  it('closes when the caret moves away', async () => {
    const { view } = mount('Title\n\nOn\n')
    select(view, 'On', { atEnd: true })
    await run(view, ' /date')
    expect(picker()).not.toBeNull()
    select(view, 'Title', { collapse: true })
    expect(picker()).toBeNull()
  })
})
