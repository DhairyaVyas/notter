// Reminders (⏰) and countdowns (⏳): the scanner (same rules as the Rust
// core), the chips drawn with decorations (the Markdown never changes),
// changing one with a click, and the /remind and /countdown commands (jsdom).

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import type { EditorView } from '@tiptap/pm/view'
import { formatDate } from './dateformat'
import { markdownRoundTrip as rt, type EditorOptions } from './index'
import { BREAK } from './linkscan'
import {
  countdownDay,
  countdownLabel,
  countdownLeft,
  countdownText,
  nextTime,
  nextTimeAfter,
  parseRepeat,
  reminderLabel,
  reminderText,
  repeatShort,
  repeatText,
  scanWhen,
  shortTimeFormat,
  sinceLabel,
} from './reminders'
import { typedTime } from './slash-ui'
import { flush, key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(() => {
  unmountAll()
  vi.useRealTimers()
})

/** Saturday 28 November 2026, 14:05. */
const NOW = new Date(2026, 10, 28, 14, 5)
const fixDate = (at = NOW, more: ('setInterval' | 'clearInterval')[] = []) => {
  vi.useFakeTimers({ toFake: ['Date', ...more] })
  vi.setSystemTime(at)
}

const found = (text: string) =>
  scanWhen(text).map((m) => `${m.kind} ${formatDate(m.date, 'YYYY-MM-DD HH:mm')}${m.timed ? '' : ' (no time)'} "${text.slice(m.from, m.to)}"`)

const chips = () => [...document.querySelectorAll<HTMLElement>('.notter-editor .notter-when')]
const chipTexts = () => chips().map((c) => c.textContent)
const picker = () => document.querySelector<HTMLElement>('.notter-date-picker')
const click = (el: Element | null) => {
  if (!el) throw new Error('nothing to click')
  el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }))
  el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }))
}

describe('scanning text', () => {
  it('finds reminders and countdowns like the core does', () => {
    expect(found('Call the dentist ⏰ 2026-12-01 09:00 please')).toEqual(['reminder 2026-12-01 09:00 "⏰ 2026-12-01 09:00"'])
    expect(found('⏳ 2026-12-25')).toEqual(['countdown 2026-12-25 00:00 (no time) "⏳ 2026-12-25"'])
    expect(found('⏰2026-12-01 9:05')).toEqual(['reminder 2026-12-01 09:05 "⏰2026-12-01 9:05"'])
    expect(found('⏰\uFE0F 2026-12-01 18:30')).toEqual(['reminder 2026-12-01 18:30 "⏰\uFE0F 2026-12-01 18:30"'])
    expect(found('Bins ⏰ 2026-12-01')).toEqual(['reminder 2026-12-01 09:00 (no time) "⏰ 2026-12-01"'])
    // Countdowns read a time like reminders.
    expect(found('⏳ 2026-12-25 18:00')).toEqual(['countdown 2026-12-25 18:00 "⏳ 2026-12-25 18:00"'])
    expect(found('⏳2026-12-25 9:60')).toEqual(['countdown 2026-12-25 00:00 (no time) "⏳2026-12-25"'])
    expect(found('(⏰ 2026-12-01 09:00), then ⏳ 2027-01-01.')).toEqual([
      'reminder 2026-12-01 09:00 "⏰ 2026-12-01 09:00"',
      'countdown 2027-01-01 00:00 (no time) "⏳ 2027-01-01"',
    ])
  })

  it('reads repeat rules and counters like the core does', () => {
    expect(found('Stretch ⏰ 2026-12-01 08:00 🔁 every day, ok')).toEqual(['reminder 2026-12-01 08:00 "⏰ 2026-12-01 08:00 🔁 every day"'])
    expect(scanWhen('⏰ 2026-12-01🔁\uFE0F every 2 weeks')[0].repeat).toEqual({ n: 2, unit: 'week' })
    expect(found('⏰ 2026-12-01 09:00 🔁 sometimes')).toEqual(['reminder 2026-12-01 09:00 "⏰ 2026-12-01 09:00"'])
    expect(scanWhen('⏳ 2026-12-25 🔁 every year')[0].repeat).toBeUndefined()
    expect(found('Sober ⏱ 2026-01-01 08:00')).toEqual(['since 2026-01-01 00:00 (no time) "⏱ 2026-01-01"'])
    const rule = (s: string) => {
      const r = parseRepeat(s)
      return r && `${repeatText(r.rule)} (${repeatShort(r.rule)}) "${s.slice(0, r.len)}"`
    }
    expect(rule('every week')).toBe('every week (weekly) "every week"')
    expect(rule('Every Day, then')).toBe('every day (daily) "Every Day"')
    expect(rule('every weekdays')).toBe('every weekday (weekdays) "every weekdays"')
    expect(rule('every  3\tmonths.')).toBe('every 3 months (every 3 months) "every  3\tmonths"')
    expect(rule('every 1 year')).toBe('every year (yearly) "every 1 year"')
    for (const bad of ['every', 'everyday', 'every fortnight', 'every 0 days', 'every 1000 days', 'every 2', 'every weeks2', 'every dayss', 'each week'])
      expect(rule(bad)).toBeNull()
  })

  it('works out the next time like the core does', () => {
    const first = new Date(2026, 0, 31, 9, 0)
    const fmt = (d: Date) => formatDate(d, 'ddd YYYY-MM-DD HH:mm')
    const monthly = { n: 1, unit: 'month' as const }
    expect(fmt(nextTime(monthly, first, new Date(2026, 1, 1)))).toBe('Sat 2026-02-28 09:00')
    expect(fmt(nextTime(monthly, first, new Date(2026, 2, 29)))).toBe('Tue 2026-03-31 09:00')
    expect(fmt(nextTime({ n: 2, unit: 'week' }, first, new Date(2026, 2, 1)))).toBe('Sat 2026-03-14 09:00')
    expect(fmt(nextTime('weekdays', first, new Date(2026, 0, 1)))).toBe('Mon 2026-02-02 09:00')
    expect(fmt(nextTime({ n: 1, unit: 'year' }, first, new Date(2027, 11, 1)))).toBe('Mon 2028-01-31 09:00')
    expect(fmt(nextTime({ n: 1, unit: 'day' }, first, new Date(2126, 0, 1, 9, 0)))).toBe('Tue 2126-01-01 09:00')
    expect(fmt(nextTime({ n: 1, unit: 'day' }, first, new Date(2025, 0, 1)))).toBe('Sat 2026-01-31 09:00')
    expect(fmt(nextTimeAfter({ n: 1, unit: 'day' }, first, new Date(2026, 1, 3, 9, 0, 40)))).toBe('Wed 2026-02-04 09:00')
    // Days since.
    expect(sinceLabel(new Date(2026, 0, 1), NOW)).toBe('since 1 Jan · 331 days')
    expect(sinceLabel(new Date(2026, 10, 27), NOW)).toBe('since 27 Nov · 1 day')
    expect(sinceLabel(new Date(2026, 10, 28), NOW)).toBe('since 28 Nov · today')
    expect(sinceLabel(new Date(2026, 11, 25), NOW)).toBe('from 25 Dec · in 27 days')
    expect(sinceLabel(new Date(2025, 10, 28), NOW)).toBe('since 28 Nov 2025 · 365 days')
    expect(reminderText(new Date(2026, 11, 1, 8, 0), 'every day')).toBe('⏰ 2026-12-01 08:00 🔁 every day')
    expect(reminderText(new Date(2026, 11, 1), 'every week', false)).toBe('⏰ 2026-12-01 🔁 every week')
  })

  it('knows what is not one', () => {
    for (const t of ['⏰ 2026-02-30 09:00', '⏰ 2026-13-01', '⏰ 26-12-01', '⏰ 2026-12-1', '⏰ 2026/12/01', '⏰ 2026-12-011', '⏰ tomorrow', '⌚ 2026-12-01'])
      expect(found(t)).toEqual([])
    // A time that isn't one: the date alone counts (9:00).
    for (const t of ['⏰ 2026-12-01 24:00', '⏰ 2026-12-01 9:60', '⏰ 2026-12-01 9am', '⏰ 2026-12-01 09:00:30', '⏰ 2026-12-01 09:000'])
      expect(found(t)).toEqual(['reminder 2026-12-01 09:00 (no time) "⏰ 2026-12-01"'])
    // Inline code and link text arrive as BREAK characters.
    expect(found(`${BREAK.repeat(20)} ⏰${BREAK}2026-12-01`)).toEqual([])
    expect(found('⏰ 2028-02-29 23:59')).toEqual(['reminder 2028-02-29 23:59 "⏰ 2028-02-29 23:59"'])
  })

  it('writes and labels them', () => {
    expect(reminderText(new Date(2026, 11, 1, 9, 5))).toBe('⏰ 2026-12-01 09:05')
    expect(reminderLabel(new Date(2026, 11, 1, 9, 0), NOW)).toBe('Tue 1 Dec, 9:00')
    expect(reminderLabel(new Date(2027, 0, 4, 17, 30), NOW)).toBe('Mon 4 Jan 2027, 17:30')
    expect(reminderLabel(new Date(2026, 11, 1, 21, 0), NOW, 'h:mm A')).toBe('Tue 1 Dec, 9:00 PM')
    expect(shortTimeFormat('HH:mm:ss')).toBe('H:mm')
    expect(countdownText(new Date(2026, 11, 25, 18, 0))).toBe('⏳ 2026-12-25 18:00')
    expect(countdownLabel(new Date(2026, 11, 25, 18, 0), true, NOW)).toBe('Fri 25 Dec, 18:00 · 27d 3h 55m 0s')
    expect(countdownLabel(new Date(2026, 11, 25, 18, 0), true, NOW, 'h:mm A')).toBe('Fri 25 Dec, 6:00 PM · 27d 3h 55m 0s')
    expect(countdownLabel(new Date(2026, 11, 25), false, NOW)).toBe('Fri 25 Dec · 26d 9h 55m 0s')
    expect(countdownDay(new Date(2027, 5, 1), false, NOW)).toBe('Tue 1 Jun 2027')
    // Time left, ticking, then how long ago.
    const after = (ms: number) => countdownLeft(new Date(NOW.getTime() + ms), NOW)
    expect(after((4 * 3600 + 5) * 1000)).toBe('4h 0m 5s')
    expect(after(61_000)).toBe('1m 1s')
    expect(after(42_000)).toBe('42s')
    expect(after(500)).toBe('1s')
    expect(after(0)).toBe('now')
    expect(after(-59_000)).toBe('now')
    expect(after(-12 * 60_000)).toBe('12 min ago')
    expect(after(-5 * 3600_000)).toBe('5 h ago')
    expect(countdownLeft(new Date(2026, 10, 27, 20, 0), NOW)).toBe('18 h ago')
    expect(countdownLeft(new Date(2026, 10, 27), NOW)).toBe('yesterday')
    expect(countdownLeft(new Date(2026, 10, 25), NOW)).toBe('3 days ago')
  })

  it('reads typed times', () => {
    expect(typedTime('9')).toEqual([9, 0])
    expect(typedTime('17')).toEqual([17, 0])
    expect(typedTime('93')).toEqual([9, 30])
    expect(typedTime('930')).toEqual([9, 30])
    expect(typedTime('173')).toEqual([17, 30])
    expect(typedTime('1745')).toEqual([17, 45])
    expect(typedTime('2460')).toBeNull()
    expect(typedTime('')).toBeNull()
  })
})

describe('Markdown round trip', () => {
  it('keeps reminders and countdowns exactly as written', () => {
    for (const md of [
      'Call the dentist ⏰ 2026-12-01 09:00\n',
      '- [ ] Pay rent ⏰ 2026-12-01 9:00\n- [x] Done ⏰ 2026-11-01\n',
      '# Trip ⏳ 2026-12-25\n',
      'Flight ⏳ 2026-12-25 18:00 home\n',
      '| Task | When |\n| --- | --- |\n| Bins | ⏰ 2026-12-01 07:00 |\n',
    ]) {
      expect(rt(md)).toBe(md)
    }
  })
})

describe('chips', () => {
  const NOTE =
    '# Errands\n\nCall the dentist ⏰ 2026-12-01 09:00\n\nLate ⏰ 2026-11-28 09:00\n\n- [x] Paid ⏰ 2026-11-20 10:00\n\nHoliday ⏳ 2026-12-25 and ⏳ 2026-11-20\n\n`⏰ 2026-12-01 08:00` is code\n'

  it('show reminders and countdowns readably, without changing the note', () => {
    fixDate()
    const { editor, view } = mount(NOTE)
    // The caret starts in the title, away from all of them.
    expect(view.state.selection.from).toBe(1)
    expect(chipTexts()).toEqual([
      '⏰ Tue 1 Dec, 9:00',
      '⏰ Sat 28 Nov, 9:00',
      '⏰ Fri 20 Nov, 10:00',
      '⏳ Fri 25 Dec · 26d 9h 55m 0s',
      '⏳ Fri 20 Nov · 8 days ago',
    ])
    expect(chips().map((c) => c.className.replace(/notter-when-?|ProseMirror-widget/g, '').replace(/\s+/g, ' ').trim())).toEqual([
      'reminder',
      'reminder is-overdue',
      'reminder is-done',
      'countdown',
      'countdown is-past',
    ])
    expect(chips()[0].title).toBe('Reminder: Tuesday 1 December 2026 at 9:00 · click to change')
    // The text is still there (hidden), and saved as it was.
    expect(document.querySelectorAll('.notter-when-raw:not(.is-editing)')).toHaveLength(5)
    expect(editor.getMarkdown()).toBe(NOTE)
  })

  it('show the text instead while the caret is next to it', () => {
    fixDate()
    const { view } = mount(NOTE)
    select(view, '2026-12-01 09:00', { atEnd: true })
    expect(chips()).toHaveLength(4)
    const editing = [...document.querySelectorAll('.notter-when-raw.is-editing')].map((e) => e.textContent)
    expect(editing).toEqual(['⏰ 2026-12-01 09:00'])
    // One character away also counts (arrowing in reveals it first).
    select(view, 'Late', { collapse: true })
    select(view, 'Call the dentist ', { atEnd: true })
    expect(document.querySelectorAll('.notter-when-raw.is-editing')).toHaveLength(1)
    select(view, 'Errands', { collapse: true })
    expect(chips()).toHaveLength(5)
  })

  it('follow typing and ticking', () => {
    fixDate()
    const { view, tiptap } = mount('- [ ] Bins\n')
    select(view, 'Bins', { atEnd: true })
    typeText(view, ' ⏰ 2026-12-02 7:30')
    select(view, 'Bins', { collapse: true }) // move away (two characters)
    expect(chipTexts()).toEqual(['⏰ Wed 2 Dec, 7:30'])
    expect(chips()[0].classList.contains('is-done')).toBe(false)
    // Tick the box.
    tiptap.chain().command(({ tr }) => {
      tr.doc.descendants((node, pos) => {
        if (node.type.name === 'taskItem') tr.setNodeMarkup(pos, undefined, { ...node.attrs, checked: true })
      })
      return true
    }).run()
    expect(chips()[0].classList.contains('is-done')).toBe(true)
  })

  it('turn overdue when the time comes, without an edit', () => {
    fixDate(new Date(2026, 11, 1, 8, 59, 50), ['setInterval', 'clearInterval'])
    const { onChange } = mount('Dentist ⏰ 2026-12-01 09:00\n')
    expect(chips()[0].classList.contains('is-overdue')).toBe(false)
    vi.advanceTimersByTime(11_000)
    expect(chips()[0].classList.contains('is-overdue')).toBe(true)
    expect(onChange).not.toHaveBeenCalled()
  })

  it('count down every second, then say how long ago', () => {
    fixDate(new Date(2026, 11, 1, 8, 59, 50), ['setInterval', 'clearInterval'])
    const { onChange } = mount('Launch ⏳ 2026-12-01 09:00\n\nTrip ⏳ 2026-12-03\n')
    const classes = () => chips().map((c) => c.className.replace(/notter-when-?|ProseMirror-widget/g, '').replace(/\s+/g, ' ').trim())
    expect(chipTexts()).toEqual(['⏳ Tue 1 Dec, 9:00 · 10s', '⏳ Thu 3 Dec · 1d 15h 0m 10s'])
    // Under a day to go: bold.
    expect(classes()).toEqual(['countdown is-soon', 'countdown'])
    expect(chips()[0].title).toBe('Countdown to Tuesday 1 December 2026 at 9:00 · click to change')
    const first = chips()[0]
    vi.advanceTimersByTime(3000)
    expect(chipTexts()[0]).toBe('⏳ Tue 1 Dec, 9:00 · 7s')
    // Only the time left changed (the chip wasn't drawn again).
    expect(chips()[0]).toBe(first)
    vi.advanceTimersByTime(8000)
    expect(chipTexts()[0]).toBe('⏳ Tue 1 Dec, 9:00 · now')
    expect(classes()[0]).toBe('countdown is-past')
    vi.advanceTimersByTime(12 * 60_000)
    expect(chipTexts()[0]).toBe('⏳ Tue 1 Dec, 9:00 · 12 min ago')
    // The other one gets under a day.
    vi.setSystemTime(new Date(2026, 11, 2, 0, 0, 5))
    vi.advanceTimersByTime(1000)
    expect(chipTexts()[1]).toBe('⏳ Thu 3 Dec · 23h 59m 54s')
    expect(classes()[1]).toBe('countdown is-soon')
    expect(onChange).not.toHaveBeenCalled()
  })

  it('open the picker on a click and change the text in place', async () => {
    fixDate()
    const onReminderSet = vi.fn()
    const { editor, onChange } = mount('Call the dentist ⏰ 2026-12-01 09:00 soon\n', { onReminderSet })
    click(chips()[0])
    expect(picker()).not.toBeNull()
    expect(picker()!.querySelector('.notter-date-title')!.textContent).toBe('December 2026')
    expect(picker()!.querySelector('.notter-date-day.is-active')!.textContent).toBe('1')
    expect(picker()!.querySelector('.notter-date-time-value')!.textContent).toBe('9:00')
    // A day is selected (not picked yet), then a time, then Set.
    click(picker()!.querySelector('[data-date="2026-12-3"]'))
    expect(picker()).not.toBeNull()
    click(picker()!.querySelector('[data-time="18:00"]'))
    click(picker()!.querySelector('.notter-date-step[aria-label="15 minutes later"]'))
    expect(picker()!.querySelector('.notter-date-time-value')!.textContent).toBe('18:15')
    click(picker()!.querySelector('.notter-date-set'))
    expect(picker()).toBeNull()
    expect(editor.getMarkdown()).toBe('Call the dentist ⏰ 2026-12-03 18:15 soon\n')
    expect(onChange).toHaveBeenCalled()
    expect(onReminderSet).toHaveBeenCalledTimes(1)
    expect(chipTexts()).toEqual(['⏰ Thu 3 Dec, 18:15'])
  })

  it('can be removed from the picker, and countdowns changed like reminders', () => {
    fixDate()
    const { editor } = mount('Bins ⏰ 2026-12-01 07:00 today\n\nTrip ⏳ 2026-12-25\n')
    click(chips()[0])
    click(picker()!.querySelector('.notter-date-remove'))
    expect(editor.getMarkdown()).toBe('Bins today\n\nTrip ⏳ 2026-12-25\n')
    click(chips()[0])
    // Written without a time: it counts to the start of the day.
    expect(picker()!.querySelector('.notter-date-time-value')!.textContent).toBe('0:00')
    click(picker()!.querySelector('[data-date="2026-12-24"]'))
    expect(picker()).not.toBeNull()
    click(picker()!.querySelector('[data-time="18:00"]'))
    click(picker()!.querySelector('.notter-date-set'))
    expect(picker()).toBeNull()
    expect(editor.getMarkdown()).toBe('Bins today\n\nTrip ⏳ 2026-12-24 18:00\n')
    expect(chipTexts()).toEqual(['⏳ Thu 24 Dec, 18:00 · 26d 3h 55m 0s'])
  })

  it('close the picker on Escape, a click elsewhere or an edit', async () => {
    fixDate()
    const { view, editor } = mount('Dentist ⏰ 2026-12-01 09:00\n')
    click(chips()[0])
    // Keys work although the editor has no focus.
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
    await new Promise((r) => setTimeout(r, 0))
    click(chips()[0])
    await new Promise((r) => setTimeout(r, 0))
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
    expect(picker()).toBeNull()
    click(chips()[0])
    await new Promise((r) => setTimeout(r, 0))
    click(document.body)
    expect(picker()).toBeNull()
    click(chips()[0])
    view.dispatch(view.state.tr.insertText('x', 1))
    expect(picker()).toBeNull()
    expect(editor.getMarkdown()).toBe('xDentist ⏰ 2026-12-01 09:00\n')
  })

  it('show repeating reminders at their next time, and counters', () => {
    fixDate()
    const { editor } = mount('Stretch ⏰ 2026-11-01 08:00 🔁 every day\n\n- [ ] Rent ⏰ 2026-11-05 10:00 🔁 every month\n\nSober ⏱ 2026-01-01\n')
    expect(chipTexts()).toEqual(['⏰ Sun 29 Nov, 8:00 🔁 daily', '⏰ Thu 5 Nov, 10:00 🔁 monthly', '⏱ since 1 Jan · 331 days'])
    // The to-do is overdue until ticked; the plain one never is.
    expect(chips().map((c) => c.className.includes('is-overdue'))).toEqual([false, true, false])
    expect(chips()[0].title).toBe('Next reminder: Sunday 29 November 2026 at 8:00 · repeats every day · click to change')
    expect(editor.getMarkdown()).toBe('Stretch ⏰ 2026-11-01 08:00 🔁 every day\n\n- [ ] Rent ⏰ 2026-11-05 10:00 🔁 every month\n\nSober ⏱ 2026-01-01\n')
  })

  it('tick a repeating to-do over to its next time (one undo step)', () => {
    fixDate()
    const { editor, tiptap, view } = mount('- [ ] Rent ⏰ 2026-11-05 10:00 🔁 every month\n- [ ] Bins ⏰ 2026-12-01 🔁 every week\n- [ ] Once ⏰ 2026-11-20 09:00\n')
    const tick = (index: number) =>
      tiptap.chain().command(({ tr }) => {
        let i = 0
        tr.doc.descendants((node, pos) => {
          if (node.type.name === 'taskItem' && i++ === index) tr.setNodeMarkup(pos, undefined, { ...node.attrs, checked: true })
        })
        return true
      }).run()
    // Overdue: to the first time after now (28 Nov, 14:05).
    const start = editor.getMarkdown()
    tick(0)
    expect(editor.getMarkdown()).toBe('- [ ] Rent ⏰ 2026-12-05 10:00 🔁 every month\n- [ ] Bins ⏰ 2026-12-01 🔁 every week\n- [ ] Once ⏰ 2026-11-20 09:00\n')
    // One undo brings back the date and the box as they were.
    tiptap.commands.undo()
    expect(editor.getMarkdown()).toBe(start)
    tick(0)
    // Still to come (ticked early): the time after it; no time written stays so.
    tick(1)
    expect(editor.getMarkdown()).toBe('- [ ] Rent ⏰ 2026-12-05 10:00 🔁 every month\n- [ ] Bins ⏰ 2026-12-08 🔁 every week\n- [ ] Once ⏰ 2026-11-20 09:00\n')
    // Not repeating: ticked as usual.
    tick(2)
    expect(editor.getMarkdown()).toBe('- [ ] Rent ⏰ 2026-12-05 10:00 🔁 every month\n- [ ] Bins ⏰ 2026-12-08 🔁 every week\n- [x] Once ⏰ 2026-11-20 09:00\n')
    expect(view.state.doc.textContent).toContain('2026-12-08')
  })

  it('pick a repeat rule in the picker', () => {
    fixDate()
    const { editor } = mount('Stretch ⏰ 2026-12-01 08:00 🔁 every 2 weeks\n')
    click(chips()[0])
    const active = () => [...picker()!.querySelectorAll('[data-repeat].is-active')].map((b) => b.textContent)
    // A rule written by hand is a choice of its own.
    expect(active()).toEqual(['Every 2 weeks'])
    click(picker()!.querySelector('[data-repeat="every weekday"]'))
    expect(active()).toEqual(['Weekdays'])
    click(picker()!.querySelector('.notter-date-set'))
    expect(editor.getMarkdown()).toBe('Stretch ⏰ 2026-12-01 08:00 🔁 every weekday\n')
    click(chips()[0])
    click(picker()!.querySelector('[data-repeat=""]'))
    click(picker()!.querySelector('.notter-date-set'))
    expect(editor.getMarkdown()).toBe('Stretch ⏰ 2026-12-01 08:00\n')
  })

  it("don't open the picker in a read-only note", () => {
    fixDate()
    const { editor } = mount('Dentist ⏰ 2026-12-01 09:00\n')
    editor.setEditable(false)
    click(chips()[0])
    expect(picker()).toBeNull()
  })
})

describe('/remind and /countdown', () => {
  /** A note "Title" with the caret on a new empty line below it. */
  function onNewLine(extra: Partial<EditorOptions> = {}) {
    const m = mount('Title\n', extra)
    select(m.view, 'Title', { atEnd: true })
    key(m.view, { key: 'Enter' })
    return m
  }

  async function slash(view: EditorView, typed: string) {
    typeText(view, typed)
    await flush()
    expect(document.querySelector('.notter-slash-menu')).not.toBeNull()
    expect(key(view, { key: 'Enter' })).toBe(true)
    await flush()
  }

  it('/remind picks a day and a time (typed) and inserts the reminder', async () => {
    fixDate()
    const onReminderSet = vi.fn()
    const { view, editor } = onNewLine({ onReminderSet })
    await slash(view, '/remind')
    expect(picker()).not.toBeNull()
    expect(picker()!.getAttribute('aria-label')).toBe('Remind me on')
    // Today, at the next full hour.
    expect(picker()!.querySelector('.notter-date-day.is-active')!.textContent).toBe('28')
    expect(picker()!.querySelector('.notter-date-time-value')!.textContent).toBe('15:00')
    key(view, { key: 'ArrowRight' }) // tomorrow
    for (const d of '1730') key(view, { key: d })
    expect(picker()!.querySelector('.notter-date-time-value')!.textContent).toBe('17:30')
    key(view, { key: 'Enter' })
    expect(picker()).toBeNull()
    expect(editor.getMarkdown()).toBe('Title\n\n⏰ 2026-11-29 17:30\n')
    expect(onReminderSet).toHaveBeenCalledTimes(1)
  })

  it('/reminder and /alarm work too, after text on the line', async () => {
    fixDate()
    const { view, editor } = mount('Call the dentist\n')
    select(view, 'dentist', { atEnd: true })
    await slash(view, ' /alarm')
    click(picker()!.querySelector('[data-date="2026-12-1"]'))
    click(picker()!.querySelector('[data-time="9:00"], [data-time="09:00"]'))
    click(picker()!.querySelector('.notter-date-set'))
    expect(editor.getMarkdown()).toBe('Call the dentist ⏰ 2026-12-01 09:00\n')
    select(view, 'Call', { collapse: true })
    await slash(view, '/reminder')
    expect(picker()).not.toBeNull()
    key(view, { key: 'Escape' })
    expect(picker()).toBeNull()
    expect(editor.getMarkdown()).toBe('Call the dentist ⏰ 2026-12-01 09:00\n')
  })

  it('/countdown picks a day and a time, like /remind', async () => {
    fixDate()
    const onReminderSet = vi.fn()
    const { view, editor } = onNewLine({ onReminderSet })
    typeText(view, 'Holiday ')
    await slash(view, '/countdown')
    expect(picker()!.getAttribute('aria-label')).toBe('Count down to')
    expect(picker()!.querySelector('.notter-date-time-value')!.textContent).toBe('15:00')
    click(picker()!.querySelector('.notter-date-nav[aria-label="Next month"]'))
    click(picker()!.querySelector('[data-date="2026-12-25"]'))
    click(picker()!.querySelector('[data-time="18:00"]'))
    click(picker()!.querySelector('.notter-date-set'))
    expect(editor.getMarkdown()).toBe('Title\n\nHoliday ⏳ 2026-12-25 18:00\n')
    // It notifies at zero, so (on a phone) the notification permission is asked for.
    expect(onReminderSet).toHaveBeenCalledTimes(1)
  })

  it('/since picks a day with one click', async () => {
    fixDate()
    const onReminderSet = vi.fn()
    const { view, editor } = onNewLine({ onReminderSet })
    typeText(view, 'No sugar ')
    await slash(view, '/since')
    expect(picker()!.getAttribute('aria-label')).toBe('Count the days since')
    expect(picker()!.querySelector('.notter-date-time')).toBeNull()
    expect(picker()!.querySelector('[data-repeat]')).toBeNull()
    click(picker()!.querySelector('[data-date="2026-11-1"]'))
    expect(editor.getMarkdown()).toBe('Title\n\nNo sugar ⏱ 2026-11-01\n')
    expect(onReminderSet).not.toHaveBeenCalled()
  })

  it('adds spaces between the reminder and the words around it', async () => {
    fixDate()
    const { view, editor } = mount('Pay rent\n')
    select(view, 'Pay', { atEnd: true })
    // Run by name (the command list), with text right before and after the caret.
    editor.runSlash('remind')
    key(view, { key: 'Enter' })
    expect(editor.getMarkdown()).toBe('Pay ⏰ 2026-11-28 15:00 rent\n')
  })
})

describe('repeating to-dos are only moved on when ticked', () => {
  const PAY = '- [x] Pay ⏰ 2026-12-01 10:00 🔁 every month'

  it('not when a ticked one is moved on the board before an unticked one', async () => {
    fixDate()
    const { moveCard } = await import('../board')
    const { editor } = mount(`# T\n\n## A\n\n${PAY}\n- [ ] Other\n\n## B\n\n- [ ] Foo\n`)
    editor.replaceMarkdown(moveCard(editor.getMarkdown(), { column: 0, card: 0 }, { column: 1, card: 0 }))
    expect(editor.getMarkdown()).toContain(`## B\n\n${PAY}\n- [ ] Foo`)
  })

  it('not when a ticked one is pasted before an unticked one', () => {
    fixDate()
    const { editor, view } = mount('- [ ] Foo\n- [ ] Bar\n')
    const src = mount(`${PAY}\n`)
    const item = src.view.state.doc.firstChild!.firstChild!
    let bar = -1
    view.state.doc.descendants((n, p) => {
      if (n.type.name === 'taskItem' && n.textContent === 'Bar') bar = p
    })
    view.dispatch(view.state.tr.insert(bar, view.state.schema.nodeFromJSON(item.toJSON())))
    expect(editor.getMarkdown()).toBe(`- [ ] Foo\n${PAY}\n- [ ] Bar\n`)
  })

  it('not when undo ticks it again', () => {
    fixDate()
    const { editor, view, tiptap } = mount(`${PAY}\n`)
    let pos = -1
    view.state.doc.descendants((n, p) => {
      if (n.type.name === 'taskItem') pos = p
    })
    view.dispatch(view.state.tr.setNodeMarkup(pos, undefined, { checked: false }))
    expect(editor.getMarkdown()).toBe('- [ ] Pay ⏰ 2026-12-01 10:00 🔁 every month\n')
    tiptap.commands.undo()
    expect(editor.getMarkdown()).toBe(`${PAY}\n`)
  })
})

describe('replaceMarkdown (the board view)', () => {
  it('changes only what differs, as one undo step, and a ticked repeating to-do moves on', () => {
    fixDate()
    const { editor, onChange, tiptap } = mount('# Plan\n\n## To do\n\n- [ ] Rent ⏰ 2026-11-05 10:00 🔁 every month\n\n## Done\n')
    editor.replaceMarkdown('# Plan\n\n## To do\n- [x] Rent ⏰ 2026-11-05 10:00 🔁 every month\n\n## Done\n')
    expect(editor.getMarkdown()).toBe('# Plan\n\n## To do\n\n- [ ] Rent ⏰ 2026-12-05 10:00 🔁 every month\n\n## Done\n')
    expect(onChange).toHaveBeenCalled()
    editor.replaceMarkdown('# Plan\n\n## To do\n\n## Done\n- [ ] Rent ⏰ 2026-12-05 10:00 🔁 every month\n')
    expect(editor.getMarkdown()).toBe('# Plan\n\n## To do\n\n## Done\n\n- [ ] Rent ⏰ 2026-12-05 10:00 🔁 every month\n')
    tiptap.commands.undo()
    expect(editor.getMarkdown()).toBe('# Plan\n\n## To do\n\n- [ ] Rent ⏰ 2026-11-05 10:00 🔁 every month\n\n## Done\n')
  })
})
