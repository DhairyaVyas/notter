// Notter's note editor: TipTap 3 (ProseMirror) loading and saving Markdown.
//
// Mount it from any UI framework:
//
//   const editor = createEditor({ element, markdown, resolveImage, onChange })
//   ...debounced: save(editor.getMarkdown())
//   editor.destroy()
//
// Styles come from ./editor.css (imported here), themed by the app's CSS
// variables --accent, --bg, --surface, --text, --text-muted and --border.

import './editor.css'
import { Editor, Extension } from '@tiptap/core'
import { redoDepth, undoDepth } from '@tiptap/pm/history'
import { EditorState, TextSelection } from '@tiptap/pm/state'
import {
  blockTypeOf,
  findList,
  imageFilesPlugin,
  linkClickPlugin,
  listTypeOf,
  setBlock,
  toggleList,
  type BlockType,
  type ListType,
} from './commands'
import { createExtensions } from './extensions'
import { findKey, findPlugin, type FindMeta } from './find'
import { acceptGhost, mathPlugin, setMathEnabled as dispatchMathEnabled, type EvaluateMath } from './math'
import { parseMarkdown, serializeMarkdown } from './markdown'

export { markdownRoundTrip } from './markdown'
export type { BlockType, ListType } from './commands'

export interface EditorOptions {
  element: HTMLElement
  /** Note body WITHOUT YAML front matter. */
  markdown: string
  /** Relative path in the file -> URL to display. */
  resolveImage: (src: string) => string
  /** Called on every document change (debounce, then call getMarkdown()). */
  onChange: () => void
  /** Paste/drop of an image file: save it and return the relative src to store, or null. */
  onImageFile?: (file: File) => Promise<string | null>
  /** Ctrl/Cmd+click on a link. */
  openLink?: (href: string) => void
  evaluateMath?: EvaluateMath
  mathEnabled?: boolean
  placeholder?: string
}

export interface ActiveState {
  block: BlockType | null
  bold: boolean
  italic: boolean
  underline: boolean
  strike: boolean
  list: ListType | null
  link: boolean
  canUndo: boolean
  canRedo: boolean
}

export interface NotterEditor {
  getMarkdown(): string
  /** Replaces the content without an undo step and without calling onChange (history is reset). */
  setMarkdown(md: string): void
  focus(atStart?: boolean): void
  setBlock(t: BlockType): void
  toggleMark(m: 'bold' | 'italic' | 'underline' | 'strike'): void
  toggleList(l: ListType): void
  insertTable(rows?: number, cols?: number): void
  /** null removes the link. */
  setLink(href: string | null): void
  insertImage(src: string): void
  undo(): void
  redo(): void
  active(): ActiveState
  /** For the toolbar: called after every selection, content or stored-mark change. Returns unsubscribe. */
  onSelectionUpdate(cb: () => void): () => void
  setMathEnabled(on: boolean): void
  /** Highlights all matches, case- and accent-insensitive ("cafe" matches "Café"). */
  setHighlight(query: string): { count: number }
  findNext(): void
  findPrev(): void
  clearHighlight(): void
  /** Read-only mode (e.g. notes in Recently Deleted). */
  setEditable(on: boolean): void
  destroy(): void
}

export function createEditor(opts: EditorOptions): NotterEditor {
  let mathEnabled = opts.mathEnabled ?? true
  let highlightQuery = ''
  const listeners = new Set<() => void>()
  const notify = () => listeners.forEach((cb) => cb())

  const behaviour = Extension.create({
    name: 'notterBehaviour',
    priority: 1000,
    addKeyboardShortcuts() {
      // Tab accepts a math ghost result; otherwise falls through (list indent, next cell).
      return { Tab: () => acceptGhost(this.editor.state, this.editor.view.dispatch) }
    },
    addProseMirrorPlugins() {
      return [
        findPlugin(),
        ...(opts.evaluateMath ? [mathPlugin(opts.evaluateMath, () => mathEnabled)] : []),
        imageFilesPlugin(() => opts.onImageFile),
        linkClickPlugin(() => opts.openLink),
      ]
    },
  })

  const editor = new Editor({
    element: opts.element,
    extensions: [...createExtensions({ resolveImage: opts.resolveImage, placeholder: opts.placeholder }), behaviour],
    editorProps: {
      attributes: { class: 'notter-editor', spellcheck: 'true', autocapitalize: 'sentences' },
    },
  })

  editor.on('update', () => opts.onChange())
  editor.on('transaction', notify)

  const dispatchFind = (meta: FindMeta) => {
    editor.view.dispatch(editor.state.tr.setMeta(findKey, meta).setMeta('addToHistory', false))
  }

  const scrollToCurrentMatch = () => {
    const el = editor.view.dom.querySelector('.find-match-current')
    if (el && typeof el.scrollIntoView === 'function') el.scrollIntoView({ block: 'center' })
  }

  /** Fresh state (new document, empty history); plugins keep their settings. */
  const loadMarkdown = (md: string) => {
    let doc = parseMarkdown(md, editor.schema)
    // Room to type after a final list/table/code block. Added here rather than
    // by TipTap's TrailingNode on the first click, which would count as an
    // edit (onChange + an undo step). Trailing empty paragraphs are not saved.
    if (doc.lastChild?.type.name !== 'paragraph') {
      doc = doc.copy(doc.content.addToEnd(editor.schema.nodes.paragraph.create()))
    }
    const state = EditorState.create({ doc, plugins: editor.state.plugins, selection: TextSelection.atStart(doc) })
    editor.view.updateState(state)
    if (highlightQuery) dispatchFind({ type: 'set', query: highlightQuery })
    notify()
  }

  loadMarkdown(opts.markdown)

  /** Next/previous match: becomes current, gets selected and scrolled into view. */
  const move = (step: 1 | -1) => {
    if (!findKey.getState(editor.state)?.matches.length) return
    dispatchFind({ type: 'move', step })
    const { matches, current } = findKey.getState(editor.state)!
    const match = matches[current]
    if (match) editor.view.dispatch(editor.state.tr.setSelection(TextSelection.create(editor.state.doc, match.from, match.to)))
    scrollToCurrentMatch()
  }

  return {
    getMarkdown: () => serializeMarkdown(editor.state.doc),
    setMarkdown: loadMarkdown,
    focus: (atStart) => {
      editor.commands.focus(atStart ? 'start' : undefined)
    },
    setBlock: (t) => setBlock(editor, t),
    toggleMark: (m) => {
      const chain = editor.chain().focus()
      if (m === 'bold') chain.toggleBold().run()
      else if (m === 'italic') chain.toggleItalic().run()
      else if (m === 'underline') chain.toggleUnderline().run()
      else chain.toggleStrike().run()
    },
    toggleList: (l) => toggleList(editor, l),
    insertTable: (rows = 3, cols = 3) => {
      editor.chain().focus().insertTable({ rows, cols, withHeaderRow: true }).run()
    },
    setLink: (href) => {
      const chain = editor.chain().focus()
      if (!href) {
        chain.extendMarkRange('link').unsetLink().run()
      } else if (editor.state.selection.empty && !editor.isActive('link')) {
        chain.insertContent({ type: 'text', text: href, marks: [{ type: 'link', attrs: { href } }] }).run()
      } else {
        chain.extendMarkRange('link').setLink({ href }).run()
      }
    },
    insertImage: (src) => {
      editor.chain().focus().insertContent({ type: 'image', attrs: { src } }).run()
    },
    undo: () => {
      editor.chain().focus().undo().run()
    },
    redo: () => {
      editor.chain().focus().redo().run()
    },
    active: () => {
      const { state } = editor
      const { $from } = state.selection
      const list = findList($from)
      return {
        block: blockTypeOf($from.parent),
        bold: editor.isActive('bold'),
        italic: editor.isActive('italic'),
        underline: editor.isActive('underline'),
        strike: editor.isActive('strike'),
        list: list ? listTypeOf(list.node) : null,
        link: editor.isActive('link'),
        canUndo: undoDepth(state) > 0,
        canRedo: redoDepth(state) > 0,
      }
    },
    onSelectionUpdate: (cb) => {
      listeners.add(cb)
      return () => listeners.delete(cb)
    },
    setMathEnabled: (on) => {
      mathEnabled = on
      dispatchMathEnabled(editor.view, on)
    },
    setHighlight: (query) => {
      highlightQuery = query
      dispatchFind({ type: 'set', query })
      scrollToCurrentMatch()
      return { count: findKey.getState(editor.state)?.matches.length ?? 0 }
    },
    findNext: () => move(1),
    findPrev: () => move(-1),
    clearHighlight: () => {
      highlightQuery = ''
      dispatchFind({ type: 'clear' })
    },
    setEditable: (on: boolean) => {
      if (editor.isEditable !== on) editor.setEditable(on, false)
    },
    destroy: () => {
      listeners.clear()
      editor.destroy()
    },
  }
}
