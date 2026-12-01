// Moving lines and sections up and down: Alt+↑ / Alt+↓ (Mac ⌥↑ / ⌥↓).
//
// What moves is the block holding the caret, or every block the selection
// touches, among its neighbours in the same container: the note, a column, a
// callout box, a list or a table.
// - A list item moves with everything nested in it, among the items of its
//   own list. At the top or bottom of the list nothing happens.
// - In a table the row moves; the header row always stays first.
// - A quote, code block, formula, table or picture line moves as a whole.
// - A heading takes its section along (everything up to the next heading of
//   the same or a higher level). Going up, it swaps with everything from the
//   nearest heading above of the same or a higher level (with none above,
//   just with the line above); going down, with the heading below and what
//   follows it, up to the next such heading. So the lines under the other
//   heading stay with it, and down undoes up.
// - A folded heading moves with its hidden lines and stays folded; a folded
//   heading next to what moves counts as one line.
// The empty lines at the very end of the note (room to type, not saved) never
// move. Each move is one undo step, and the caret stays on what moved.

import { Extension } from '@tiptap/core'
import { closeHistory } from '@tiptap/pm/history'
import type { Node as PMNode } from '@tiptap/pm/model'
import { Selection, TextSelection, type EditorState, type Transaction } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'
import { foldKey, foldsOf } from './folding'

/** Blocks move among the other children of these. */
const CONTAINERS = new Set(['doc', 'column', 'callout', 'bulletList', 'orderedList', 'taskList', 'table'])

const isHeading = (node: PMNode) => node.type.name === 'heading'
const levelOf = (node: PMNode) => Number(node.attrs.level)
const isEmptyParagraph = (node: PMNode) => node.type.name === 'paragraph' && node.content.size === 0

interface Box {
  node: PMNode
  /** Where each child starts, plus where the last one ends. */
  starts: number[]
  /** Children from here on are the empty lines at the end of the note: they stay put. */
  limit: number
  /** Folded headings among the children: index -> index after their hidden blocks. */
  folds: Map<number, number>
}

/** The container around the selection and the children it touches, [from, to). */
function selectedBlocks(state: EditorState): { box: Box; from: number; to: number } | null {
  // All of it (selected table cells are one range per cell).
  let { $from, $to } = state.selection
  for (const r of state.selection.ranges) {
    if (r.$from.pos < $from.pos) $from = r.$from
    if (r.$to.pos > $to.pos) $to = r.$to
  }
  const range = $from.blockRange($to)
  if (!range) return null
  let depth = range.depth
  let from = range.startIndex
  let to = range.endIndex
  // A list item, quote, table cell or row… is part of something bigger.
  while (depth > 0 && !CONTAINERS.has($from.node(depth).type.name)) {
    depth--
    from = $from.index(depth)
    to = from + 1
  }
  const node = $from.node(depth)
  const starts = [depth === 0 ? 0 : $from.start(depth)]
  node.forEach((child) => starts.push(starts[starts.length - 1] + child.nodeSize))
  let limit = node.childCount
  if (depth === 0) while (limit > 0 && isEmptyParagraph(node.child(limit - 1))) limit--
  const folds = new Map<number, number>()
  const index = new Map(starts.map((pos, i) => [pos, i]))
  for (const fold of foldsOf(state)) {
    const i = index.get(fold.pos)
    if (i === undefined || i >= node.childCount) continue
    let end = i + 1
    while (end < node.childCount && starts[end] < fold.to) end++
    folds.set(i, end)
  }
  return { box: { node, starts, limit, folds }, from, to }
}

/** The first child from `i` on that is a heading of `level` or higher (or the end). */
function nextHeading(box: Box, i: number, level: number): number {
  while (i < box.limit) {
    const child = box.node.child(i)
    if (isHeading(child) && levelOf(child) <= level) break
    i++
  }
  return i
}

/** A child hidden by a fold belongs with its folded heading. */
function groupStart(box: Box, i: number): number {
  let start = i
  for (const [heading, end] of box.folds) if (heading < start && end > start) start = heading
  return start
}

/** Grows [from, to) to take along the sections of its headings and what its folded headings hide. */
function groupEnd(box: Box, from: number, to: number, sections: boolean): number {
  for (let i = from; i < to; i++) {
    const child = box.node.child(i)
    if (sections && isHeading(child)) to = Math.max(to, nextHeading(box, i + 1, levelOf(child)))
    const folded = box.folds.get(i)
    if (folded !== undefined) to = Math.max(to, folded)
  }
  return to
}

/** The selection after the move (`map`: old position -> new). */
function mapSelection(selection: Selection, doc: PMNode, map: (pos: number) => number): Selection {
  const json = selection.toJSON() as Record<string, unknown>
  for (const key of ['anchor', 'head', 'pos']) if (typeof json[key] === 'number') json[key] = map(json[key] as number)
  try {
    if (json.type === 'text') return TextSelection.between(doc.resolve(json.anchor as number), doc.resolve(json.head as number))
    return Selection.fromJSON(doc, json)
  } catch {
    return Selection.near(doc.resolve(Math.min(map(selection.head), doc.content.size)))
  }
}

/** The move as a transaction, or null when nothing can move that way. */
export function moveTransaction(state: EditorState, dir: -1 | 1): Transaction | null {
  const found = selectedBlocks(state)
  if (!found) return null
  const { box } = found
  const { node } = box
  const table = node.type.name === 'table'
  const sections = !table && !/List$/.test(node.type.name)
  const from = groupStart(box, found.from)
  if (from >= box.limit || (table && from === 0)) return null
  const to = groupEnd(box, from, Math.min(found.to, box.limit), sections)
  // The highest heading level in what moves (Infinity: no heading).
  let level = Infinity
  if (sections) for (let i = from; i < to; i++) if (isHeading(node.child(i))) level = Math.min(level, levelOf(node.child(i)))

  // The upper part [a, b) and the lower part [b, c) swap places.
  let a: number
  let b: number
  let c: number
  if (dir < 0) {
    const first = table ? 1 : 0 // the header row stays first
    if (from <= first) return null
    let start = from - 1
    if (level < Infinity) {
      let k = from - 1
      while (k >= first && !(isHeading(node.child(k)) && levelOf(node.child(k)) <= level)) k--
      if (k >= first) start = k
    }
    a = groupStart(box, start)
    b = from
    c = to
  } else {
    if (to >= box.limit) return null
    const end = level < Infinity && isHeading(node.child(to)) ? nextHeading(box, to + 1, level) : to + 1
    a = from
    b = to
    c = groupEnd(box, to, end, false)
  }

  const pa = box.starts[a]
  const pb = box.starts[b]
  const pc = box.starts[c]
  const upperSize = pb - pa
  const lowerSize = pc - pb
  const tr = state.tr
  // One part is taken out and put back on the other side. Folds in the part
  // that stays follow the edit by themselves, so take the part without folds
  // (by preference the neighbour); if both have some, set them again.
  const folds = foldsOf(state)
  const foldedIn = (start: number, end: number) => folds.some((f) => f.pos >= start && f.pos < end)
  const upperFolded = foldedIn(pa, pb)
  const lowerFolded = foldedIn(pb, pc)
  const takeUpper = upperFolded === lowerFolded ? dir < 0 : !upperFolded
  if (takeUpper) {
    const upper = state.doc.slice(pa, pb).content
    tr.delete(pa, pb).insert(pa + lowerSize, upper)
  } else {
    const lower = state.doc.slice(pb, pc).content
    tr.delete(pb, pc).insert(pa, lower)
  }
  const moved = (pos: number) => (pos >= pa && pos < pb ? lowerSize : pos >= pb && pos < pc ? -upperSize : 0)
  if (takeUpper ? upperFolded : lowerFolded) {
    tr.setMeta(foldKey, { type: 'set', folds: folds.map((f) => ({ pos: f.pos + moved(f.pos), to: f.to + moved(f.pos) })) })
  }
  // The caret (or selection) stays on what moved.
  const [unitStart, unitEnd] = dir < 0 ? [pb, pc] : [pa, pb]
  const delta = dir < 0 ? -upperSize : lowerSize
  tr.setSelection(mapSelection(state.selection, tr.doc, (pos) => pos + (pos >= unitStart && pos <= unitEnd ? delta : moved(pos))))
  return tr.scrollIntoView()
}

/** Moves the selected lines up (-1) or down (1) as one undo step; false if nothing can move. */
export function moveBlocks(view: EditorView, dir: -1 | 1): boolean {
  if (!view.editable) return false
  const tr = moveTransaction(view.state, dir)
  if (!tr) return false
  view.dispatch(closeHistory(tr))
  // Typing right after it is an undo step of its own too.
  view.dispatch(closeHistory(view.state.tr))
  return true
}

/** Alt+↑ / Alt+↓ (⌥↑ / ⌥↓ on a Mac). */
export const MoveLines = Extension.create({
  name: 'notterMoveLines',
  addKeyboardShortcuts() {
    const run = (dir: -1 | 1) => () => {
      if (!this.editor.isEditable) return false
      moveBlocks(this.editor.view, dir)
      return true // also when nothing can move (a Mac would jump the caret instead)
    }
    return {
      'Alt-ArrowUp': run(-1),
      'Alt-ArrowDown': run(1),
    }
  },
})
