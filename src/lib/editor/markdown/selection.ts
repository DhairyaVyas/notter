// "Copy as Markdown" for a selection: the selected part of the note written
// the way it is in the file.
//
// - Part of one line: just that text, with its **bold**, [links](…) and so on,
//   but not the line's "## " or "- [ ] " (they weren't selected).
// - A whole line: with its "## " or list marker ("3. ", "- [x] ").
// - Several lines: with their headings, lists, quotes, tables and code fences.
// - Table cells: a Markdown table of those cells.

import { Fragment, type Node as PMNode } from '@tiptap/pm/model'
import type { EditorState } from '@tiptap/pm/state'
import { CellSelection } from '@tiptap/pm/tables'
import { serializeMarkdown } from './serialize'

const LISTS = new Set(['bulletList', 'orderedList', 'taskList'])
const ITEMS = new Set(['listItem', 'taskItem'])
/** Kept around selected blocks: they're written as markers on the selected lines. */
const CONTAINERS = new Set([...LISTS, ...ITEMS, 'blockquote', 'callout', 'table', 'tableRow'])

/** The selection as Markdown, or null when nothing is selected. */
export function selectionMarkdown(state: EditorState): string | null {
  const sel = state.selection
  if (sel.empty) return null
  if (sel instanceof CellSelection) {
    const content = sel.content().content
    const table = content.firstChild?.type.name === 'table' ? content : Fragment.from(sel.$anchorCell.node(-1).copy(content))
    return write(table)
  }
  const { $from, $to } = sel
  const depth = $from.sharedDepth(sel.to)
  const shared = $from.node(depth)
  let blocks: Fragment
  let d: number
  if (shared.isTextblock) {
    const whole = $from.parentOffset === 0 && $to.parentOffset === shared.content.size
    if (!whole) {
      // Code and formulas: the characters as they are, nothing to escape.
      if (shared.type.spec.code) return state.doc.textBetween(sel.from, sel.to)
      const part = shared.content.cut($from.parentOffset, $to.parentOffset)
      return write(Fragment.from(state.schema.nodes.paragraph.create(null, part)))
    }
    blocks = Fragment.from(shared)
    d = depth - 1
  } else {
    blocks = state.doc.slice(sel.from, sel.to).content
    d = depth
  }
  // Inside the lists, quotes or table around it (but not the lists around those).
  while (d > 0 && CONTAINERS.has($from.node(d).type.name)) {
    const node = $from.node(d)
    // Starting at a list item's second paragraph: not a new list item.
    if (ITEMS.has(node.type.name) && $from.index(d) !== 0) break
    blocks = Fragment.from(node.copy(blocks))
    d--
    if (LISTS.has(node.type.name)) break
  }
  return write(fixLeftEdge(blocks, $from, d + 1))
}

type Resolved = EditorState['selection']['$from']

/**
 * The blocks along the selection's left edge were cut where it starts: a
 * numbered list there keeps its numbers, and a list item that lost its own
 * line (the selection starts in a list inside it) gives way to that list.
 * `d` is the depth in the note of the fragment's blocks.
 */
function fixLeftEdge(blocks: Fragment, $from: Resolved, d: number): Fragment {
  const first = blocks.firstChild
  if (!first || d > $from.depth) return blocks
  let fixed: PMNode[] = [first]
  if (LISTS.has(first.type.name)) {
    const items = fixLeftEdge(first.content, $from, d + 1)
    const item = items.firstChild
    if (item && ITEMS.has(item.type.name) && item.firstChild && LISTS.has(item.firstChild.type.name)) {
      // [list [item [inner list, …], next items]] -> [inner list, …, list [next items]]
      const rest = items.cut(item.nodeSize)
      fixed = [...children(item.content)]
      if (rest.size) fixed.push(numbered(first, $from.index(d) + 1, rest))
    } else {
      fixed = [numbered(first, $from.index(d), items)]
    }
  } else if (!first.isTextblock && !first.isLeaf) {
    fixed = [first.copy(fixLeftEdge(first.content, $from, d + 1))]
  }
  return Fragment.fromArray([...fixed, ...children(blocks.cut(first.nodeSize))])
}

/** `list` with just `items`, the first of which was its item number `skipped` (from 0). */
function numbered(list: PMNode, skipped: number, items: Fragment): PMNode {
  if (list.type.name !== 'orderedList') return list.copy(items)
  return list.type.create({ ...list.attrs, start: Number(list.attrs.start ?? 1) + skipped }, items)
}

function children(f: Fragment): PMNode[] {
  const out: PMNode[] = []
  f.forEach((n) => out.push(n))
  return out
}

function write(blocks: Fragment): string {
  let nodes = children(blocks)
  // An inline node on its own (a selected picture or chip) goes in a line.
  if (nodes[0]?.isInline) nodes = [nodes[0].type.schema.nodes.paragraph.create(null, blocks)]
  // The empty end of the line before, where the selection began.
  while (nodes[0]?.type.name === 'paragraph' && nodes[0].childCount === 0) nodes.shift()
  if (!nodes.length) return ''
  return serializeMarkdown(nodes[0].type.schema.topNodeType.create(null, nodes)).replace(/\n$/, '')
}
