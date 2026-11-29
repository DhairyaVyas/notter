// Callout boxes: GitHub/Obsidian alerts ("> [!NOTE]", "[!TIP]", "[!IMPORTANT]",
// "[!WARNING]", "[!CAUTION]", any case, optional title, Obsidian's "-"/"+"
// fold sign kept). Shown as a tinted box with an icon and a label; a click on
// the label changes the type (or turns the box back into a quote or plain
// text); the optional title is edited in the box's header.
//
// The type is kept as written ("NOTE", "note", "Info"); calloutKind() maps it
// to one of the five looks.

import { InputRule, Node, type Editor } from '@tiptap/core'
import { Fragment, type Node as PMNode, type Schema } from '@tiptap/pm/model'
import { TextSelection, type EditorState, type Transaction } from '@tiptap/pm/state'
import type { EditorView, NodeView, ViewMutationRecord } from '@tiptap/pm/view'
import { parseMarkdown } from './markdown/parse'
import { CALLOUT_KINDS, calloutKind, calloutLabel, type CalloutKind } from './markdown/formats'
import { openMenu, type Choice } from './popup'
import { iconSvg, type IconName } from './slash-ui'

export const CALLOUT_ICONS: Record<CalloutKind, IconName> = {
  note: 'calloutNote',
  tip: 'calloutTip',
  important: 'calloutImportant',
  warning: 'calloutWarning',
  caution: 'calloutCaution',
}

const CHEVRON =
  '<svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m7 10 5 5 5-5"/></svg>'

export const Callout = Node.create({
  name: 'callout',
  group: 'block',
  content: 'block+',
  defining: true,
  addAttributes() {
    return {
      // As written in the file: "NOTE", "tip", "Info", …
      type: {
        default: 'NOTE',
        parseHTML: (el) => el.getAttribute('data-type') || 'NOTE',
        renderHTML: (attrs) => ({ 'data-type': attrs.type, 'data-callout': calloutKind(String(attrs.type)) }),
      },
      // Obsidian's fold sign: "", "-" or "+".
      fold: {
        default: '',
        parseHTML: (el) => el.getAttribute('data-fold') || '',
        renderHTML: (attrs) => (attrs.fold ? { 'data-fold': attrs.fold } : {}),
      },
      // Raw Markdown after the marker.
      title: {
        default: '',
        parseHTML: (el) => el.getAttribute('data-title') || '',
        renderHTML: (attrs) => (attrs.title ? { 'data-title': attrs.title } : {}),
      },
      // The file had an empty ">" line between the marker and the body.
      gap: {
        default: false,
        parseHTML: (el) => el.hasAttribute('data-gap'),
        renderHTML: (attrs) => (attrs.gap ? { 'data-gap': '' } : {}),
      },
    }
  },
  parseHTML() {
    return [{ tag: 'div[data-callout]', contentElement: '.notter-callout-body' }]
  },
  renderHTML({ node, HTMLAttributes }) {
    const label = calloutLabel(String(node.attrs.type))
    const title = String(node.attrs.title ?? '')
    return [
      'div',
      { ...HTMLAttributes, class: 'notter-callout' },
      ['div', { class: 'notter-callout-head', contenteditable: 'false' }, title ? `${label}: ${title}` : label],
      ['div', { class: 'notter-callout-body' }, 0],
    ]
  },
  addNodeView() {
    return ({ node, getPos, editor }) => new CalloutView(node, getPos, editor)
  },
  addInputRules() {
    // "> " starts a quote; "[!tip] " at the start of the quote makes it a callout.
    return [
      new InputRule({
        find: /^\[!([A-Za-z][\w-]*)\]([-+]?)\s$/,
        handler: ({ state, range, match }) => {
          const $from = state.doc.resolve(range.from)
          const depth = $from.depth - 1
          if (depth < 1 || $from.node(depth).type.name !== 'blockquote' || $from.index(depth) !== 0) return null
          const { tr } = state
          tr.delete(range.from, range.to)
          tr.setNodeMarkup($from.before(depth), this.type, { type: match[1], fold: match[2] ?? '', title: '', gap: false })
        },
      }),
    ]
  },
})

// -------------------------------------------------------------- node view

class CalloutView implements NodeView {
  dom: HTMLElement
  contentDOM: HTMLElement
  private label: HTMLButtonElement
  private labelText: HTMLElement
  private icon: HTMLElement
  private title: HTMLInputElement
  private head: HTMLElement

  constructor(
    private node: PMNode,
    private getPos: () => number | undefined,
    private editor: Editor,
  ) {
    this.dom = document.createElement('div')
    this.dom.className = 'notter-callout'
    this.head = document.createElement('div')
    this.head.className = 'notter-callout-head'
    this.head.contentEditable = 'false'

    this.label = document.createElement('button')
    this.label.type = 'button'
    this.label.className = 'notter-callout-label'
    this.label.setAttribute('aria-haspopup', 'menu')
    this.label.title = 'Change the type of box'
    this.icon = document.createElement('span')
    this.icon.className = 'notter-callout-icon'
    this.labelText = document.createElement('span')
    const chevron = document.createElement('span')
    chevron.className = 'notter-callout-chevron'
    chevron.innerHTML = CHEVRON
    this.label.append(this.icon, this.labelText, chevron)
    this.label.addEventListener('mousedown', (event) => event.preventDefault())
    this.label.addEventListener('click', () => this.openMenu())

    this.title = document.createElement('input')
    this.title.type = 'text'
    this.title.className = 'notter-callout-title'
    this.title.placeholder = 'Title'
    this.title.setAttribute('aria-label', 'Title of the box')
    this.title.spellcheck = true
    this.title.addEventListener('focus', () => (this.title.readOnly = !this.editor.isEditable))
    this.title.addEventListener('input', () => this.setTitle(this.title.value))
    this.title.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' || event.key === 'ArrowDown' || event.key === 'Escape') {
        event.preventDefault()
        this.focusBody()
      }
    })

    this.head.append(this.label, this.title)
    this.contentDOM = document.createElement('div')
    this.contentDOM.className = 'notter-callout-body'
    this.dom.append(this.head, this.contentDOM)
    this.render()
  }

  update(node: PMNode): boolean {
    if (node.type !== this.node.type) return false
    this.node = node
    this.render()
    return true
  }

  stopEvent(event: Event): boolean {
    return event.target instanceof globalThis.Node && this.head.contains(event.target)
  }

  ignoreMutation(mutation: ViewMutationRecord): boolean {
    if (mutation.type === 'selection') return false
    return this.head.contains(mutation.target) || mutation.target === this.dom
  }

  private render() {
    const type = String(this.node.attrs.type)
    const kind = calloutKind(type)
    this.dom.dataset.callout = kind
    this.dom.dataset.type = type
    this.icon.innerHTML = iconSvg(CALLOUT_ICONS[kind])
    this.labelText.textContent = calloutLabel(type)
    const title = String(this.node.attrs.title ?? '')
    if (this.title.value !== title && document.activeElement !== this.title) this.title.value = title
    this.dom.classList.toggle('has-title', !!title)
  }

  private setTitle(title: string) {
    const pos = this.getPos()
    if (pos === undefined || !this.editor.isEditable) return
    const view = this.editor.view
    view.dispatch(view.state.tr.setNodeMarkup(pos, undefined, { ...this.node.attrs, title: title.replace(/[\r\n]+/g, ' ') }))
  }

  private focusBody() {
    const pos = this.getPos()
    if (pos === undefined) return
    const view = this.editor.view
    const sel = TextSelection.near(view.state.doc.resolve(pos + 1))
    view.dispatch(view.state.tr.setSelection(sel))
    view.focus()
  }

  private openMenu() {
    const pos = this.getPos()
    if (pos === undefined || !this.editor.isEditable) return
    openMenu(this.label, calloutChoices(this.editor.view, pos), 'Type of box')
  }
}

/** The label menu: the five types, then "Quote" and "No box". */
export function calloutChoices(view: EditorView, pos: number): Choice[] {
  const node = view.state.doc.nodeAt(pos)
  if (!node || node.type.name !== 'callout') return []
  const current = calloutKind(String(node.attrs.type))
  /** Runs on the callout as it is when the choice is made (if it's still there). */
  const act = (f: (state: EditorState, callout: PMNode) => Transaction) => () => {
    const callout = view.state.doc.nodeAt(pos)
    if (callout?.type.name !== 'callout') return
    view.dispatch(f(view.state, callout))
    view.focus()
  }
  return [
    ...CALLOUT_KINDS.map((kind) => ({
      label: calloutLabel(kind),
      icon: CALLOUT_ICONS[kind],
      hint: kind === current ? '✓' : '',
      run: act((state, callout) =>
        state.tr.setNodeMarkup(pos, undefined, { ...callout.attrs, type: typeLike(String(callout.attrs.type), kind) }),
      ),
    })),
    { label: 'Quote (no colour)', icon: 'quote', run: act((state) => calloutToQuote(state, pos)) },
    { label: 'Remove box (keep text)', icon: 'calloutOff', run: act((state) => unwrapCallout(state, pos)) },
  ]
}

/** `kind` written like the existing type: "NOTE" -> "TIP", "note" -> "tip", "Note" -> "Tip". */
export function typeLike(existing: string, kind: CalloutKind): string {
  if (existing && existing === existing.toLowerCase()) return kind
  if (existing && existing[0] === existing[0].toUpperCase() && existing.slice(1) === existing.slice(1).toLowerCase() && existing.length > 1) {
    return kind[0].toUpperCase() + kind.slice(1)
  }
  return kind.toUpperCase()
}

/** The callout's title as a paragraph (its Markdown read as text with formatting). */
function titleParagraph(schema: Schema, title: string): PMNode | null {
  if (!title.trim()) return null
  const first = parseMarkdown(title, schema).firstChild
  return first?.type.name === 'paragraph' && first.childCount ? first : schema.nodes.paragraph.create(null, schema.text(title))
}

/** Replaces the callout at `pos` (keeping the caret on the same text). */
function replaceCallout(state: EditorState, pos: number, wrap: boolean): Transaction {
  const node = state.doc.nodeAt(pos)!
  const title = titleParagraph(state.schema, String(node.attrs.title ?? ''))
  const content = title ? Fragment.from(title).append(node.content) : node.content
  const replacement = wrap ? Fragment.from(state.schema.nodes.blockquote.create(null, content)) : content
  const tr = state.tr.replaceWith(pos, pos + node.nodeSize, replacement)
  const { from } = state.selection
  const inside = from > pos && from < pos + node.nodeSize
  const target = inside ? from - (wrap ? 0 : 1) + (title ? title.nodeSize : 0) : tr.mapping.map(from)
  return tr.setSelection(TextSelection.near(tr.doc.resolve(Math.max(0, Math.min(target, tr.doc.content.size)))))
}

/** The callout at `pos` as a plain quote (a title becomes its first line). */
export const calloutToQuote = (state: EditorState, pos: number) => replaceCallout(state, pos, true)

/** Removes the box around the callout at `pos`, keeping its text (and title). */
export const unwrapCallout = (state: EditorState, pos: number) => replaceCallout(state, pos, false)

/** The innermost callout around the selection: its position, or -1. */
export function calloutAt(state: EditorState): number {
  const { $from } = state.selection
  for (let d = $from.depth; d > 0; d--) if ($from.node(d).type.name === 'callout') return $from.before(d)
  return -1
}

/**
 * Makes the current block a callout of this kind: changes the type of a
 * callout the caret is in, turns a quote into one, or wraps the line.
 */
export function setCallout(editor: Editor, kind: CalloutKind): boolean {
  const { state } = editor
  const type = state.schema.nodes.callout
  if (!type) return false
  const at = calloutAt(state)
  if (at !== -1) {
    const node = state.doc.nodeAt(at)!
    editor.view.dispatch(state.tr.setNodeMarkup(at, undefined, { ...node.attrs, type: typeLike(String(node.attrs.type), kind) }))
    return true
  }
  const { $from } = state.selection
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type.name === 'blockquote') {
      editor.view.dispatch(state.tr.setNodeMarkup($from.before(d), type, { type: kind.toUpperCase() }))
      return true
    }
  }
  return editor.chain().focus().wrapIn('callout', { type: kind.toUpperCase() }).run()
}
