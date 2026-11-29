// Collapsible headings: the small arrow beside a Title, Heading or Subheading
// line (drawn by editor.css next to the heading, on hover; always on touch
// screens) folds everything below it up to the next heading of the same or a
// higher level. Folding only hides blocks (node decorations): it is never
// written to the file, the text still saves and is still found by search.
//
// A fold covers the heading's section as it was when it was folded (the
// range then moves with edits), so a line added right after a folded section
// is not swallowed by it. Anything that puts the caret into folded text
// (find, the outline, undo) unfolds it first.

import { Extension } from '@tiptap/core'
import type { Node as PMNode } from '@tiptap/pm/model'
import { Plugin, PluginKey, TextSelection, type EditorState, type Transaction } from '@tiptap/pm/state'
import { Decoration, DecorationSet, type EditorView } from '@tiptap/pm/view'

/** A folded heading at `pos`; the blocks from its end up to `to` are hidden. */
export interface Fold {
  pos: number
  to: number
}

interface FoldState {
  folds: readonly Fold[]
  decorations: DecorationSet
}

type FoldMeta =
  | { type: 'set'; folds: Fold[] }
  | { type: 'toggle'; pos: number }
  | { type: 'reveal'; pos: number }

export const foldKey = new PluginKey<FoldState>('notterFold')

const EMPTY: FoldState = { folds: [], decorations: DecorationSet.empty }

const isHeading = (node: PMNode | null | undefined): node is PMNode => node?.type.name === 'heading'
const isEmptyParagraph = (node: PMNode) => node.type.name === 'paragraph' && node.content.size === 0

/**
 * The end of what the heading at `pos` folds: its following siblings up to the
 * next heading of the same or a higher level (empty lines at the very end of
 * the note stay visible, to type on). Null when there is nothing to fold.
 */
export function sectionEnd(doc: PMNode, pos: number): number | null {
  const node = doc.nodeAt(pos)
  if (!isHeading(node)) return null
  const $pos = doc.resolve(pos)
  const parent = $pos.parent
  const level = Number(node.attrs.level)
  const from = pos + node.nodeSize
  let to = from
  let index = $pos.index() + 1
  for (; index < parent.childCount; index++) {
    const child = parent.child(index)
    if (isHeading(child) && Number(child.attrs.level) <= level) break
    to += child.nodeSize
  }
  if (index === parent.childCount) {
    // Keep trailing empty lines out of a section that runs to the end.
    for (let i = index - 1; i > $pos.index() && isEmptyParagraph(parent.child(i)); i--) to -= parent.child(i).nodeSize
  }
  return to > from ? to : null
}

/** The hidden range of a fold: [from, to). */
const hiddenRange = (doc: PMNode, fold: Fold) => ({ from: fold.pos + doc.nodeAt(fold.pos)!.nodeSize, to: fold.to })

function sortFolds(folds: Fold[]): Fold[] {
  const seen = new Set<number>()
  return folds
    .filter((f) => !seen.has(f.pos) && seen.add(f.pos))
    .sort((a, b) => a.pos - b.pos)
}

function decorate(doc: PMNode, folds: readonly Fold[]): DecorationSet {
  if (!folds.length) return DecorationSet.empty
  const decorations: Decoration[] = []
  for (const fold of folds) {
    const heading = doc.nodeAt(fold.pos)!
    decorations.push(Decoration.node(fold.pos, fold.pos + heading.nodeSize, { class: 'is-folded' }))
    const $pos = doc.resolve(fold.pos)
    const parent = $pos.parent
    let pos = fold.pos + heading.nodeSize
    for (let i = $pos.index() + 1; i < parent.childCount && pos < fold.to; i++) {
      const child = parent.child(i)
      decorations.push(Decoration.node(pos, pos + child.nodeSize, { class: 'notter-folded-away' }))
      pos += child.nodeSize
    }
  }
  return DecorationSet.create(doc, decorations)
}

function mapFolds(folds: readonly Fold[], tr: Transaction): Fold[] {
  const out: Fold[] = []
  for (const fold of folds) {
    const start = tr.mapping.mapResult(fold.pos, 1)
    if (start.deletedAfter) continue
    const node = tr.doc.nodeAt(start.pos)
    if (!isHeading(node)) continue
    const to = tr.mapping.map(fold.to, -1)
    if (to > start.pos + node.nodeSize) out.push({ pos: start.pos, to })
  }
  return sortFolds(out)
}

/** Folds whose hidden range holds `pos`. */
const foldsHiding = (doc: PMNode, folds: readonly Fold[], pos: number) =>
  folds.filter((f) => {
    const { from, to } = hiddenRange(doc, f)
    return pos >= from && pos < to
  })

export function foldPlugin(onChange: () => void): Plugin<FoldState> {
  return new Plugin<FoldState>({
    key: foldKey,
    state: {
      init: () => EMPTY,
      apply(tr, value, _old, state) {
        const meta = tr.getMeta(foldKey) as FoldMeta | undefined
        let folds = tr.docChanged && value.folds.length ? mapFolds(value.folds, tr) : value.folds
        if (meta?.type === 'set') {
          folds = sortFolds(meta.folds.filter((f) => isHeading(state.doc.nodeAt(f.pos)) && f.to <= state.doc.content.size))
        } else if (meta?.type === 'toggle') {
          if (folds.some((f) => f.pos === meta.pos)) folds = folds.filter((f) => f.pos !== meta.pos)
          else {
            const to = sectionEnd(state.doc, meta.pos)
            if (to !== null) folds = sortFolds([...folds, { pos: meta.pos, to }])
          }
        } else if (meta?.type === 'reveal') {
          const hiding = foldsHiding(state.doc, folds, meta.pos)
          if (hiding.length) folds = folds.filter((f) => !hiding.includes(f))
        }
        if (folds === value.folds && !(tr.docChanged && folds.length)) return value
        if (!folds.length && !value.folds.length) return value
        return { folds, decorations: decorate(state.doc, folds) }
      },
    },
    props: {
      decorations: (state) => foldKey.getState(state)?.decorations,
      handleDOMEvents: {
        mousedown: (view, event) => {
          if (event.button !== 0) return false
          const heading = event.target instanceof Element ? event.target.closest('h1, h2, h3, h4, h5, h6') : null
          if (!heading || !view.dom.contains(heading)) return false
          // The arrow is drawn in the margin left of the heading.
          if (event.clientX >= heading.getBoundingClientRect().left) return false
          let pos: number
          try {
            pos = view.posAtDOM(heading, 0) - 1
          } catch {
            return false
          }
          if (!isHeading(view.state.doc.nodeAt(pos))) return false
          const folded = foldKey.getState(view.state)?.folds.some((f) => f.pos === pos)
          if (!folded && sectionEnd(view.state.doc, pos) === null) return false
          event.preventDefault()
          toggleFold(view, pos)
          return true
        },
      },
    },
    appendTransaction(transactions, _old, state) {
      // The caret went into folded text (find, outline, undo): unfold it.
      const folds = foldKey.getState(state)?.folds
      if (!folds?.length || !transactions.some((tr) => tr.selectionSet || tr.docChanged)) return null
      if (transactions.some((tr) => tr.getMeta(foldKey))) return null
      const { head } = state.selection
      if (!foldsHiding(state.doc, folds, head).length) return null
      return state.tr.setMeta(foldKey, { type: 'reveal', pos: head }).setMeta('addToHistory', false)
    },
    view: () => {
      let last: readonly Fold[] = []
      return {
        update: (view) => {
          const folds = foldKey.getState(view.state)?.folds ?? []
          if (folds !== last) {
            last = folds
            onChange()
          }
        },
      }
    },
  })
}

// --------------------------------------------------------------- commands

const dispatchMeta = (view: EditorView, meta: FoldMeta, tr: Transaction = view.state.tr) =>
  view.dispatch(tr.setMeta(foldKey, meta).setMeta('addToHistory', false))

export const foldsOf = (state: EditorState): readonly Fold[] => foldKey.getState(state)?.folds ?? []

/** Folds or unfolds the heading at `pos`; a caret inside what gets hidden moves to the heading. */
export function toggleFold(view: EditorView, pos: number): boolean {
  const { state } = view
  const node = state.doc.nodeAt(pos)
  if (!isHeading(node)) return false
  const folded = foldsOf(state).some((f) => f.pos === pos)
  const to = folded ? null : sectionEnd(state.doc, pos)
  if (!folded && to === null) return false
  const tr = state.tr
  if (to !== null) {
    const { head } = state.selection
    if (head >= pos + node.nodeSize && head < to) tr.setSelection(TextSelection.create(tr.doc, pos + node.nodeSize - 1))
  }
  dispatchMeta(view, { type: 'toggle', pos }, tr)
  return true
}

/** Unfolds whatever hides `pos` (e.g. a find match). */
export function reveal(view: EditorView, pos: number) {
  if (foldsHiding(view.state.doc, foldsOf(view.state), pos).length) dispatchMeta(view, { type: 'reveal', pos })
}

/** The heading whose section holds `pos` (or the heading `pos` is in). */
export function headingAt(doc: PMNode, pos: number): number | null {
  const $from = doc.resolve(pos)
  for (let d = $from.depth; d > 0; d--) {
    const parent = $from.node(d - 1)
    const index = $from.index(d - 1)
    for (let i = index; i >= 0; i--) {
      const child = parent.child(i)
      if (isHeading(child)) {
        let pos = $from.start(d - 1)
        for (let k = 0; k < i; k++) pos += parent.child(k).nodeSize
        return pos
      }
    }
  }
  return null
}

/** Folds or unfolds the section the caret is in. */
export function toggleFoldAtCaret(view: EditorView): boolean {
  const pos = headingAt(view.state.doc, view.state.selection.from)
  if (pos === null) return false
  const folded = foldsOf(view.state).some((f) => f.pos === pos)
  if (!folded && sectionEnd(view.state.doc, pos) === null) return false
  return toggleFold(view, pos)
}

/** Folds every heading that has something below it (or unfolds everything). */
export function foldAll(view: EditorView, fold: boolean): boolean {
  const { state } = view
  if (!fold) {
    if (!foldsOf(state).length) return false
    dispatchMeta(view, { type: 'set', folds: [] })
    return true
  }
  const folds: Fold[] = []
  state.doc.descendants((node, pos) => {
    if (isHeading(node)) {
      const to = sectionEnd(state.doc, pos)
      if (to !== null) folds.push({ pos, to })
    }
    return !node.isTextblock
  })
  if (!folds.length) return false
  const tr = state.tr
  // A caret that would be hidden goes to the outermost heading hiding it.
  const { head } = state.selection
  const outer = folds.find((f) => head >= f.pos + state.doc.nodeAt(f.pos)!.nodeSize && head < f.to)
  if (outer) tr.setSelection(TextSelection.create(tr.doc, outer.pos + state.doc.nodeAt(outer.pos)!.nodeSize - 1))
  dispatchMeta(view, { type: 'set', folds }, tr)
  return true
}

// ------------------------------------------------------------ persistence

/** Headings as stable keys ("2:0:Packing": level, n-th heading with that text, text). */
function headingKeys(doc: PMNode): Map<number, string> {
  const keys = new Map<number, string>()
  const seen = new Map<string, number>()
  doc.descendants((node, pos) => {
    if (isHeading(node)) {
      const base = `${node.attrs.level}:${node.textContent.replace(/\s+/g, ' ').trim()}`
      const n = seen.get(base) ?? 0
      seen.set(base, n + 1)
      const [level, ...text] = base.split(':')
      keys.set(pos, `${level}:${n}:${text.join(':')}`)
    }
    return !node.isTextblock
  })
  return keys
}

export function foldKeysOf(state: EditorState): string[] {
  const folds = foldsOf(state)
  if (!folds.length) return []
  const keys = headingKeys(state.doc)
  return folds.map((f) => keys.get(f.pos)).filter((k): k is string => !!k)
}

/** Folds the headings with these keys (their current sections); others unfold. */
export function setFoldKeys(view: EditorView, keys: readonly string[]) {
  const { doc } = view.state
  const wanted = new Set(keys)
  const folds: Fold[] = []
  if (wanted.size) {
    for (const [pos, key] of headingKeys(doc)) {
      if (!wanted.has(key)) continue
      const to = sectionEnd(doc, pos)
      if (to !== null) folds.push({ pos, to })
    }
  }
  if (!folds.length && !foldsOf(view.state).length) return
  const tr = view.state.tr
  const { head } = view.state.selection
  const outer = folds.find((f) => head >= f.pos + doc.nodeAt(f.pos)!.nodeSize && head < f.to)
  if (outer) tr.setSelection(TextSelection.create(tr.doc, outer.pos + doc.nodeAt(outer.pos)!.nodeSize - 1))
  dispatchMeta(view, { type: 'set', folds }, tr)
}

// ------------------------------------------------------------------- keys

/** Keys around folded sections and the plugin. */
export function createFolding(onChange: () => void) {
  return Extension.create({
    name: 'notterFolding',
    priority: 960,
    addKeyboardShortcuts() {
      const view = () => this.editor.view
      return {
        // At the end of a folded heading: a new line after the hidden section.
        Enter: () => {
          const { state } = view()
          const { selection } = state
          if (!selection.empty) return false
          const { $from } = selection
          if (!isHeading($from.parent) || $from.parentOffset !== $from.parent.content.size) return false
          const fold = foldsOf(state).find((f) => f.pos === $from.before())
          if (!fold) return false
          const tr = state.tr.insert(fold.to, state.schema.nodes.paragraph.create())
          view().dispatch(tr.setSelection(TextSelection.create(tr.doc, fold.to + 1)).scrollIntoView())
          return true
        },
        // Joining with folded text would hide this line: unfold instead.
        Backspace: () => unfoldNeighbour(view(), -1),
        Delete: () => unfoldNeighbour(view(), 1),
      }
    },
    addProseMirrorPlugins() {
      return [foldPlugin(onChange)]
    },
  })
}

function unfoldNeighbour(view: EditorView, dir: -1 | 1): boolean {
  const { state } = view
  const folds = foldsOf(state)
  const { selection } = state
  if (!folds.length || !selection.empty) return false
  const { $from } = selection
  const atEdge = dir < 0 ? $from.parentOffset === 0 : $from.parentOffset === $from.parent.content.size
  if (!atEdge || $from.depth < 1) return false
  const neighbour = dir < 0 ? $from.before() - 1 : $from.after() + 1
  if (neighbour < 0 || neighbour > state.doc.content.size) return false
  if (!foldsHiding(state.doc, folds, neighbour).length) return false
  reveal(view, neighbour)
  return true
}
