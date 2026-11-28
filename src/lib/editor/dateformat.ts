// Date and time formatting for inserted dates (slash commands, the app's
// command palette). English month and day names only, so the output never
// depends on the system locale.
//
// Tokens: YYYY 2026 · YY 26 · MMMM November · MMM Nov · MM 11 · M 11 ·
// DD 08 · D 8 · dddd Saturday · ddd Sat · HH 09 · H 9 · hh 09 · h 9 (12-hour) ·
// mm 05 · ss 07 · A AM/PM · a am/pm. Text in [square brackets] is literal.

const MONTHS = [
  'January',
  'February',
  'March',
  'April',
  'May',
  'June',
  'July',
  'August',
  'September',
  'October',
  'November',
  'December',
]
const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday']

// Longer tokens first, so "MMMM" is not read as "MM" + "MM".
const TOKENS = /\[([^\]]*)\]|YYYY|YY|MMMM|MMM|MM|M|DD|D|dddd|ddd|HH|H|hh|h|mm|ss|A|a/g

const pad = (n: number, width = 2) => String(n).padStart(width, '0')

export function formatDate(date: Date, pattern: string): string {
  return pattern.replace(TOKENS, (token: string, literal: string | undefined) => {
    if (literal !== undefined) return literal
    const hours = date.getHours()
    switch (token) {
      case 'YYYY':
        return pad(date.getFullYear(), 4)
      case 'YY':
        return pad(date.getFullYear() % 100)
      case 'MMMM':
        return MONTHS[date.getMonth()]
      case 'MMM':
        return MONTHS[date.getMonth()].slice(0, 3)
      case 'MM':
        return pad(date.getMonth() + 1)
      case 'M':
        return String(date.getMonth() + 1)
      case 'DD':
        return pad(date.getDate())
      case 'D':
        return String(date.getDate())
      case 'dddd':
        return DAYS[date.getDay()]
      case 'ddd':
        return DAYS[date.getDay()].slice(0, 3)
      case 'HH':
        return pad(hours)
      case 'H':
        return String(hours)
      case 'hh':
        return pad(hours % 12 || 12)
      case 'h':
        return String(hours % 12 || 12)
      case 'mm':
        return pad(date.getMinutes())
      case 'ss':
        return pad(date.getSeconds())
      case 'A':
        return hours < 12 ? 'AM' : 'PM'
      default: // 'a'
        return hours < 12 ? 'am' : 'pm'
    }
  })
}

export const DEFAULT_DATE_FORMAT = 'D MMM YYYY'
export const DEFAULT_TIME_FORMAT = 'HH:mm'

/** Date formats for the settings UI (show each with `formatDate(new Date(), pattern)`). */
export const DATE_PRESETS: readonly string[] = [
  'D MMM YYYY', // 28 Nov 2026
  'D MMMM YYYY', // 28 November 2026
  'dddd, D MMMM YYYY', // Saturday, 28 November 2026
  'MMM D, YYYY', // Nov 28, 2026
  'DD/MM/YYYY', // 28/11/2026
  'MM/DD/YYYY', // 11/28/2026
  'YYYY-MM-DD', // 2026-11-28
]

/** Time formats for the settings UI. */
export const TIME_PRESETS: readonly string[] = [
  'HH:mm', // 14:05
  'h:mm A', // 2:05 PM
  'HH:mm:ss', // 14:05:09
]

/** "Date and time": the date, a space, the time. */
export function formatDateTime(date: Date, dateFormat: string, timeFormat: string): string {
  return `${formatDate(date, dateFormat)} ${formatDate(date, timeFormat)}`
}
