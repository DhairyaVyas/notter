// Smart dates: dates written in words or numbers in a line of text, so the
// editor can offer to turn one into a reminder (⏰), countdown (⏳) or "days
// since" counter (⏱). No editor code here.
//
// Found (English, any letter case):
// - "2026-12-25", "25/12/2026", "25/12/26", "25.12.2026" (with a year; which
//   of 03/04 is the day follows the user's date format, see dayFirst());
// - "25 Dec", "25th December 2026", "Fri 25 Dec", "Dec 25", "December 25,
//   2026", "Friday, 25 December";
// - "tomorrow", "next Friday", "this Friday", "next week" (Monday), "in 3
//   days" / "in 2 weeks" / "in 1 month";
// - each optionally followed by a time: "5pm", "5:30 pm", "17:30", "at 9am",
//   "@ 18:00" (a bare number isn't a time).
// A date without a year is this year's, or next year's when this year's was
// more than a week ago. Dates that don't exist (31 Feb) aren't found.

export interface SmartDate {
  /** Offsets in the text: the date (and time) as written. */
  from: number
  to: number
  /** Local date, at the time when `timed`, else at 00:00. */
  date: Date
  timed: boolean
}

const MONTH =
  '(jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:t(?:ember)?)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)\\.?'
const WEEKDAY = '(mon(?:day)?|tue(?:s(?:day)?)?|wed(?:nesday)?|thu(?:r(?:s(?:day)?)?)?|fri(?:day)?|sat(?:urday)?|sun(?:day)?)'
const WEEKDAY_PREFIX = `(?:${WEEKDAY.replace('(', '(?:')},?\\s+)?`
const DAY = '(\\d{1,2})(?:st|nd|rd|th)?'
// Not inside a word or a number.
const START = '(?<![\\p{L}\\p{N}_./-])'
const END = '(?![\\p{L}\\p{N}_])'

const PATTERNS: { re: RegExp; read: (m: RegExpMatchArray, now: Date, dayFirst: boolean) => Date | null }[] = [
  {
    // 2026-12-25
    re: new RegExp(`${START}(\\d{4})-(\\d{1,2})-(\\d{1,2})${END}`, 'giu'),
    read: (m) => real(+m[1], +m[2], +m[3]),
  },
  {
    // 25/12/2026, 12/25/26, 25.12.2026 (dots: a 4-digit year, not a version number)
    re: new RegExp(`${START}(\\d{1,2})([/.])(\\d{1,2})\\2(\\d{4}|\\d{2})(?![\\p{L}\\p{N}_]|[./]\\d)`, 'giu'),
    read: (m, _now, dayFirst) => {
      if (m[2] === '.' && m[4].length !== 4) return null
      const a = +m[1]
      const b = +m[3]
      const year = m[4].length === 2 ? 2000 + +m[4] : +m[4]
      // 25/12 can only be day first, 12/25 only month first; 03/04 as the user writes dates.
      const aIsDay = a > 12 ? true : b > 12 ? false : dayFirst
      return aIsDay ? real(year, b, a) : real(year, a, b)
    },
  },
  {
    // Fri 25 Dec, 25th of December 2026
    re: new RegExp(`${START}${WEEKDAY_PREFIX}${DAY}\\s+(?:of\\s+)?${MONTH}(?:,?\\s+(\\d{4}))?${END}`, 'giu'),
    read: (m, now) => withYear(now, monthOf(m[2]), +m[1], m[3]),
  },
  {
    // Dec 25, December 25th, 2026
    re: new RegExp(`${START}${WEEKDAY_PREFIX}${MONTH}\\s+${DAY}(?:,?\\s+(\\d{4}))?${END}`, 'giu'),
    read: (m, now) => withYear(now, monthOf(m[1]), +m[2], m[3]),
  },
  {
    // tomorrow, next Friday, this Friday, next week, in 3 days
    re: new RegExp(
      `${START}(?:(tomorrow)|(next|this)\\s+${WEEKDAY}|(next\\s+week)|in\\s+(\\d{1,3})\\s+(day|week|month)s?)${END}`,
      'giu',
    ),
    read: (m, now) => {
      const today = new Date(now.getFullYear(), now.getMonth(), now.getDate())
      const plus = (days: number) => new Date(today.getFullYear(), today.getMonth(), today.getDate() + days)
      if (m[1]) return plus(1)
      if (m[2]) {
        const want = weekdayOf(m[3])
        const ahead = (want - today.getDay() + 7) % 7
        return plus(m[2].toLowerCase() === 'this' ? ahead : ahead || 7)
      }
      if (m[4]) return plus(((1 - today.getDay() + 7) % 7) || 7)
      const n = +m[5]
      if (n < 1) return null
      const unit = m[6].toLowerCase()
      if (unit === 'month') return new Date(today.getFullYear(), today.getMonth() + n, Math.min(today.getDate(), 28))
      return plus(unit === 'week' ? n * 7 : n)
    },
  },
]

// ", at 5:30 pm", " 17:30", " @ 9am" right after a date.
const TIME = /^(?:,?[ \t]*(?:at[ \t]+|@[ \t]*)|,?[ \t]+)(\d{1,2})(?::(\d{2}))?[ \t]*(am|pm|a\.m\.|p\.m\.)?(?![\p{L}\p{N}_])/iu

/** The real date, or null (31 Feb isn't one). */
function real(y: number, m: number, d: number): Date | null {
  const date = new Date(y, m - 1, d)
  return date.getFullYear() === y && date.getMonth() === m - 1 && date.getDate() === d ? date : null
}

const monthOf = (word: string) => ['jan', 'feb', 'mar', 'apr', 'may', 'jun', 'jul', 'aug', 'sep', 'oct', 'nov', 'dec'].indexOf(word.slice(0, 3).toLowerCase()) + 1
const weekdayOf = (word: string) => ['sun', 'mon', 'tue', 'wed', 'thu', 'fri', 'sat'].indexOf(word.slice(0, 3).toLowerCase())

/** A day and month, in `year` or else this year (next year when that was over a week ago). */
function withYear(now: Date, month: number, day: number, year: string | undefined): Date | null {
  if (year) return real(+year, month, day)
  const thisYear = real(now.getFullYear(), month, day)
  const weekAgo = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 7)
  if (thisYear && thisYear >= weekAgo) return thisYear
  return real(now.getFullYear() + 1, month, day) ?? thisYear
}

/** Whether a date format ("D MMM YYYY", "MM/DD/YYYY") puts the day before the month. */
export function dayFirst(dateFormat: string): boolean {
  const d = dateFormat.search(/D/)
  const m = dateFormat.search(/M/)
  return d < 0 || m < 0 || d < m
}

/** The dates in `text` (not overlapping, in order), as of `now`. */
export function findSmartDates(text: string, now: Date, dayFirstOrder = true): SmartDate[] {
  if (!/\d|tomorrow|next|this|in\s/i.test(text)) return []
  const found: SmartDate[] = []
  for (const { re, read } of PATTERNS) {
    for (const m of text.matchAll(re)) {
      const date = read(m, now, dayFirstOrder)
      if (!date) continue
      let to = m.index! + m[0].length
      let timed = false
      const t = TIME.exec(text.slice(to, to + 24))
      if (t) {
        let h = +t[1]
        const min = t[2] === undefined ? 0 : +t[2]
        const half = t[3]?.toLowerCase().replace(/\./g, '')
        // A bare number ("Dec 25 2027" without a comma, "25 Dec 3 people") isn't a time.
        if ((t[2] !== undefined || half) && min < 60 && (half ? h >= 1 && h <= 12 : h < 24)) {
          if (half === 'pm' && h < 12) h += 12
          if (half === 'am' && h === 12) h = 0
          date.setHours(h, min)
          timed = true
          to += t[0].length
        }
      }
      found.push({ from: m.index!, to, date, timed })
    }
  }
  // Longest first where they overlap ("Fri 25 Dec 2026" over "25 Dec").
  found.sort((a, b) => a.from - b.from || b.to - a.to)
  const out: SmartDate[] = []
  for (const f of found) {
    const last = out[out.length - 1]
    if (last && f.from < last.to) continue
    out.push(f)
  }
  return out
}
