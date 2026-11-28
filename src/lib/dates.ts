// Date grouping and formatting for the note list and editor.

const DAY = 86_400_000

function startOfDay(t: number): number {
  const d = new Date(t)
  d.setHours(0, 0, 0, 0)
  return d.getTime()
}

/** Section heading for a note edited at `t`: Today, Previous 7 Days, Previous 30 Days, or a month. */
export function groupLabel(t: number, now = Date.now()): string {
  const today = startOfDay(now)
  if (t >= today) return 'Today'
  if (t >= today - 7 * DAY) return 'Previous 7 Days'
  if (t >= today - 30 * DAY) return 'Previous 30 Days'
  const d = new Date(t)
  const sameYear = d.getFullYear() === new Date(now).getFullYear()
  return d.toLocaleDateString(undefined, sameYear ? { month: 'long' } : { month: 'long', year: 'numeric' })
}

const timeFmt = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' })
const weekdayFmt = new Intl.DateTimeFormat(undefined, { weekday: 'long' })
const shortFmt = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'numeric', year: '2-digit' })
const longFmt = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'long', year: 'numeric' })

/** Compact date for a list row: time today, weekday this week, else a short date. */
export function rowDate(t: number, now = Date.now()): string {
  const today = startOfDay(now)
  if (t >= today) return timeFmt.format(t)
  if (t >= today - 6 * DAY) return weekdayFmt.format(t)
  return shortFmt.format(t)
}

/** Full date shown above the open note. */
export function longDate(t: number): string {
  return `${longFmt.format(t)} at ${timeFmt.format(t)}`
}

export function daysLeft(deleted: number, keepDays = 30, now = Date.now()): number {
  return Math.max(0, Math.ceil((deleted + keepDays * DAY - now) / DAY))
}
