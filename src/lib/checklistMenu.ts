// Tidying the checklist holding the caret (see editor/checklists.ts): in the
// note's ••• menu while the caret is in a checklist, and in the Ctrl+/ list.

import type { ChecklistAction, NotterEditor } from './editor'
import { store, type MenuItem } from './store.svelte'

/** Runs a checklist action, or says why it can't. */
export function runChecklistAction(ed: NotterEditor, action: ChecklistAction) {
  if (!ed.checklistAction(action)) store.notify('Put the cursor in a checklist first.')
}

/** For the ••• menu: nothing unless the caret is in a checklist; what has nothing to do is greyed out. */
export function checklistMenuItems(ed: NotterEditor): MenuItem[] {
  const c = ed.checklistInfo()
  if (!c) return []
  const run = (a: ChecklistAction) => () => runChecklistAction(ed, a)
  const none = c.checked === 0
  const all = c.checked === c.items
  return [
    { label: 'Move Checked Items to Bottom', icon: 'checked-down', disabled: none || all, action: run('moveCheckedToBottom') },
    { label: 'Uncheck All', icon: 'uncheck-all', disabled: none, action: run('uncheckAll') },
    { label: 'Check All', icon: 'checklist', disabled: all, action: run('checkAll') },
    { label: 'Delete Checked Items', icon: 'trash', danger: true, disabled: none, action: run('deleteChecked') },
  ]
}
