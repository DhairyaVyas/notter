// Smart dates in the editor: dates written in words or numbers ("25 Dec 5pm",
// "next Friday", "25/12/2026", see smartdates.ts) get a faint dotted
// underline. A click (or tap) on one opens a small menu: Remind Me, Count
// Down, Days Since. Each opens the date picker (reminders.ts) set to that
// date; picking replaces the words with the pill's text ("⏰ 2026-12-25
// 17:00"). Decorations only: the note's text changes only when a choice is
// made. Not in code, links, [[note links]], the title, or pills already there.

import { Extension } from '@tiptap/core'
import type { Node as PMNode } from '@tiptap/pm/model'
import { Plugin, PluginKey, type EditorState } from '@tiptap/pm/state'
import { Decoration, DecorationSet, type EditorView } from '@tiptap/pm/view'
import { formatDate } from './dateformat'
import { scanText } from './linkscan'
import { blockText } from './notelinks'
import { changedRanges } from './reminders'
import { placePopupAt } from './slash-ui'
import { findSmartDates, type SmartDate } from './smartdates'
import { scanWhen, shortTimeFormat, type WhenKind } from './whenscan'

export interface SmartDateHost {
  /** Settings → Editor → Smart dates. */
  enabled(): boolean
  /** Whether 03/04 is the 3rd of April (from the date format). */
  dayFirst(): boolean
  timeFormat(): string
  /** Opens the picker for `kind` at `date`, to replace `from`..`to` (document positions). */
  pick(kind: WhenKind, from: number, to: number, date: Date, timed: boolean, anchor: HTMLElement): void
}

const key = new PluginKey<DecorationSet>('notterSmartDates')

/** The dates of a textblock, not overlapping pills, links or note links. */
function datesIn(block: PMNode, dayFirst: boolean, now = new Date()): SmartDate[] {
  const { text } = blockText(block)
  const found = findSmartDates(text, now, dayFirst)
  if (!found.length) return found
  const taken: { from: number; to: number }[] = [...scanWhen(text), ...scanText(text)]
  return found.filter((d) => !taken.some((t) => d.from < t.to && t.from < d.to))
}

function blockDecorations(block: PMNode, pos: number, dayFirst: boolean): Decoration[] {
  const start = pos + 1
  return datesIn(block, dayFirst).map((d) =>
    Decoration.inline(start + d.from, start + d.to, { class: 'notter-smartdate' }, { smartDate: true }),
  )
}

/** Textblocks that can hold smart dates: not code, not the title. */
function eachBlock(doc: PMNode, from: number, to: number, f: (block: PMNode, pos: number) => void) {
  doc.nodesBetween(from, to, (node, pos) => {
    if (!node.isTextblock) return true
    if (!node.type.spec.code && !(pos === 0 && node.type.name === 'heading')) f(node, pos)
    return false
  })
}

function allDecorations(state: EditorState, host: SmartDateHost): DecorationSet {
  if (!host.enabled()) return DecorationSet.empty
  const decos: Decoration[] = []
  const dayFirst = host.dayFirst()
  eachBlock(state.doc, 0, state.doc.content.size, (block, pos) => decos.push(...blockDecorations(block, pos, dayFirst)))
  return DecorationSet.create(state.doc, decos)
}

/** The small menu shown on a click. */
class SmartDateMenu {
  private el: HTMLElement | null = null
  private range: { from: number; to: number } | null = null

  constructor(private host: SmartDateHost) {}

  open(view: EditorView, from: number, to: number, found: SmartDate, anchor: HTMLElement) {
    this.close()
    const el = document.createElement('div')
    el.className = 'notter-popup notter-smartdate-menu'
    el.setAttribute('role', 'menu')
    el.addEventListener('mousedown', (event) => event.preventDefault())
    const head = document.createElement('div')
    head.className = 'notter-smartdate-head'
    const day = formatDate(found.date, found.date.getFullYear() === new Date().getFullYear() ? 'ddd D MMM' : 'ddd D MMM YYYY')
    head.textContent = found.timed ? `${day}, ${formatDate(found.date, shortTimeFormat(this.host.timeFormat()))}` : day
    el.append(head)
    const choices: [WhenKind, string, string][] = [
      ['reminder', '⏰', 'Remind Me…'],
      ['countdown', '⏳', 'Count Down…'],
      ['since', '⏱', 'Days Since…'],
    ]
    for (const [kind, symbol, label] of choices) {
      const b = document.createElement('button')
      b.type = 'button'
      b.tabIndex = -1
      b.className = 'notter-smartdate-choice'
      b.setAttribute('role', 'menuitem')
      b.dataset.kind = kind
      b.textContent = `${symbol}  ${label}`
      b.addEventListener('click', () => {
        this.close()
        this.host.pick(kind, from, to, found.date, found.timed, anchor)
      })
      el.append(b)
    }
    document.body.append(el)
    placePopupAt(el, anchor.getBoundingClientRect(), true)
    this.el = el
    this.range = { from, to }
    setTimeout(() => document.addEventListener('mousedown', this.outside, true))
  }

  get isOpen() {
    return this.el !== null
  }

  /** Closes on an edit, or when the caret leaves the date. */
  update(view: EditorView, prev: EditorState) {
    if (!this.el || !this.range) return
    const { from } = view.state.selection
    // (A phone's keyboard may hand the same word back when the date is tapped: not an edit.)
    if (!view.state.doc.eq(prev.doc) || from < this.range.from || from > this.range.to) this.close()
  }

  close() {
    this.el?.remove()
    this.el = null
    this.range = null
    document.removeEventListener('mousedown', this.outside, true)
  }

  private outside = (event: MouseEvent) => {
    if (this.el && !(event.target instanceof Node && this.el.contains(event.target))) this.close()
  }
}

export interface SmartDates {
  extension: Extension
  /** Draws them again (the setting or the date format changed). */
  refresh(): void
  close(): void
}

export function createSmartDates(host: SmartDateHost): SmartDates {
  const menu = new SmartDateMenu(host)
  let view: EditorView | null = null
  const plugin = new Plugin<DecorationSet>({
    key,
    state: {
      init: (_config, state) => allDecorations(state, host),
      apply(tr, set, _old, state) {
        if (tr.getMeta(key)?.refresh) return allDecorations(state, host)
        if (!tr.docChanged) return set
        if (!host.enabled()) return DecorationSet.empty
        const ranges = changedRanges(tr)
        if (!ranges) return allDecorations(state, host)
        let next = set.map(tr.mapping, tr.doc)
        const dayFirst = host.dayFirst()
        const size = state.doc.content.size
        const blocks = new Map<number, PMNode>()
        for (const [from, to] of ranges) {
          state.doc.nodesBetween(Math.max(0, from - 1), Math.min(size, to + 1), (node, pos) => {
            if (!node.isTextblock) return true
            blocks.set(pos, node)
            return false
          })
        }
        for (const [pos, node] of blocks) {
          next = next.remove(next.find(pos + 1, pos + 1 + node.content.size))
          eachBlock(state.doc, pos, pos + node.nodeSize, (block, at) => {
            next = next.add(state.doc, blockDecorations(block, at, dayFirst))
          })
        }
        return next
      },
    },
    props: {
      decorations: (state) => key.getState(state),

      handleKeyDown(_v, event) {
        if (event.key === 'Escape' && menu.isOpen) {
          menu.close()
          return true
        }
        return false
      },
      handleDOMEvents: {
        // The DOM's click (ProseMirror's handleClick isn't called for taps on Android).
        click(v, event) {
          const target = event.target instanceof Element ? event.target.closest<HTMLElement>('.notter-smartdate') : null
          if (!target || !v.editable) return false
          let pos: number
          try {
            pos = v.posAtDOM(target, 0)
          } catch {
            return false
          }
          const $pos = v.state.doc.resolve(pos)
          const block = $pos.parent
          if (!block.isTextblock) return false
          const start = pos - $pos.parentOffset
          // Worked out again now ("tomorrow" may have changed since it was drawn).
          const found = datesIn(block, host.dayFirst()).find((d) => d.from <= $pos.parentOffset && $pos.parentOffset < d.to)
          if (!found) return false
          menu.open(v, start + found.from, start + found.to, found, target)
          return false
        },
        blur: () => {
          menu.close()
          return false
        },
      },
    },
    view: (v) => {
      view = v
      return {
        update: (u, prev) => menu.update(u, prev),
        destroy: () => {
          menu.close()
          view = null
        },
      }
    },
  })
  const extension = Extension.create({
    name: 'notterSmartDates',
    addProseMirrorPlugins: () => [plugin],
  })
  return {
    extension,
    refresh: () => {
      if (view && !view.isDestroyed) view.dispatch(view.state.tr.setMeta(key, { refresh: true }).setMeta('addToHistory', false))
    },
    close: () => menu.close(),
  }
}
