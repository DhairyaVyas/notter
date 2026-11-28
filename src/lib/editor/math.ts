// Math ghost results ("rent + food =" shows a grey "2050" after the "=").
//
// After the document changes (debounced) every textblock's text is sent, top
// to bottom, to `evaluateMath` (one entry per textblock; code blocks and table
// cells are sent as "" so they never define variables or show results). The
// results come back asynchronously and are shown as widget decorations at the
// end of their line. They are never part of the document, so they are never
// saved; Tab on a line with a ghost writes it into the note.

import type { Node as PMNode } from '@tiptap/pm/model'
import { Plugin, PluginKey, TextSelection, type EditorState, type Transaction } from '@tiptap/pm/state'
import { Decoration, DecorationSet, type EditorView } from '@tiptap/pm/view'

export type EvaluateMath = (lines: string[]) => Promise<{ line: number; result: string }[]>

interface MathState {
  enabled: boolean
  decorations: DecorationSet
}

type MathMeta = { type: 'enable'; on: boolean } | { type: 'results'; ghosts: Ghost[] }

interface Ghost {
  /** Position at the end of the textblock's content. */
  pos: number
  result: string
  lineText: string
}

export const mathKey = new PluginKey<MathState>('notterMath')

const DEBOUNCE_MS = 120

/** One entry per textblock, in document order, plus where each one ends. */
export function collectMathLines(doc: PMNode): { lines: string[]; ends: number[] } {
  const lines: string[] = []
  const ends: number[] = []
  doc.descendants((node, pos, parent) => {
    if (!node.isTextblock) return true
    const excluded =
      !!node.type.spec.code || parent?.type.name === 'tableCell' || parent?.type.name === 'tableHeader'
    lines.push(excluded ? '' : node.textBetween(0, node.content.size, ' ', ' ').replace(/\n/g, ' '))
    ends.push(pos + 1 + node.content.size)
    return false
  })
  return { lines, ends }
}

const endsWithEquals = (text: string) => /=\s*$/.test(text)

function ghostDecoration(ghost: Ghost): Decoration {
  const text = (/\s$/.test(ghost.lineText) ? '' : ' ') + ghost.result
  return Decoration.widget(
    ghost.pos,
    () => {
      const span = document.createElement('span')
      span.className = 'math-ghost'
      span.textContent = text
      span.setAttribute('contenteditable', 'false')
      span.setAttribute('aria-hidden', 'true')
      return span
    },
    { side: 1, key: `math:${text}`, ignoreSelection: true, marks: [], mathResult: ghost.result },
  )
}

/** Drops ghosts whose line was edited so that it no longer ends with "=". */
function pruneGhosts(set: DecorationSet, doc: PMNode): DecorationSet {
  const stale = set.find().filter((deco) => {
    const $pos = doc.resolve(deco.from)
    return !$pos.parent.isTextblock || deco.from !== $pos.end() || !endsWithEquals($pos.parent.textContent)
  })
  return stale.length ? set.remove(stale) : set
}

export function mathPlugin(evaluate: EvaluateMath, initiallyEnabled: () => boolean): Plugin<MathState> {
  return new Plugin<MathState>({
    key: mathKey,
    state: {
      init: () => ({ enabled: initiallyEnabled(), decorations: DecorationSet.empty }),
      apply(tr: Transaction, value: MathState, _old: EditorState, state: EditorState): MathState {
        const meta = tr.getMeta(mathKey) as MathMeta | undefined
        if (meta?.type === 'enable') return { enabled: meta.on, decorations: DecorationSet.empty }
        if (meta?.type === 'results') {
          if (!value.enabled) return value
          return { enabled: true, decorations: DecorationSet.create(state.doc, meta.ghosts.map(ghostDecoration)) }
        }
        if (!tr.docChanged || value.decorations === DecorationSet.empty) return value
        return { ...value, decorations: pruneGhosts(value.decorations.map(tr.mapping, tr.doc), tr.doc) }
      },
    },
    props: {
      decorations: (state) => mathKey.getState(state)?.decorations,
    },
    view: (view) => new MathScheduler(view, evaluate),
  })
}

class MathScheduler {
  private timer: ReturnType<typeof setTimeout> | null = null
  private request = 0
  private destroyed = false

  constructor(
    private view: EditorView,
    private evaluate: EvaluateMath,
  ) {
    this.schedule()
  }

  update(view: EditorView, prev: EditorState) {
    const was = mathKey.getState(prev)?.enabled
    const now = mathKey.getState(view.state)?.enabled
    if (!now) this.cancel()
    else if (!was || view.state.doc !== prev.doc) this.schedule()
  }

  destroy() {
    this.destroyed = true
    this.cancel()
  }

  private cancel() {
    if (this.timer) clearTimeout(this.timer)
    this.timer = null
    this.request++ // ignore any response still in flight
  }

  private schedule() {
    this.cancel()
    if (!mathKey.getState(this.view.state)?.enabled) return
    this.timer = setTimeout(() => void this.run(), DEBOUNCE_MS)
  }

  private async run() {
    this.timer = null
    const doc = this.view.state.doc
    const { lines, ends } = collectMathLines(doc)
    const id = ++this.request
    let results: { line: number; result: string }[] = []
    if (lines.some(endsWithEquals)) {
      try {
        results = await this.evaluate(lines)
      } catch {
        return // errors appear subtly or not at all
      }
    }
    // A newer request was made, or the document changed meanwhile: a fresh
    // evaluation is already scheduled, so drop this (stale) response.
    if (this.destroyed || id !== this.request || this.view.state.doc !== doc) return
    if (!mathKey.getState(this.view.state)?.enabled) return
    const ghosts: Ghost[] = []
    for (const r of results ?? []) {
      const result = typeof r?.result === 'string' ? r.result.trim() : ''
      const line = lines[r?.line]
      if (!result || line === undefined || !endsWithEquals(line)) continue
      ghosts.push({ pos: ends[r.line], result, lineText: line })
    }
    const tr = this.view.state.tr.setMeta(mathKey, { type: 'results', ghosts } satisfies MathMeta)
    this.view.dispatch(tr.setMeta('addToHistory', false))
  }
}

export function setMathEnabled(view: EditorView, on: boolean) {
  if (!mathKey.get(view.state)) return
  view.dispatch(view.state.tr.setMeta(mathKey, { type: 'enable', on } satisfies MathMeta).setMeta('addToHistory', false))
}

/** Tab: write the ghost result of the cursor's line into the note. */
export function acceptGhost(state: EditorState, dispatch?: (tr: Transaction) => void): boolean {
  const math = mathKey.getState(state)
  if (!math?.enabled || !state.selection.empty) return false
  const { $from } = state.selection
  if (!$from.parent.isTextblock) return false
  const end = $from.end()
  const ghost = math.decorations.find(end, end).find((deco) => typeof deco.spec.mathResult === 'string')
  if (!ghost) return false
  if (dispatch) {
    const insert = (/\s$/.test($from.parent.textContent) ? '' : ' ') + ghost.spec.mathResult
    const tr = state.tr.insertText(insert, end)
    tr.setSelection(TextSelection.create(tr.doc, end + insert.length))
    dispatch(tr.scrollIntoView())
  }
  return true
}
