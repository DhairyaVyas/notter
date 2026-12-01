// Tidying a checklist, like Apple Notes: move the checked items to the
// bottom, uncheck or check everything, delete the checked items.
//
// Each works on the whole checklist holding the caret: the outermost one, so
// with the caret on a sub-item the list it hangs from is tidied too. Sub-items
// count as items (Check All ticks them), and they always stay under their
// item: they move with it and are deleted with it. Nested checklists are
// tidied as well, each on its own level. Every action is one undo step.
//
// Reminders (⏰) on checklist lines follow the boxes, as if each was ticked by
// hand: a ticked line's reminder is done (reminders.ts). So Check All turns
// them off, Uncheck All turns them on again (one whose time has passed shows
// as overdue, but doesn't pop up), and Delete Checked Items removes them with
// their lines.

import { closeHistory } from '@tiptap/pm/history'
import { Fragment, type Node as PMNode, type ResolvedPos } from '@tiptap/pm/model'
import { Selection, TextSelection, type Command, type EditorState } from '@tiptap/pm/state'

export type ChecklistAction = 'moveCheckedToBottom' | 'uncheckAll' | 'checkAll' | 'deleteChecked'

export interface ChecklistInfo {
  /** Items in the checklist, sub-items included. */
  items: number
  /** How many of them are ticked. */
  checked: number
}

const isChecklist = (node: PMNode) => node.type.name === 'taskList'
const isItem = (node: PMNode) => node.type.name === 'taskItem'

/** The outermost checklist around `$pos`, or null. */
export function checklistAround($pos: ResolvedPos): { node: PMNode; pos: number } | null {
  for (let d = 1; d <= $pos.depth; d++) {
    if (isChecklist($pos.node(d))) return { node: $pos.node(d), pos: $pos.before(d) }
  }
  return null
}

/** Is there a checklist around `pos`? (For the slash commands.) */
export const inChecklist = (doc: PMNode, pos: number) => checklistAround(doc.resolve(pos)) !== null

/** The checklist holding the caret: how many items, how many ticked; null outside checklists. */
export function checklistInfo(state: EditorState): ChecklistInfo | null {
  const list = checklistAround(state.selection.$from)
  if (!list) return null
  let items = 0
  let checked = 0
  list.node.descendants((node) => {
    if (isItem(node)) {
      items++
      if (node.attrs.checked) checked++
    }
    return !node.isTextblock
  })
  return { items, checked }
}

/** Ticks (or unticks) every item and sub-item. */
function setAll(checked: boolean): Command {
  return (state, dispatch) => {
    const list = checklistAround(state.selection.$from)
    if (!list) return false
    const tr = state.tr
    list.node.descendants((node, pos) => {
      if (isItem(node) && node.attrs.checked !== checked) tr.setNodeMarkup(list.pos + 1 + pos, undefined, { ...node.attrs, checked })
      return !node.isTextblock
    })
    if (tr.docChanged && dispatch) dispatch(closeHistory(tr))
    return true
  }
}

/** `node` with the checked items of every checklist in it moved below the unchecked ones; unchanged parts are reused. */
function checkedDown(node: PMNode): PMNode {
  if (node.isTextblock || node.isLeaf) return node
  let changed = false
  let kids: PMNode[] = []
  node.forEach((child) => {
    const out = checkedDown(child)
    if (out !== child) changed = true
    kids.push(out)
  })
  if (isChecklist(node)) {
    // Stable: each group keeps its order.
    const order = [...kids.filter((i) => !i.attrs.checked), ...kids.filter((i) => i.attrs.checked)]
    if (order.some((item, i) => item !== kids[i])) {
      changed = true
      kids = order
    }
  }
  return changed ? node.copy(Fragment.from(kids)) : node
}

/**
 * The selection after its line moved: the line's node is reused, so it is
 * found by identity; the caret keeps its place in the line.
 */
function followLine(state: EditorState, listPos: number, moved: PMNode, doc: PMNode): Selection {
  const { $from, $to } = state.selection
  const line = $from.parent
  let at = -1
  if (line.isTextblock) {
    moved.descendants((node, pos) => {
      if (at !== -1) return false
      if (node === line) at = listPos + 1 + pos
      return at === -1 && !node.isTextblock
    })
  }
  if (at === -1) return Selection.near(doc.resolve(listPos + 1))
  const from = at + 1 + $from.parentOffset
  return TextSelection.create(doc, from, $from.sameParent($to) ? at + 1 + $to.parentOffset : from)
}

const moveCheckedToBottom: Command = (state, dispatch) => {
  const list = checklistAround(state.selection.$from)
  if (!list) return false
  const moved = checkedDown(list.node)
  if (moved === list.node || !dispatch) return true
  const tr = state.tr.replaceWith(list.pos, list.pos + list.node.nodeSize, moved)
  tr.setSelection(followLine(state, list.pos, moved, tr.doc))
  dispatch(closeHistory(tr).scrollIntoView())
  return true
}

/**
 * What Delete Checked Items removes, in document order: each checked item
 * (with its sub-items), or a whole checklist when all its items are checked.
 */
function checkedRanges(list: PMNode, pos: number, out: { from: number; to: number }[]) {
  let all = true
  list.forEach((item) => void (item.attrs.checked || (all = false)))
  if (all) {
    out.push({ from: pos, to: pos + list.nodeSize })
    return
  }
  list.forEach((item, offset) => {
    const at = pos + 1 + offset
    if (item.attrs.checked) out.push({ from: at, to: at + item.nodeSize })
    else {
      item.descendants((child, childPos) => {
        if (isChecklist(child)) checkedRanges(child, at + 1 + childPos, out)
        return !isChecklist(child) && !child.isTextblock
      })
    }
  })
}

const deleteChecked: Command = (state, dispatch) => {
  const list = checklistAround(state.selection.$from)
  if (!list) return false
  const ranges: { from: number; to: number }[] = []
  checkedRanges(list.node, list.pos, ranges)
  if (!ranges.length || !dispatch) return true
  const tr = state.tr
  const { head } = state.selection
  let emptyLine: { pos: number; step: number } | null = null
  // From the end, so the earlier positions stay right. The caret follows the
  // text around it (to the next line if its own line went).
  for (const { from, to } of ranges.reverse()) {
    const $from = tr.doc.resolve(from)
    const index = $from.index()
    if ($from.parent.canReplace(index, index + 1)) tr.delete(from, to)
    else {
      // Nothing else in the note (or box) it was in: leave an empty line to type on.
      tr.replaceWith(from, to, state.schema.nodes.paragraph.create())
      if (head >= from && head <= to) emptyLine = { pos: from + 1, step: tr.steps.length }
    }
  }
  if (emptyLine) tr.setSelection(TextSelection.create(tr.doc, tr.mapping.slice(emptyLine.step).map(emptyLine.pos)))
  dispatch(closeHistory(tr).scrollIntoView())
  return true
}

/**
 * A ProseMirror command for `action` on the checklist holding the caret; false
 * when the caret isn't in one. With nothing to do (e.g. Uncheck All when no
 * box is ticked) it changes nothing: no undo step, no save.
 */
export function checklistCommand(action: ChecklistAction): Command {
  switch (action) {
    case 'moveCheckedToBottom':
      return moveCheckedToBottom
    case 'uncheckAll':
      return setAll(false)
    case 'checkAll':
      return setAll(true)
    case 'deleteChecked':
      return deleteChecked
  }
}
