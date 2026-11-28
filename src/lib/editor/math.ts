// Math ghost results ("rent + food =" shows a grey "2050" after the "=").
//
// After the document changes (debounced) every line's text is sent, top to
// bottom, to `evaluateMath` (one entry per visual line; code blocks and table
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

/**
 * One entry per visual line, in document order, plus the position where each
 * line ends. A paragraph can hold several lines (single line breaks in the
 * Markdown file, or hard breaks), and each of them is evaluated on its own.
 * Code blocks and table cells are sent as "" so they never define variables.
 */
export function collectMathLines(doc: PMNode): { lines: string[]; ends: number[] } {
  const lines: string[] = []
  const ends: number[] = []
  doc.descendants((node, pos, parent) => {
    if (!node.isTextblock) return true
    const excluded =
      !!node.type.spec.code || parent?.type.name === 'tableCell' || parent?.type.name === 'tableHeader'
    if (excluded) {
      lines.push('')
      ends.push(pos + 1 + node.content.size)
      return false
    }
    let cur = ''
    node.forEach((child, offset) => {
      const base = pos + 1 + offset
      if (child.type.name === 'hardBreak') {
        lines.push(cur)
        ends.push(base)
        cur = ''
      } else if (child.isText) {
        const t = child.text ?? ''
        let from = 0
        for (let i = t.indexOf('\n'); i !== -1; i = t.indexOf('\n', i + 1)) {
          lines.push(cur + t.slice(from, i))
          ends.push(base + i)
          cur = ''
          from = i + 1
        }
        cur += t.slice(from)
      } else {
        cur += ' '
      }
    })
    lines.push(cur)
    ends.push(pos + 1 + node.content.size)
    return false
  })
  return { lines, ends }
}

/** Text of the line that `pos` belongs to: before it, and the rest after it. */
function lineAround(doc: PMNode, pos: number): { before: string; after: string; end: number } | null {
  const $pos = doc.resolve(pos)
  const block = $pos.parent
  if (!block.isTextblock) return null
  const text = block.textBetween(0, block.content.size, undefined, '\n')
  const offset = block.textBetween(0, $pos.parentOffset, undefined, '\n').length
  const lineStart = text.lastIndexOf('\n', offset - 1) + 1
  let lineEnd = text.indexOf('\n', offset)
  if (lineEnd === -1) lineEnd = text.length
  return {
    before: text.slice(lineStart, offset),
    after: text.slice(offset, lineEnd),
    end: $pos.start() + lineEnd,
  }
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
      span.title = 'Click (or press Tab) to write the result into the note'
      return span
    },
    { side: 1, key: `math:${text}`, ignoreSelection: true, marks: [], mathResult: ghost.result },
  )
}

/** Drops ghosts whose line was edited so that it no longer ends with "=". */
function pruneGhosts(set: DecorationSet, doc: PMNode): DecorationSet {
  const stale = set.find().filter((deco) => {
    const line = lineAround(doc, deco.from)
    return !line || line.after !== '' || !endsWithEquals(line.before)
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
      handleDOMEvents: {
        // Clicking or tapping a grey result writes it into the note (phones have no Tab key).
        mousedown(view, event) {
          const el = event.target instanceof Element ? event.target.closest('.math-ghost') : null
          if (!el || !view.editable) return false
          event.preventDefault()
          return acceptGhostAt(view, view.posAtDOM(el, 0))
        },
      },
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

/** Writes the ghost result shown at `pos` (a line end) into the note. */
export function acceptGhostAt(view: EditorView, pos: number): boolean {
  const { state } = view
  const math = mathKey.getState(state)
  if (!math?.enabled) return false
  const ghost = math.decorations.find(pos, pos).find((deco) => typeof deco.spec.mathResult === 'string')
  if (!ghost) return false
  const line = lineAround(state.doc, ghost.from)
  if (!line) return false
  const lineText = line.before + line.after
  const insert = (/\s$/.test(lineText) ? '' : ' ') + ghost.spec.mathResult
  const tr = state.tr.insertText(insert, ghost.from)
  tr.setSelection(TextSelection.create(tr.doc, ghost.from + insert.length))
  view.dispatch(tr.scrollIntoView())
  view.focus()
  return true
}

/** Tab: write the ghost result of the cursor's line into the note. */
export function acceptGhost(state: EditorState, dispatch?: (tr: Transaction) => void): boolean {
  const math = mathKey.getState(state)
  if (!math?.enabled || !state.selection.empty) return false
  const { $from } = state.selection
  if (!$from.parent.isTextblock) return false
  const line = lineAround(state.doc, $from.pos)
  if (!line) return false
  const end = line.end
  const ghost = math.decorations.find(end, end).find((deco) => typeof deco.spec.mathResult === 'string')
  if (!ghost) return false
  if (dispatch) {
    const lineText = line.before + line.after
    const insert = (/\s$/.test(lineText) ? '' : ' ') + ghost.spec.mathResult
    const tr = state.tr.insertText(insert, end)
    tr.setSelection(TextSelection.create(tr.doc, end + insert.length))
    dispatch(tr.scrollIntoView())
  }
  return true
}
