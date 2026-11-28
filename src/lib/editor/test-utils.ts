// Helpers for tests that mount the editor in jsdom (see editor.test.ts for the
// original versions). Not used by the app.

import { vi } from 'vitest'
import type { Editor } from '@tiptap/core'
import { TextSelection } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'
import { createEditor, type EditorOptions, type NotterEditor } from './index'

/** jsdom has no layout; ProseMirror only needs these not to throw. */
export function stubLayout() {
  const rect = () => ({ x: 0, y: 0, top: 0, left: 0, right: 0, bottom: 0, width: 0, height: 0, toJSON() {} })
  Range.prototype.getClientRects = () => [] as unknown as DOMRectList
  Range.prototype.getBoundingClientRect = rect as () => DOMRect
  Element.prototype.getClientRects = () => [] as unknown as DOMRectList
  document.elementFromPoint = () => null
}

const mounted: NotterEditor[] = []

export function unmountAll() {
  mounted.splice(0).forEach((e) => e.destroy())
  document.body.innerHTML = ''
}

export function mount(markdown: string, extra: Partial<EditorOptions> = {}) {
  const element = document.createElement('div')
  document.body.appendChild(element)
  const onChange = vi.fn()
  const editor = createEditor({ element, markdown, resolveImage: (src) => src, onChange, ...extra })
  mounted.push(editor)
  const tiptap = (element.querySelector('.ProseMirror') as HTMLElement & { editor: Editor }).editor
  return { element, editor, onChange, tiptap, view: tiptap.view }
}

/** Selects the first occurrence of `text` (or puts the caret before/after it). */
export function select(view: EditorView, text: string, { collapse = false, atEnd = false } = {}) {
  let found = -1
  view.state.doc.descendants((node, pos) => {
    if (found !== -1 || !node.isText) return
    const i = node.text!.indexOf(text)
    if (i !== -1) found = pos + i
  })
  if (found === -1) throw new Error(`"${text}" not found`)
  const from = atEnd ? found + text.length : found
  const to = collapse || atEnd ? from : found + text.length
  view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, from, to)))
}

/** Types like the keyboard does (input rules and the slash menu see it). */
export function typeText(view: EditorView, text: string) {
  for (const ch of text) {
    const { from, to } = view.state.selection
    const handled = view.someProp('handleTextInput', (f) => f(view, from, to, ch, () => view.state.tr.insertText(ch, from, to)))
    if (!handled) view.dispatch(view.state.tr.insertText(ch, from, to))
  }
}

export function key(view: EditorView, init: KeyboardEventInit) {
  const event = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init })
  return view.someProp('handleKeyDown', (f) => f(view, event)) ?? false
}

export function backspace(view: EditorView) {
  if (key(view, { key: 'Backspace' })) return
  const { from, to } = view.state.selection
  view.dispatch(view.state.tr.delete(from === to ? from - 1 : from, to))
}

/** Lets the suggestion plugin's async item fetch settle. */
export const flush = async () => {
  for (let i = 0; i < 5; i++) await Promise.resolve()
}

/** The selected text (blocks separated by "\n"). */
export const selectedText = (view: EditorView) =>
  view.state.doc.textBetween(view.state.selection.from, view.state.selection.to, '\n')
