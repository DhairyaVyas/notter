// Several cursors at once (computers; it needs a keyboard):
//
// - Alt+click (Mac ⌥-click) adds a cursor, Alt+drag adds a selection; Alt+click
//   on an extra cursor takes it away again.
// - Ctrl+Alt+↑ / ↓ (Mac ⌥⌘↑ / ↓; Shift+Alt+↑ / ↓ too, except on a Mac) adds a
//   cursor on the line above / below.
// - Ctrl+Shift+D (Mac ⌘⇧D) selects the word at the cursor; each further press
//   also selects the next place with the same text (capitals and accents don't
//   matter, like Find; a whole word only matches whole words).
// - Select All Matches (the find bar's "Select All", Alt+Enter in its box, or
//   the command list) selects every match at once.
//
// Typing, Backspace and Delete (Ctrl, Mac ⌥, for a whole word), Enter,
// Shift+Enter, paste, cut, copy and formatting (bold, colours…) work at every
// cursor; the arrows, Home and End move them all (with Shift they select).
// Pasting as many lines as there are cursors puts one line at each. Esc, or a
// plain click, goes back to one cursor. Every edit is one undo step, as with
// one cursor, and Undo brings the cursors back.
//
// The cursors are all part of the selection (MultiSelection, one range per
// cursor): the first is the main one, which the browser draws; the others are
// drawn as decorations.

import { Extension } from '@tiptap/core'
import { toggleMark } from '@tiptap/pm/commands'
import { Fragment, Slice, type Mark, type Node as PMNode, type ResolvedPos } from '@tiptap/pm/model'
import {
  Plugin,
  PluginKey,
  Selection,
  SelectionRange,
  TextSelection,
  type EditorState,
  type Transaction,
} from '@tiptap/pm/state'
import { canJoin, canSplit, type Mappable } from '@tiptap/pm/transform'
import { Decoration, DecorationSet, type EditorView } from '@tiptap/pm/view'
import { canReplace, findMatches, type Match } from './find'
import { reveal } from './folding'

/** One cursor: where the selection started and where it ends (the same for a plain cursor). */
export interface Caret {
  anchor: number
  head: number
}

/** More would make typing slow. */
const MAX_CARETS = 1000

interface MultiState {
  /** Where cursors added above / below go (the column of the first). */
  goalX: number | null
  /** The undo step typing at several cursors goes into, and when it last did. */
  group: string | null
  at: number
}

const IDLE: MultiState = { goalX: null, group: null, at: 0 }
const multiKey = new PluginKey<MultiState>('notterMultiCursor')

const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform)
const fromOf = (c: Caret) => Math.min(c.anchor, c.head)
const toOf = (c: Caret) => Math.max(c.anchor, c.head)
const caretAt = (pos: number): Caret => ({ anchor: pos, head: pos })

export class MultiSelection extends Selection {
  /** The main cursor first (the one the browser shows), then the others. */
  readonly carets: readonly Caret[]

  /** Use multiSelection(), which checks and tidies the cursors. */
  constructor(doc: PMNode, carets: readonly Caret[]) {
    const ranges = carets.map((c) => new SelectionRange(doc.resolve(fromOf(c)), doc.resolve(toOf(c))))
    super(doc.resolve(carets[0].anchor), doc.resolve(carets[0].head), ranges)
    this.carets = carets
  }

  /**
   * Like a text selection's: the main cursor when no cursor has text selected.
   * ProseMirror only keeps "stored" formatting (Ctrl+B, then type) for a
   * selection that has one.
   */
  get $cursor(): ResolvedPos | null {
    return this.empty ? this.$head : null
  }

  map(doc: PMNode, mapping: Mappable): Selection {
    return multiSelection(doc, mapCarets(this.carets, mapping))
  }

  eq(other: Selection): boolean {
    return (
      other instanceof MultiSelection &&
      other.carets.length === this.carets.length &&
      other.carets.every((c, i) => c.anchor === this.carets[i].anchor && c.head === this.carets[i].head)
    )
  }

  /** Copy and cut: the selected pieces in document order, one line each. */
  content(): Slice {
    const doc = this.$anchor.doc
    const parts = this.carets.filter((c) => c.anchor !== c.head).sort((a, b) => fromOf(a) - fromOf(b))
    if (!parts.length) return Slice.empty
    if (parts.length === 1) return doc.slice(fromOf(parts[0]), toOf(parts[0]), true)
    const { paragraph } = doc.type.schema.nodes
    const lines: PMNode[] = []
    for (const c of parts) {
      const $from = doc.resolve(fromOf(c))
      const to = toOf(c)
      if (to <= $from.end()) lines.push(paragraph.create(null, doc.slice($from.pos, to).content))
      else {
        for (const line of doc.textBetween($from.pos, to, '\n', ' ').split('\n')) {
          lines.push(paragraph.create(null, line ? doc.type.schema.text(line) : null))
        }
      }
    }
    return new Slice(Fragment.from(lines), 0, 0)
  }

  /** Typing over, deleting and pasting (PM's replaceSelection) at every cursor. */
  replace(tr: Transaction, content: Slice = Slice.empty): void {
    editEach(tr, this.carets, (tr, from, to) => {
      const steps = tr.steps.length
      tr.replaceRange(from, to, content)
      return caretAt(insertionEnd(tr, steps, from))
    })
  }

  replaceWith(tr: Transaction, node: PMNode): void {
    editEach(tr, this.carets, (tr, from, to) => {
      const steps = tr.steps.length
      tr.replaceRangeWith(from, to, node)
      return caretAt(insertionEnd(tr, steps, from))
    })
  }

  getBookmark() {
    return new MultiBookmark(this.carets)
  }

  toJSON() {
    return { type: 'text', anchor: this.anchor, head: this.head }
  }
}

/** Kept in the undo history: Undo brings all the cursors back. */
class MultiBookmark {
  constructor(readonly carets: readonly Caret[]) {}
  map(mapping: Mappable) {
    return new MultiBookmark(mapCarets(this.carets, mapping))
  }
  resolve(doc: PMNode) {
    return multiSelection(doc, this.carets)
  }
}

const mapCarets = (carets: readonly Caret[], mapping: Mappable): Caret[] =>
  carets.map((c) => ({
    anchor: mapping.map(c.anchor),
    head: mapping.map(c.head),
  }))

/** A place where a cursor can be (in a line of text), at or near `pos`; null if there is none. */
function textPos(doc: PMNode, pos: number): number | null {
  const p = Math.max(0, Math.min(pos, doc.content.size))
  const $p = doc.resolve(p)
  if ($p.parent.inlineContent) return p
  const near = Selection.findFrom($p, 1, true) ?? Selection.findFrom($p, -1, true)
  return near ? near.head : null
}

/**
 * The selection for these cursors (the first is the main one): moved into
 * text where needed, overlapping or touching ones merged. A single cursor
 * gives an ordinary text selection.
 */
export function multiSelection(doc: PMNode, carets: readonly Caret[]): Selection {
  const fixed: (Caret & { main: boolean })[] = []
  carets.forEach((c, i) => {
    const head = textPos(doc, c.head)
    if (head === null) return
    const anchor = c.anchor === c.head ? head : (textPos(doc, c.anchor) ?? head)
    fixed.push({ anchor, head, main: i === 0 })
  })
  if (!fixed.length) return Selection.atStart(doc)
  fixed.sort((a, b) => fromOf(a) - fromOf(b) || toOf(a) - toOf(b))
  const merged: typeof fixed = []
  for (const c of fixed) {
    const last = merged[merged.length - 1]
    const touching = last && fromOf(c) === toOf(last) && (c.anchor === c.head || last.anchor === last.head)
    if (last && (fromOf(c) < toOf(last) || touching)) {
      const from = fromOf(last)
      const to = Math.max(toOf(last), toOf(c))
      const shape = last.anchor !== last.head ? last : c
      const back = shape.head < shape.anchor
      merged[merged.length - 1] = {
        anchor: back ? to : from,
        head: back ? from : to,
        main: last.main || c.main,
      }
    } else merged.push({ ...c })
  }
  const main = Math.max(
    0,
    merged.findIndex((c) => c.main),
  )
  const ordered = [merged[main], ...merged.filter((_, i) => i !== main)].slice(0, MAX_CARETS)
  if (ordered.length === 1) return TextSelection.create(doc, ordered[0].anchor, ordered[0].head)
  return new MultiSelection(
    doc,
    ordered.map(({ anchor, head }) => ({ anchor, head })),
  )
}

/** The cursors of any selection (one, unless it's a MultiSelection). */
export function caretsOf(selection: Selection): Caret[] {
  return selection instanceof MultiSelection
    ? [...selection.carets]
    : [{ anchor: selection.anchor, head: selection.head }]
}

/** The end of what the last step put in (where the cursor goes after typing or pasting). */
function insertionEnd(tr: Transaction, stepsBefore: number, fallback: number): number {
  if (tr.steps.length === stepsBefore) return fallback
  let end = fallback
  tr.steps[tr.steps.length - 1].getMap().forEach((_from, _to, _newFrom, newTo) => (end = newTo))
  return end
}

/** An edit at one cursor (from..to in the current document); returns where that cursor goes. */
type Edit = (tr: Transaction, from: number, to: number, index: number) => Caret

/** Runs `edit` at every cursor, in document order, then selects the new cursors. */
function editEach(tr: Transaction, carets: readonly Caret[], edit: Edit) {
  const start = tr.steps.length
  const order = carets.map((_, i) => i).sort((a, b) => fromOf(carets[a]) - fromOf(carets[b]))
  const results: { caret: Caret; step: number; index: number }[] = []
  for (const i of order) {
    const mapping = tr.mapping.slice(start)
    const from = mapping.map(fromOf(carets[i]), 1)
    const to = Math.max(from, mapping.map(toOf(carets[i]), -1))
    const caret = edit(tr, from, to, i)
    results.push({ caret, step: tr.steps.length, index: i })
  }
  results.sort((a, b) => a.index - b.index)
  const after = results.map(({ caret, step }) => {
    const mapping = tr.mapping.slice(step)
    return {
      anchor: mapping.map(caret.anchor, -1),
      head: mapping.map(caret.head, -1),
    }
  })
  tr.setSelection(multiSelection(tr.doc, after))
}

let groups = 0

/**
 * Runs `edit` at every cursor as one transaction. Typing (Backspace, Enter…)
 * without a pause is one undo step, as with one cursor. The history would
 * start a new step for every key here, since the edits of one key don't touch
 * the last edit of the one before (that is at another cursor), so they share
 * a "composition" id, which the history keeps together.
 */
function dispatchEdit(view: EditorView, edit: Edit) {
  const tr = view.state.tr
  editEach(tr, caretsOf(view.state.selection), edit)
  const last = multiKey.getState(view.state)
  const now = Date.now()
  const group = last?.group && now - last.at < 500 ? last.group : `multi-cursor-${++groups}`
  tr.setMeta('composition', group).setMeta(multiKey, { group, at: now })
  view.dispatch(tr.scrollIntoView())
}

// ---- text around a cursor -------------------------------------------------------------

const WORD_CHAR = /[\p{L}\p{N}\p{M}_]/u
const WORD_BEFORE = /(?:[\p{L}\p{N}\p{M}_]+|[^\s\p{L}\p{N}\p{M}_￼]+|￼)?\s*$/u
const WORD_AFTER = /^\s*(?:[\p{L}\p{N}\p{M}_]+|[^\s\p{L}\p{N}\p{M}_￼]+|￼)?/u
const graphemes =
  typeof Intl !== 'undefined' && 'Segmenter' in Intl ? new Intl.Segmenter(undefined, { granularity: 'grapheme' }) : null

/** Text of the line just before / after the cursor (pictures, links to notes… as U+FFFC: one position each). */
function textBefore($pos: ResolvedPos, n = 64): string {
  const at = $pos.parentOffset
  return $pos.parent.textBetween(Math.max(0, at - n), at, undefined, '￼')
}
function textAfter($pos: ResolvedPos, n = 64): string {
  const at = $pos.parentOffset
  return $pos.parent.textBetween(at, Math.min($pos.parent.content.size, at + n), undefined, '￼')
}

/** Length of one character (an emoji with all its parts counts as one) at the end (dir -1) or start of `text`. */
function charLength(text: string, dir: -1 | 1): number {
  if (!text) return 0
  if (graphemes) {
    let last = 0
    for (const { segment } of graphemes.segment(text)) {
      if (dir > 0) return segment.length
      last = segment.length
    }
    return last
  }
  const pair = dir < 0 ? /[\uD800-\uDBFF][\uDC00-\uDFFF]$/ : /^[\uD800-\uDBFF][\uDC00-\uDFFF]/
  return pair.test(text) ? 2 : 1
}

/** Length of the word (with the spaces next to it) at the end (dir -1) or start of `text`. */
function wordLength(text: string, dir: -1 | 1): number {
  const m = (dir < 0 ? WORD_BEFORE : WORD_AFTER).exec(text)
  return m ? m[0].length : 0
}

type Unit = 'char' | 'word' | 'line'

function unitLength($pos: ResolvedPos, dir: -1 | 1, unit: Unit): number {
  if (unit === 'line') return dir < 0 ? $pos.parentOffset : $pos.parent.content.size - $pos.parentOffset
  const text = dir < 0 ? textBefore($pos) : textAfter($pos)
  return unit === 'word' ? wordLength(text, dir) : charLength(text, dir)
}

const charBefore = (doc: PMNode, pos: number) => {
  const $p = doc.resolve(pos)
  return $p.parentOffset ? $p.parent.textBetween($p.parentOffset - 1, $p.parentOffset, undefined, '￼') : ''
}
const charAfter = (doc: PMNode, pos: number) => {
  const $p = doc.resolve(pos)
  return $p.parentOffset < $p.parent.content.size
    ? $p.parent.textBetween($p.parentOffset, $p.parentOffset + 1, undefined, '￼')
    : ''
}

/** The word at (or touching) `pos`, or null. */
export function wordAt(doc: PMNode, pos: number): Match | null {
  const $pos = doc.resolve(pos)
  if (!$pos.parent.inlineContent) return null
  const left = /[\p{L}\p{N}\p{M}_]*$/u.exec(textBefore($pos))![0].length
  const right = /^[\p{L}\p{N}\p{M}_]*/u.exec(textAfter($pos))![0].length
  return left || right ? { from: pos - left, to: pos + right } : null
}

// ---- moving -----------------------------------------------------------------------------

/** Where a cursor goes one character / word / line-end left (dir -1) or right. */
function stepPos(doc: PMNode, pos: number, dir: -1 | 1, unit: Unit): number {
  const $pos = doc.resolve(pos)
  if (!$pos.parent.inlineContent) return pos
  const n = unitLength($pos, dir, unit)
  if (n || unit === 'line') return pos + dir * n
  // At the start or end of the line: on to the line before / after.
  const next = Selection.findFrom(doc.resolve(dir < 0 ? $pos.before() : $pos.after()), dir, true)
  return next ? next.head : pos
}

/** The place on the line above (dir -1) or below, nearest to `x`; null at the top or bottom. */
function verticalPos(view: EditorView, pos: number, dir: -1 | 1, x?: number): number | null {
  let from: { left: number; top: number; bottom: number }
  try {
    from = view.coordsAtPos(pos)
  } catch {
    return null
  }
  const left = x ?? from.left
  const line = Math.max(6, from.bottom - from.top)
  for (let k = 1; k <= 12; k++) {
    const top = dir < 0 ? from.top - (k * line) / 2 : from.bottom + (k * line) / 2
    const hit = view.posAtCoords({ left, top })
    if (!hit) continue
    const p = textPos(view.state.doc, hit.pos)
    if (p === null || p === pos) continue
    let at: { top: number; bottom: number }
    try {
      at = view.coordsAtPos(p)
    } catch {
      continue
    }
    if (dir < 0 ? at.bottom <= from.top + 2 : at.top >= from.bottom - 2) return p
  }
  return null
}

/** Moves every cursor; `extend` keeps where each selection started (Shift). */
function moveAll(view: EditorView, target: (c: Caret) => number | Caret, extend: boolean) {
  const { state } = view
  const carets = caretsOf(state.selection).map((c) => {
    const t = target(c)
    return typeof t === 'number' ? { anchor: extend ? c.anchor : t, head: t } : t
  })
  view.dispatch(state.tr.setSelection(multiSelection(state.doc, carets)).scrollIntoView())
}

/** Back to the main cursor only. */
function collapse(view: EditorView) {
  const { selection, doc } = view.state
  view.dispatch(view.state.tr.setSelection(TextSelection.create(doc, selection.anchor, selection.head)))
}

// ---- editing at one cursor ---------------------------------------------------------------

function typeAt(tr: Transaction, from: number, to: number, text: string, stored: readonly Mark[] | null): Caret {
  const $from = tr.doc.resolve(from)
  if (!$from.parent.inlineContent) return caretAt(from)
  const marks = stored ?? (from === to ? $from.marks() : ($from.marksAcross(tr.doc.resolve(to)) ?? []))
  const steps = tr.steps.length
  tr.replaceWith(from, to, tr.doc.type.schema.text(text, $from.parent.type.allowedMarks(marks)))
  return caretAt(insertionEnd(tr, steps, from + text.length))
}

function deleteAt(tr: Transaction, from: number, to: number, dir: -1 | 1, unit: Unit): Caret {
  if (from < to) {
    tr.delete(from, to)
    return caretAt(from)
  }
  const $pos = tr.doc.resolve(from)
  if (!$pos.parent.inlineContent) return caretAt(from)
  const n = unitLength($pos, dir, unit)
  if (n) {
    const start = dir < 0 ? from - n : from
    tr.delete(start, start + n)
    return caretAt(start)
  }
  // At the start of a line (Backspace) or its end (Delete): join it with the
  // line before / after when they sit side by side (not across lists or tables).
  const between = dir < 0 ? $pos.before() : $pos.after()
  if (canJoin(tr.doc, between)) {
    tr.join(between)
    return caretAt(dir < 0 ? from - 2 : from)
  }
  return caretAt(from)
}

function splitAt(tr: Transaction, from: number, to: number, lineBreak: boolean): Caret {
  if (from < to) tr.delete(from, to)
  const $pos = tr.doc.resolve(from)
  const block = $pos.parent
  const { schema } = tr.doc.type
  if (!block.inlineContent) return caretAt(from)
  if (block.type.spec.code) {
    tr.insertText('\n', from)
    return caretAt(from + 1)
  }
  const container = $pos.depth > 1 ? $pos.node(-1) : null
  const inCell = container?.type.name === 'tableCell' || container?.type.name === 'tableHeader'
  if (lineBreak || inCell) {
    if (!schema.nodes.hardBreak) return caretAt(from)
    tr.insert(from, schema.nodes.hardBreak.create())
    return caretAt(from + 1)
  }
  const steps = tr.steps.length
  const item = container && /^(listItem|taskItem)$/.test(container.type.name) && $pos.index(-1) === 0 ? container : null
  if (item) {
    const attrs = item.type.name === 'taskItem' ? { ...item.attrs, checked: false } : item.attrs
    const types = [{ type: item.type, attrs }, null]
    if (canSplit(tr.doc, from, 2, types)) tr.split(from, 2, types)
  } else {
    const atEnd = from === $pos.end()
    const next = atEnd ? $pos.node(-1).contentMatchAt($pos.indexAfter(-1)).defaultType : null
    const types = next && next !== block.type ? [{ type: next }] : undefined
    if (canSplit(tr.doc, from, 1, types)) tr.split(from, 1, types)
  }
  if (tr.steps.length === steps) return caretAt(from)
  return caretAt(tr.steps[tr.steps.length - 1].getMap().map(from, 1))
}

// ---- making cursors --------------------------------------------------------------------

/** Selects these, with the first as the main cursor; unfolds folded sections they're in. */
function select(view: EditorView, carets: Caret[], meta?: Partial<MultiState>) {
  const tr = view.state.tr.setSelection(multiSelection(view.state.doc, carets)).scrollIntoView()
  if (meta) tr.setMeta(multiKey, meta)
  view.dispatch(tr)
  for (const c of caretsOf(view.state.selection)) reveal(view, c.head)
}

/** Adds a cursor on the line above (dir -1) the top cursor, or below the bottom one. */
export function addCursor(view: EditorView, dir: -1 | 1): boolean {
  if (!view.editable) return false
  const { state } = view
  const carets = caretsOf(state.selection)
  const edge = carets.reduce((a, b) => ((dir < 0 ? b.head < a.head : b.head > a.head) ? b : a))
  // Repeated presses keep to the column of the first.
  let goalX = multiKey.getState(state)?.goalX ?? null
  if (goalX === null) {
    try {
      goalX = view.coordsAtPos(edge.head).left
    } catch {
      return true
    }
  }
  const pos = verticalPos(view, edge.head, dir, goalX)
  if (pos !== null) select(view, [caretAt(pos), ...carets], { goalX })
  return true
}

/** Plain-text matches for the text from..to (one line), ignoring formulas and diagrams; null if there's nothing to match. */
function matchesOf(doc: PMNode, from: number, to: number): Match[] | null {
  const $from = doc.resolve(from)
  if (!$from.parent.inlineContent || to > $from.end() || from === to) return null
  const text = doc.textBetween(from, to, '\n', '￼')
  if (!text.trim() || text.includes('￼')) return null
  // A whole word (e.g. double-clicked) only matches whole words: "cat", not "category".
  const isWord = (ch: string) => WORD_CHAR.test(ch)
  const whole =
    isWord(text[0]) && isWord(text[text.length - 1]) && !isWord(charBefore(doc, from)) && !isWord(charAfter(doc, to))
  return findMatches(doc, text).filter(
    (m) => canReplace(doc, m) && (!whole || (!isWord(charBefore(doc, m.from)) && !isWord(charAfter(doc, m.to)))),
  )
}

/**
 * Ctrl+Shift+D (Mac ⌘⇧D): with a plain cursor, selects the word there;
 * with a selection, also selects the next place with the same text (after
 * the main cursor, going round to the top).
 */
export function selectNextMatch(view: EditorView): boolean {
  if (!view.editable) return false
  const { state } = view
  const carets = caretsOf(state.selection)
  const main = carets[0]
  if (main.anchor === main.head) {
    const word = wordAt(state.doc, main.head)
    if (word) select(view, [{ anchor: word.from, head: word.to }, ...carets.slice(1)])
    return true
  }
  const matches = matchesOf(state.doc, fromOf(main), toOf(main))
  if (!matches) return true
  const taken = carets.map((c) => [fromOf(c), toOf(c)])
  const free = matches.filter((m) => !taken.some(([f, t]) => m.from < t && m.to > f))
  const next = free.find((m) => m.from >= toOf(main)) ?? free[0]
  if (next) select(view, [{ anchor: next.from, head: next.to }, ...carets])
  return true
}

/**
 * Selects every match: of `query` (the find bar's text) or, without one, of
 * the selected text (or the word at the cursor). The main cursor is the match
 * at or after `near` (default: the cursor). Returns how many were selected.
 */
export function selectAllMatches(view: EditorView, query?: string, near?: number): number {
  if (!view.editable) return 0
  const { doc, selection } = view.state
  let matches: Match[] | null
  let at = near ?? selection.from
  if (query !== undefined) matches = findMatches(doc, query).filter((m) => canReplace(doc, m))
  else {
    const main = caretsOf(selection)[0]
    const range = main.anchor === main.head ? wordAt(doc, main.head) : { from: fromOf(main), to: toOf(main) }
    matches = range && matchesOf(doc, range.from, range.to)
    if (range) at = range.from
  }
  if (!matches?.length) return 0
  const first = matches.find((m) => m.to > at) ?? matches[0]
  const carets = [first, ...matches.filter((m) => m !== first)].map((m) => ({
    anchor: m.from,
    head: m.to,
  }))
  select(view, carets.slice(0, MAX_CARETS))
  return Math.min(carets.length, MAX_CARETS)
}

// ---- the plugin ---------------------------------------------------------------------------

function caretWidget(): HTMLElement {
  const el = document.createElement('span')
  el.className = 'multi-caret'
  el.setAttribute('aria-hidden', 'true')
  // A word joiner gives the caret the line's height without taking any room.
  el.textContent = '⁠'
  return el
}

function decorations(state: EditorState): DecorationSet | null {
  const { selection } = state
  if (!(selection instanceof MultiSelection)) return null
  const decos: Decoration[] = []
  for (const c of selection.carets.slice(1)) {
    if (c.anchor !== c.head) decos.push(Decoration.inline(fromOf(c), toOf(c), { class: 'multi-selected' }))
    decos.push(
      Decoration.widget(c.head, caretWidget, {
        key: 'multi-caret',
        side: -1,
        marks: [],
        ignoreSelection: true,
      }),
    )
  }
  return DecorationSet.create(state.doc, decos)
}

const MARK_KEYS: Record<string, string> = { b: 'bold', i: 'italic', u: 'underline' }

function onKeyDown(view: EditorView, event: KeyboardEvent): boolean {
  if (!(view.state.selection instanceof MultiSelection) || !view.editable || event.isComposing) return false
  const plain = !event.ctrlKey && !event.metaKey && !event.altKey
  // A word: Ctrl (Mac ⌥); the whole line: ⌘ on a Mac.
  const word = isMac
    ? event.altKey && !event.metaKey && !event.ctrlKey
    : event.ctrlKey && !event.altKey && !event.metaKey
  const line = isMac && event.metaKey && !event.altKey && !event.ctrlKey
  const unit: Unit | null = plain ? 'char' : word ? 'word' : line ? 'line' : null
  // Bold, italic, underline at every cursor (any case: Caps Lock). The usual
  // commands would report "not applied" for plain cursors (it is applied to
  // what's typed next), and the browser would then do it its own way.
  const mark =
    (isMac ? event.metaKey : event.ctrlKey) && !event.altKey && !event.shiftKey && MARK_KEYS[event.key.toLowerCase()]
  const markType = mark ? view.state.schema.marks[mark] : undefined
  if (markType) {
    toggleMark(markType)(view.state, view.dispatch)
    return true
  }
  switch (event.key) {
    case 'Escape':
      if (!plain || event.shiftKey) break
      collapse(view)
      return true
    case 'Backspace':
    case 'Delete': {
      if (!unit) break
      const dir = event.key === 'Backspace' ? -1 : 1
      dispatchEdit(view, (tr, from, to) => deleteAt(tr, from, to, dir, unit))
      return true
    }
    case 'Enter':
      if (!plain) break
      dispatchEdit(view, (tr, from, to) => splitAt(tr, from, to, event.shiftKey))
      return true
    case 'ArrowLeft':
    case 'ArrowRight': {
      if (!unit) break
      const dir = event.key === 'ArrowLeft' ? -1 : 1
      const { doc } = view.state
      moveAll(
        view,
        (c) => {
          // Left / right on a selection: to its start / end.
          if (!event.shiftKey && unit === 'char' && c.anchor !== c.head) return caretAt(dir < 0 ? fromOf(c) : toOf(c))
          return stepPos(doc, c.head, dir, unit)
        },
        event.shiftKey,
      )
      return true
    }
    case 'Home':
    case 'End': {
      if (!plain) break
      const { doc } = view.state
      moveAll(view, (c) => stepPos(doc, c.head, event.key === 'Home' ? -1 : 1, 'line'), event.shiftKey)
      return true
    }
    case 'ArrowUp':
    case 'ArrowDown': {
      if (!plain) break
      const dir = event.key === 'ArrowUp' ? -1 : 1
      moveAll(view, (c) => verticalPos(view, c.head, dir) ?? c.head, event.shiftKey)
      return true
    }
  }
  // Anything else that moves the cursor or works on whole lines (Tab, Alt+↑,
  // Ctrl+Home, Page Down…) does it with the main cursor only.
  if (/^(Arrow|Home|End|Page|Tab)/.test(event.key)) collapse(view)
  return false
}

function typeAll(view: EditorView, text: string) {
  const stored = view.state.storedMarks
  dispatchEdit(view, (tr, from, to) => typeAt(tr, from, to, text, stored))
}

function onPaste(view: EditorView, event: ClipboardEvent, slice: Slice): boolean {
  const { selection, schema } = view.state
  // Pictures and files go where the main cursor is, as usual.
  if (!(selection instanceof MultiSelection) || event.clipboardData?.files?.length) return false
  const n = selection.carets.length
  // As many lines as cursors: one line each, top to bottom.
  let pieces: Fragment[] | null = null
  const blocks: PMNode[] = []
  slice.content.forEach((b) => blocks.push(b))
  if (blocks.length === n && blocks.every((b) => b.isTextblock)) pieces = blocks.map((b) => b.content)
  else {
    const text = (event.clipboardData?.getData('text/plain') ?? '').replace(/\r\n?/g, '\n').replace(/\n+$/, '')
    let lines = text.split('\n')
    if (lines.length !== n) lines = lines.filter((l) => l.trim())
    if (lines.length === n) pieces = lines.map((l) => (l ? Fragment.from(schema.text(l)) : Fragment.empty))
  }
  const tr = view.state.tr
  if (pieces) {
    const rank = new Map(
      selection.carets
        .map((c, i) => ({ from: fromOf(c), i }))
        .sort((a, b) => a.from - b.from)
        .map(({ i }, r) => [i, r]),
    )
    editEach(tr, selection.carets, (tr, from, to, i) => {
      const steps = tr.steps.length
      tr.replaceRange(from, to, new Slice(pieces[rank.get(i)!], 0, 0))
      return caretAt(insertionEnd(tr, steps, from))
    })
  } else tr.replaceSelection(slice)
  view.dispatch(tr.scrollIntoView().setMeta('paste', true).setMeta('uiEvent', 'paste'))
  return true
}

/** Alt+click (Mac ⌥-click) adds a cursor, Alt+drag a selection; Alt+click on a cursor removes it. */
function onMouseDown(view: EditorView, event: MouseEvent): boolean {
  if (!event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.button !== 0 || !view.editable)
    return false
  // Not on checkboxes, pictures and other things drawn in the note.
  if (event.target instanceof Element && event.target.closest('[contenteditable="false"]')) return false
  const hit = view.posAtCoords({ left: event.clientX, top: event.clientY })
  const start = hit && textPos(view.state.doc, hit.pos)
  if (start === null || start === undefined) return false
  event.preventDefault()
  view.focus()
  const before = caretsOf(view.state.selection)
  const existing = before.findIndex((c) => c.anchor === c.head && c.head === start)
  if (existing !== -1 && before.length > 1) {
    const rest = before.filter((_, i) => i !== existing)
    view.dispatch(view.state.tr.setSelection(multiSelection(view.state.doc, rest)))
    return true
  }
  const update = (head: number) =>
    view.dispatch(view.state.tr.setSelection(multiSelection(view.state.doc, [{ anchor: start, head }, ...before])))
  update(start)
  const move = (e: MouseEvent) => {
    const at = view.posAtCoords({ left: e.clientX, top: e.clientY })
    const head = at && textPos(view.state.doc, at.pos)
    if (head !== null && head !== undefined && !view.isDestroyed) update(head)
  }
  const up = () => {
    window.removeEventListener('mousemove', move)
    window.removeEventListener('mouseup', up)
  }
  window.addEventListener('mousemove', move)
  window.addEventListener('mouseup', up)
  return true
}

export function multiCursorPlugin(): Plugin {
  return new Plugin<MultiState>({
    key: multiKey,
    state: {
      init: () => IDLE,
      apply(tr, value) {
        const meta = tr.getMeta(multiKey) as Partial<MultiState> | undefined
        if (meta) return { ...IDLE, ...meta }
        return tr.docChanged || tr.selectionSet ? IDLE : value
      },
    },
    props: {
      decorations,
      handleKeyDown: onKeyDown,
      handleKeyPress(view, event) {
        if (!(view.state.selection instanceof MultiSelection) || !view.editable) return false
        const text = [...event.key].length === 1 ? event.key : String.fromCharCode(event.charCode)
        if (!text || /[\r\n]/.test(text)) return false
        typeAll(view, text)
        return true
      },
      // Text put at the main cursor some other way (the emoji panel, dictation…).
      // Anything else (e.g. a spelling correction) changes only that place.
      handleTextInput(view, from, to, text) {
        const { selection } = view.state
        if (!(selection instanceof MultiSelection) || view.composing) return false
        if (from !== selection.from || to !== selection.to) return false
        typeAll(view, text)
        return true
      },
      handlePaste: onPaste,
      handleDOMEvents: {
        mousedown: onMouseDown,
      },
    },
  })
}

export const MultiCursor = Extension.create({
  name: 'notterMultiCursor',
  // Before the other keys (lists, the slash menu…) see Enter, Backspace or the arrows.
  priority: 1100,
  addKeyboardShortcuts() {
    const add = (dir: -1 | 1) => () => addCursor(this.editor.view, dir)
    return {
      'Mod-Alt-ArrowUp': add(-1),
      'Mod-Alt-ArrowDown': add(1),
      // Also Shift+Alt (some Linux desktops switch workspaces with Ctrl+Alt+↑ / ↓);
      // on a Mac ⇧⌥↑ / ↓ keeps selecting to the start / end of the paragraph.
      ...(isMac ? {} : { 'Shift-Alt-ArrowUp': add(-1), 'Shift-Alt-ArrowDown': add(1) }),
      'Mod-Shift-d': () => selectNextMatch(this.editor.view),
    }
  },
  addProseMirrorPlugins() {
    return [multiCursorPlugin()]
  },
})
