// Columns inside a note: 2 or 3 side-by-side boxes, each holding ordinary
// blocks. Saved as an HTML wrapper around plain Markdown (markdown/formats.ts),
// so other apps show the columns one after the other. Narrow editors and
// phones stack them (editor.css).
//
// Editing: a column is "isolating", so Backspace/Delete never merge text
// across columns or out of them. Backspace at the start of a column moves to
// the end of the previous one; in a completely empty set of columns it
// removes them. Columns are never nested (pasting columns into a column
// stacks the pasted blocks) and are always followed by a line to type on.
// The small button on the columns (and "/removecolumns") removes them,
// keeping the text.

import { Extension, Node, type Editor } from '@tiptap/core'
import { Fragment, type Node as PMNode } from '@tiptap/pm/model'
import {
  Plugin,
  PluginKey,
  Selection,
  TextSelection,
  type EditorState,
  type Transaction,
} from '@tiptap/pm/state'
import type { EditorView, NodeView, ViewMutationRecord } from '@tiptap/pm/view'
import { MAX_COLUMNS, MIN_COLUMNS } from './markdown/formats'
import { openMenu, type Choice } from './popup'
import { iconSvg } from './slash-ui'

type Dispatch = ((tr: Transaction) => void) | undefined

export const Column = Node.create({
  name: 'column',
  content: 'block+',
  isolating: true,
  parseHTML() {
    return [{ tag: 'div[data-column]' }]
  },
  renderHTML({ HTMLAttributes }) {
    return ['div', { ...HTMLAttributes, 'data-column': '', class: 'notter-column' }, 0]
  },
})

export const Columns = Node.create({
  name: 'columns',
  group: 'block',
  content: `column{${MIN_COLUMNS},${MAX_COLUMNS}}`,
  parseHTML() {
    return [{ tag: 'div[data-columns]', contentElement: '.notter-columns-grid' }]
  },
  renderHTML({ node, HTMLAttributes }) {
    return [
      'div',
      { ...HTMLAttributes, 'data-columns': '', 'data-count': String(node.childCount), class: 'notter-columns' },
      ['div', { class: 'notter-columns-grid' }, 0],
    ]
  },
  addNodeView() {
    return ({ node, getPos, editor }) => new ColumnsView(node, getPos, editor)
  },
})

/** Keys and the clean-up plugin (an extension of its own: node priority would change the schema). */
export const ColumnsBehaviour = Extension.create({
  name: 'notterColumns',
  priority: 950,
  addKeyboardShortcuts() {
    return {
      Backspace: () => backspace(this.editor.state, this.editor.view.dispatch),
      Delete: () => deleteForward(this.editor.state, this.editor.view.dispatch),
    }
  },
  addProseMirrorPlugins() {
    return [columnsPlugin()]
  },
})

// -------------------------------------------------------------- node view

class ColumnsView implements NodeView {
  dom: HTMLElement
  contentDOM: HTMLElement
  private button: HTMLButtonElement

  constructor(
    private node: PMNode,
    private getPos: () => number | undefined,
    private editor: Editor,
  ) {
    this.dom = document.createElement('div')
    this.dom.className = 'notter-columns'
    this.dom.dataset.columns = ''
    this.button = document.createElement('button')
    this.button.type = 'button'
    this.button.className = 'notter-columns-button'
    this.button.contentEditable = 'false'
    this.button.title = 'Columns: add or remove'
    this.button.setAttribute('aria-label', 'Columns options')
    this.button.setAttribute('aria-haspopup', 'menu')
    this.button.innerHTML = iconSvg('columns')
    this.button.addEventListener('mousedown', (event) => event.preventDefault())
    this.button.addEventListener('click', () => {
      const pos = this.getPos()
      if (pos === undefined || !this.editor.isEditable) return
      openMenu(this.button, columnsChoices(this.editor.view, pos), 'Columns')
    })
    this.contentDOM = document.createElement('div')
    this.contentDOM.className = 'notter-columns-grid'
    this.dom.append(this.button, this.contentDOM)
    this.render()
  }

  update(node: PMNode): boolean {
    if (node.type !== this.node.type) return false
    this.node = node
    this.render()
    return true
  }

  stopEvent(event: Event): boolean {
    return event.target instanceof globalThis.Node && this.button.contains(event.target)
  }

  ignoreMutation(mutation: ViewMutationRecord): boolean {
    if (mutation.type === 'selection') return false
    return this.button.contains(mutation.target) || mutation.target === this.dom
  }

  private render() {
    this.dom.dataset.count = String(this.node.childCount)
  }
}

/** The columns button's menu. */
export function columnsChoices(view: EditorView, pos: number): Choice[] {
  const node = view.state.doc.nodeAt(pos)
  if (node?.type.name !== 'columns') return []
  const act = (command: (state: EditorState, dispatch: Dispatch, at: number) => boolean) => () => {
    if (view.state.doc.nodeAt(pos)?.type.name !== 'columns') return
    command(view.state, view.dispatch, pos)
    view.focus()
  }
  const choices: Choice[] = []
  if (node.childCount < MAX_COLUMNS) choices.push({ label: 'Add a third column', icon: 'columnAdd', run: act(addColumn) })
  else choices.push({ label: 'Two columns (merge the last two)', icon: 'columns', run: act(mergeLastColumn) })
  choices.push({ label: 'Remove columns (keep text)', icon: 'columnsOff', run: act(removeColumns) })
  return choices
}

// --------------------------------------------------------------- commands

/** The innermost columns around the selection, or null. */
export function columnsAround(state: EditorState): { pos: number; node: PMNode; index: number } | null {
  const { $from } = state.selection
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type.name === 'columns') return { pos: $from.before(d), node: $from.node(d), index: d < $from.depth ? $from.index(d) : 0 }
  }
  return null
}

const emptyParagraph = (state: EditorState) => state.schema.nodes.paragraph.create()
const isEmptyParagraph = (node: PMNode | null | undefined) => node?.type.name === 'paragraph' && node.content.size === 0
const isEmptyColumn = (column: PMNode) => column.childCount === 1 && isEmptyParagraph(column.firstChild)
const isEmptyColumns = (columns: PMNode) => {
  let empty = true
  columns.forEach((c) => (empty &&= isEmptyColumn(c)))
  return empty
}

/**
 * New empty columns below the current line (on an empty line other than the
 * title: in its place), with the caret in the first one. Not inside columns.
 */
export function insertColumns(count: number, state: EditorState, dispatch: Dispatch): boolean {
  const { columns, column } = state.schema.nodes
  if (!columns || columnsAround(state) || count < MIN_COLUMNS || count > MAX_COLUMNS) return false
  if (dispatch) {
    const { doc } = state
    const $pos = state.selection.$from
    const index = Math.min($pos.index(0), doc.childCount - 1)
    let start = 0
    for (let i = 0; i < index; i++) start += doc.child(i).nodeSize
    const top = doc.child(index)
    const node = columns.create(
      null,
      Array.from({ length: count }, () => column.create(null, emptyParagraph(state))),
    )
    const tr = state.tr
    let at = start + top.nodeSize
    if (isEmptyParagraph(top) && index > 0) {
      at = start
      tr.replaceWith(start, start + top.nodeSize, node)
    } else {
      tr.insert(at, node)
    }
    if (at + node.nodeSize >= tr.doc.content.size) tr.insert(tr.doc.content.size, emptyParagraph(state))
    dispatch(tr.setSelection(TextSelection.create(tr.doc, at + 3)).scrollIntoView())
  }
  return true
}

/** One more (empty) column on the right, with the caret in it. */
export function addColumn(state: EditorState, dispatch: Dispatch, at?: number): boolean {
  const found = at === undefined ? columnsAround(state) : { pos: at, node: state.doc.nodeAt(at)! }
  if (!found || found.node.type.name !== 'columns' || found.node.childCount >= MAX_COLUMNS) return false
  if (dispatch) {
    const end = found.pos + found.node.nodeSize - 1
    const tr = state.tr.insert(end, state.schema.nodes.column.create(null, emptyParagraph(state)))
    dispatch(tr.setSelection(TextSelection.create(tr.doc, end + 2)).scrollIntoView())
  }
  return true
}

/** Three columns become two: the last column's blocks go to the end of the one before. */
export function mergeLastColumn(state: EditorState, dispatch: Dispatch, at?: number): boolean {
  const found = at === undefined ? columnsAround(state) : { pos: at, node: state.doc.nodeAt(at)! }
  if (!found || found.node.type.name !== 'columns' || found.node.childCount <= MIN_COLUMNS) return false
  if (dispatch) {
    const last = found.node.lastChild!
    const lastStart = found.pos + found.node.nodeSize - 1 - last.nodeSize
    const tr = state.tr.delete(lastStart, lastStart + last.nodeSize)
    if (!isEmptyColumn(last)) tr.insert(lastStart - 1, last.content)
    dispatch(tr.scrollIntoView())
  }
  return true
}

/** Replaces the columns with their blocks, one column after the other (empty columns are dropped). */
export function removeColumns(state: EditorState, dispatch: Dispatch, at?: number): boolean {
  const found = at === undefined ? columnsAround(state) : { pos: at, node: state.doc.nodeAt(at)! }
  if (!found || found.node.type.name !== 'columns') return false
  if (dispatch) {
    const { pos, node } = found
    const { from } = state.selection
    const blocks: PMNode[] = []
    let caret: number | null = null
    let columnStart = pos + 1
    node.forEach((column) => {
      const contentStart = columnStart + 1
      const keep = !isEmptyColumn(column)
      if (from >= contentStart && from < columnStart + column.nodeSize - 1) {
        // Where the caret's column ends up, plus its offset inside the column.
        const before = blocks.reduce((size, b) => size + b.nodeSize, 0)
        caret = pos + before + (from - contentStart)
      }
      if (keep) column.forEach((b) => blocks.push(b))
      columnStart += column.nodeSize
    })
    if (!blocks.length) blocks.push(emptyParagraph(state))
    const tr = state.tr.replaceWith(pos, pos + node.nodeSize, Fragment.fromArray(blocks))
    const target = Math.min(caret ?? tr.mapping.map(from), tr.doc.content.size)
    dispatch(tr.setSelection(Selection.near(tr.doc.resolve(target))).scrollIntoView())
  }
  return true
}

// ------------------------------------------------------------------- keys

/** Backspace at the start of a column, or of the line after columns. */
function backspace(state: EditorState, dispatch: Dispatch): boolean {
  const { selection } = state
  if (!(selection instanceof TextSelection) || !selection.empty) return false
  const { $from } = selection
  if ($from.parentOffset !== 0 || $from.depth < 1) return false
  const depth = $from.depth
  const container = $from.node(depth - 1)
  const index = $from.index(depth - 1)

  if (container.type.name === 'column' && index === 0) {
    const columns = $from.node(depth - 2)
    const columnsPos = $from.before(depth - 2)
    if (isEmptyColumns(columns)) {
      // Nothing in any column: Backspace removes the columns.
      if (dispatch) {
        const tr = state.tr.replaceWith(columnsPos, columnsPos + columns.nodeSize, emptyParagraph(state))
        dispatch(tr.setSelection(TextSelection.create(tr.doc, columnsPos + 1)).scrollIntoView())
      }
      return true
    }
    // An empty heading first turns into body text (TipTap's own Backspace).
    if (!$from.parent.type.isTextblock || ($from.parent.type.name !== 'paragraph' && $from.parent.content.size === 0)) return false
    // An empty first line with more below it: delete the line.
    if (isEmptyParagraph($from.parent) && container.childCount > 1) {
      if (dispatch) {
        const start = $from.before(depth)
        const tr = state.tr.delete(start, start + $from.parent.nodeSize)
        dispatch(tr.setSelection(Selection.near(tr.doc.resolve(start + 1), 1)).scrollIntoView())
      }
      return true
    }
    const columnIndex = $from.index(depth - 2)
    if (columnIndex > 0 && dispatch) {
      const columnStart = $from.before(depth - 1)
      dispatch(state.tr.setSelection(Selection.near(state.doc.resolve(columnStart - 1), -1)).scrollIntoView())
    }
    return true // never merge across or out of columns
  }

  if (index > 0 && container.child(index - 1).type.name === 'columns') {
    if (dispatch) {
      const blockStart = $from.before(depth)
      const last = depth === 1 && index === container.childCount - 1
      const tr = state.tr
      if (isEmptyParagraph($from.parent) && !last) tr.delete(blockStart, blockStart + $from.parent.nodeSize)
      // The end of the last column.
      dispatch(tr.setSelection(Selection.near(tr.doc.resolve(blockStart - 2), -1)).scrollIntoView())
    }
    return true
  }
  return false
}

/** Delete at the end of a column, or of the line before columns. */
function deleteForward(state: EditorState, dispatch: Dispatch): boolean {
  const { selection } = state
  if (!(selection instanceof TextSelection) || !selection.empty) return false
  const { $from } = selection
  if ($from.parentOffset !== $from.parent.content.size || $from.depth < 1) return false
  const depth = $from.depth
  const container = $from.node(depth - 1)
  const index = $from.index(depth - 1)

  if (container.type.name === 'column' && index === container.childCount - 1) {
    const columns = $from.node(depth - 2)
    const columnIndex = $from.index(depth - 2)
    if (columnIndex < columns.childCount - 1 && dispatch) {
      const nextStart = $from.after(depth - 1)
      dispatch(state.tr.setSelection(Selection.near(state.doc.resolve(nextStart + 1), 1)).scrollIntoView())
    }
    return true
  }

  if (index < container.childCount - 1 && container.child(index + 1).type.name === 'columns') {
    if (dispatch) {
      const blockStart = $from.before(depth)
      const tr = state.tr
      let columnsStart = $from.after(depth)
      if (isEmptyParagraph($from.parent)) {
        tr.delete(blockStart, columnsStart)
        columnsStart = blockStart
      }
      dispatch(tr.setSelection(Selection.near(tr.doc.resolve(columnsStart + 2), 1)).scrollIntoView())
    }
    return true
  }
  return false
}

// ----------------------------------------------------------------- plugin

/**
 * Keeps columns well-formed after any change: columns pasted or dropped into
 * a column are stacked instead, and the note never ends with columns (there
 * is always a line below them to type on).
 */
function columnsPlugin(): Plugin {
  return new Plugin({
    key: new PluginKey('notterColumns'),
    appendTransaction: (transactions, _old, state) => {
      if (!transactions.some((tr) => tr.docChanged)) return null
      const { columns } = state.schema.nodes
      const nested: { pos: number; node: PMNode }[] = []
      let any = false
      state.doc.forEach((top, offset) => {
        if (top.type !== columns) return
        any = true
        top.descendants((node, pos) => {
          if (node.type === columns) {
            nested.push({ pos: offset + 1 + pos, node })
            return false
          }
          return !node.isTextblock
        })
      })
      if (!any) return null
      const tr = state.tr
      for (const { pos, node } of nested.reverse()) {
        const blocks: PMNode[] = []
        node.forEach((column) => column.forEach((b) => blocks.push(b)))
        tr.replaceWith(pos, pos + node.nodeSize, blocks)
      }
      if (tr.doc.lastChild?.type === columns) tr.insert(tr.doc.content.size, state.schema.nodes.paragraph.create())
      return tr.docChanged ? tr : null
    },
  })
}
