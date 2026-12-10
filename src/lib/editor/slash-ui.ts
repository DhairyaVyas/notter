// Popups for the slash commands: the command menu and the date picker. Plain
// DOM appended to document.body, positioned next to the caret (below it, or
// above when there is no room). Styled in editor.css (.notter-popup).
//
// The popups never take focus: mousedown is cancelled so the editor keeps the
// focus (and, on Android, the on-screen keyboard stays up); clicks and taps
// pick. Keyboard handling is done by the editor plugin, which forwards keys.

import type { EditorView } from '@tiptap/pm/view'
import { formatDate } from './dateformat'

// ------------------------------------------------------------------ icons

const CALENDAR = '<rect x="4" y="5.5" width="16" height="14.5" rx="2.5"/><path d="M4 10h16M8.5 3.5V7M15.5 3.5V7"/>'
const dot = (cx: number, cy: number, r = 1.15) => `<circle cx="${cx}" cy="${cy}" r="${r}" fill="currentColor" stroke="none"/>`

/** 24×24 stroke icons (drawn with currentColor). */
const ICONS = {
  title: '<path d="M5 5h14M12 5v14"/>',
  heading: '<path d="M5.5 5v14M18.5 5v14M5.5 12h13"/>',
  subheading: '<path d="M7.5 8v10M16.5 8v10M7.5 13h9"/>',
  body: '<path d="M4 6h16M4 12h16M4 18h10"/>',
  mono: '<path d="M4.5 7l4.5 5-4.5 5M12 17.5h7.5"/>',
  checklist:
    '<circle cx="6.5" cy="7" r="3"/><path d="M5.1 7.1l1 1 1.9-2.1"/><circle cx="6.5" cy="17" r="3"/><path d="M12.5 7h8M12.5 17h8"/>',
  bulleted: `<path d="M9.5 6h11M9.5 12h11M9.5 18h11"/>${dot(4.75, 6, 1.4)}${dot(4.75, 12, 1.4)}${dot(4.75, 18, 1.4)}`,
  dashed: '<path d="M3 6h5M3 12h5M3 18h5M11 6h9.5M11 12h9.5M11 18h9.5"/>',
  numbered: '<path d="M11 6.5h9.5M11 17h9.5M4.6 5l1.9-1.2v5.7M4.3 14.9a1.8 1.8 0 1 1 3 1.3L4.3 19.5h3.4"/>',
  moveChecked:
    '<circle cx="6.5" cy="7" r="3"/><circle cx="6.5" cy="17" r="3"/><path d="M5.1 17.1l1 1 1.9-2.1M12.5 7h4.5M12.5 17h4.5M20 4.5v15M17.5 17l2.5 2.5 2.5-2.5"/>',
  uncheckAll: '<circle cx="6.5" cy="7" r="3"/><circle cx="6.5" cy="17" r="3"/><path d="M12.5 7h8M12.5 17h8"/>',
  checkAll:
    '<circle cx="6.5" cy="7" r="3"/><path d="M5.1 7.1l1 1 1.9-2.1"/><circle cx="6.5" cy="17" r="3"/><path d="M5.1 17.1l1 1 1.9-2.1M12.5 7h8M12.5 17h8"/>',
  deleteChecked: '<circle cx="7" cy="12" r="3.5"/><path d="M5.4 12.1l1.1 1.1 2.1-2.3M13.5 9l6 6M19.5 9l-6 6"/>',
  table: '<rect x="4" y="5" width="16" height="14" rx="2"/><path d="M4 10h16M10 10v9"/>',
  rowBelow: '<rect x="4" y="4" width="16" height="9" rx="2"/><path d="M4 8.5h16M12 15.5v5M9.5 18h5"/>',
  rowAbove: '<rect x="4" y="11" width="16" height="9" rx="2"/><path d="M4 15.5h16M12 3.5v5M9.5 6h5"/>',
  colRight: '<rect x="4" y="4" width="9" height="16" rx="2"/><path d="M8.5 4v16M15.5 12h5M18 9.5v5"/>',
  colLeft: '<rect x="11" y="4" width="9" height="16" rx="2"/><path d="M15.5 4v16M3.5 12h5M6 9.5v5"/>',
  deleteRow: '<rect x="4" y="4" width="16" height="9" rx="2"/><path d="M4 8.5h16M10 16l4 4M14 16l-4 4"/>',
  deleteCol: '<rect x="4" y="4" width="9" height="16" rx="2"/><path d="M8.5 4v16M16 10l4 4M20 10l-4 4"/>',
  deleteTable: '<path d="M4.5 7h15M10 7V5h4v2M6.5 7l1 12.5h9l1-12.5M10 11v5M14 11v5"/>',
  sortAsc: '<path d="M7 4v16M3.5 16.5 7 20l3.5-3.5M14 10.5l2.5-6.5 2.5 6.5M14.9 8.3h3.2M14 13.5h5l-5 6.5h5"/>',
  sortDesc: '<path d="M7 4v16M3.5 16.5 7 20l3.5-3.5M14 4h5l-5 6.5h5M14 20l2.5-6.5 2.5 6.5M14.9 17.8h3.2"/>',
  code: '<path d="M9 7.5 4.5 12 9 16.5M15 7.5l4.5 4.5-4.5 4.5"/>',
  quote: '<path d="M6 6v12M10.5 8h8M10.5 12h8M10.5 16h5"/>',
  divider: '<path d="M4 12h16"/><path d="M8 7h8M8 17h8" opacity=".4"/>',
  // Columns, callouts, folding, colours (v0.4)
  columns: '<rect x="3.5" y="4.5" width="7.5" height="15" rx="2"/><rect x="13" y="4.5" width="7.5" height="15" rx="2"/>',
  columns3:
    '<rect x="3" y="4.5" width="5" height="15" rx="1.5"/><rect x="9.5" y="4.5" width="5" height="15" rx="1.5"/><rect x="16" y="4.5" width="5" height="15" rx="1.5"/>',
  columnAdd: '<rect x="3.5" y="4.5" width="7.5" height="15" rx="2"/><path d="M13.5 4.5h3M13.5 19.5h3M17 12h4.5M19.25 9.75v4.5" />',
  columnsOff: '<rect x="4" y="3.5" width="16" height="7" rx="2"/><rect x="4" y="13.5" width="16" height="7" rx="2"/>',
  calloutNote: '<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5.5M12 7.6h.01"/>',
  calloutTip:
    '<path d="M9.5 17.5h5M10.5 21h3M12 3a6 6 0 0 0-3.6 10.8c.6.5 1 1.2 1 2v.2h5.2v-.2c0-.8.4-1.5 1-2A6 6 0 0 0 12 3Z"/>',
  calloutImportant:
    '<path d="M5.5 4h13A2.5 2.5 0 0 1 21 6.5v8a2.5 2.5 0 0 1-2.5 2.5H11l-4.5 3.5V17h-1A2.5 2.5 0 0 1 3 14.5v-8A2.5 2.5 0 0 1 5.5 4Z"/><path d="M12 7.5v4M12 14.2h.01"/>',
  calloutWarning:
    '<path d="M10.3 4.2 2.8 17.5a2 2 0 0 0 1.7 3h15a2 2 0 0 0 1.7-3L13.7 4.2a2 2 0 0 0-3.4 0Z"/><path d="M12 9.5v4.5M12 17.2h.01"/>',
  calloutCaution: '<path d="M8.3 3h7.4L21 8.3v7.4L15.7 21H8.3L3 15.7V8.3Z"/><path d="M12 7.8v5M12 16.2h.01"/>',
  calloutOff: '<rect x="3.5" y="4.5" width="17" height="15" rx="3" stroke-dasharray="2.5 3"/><path d="M8 10h8M8 14h5"/>',
  highlight: '<path d="m14 4.5 5.5 5.5-7 7H7v-5.5Z"/><path d="M7 11.5 4 19.5h4.5l1.5-2.5"/><path d="M15.5 20h4.5" opacity=".5"/>',
  color: '<path d="M7 16 12 4l5 12M8.7 12h6.6"/><path d="M4.5 20h15"/>',
  fold: '<path d="m7 9.5 5 5 5-5"/>',
  foldAll: '<path d="m7 4.5 5 5 5-5M7 19.5l5-5 5 5"/>',
  unfoldAll: '<path d="m7 9 5-5 5 5M7 15l5 5 5-5"/>',
  link: '<path d="M10 13.5a3.5 3.5 0 0 0 5 0l3-3a3.5 3.5 0 0 0-5-5l-1 1"/><path d="M14 10.5a3.5 3.5 0 0 0-5 0l-3 3a3.5 3.5 0 0 0 5 5l1-1"/>',
  image: '<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><circle cx="9" cy="10" r="1.5"/><path d="M20.5 15.5 16 11l-8.5 8"/>',
  today: CALENDAR + dot(12, 15, 1.5),
  date: `${CALENDAR}<path d="M8.5 13.5h.01M12 13.5h.01M15.5 13.5h.01M8.5 16.8h.01M12 16.8h.01"/>`,
  tomorrow: `${CALENDAR}<path d="m11 12.8 2.3 2.2-2.3 2.2"/>`,
  yesterday: `${CALENDAR}<path d="m13 12.8-2.3 2.2 2.3 2.2"/>`,
  time: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>',
  datetime:
    '<path d="M10.5 20H6.5A2.5 2.5 0 0 1 4 17.5v-9A2.5 2.5 0 0 1 6.5 6h11A2.5 2.5 0 0 1 20 8.5V11M4 10.5h16M8.5 4v3.5M15.5 4v3.5"/><circle cx="17" cy="17" r="4"/><path d="M17 15.2V17l1.2.8"/>',
  snippet: '<path d="M14 4H7a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9z"/><path d="M14 4v5h5M9 13h6M9 16.5h4"/>',
  note: '<path d="M14 4H7a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9z"/><path d="M14 4v5h5M9 13h6M9 16.5h4"/>',
  newNote: '<path d="M14 4H7a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9z"/><path d="M14 4v5h5M12 11.5v6M9 14.5h6"/>',
  tag: '<path d="M10 4 8 20M16 4l-2 16M4.5 9h15M3.5 15h15"/>',
  sketch: '<path d="M4.5 19.5l1-4L15.8 5.2a2 2 0 0 1 2.9 0l.1.1a2 2 0 0 1 0 2.9L8.5 18.5z"/><path d="M13.8 7.2l3 3"/>',
  formula: '<path d="M17.5 5h-11l6 7-6 7h11"/>',
  diagram: '<rect x="3.5" y="4" width="7" height="5" rx="1.5"/><rect x="13.5" y="15" width="7" height="5" rx="1.5"/><path d="M7 9v4.5a1.5 1.5 0 0 0 1.5 1.5h5"/>',
  prev: '<path d="M14.5 6.5 9 12l5.5 5.5"/>',
  next: '<path d="M9.5 6.5 15 12l-5.5 5.5"/>',
  alarm: '<circle cx="12" cy="13" r="7"/><path d="M12 9.5V13l2.5 1.5M4.5 5.5l3-2.5M19.5 5.5l-3-2.5"/>',
  hourglass: '<path d="M7 3.5h10M7 20.5h10M8 3.5v3a4 4 0 0 0 8 0v-3M8 20.5v-3a4 4 0 0 1 8 0v3"/>',
  stopwatch: '<circle cx="12" cy="13.5" r="7"/><path d="M12 13.5V10M10 3.5h4M12 3.5v3M18 7l1.5-1.5"/>',
  emoji: `<circle cx="12" cy="12" r="8.5"/><path d="M8.5 14.2a4.2 4.2 0 0 0 7 0"/>${dot(9.3, 10)}${dot(14.7, 10)}`,
}

export type IconName = keyof typeof ICONS

/** An icon as an SVG string (for the editor's own popups and buttons). */
export const iconSvg = (name: IconName): string => icon(name)

function icon(name: IconName): string {
  return (
    '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" ' +
    `stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">${ICONS[name]}</svg>`
  )
}

// -------------------------------------------------------------- placement

/**
 * Places a fixed-position popup under the text at `pos` (left-aligned with
 * it), or above when there is more room there. `shrink`: limit the height to
 * the room available (the popup scrolls) instead of letting it overflow.
 */
export function placePopup(el: HTMLElement, view: EditorView, pos: number, shrink: boolean) {
  let rect: { left: number; top: number; bottom: number }
  try {
    rect = view.coordsAtPos(Math.min(pos, view.state.doc.content.size))
  } catch {
    rect = view.dom.getBoundingClientRect()
  }
  placePopupAt(el, rect, shrink)
}

/** Like placePopup, next to a rectangle on screen (e.g. a chip that was clicked). */
export function placePopupAt(el: HTMLElement, rect: { left: number; top: number; bottom: number }, shrink: boolean) {
  const margin = 8
  const gap = 6
  const vv = window.visualViewport
  const viewTop = vv ? vv.offsetTop : 0
  const viewBottom = vv ? vv.offsetTop + vv.height : window.innerHeight
  const viewWidth = document.documentElement.clientWidth || window.innerWidth

  el.style.maxHeight = ''
  el.style.overflowY = ''
  const height = el.offsetHeight
  const below = viewBottom - rect.bottom - gap - margin
  const above = rect.top - viewTop - gap - margin
  const placeBelow = height <= below || below >= above
  const room = Math.max(placeBelow ? below : above, 96)
  const shown = shrink ? Math.min(height, room) : height
  if (shrink && height > room) {
    el.style.maxHeight = `${room}px`
    // Also popups that otherwise let things stick out (the date picker).
    el.style.overflowY = 'auto'
  }

  const top = placeBelow ? rect.bottom + gap : rect.top - gap - shown
  const left = Math.max(margin, Math.min(rect.left - 10, viewWidth - el.offsetWidth - margin))
  el.style.top = `${Math.round(top)}px`
  el.style.left = `${Math.round(left)}px`
  el.classList.toggle('is-above', !placeBelow)
}

function popup(className: string): HTMLDivElement {
  const el = document.createElement('div')
  el.className = `notter-popup ${className}`
  // Keep the focus in the editor; the click that follows does the work.
  el.addEventListener('mousedown', (event) => event.preventDefault())
  return el
}

// ------------------------------------------------------------------- menu

export interface MenuEntry {
  label: string
  hint: string
  group: string
  icon: IconName
  /** Text shown instead of the icon (an emoji in the emoji list). */
  glyph?: string
}

let menuIds = 0

export class SlashMenu {
  readonly el: HTMLDivElement
  private rows: HTMLElement[] = []
  private headers = new Map<number, HTMLElement>()
  private activeIndex = 0
  private readonly id = `notter-slash-${++menuIds}`

  constructor(private onPick: (index: number) => void) {
    this.el = popup('notter-slash-menu')
    this.el.setAttribute('role', 'listbox')
    this.el.setAttribute('aria-label', 'Insert')
    this.el.addEventListener('click', (event) => {
      const index = this.rowIndex(event.target)
      if (index !== null) this.onPick(index)
    })
    // mousemove rather than mouseenter: rows sliding under a still pointer
    // (keyboard scrolling) must not steal the highlight.
    this.el.addEventListener('mousemove', (event) => {
      const index = this.rowIndex(event.target)
      if (index !== null && index !== this.activeIndex) this.setActive(index, false)
    })
  }

  get active(): number {
    return this.activeIndex
  }

  /** Replaces the rows; group headers are shown when `grouped`. */
  render(entries: MenuEntry[], grouped: boolean) {
    this.el.textContent = ''
    this.rows = []
    this.headers.clear()
    let group = ''
    entries.forEach((entry, index) => {
      if (grouped && entry.group !== group) {
        group = entry.group
        const header = document.createElement('div')
        header.className = 'notter-slash-group'
        header.setAttribute('role', 'presentation')
        header.textContent = group
        this.el.appendChild(header)
        this.headers.set(index, header)
      }
      const row = document.createElement('div')
      row.className = 'notter-slash-item'
      row.id = `${this.id}-${index}`
      row.dataset.index = String(index)
      row.setAttribute('role', 'option')
      const mark = document.createElement('span')
      mark.className = 'notter-slash-icon'
      if (entry.glyph) {
        mark.classList.add('is-glyph')
        mark.textContent = entry.glyph
      } else {
        mark.innerHTML = icon(entry.icon)
      }
      row.appendChild(mark)
      const label = document.createElement('span')
      label.className = 'notter-slash-label'
      label.textContent = entry.label
      const hint = document.createElement('span')
      hint.className = 'notter-slash-hint'
      hint.textContent = entry.hint
      row.append(label, hint)
      this.el.appendChild(row)
      this.rows.push(row)
    })
    this.activeIndex = 0
    this.setActive(0, true)
  }

  move(step: 1 | -1) {
    const n = this.rows.length
    if (n) this.setActive((this.activeIndex + step + n) % n, true)
  }

  destroy() {
    this.el.remove()
  }

  private setActive(index: number, reveal: boolean) {
    this.rows[this.activeIndex]?.classList.remove('is-active')
    this.rows[this.activeIndex]?.setAttribute('aria-selected', 'false')
    this.activeIndex = index
    const row = this.rows[index]
    if (!row) return
    row.classList.add('is-active')
    row.setAttribute('aria-selected', 'true')
    this.el.setAttribute('aria-activedescendant', row.id)
    if (reveal) this.reveal(index)
  }

  /** Scrolls the menu (only the menu) so the row, and its group header, are visible. */
  private reveal(index: number) {
    const row = this.rows[index]
    const top = (this.headers.get(index) ?? row).offsetTop
    const bottom = row.offsetTop + row.offsetHeight
    if (top < this.el.scrollTop) this.el.scrollTop = index === 0 ? 0 : top
    else if (bottom > this.el.scrollTop + this.el.clientHeight) this.el.scrollTop = bottom - this.el.clientHeight + 5
  }

  private rowIndex(target: EventTarget | null): number | null {
    const row = target instanceof Element ? target.closest<HTMLElement>('.notter-slash-item') : null
    return row ? Number(row.dataset.index) : null
  }
}

// ------------------------------------------------------------ date picker

const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday']

const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate())
const addDays = (d: Date, n: number) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n)
const daysInMonth = (year: number, month: number) => new Date(year, month + 1, 0).getDate()
const sameDay = (a: Date, b: Date) =>
  a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate()

function addMonths(d: Date, n: number): Date {
  const first = new Date(d.getFullYear(), d.getMonth() + n, 1)
  const day = Math.min(d.getDate(), daysInMonth(first.getFullYear(), first.getMonth()))
  return new Date(first.getFullYear(), first.getMonth(), day)
}

export interface DatePickerOptions {
  weekStartsOn: 0 | 1
  /** The day (at the time, when picking one), and the repeat rule picked ("" none). */
  onPick: (date: Date, repeat: string) => void
  onCancel: () => void
  /** For tests. */
  today?: Date
  /** The day shown and selected at first (default: today). */
  initial?: Date
  /**
   * Pick a time too (reminders), starting at `hour`:`minute`, shown with
   * `format` (dateformat.ts tokens). A click on a day then only selects it;
   * the "Set" button or Enter picks. Typing digits sets the time ("930" is
   * 9:30, "1745" 17:45), + and - move it by 15 minutes.
   */
  time?: { hour: number; minute: number; format: string }
  /**
   * Offer a repeat rule too (reminders), starting at `value` ("every week",
   * "" for none). One written by hand that isn't offered shows as its own choice.
   */
  repeat?: { value: string }
  /** Shows a "Remove" button (changing a reminder or countdown that's there). */
  onRemove?: () => void
  /** Label of the picker (default "Choose a date"). */
  label?: string
}

/** Repeat rules offered: (rule as written, button). */
const REPEAT_CHOICES: [string, string][] = [
  ['', 'Never'],
  ['every day', 'Daily'],
  ['every weekday', 'Weekdays'],
  ['every week', 'Weekly'],
  ['every month', 'Monthly'],
  ['every year', 'Yearly'],
]

/** Times offered as one-click buttons when a time is picked too. */
const TIME_PRESETS: [number, number][] = [
  [9, 0],
  [12, 0],
  [18, 0],
  [21, 0],
]

const pad2 = (n: number) => String(n).padStart(2, '0')

/** Typed digits as a time: "9" 9:00, "93" 9:30, "930" 9:30, "1745" 17:45; null if it can't be one. */
export function typedTime(digits: string): [number, number] | null {
  const n = (from: number, to = from + 1) => Number(digits.slice(from, to))
  const ok = (h: number, m: number): [number, number] | null => (h < 24 && m < 60 ? [h, m] : null)
  switch (digits.length) {
    case 1:
      return ok(n(0), 0)
    case 2:
      return ok(n(0, 2), 0) ?? ok(n(0), n(1) * 10)
    case 3:
      return ok(n(0), n(1, 3)) ?? ok(n(0, 2), n(2) * 10)
    case 4:
      return ok(n(0, 2), n(2, 4))
    default:
      return null
  }
}

/** A compact month calendar (optionally with a time). The active day starts at today. */
export class DatePicker {
  readonly el: HTMLDivElement
  private active: Date
  private readonly today: Date
  private readonly title: HTMLElement
  private readonly grid: HTMLElement
  private minutes = 0
  private typed = ''
  private timeValue: HTMLElement | null = null
  private repeat = ''

  constructor(private options: DatePickerOptions) {
    this.today = startOfDay(options.today ?? new Date())
    this.active = options.initial ? startOfDay(options.initial) : this.today
    if (options.time) this.minutes = options.time.hour * 60 + options.time.minute
    this.repeat = options.repeat?.value ?? ''
    this.el = popup('notter-date-picker')
    this.el.setAttribute('role', 'dialog')
    this.el.setAttribute('aria-label', options.label ?? 'Choose a date')

    const head = document.createElement('div')
    head.className = 'notter-date-head'
    this.title = document.createElement('div')
    this.title.className = 'notter-date-title'
    this.title.setAttribute('aria-live', 'polite')
    head.append(this.navButton('prev', 'Previous month', -1), this.title, this.navButton('next', 'Next month', 1))

    this.grid = document.createElement('div')
    this.grid.className = 'notter-date-grid'
    this.grid.setAttribute('role', 'grid')

    const foot = document.createElement('div')
    foot.className = 'notter-date-foot'
    const todayButton = this.button('notter-date-today', 'Today')
    todayButton.addEventListener('click', () => (options.time ? this.go(this.today) : this.options.onPick(this.today, this.repeat)))
    foot.append(todayButton)

    this.grid.addEventListener('click', (event) => {
      const cell = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-date]') : null
      if (!cell) return
      const [y, m, d] = cell.dataset.date!.split('-').map(Number)
      // With a time, a click only selects the day ("Set" picks).
      if (options.time) this.go(new Date(y, m - 1, d))
      else this.options.onPick(new Date(y, m - 1, d), this.repeat)
    })

    this.el.append(head, this.grid)
    if (options.time) this.el.append(this.timeRow(options.time.format))
    if (options.repeat) this.el.append(this.repeatRow())
    if (options.time || options.onRemove) {
      foot.classList.add('has-actions')
      if (options.onRemove) {
        const remove = this.button('notter-date-remove', 'Remove')
        remove.addEventListener('click', () => this.options.onRemove?.())
        foot.prepend(remove)
      }
      if (options.time) {
        const set = this.button('notter-date-set', 'Set')
        set.addEventListener('click', () => this.options.onPick(this.picked, this.repeat))
        foot.append(set)
      }
    }
    this.el.append(foot)
    this.render()
    this.renderRepeat()
  }

  get activeDate(): Date {
    return this.active
  }

  /** The selected day, at the selected time (when picking a time). */
  get picked(): Date {
    const d = new Date(this.active)
    d.setHours(Math.floor(this.minutes / 60), this.minutes % 60, 0, 0)
    return d
  }

  /** "Time [-] 9:00 [+]" and buttons for common times. */
  private timeRow(format: string): HTMLElement {
    const row = document.createElement('div')
    row.className = 'notter-date-time'
    const label = document.createElement('span')
    label.className = 'notter-date-time-label'
    label.textContent = 'Time'
    const step = (sign: 1 | -1, text: string, aria: string) => {
      const b = this.button('notter-date-step', text)
      b.setAttribute('aria-label', aria)
      b.addEventListener('click', () => this.stepTime(sign))
      return b
    }
    this.timeValue = document.createElement('span')
    this.timeValue.className = 'notter-date-time-value'
    this.timeValue.setAttribute('aria-live', 'polite')
    const presets = document.createElement('div')
    presets.className = 'notter-date-presets'
    for (const [h, m] of TIME_PRESETS) {
      const b = this.button('notter-date-preset', formatDate(new Date(2000, 0, 1, h, m), format))
      b.dataset.time = `${pad2(h)}:${pad2(m)}`
      b.addEventListener('click', () => this.setTime(h * 60 + m))
      presets.append(b)
    }
    const line = document.createElement('div')
    line.className = 'notter-date-time-line'
    line.append(label, step(-1, '−', '15 minutes earlier'), this.timeValue, step(1, '+', '15 minutes later'))
    row.append(line, presets)
    return row
  }

  /** "Repeat" and a button per rule. */
  private repeatRow(): HTMLElement {
    const row = document.createElement('div')
    row.className = 'notter-date-repeat'
    const label = document.createElement('span')
    label.className = 'notter-date-time-label'
    label.textContent = 'Repeat'
    const choices = document.createElement('div')
    choices.className = 'notter-date-presets notter-date-repeats'
    const offered = REPEAT_CHOICES.some(([rule]) => rule === this.repeat)
    const all = offered ? REPEAT_CHOICES : [...REPEAT_CHOICES, [this.repeat, this.repeat.replace(/^every /, 'Every ')] as [string, string]]
    for (const [rule, text] of all) {
      const b = this.button('notter-date-preset', text)
      b.dataset.repeat = rule
      b.addEventListener('click', () => {
        this.repeat = rule
        this.renderRepeat()
      })
      choices.append(b)
    }
    row.append(label, choices)
    return row
  }

  private renderRepeat() {
    for (const b of this.el.querySelectorAll<HTMLElement>('[data-repeat]')) {
      b.classList.toggle('is-active', b.dataset.repeat === this.repeat)
    }
  }

  private setTime(minutes: number) {
    this.minutes = ((minutes % 1440) + 1440) % 1440
    this.renderTime()
  }

  /** ±15 minutes, to the quarter hour. */
  private stepTime(sign: 1 | -1) {
    this.typed = ''
    const base = sign > 0 ? Math.floor(this.minutes / 15) * 15 : Math.ceil(this.minutes / 15) * 15
    this.setTime(base + sign * 15)
  }

  private renderTime() {
    const format = this.options.time?.format ?? 'HH:mm'
    if (this.timeValue) this.timeValue.textContent = formatDate(this.picked, format)
    for (const b of this.el.querySelectorAll<HTMLElement>('.notter-date-preset')) {
      b.classList.toggle('is-active', b.dataset.time === `${pad2(Math.floor(this.minutes / 60))}:${pad2(this.minutes % 60)}`)
    }
  }

  /** Digits, Backspace, + and - change the time. */
  private timeKey(event: KeyboardEvent): boolean {
    if (/^[0-9]$/.test(event.key)) {
      const next = this.typed.length >= 4 ? event.key : this.typed + event.key
      const t = typedTime(next) ?? typedTime(event.key)
      if (!t) return true
      this.typed = typedTime(next) ? next : event.key
      this.setTime(t[0] * 60 + t[1])
      return true
    }
    if (event.key === 'Backspace' && this.typed) {
      this.typed = this.typed.slice(0, -1)
      const t = this.typed ? typedTime(this.typed) : null
      if (t) this.setTime(t[0] * 60 + t[1])
      return true
    }
    if (event.key === '+' || event.key === '=') {
      this.stepTime(1)
      return true
    }
    if (event.key === '-') {
      this.stepTime(-1)
      return true
    }
    return false
  }

  /** Keys forwarded by the editor while the picker is open. Returns true when handled. */
  onKeyDown(event: KeyboardEvent): boolean {
    if (event.ctrlKey || event.metaKey || event.altKey) return false
    if (this.options.time && this.timeKey(event)) return true
    switch (event.key) {
      case 'ArrowLeft':
        return this.go(addDays(this.active, -1))
      case 'ArrowRight':
        return this.go(addDays(this.active, 1))
      case 'ArrowUp':
        return this.go(addDays(this.active, -7))
      case 'ArrowDown':
        return this.go(addDays(this.active, 7))
      case 'PageUp':
        return this.go(addMonths(this.active, event.shiftKey ? -12 : -1))
      case 'PageDown':
        return this.go(addMonths(this.active, event.shiftKey ? 12 : 1))
      case 'Home':
        return this.go(this.today)
      case 'Enter':
        this.options.onPick(this.options.time ? this.picked : this.active, this.repeat)
        return true
      case 'Escape':
        event.stopPropagation() // just close the picker, nothing else
        this.options.onCancel()
        return true
      default:
        return false
    }
  }

  destroy() {
    this.el.remove()
  }

  private go(date: Date): true {
    this.active = date
    this.render()
    return true
  }

  private button(className: string, label: string): HTMLButtonElement {
    const b = document.createElement('button')
    b.type = 'button'
    b.tabIndex = -1
    b.className = className
    b.textContent = label
    return b
  }

  private navButton(iconName: IconName, label: string, step: 1 | -1): HTMLButtonElement {
    const b = this.button('notter-date-nav', '')
    b.innerHTML = icon(iconName)
    b.setAttribute('aria-label', label)
    b.addEventListener('click', () => this.go(addMonths(this.active, step)))
    return b
  }

  private render() {
    const { weekStartsOn } = this.options
    const year = this.active.getFullYear()
    const month = this.active.getMonth()
    this.title.textContent = formatDate(this.active, 'MMMM YYYY')

    const cells: HTMLElement[] = []
    for (let i = 0; i < 7; i++) {
      const wd = document.createElement('div')
      wd.className = 'notter-date-wd'
      wd.setAttribute('role', 'columnheader')
      const name = WEEKDAYS[(i + weekStartsOn) % 7]
      wd.textContent = name[0]
      wd.title = name
      cells.push(wd)
    }
    // Six weeks, starting on the week that holds the 1st.
    const first = new Date(year, month, 1)
    const start = addDays(first, -((first.getDay() - weekStartsOn + 7) % 7))
    for (let i = 0; i < 42; i++) {
      const day = addDays(start, i)
      const b = this.button('notter-date-day', String(day.getDate()))
      b.dataset.date = formatDate(day, 'YYYY-M-D')
      b.setAttribute('role', 'gridcell')
      b.setAttribute('aria-label', formatDate(day, 'dddd, D MMMM YYYY'))
      if (day.getMonth() !== month) b.classList.add('is-outside')
      if (sameDay(day, this.today)) {
        b.classList.add('is-today')
        b.setAttribute('aria-current', 'date')
      }
      if (sameDay(day, this.active)) {
        b.classList.add('is-active')
        b.setAttribute('aria-selected', 'true')
      }
      cells.push(b)
    }
    this.grid.replaceChildren(...cells)
    this.renderTime()
  }
}
