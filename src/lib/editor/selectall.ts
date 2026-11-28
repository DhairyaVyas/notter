// Progressive Select All (Ctrl/Cmd+A): each press selects the next larger
// unit that strictly contains the current selection:
//
//   1. the content of the current line (paragraph, heading, list item, table
//      cell or code block),
//   2. the whole note except its first block (the first line is the title),
//   3. everything.
//
// A stage that is already exactly selected, empty, or does not contain the
// selection is skipped, so with the caret in the title the second press
// selects everything, and a one-line note goes line -> everything.

import type { Node as PMNode } from '@tiptap/pm/model'
import { AllSelection, Selection, TextSelection, type EditorState, type Transaction } from '@tiptap/pm/state'
import type { Mappable } from '@tiptap/pm/transform'

export type SelectAllMode = 'progressive' | 'all'

/**
 * Whole top-level blocks from the second one to the end of the document.
 * Like AllSelection it covers complete blocks (tables, rules, images and all),
 * so copy, cut, delete and typing behave as with Select All, minus the title.
 */
export class BodySelection extends Selection {
  constructor(doc: PMNode) {
    super(doc.resolve(doc.child(0).nodeSize), doc.resolve(doc.content.size))
  }

  map(doc: PMNode, mapping: Mappable): Selection {
    // After an edit it becomes an ordinary text selection over the same area.
    return TextSelection.between(doc.resolve(mapping.map(this.anchor)), doc.resolve(mapping.map(this.head)))
  }

  eq(other: Selection): boolean {
    return other instanceof BodySelection && other.from === this.from && other.to === this.to
  }

  toJSON() {
    return { type: 'text', anchor: this.anchor, head: this.head }
  }
}

const isEmptyParagraph = (node: PMNode) => node.type.name === 'paragraph' && node.childCount === 0

/** The note has something besides its title (trailing empty lines don't count). */
function hasBody(doc: PMNode): boolean {
  for (let i = 1; i < doc.childCount; i++) if (!isEmptyParagraph(doc.child(i))) return true
  return false
}

/** The selection stages, smallest first. */
function stages(state: EditorState): Selection[] {
  const { doc, selection } = state
  const { $from, $to } = selection
  const result: Selection[] = []
  if ($from.parent.isTextblock && $from.sameParent($to)) {
    result.push(TextSelection.create(doc, $from.start(), $from.end()))
  }
  if (hasBody(doc)) result.push(new BodySelection(doc))
  result.push(new AllSelection(doc))
  return result
}

export function progressiveSelectAll(state: EditorState, dispatch?: (tr: Transaction) => void): boolean {
  const { from, to } = state.selection
  const next = stages(state).find((s) => s.from <= from && s.to >= to && (s.from < from || s.to > to))
  // Nothing larger: everything is selected already. Still handled, so the
  // browser does not select the whole app window.
  if (next && dispatch) dispatch(state.tr.setSelection(next))
  return true
}
