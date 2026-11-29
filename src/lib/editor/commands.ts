// Formatting-bar commands that need more than TipTap's stock behaviour, and the
// paste/drop/link-click plugins.

import type { Editor } from '@tiptap/core'
import { Fragment, type Node as PMNode, type NodeType, type ResolvedPos } from '@tiptap/pm/model'
import { NodeSelection, Plugin, PluginKey, TextSelection, type EditorState } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'
import { tableNode } from './tables'

export type BlockType = 'title' | 'heading' | 'subheading' | 'body' | 'mono'
export type ListType = 'bulleted' | 'dashed' | 'numbered' | 'checklist'

const LIST_NAMES = new Set(['bulletList', 'orderedList', 'taskList'])

export function blockTypeOf(node: PMNode): BlockType | null {
  switch (node.type.name) {
    case 'paragraph':
      return 'body'
    case 'codeBlock':
      return 'mono'
    case 'heading':
      return ({ 1: 'title', 2: 'heading', 3: 'subheading' } as const)[node.attrs.level as 1 | 2 | 3] ?? null
    default:
      return null
  }
}

export function listTypeOf(node: PMNode): ListType | null {
  switch (node.type.name) {
    case 'bulletList':
      return node.attrs.marker === '-' ? 'dashed' : 'bulleted'
    case 'orderedList':
      return 'numbered'
    case 'taskList':
      return 'checklist'
    default:
      return null
  }
}

/** The innermost list around the selection start. */
export function findList($pos: ResolvedPos): { node: PMNode; pos: number; depth: number } | null {
  for (let depth = $pos.depth; depth > 0; depth--) {
    const node = $pos.node(depth)
    if (LIST_NAMES.has(node.type.name)) return { node, pos: $pos.before(depth), depth }
  }
  return null
}

// ------------------------------------------------------------------ blocks

export function setBlock(editor: Editor, type: BlockType) {
  const { state } = editor
  const { $from, $to } = state.selection

  // Monospaced over several lines becomes one code block, as in Apple Notes.
  if (type === 'mono' && !$from.sameParent($to) && joinIntoCodeBlock(editor)) return
  // Leaving Monospaced: one line of code becomes one block of the new type.
  if (type !== 'mono' && $from.parent.type.name === 'codeBlock' && $from.sameParent($to)) {
    splitCodeBlock(editor, type)
    return
  }

  const chain = editor.chain().focus()
  switch (type) {
    case 'title':
      chain.setHeading({ level: 1 }).run()
      break
    case 'heading':
      chain.setHeading({ level: 2 }).run()
      break
    case 'subheading':
      chain.setHeading({ level: 3 }).run()
      break
    case 'body':
      chain.setParagraph().run()
      break
    case 'mono':
      chain.setCodeBlock().run()
      break
  }
}

function blockNode(state: EditorState, type: BlockType, text: string): PMNode {
  const { schema } = state
  const content = text ? [schema.text(text)] : []
  switch (type) {
    case 'title':
    case 'heading':
    case 'subheading':
      return schema.nodes.heading.create({ level: type === 'title' ? 1 : type === 'heading' ? 2 : 3 }, content)
    case 'mono':
      return schema.nodes.codeBlock.create(null, content)
    default:
      return schema.nodes.paragraph.create(null, content)
  }
}

function splitCodeBlock(editor: Editor, type: BlockType) {
  editor
    .chain()
    .focus()
    .command(({ state, tr }) => {
      const { $from } = state.selection
      const code = $from.parent
      const start = $from.before()
      const lines = code.textContent.split('\n')
      const blocks = lines.map((line) => blockNode(state, type, line))
      tr.replaceWith(start, start + code.nodeSize, blocks)
      // Put the cursor on the same line/column it was on.
      const offset = $from.parentOffset
      let consumed = 0
      let pos = start
      for (let i = 0; i < lines.length; i++) {
        if (offset <= consumed + lines[i].length || i === lines.length - 1) {
          pos += 1 + Math.min(offset - consumed, lines[i].length)
          break
        }
        consumed += lines[i].length + 1
        pos += blocks[i].nodeSize
      }
      tr.setSelection(TextSelection.create(tr.doc, Math.min(pos, tr.doc.content.size)))
      return true
    })
    .run()
}

function joinIntoCodeBlock(editor: Editor): boolean {
  const { state } = editor
  const { $from, $to } = state.selection
  const range = $from.blockRange($to)
  if (!range) return false
  const blocks: PMNode[] = []
  for (let i = range.startIndex; i < range.endIndex; i++) blocks.push(range.parent.child(i))
  if (!blocks.every((b) => b.isTextblock)) return false
  const text = blocks.map((b) => b.textContent).join('\n')
  const code = state.schema.nodes.codeBlock.create(null, text ? state.schema.text(text) : null)
  if (!range.parent.canReplace(range.startIndex, range.endIndex, Fragment.from(code))) return false
  return editor
    .chain()
    .focus()
    .command(({ tr }) => {
      tr.replaceWith(range.start, range.end, code)
      tr.setSelection(TextSelection.create(tr.doc, range.start + 1 + code.content.size))
      return true
    })
    .run()
}

// ------------------------------------------------------------------- lists

/**
 * Apple-Notes-like list toggling: the same type again removes the list, another
 * type converts the whole list in place (without merging it into neighbouring
 * lists of another style), otherwise the selected lines become a list.
 */
export function toggleList(editor: Editor, type: ListType) {
  const { schema } = editor.state
  const target: NodeType =
    type === 'numbered' ? schema.nodes.orderedList : type === 'checklist' ? schema.nodes.taskList : schema.nodes.bulletList
  const targetItem = type === 'checklist' ? schema.nodes.taskItem : schema.nodes.listItem
  const attrs = type === 'numbered' ? { start: 1 } : type === 'checklist' ? {} : { marker: type === 'dashed' ? '-' : '*' }
  const list = findList(editor.state.selection.$from)

  if (list && listTypeOf(list.node) === type) {
    const itemName = list.node.type.name === 'taskList' ? 'taskItem' : 'listItem'
    editor.chain().focus().liftListItem(itemName).run()
    return
  }

  if (list) {
    editor
      .chain()
      .focus()
      .command(({ tr, state }) => {
        const { from, to } = state.selection
        if (list.node.child(0).type === targetItem) {
          tr.setNodeMarkup(list.pos, target, { ...attrs })
        } else {
          const items: PMNode[] = []
          list.node.forEach((item) =>
            items.push(targetItem.create(targetItem.name === 'taskItem' ? { checked: false } : null, item.content, item.marks)),
          )
          tr.replaceWith(list.pos, list.pos + list.node.nodeSize, target.create(attrs, items))
          tr.setSelection(TextSelection.create(tr.doc, from, to))
        }
        return true
      })
      .run()
    return
  }

  const wrapped = editor.chain().focus().wrapInList(target.name, attrs).run()
  if (!wrapped) editor.chain().focus().clearNodes().wrapInList(target.name, attrs).run()
}

// ----------------------------------------------------------------- plugins

const isImageFile = (file: File) => file.type.startsWith('image/')

/** Pasted/dropped files: images are shown in the note, other files (PDFs, …) become
 *  a link to the saved copy in _attachments. */
type AsTable = ((file: File) => Promise<string[][] | null>) | undefined

function insertFiles(
  view: EditorView,
  files: File[],
  at: number | null,
  save: (file: File) => Promise<string | null>,
  asTable: AsTable,
) {
  const startDoc = view.state.doc
  void (async () => {
    for (const file of files) {
      let src: string | null = null
      let rows: string[][] | null = null
      try {
        // A small CSV file goes in as a table (searchable, editable); anything else is saved.
        if (asTable && !isImageFile(file)) rows = await asTable(file)
        if (!rows) src = await save(file)
      } catch (error) {
        console.error('[editor] saving file failed', error)
      }
      if ((!src && !rows) || view.isDestroyed) continue
      const { state } = view
      const { schema } = state
      const content = rows
        ? tableNode(schema, rows)
        : isImageFile(file)
          ? schema.nodes.image.create({ src })
          : schema.nodes.attachment.create({ href: src, name: file.name || 'Attachment' })
      const tr =
        at !== null && state.doc === startDoc ? state.tr.insert(at, content) : state.tr.replaceSelectionWith(content, false)
      view.dispatch(tr.scrollIntoView())
      at = null
    }
  })()
}

export function imageFilesPlugin(
  getSave: () => ((file: File) => Promise<string | null>) | undefined,
  getAsTable: () => AsTable = () => undefined,
): Plugin {
  return new Plugin({
    key: new PluginKey('notterImageFiles'),
    props: {
      handlePaste(view, event) {
        const save = getSave()
        const files = Array.from(event.clipboardData?.files ?? [])
        if (!save || !files.length) return false
        insertFiles(view, files, null, save, getAsTable())
        return true
      },
      handleDrop(view, event, _slice, moved) {
        const save = getSave()
        const files = Array.from(event.dataTransfer?.files ?? [])
        if (moved || !save || !files.length) return false
        event.preventDefault()
        const at = view.posAtCoords({ left: event.clientX, top: event.clientY })?.pos ?? null
        insertFiles(view, files, at, save, getAsTable())
        return true
      },
    },
  })
}

/** A click or tap on an attachment chip opens the file (the chip has no text to edit). */
export function attachmentClickPlugin(getOpen: () => ((href: string, name?: string) => void) | undefined): Plugin {
  return new Plugin({
    key: new PluginKey('notterAttachmentClick'),
    props: {
      handleClickOn(_view, _pos, node, _nodePos, event, direct) {
        if (!direct || node.type.name !== 'attachment' || event.button !== 0 || event.shiftKey) return false
        const open = getOpen()
        if (!open) return false
        open(String(node.attrs.href ?? ''), String(node.attrs.name ?? '') || undefined)
        return true
      },
      handleKeyDown(view, event) {
        const { selection } = view.state
        // Backspace/Delete next to a chip removes the whole chip (browsers, and
        // Android keyboards in particular, don't do this reliably on their own).
        const back = event.key === 'Backspace'
        if ((back || event.key === 'Delete') && selection.empty && !event.ctrlKey && !event.metaKey && !event.altKey) {
          const $pos = selection.$from
          const node = back ? $pos.nodeBefore : $pos.nodeAfter
          if (node?.type.name !== 'attachment') return false
          const from = back ? $pos.pos - node.nodeSize : $pos.pos
          view.dispatch(view.state.tr.delete(from, from + node.nodeSize).scrollIntoView())
          return true
        }
        // Enter on a selected chip opens it.
        if (event.key !== 'Enter' || !(selection instanceof NodeSelection) || selection.node.type.name !== 'attachment') return false
        const open = getOpen()
        if (!open) return false
        open(String(selection.node.attrs.href ?? ''), String(selection.node.attrs.name ?? '') || undefined)
        return true
      },
    },
  })
}

/** Ctrl/Cmd+click on a link opens it through the app (plain clicks just edit). */
/**
 * While Ctrl (⌘ on a Mac) is held, links, [[note links]] and #tags show a
 * hand cursor, since Ctrl/⌘+click opens them (see editor.css).
 */
export function openCursorPlugin(): Plugin {
  return new Plugin({
    key: new PluginKey('notterOpenCursor'),
    view() {
      const root = document.documentElement
      const set = (on: boolean) => {
        if (root.classList.contains('notter-mod-held') !== on) root.classList.toggle('notter-mod-held', on)
      }
      const onKey = (e: KeyboardEvent) => set(e.ctrlKey || e.metaKey)
      const onMove = (e: MouseEvent) => set(e.ctrlKey || e.metaKey)
      const off = () => set(false)
      window.addEventListener('keydown', onKey, true)
      window.addEventListener('keyup', onKey, true)
      window.addEventListener('mousemove', onMove, true)
      window.addEventListener('blur', off)
      return {
        destroy() {
          window.removeEventListener('keydown', onKey, true)
          window.removeEventListener('keyup', onKey, true)
          window.removeEventListener('mousemove', onMove, true)
          window.removeEventListener('blur', off)
          off()
        },
      }
    },
  })
}

export function linkClickPlugin(getOpen: () => ((href: string) => void) | undefined): Plugin {
  const linkAt = (event: MouseEvent) =>
    event.target instanceof Element ? event.target.closest('a[href]') : null
  return new Plugin({
    key: new PluginKey('notterLinkClick'),
    props: {
      handleDOMEvents: {
        mousedown(_view, event) {
          // Don't move the cursor or start a selection for an open-link click.
          if ((event.metaKey || event.ctrlKey) && event.button === 0 && linkAt(event)) {
            event.preventDefault()
            return true
          }
          return false
        },
        click(_view, event) {
          const link = linkAt(event)
          if (!link) return false
          event.preventDefault() // never navigate the app window
          const open = getOpen()
          const href = link.getAttribute('href')
          // Ctrl/Cmd+click with a mouse; a plain tap on a touch screen.
          const touch = (event as PointerEvent).pointerType === 'touch' || (event as PointerEvent).pointerType === 'pen'
          if ((event.metaKey || event.ctrlKey || touch) && open && href) open(href)
          return true
        },
      },
    },
  })
}
