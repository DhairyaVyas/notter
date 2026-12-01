// Adding, removing and sorting table rows and columns: the toolbar's table
// menu, the right-click menu in a table and the table slash commands all come
// here.
//
// Markdown (GFM) tables always start with exactly one header row, so nothing
// goes above it, deleting it makes the next row the header, and sorting
// leaves it on top.

import { closeHistory } from '@tiptap/pm/history'
import { Fragment, type Node as PMNode, type Schema } from '@tiptap/pm/model'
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

export type TableAction =
  | 'rowAbove'
  | 'rowBelow'
  | 'colLeft'
  | 'colRight'
  | 'deleteRow'
  | 'deleteCol'
  | 'deleteTable'
  | 'sortAsc'
  | 'sortDesc'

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

// ------------------------------------------------------------------ sorting

// "10" after "9"; capitals and accents don't count ("apple", "Äpple", "Apple" are equal).
const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })

/** Some cell spans more than one row: the rows can't be moved one by one. */
function hasMergedRows(table: PMNode): boolean {
  let merged = false
  table.forEach((row) => row.forEach((cell) => void ((cell.attrs.rowspan ?? 1) > 1 && (merged = true))))
  return merged
}

/** The text of the row's cell in column `col` (line breaks as spaces, trimmed). */
function textInColumn(row: PMNode, col: number): string {
  let at = 0
  for (let i = 0; i < row.childCount; i++) {
    const cell = row.child(i)
    at += cell.attrs.colspan ?? 1
    if (at > col) return cell.textBetween(0, cell.content.size, ' ', ' ').trim()
  }
  return ''
}

/** False when the table at `pos` can't be sorted (a cell spans several rows); true outside tables. */
export function sortableAt(doc: PMNode, pos: number): boolean {
  const $pos = doc.resolve(pos)
  for (let d = $pos.depth; d > 0; d--) {
    if ($pos.node(d).type.spec.tableRole === 'table') return !hasMergedRows($pos.node(d))
  }
  return true
}

/**
 * Sorts the rows under the header by the caret's column (the first column of
 * a cell selection): A→Z, or Z→A with `desc`. Empty cells go last either way;
 * rows that compare equal keep their order. The selection stays on the same
 * cells of the grid. False if a cell spans several rows.
 */
function sortRows(desc: boolean): Command {
  return (state, dispatch) => {
    const rect = selectedRect(state)
    const { table, tableStart } = rect
    if (hasMergedRows(table)) return false
    const rows: { node: PMNode; text: string }[] = []
    for (let i = 1; i < table.childCount; i++) rows.push({ node: table.child(i), text: textInColumn(table.child(i), rect.left) })
    const sorted = [...rows].sort((a, b) => {
      if (!a.text || !b.text) return (a.text ? 0 : 1) - (b.text ? 0 : 1)
      return desc ? collator.compare(b.text, a.text) : collator.compare(a.text, b.text)
    })
    // Already in order: nothing to change (no undo step).
    if (sorted.every((r, i) => r === rows[i]) || !dispatch) return true

    const from = tableStart + table.child(0).nodeSize
    const tr = state.tr.replaceWith(from, tableStart + table.content.size, Fragment.from(sorted.map((r) => r.node)))
    const newTable = tr.doc.nodeAt(tableStart - 1)!
    const map = TableMap.get(newTable)
    const cellAt = (pos: number) => {
      const { top, left } = rect.map.findCell(pos - tableStart)
      return tableStart + map.positionAt(top, left, newTable)
    }
    const sel = state.selection
    if (sel instanceof CellSelection) {
      tr.setSelection(CellSelection.create(tr.doc, cellAt(sel.$anchorCell.pos), cellAt(sel.$headCell.pos)))
    } else {
      const cell = cellAround(sel.$from)
      if (cell && cell.pos >= from) tr.setSelection(TextSelection.near(tr.doc.resolve(cellAt(cell.pos) + 1)))
    }
    dispatch(closeHistory(tr))
    return true
  }
}

// ------------------------------------------------------------------ commands

const rowBelow = thenCaret(addRowAfter, (r) => [r.bottom, r.left])
const rowAbove = thenCaret(addRowBefore, (r) => [r.top, r.left])
const colRight = thenCaret(addColumnAfter, (r) => [r.top, r.right])
const colLeft = thenCaret(addColumnBefore, (r) => [r.top, r.left])

/**
 * A ProseMirror command for `action`; false when it can't be done here (e.g. a
 * row above the header, or sorting a table with merged rows). Each is one undo step.
 */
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
      case 'sortAsc':
        return sortRows(false)(state, dispatch)
      case 'sortDesc':
        return sortRows(true)(state, dispatch)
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
