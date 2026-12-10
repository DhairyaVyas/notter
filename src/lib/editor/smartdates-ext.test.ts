// Smart dates in the editor (jsdom): which dates get the underline, the menu
// a click opens, and turning a date into a pill with the picker.

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import type { EditorView } from '@tiptap/pm/view'
import { mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(() => {
  unmountAll()
  vi.useRealTimers()
  document.querySelectorAll('.notter-popup').forEach((p) => p.remove())
})

/** Wednesday 9 December 2026, 14:05. */
const fixDate = () => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date(2026, 11, 9, 14, 5))
}

const underlined = () => [...document.querySelectorAll('.notter-editor .notter-smartdate')].map((e) => e.textContent)
const menu = () => document.querySelector<HTMLElement>('.notter-smartdate-menu')
const picker = () => document.querySelector<HTMLElement>('.notter-date-picker')
const click = (el: Element | null) => {
  if (!el) throw new Error('nothing to click')
  el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }))
  el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }))
}

/** A click on the underlined date containing `text`, as ProseMirror reports it. */
function clickDate(view: EditorView, text: string) {
  select(view, text, { collapse: true })
  const pos = view.state.selection.from + 1
  const span = [...document.querySelectorAll('.notter-smartdate')].find((e) => e.textContent!.includes(text))!
  const event = { target: span } as unknown as MouseEvent
  view.someProp('handleClick', (f) => f(view, pos, event))
}

describe('smart dates', () => {
  it('underline dates written in words or numbers, not in code, links, pills or the title', () => {
    fixDate()
    mount('# Plans for 25 Dec\n\nDentist 25 Dec 5pm, then `26 Dec` and [[27 Dec]] and [x](https://a.b) ⏰ 2026-12-28 9:00\n\n- [ ] Call next Friday\n')
    expect(underlined()).toEqual(['25 Dec 5pm', 'next Friday'])
  })

  it('follow typing', () => {
    fixDate()
    const { view } = mount('Title\n\nLunch\n')
    select(view, 'Lunch', { atEnd: true })
    typeText(view, ' tomorrow at 1pm')
    expect(underlined()).toEqual(['tomorrow at 1pm'])
  })

  it('turn into a reminder at the date and time written', () => {
    fixDate()
    const onReminderSet = vi.fn()
    const { view, editor } = mount('Title\n\nDentist 25 Dec 5pm, bring the card\n', { onReminderSet })
    clickDate(view, '25 Dec')
    expect(menu()!.querySelector('.notter-smartdate-head')!.textContent).toBe('Fri 25 Dec, 17:00')
    click(menu()!.querySelector('[data-kind="reminder"]'))
    expect(menu()).toBeNull()
    expect(picker()!.getAttribute('aria-label')).toBe('Remind me on')
    expect(picker()!.querySelector('.notter-date-day.is-active')!.textContent).toBe('25')
    expect(picker()!.querySelector('.notter-date-time-value')!.textContent).toBe('17:00')
    click(picker()!.querySelector('.notter-date-set'))
    expect(editor.getMarkdown()).toBe('Title\n\nDentist ⏰ 2026-12-25 17:00, bring the card\n')
    expect(onReminderSet).toHaveBeenCalledTimes(1)
  })

  it('turn into a countdown or a "days since" counter', () => {
    fixDate()
    const { view, editor } = mount('Title\n\nTrip next Friday\n\nSober since 3 Dec\n')
    clickDate(view, 'next Friday')
    click(menu()!.querySelector('[data-kind="countdown"]'))
    // No time written: to the start of the day.
    expect(picker()!.querySelector('.notter-date-time-value')!.textContent).toBe('0:00')
    click(picker()!.querySelector('.notter-date-set'))
    expect(editor.getMarkdown()).toBe('Title\n\nTrip ⏳ 2026-12-11 00:00\n\nSober since 3 Dec\n')
    clickDate(view, '3 Dec')
    click(menu()!.querySelector('[data-kind="since"]'))
    // Counters are by the day: one click on the day picks.
    click(picker()!.querySelector('[data-date="2026-12-3"]'))
    expect(editor.getMarkdown()).toBe('Title\n\nTrip ⏳ 2026-12-11 00:00\n\nSober since ⏱ 2026-12-03\n')
  })

  it('close the menu on Escape or an edit, and can be turned off', () => {
    fixDate()
    const { view, editor } = mount('Title\n\nCall 25 Dec\n')
    clickDate(view, '25 Dec')
    expect(menu()).not.toBeNull()
    view.someProp('handleKeyDown', (f) => f(view, new KeyboardEvent('keydown', { key: 'Escape' })))
    expect(menu()).toBeNull()
    clickDate(view, '25 Dec')
    // An edit elsewhere (the caret stays on the date).
    view.dispatch(view.state.tr.insertText('!', 1))
    expect(menu()).toBeNull()
    editor.setSlashOptions({ dateFormat: 'D MMM YYYY', timeFormat: 'HH:mm', snippets: [], weekStartsOn: 1, smartDates: false })
    expect(underlined()).toEqual([])
    editor.setSlashOptions({ dateFormat: 'D MMM YYYY', timeFormat: 'HH:mm', snippets: [], weekStartsOn: 1, smartDates: true })
    expect(underlined()).toEqual(['25 Dec'])
  })

  it('read 03/04 as the date format writes dates', () => {
    fixDate()
    const { view, editor } = mount('Title\n\nVisit 03/04/2027\n', { slash: { dateFormat: 'MM/DD/YYYY', timeFormat: 'HH:mm', snippets: [], weekStartsOn: 0 } })
    clickDate(view, '03/04')
    click(menu()!.querySelector('[data-kind="since"]'))
    expect(picker()!.querySelector('.notter-date-title')!.textContent).toBe('March 2027')
    click(picker()!.querySelector('[data-date="2027-3-4"]'))
    expect(editor.getMarkdown()).toBe('Title\n\nVisit ⏱ 2027-03-04\n')
  })
})
