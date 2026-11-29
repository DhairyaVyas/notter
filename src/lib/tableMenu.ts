// The menu for a table in a note: from the toolbar's table button (with the
// caret in a table) or a right-click in a table cell.

import type { NotterEditor, TableAction } from './editor'
import type { MenuItem } from './store.svelte'

export function tableMenuItems(ed: NotterEditor): MenuItem[] {
  const t = ed.active().table
  if (!t) return []
  const run = (a: TableAction) => () => void ed.tableAction(a)
  return [
    // Markdown tables start with their one header row: nothing goes above it.
    { label: 'Add Row Above', icon: 'row-above', disabled: t.inHeader, action: run('rowAbove') },
    { label: 'Add Row Below', icon: 'row-below', action: run('rowBelow') },
    { label: 'Add Column Left', icon: 'col-left', action: run('colLeft') },
    { label: 'Add Column Right', icon: 'col-right', action: run('colRight') },
    { label: 'Delete Row', icon: 'row-delete', danger: true, action: run('deleteRow') },
    { label: 'Delete Column', icon: 'col-delete', danger: true, action: run('deleteCol') },
    { label: 'Delete Table', icon: 'trash', danger: true, action: run('deleteTable') },
  ]
}
