// The menu for a table in a note: from the toolbar's table button (with the
// caret in a table) or a right-click in a table cell.

import type { NotterEditor, TableAction } from './editor'
import { store, type MenuItem } from './store.svelte'

/** Sorts the table's rows by the caret's column, or says why it can't. */
export function sortTable(ed: NotterEditor, action: 'sortAsc' | 'sortDesc') {
  if (!ed.active().table) store.notify('Put the cursor in a table column first.')
  else if (!ed.tableAction(action)) store.notify('This table has merged cells, so its rows can’t be sorted.')
}

export function tableMenuItems(ed: NotterEditor): MenuItem[] {
  const t = ed.active().table
  if (!t) return []
  const run = (a: TableAction) => () => void ed.tableAction(a)
  // The header row stays on top: with one row under it there's nothing to sort.
  const fewRows = t.rows < 3
  return [
    // Markdown tables start with their one header row: nothing goes above it.
    { label: 'Add Row Above', icon: 'row-above', disabled: t.inHeader, action: run('rowAbove') },
    { label: 'Add Row Below', icon: 'row-below', action: run('rowBelow') },
    { label: 'Add Column Left', icon: 'col-left', action: run('colLeft') },
    { label: 'Add Column Right', icon: 'col-right', action: run('colRight') },
    { label: 'Sort Column A→Z', icon: 'sort-az', disabled: fewRows, action: () => sortTable(ed, 'sortAsc') },
    { label: 'Sort Column Z→A', icon: 'sort-za', disabled: fewRows, action: () => sortTable(ed, 'sortDesc') },
    { label: 'Delete Row', icon: 'row-delete', danger: true, action: run('deleteRow') },
    { label: 'Delete Column', icon: 'col-delete', danger: true, action: run('deleteCol') },
    { label: 'Delete Table', icon: 'trash', danger: true, action: run('deleteTable') },
  ]
}
