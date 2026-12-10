// Finding reminders (⏰ 2026-12-01 09:00), countdowns (⏳ 2026-12-25 18:00) and
// "days since" counters (⏱ 2026-01-01) in text, and showing them readably. No
// editor code here, so the app (the Reminders list) and the browser mock can
// use it too.
//
// The same rules as the Rust core (crates/notter-core/src/reminders.rs), which
// indexes reminders and sends the notifications:
//
// - `⏰ 2026-12-01 09:00` (24-hour; `9:00` works too): a reminder at that local
//   date and time; without a time (`⏰ 2026-12-01`) it goes off at 9:00.
// - `⏰ 2026-12-01 09:00 🔁 every week`: a repeating reminder (every day,
//   weekday, week, month or year, or every 2 weeks …), first at the date
//   written. On a plain line it goes off every time (the chip shows the next
//   one); on a checklist line it's a to-do: ticking it moves it to the next
//   time (reminders.ts).
// - `⏳ 2026-12-25 18:00`: a countdown to that moment (the time read like a
//   reminder's); without a time (`⏳ 2026-12-25`) to the start of the day.
// - `⏱ 2026-01-01`: counts the days since then (a date only).
// - Spaces after the symbol are optional, the emoji variation selector
//   (U+FE0F) may follow it; dates and times that don't exist don't count; a
//   letter or digit right after the date or time spoils it. Callers replace
//   text that can't hold them (code, Markdown links) with other characters,
//   as for links (linkscan.ts).

import { formatDate } from './dateformat'

export const REMINDER = '\u23F0'
export const COUNTDOWN = '\u23F3'
export const SINCE = '\u23F1'
export const REPEAT = '\u{1F501}'
/** When a reminder without a time goes off. */
export const DEFAULT_HOUR = 9

export type WhenKind = 'reminder' | 'countdown' | 'since'

export type Unit = 'day' | 'week' | 'month' | 'year'
/** How a reminder repeats: every `n` units, or Monday to Friday. */
export type Repeat = { n: number; unit: Unit } | 'weekdays'

/** A reminder, countdown or counter in a piece of text. */
export interface WhenMark {
  kind: WhenKind
  /** From the symbol to the end of the date, time or repeat rule. */
  from: number
  to: number
  /** Local time it goes off (reminders; a repeating one: the first time) or counts down to (countdowns; the start of the day without a time), or the day counted from (counters). */
  date: Date
  /** A time was written. */
  timed: boolean
  /** A reminder's repeat rule. */
  repeat?: Repeat
}

const MARK = /[\u23F0\u23F3\u23F1]\uFE0F?[ \t]*(\d{4})-(\d{2})-(\d{2})/g
const TIME = /^[ \t]+(\d{1,2}):(\d{2})/
const REPEAT_MARK = /^[ \t]*\u{1F501}\uFE0F?[ \t]*/u
const WORD = /[\p{L}\p{N}]/u

/**
 * Reads a rule at the start of `s` ("every week …", like the Rust core's
 * Repeat::parse): the rule and its length. Letters may be upper or lower case.
 */
export function parseRepeat(s: string): { rule: Repeat; len: number } | null {
  const word = (at: number) => /^[A-Za-z0-9]*/.exec(s.slice(at))![0]
  const spaces = (at: number) => /^[ \t]*/.exec(s.slice(at))![0].length
  const every = word(0)
  if (every.toLowerCase() !== 'every') return null
  let at = every.length
  let gap = spaces(at)
  if (!gap) return null
  at += gap
  let w = word(at)
  if (/^weekdays?$/i.test(w)) return { rule: 'weekdays', len: at + w.length }
  let n = 1
  if (/^\d+$/.test(w)) {
    n = Number(w)
    if (n < 1 || n > 999) return null
    at += w.length
    gap = spaces(at)
    if (!gap) return null
    at += gap
    w = word(at)
  }
  const base = w.toLowerCase().replace(/s+$/, '')
  if (!['day', 'week', 'month', 'year'].includes(base) || w.length - base.length > 1) return null
  return { rule: { n, unit: base as Unit }, len: at + w.length }
}

/** As written in notes: "every week", "every 2 weeks", "every weekday". */
export function repeatText(rule: Repeat): string {
  if (rule === 'weekdays') return 'every weekday'
  return rule.n === 1 ? `every ${rule.unit}` : `every ${rule.n} ${rule.unit}s`
}

/** On a chip: "daily", "weekly", "weekdays", "every 2 weeks". */
export function repeatShort(rule: Repeat): string {
  if (rule === 'weekdays') return 'weekdays'
  if (rule.n === 1) return { day: 'daily', week: 'weekly', month: 'monthly', year: 'yearly' }[rule.unit]
  return repeatText(rule)
}

/** `d` plus `months`, on the same day or the month's last (31 Jan + 1 month: 28 Feb). */
function addMonthsKeepingDay(d: Date, months: number): Date {
  const y = d.getFullYear()
  const m = d.getMonth() + months
  const last = new Date(y, m + 1, 0).getDate()
  return new Date(y, m, Math.min(d.getDate(), last), d.getHours(), d.getMinutes())
}

/** The `k`th time of an every-n rule (0: `first`). */
function nth(rule: { n: number; unit: Unit }, first: Date, k: number): Date {
  const steps = rule.n * k
  const at = (days: number) =>
    new Date(first.getFullYear(), first.getMonth(), first.getDate() + days, first.getHours(), first.getMinutes())
  switch (rule.unit) {
    case 'day':
      return at(steps)
    case 'week':
      return at(steps * 7)
    case 'month':
      return addMonthsKeepingDay(first, steps)
    case 'year':
      return addMonthsKeepingDay(first, steps * 12)
  }
}

/** The first time of `rule` (from `first` on) at or after `from` (same rules as the core). */
export function nextTime(rule: Repeat, first: Date, from: Date): Date {
  if (rule === 'weekdays') {
    let day = new Date(Math.max(first.getTime(), from.getTime()))
    day = new Date(day.getFullYear(), day.getMonth(), day.getDate(), first.getHours(), first.getMinutes())
    for (;;) {
      const weekday = day.getDay() >= 1 && day.getDay() <= 5
      if (weekday && day >= first && day >= from) return day
      day = new Date(day.getFullYear(), day.getMonth(), day.getDate() + 1, first.getHours(), first.getMinutes())
    }
  }
  if (from <= first) return first
  let k: number
  if (rule.unit === 'month' || rule.unit === 'year') {
    const months = (from.getFullYear() - first.getFullYear()) * 12 + from.getMonth() - first.getMonth()
    k = Math.floor(months / (rule.unit === 'year' ? 12 * rule.n : rule.n))
  } else {
    k = Math.floor((from.getTime() - first.getTime()) / (86_400_000 * (rule.unit === 'week' ? 7 : 1) * rule.n))
  }
  k = Math.max(0, k - 1)
  let t = nth(rule, first, k)
  while (t < from) t = nth(rule, first, ++k)
  return t
}

/** The first time of `rule` after the minute of `after`. */
export function nextTimeAfter(rule: Repeat, first: Date, after: Date): Date {
  const from = new Date(after.getFullYear(), after.getMonth(), after.getDate(), after.getHours(), after.getMinutes() + 1)
  return nextTime(rule, first, from)
}

/** The real date, or null (2026-02-30 isn't one). */
function validDate(y: number, m: number, d: number): Date | null {
  const date = new Date(y, m - 1, d)
  return date.getFullYear() === y && date.getMonth() === m - 1 && date.getDate() === d ? date : null
}

/** Every reminder, countdown and counter in `text`, in order. */
export function scanWhen(text: string): WhenMark[] {
  const out: WhenMark[] = []
  if (!text.includes(REMINDER) && !text.includes(COUNTDOWN) && !text.includes(SINCE)) return out
  for (const m of text.matchAll(MARK)) {
    const kind: WhenKind = m[0][0] === REMINDER ? 'reminder' : m[0][0] === COUNTDOWN ? 'countdown' : 'since'
    const date = validDate(Number(m[1]), Number(m[2]), Number(m[3]))
    let to = m.index + m[0].length
    if (!date || WORD.test(text[to] ?? '')) continue
    let timed = false
    if (kind === 'reminder') date.setHours(DEFAULT_HOUR)
    // "H:MM" / "HH:MM" after a space (not for counters).
    const t = kind === 'since' ? null : TIME.exec(text.slice(to, to + 12))
    if (t) {
      const h = Number(t[1])
      const min = Number(t[2])
      const after = text[to + t[0].length] ?? ''
      if (h < 24 && min < 60 && !WORD.test(after) && after !== ':') {
        date.setHours(h, min)
        timed = true
        to += t[0].length
      }
    }
    let repeat: Repeat | undefined
    if (kind === 'reminder') {
      // " 🔁 every week".
      const r = REPEAT_MARK.exec(text.slice(to, to + 24))
      const rule = r ? parseRepeat(text.slice(to + r[0].length, to + r[0].length + 60)) : null
      if (r && rule) {
        repeat = rule.rule
        to += r[0].length + rule.len
      }
    }
    out.push({ kind, from: m.index, to, date, timed, ...(repeat ? { repeat } : {}) })
  }
  return out
}

const pad = (n: number) => String(n).padStart(2, '0')

/**
 * How a reminder is written in a note: "⏰ 2026-12-01 09:00", with a repeat
 * rule "⏰ 2026-12-01 09:00 🔁 every week" (`repeat`: as written, "" none);
 * without `timed`, the date alone.
 */
export function reminderText(date: Date, repeat = '', timed = true): string {
  const time = timed ? ` ${pad(date.getHours())}:${pad(date.getMinutes())}` : ''
  return `${REMINDER} ${formatDate(date, 'YYYY-MM-DD')}${time}${repeat ? ` ${REPEAT} ${repeat}` : ''}`
}

/** How a "days since" counter is written in a note: "⏱ 2026-01-01". */
export function sinceText(date: Date): string {
  return `${SINCE} ${formatDate(date, 'YYYY-MM-DD')}`
}

/** "since 1 Jan · 342 days", "since 9 Dec · today", "from 25 Dec · in 16 days". */
export function sinceLabel(date: Date, now: Date): string {
  const day = formatDate(date, date.getFullYear() === now.getFullYear() ? 'D MMM' : 'D MMM YYYY')
  const n = daysBetween(date, now)
  if (n === 0) return `since ${day} · today`
  if (n < 0) return `from ${day} · in ${-n} ${-n === 1 ? 'day' : 'days'}`
  return `since ${day} · ${n} ${n === 1 ? 'day' : 'days'}`
}

/** How a countdown is written in a note: "⏳ 2026-12-25 18:00". */
export function countdownText(date: Date): string {
  return `${COUNTDOWN} ${formatDate(date, 'YYYY-MM-DD')} ${pad(date.getHours())}:${pad(date.getMinutes())}`
}

/** A due time as the core writes it ("2026-12-01 09:00"), as a local Date (null if it isn't one). */
export function parseDue(due: string): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2})$/.exec(due)
  if (!m) return null
  const d = validDate(Number(m[1]), Number(m[2]), Number(m[3]))
  d?.setHours(Number(m[4]), Number(m[5]))
  return d
}

const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate())
/** Calendar days from `a` to `b` (clock changes don't matter). */
export const daysBetween = (a: Date, b: Date) =>
  Math.round((startOfDay(b).getTime() - startOfDay(a).getTime()) / 86_400_000)

/** The user's time format without seconds or a leading zero ("9:00", "9:00 AM"). */
export function shortTimeFormat(timeFormat: string): string {
  return (timeFormat || 'HH:mm').replace(/:ss/g, '').replace(/HH/g, 'H').replace(/hh/g, 'h')
}

/** "Tue 1 Dec, 9:00" (the year only when it isn't this year's). */
export function reminderLabel(date: Date, now: Date, timeFormat = 'HH:mm'): string {
  const day = formatDate(date, date.getFullYear() === now.getFullYear() ? 'ddd D MMM' : 'ddd D MMM YYYY')
  return `${day}, ${formatDate(date, shortTimeFormat(timeFormat))}`
}

/** A countdown's date like a reminder's: "Fri 25 Dec, 18:00", "Fri 25 Dec" (no time written). */
export function countdownDay(date: Date, timed: boolean, now: Date, timeFormat = 'HH:mm'): string {
  if (timed) return reminderLabel(date, now, timeFormat)
  return formatDate(date, date.getFullYear() === now.getFullYear() ? 'ddd D MMM' : 'ddd D MMM YYYY')
}

/**
 * What's left, ticking: "16d 4h 23m 10s", "4h 0m 5s", "42s"; then "now"
 * (the first minute after), "12 min ago", "5 h ago", "yesterday", "3 days ago".
 */
export function countdownLeft(date: Date, now: Date): string {
  const ms = date.getTime() - now.getTime()
  if (ms > 0) {
    // Rounded up, so it shows 1s (not 0s) in the last second.
    const all = Math.ceil(ms / 1000)
    const d = Math.floor(all / 86_400)
    const h = Math.floor((all % 86_400) / 3600)
    const m = Math.floor((all % 3600) / 60)
    const s = all % 60
    if (d) return `${d}d ${h}h ${m}m ${s}s`
    if (h) return `${h}h ${m}m ${s}s`
    if (m) return `${m}m ${s}s`
    return `${s}s`
  }
  const mins = Math.floor(-ms / 60_000)
  if (mins < 1) return 'now'
  if (mins < 60) return `${mins} min ago`
  const days = daysBetween(date, now)
  if (mins < 24 * 60 && days < 2) return `${Math.floor(mins / 60)} h ago`
  return days === 1 ? 'yesterday' : `${days} days ago`
}

/** "Fri 25 Dec, 18:00 · 16d 4h 23m 10s": a countdown's whole label (without the symbol). */
export function countdownLabel(date: Date, timed: boolean, now: Date, timeFormat = 'HH:mm'): string {
  return `${countdownDay(date, timed, now, timeFormat)} · ${countdownLeft(date, now)}`
}
