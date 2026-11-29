// The TipTap extension set: the document schema (shared with the headless
// Markdown round trip) plus editing behaviour.

import {
  Extension,
  Node,
  markInputRule,
  markPasteRule,
  mergeAttributes,
  wrappingInputRule,
  type AnyExtension,
  type Editor,
} from '@tiptap/core'
import { Plugin, PluginKey, TextSelection, type Transaction } from '@tiptap/pm/state'
import type { Node as PMNode } from '@tiptap/pm/model'
import { canJoin } from '@tiptap/pm/transform'
import StarterKit from '@tiptap/starter-kit'
import { BulletList, TaskItem, TaskList } from '@tiptap/extension-list'
import { Table, TableCell, TableHeader, TableRow } from '@tiptap/extension-table'
import { Image, type ImageOptions } from '@tiptap/extension-image'
import { Bold } from '@tiptap/extension-bold'
import { Italic } from '@tiptap/extension-italic'
import { Strike } from '@tiptap/extension-strike'
import { Code } from '@tiptap/extension-code'
import { Placeholder } from '@tiptap/extensions'
import { mergeableLists } from './markdown/parse'
import { Callout } from './callouts'
import { Highlight, TextColor } from './colors'
import { Column, Columns, ColumnsBehaviour } from './columns'

export interface ExtensionOptions {
  resolveImage?: (src: string) => string
  placeholder?: string
}

// ------------------------------------------------------------------ nodes

/** Inline HTML the editor has no mark for (e.g. <sup>), kept verbatim. */
export const HtmlInline = Node.create({
  name: 'htmlInline',
  group: 'inline',
  inline: true,
  atom: true,
  selectable: true,
  addAttributes() {
    return {
      html: {
        default: '',
        parseHTML: (el) => el.getAttribute('data-html') ?? el.textContent ?? '',
        renderHTML: (attrs) => ({ 'data-html': attrs.html }),
      },
    }
  },
  parseHTML() {
    return [{ tag: 'span[data-html-inline]' }]
  },
  renderHTML({ node, HTMLAttributes }) {
    return [
      'span',
      mergeAttributes(HTMLAttributes, { 'data-html-inline': '', class: 'md-html', contenteditable: 'false' }),
      String(node.attrs.html),
    ]
  },
  renderText({ node }) {
    return String(node.attrs.html)
  },
})

/** A block of raw HTML (comments, <details>, …), kept verbatim. */
export const HtmlBlock = Node.create({
  name: 'htmlBlock',
  group: 'block',
  atom: true,
  selectable: true,
  addAttributes() {
    return {
      html: {
        default: '',
        parseHTML: (el) => el.getAttribute('data-html') ?? el.textContent ?? '',
        renderHTML: (attrs) => ({ 'data-html': attrs.html }),
      },
    }
  },
  parseHTML() {
    return [{ tag: 'pre[data-html-block]' }]
  },
  renderHTML({ node, HTMLAttributes }) {
    return [
      'pre',
      mergeAttributes(HTMLAttributes, { 'data-html-block': '', class: 'md-html-block', contenteditable: 'false' }),
      String(node.attrs.html),
    ]
  },
})

/**
 * A formula block: "$$", LaTeX lines, "$$" in the file. Edited like a code
 * block (Enter adds a line); visuals.ts draws the formula when the Formulas
 * add-on is installed. Typing "$$" + Enter on an empty line makes one.
 */
export const MathBlock = Node.create({
  name: 'mathBlock',
  group: 'block',
  content: 'text*',
  marks: '',
  code: true,
  defining: true,
  parseHTML() {
    return [{ tag: 'pre[data-math-block]', preserveWhitespace: 'full', priority: 60 }]
  },
  renderHTML() {
    return ['pre', { 'data-math-block': '', class: 'math-block-source', spellcheck: 'false' }, ['code', 0]]
  },
})

/**
 * Keys for formula blocks. A separate extension: its priority puts it before
 * TipTap's own Enter (a node's priority would also move it ahead of the
 * paragraph in the schema, making it the default block).
 */
const MathBlockKeymap = Extension.create({
  name: 'mathBlockKeymap',
  priority: 950,
  addKeyboardShortcuts() {
    const type = () => this.editor.schema.nodes.mathBlock
    return {
      Enter: () => {
        const { state } = this.editor
        const { $from, empty } = state.selection
        if (!empty) return false
        // "$$" + Enter on a line of its own starts a formula block.
        if ($from.parent.type.name === 'paragraph' && $from.parent.textContent === '$$' && $from.parent.childCount === 1) {
          if ($from.parentOffset !== $from.parent.content.size) return false
          const from = $from.before()
          const tr = state.tr.replaceWith(from, $from.after(), type().create())
          tr.setSelection(TextSelection.create(tr.doc, from + 1))
          this.editor.view.dispatch(tr.scrollIntoView())
          return true
        }
        // Enter on an empty last line leaves the block (a formula has no use for empty lines).
        if ($from.parent.type === type() && $from.parentOffset === $from.parent.content.size && $from.parent.textContent.endsWith('\n')) {
          this.editor.view.dispatch(state.tr.delete($from.pos - 1, $from.pos))
          return exitBlock(this.editor, 'mathBlock')
        }
        return false
      },
      // Backspace at the start of an empty formula block turns it back into a line.
      Backspace: () => {
        const { $from, empty } = this.editor.state.selection
        if (!empty || $from.parent.type !== type() || $from.parent.content.size > 0) return false
        return this.editor.commands.setNode('paragraph')
      },
      'Mod-Enter': () => exitBlock(this.editor, 'mathBlock'),
      // Down from the last line of the note's last block: a new line after it.
      ArrowDown: () => {
        const { state, view } = this.editor
        const { $from, empty } = state.selection
        if (!empty || $from.parent.type !== type() || state.doc.resolve($from.after()).nodeAfter) return false
        if (!view.endOfTextblock('down')) return false
        return exitBlock(this.editor, 'mathBlock')
      },
    }
  },
})

/** Leaves a code-like block: the caret goes to the line after it (made if needed). */
function exitBlock(editor: Editor, name: string): boolean {
  const { state } = editor
  const { $from } = state.selection
  if ($from.parent.type.name !== name) return false
  const after = $from.after()
  const next = state.doc.resolve(after).nodeAfter
  const tr = state.tr
  if (!next || !next.isTextblock || next.type.spec.code) tr.insert(after, state.schema.nodes.paragraph.create())
  tr.setSelection(TextSelection.create(tr.doc, after + 1))
  editor.view.dispatch(tr.scrollIntoView())
  return true
}

/** Bullet list that remembers its marker: "*" (bulleted) or "-" (dashed, shown with "–"). */
export const NotterBulletList = BulletList.extend({
  addAttributes() {
    return {
      ...this.parent?.(),
      marker: {
        default: '*',
        keepOnSplit: true,
        parseHTML: (el) => (el.getAttribute('data-marker') === '-' ? '-' : '*'),
        renderHTML: (attrs) => ({ 'data-marker': attrs.marker === '-' ? '-' : '*' }),
      },
    }
  },
  addInputRules() {
    const rule = (find: RegExp, marker: '*' | '-') =>
      wrappingInputRule({
        find,
        type: this.type,
        getAttributes: () => ({ marker }),
        joinPredicate: (_match, node) => node.attrs.marker === marker,
      })
    return [rule(/^\s*([*+])\s$/, '*'), rule(/^\s*(-)\s$/, '-')]
  },
})

const alignAttribute = {
  align: {
    default: null,
    parseHTML: (el: HTMLElement) => {
      const value = el.style.textAlign || el.getAttribute('align')
      return value === 'left' || value === 'center' || value === 'right' ? value : null
    },
    renderHTML: (attrs: Record<string, unknown>) => (attrs.align ? { style: `text-align: ${attrs.align}` } : {}),
  },
}

// GFM cells hold one line of inline content; Enter inserts a line break (<br>).
const NotterTableHeader = TableHeader.extend({
  content: 'paragraph',
  addAttributes() {
    return { ...this.parent?.(), ...alignAttribute }
  },
})
const NotterTableCell = TableCell.extend({
  content: 'paragraph',
  addAttributes() {
    return { ...this.parent?.(), ...alignAttribute }
  },
})

/** The file name at the end of a link: "../_attachments/x%20y.pdf" -> "x y.pdf". */
export function hrefFileName(href: string): string {
  const last = href.split(/[?#]/)[0].split('/').pop() ?? ''
  try {
    return decodeURIComponent(last)
  } catch {
    return last
  }
}

/**
 * A file attached to the note (PDF, document, spreadsheet, …): one chip that
 * opens the file when clicked and is deleted as a whole. Saved as an ordinary
 * Markdown link, "[report.pdf](../_attachments/….pdf)" (see isAttachmentHref).
 */
export const Attachment = Node.create({
  name: 'attachment',
  group: 'inline',
  inline: true,
  atom: true,
  selectable: true,
  draggable: true,
  addAttributes() {
    return {
      href: {
        default: '',
        parseHTML: (el) => el.getAttribute('data-href') ?? '',
        renderHTML: (attrs) => ({ 'data-href': attrs.href }),
      },
      name: {
        default: '',
        parseHTML: (el) => el.textContent ?? '',
        renderHTML: () => ({}),
      },
      // The Markdown link title, if the file had one.
      title: {
        default: null,
        parseHTML: (el) => el.getAttribute('data-title'),
        renderHTML: (attrs) => (attrs.title ? { 'data-title': attrs.title } : {}),
      },
    }
  },
  parseHTML() {
    return [{ tag: 'span[data-attachment]' }]
  },
  renderHTML({ node, HTMLAttributes }) {
    const href = String(node.attrs.href ?? '')
    const extOf = (s: string) => /\.([a-z0-9]{1,8})$/i.exec(s)?.[1].toLowerCase()
    const ext = extOf(href.split(/[?#]/)[0]) ?? extOf(String(node.attrs.name ?? '')) ?? ''
    return [
      'span',
      mergeAttributes(HTMLAttributes, {
        'data-attachment': '',
        'data-ext': ext,
        class: 'attachment-chip',
        contenteditable: 'false',
        role: 'link',
      }),
      String(node.attrs.name || hrefFileName(href) || 'Attachment'),
    ]
  },
  renderText({ node }) {
    return String(node.attrs.name || hrefFileName(String(node.attrs.href ?? '')))
  },
})

/** Image stored with its Markdown src; displayed through `resolveImage`. */
const NotterImage = Image.extend<ImageOptions & { resolveImage: (src: string) => string }>({
  addOptions() {
    return { ...this.parent!(), resolveImage: (src: string) => src }
  },
  addNodeView() {
    const resolve = this.options.resolveImage
    return ({ node: initial }) => {
      const img = document.createElement('img')
      img.className = 'note-image'
      const apply = (node: PMNode) => {
        img.setAttribute('src', resolve(String(node.attrs.src ?? '')))
        for (const name of ['alt', 'title'] as const) {
          if (node.attrs[name]) img.setAttribute(name, String(node.attrs[name]))
          else img.removeAttribute(name)
        }
      }
      apply(initial)
      return {
        dom: img,
        update: (node: PMNode) => {
          if (node.type !== initial.type) return false
          apply(node)
          return true
        },
      }
    }
  },
})

// ------------------------------------------------------------------ marks

// The stock "*x*" / "**x**" / "~~x~~" input and paste rules also fire on
// "5 * 3 * 2" (spaces inside the delimiters), which ruins math notes. These
// require non-space characters next to the delimiters, like CommonMark.
const delimited = (d: string, flags = '') => {
  const e = d.replace(/\*/g, '\\*')
  const c = d[0] === '~' ? '~' : d[0] === '_' ? '_' : '*'
  return new RegExp(`(?:^|\\s)(${e}(?!\\s)([^${c}]*[^\\s${c}])${e})${flags ? '' : '$'}`, flags)
}

const NotterBold = Bold.extend({
  addInputRules() {
    return [markInputRule({ find: delimited('**'), type: this.type }), markInputRule({ find: delimited('__'), type: this.type })]
  },
  addPasteRules() {
    return [
      markPasteRule({ find: delimited('**', 'g'), type: this.type }),
      markPasteRule({ find: delimited('__', 'g'), type: this.type }),
    ]
  },
})

const NotterItalic = Italic.extend({
  addInputRules() {
    return [markInputRule({ find: delimited('*'), type: this.type }), markInputRule({ find: delimited('_'), type: this.type })]
  },
  addPasteRules() {
    return [
      markPasteRule({ find: delimited('*', 'g'), type: this.type }),
      markPasteRule({ find: delimited('_', 'g'), type: this.type }),
    ]
  },
})

const NotterStrike = Strike.extend({
  addInputRules() {
    return [markInputRule({ find: delimited('~~'), type: this.type })]
  },
  addPasteRules() {
    return [markPasteRule({ find: delimited('~~', 'g'), type: this.type })]
  },
})

// Markdown allows code together with other marks (`[`x`](url)`, **`x`**).
const NotterCode = Code.extend({ excludes: 'code' })

// -------------------------------------------------------------- behaviour

/** Keeps the editor's lists the way the saved file will read them back. */
const JoinAdjacentLists = Extension.create({
  name: 'joinAdjacentLists',
  addProseMirrorPlugins() {
    return [
      new Plugin({
        key: new PluginKey('joinAdjacentLists'),
        appendTransaction: (transactions: readonly Transaction[], _old, state) => {
          if (!transactions.some((tr) => tr.docChanged)) return null
          const joins: number[] = []
          const visit = (node: PMNode, contentStart: number) => {
            let pos = contentStart
            let prev: PMNode | null = null
            node.forEach((child) => {
              if (prev && mergeableLists(prev, child)) joins.push(pos)
              if (!child.isTextblock && !child.isAtom) visit(child, pos + 1)
              prev = child
              pos += child.nodeSize
            })
          }
          visit(state.doc, 0)
          if (!joins.length) return null
          const tr = state.tr
          for (const pos of joins.reverse()) if (canJoin(tr.doc, pos)) tr.join(pos)
          return tr.docChanged ? tr : null
        },
      }),
    ]
  },
})

const NotterKeymap = Extension.create({
  name: 'notterKeymap',
  priority: 900,
  addKeyboardShortcuts() {
    return {
      'Mod-Shift-l': () => this.editor.commands.toggleTaskList(),
      Enter: () => {
        const { $from } = this.editor.state.selection
        for (let depth = $from.depth; depth > 0; depth--) {
          const name = $from.node(depth).type.name
          if (name === 'tableCell' || name === 'tableHeader') return this.editor.commands.setHardBreak()
        }
        return false
      },
    }
  },
})

// ------------------------------------------------------------------- set

export function createExtensions(options: ExtensionOptions = {}): AnyExtension[] {
  const extensions: AnyExtension[] = [
    StarterKit.configure({
      bold: false,
      italic: false,
      strike: false,
      code: false,
      bulletList: false,
      heading: { levels: [1, 2, 3, 4, 5, 6] },
      link: { openOnClick: false, autolink: true, linkOnPaste: true, defaultProtocol: 'https' },
    }),
    NotterBold,
    NotterItalic,
    NotterStrike,
    NotterCode,
    NotterBulletList,
    TaskList,
    TaskItem.configure({ nested: true }),
    Table.configure({ resizable: false }),
    TableRow,
    NotterTableHeader,
    NotterTableCell,
    NotterImage.configure({ inline: true, allowBase64: true, resolveImage: options.resolveImage ?? ((src) => src) }),
    Attachment,
    HtmlInline,
    HtmlBlock,
    // Highlighter, text colour, callout boxes, columns (v0.4)
    Highlight,
    TextColor,
    Callout,
    Column,
    Columns,
    ColumnsBehaviour,
    MathBlock,
    MathBlockKeymap,
    JoinAdjacentLists,
    NotterKeymap,
  ]
  if (options.placeholder) extensions.push(Placeholder.configure({ placeholder: options.placeholder }))
  return extensions
}
