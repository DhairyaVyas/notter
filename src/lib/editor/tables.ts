// Adding and removing table rows and columns: the toolbar's table menu, the
// right-click menu in a table and the table slash commands all come here.
//
// Markdown (GFM) tables always start with exactly one header row, so nothing
// goes above it, and deleting it makes the next row the header.

import type { Node as PMNode, Schema } from '@tiptap/pm/model'
import { TextSelection, type Command, type EditorState, type Transaction } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'
import {
  CellSelection,
  TableMap,
  addColumnAfter,
  addColumnBefore,
  addRowAfter,
  addRowBefore,
  cellAround,
  deleteColumn,
  deleteRow,
  deleteTable,
  isInTable,
  selectedRect,
} from '@tiptap/pm/tables'

export type TableAction = 'rowAbove' | 'rowBelow' | 'colLeft' | 'colRight' | 'deleteRow' | 'deleteCol' | 'deleteTable'

export interface TableInfo {
  /** The caret is in the header row (no row can go above it). */
  inHeader: boolean
  rows: number
  cols: number
}

type Rect = ReturnType<typeof selectedRect>

/** Where the caret is, if it's in a table. */
export function tableInfo(state: EditorState): TableInfo | null {
  if (!isInTable(state)) return null
  try {
    const rect = selectedRect(state)
    return { inHeader: rect.top === 0, rows: rect.map.height, cols: rect.map.width }
  } catch {
    return null
  }
}

/** Runs `cmd`, then puts the caret in the cell at `at(rect)` (the new row or column). */
function thenCaret(cmd: Command, at: (rect: Rect) => [row: number, col: number]): Command {
  return (state, dispatch) => {
    const rect = selectedRect(state)
    return cmd(
      state,
      dispatch &&
        ((tr) => {
          const table = tr.doc.nodeAt(rect.tableStart - 1)
          if (table) {
            const map = TableMap.get(table)
            const [row, col] = at(rect)
            if (row < map.height && col < map.width) {
              const cell = rect.tableStart + map.positionAt(row, col, table)
              tr.setSelection(TextSelection.near(tr.doc.resolve(cell + 1)))
            }
          }
          dispatch(tr.scrollIntoView())
        }),
    )
  }
}

/** After the header row was deleted: the new first row becomes the header. */
function promoteHeader(tr: Transaction, tableStart: number) {
  const row = tr.doc.nodeAt(tableStart - 1)?.firstChild
  const header = tr.doc.type.schema.nodes.tableHeader
  if (!row || !header) return
  let pos = tableStart + 1
  row.forEach((cell) => {
    if (cell.type !== header) tr.setNodeMarkup(pos, header, cell.attrs)
    pos += cell.nodeSize
  })
}

const rowBelow = thenCaret(addRowAfter, (r) => [r.bottom, r.left])
const rowAbove = thenCaret(addRowBefore, (r) => [r.top, r.left])
const colRight = thenCaret(addColumnAfter, (r) => [r.top, r.right])
const colLeft = thenCaret(addColumnBefore, (r) => [r.top, r.left])

/** A ProseMirror command for `action`; false when it can't be done here (e.g. a row above the header). */
export function tableCommand(action: TableAction): Command {
  return (state, dispatch) => {
    const info = tableInfo(state)
    if (!info) return false
    switch (action) {
      case 'rowAbove':
        return !info.inHeader && rowAbove(state, dispatch)
      case 'rowBelow':
        return rowBelow(state, dispatch)
      case 'colLeft':
        return colLeft(state, dispatch)
      case 'colRight':
        return colRight(state, dispatch)
      case 'deleteTable':
        return deleteTable(state, dispatch)
      case 'deleteRow': {
        const rect = selectedRect(state)
        // Every row: the whole table goes (prosemirror-tables refuses otherwise).
        if (rect.top === 0 && rect.bottom === rect.map.height) return deleteTable(state, dispatch)
        if (!dispatch) return true
        return deleteRow(state, (tr) => {
          if (rect.top === 0) promoteHeader(tr, rect.tableStart)
          dispatch(tr.scrollIntoView())
        })
      }
      case 'deleteCol': {
        const rect = selectedRect(state)
        if (rect.left === 0 && rect.right === rect.map.width) return deleteTable(state, dispatch)
        return deleteColumn(state, dispatch)
      }
    }
  }
}

/**
 * Right-click at (x, y): if that's in a table cell, puts the caret there
 * (keeping a selection that already covers the cell) and returns true.
 */
export function selectCellAt(view: EditorView, x: number, y: number): boolean {
  if (!view.editable) return false
  const hit = view.posAtCoords({ left: x, top: y })
  if (!hit) return false
  const { state } = view
  const cell = cellAround(state.doc.resolve(hit.pos))
  const node = cell?.nodeAfter
  if (!cell || !node) return false
  const sel = state.selection
  let covered = false
  if (sel instanceof CellSelection) sel.forEachCell((_n, pos) => void (pos === cell.pos && (covered = true)))
  else covered = sel.from > cell.pos && sel.to < cell.pos + node.nodeSize
  if (!covered) view.dispatch(state.tr.setSelection(TextSelection.near(state.doc.resolve(hit.pos))))
  view.focus()
  return true
}

/**
 * A table node filled with plain text (e.g. a CSV file). `header`: the first
 * row is the header row; otherwise an empty one is added (Markdown tables
 * always have one). Short rows are padded; line breaks in a cell stay line
 * breaks; spaces around a cell's text are dropped.
 */
export function tableNode(schema: Schema, rows: string[][], header = true): PMNode {
  const width = Math.max(1, ...rows.map((r) => r.length))
  const cell = (type: 'tableHeader' | 'tableCell', text = '') => {
    const inline: PMNode[] = []
    text
      .replace(/\r\n?/g, '\n')
      .trim()
      .split('\n')
      .forEach((line, i) => {
        if (i > 0) inline.push(schema.nodes.hardBreak.create())
        if (line.trim()) inline.push(schema.text(line.trim()))
      })
    return schema.nodes[type].create(null, schema.nodes.paragraph.create(null, inline))
  }
  const row = (type: 'tableHeader' | 'tableCell', cells: string[]) =>
    schema.nodes.tableRow.create(null, Array.from({ length: width }, (_, i) => cell(type, cells[i])))
  return schema.nodes.table.create(null, [
    row('tableHeader', header ? rows[0] : []),
    ...(header ? rows.slice(1) : rows).map((r) => row('tableCell', r)),
  ])
}
