// Reminders (⏰ 2026-12-01 09:00, also repeating: 🔁 every week), countdowns
// (⏳ 2026-12-25 18:00) and "days since" counters (⏱ 2026-01-01) in the editor.
// The syntax (the same as the Rust core's) is in whenscan.ts; nothing counts
// in code or in the text of Markdown links, and a reminder on a checklist
// item is done once the box is ticked.
//
// Shown with decorations only, so the note keeps exactly the text above.
// Away from the caret the text is hidden and a chip shows it readably
// ("⏰ Tue 1 Dec, 9:00", "⏰ Wed 2 Dec, 8:00 🔁 daily", "⏳ Fri 25 Dec, 18:00 ·
// 16d 4h 23m 10s", "⏱ since 1 Jan · 342 days"); with the caret next to it the
// text shows, to edit by hand. Clicking (or tapping) a chip opens the date
// (and time, and repeat) picker to change it. /remind, /countdown and /since
// (slash.ts) open the picker to insert one at the caret. A repeating reminder
// on a plain line shows its next time; on a checklist line it's a to-do, and
// ticking the box writes its next time and unticks it (one undo step). A
// countdown's time
// left ticks every second (only that text changes); chips are redrawn when a
// reminder becomes overdue, a countdown gets under a day or reaches zero, and
// after midnight.

import './reminders.css'
import { Extension, type Editor } from '@tiptap/core'
import type { Node as PMNode } from '@tiptap/pm/model'
import { Plugin, PluginKey, type EditorState, type Selection, type Transaction } from '@tiptap/pm/state'
import { Decoration, DecorationSet, type EditorView } from '@tiptap/pm/view'
import { formatDate } from './dateformat'
import { blockText } from './notelinks'
import { DatePicker, placePopup, placePopupAt } from './slash-ui'
import {
  COUNTDOWN,
  DEFAULT_HOUR,
  REMINDER,
  REPEAT,
  SINCE,
  countdownDay,
  countdownLeft,
  countdownText,
  nextTime,
  nextTimeAfter,
  reminderLabel,
  reminderText,
  repeatShort,
  repeatText,
  scanWhen,
  shortTimeFormat,
  sinceLabel,
  sinceText,
  type WhenKind,
} from './whenscan'

export * from './whenscan'

// ------------------------------------------------------------- decorations

export interface ReminderHost {
  options(): { weekStartsOn: 0 | 1; timeFormat: string }
  /** A reminder was set or changed with the picker (e.g. to ask for the notification permission). */
  onReminderSet?: () => void
}

interface WhenState {
  set: DecorationSet
  /** When the chips next look different (a reminder goes off, the day changes). */
  next: number
}

export const remindersKey = new PluginKey<WhenState>('notterReminders')

/** Is the textblock at `pos` the line of a checklist item (ticked, with `ticked`)? */
function inTaskItem(doc: PMNode, pos: number, ticked = false): boolean {
  const $pos = doc.resolve(pos)
  const parent = $pos.parent
  return parent.type.name === 'taskItem' && $pos.index() === 0 && (!ticked || parent.attrs.checked === true)
}

const nextMidnight = (now: Date) => new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1).getTime()

function blockDecorations(
  doc: PMNode,
  block: PMNode,
  pos: number,
  host: ReminderHost,
  now: Date,
  next: { at: number },
): Decoration[] {
  const { text } = blockText(block)
  const marks = scanWhen(text)
  if (!marks.length) return []
  const start = pos + 1
  const done = inTaskItem(doc, pos, true)
  const todo = inTaskItem(doc, pos)
  const timeFormat = host.options().timeFormat
  const out: Decoration[] = []
  for (const m of marks) {
    let label: string
    let state = ''
    let title: string
    let at: number | undefined
    if (m.kind === 'reminder') {
      // A repeating one on a plain line: its next time.
      const shown = m.repeat && !todo ? nextTime(m.repeat, m.date, now) : m.date
      const rule = m.repeat ? ` ${REPEAT} ${repeatShort(m.repeat)}` : ''
      label = `${REMINDER} ${reminderLabel(shown, now, timeFormat)}${rule}`
      const when = formatDate(shown, `dddd D MMMM YYYY [at] ${shortTimeFormat(timeFormat)}`)
      if (done) {
        state = 'is-done'
        title = `Done (was ${when})`
      } else if (shown.getTime() <= now.getTime()) {
        state = 'is-overdue'
        title = `Overdue: ${when}`
      } else {
        title = `${m.repeat && !todo ? 'Next reminder' : 'Reminder'}: ${when}`
        next.at = Math.min(next.at, shown.getTime())
      }
      if (m.repeat) title += ` · repeats ${repeatText(m.repeat)}${todo ? ' (ticking it moves it to the next time)' : ''}`
    } else if (m.kind === 'since') {
      label = `${SINCE} ${sinceLabel(m.date, now)}`
      title = `Days since ${formatDate(m.date, 'dddd D MMMM YYYY')}`
    } else {
      at = m.date.getTime()
      label = `${COUNTDOWN} ${countdownDay(m.date, m.timed, now, timeFormat)}`
      const left = at - now.getTime()
      state = left <= 0 ? 'is-past' : left <= DAY ? 'is-soon' : ''
      if (left > DAY) next.at = Math.min(next.at, at - DAY)
      if (left > 0) next.at = Math.min(next.at, at)
      const day = formatDate(m.date, 'dddd D MMMM YYYY')
      title = `Countdown to ${m.timed ? `${day} at ${formatDate(m.date, shortTimeFormat(timeFormat))}` : day}`
    }
    const kind = m.kind
    const from = start + m.from
    const to = start + m.to
    // The text itself (hidden unless the caret is next to it).
    out.push(Decoration.inline(from, to, { class: 'notter-when-raw' }, { when: true }))
    out.push(
      Decoration.widget(
        from,
        (view, getPos) => chip(view, getPos, { kind, label, state, title, at }),
        { key: `when|${kind}|${label}|${state}|${at ?? ''}`, ignoreSelection: true, whenChip: true, side: -1 },
      ),
    )
  }
  return out
}

interface ChipInfo {
  kind: WhenKind
  label: string
  /** is-overdue, is-done (reminders), is-soon, is-past (countdowns) or "". */
  state: string
  title: string
  /** A countdown's moment (ms): the time left after the label, ticking. */
  at?: number
}

const DAY = 86_400_000
/** The ticking part of a countdown chip. */
const LEFT_CLASS = 'notter-when-left'

/** Sets each countdown chip's time left (each second). */
function tick(chips: HTMLCollectionOf<Element>, now: Date) {
  for (const el of chips) {
    const at = Number((el as HTMLElement).dataset.at)
    const text = countdownLeft(new Date(at), now)
    if (el.textContent !== text) el.textContent = text
  }
}

/** The chip shown instead of the text. A click opens the picker (see WhenPicker). */
function chip(view: EditorView, getPos: () => number | undefined, info: ChipInfo): HTMLElement {
  const el = document.createElement('span')
  el.className = `notter-when notter-when-${info.kind}${info.state ? ` ${info.state}` : ''}`
  el.contentEditable = 'false'
  el.setAttribute('role', 'button')
  el.title = view.editable ? `${info.title} · click to change` : info.title
  el.textContent = info.label
  if (info.at !== undefined) {
    const left = document.createElement('span')
    left.className = LEFT_CLASS
    left.dataset.at = String(info.at)
    left.textContent = countdownLeft(new Date(info.at), new Date())
    el.append(' · ', left)
  }
  // Keep the caret (and, on a phone, the keyboard) where it is.
  el.addEventListener('mousedown', (event) => event.preventDefault())
  el.addEventListener('click', (event) => {
    event.preventDefault()
    event.stopPropagation()
    const pos = getPos()
    if (pos === undefined || !view.editable) return
    pickers.get(view)?.openAt(pos, el)
  })
  return el
}

function allDecorations(state: EditorState, host: ReminderHost, now: Date): WhenState {
  const decos: Decoration[] = []
  const next = { at: nextMidnight(now) }
  state.doc.descendants((node, pos) => {
    if (!node.isTextblock) return true
    if (!node.type.spec.code) decos.push(...blockDecorations(state.doc, node, pos, host, now, next))
    return false
  })
  return { set: DecorationSet.create(state.doc, decos), next: next.at }
}

/** Ranges of the new document touched by the transaction (null: anything may have changed). */
export function changedRanges(tr: Transaction): [number, number][] | null {
  const ranges: [number, number][] = []
  for (let i = 0; i < tr.steps.length; i++) {
    const step = tr.steps[i] as unknown as { from?: unknown; to?: unknown; pos?: unknown }
    const rest = tr.mapping.slice(i)
    if (typeof step.from === 'number' && typeof step.to === 'number') {
      ranges.push([rest.map(step.from, -1), rest.map(step.to, 1)])
    } else if (typeof step.pos === 'number') {
      ranges.push([rest.map(step.pos, -1), rest.map(step.pos + 1, 1)])
    } else return null
  }
  return ranges
}

/** Pickers by editor view (chips find theirs here). */
const pickers = new WeakMap<EditorView, WhenPicker>()

function decorationsPlugin(host: ReminderHost, picker: WhenPicker): Plugin<WhenState> {
  let active: { set: DecorationSet; from: number; to: number; out: DecorationSet } | null = null
  return new Plugin<WhenState>({
    key: remindersKey,
    state: {
      init: (_config, state) => allDecorations(state, host, new Date()),
      apply(tr, value, _old, state) {
        if (tr.getMeta(remindersKey)?.refresh) return allDecorations(state, host, new Date())
        if (!tr.docChanged) return value
        const ranges = changedRanges(tr)
        if (!ranges) return allDecorations(state, host, new Date())
        const now = new Date()
        const next = { at: value.next }
        let set = value.set.map(tr.mapping, tr.doc)
        const blocks = new Map<number, PMNode>()
        const size = state.doc.content.size
        for (const [from, to] of ranges) {
          state.doc.nodesBetween(Math.max(0, from - 1), Math.min(size, to + 1), (node, pos) => {
            if (!node.isTextblock) return true
            blocks.set(pos, node)
            return false
          })
        }
        for (const [pos, node] of blocks) {
          const start = pos + 1
          set = set.remove(set.find(start, start + node.content.size))
          if (!node.type.spec.code) set = set.add(state.doc, blockDecorations(state.doc, node, pos, host, now, next))
        }
        return { set, next: next.at }
      },
    },
    props: {
      decorations(state: EditorState) {
        const { set } = remindersKey.getState(state)!
        const { from, to } = state.selection
        if (active && active.set === set && active.from === from && active.to === to) return active.out
        // Next to the caret (or one character away, so arrowing in reveals it
        // first): the text instead of the chip, to edit it.
        const near = set.find(from - 1, to + 1, (spec) => spec.when === true)
        let out = set
        if (near.length) {
          const chips = near.flatMap((d) => set.find(d.from, d.from, (spec) => spec.whenChip === true))
          out = set.remove(chips).add(
            state.doc,
            near.map((d) => Decoration.inline(d.from, d.to, { class: 'notter-when-raw is-editing' })),
          )
        }
        active = { set, from, to, out }
        return out
      },
      handleKeyDown: (_view, event) => picker.onKeyDown(event),
      handleDOMEvents: {
        blur: () => {
          picker.closeIfFromCaret()
          return false
        },
      },
    },
    view: (view) => {
      pickers.set(view, picker)
      picker.attach(view)
      // Each second: countdowns tick, and the chips are redrawn when a
      // reminder goes off, a countdown gets close or ends, or the day changes.
      // (Timers in hidden windows may run late or pause; that's fine.)
      const left = view.dom.getElementsByClassName(LEFT_CLASS)
      const check = () => {
        if (view.isDestroyed || document.visibilityState === 'hidden') return
        const st = remindersKey.getState(view.state)
        if (st && Date.now() >= st.next) view.dispatch(view.state.tr.setMeta(remindersKey, { refresh: true }).setMeta('addToHistory', false))
        if (left.length) tick(left, new Date())
      }
      const timer = setInterval(check, 1000)
      const onVisible = () => document.visibilityState === 'visible' && check()
      document.addEventListener('visibilitychange', onVisible)
      return {
        update: (v) => picker.update(v),
        destroy: () => {
          clearInterval(timer)
          document.removeEventListener('visibilitychange', onVisible)
          picker.close()
          pickers.delete(view)
        },
      }
    },
  })
}

// ------------------------------------------------------------------- picker

/** Where the picker writes: a marker to change, or the caret to insert at. */
interface Target {
  kind: WhenKind
  /** A reminder's repeat rule as written ("" none). */
  repeat: string
  /** The marker's text (changing one), or null (inserting at the caret). */
  range: { from: number; to: number } | null
  doc: PMNode
  selection: Selection
  /** Opened from a chip (else from the caret, with the editor focused). */
  chip: HTMLElement | null
}

/** The date and time picker for reminders and countdowns. */
class WhenPicker {
  private view: EditorView | null = null
  private picker: DatePicker | null = null
  private target: Target | null = null
  private listening = false

  constructor(private host: ReminderHost) {}

  attach(view: EditorView) {
    this.view = view
  }

  /** /remind, /countdown, /since: a new one at the caret. */
  openNew(kind: WhenKind) {
    const view = this.view
    if (!view || view.isDestroyed || !view.editable) return
    const now = new Date()
    let initial = now
    let hour = now.getHours() + 1
    if (hour > 23) {
      initial = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1)
      hour = DEFAULT_HOUR
    }
    this.open({ kind, repeat: '', range: null, doc: view.state.doc, selection: view.state.selection, chip: null }, initial, hour, 0, false)
  }

  /**
   * A smart date (smartdates-ext.ts): the picker for `kind` at that date, to
   * replace `from`..`to` (the date as written) with the pill's text.
   */
  openReplacing(kind: WhenKind, from: number, to: number, date: Date, timed: boolean, anchor: HTMLElement) {
    const view = this.view
    if (!view || view.isDestroyed || !view.editable) return
    const hour = timed ? date.getHours() : kind === 'reminder' ? DEFAULT_HOUR : 0
    const minute = timed ? date.getMinutes() : 0
    const target = { kind, repeat: '', range: { from, to }, doc: view.state.doc, selection: view.state.selection, chip: anchor }
    this.open(target, date, hour, minute, false)
  }

  /** A click on a chip: change the marker whose widget is at `pos`. */
  openAt(pos: number, chipEl: HTMLElement) {
    const view = this.view
    if (!view || view.isDestroyed || !view.editable) return
    const $pos = view.state.doc.resolve(pos)
    const block = $pos.parent
    if (!block.isTextblock) return
    const offset = $pos.parentOffset
    const mark = scanWhen(blockText(block).text).find((m) => m.from === offset)
    if (!mark) return
    const start = pos - offset
    this.open(
      {
        kind: mark.kind,
        repeat: mark.repeat ? repeatText(mark.repeat) : '',
        range: { from: start + mark.from, to: start + mark.to },
        doc: view.state.doc,
        selection: view.state.selection,
        chip: chipEl,
      },
      mark.date,
      mark.date.getHours(),
      mark.date.getMinutes(),
      true,
    )
  }

  private open(target: Target, initial: Date, hour: number, minute: number, existing: boolean) {
    this.close()
    const view = this.view!
    const { weekStartsOn, timeFormat } = this.host.options()
    this.target = target
    this.picker = new DatePicker({
      weekStartsOn,
      initial,
      label: { reminder: 'Remind me on', countdown: 'Count down to', since: 'Count the days since' }[target.kind],
      // Counters are by the day: one click picks.
      time: target.kind === 'since' ? undefined : { hour, minute, format: shortTimeFormat(timeFormat) },
      repeat: target.kind === 'reminder' ? { value: target.repeat } : undefined,
      onPick: (date, repeat) => this.write(date, repeat),
      onRemove: existing ? () => this.remove() : undefined,
      onCancel: () => this.close(),
    })
    this.picker.el.classList.add(`notter-when-picker-${target.kind}`)
    document.body.appendChild(this.picker.el)
    this.listen(true)
    this.reposition()
    if (target.chip) {
      // Opened by a click, maybe without the editor focused: a click
      // elsewhere closes it, and the keys work too.
      setTimeout(() => {
        if (this.target !== target) return
        document.addEventListener('mousedown', this.outside, true)
        document.addEventListener('keydown', this.keys, true)
      })
    }
  }

  close() {
    if (!this.picker) return
    this.picker.destroy()
    this.picker = null
    this.target = null
    this.listen(false)
    document.removeEventListener('mousedown', this.outside, true)
    document.removeEventListener('keydown', this.keys, true)
  }

  /** The editor lost the focus: closes a picker opened from the caret. */
  closeIfFromCaret() {
    if (this.target && !this.target.chip) this.close()
  }

  /**
   * Any edit closes the picker (positions would be stale), and so does moving
   * the caret when it was opened at the caret. (Opened from a chip, a click
   * elsewhere closes it; a tap may move the caret on its way.)
   */
  update(view: EditorView) {
    const t = this.target
    if (t && (view.state.doc !== t.doc || (!t.chip && !view.state.selection.eq(t.selection)))) this.close()
  }

  onKeyDown(event: KeyboardEvent): boolean {
    return this.picker ? this.picker.onKeyDown(event) : false
  }

  private outside = (event: MouseEvent) => {
    if (this.picker && !(event.target instanceof Node && this.picker.el.contains(event.target))) this.close()
  }

  /** Keys while the editor doesn't have the focus (picker opened from a chip). */
  private keys = (event: KeyboardEvent) => {
    if (!this.picker || (this.view && this.view.hasFocus())) return
    if (this.picker.onKeyDown(event)) {
      event.preventDefault()
      event.stopPropagation()
    }
  }

  private write(date: Date, repeat: string) {
    const view = this.view
    const t = this.target
    if (!view || !t || view.isDestroyed) return this.close()
    const text = t.kind === 'reminder' ? reminderText(date, repeat) : t.kind === 'countdown' ? countdownText(date) : sinceText(date)
    this.close()
    const { state } = view
    let tr = state.tr
    if (t.range) {
      tr = tr.insertText(text, t.range.from, t.range.to)
    } else {
      // At the caret: apart from the words around it.
      const { from, to, $from } = state.selection
      const before = $from.parent.textBetween(Math.max(0, $from.parentOffset - 1), $from.parentOffset, '\n', '\n')
      const $to = state.doc.resolve(to)
      const after = $to.parent.textBetween($to.parentOffset, Math.min($to.parent.content.size, $to.parentOffset + 1), '\n', '\n')
      const lead = before && !/\s/.test(before) ? ' ' : ''
      const tail = after && !/\s/.test(after) ? ' ' : ''
      tr = tr.insertText(lead + text + tail, from, to)
      tr.scrollIntoView()
    }
    view.dispatch(tr)
    if (!t.chip) view.focus()
    if (t.kind !== 'since') this.host.onReminderSet?.()
  }

  /** "Remove": deletes the marker (and a space before it). */
  private remove() {
    const view = this.view
    const t = this.target
    this.close()
    if (!view || !t?.range || view.isDestroyed) return
    let { from, to } = t.range
    const $from = view.state.doc.resolve(from)
    const before = $from.parent.textBetween(Math.max(0, $from.parentOffset - 1), $from.parentOffset, '\n', '\n')
    if (before === ' ') from -= 1
    else {
      const $to = view.state.doc.resolve(to)
      const after = $to.parent.textBetween($to.parentOffset, Math.min($to.parent.content.size, $to.parentOffset + 1), '\n', '\n')
      if (after === ' ') to += 1
    }
    view.dispatch(view.state.tr.delete(from, to))
  }

  private listen(on: boolean) {
    if (on === this.listening) return
    this.listening = on
    if (on) {
      window.addEventListener('scroll', this.reposition, true)
      window.addEventListener('resize', this.reposition)
      window.visualViewport?.addEventListener('resize', this.reposition)
    } else {
      window.removeEventListener('scroll', this.reposition, true)
      window.removeEventListener('resize', this.reposition)
      window.visualViewport?.removeEventListener('resize', this.reposition)
    }
  }

  private reposition = () => {
    const view = this.view
    const t = this.target
    if (!view || view.isDestroyed || !this.picker || !t) return
    // At most as tall as the room there (a phone's keyboard may take half the
    // screen): it scrolls, with its buttons kept in view (reminders.css).
    if (t.chip?.isConnected) placePopupAt(this.picker.el, t.chip.getBoundingClientRect(), true)
    else placePopup(this.picker.el, view, t.range?.from ?? t.selection.from, true)
  }
}

// ------------------------------------------------------- repeating to-dos

/**
 * Ticking a checklist item with a repeating reminder: writes its next time
 * (after now, or after the one written if that's still to come) and unticks
 * it, in the same undo step. Only boxes ticked by this change count.
 */
function repeatingTodos(): Plugin {
  return new Plugin({
    key: new PluginKey('notterRepeatingTodos'),
    appendTransaction(transactions, oldState, newState) {
      if (!transactions.some((tr) => tr.docChanged)) return null
      // Undo and redo put back what was there (also a ticked box): not a tick.
      if (transactions.some((tr) => tr.getMeta('history$') || tr.getMeta('addToHistory') === false)) return null
      const now = new Date()
      let tr: Transaction | null = null
      newState.doc.descendants((node, pos) => {
        if (node.type.name !== 'taskItem') return true
        const line = node.firstChild
        if (node.attrs.checked !== true || !line?.isTextblock) return true
        // The same item, unticked before this change? (Not one pasted, moved
        // or written in its place: those map onto another item, or nowhere.)
        let oldPos = pos
        for (let i = transactions.length - 1; i >= 0; i--) {
          const r = transactions[i].mapping.invert().mapResult(oldPos, -1)
          if (r.deleted) return true
          oldPos = r.pos
        }
        const before = oldState.doc.nodeAt(oldPos)
        if (before?.type.name !== 'taskItem' || before.attrs.checked !== false || !before.content.eq(node.content)) return true
        const marks = scanWhen(blockText(line).text).filter((m) => m.kind === 'reminder' && m.repeat)
        if (!marks.length) return true
        tr ??= newState.tr
        const start = pos + 2
        for (const m of marks.reverse()) {
          const after = m.date.getTime() > now.getTime() ? m.date : now
          const next = nextTimeAfter(m.repeat!, m.date, after)
          tr.insertText(reminderText(next, repeatText(m.repeat!), m.timed), tr.mapping.map(start + m.from), tr.mapping.map(start + m.to))
        }
        tr.setNodeMarkup(tr.mapping.map(pos), undefined, { ...node.attrs, checked: false })
        return false
      })
      return tr
    },
  })
}

// ---------------------------------------------------------------- extension

export interface Reminders {
  extension: Extension
  /** Opens the picker to insert a reminder, countdown or counter at the caret (/remind, /countdown, /since). */
  open(kind: WhenKind): void
  /** Opens the picker for `kind` at a date written in the note (`from`..`to`), to replace it. */
  openReplacing(kind: WhenKind, from: number, to: number, date: Date, timed: boolean, anchor: HTMLElement): void
  /** Redraws the chips (e.g. after the time format changed). */
  refresh(): void
  /** Closes the picker. */
  close(): void
}

export function createReminders(host: ReminderHost): Reminders {
  const picker = new WhenPicker(host)
  let editor: Editor | null = null
  const extension = Extension.create({
    name: 'notterReminders',
    // With the slash menu (1100) and link popups (1050): the open picker gets
    // Enter, the arrows and digits before the other keymaps.
    priority: 1060,
    addProseMirrorPlugins() {
      editor = this.editor
      return [decorationsPlugin(host, picker), repeatingTodos()]
    },
  })
  return {
    extension,
    open: (kind) => picker.openNew(kind),
    openReplacing: (kind, from, to, date, timed, anchor) => picker.openReplacing(kind, from, to, date, timed, anchor),
    refresh: () => {
      const view = editor?.view
      if (view && !view.isDestroyed) view.dispatch(view.state.tr.setMeta(remindersKey, { refresh: true }).setMeta('addToHistory', false))
    },
    close: () => picker.close(),
  }
}
