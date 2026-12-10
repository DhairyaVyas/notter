// Finding reminders (⏰ 2026-12-01 09:00) and countdowns (⏳ 2026-12-25 18:00) in
// text, and showing them readably. No editor code here, so the app (the
// Reminders list) and the browser mock can use it too.
//
// The same rules as the Rust core (crates/notter-core/src/reminders.rs), which
// indexes reminders and sends the notifications:
//
// - `⏰ 2026-12-01 09:00` (24-hour; `9:00` works too): a reminder at that local
//   date and time; without a time (`⏰ 2026-12-01`) it goes off at 9:00.
// - `⏳ 2026-12-25 18:00`: a countdown to that moment (the time read like a
//   reminder's); without a time (`⏳ 2026-12-25`) to the start of the day.
// - Spaces after the symbol are optional, the emoji variation selector
//   (U+FE0F) may follow it; dates and times that don't exist don't count; a
//   letter or digit right after the date or time spoils it. Callers replace
//   text that can't hold them (code, Markdown links) with other characters,
//   as for links (linkscan.ts).

import { formatDate } from './dateformat'

export const REMINDER = '\u23F0'
export const COUNTDOWN = '\u23F3'
/** When a reminder without a time goes off. */
export const DEFAULT_HOUR = 9

export type WhenKind = 'reminder' | 'countdown'

/** A reminder or countdown in a piece of text. */
export interface WhenMark {
  kind: WhenKind
  /** From the symbol to the end of the date (or time). */
  from: number
  to: number
  /** Local time it goes off (reminders) or counts down to (countdowns; the start of the day without a time). */
  date: Date
  /** A time was written. */
  timed: boolean
}

const MARK = /[\u23F0\u23F3]\uFE0F?[ \t]*(\d{4})-(\d{2})-(\d{2})/g
const TIME = /^[ \t]+(\d{1,2}):(\d{2})/
const WORD = /[\p{L}\p{N}]/u

/** The real date, or null (2026-02-30 isn't one). */
function validDate(y: number, m: number, d: number): Date | null {
  const date = new Date(y, m - 1, d)
  return date.getFullYear() === y && date.getMonth() === m - 1 && date.getDate() === d ? date : null
}

/** Every reminder and countdown in `text`, in order. */
export function scanWhen(text: string): WhenMark[] {
  const out: WhenMark[] = []
  if (!text.includes(REMINDER) && !text.includes(COUNTDOWN)) return out
  for (const m of text.matchAll(MARK)) {
    const kind: WhenKind = m[0][0] === REMINDER ? 'reminder' : 'countdown'
    const date = validDate(Number(m[1]), Number(m[2]), Number(m[3]))
    let to = m.index + m[0].length
    if (!date || WORD.test(text[to] ?? '')) continue
    let timed = false
    if (kind === 'reminder') date.setHours(DEFAULT_HOUR)
    // "H:MM" / "HH:MM" after a space.
    const t = TIME.exec(text.slice(to, to + 12))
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
    out.push({ kind, from: m.index, to, date, timed })
  }
  return out
}

const pad = (n: number) => String(n).padStart(2, '0')

/** How a reminder is written in a note: "⏰ 2026-12-01 09:00". */
export function reminderText(date: Date): string {
  return `${REMINDER} ${formatDate(date, 'YYYY-MM-DD')} ${pad(date.getHours())}:${pad(date.getMinutes())}`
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
