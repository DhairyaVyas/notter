// Highlighter and text colour: two marks, the toolbar's colour palette and
// Ctrl/Cmd+Shift+H. In Markdown (see markdown/formats.ts) the default yellow
// highlight is "==text=="; other colours keep their exact HTML tag, e.g.
// <mark style="background: #BBFABBA6;">text</mark> or
// <span style="color: #E5484D;">text</span>. In the editor the palette
// colours are drawn with theme-aware CSS (readable in dark mode); a colour
// from another app is shown as written.

import { Mark, getMarkRange, markInputRule, markPasteRule, type Editor } from '@tiptap/core'
import type { MarkType } from '@tiptap/pm/model'
import { TextSelection, type EditorState } from '@tiptap/pm/state'
import {
  HIGHLIGHT_COLORS,
  TEXT_COLORS,
  colorKey,
  highlightTag,
  highlightValue,
  safeCssColor,
  textColorTag,
  textColorValue,
} from './markdown/formats'
import { anchorRect, openPalette, type Anchor } from './popup'

const tagAttribute = {
  tag: {
    default: null,
    parseHTML: (el: HTMLElement) => el.getAttribute('data-tag') || null,
    renderHTML: () => ({}),
  },
}

/** "==text==" typed (after a space or at the start of a line) or pasted as text. */
const HIGHLIGHT_INPUT = /(?:^|\s)(==(?![\s=])([^=]*[^\s=])==)$/
const HIGHLIGHT_PASTE = /(?:^|\s)(==(?![\s=])([^=]*[^\s=])==)(?!=)/g

export const Highlight = Mark.create({
  name: 'highlight',
  addAttributes() {
    return tagAttribute
  },
  parseHTML() {
    return [{ tag: 'mark' }]
  },
  renderHTML({ mark }) {
    const tag = (mark.attrs.tag as string | null) ?? null
    const value = highlightValue(tag)
    const key = tag ? colorKey(HIGHLIGHT_COLORS, value) : 'yellow'
    const attrs: Record<string, string> = { 'data-color': key ?? 'custom' }
    if (tag) attrs['data-tag'] = tag
    const css = key ? null : safeCssColor(value)
    if (css) attrs.style = `background-color: ${css}`
    return ['mark', attrs, 0]
  },
  addKeyboardShortcuts() {
    return { 'Mod-Shift-h': () => this.editor.commands.toggleMark(this.name) }
  },
  addInputRules() {
    return [markInputRule({ find: HIGHLIGHT_INPUT, type: this.type })]
  },
  addPasteRules() {
    return [markPasteRule({ find: HIGHLIGHT_PASTE, type: this.type })]
  },
})

export const TextColor = Mark.create({
  name: 'textColor',
  addAttributes() {
    return tagAttribute
  },
  parseHTML() {
    // Only Notter's own coloured text: pasted web pages are full of colours.
    return [{ tag: 'span[data-text-color]', getAttrs: (el) => (el.getAttribute('data-tag') ? null : false) }]
  },
  renderHTML({ mark }) {
    const tag = (mark.attrs.tag as string | null) ?? null
    const value = textColorValue(tag)
    const key = colorKey(TEXT_COLORS, value)
    const attrs: Record<string, string> = { 'data-text-color': key ?? 'custom' }
    if (tag) attrs['data-tag'] = tag
    const css = key ? null : safeCssColor(value)
    if (css) attrs.style = `color: ${css}`
    return ['span', attrs, 0]
  },
})

// ---------------------------------------------------------------- commands

export type ColorKind = 'highlight' | 'textColor'

/** The tag stored for a palette colour (null: the default "==" highlight). */
function tagFor(kind: ColorKind, key: string): string | null | undefined {
  if (kind === 'highlight') {
    if (key === 'yellow') return null
    const c = HIGHLIGHT_COLORS.find((h) => h.key === key)
    return c ? highlightTag(c.value) : undefined
  }
  const c = TEXT_COLORS.find((t) => t.key === key)
  return c ? textColorTag(c.value) : undefined
}

/** The colour key of a mark ("custom" for a colour not in the palette). */
function keyOf(kind: ColorKind, tag: string | null): string {
  if (kind === 'highlight') return tag ? (colorKey(HIGHLIGHT_COLORS, highlightValue(tag)) ?? 'custom') : 'yellow'
  return colorKey(TEXT_COLORS, textColorValue(tag)) ?? 'custom'
}

/** The highlight and text colour at the selection (keys, or null). */
export function activeColors(state: EditorState): { highlight: string | null; textColor: string | null } {
  const { selection, storedMarks, schema } = state
  const at = (type: MarkType | undefined, kind: ColorKind): string | null => {
    if (!type) return null
    let found: string | null = null
    if (selection.empty) {
      const mark = type.isInSet(storedMarks ?? selection.$from.marks())
      if (mark) found = keyOf(kind, mark.attrs.tag)
    } else {
      // Every part of the selection (each selected table cell is one).
      for (const { $from, $to } of selection.ranges) {
        state.doc.nodesBetween($from.pos, $to.pos, (node) => {
          if (found !== null || !node.isInline) return found === null
          const mark = type.isInSet(node.marks)
          if (mark) found = keyOf(kind, mark.attrs.tag)
          return false
        })
      }
    }
    return found
  }
  return { highlight: at(schema.marks.highlight, 'highlight'), textColor: at(schema.marks.textColor, 'textColor') }
}

/**
 * Colours the selection (`key`), or removes the colour (null). With just a
 * caret it changes the whole coloured run around it, else it applies to what
 * is typed next.
 */
export function applyColor(editor: Editor, kind: ColorKind, key: string | null): boolean {
  const type = editor.schema.marks[kind]
  if (!type || !editor.isEditable) return false
  const tag = key === null ? undefined : tagFor(kind, key)
  if (key !== null && tag === undefined) return false
  return editor
    .chain()
    .focus()
    .command(({ tr }) => {
      const { selection } = tr
      const paint = (from: number, to: number) => {
        tr.removeMark(from, to, type)
        if (key !== null) tr.addMark(from, to, type.create({ tag }))
      }
      if (selection.empty) {
        const range = getMarkRange(selection.$from, type)
        if (!range) {
          if (key === null) tr.removeStoredMark(type)
          else tr.addStoredMark(type.create({ tag }))
          return true
        }
        paint(range.from, range.to)
        tr.setSelection(TextSelection.create(tr.doc, selection.from))
        return true
      }
      // Every part of the selection: selected table cells are one part each.
      for (const { $from, $to } of selection.ranges) paint($from.pos, $to.pos)
      return true
    })
    .run()
}

/** Removes both the highlight and the text colour. */
export function clearColors(editor: Editor): void {
  applyColor(editor, 'highlight', null)
  applyColor(editor, 'textColor', null)
}

/** Opens the palette under `anchor` (a toolbar button), or at the caret. */
export function openColorPalette(editor: Editor, anchor: Element | null = null): void {
  if (!editor.isEditable) return
  let rect: Anchor | undefined
  if (!anchor) {
    try {
      const c = editor.view.coordsAtPos(editor.state.selection.from)
      rect = { left: c.left - 10, top: c.top, bottom: c.bottom }
    } catch {
      rect = undefined
    }
  }
  openPalette(
    anchor,
    {
      ...activeColors(editor.state),
      onPick: (kind, key) => {
        if (kind === 'highlight') applyColor(editor, 'highlight', key)
        else if (kind === 'text') applyColor(editor, 'textColor', key)
        else clearColors(editor)
      },
    },
    anchorRect(anchor, rect),
  )
}
