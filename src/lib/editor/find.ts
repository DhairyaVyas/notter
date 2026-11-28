// Find in note (Ctrl+F) and search highlighting: case- and accent-insensitive
// ("cafe" matches "Café"), with a "current" match for next/previous.

import type { Node as PMNode } from '@tiptap/pm/model'
import { Plugin, PluginKey, type EditorState, type Transaction } from '@tiptap/pm/state'
import { Decoration, DecorationSet } from '@tiptap/pm/view'

export interface Match {
  from: number
  to: number
}

interface FindState {
  query: string
  matches: Match[]
  current: number
  decorations: DecorationSet
}

export type FindMeta = { type: 'set'; query: string } | { type: 'move'; step: 1 | -1 } | { type: 'clear' }

export const findKey = new PluginKey<FindState>('notterFind')

const EMPTY: FindState = { query: '', matches: [], current: -1, decorations: DecorationSet.empty }
const COMBINING = /\p{M}/gu

/**
 * Folds text for matching (NFD, combining marks removed, lower case) and
 * returns, for every folded UTF-16 unit, the [start, end) range of the
 * original text it came from.
 */
export function foldText(text: string): { folded: string; starts: number[]; ends: number[] } {
  let folded = ''
  const starts: number[] = []
  const ends: number[] = []
  let index = 0
  for (const char of text) {
    const next = index + char.length
    const f = char.normalize('NFD').replace(COMBINING, '').toLowerCase()
    if (f) {
      folded += f
      for (let k = 0; k < f.length; k++) {
        starts.push(index)
        ends.push(next)
      }
    } else if (ends.length) {
      // A lone combining mark belongs to the character before it.
      ends[ends.length - 1] = next
    }
    index = next
  }
  return { folded, starts, ends }
}

export function foldQuery(query: string): string {
  return query.normalize('NFD').replace(COMBINING, '').toLowerCase()
}

export function findMatches(doc: PMNode, query: string): Match[] {
  const needle = foldQuery(query)
  const matches: Match[] = []
  if (!needle) return matches
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true
    // One character per document position: text as is, inline leaves as U+FFFC.
    let text = ''
    node.forEach((child) => {
      text += child.isText ? child.text! : '￼'.repeat(child.nodeSize)
    })
    const { folded, starts, ends } = foldText(text)
    const base = pos + 1
    for (let at = folded.indexOf(needle); at !== -1; at = folded.indexOf(needle, at + needle.length)) {
      matches.push({ from: base + starts[at], to: base + ends[at + needle.length - 1] })
    }
    return false
  })
  return matches
}

function build(query: string, matches: Match[], current: number, doc: PMNode): FindState {
  if (!query) return EMPTY
  const decorations = DecorationSet.create(
    doc,
    matches.map((m, i) =>
      Decoration.inline(m.from, m.to, { class: i === current ? 'find-match find-match-current' : 'find-match' }),
    ),
  )
  return { query, matches, current, decorations }
}

export function findPlugin(): Plugin<FindState> {
  return new Plugin<FindState>({
    key: findKey,
    state: {
      init: () => EMPTY,
      apply(tr: Transaction, value: FindState, _old: EditorState, state: EditorState): FindState {
        const meta = tr.getMeta(findKey) as FindMeta | undefined
        if (meta?.type === 'clear') return EMPTY
        if (meta?.type === 'set') {
          const matches = findMatches(state.doc, meta.query)
          return build(meta.query, matches, matches.length ? 0 : -1, state.doc)
        }
        if (meta?.type === 'move') {
          const n = value.matches.length
          if (!n) return value
          return build(value.query, value.matches, (value.current + meta.step + n) % n, state.doc)
        }
        if (!tr.docChanged || !value.query) return value
        // Re-run the search so highlights stay right while typing; keep the
        // current match near where it was.
        const matches = findMatches(state.doc, value.query)
        let current = -1
        if (matches.length) {
          const previous = value.matches[value.current]
          const anchor = previous ? tr.mapping.map(previous.from, -1) : 0
          current = matches.findIndex((m) => m.to > anchor)
          if (current === -1) current = matches.length - 1
        }
        return build(value.query, matches, current, state.doc)
      },
    },
    props: {
      decorations: (state) => findKey.getState(state)?.decorations,
    },
  })
}
